// The ledger store: live rows, pending-free rows stamped with a work-done epoch, and snapshots.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

use serde::{Deserialize, Serialize};

use crate::claim::current_claim;
use crate::peaks::{HeldBytes, LedgerPeaks};
use crate::pool::HighWaterRead;
use crate::row::{Allocation, Claim, Family, Lifetime, ResourceKind, Row};
use crate::total::{Amount, Scope, Source, Total, signed};

/// Thread-safe store of one device's rows.
///
/// Liveness rides epochs. A dropped [`LedgerEntry`] moves its row to
/// pending-free, stamped with the current epoch. The owner closes an epoch
/// after a submit ([`Ledger::advance_epoch`]) and, once the GPU reports all
/// work submitted so far complete, calls [`Ledger::complete_through`] with the
/// closed epoch. A dropped row therefore leaves at the first completion after
/// its drop, never before.
///
/// A thread that records GPU work and submits it later holds a
/// [`RecordingGuard`] across both. Its drops park until the guard ends,
/// just after its submit, and are stamped then: a completion for an epoch
/// closed elsewhere in between cannot cover the late submit, so it cannot
/// free them.
#[derive(Debug, Default)]
pub struct Ledger {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    epoch: u64,
    /// Rows released while `epoch` is current: no completion covers them yet.
    released_this_epoch: usize,
    next_id: u64,
    live: BTreeMap<u64, Row>,
    pending: Vec<Pending>,
    /// Threads holding a [`RecordingGuard`], with their nesting depth.
    recording: Vec<(ThreadId, u32)>,
    /// Rows dropped on a recording thread: no epoch yet, stamped when the
    /// thread's guard ends.
    parked: Vec<Parked>,
    /// Bytes every row holds, and their peaks since the window baseline.
    held: HeldBytes,
}

#[derive(Debug)]
struct Parked {
    id: u64,
    thread: ThreadId,
    row: Row,
}

#[derive(Debug)]
struct Pending {
    id: u64,
    epoch: u64,
    row: Row,
}

/// The epoch an [`Ledger::advance_epoch`] call closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosedEpoch {
    pub epoch: u64,
    /// Whether any row was released during it. Only then does the owner
    /// need a completion for it: an epoch with no releases has nothing to
    /// free, and skipping it keeps a steady-state frame allocation-free.
    pub has_releases: bool,
}

