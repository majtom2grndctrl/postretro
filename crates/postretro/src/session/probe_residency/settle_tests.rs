//! The probes' settle answer over a real streamed PRL, through the level's
//! one issuer and drain: reveal waits for the settle set, a drawn probe past
//! the pool counts as settled, all-resident and declined levels answer not
//! streamed, a probe placed but not landed never settles, and what a drain
//! lands switches from settled to fading exactly at the commit.
//! See: context/lib/boot_sequence.md §1 (Settling) · context/lib/rendering_pipeline.md §4

use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;
use postretro_render_cpu::reflection_probe_pool::{PROBE_INSTALL_SETTLED_TIME, ProbePoolWrite};
use postretro_renderer::ReflectionProbeDrainError;
use postretro_test_log_capture::LogCapture;
use postretro_visibility::VisibleCells;

use super::test_fixture::PROBES;
use super::tests::{Harness, set_entries};
use crate::session::level_streaming::settle::ResourceSettle;
use crate::session::level_streaming::test_fixture::RunningLoad;

// Before its first demand update the probe session answers not yet
// asked; the settle pose's set then holds the entry until every probe of it
// is resident, each installed settled, and the set's size is what the
// Settling line's peak reads.
#[test]
fn the_probe_settle_answer_waits_for_the_settle_set_then_settles() {
    let mut harness = Harness::new(5, 11);
    assert_eq!(harness.level.probe_settle(), ResourceSettle::NotAsked);
    assert_eq!(harness.level.probe_settle_set_size(), None);

    // Reads go out at the end of the first drain: nothing is resident yet.
    harness.frame(2, true);
    let set = harness
        .level
        .probe_settle_set_size()
        .expect("demand derived");
    assert!(set > 0);
    assert_eq!(harness.level.probe_settle(), ResourceSettle::Unsettled(set));

    harness.run_until(2, true, "the settle set resident", |h| {
        h.level.probe_settle() == ResourceSettle::Settled
    });
    let controller = harness.probe().controller();
    let settle_set = controller.settle_set(Water);
    assert_eq!(settle_set.len(), set);
    assert!(
        settle_set
            .iter()
            .all(|&probe| controller.is_landed(Water, probe))
    );
    assert!(
        set_entries(&harness.pools).all(|(_, installed)| installed == PROBE_INSTALL_SETTLED_TIME),
        "probes installed while settling draw at full weight on the commit frame"
    );
}

