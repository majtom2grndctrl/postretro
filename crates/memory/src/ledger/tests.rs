// Epochs, recording spans, claims and the two reads of a ledger's rows.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use super::*;
use crate::claim::scope;
use crate::row::{Family, ResourceKind};
use crate::total::{Amount, BuildProfile, Extent, Scope, Source};

fn buffer(bytes: u64, label: &str) -> Allocation<'_> {
    Allocation {
        kind: ResourceKind::Buffer,
        bytes,
        bytes_assumed: false,
        label: Some(label),
    }
}

fn state_of(ledger: &Ledger, label: &str) -> Option<RowState> {
    ledger
        .snapshot()
        .rows
        .iter()
        .find(|row| row.row.label.as_deref() == Some(label))
        .map(|row| row.state)
}

#[test]
fn unscoped_record_lands_in_unclaimed_at_full_size() {
    let ledger = Arc::new(Ledger::new());
    let _entry = ledger.record(buffer(1000, "loose"));
    let snapshot = ledger.snapshot();
    assert_eq!(snapshot.rows.len(), 1);
    assert_eq!(snapshot.rows[0].row.family, Family::Unclaimed);
    assert_eq!(snapshot.rows[0].row.lifetime, Lifetime::Device);
    assert_eq!(snapshot.rows[0].state, RowState::Live);
    let unclaimed = snapshot
        .family_bytes()
        .into_iter()
        .find(|(family, _)| *family == Family::Unclaimed);
    assert_eq!(unclaimed, Some((Family::Unclaimed, 1000)));
}

#[test]
fn scoped_record_takes_the_open_claim_and_explicit_claim_ignores_it() {
    let ledger = Arc::new(Ledger::new());
    let _claim = scope(Family::Lightmap, Lifetime::LevelSet(3));
    let _scoped = ledger.record(buffer(16, "scoped"));
    let _explicit = ledger.record_claimed(
        Claim {
            family: Family::QuerySets,
            lifetime: Lifetime::Device,
        },
        buffer(8, "explicit"),
    );
    let rows = ledger.snapshot().rows;
    assert_eq!(rows[0].row.family, Family::Lightmap);
    assert_eq!(rows[0].row.lifetime, Lifetime::LevelSet(3));
    assert_eq!(rows[1].row.family, Family::QuerySets);
    assert_eq!(rows[1].row.lifetime, Lifetime::Device);
}

#[test]
fn dropped_entry_stays_pending_until_its_epoch_completes() {
    let ledger = Arc::new(Ledger::new());
    let entry = ledger.record(buffer(64, "dropped"));
    let before = ledger.snapshot().bytes();
    drop(entry);
    assert_eq!(state_of(&ledger, "dropped"), Some(RowState::PendingFree));
    assert_eq!(
        ledger.snapshot().bytes(),
        before,
        "pending rows still hold memory"
    );
    assert_eq!(ledger.snapshot().pending_free_bytes(), 64);

    let closed = ledger.advance_epoch();
    assert_eq!(
        closed,
        ClosedEpoch {
            epoch: 0,
            has_releases: true,
        }
    );
    assert_eq!(state_of(&ledger, "dropped"), Some(RowState::PendingFree));
    assert_eq!(ledger.complete_through(closed.epoch), 1);
    assert_eq!(state_of(&ledger, "dropped"), None);
    assert_eq!(ledger.snapshot().bytes(), 0);
}

#[test]
fn completion_of_an_earlier_epoch_keeps_later_releases() {
    let ledger = Arc::new(Ledger::new());
    let early = ledger.record(buffer(1, "early"));
    let late = ledger.record(buffer(2, "late"));
    drop(early);
    let first = ledger.advance_epoch();
    drop(late);
    assert_eq!(ledger.complete_through(first.epoch), 1);
    assert_eq!(state_of(&ledger, "early"), None);
    assert_eq!(state_of(&ledger, "late"), Some(RowState::PendingFree));
    let second = ledger.advance_epoch();
    assert_eq!(second.epoch, first.epoch + 1);
    assert_eq!(ledger.complete_through(second.epoch), 1);
    assert_eq!(ledger.pending_free_count(), 0);
}

#[test]
fn an_epochs_releases_are_pending_until_it_completes_whatever_is_released_later() {
    let ledger = Arc::new(Ledger::new());
    let late = ledger.record(buffer(2, "late"));
    let parked = ledger.record(buffer(4, "parked"));
    assert!(!ledger.is_pending_through(0), "nothing is released");
    drop(ledger.record(buffer(1, "early")));
    assert!(ledger.is_pending_through(0));
    let first = ledger.advance_epoch();
    drop(late);
    let _span = ledger.recording();
    drop(parked);
    assert!(ledger.is_pending_through(first.epoch), "closed, not done");
    ledger.complete_through(first.epoch);
    assert!(!ledger.is_pending_through(first.epoch));
    assert!(ledger.is_pending_through(first.epoch + 1));
}