impl Ledger {
    pub fn new() -> Ledger {
        Ledger::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic elsewhere must not turn every later drop into a second
        // panic: the rows stay consistent across any single operation.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a resource under the claim open on this thread, or under
    /// [`Claim::UNCLAIMED`] when none is.
    pub fn record(self: &Arc<Self>, allocation: Allocation<'_>) -> LedgerEntry {
        self.record_claimed(current_claim().unwrap_or(Claim::UNCLAIMED), allocation)
    }

    /// Records a resource under an explicit claim, whatever scope is open.
    pub fn record_claimed(
        self: &Arc<Self>,
        claim: Claim,
        allocation: Allocation<'_>,
    ) -> LedgerEntry {
        let row = Row::new(claim, allocation);
        let mut state = self.state();
        let id = state.next_id;
        state.next_id += 1;
        state.held.add(row.family, row.bytes);
        state.live.insert(id, row);
        LedgerEntry {
            ledger: Arc::clone(self),
            id,
        }
    }

    /// The claim a live row was recorded (or last re-tagged) under.
    fn claim_of(&self, id: u64) -> Option<Claim> {
        self.state().live.get(&id).map(|row| Claim {
            family: row.family,
            lifetime: row.lifetime,
        })
    }

    /// Moves a live row to `lifetime`: a pool generation that starts retiring
    /// re-tags its rows `retiring`.
    fn retag(&self, id: u64, lifetime: Lifetime) {
        if let Some(row) = self.state().live.get_mut(&id) {
            row.lifetime = lifetime;
        }
    }

    fn release(&self, id: u64) {
        let mut state = self.state();
        let Some(row) = state.live.remove(&id) else {
            return;
        };
        if !state.recording.is_empty() {
            let thread = thread::current().id();
            if state.recording.iter().any(|(holder, _)| *holder == thread) {
                state.parked.push(Parked { id, thread, row });
                return;
            }
        }
        let epoch = state.epoch;
        state.pending.push(Pending { id, epoch, row });
        state.released_this_epoch += 1;
    }

    /// Opens a recording span on this thread, held until just after the
    /// submit of what it records. Drops on this thread while any span is
    /// open park, and are stamped with the epoch current when the outermost
    /// span ends. Spans nest.
    pub fn recording(self: &Arc<Self>) -> RecordingGuard {
        let thread = thread::current().id();
        let mut state = self.state();
        match state
            .recording
            .iter_mut()
            .find(|(holder, _)| *holder == thread)
        {
            Some((_, depth)) => *depth += 1,
            None => state.recording.push((thread, 1)),
        }
        RecordingGuard {
            ledger: Arc::clone(self),
            thread,
            _not_send: PhantomData,
        }
    }

    fn end_recording(&self, thread: ThreadId) {
        let mut state = self.state();
        let Some(index) = state
            .recording
            .iter()
            .position(|(holder, _)| *holder == thread)
        else {
            return;
        };
        state.recording[index].1 -= 1;
        if state.recording[index].1 > 0 {
            return;
        }
        state.recording.swap_remove(index);
        let epoch = state.epoch;
        let State {
            parked,
            pending,
            released_this_epoch,
            ..
        } = &mut *state;
        let before = pending.len();
        let mut index = 0;
        while index < parked.len() {
            if parked[index].thread == thread {
                let Parked { id, row, .. } = parked.swap_remove(index);
                pending.push(Pending { id, epoch, row });
            } else {
                index += 1;
            }
        }
        *released_this_epoch += pending.len() - before;
    }

    /// The epoch a release made now would be stamped with.
    pub fn current_epoch(&self) -> u64 {
        self.state().epoch
    }

    /// Closes the current epoch and opens the next. Call after a submit;
    /// when the result has releases, arrange for
    /// [`Self::complete_through`]`(closed.epoch)` once all work submitted so
    /// far completes.
    pub fn advance_epoch(&self) -> ClosedEpoch {
        let mut state = self.state();
        let closed = ClosedEpoch {
            epoch: state.epoch,
            has_releases: state.released_this_epoch > 0,
        };
        state.epoch += 1;
        state.released_this_epoch = 0;
        closed
    }

    /// Removes every pending-free row released in `epoch` or earlier: the GPU
    /// work that could still use them has completed. Returns how many left.
    pub fn complete_through(&self, epoch: u64) -> usize {
        let mut state = self.state();
        let State { pending, held, .. } = &mut *state;
        let before = pending.len();
        pending.retain(|pending| {
            let keep = pending.epoch > epoch;
            if !keep {
                held.remove(pending.row.family, pending.row.bytes);
            }
            keep
        });
        before - pending.len()
    }

    /// Requested bytes every row holds now, live and pending-free.
    pub fn held_bytes(&self) -> u64 {
        self.state().held.total()
    }

    /// Rows released and not yet completed, parked ones included.
    pub fn pending_free_count(&self) -> usize {
        let state = self.state();
        state.pending.len() + state.parked.len()
    }

    /// Rows summed by family and lifetime under one lock, with the
    /// `unclaimed` rows listed by label and the peaks peeked. Copies no row,
    /// so a reader can ask for it on demand.
    pub fn summary(&self) -> LedgerSummary {
        self.summary_with(HighWaterRead::Peek)
    }

    /// [`Self::summary`], the peaks read as `read` asks: only the playback
    /// window snapshot takes a window and moves their baseline.
    pub fn summary_with(&self, read: HighWaterRead) -> LedgerSummary {
        let mut state = self.state();
        let peaks = state.held.read(read);
        let mut groups: BTreeMap<(Family, Lifetime), FamilyRow> = BTreeMap::new();
        let mut unclaimed = Vec::new();
        let rows = state
            .live
            .values()
            .map(|row| (row, RowState::Live))
            .chain(
                state
                    .pending
                    .iter()
                    .map(|pending| (&pending.row, RowState::PendingFree)),
            )
            .chain(
                state
                    .parked
                    .iter()
                    .map(|parked| (&parked.row, RowState::PendingFree)),
            );
        for (row, row_state) in rows {
            let group = groups
                .entry((row.family, row.lifetime))
                .or_insert_with(|| FamilyRow {
                    family: row.family,
                    lifetime: row.lifetime,
                    live_bytes: 0,
                    pending_free_bytes: 0,
                    assumed_bytes: 0,
                    rows: 0,
                });
            match row_state {
                RowState::Live => group.live_bytes += row.bytes,
                RowState::PendingFree => group.pending_free_bytes += row.bytes,
            }
            if row.bytes_assumed {
                group.assumed_bytes += row.bytes;
            }
            group.rows += 1;
            if row.family == Family::Unclaimed {
                unclaimed.push(UnclaimedRow {
                    label: row.label.as_deref().unwrap_or("").to_owned(),
                    kind: row.kind,
                    lifetime: row.lifetime,
                    bytes: row.bytes,
                    state: row_state,
                });
            }
        }
        LedgerSummary {
            epoch: state.epoch,
            families: groups.into_values().collect(),
            unclaimed,
            peaks,
        }
    }

    /// Every row, live and pending-free, in creation order.
    pub fn snapshot(&self) -> LedgerSnapshot {
        let state = self.state();
        let mut rows: Vec<(u64, SnapshotRow)> = state
            .live
            .iter()
            .map(|(id, row)| {
                (
                    *id,
                    SnapshotRow {
                        row: row.clone(),
                        state: RowState::Live,
                    },
                )
            })
            .chain(state.pending.iter().map(|pending| {
                (
                    pending.id,
                    SnapshotRow {
                        row: pending.row.clone(),
                        state: RowState::PendingFree,
                    },
                )
            }))
            .chain(state.parked.iter().map(|parked| {
                (
                    parked.id,
                    SnapshotRow {
                        row: parked.row.clone(),
                        state: RowState::PendingFree,
                    },
                )
            }))
            .collect();
        let epoch = state.epoch;
        drop(state);
        rows.sort_unstable_by_key(|(id, _)| *id);
        LedgerSnapshot {
            epoch,
            rows: rows.into_iter().map(|(_, row)| row).collect(),
        }
    }
}

/// One recorded resource. Dropping it moves the row to pending-free; hold it
/// exactly as long as the resource it stands for.
#[derive(Debug)]
pub struct LedgerEntry {
    ledger: Arc<Ledger>,
    id: u64,
}

impl LedgerEntry {
    pub fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    /// The family and lifetime this resource is charged to now. A growth
    /// that replaces it opens this claim, so the replacement lands where the
    /// generation it replaces did.
    pub fn claim(&self) -> Claim {
        self.ledger
            .claim_of(self.id)
            .expect("a live entry's row is live")
    }