/// Settles at camera cell 0, whose fit set is probes 0..=2, seeing every
/// cell, in a three-slot pool; returns the resident and refused probes.
fn settle_past_the_pool(set: u64) -> (Harness, Vec<u32>, Vec<u32>) {
    let mut harness = Harness::new(2, set);
    assert_eq!(harness.slots, 3);
    let every_cell = || VisibleCells::Culled((0..PROBES).collect());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while harness.level.probe_settle() != ResourceSettle::Settled {
        assert!(std::time::Instant::now() < deadline, "never settled");
        harness.time += 0.001;
        harness.frame_seeing(0, every_cell(), true);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let resident = harness.resident();
    let refused = harness.probe().controller().refused(Water);
    (harness, resident, refused)
}

// The pose draws all five probes into three slots. The
// camera cell's fit set takes the slots; only the drawn probes outside it
// are refused, and they count as settled, so the entry does not wait out
// the timeout; the refusal logs once; no mandatory probe is evicted for a
// refused one; and the same probes are refused on every run at that pose.
#[test]
fn a_drawn_probe_past_its_pool_counts_as_settled_and_only_probes_outside_the_fit_set_are_refused() {
    let capture = LogCapture::start();
    let (harness, resident, refused) = settle_past_the_pool(12);
    assert_eq!(resident, [0, 1, 2], "the fit set takes the slots first");
    assert_eq!(refused, [3, 4], "only drawn probes outside the fit set");
    assert_eq!(
        harness.level.probe_settle_set_size(),
        Some(PROBES as usize),
        "the refused probes stay in the settle set"
    );
    capture.assert_logged_once(
        log::Level::Warn,
        "drawn probe(s) outside camera cell 0's fit set; they draw unbound",
    );
    assert!(
        !harness
            .pools
            .journal
            .iter()
            .any(|written| matches!(written.write, ProbePoolWrite::ClearEntry { .. })),
        "no mandatory probe evicted"
    );
    let (_, again_resident, again_refused) = settle_past_the_pool(13);
    assert_eq!((again_resident, again_refused), (resident, refused));
}

// A level whose probes do not stream (all-resident: no session) and
// one that declined probe streaming both answer not streamed, so neither
// holds the entry.
#[test]
fn all_resident_and_declined_levels_answer_not_streamed() {
    let all_resident = RunningLoad::default();
    assert_eq!(all_resident.probe_settle(), ResourceSettle::NotStreamed);
    assert_eq!(all_resident.probe_settle_set_size(), None);

    let mut harness = Harness::new(5, 14);
    harness.pools.refuse_next = Some(ReflectionProbeDrainError::NotStreaming);
    harness.run_until(2, true, "the decline", |h| h.level.probe().is_none());
    assert_eq!(harness.level.probe_settle(), ResourceSettle::NotStreamed);
}

// AC 34 (P17): with every settle-set probe placed and its batch held back,
// the settle answer stays unsettled by the whole set; once they land it
// settles in that drain, each entry at full weight.
#[test]
fn probes_placed_and_not_landed_never_settle_the_level() {
    let mut harness = Harness::new(5, 51);
    harness.pools.held = true;
    harness.run_until(2, true, "every probe placed", |h| {
        h.planned().len() == PROBES as usize
    });
    let set = harness.level.probe_settle_set_size().unwrap();
    assert!(set > 0);
    for _ in 0..5 {
        harness.time += 0.001;
        harness.frame(2, true);
        assert_eq!(harness.level.probe_settle(), ResourceSettle::Unsettled(set));
    }
    harness.pools.held = false;
    harness.time += 0.001;
    harness.frame(2, true);
    assert_eq!(harness.level.probe_settle(), ResourceSettle::Settled);
    assert_eq!(set_entries(&harness.pools).count(), PROBES as usize);
    assert!(
        set_entries(&harness.pools).all(|(_, installed)| installed == PROBE_INSTALL_SETTLED_TIME),
        "full weight on the commit frame"
    );
}

// AC 35 (P27): a probe placed while settling whose batch lands after the
// timeout revealed the level fades in from the drain that landed it, never
// drawn at full weight.
#[test]
fn a_probe_placed_while_settling_and_landed_after_reveal_fades_in() {
    let mut harness = Harness::new(5, 52);
    harness.pools.held = true;
    harness.run_until(2, true, "every probe placed", |h| {
        h.planned().len() == PROBES as usize
    });
    // The timeout reveals the level; a few frames later the stream catches up.
    harness.time += 30.0;
    harness.frame(2, false);
    assert!(harness.resident().is_empty());
    harness.pools.held = false;
    let mut frame_times = std::collections::BTreeMap::new();
    while harness.resident().len() < PROBES as usize {
        harness.time += 1.0 / 60.0;
        harness.frame(2, false);
        frame_times.insert(harness.pools.drains, harness.time as f32);
        assert!(frame_times.len() <= PROBES as usize, "one batch a drain");
    }
    let mut landings = 0;
    for written in &harness.pools.journal {
        if let ProbePoolWrite::SetEntry { entry, .. } = written.write {
            assert_eq!(entry.installed, frame_times[&written.drain]);
            landings += 1;
        }
    }
    assert_eq!(landings, PROBES as usize);
}

// Every probe a settling frame lands draws at full weight; the
// first frame that is not settling (the commit frame runs as Running) and
// every frame after it land probes fading from their own scene clock, so a
// probe landing on the commit frame fades in from 0 there.
#[test]
fn the_drain_switches_from_settled_to_fading_installs_exactly_at_reveal() {
    let mut harness = Harness::new(5, 15);
    harness.run_until(0, true, "cell 0 settled", |h| {
        h.level.probe_settle() == ResourceSettle::Settled
    });
    let settled_writes = harness.pools.journal.len();
    assert!(
        set_entries(&harness.pools).all(|(_, installed)| installed == PROBE_INSTALL_SETTLED_TIME)
    );

    // The commit frame and the frames after it: play, at cell 4.
    harness.time += 1.0;
    let mut frame_times = std::collections::BTreeMap::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !harness.resident().contains(&4) {
        assert!(
            std::time::Instant::now() < deadline,
            "probe 4 never installed"
        );
        harness.frame(4, false);
        frame_times.insert(harness.pools.drains, harness.time as f32);
        harness.time += 1.0 / 60.0;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let played: Vec<_> = harness.pools.journal[settled_writes..]
        .iter()
        .filter_map(|written| match written.write {
            ProbePoolWrite::SetEntry { entry, .. } => Some((written.drain, entry.installed)),
            _ => None,
        })
        .collect();
    assert!(!played.is_empty());
    for (drain, installed) in played {
        assert_eq!(
            installed, frame_times[&drain],
            "a probe landed in play starts its fade on its landing frame"
        );
    }
}