#[test]
fn an_epoch_with_no_release_needs_no_completion() {
    let ledger = Arc::new(Ledger::new());
    let held = ledger.record(buffer(4, "held"));
    let closed = ledger.advance_epoch();
    assert!(!closed.has_releases);
    assert_eq!(ledger.current_epoch(), 1);
    // A release only marks the epoch it happened in.
    drop(held);
    assert!(ledger.advance_epoch().has_releases);
    assert!(!ledger.advance_epoch().has_releases);
}

#[test]
fn completion_order_does_not_matter() {
    let ledger = Arc::new(Ledger::new());
    drop(ledger.record(buffer(1, "a")));
    let first = ledger.advance_epoch();
    drop(ledger.record(buffer(2, "b")));
    let second = ledger.advance_epoch();
    // A later completion implies the earlier work finished too.
    assert_eq!(ledger.complete_through(second.epoch), 2);
    assert_eq!(ledger.complete_through(first.epoch), 0);
}

#[test]
fn drops_inside_a_recording_span_park_until_it_ends() {
    let ledger = Arc::new(Ledger::new());
    let recorded = ledger.record(buffer(8, "recorded"));
    let outer = ledger.recording();
    let inner = ledger.recording();
    drop(recorded);
    assert_eq!(state_of(&ledger, "recorded"), Some(RowState::PendingFree));
    assert_eq!(ledger.pending_free_count(), 1);
    // An epoch closed before the span ends neither covers nor counts it.
    let early = ledger.advance_epoch();
    assert!(!early.has_releases);
    assert_eq!(ledger.complete_through(early.epoch), 0);
    drop(inner);
    assert_eq!(ledger.complete_through(early.epoch), 0, "spans nest");
    drop(outer);
    assert_eq!(ledger.complete_through(early.epoch), 0);
    // Stamped with the epoch current when the span ended.
    let closed = ledger.advance_epoch();
    assert_eq!(closed.epoch, early.epoch + 1);
    assert!(closed.has_releases);
    assert_eq!(ledger.complete_through(closed.epoch), 1);
    assert_eq!(state_of(&ledger, "recorded"), None);
}

#[test]
fn a_recording_span_parks_only_its_own_threads_drops() {
    let ledger = Arc::new(Ledger::new());
    let elsewhere = ledger.record(buffer(4, "elsewhere"));
    let _span = ledger.recording();
    std::thread::spawn(move || drop(elsewhere)).join().unwrap();
    let closed = ledger.advance_epoch();
    assert!(
        closed.has_releases,
        "another thread's drop is stamped at once"
    );
    assert_eq!(ledger.complete_through(closed.epoch), 1);
}

#[test]
fn entries_released_on_other_threads_land_in_one_ledger() {
    let ledger = Arc::new(Ledger::new());
    let entries: Vec<_> = (0..4)
        .map(|index| {
            let ledger = Arc::clone(&ledger);
            std::thread::spawn(move || ledger.record(buffer(10 + index, "threaded")))
                .join()
                .unwrap()
        })
        .collect();
    assert_eq!(ledger.snapshot().bytes(), 10 + 11 + 12 + 13);
    std::thread::spawn(move || drop(entries)).join().unwrap();
    assert_eq!(ledger.pending_free_count(), 4);
    let closed = ledger.advance_epoch();
    ledger.complete_through(closed.epoch);
    assert_eq!(ledger.snapshot().bytes(), 0);
}

#[test]
fn an_entry_reads_its_claim_and_retags_its_row_lifetime() {
    let ledger = Arc::new(Ledger::new());
    let entry = {
        let _sh = scope(Family::Sh, Lifetime::LevelSet(4));
        ledger.record(buffer(32, "generation"))
    };
    assert_eq!(
        entry.claim(),
        Claim {
            family: Family::Sh,
            lifetime: Lifetime::LevelSet(4),
        }
    );
    entry.set_lifetime(Lifetime::Retiring);
    assert_eq!(entry.claim().lifetime, Lifetime::Retiring);
    let summary = ledger.summary();
    assert_eq!(summary.bytes_of(Family::Sh, Lifetime::Retiring), 32);
    assert_eq!(summary.bytes_of(Family::Sh, Lifetime::LevelSet(4)), 0);
    // A dropped retiring row keeps its tag until its work completes.
    drop(entry);
    let summary = ledger.summary();
    assert_eq!(summary.families[0].pending_free_bytes, 32);
    assert_eq!(summary.families[0].lifetime, Lifetime::Retiring);
    let closed = ledger.advance_epoch();
    ledger.complete_through(closed.epoch);
    assert_eq!(ledger.summary().lifetime_bytes(Lifetime::Retiring), 0);
}