    /// Re-tags this resource's row: a pool generation moving into retirement
    /// sets `retiring`.
    pub fn set_lifetime(&self, lifetime: Lifetime) {
        self.ledger.retag(self.id, lifetime);
    }
}

impl Drop for LedgerEntry {
    fn drop(&mut self) {
        self.ledger.release(self.id);
    }
}

/// A recording span on one thread: see [`Ledger::recording`]. Ending it (by
/// drop) stamps the thread's parked drops with the then-current epoch.
#[derive(Debug)]
#[must_use = "a recording span ends when its guard drops"]
pub struct RecordingGuard {
    ledger: Arc<Ledger>,
    thread: ThreadId,
    // The span belongs to the thread that opened it.
    _not_send: PhantomData<*const ()>,
}

impl Drop for RecordingGuard {
    fn drop(&mut self) {
        self.ledger.end_recording(self.thread);
    }
}

/// One family and lifetime's rows, summed: what a memory snapshot reports.
/// Pending-free bytes still hold memory and count in the family's total.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyRow {
    pub family: Family,
    pub lifetime: Lifetime,
    pub live_bytes: u64,
    pub pending_free_bytes: u64,
    /// The share of both whose size rests on a stated assumption.
    pub assumed_bytes: u64,
    pub rows: u64,
}

impl FamilyRow {
    /// Live and pending-free bytes: what the family holds now.
    pub fn bytes(&self) -> u64 {
        self.live_bytes + self.pending_free_bytes
    }
}

/// A resource no family claimed, by its label, so a reader can name the
/// owner that forgot to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnclaimedRow {
    pub label: String,
    pub kind: ResourceKind,
    pub lifetime: Lifetime,
    pub bytes: u64,
    pub state: RowState,
}

/// [`Ledger::summary`]: rows by family and lifetime, in family then
/// lifetime order, the `unclaimed` rows one by one, and the peaks since the
/// window baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerSummary {
    pub epoch: u64,
    pub families: Vec<FamilyRow>,
    pub unclaimed: Vec<UnclaimedRow>,
    pub peaks: LedgerPeaks,
}

impl LedgerSummary {
    /// Every row's bytes, live and pending-free.
    pub fn bytes(&self) -> u64 {
        self.families.iter().map(FamilyRow::bytes).sum()
    }

    pub fn pending_free_bytes(&self) -> u64 {
        self.families.iter().map(|row| row.pending_free_bytes).sum()
    }

    /// Bytes held under `family`, every lifetime.
    pub fn family_bytes(&self, family: Family) -> u64 {
        self.families
            .iter()
            .filter(|row| row.family == family)
            .map(FamilyRow::bytes)
            .sum()
    }

    /// Bytes held under `family` and `lifetime`.
    pub fn bytes_of(&self, family: Family, lifetime: Lifetime) -> u64 {
        self.families
            .iter()
            .filter(|row| row.family == family && row.lifetime == lifetime)
            .map(FamilyRow::bytes)
            .sum()
    }

    /// Bytes held under `lifetime`, every family.
    pub fn lifetime_bytes(&self, lifetime: Lifetime) -> u64 {
        self.families
            .iter()
            .filter(|row| row.lifetime == lifetime)
            .map(FamilyRow::bytes)
            .sum()
    }
}

/// Whether a row's resource is still held, or dropped and waiting on GPU work.
/// Rows parked by a recording span read as pending-free.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    Live,
    PendingFree,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotRow {
    pub row: Row,
    pub state: RowState,
}

/// A copy of a ledger's rows at one moment. Pending-free rows still hold
/// memory, so they count in every total; `pending_free_bytes` names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerSnapshot {
    pub epoch: u64,
    pub rows: Vec<SnapshotRow>,
}

impl LedgerSnapshot {
    /// Bytes of every row, live and pending-free.
    pub fn bytes(&self) -> u64 {
        self.rows.iter().map(|row| row.row.bytes).sum()
    }

    /// Bytes of rows dropped and waiting on GPU work.
    pub fn pending_free_bytes(&self) -> u64 {
        self.rows
            .iter()
            .filter(|row| row.state == RowState::PendingFree)
            .map(|row| row.row.bytes)
            .sum()
    }

    /// Bytes per family, every family listed in [`Family::ALL`] order, zero
    /// rows included.
    pub fn family_bytes(&self) -> Vec<(Family, u64)> {
        Family::ALL
            .iter()
            .map(|family| {
                let bytes = self
                    .rows
                    .iter()
                    .filter(|row| row.row.family == *family)
                    .map(|row| row.row.bytes)
                    .sum();
                (*family, bytes)
            })
            .collect()
    }

    /// Bytes per lifetime present in the snapshot, in lifetime order.
    pub fn lifetime_bytes(&self) -> Vec<(Lifetime, u64)> {
        let mut totals: BTreeMap<Lifetime, u64> = BTreeMap::new();
        for row in &self.rows {
            *totals.entry(row.row.lifetime).or_default() += row.row.bytes;
        }
        totals.into_iter().collect()
    }

    /// The ledger total: requested bytes, scoped by the caller (the device,
    /// its backend and the build profile).
    pub fn total(&self, scope: Scope) -> Total {
        Total {
            source: Source::Ledger,
            scope,
            amount: Amount::Bytes(signed(self.bytes())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::scope;
    use crate::row::ResourceKind;
    use crate::total::{BuildProfile, Extent};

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
}