#[test]
fn summary_groups_rows_by_family_and_lifetime_and_lists_unclaimed() {
    let ledger = Arc::new(Ledger::new());
    let _a = {
        let _sh = scope(Family::Sh, Lifetime::LevelSet(1));
        ledger.record(buffer(100, "sh a"))
    };
    let b = {
        let _sh = scope(Family::Sh, Lifetime::LevelSet(1));
        ledger.record(Allocation {
            kind: ResourceKind::Texture,
            bytes: 50,
            bytes_assumed: true,
            label: Some("sh b"),
        })
    };
    let _loose = ledger.record(buffer(7, "loose"));
    drop(b);
    let summary = ledger.summary();
    assert_eq!(summary.bytes(), 157);
    assert_eq!(summary.pending_free_bytes(), 50);
    assert_eq!(
        summary.families[0],
        FamilyRow {
            family: Family::Sh,
            lifetime: Lifetime::LevelSet(1),
            live_bytes: 100,
            pending_free_bytes: 50,
            assumed_bytes: 50,
            rows: 2,
        }
    );
    assert_eq!(summary.family_bytes(Family::Unclaimed), 7);
    assert_eq!(
        summary.unclaimed,
        vec![UnclaimedRow {
            label: "loose".into(),
            kind: ResourceKind::Buffer,
            lifetime: Lifetime::Device,
            bytes: 7,
            state: RowState::Live,
        }]
    );
    assert_eq!(summary.bytes(), ledger.snapshot().bytes());
}

#[test]
fn family_and_lifetime_totals_sum_rows_and_list_every_family() {
    let ledger = Arc::new(Ledger::new());
    let mut entries = Vec::new();
    {
        let _sh = scope(Family::Sh, Lifetime::LevelSet(1));
        entries.push(ledger.record(buffer(100, "sh a")));
        entries.push(ledger.record(buffer(50, "sh b")));
    }
    {
        let _retiring = scope(Family::Sh, Lifetime::Retiring);
        entries.push(ledger.record(buffer(25, "sh old")));
    }
    entries.push(ledger.record(buffer(7, "loose")));
    let snapshot = ledger.snapshot();
    let families = snapshot.family_bytes();
    assert_eq!(families.len(), Family::ALL.len());
    assert!(families.contains(&(Family::Sh, 175)));
    assert!(families.contains(&(Family::Unclaimed, 7)));
    assert!(families.contains(&(Family::Fog, 0)));
    assert_eq!(
        snapshot.lifetime_bytes(),
        vec![
            (Lifetime::Device, 7),
            (Lifetime::LevelSet(1), 150),
            (Lifetime::Retiring, 25),
        ]
    );
    let scope = Scope {
        extent: Extent::Device,
        platform: "dx12".into(),
        build_profile: BuildProfile::DebugAssertions,
    };
    let total = snapshot.total(scope.clone());
    assert_eq!(total.source, Source::Ledger);
    assert_eq!(total.scope, scope);
    assert_eq!(total.amount, Amount::Bytes(182));
}

// A generation asked whether it has left: its bytes read under `retiring`
// from its relabel, stay through its drop until its work completes, and
// always equal what a summary sums from the rows.
#[test]
fn a_retired_generations_bytes_stay_under_retiring_until_its_work_completes() {
    const SET: Lifetime = Lifetime::LevelSet(3);
    let ledger = Arc::new(Ledger::new());
    let (old, new) = {
        let _claim = scope(Family::Lightmap, SET);
        (
            ledger.record(buffer(700, "old")),
            ledger.record(buffer(900, "new")),
        )
    };
    let held = |lifetime| {
        let bytes = ledger.lifetime_bytes(lifetime);
        assert_eq!(bytes, ledger.summary().lifetime_bytes(lifetime));
        bytes
    };
    assert_eq!((held(SET), held(Lifetime::Retiring)), (1_600, 0));

    old.set_lifetime(Lifetime::Retiring);
    old.set_lifetime(Lifetime::Retiring);
    assert_eq!((held(SET), held(Lifetime::Retiring)), (900, 700));
    drop(old);
    let closed = ledger.advance_epoch();
    assert_eq!(held(Lifetime::Retiring), 700, "its work may still run");
    ledger.complete_through(closed.epoch);
    assert_eq!((held(SET), held(Lifetime::Retiring)), (900, 0));

    drop(new);
    let closed = ledger.advance_epoch();
    ledger.complete_through(closed.epoch);
    assert_eq!(held(SET), 0);
    assert_eq!(ledger.held_bytes(), 0);
}

// One family's share of a level: neither its other families nor the family's
// bytes under another lifetime, and a row counts until its work completes.
#[test]
fn a_familys_bytes_under_a_lifetime_count_until_their_work_completes() {
    const SET: Lifetime = Lifetime::LevelSet(3);
    let ledger = Arc::new(Ledger::new());
    let record = |family, lifetime, bytes| {
        let _claim = scope(family, lifetime);
        ledger.record(buffer(bytes, "row"))
    };
    let dropped = record(Family::Materials, SET, 1);
    let _kept = record(Family::Materials, SET, 10);
    let _other_family = record(Family::Models, SET, 100);
    let _other_level = record(Family::Materials, Lifetime::LevelSet(4), 1_000);
    let held = || ledger.bytes_of(Family::Materials, SET);
    assert_eq!(held(), 11);

    drop(dropped);
    assert_eq!(held(), 11, "its work may still run");
    let closed = ledger.advance_epoch();
    assert_eq!(held(), 11);
    ledger.complete_through(closed.epoch);
    assert_eq!(held(), 10);
}
