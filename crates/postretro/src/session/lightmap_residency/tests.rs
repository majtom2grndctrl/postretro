//! Lightmap session proofs: the parked renderer batch, preload and settling.
//! See: context/lib/testing_guide.md

use std::sync::Arc;

use postretro_level_loader::LightmapDrainOutcome;
use postretro_visibility::VisibleCells;

use super::*;
use crate::lightmap_streaming::test_fixtures::*;
use crate::streaming::load::LoadRank;
use crate::streaming::shared_drain::SharedDrain;

fn drain_once(session: &mut LightmapStreamingSession, set: &CellResidencySetSection) {
    let visible = VisibleCells::Culled(Vec::new());
    let mut drain = SharedDrain::default();
    drain.begin();
    session
        .begin_drain(
            DemandFrame {
                lead: crate::streaming::cell_demand::DEFAULT_LEAD,
                residency_set: set,
                camera_cell: 0,
                path: PORTAL,
                visible_cells: &visible,
                main_view_cells: None,
            },
            false,
            false,
            &mut drain.offers(LoadRank::Running),
        )
        .unwrap();
    drain.admit().unwrap();
    session
        .finish_drain(drain.share(LoadRank::Running), false)
        .unwrap();
}

// The frame's batch waits in the session for the renderer;
// while it waits, later frames build no further batch, and the deltas they
// accumulate ride the first batch after the outcome returns.
#[test]
fn parked_batch_holds_later_batches_until_the_renderer_returns_its_outcome() {
    let source = TestBlockSource::new(corridor_blocks(64, true));
    let set = corridor_set();
    let mut session = LightmapStreamingSession::with_source(
        Arc::clone(&source) as Arc<dyn LightmapBlockSource>,
        &set,
        None,
    )
    .unwrap();

    drain_once(&mut session, &set);
    let reset = session
        .parked_batch()
        .unwrap()
        .target_reset
        .clone()
        .unwrap();
    assert_eq!(reset.len(), 5, "camera 0: three mandatory, two band");
    for _ in 0..3 {
        drain_once(&mut session, &set);
    }
    let first = session.take_drain_batch_for_renderer().unwrap();
    assert!(first.target_reset.is_some());
    drain_once(&mut session, &set);
    assert!(
        session.parked_batch().is_none(),
        "outcome still outstanding"
    );

    session
        .apply_outcome(LightmapDrainOutcome {
            target_units_applied: session.controller().units_sent(),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    drain_once(&mut session, &set);
    let second = session.take_drain_batch_for_renderer().unwrap();
    assert!(second.target_reset.is_none());
    assert!(second.target_set.is_empty() && second.target_remove.is_empty());
    assert!(
        session
            .apply_outcome(LightmapDrainOutcome::default())
            .is_ok()
    );
    assert!(
        session
            .apply_outcome(LightmapDrainOutcome::default())
            .is_err(),
        "an outcome needs an outstanding batch"
    );
    assert_eq!(session.ledger().in_memory_bytes(), 0);
}

// A synchronous preload through the session, approximating a settled entry:
// the renderer's drain installs the camera cell's mandatory set in one batch,
// the outcome is applied, and the session then drains frames as usual.
#[test]
fn session_preload_installs_the_spawn_set_through_one_renderer_drain() {
    let source = TestBlockSource::new(corridor_blocks(64, true));
    let set = corridor_set();
    let mut session = LightmapStreamingSession::with_source(
        Arc::clone(&source) as Arc<dyn LightmapBlockSource>,
        &set,
        None,
    )
    .unwrap();
    let mut model = pool_model(&source);
    session.update_camera_set(&set, 2);
    let mut drains = 0;

    let summary = session
        .preload(&[], |batch| {
            drains += 1;
            Ok(model_drain(&mut model, batch))
        })
        .unwrap();

    assert_eq!(drains, 1, "install time is not frame time: one batch");
    assert_eq!((summary.reads.pairs, summary.installed), (5, 5));
    assert_eq!((summary.deferred, summary.failed_installs), (0, 0));
    assert_eq!(
        summary.reads.bytes,
        5 * 2 * 64,
        "both 64-byte halves of five pairs"
    );
    assert!(session.settled());
    assert!((0..5).all(|block| model.is_resident(block)));

    drain_once(&mut session, &set);
    assert!(
        session.parked_batch().is_some(),
        "the first frame drains after the preload's outcome"
    );
}

// Settling presents nothing: its drawn blocks, cold or not, count no
// lightmap visible miss. The first frame after reveal counts them.
#[test]
fn settling_frames_count_no_lightmap_visible_miss() {
    let source = TestBlockSource::new(corridor_blocks(64, true));
    let set = corridor_set();
    let mut session = LightmapStreamingSession::with_source(
        Arc::clone(&source) as Arc<dyn LightmapBlockSource>,
        &set,
        None,
    )
    .unwrap();
    let visible = VisibleCells::Culled(vec![0, 5]);
    let frame = |settling: bool, session: &mut LightmapStreamingSession| {
        let mut drain = SharedDrain::default();
        drain.begin();
        session
            .begin_drain(
                DemandFrame {
                    lead: crate::streaming::cell_demand::DEFAULT_LEAD,
                    residency_set: &set,
                    camera_cell: 0,
                    path: PORTAL,
                    visible_cells: &visible,
                    main_view_cells: None,
                },
                settling,
                settling,
                &mut drain.offers(LoadRank::Running),
            )
            .unwrap();
        drain.admit().unwrap();
        session
            .finish_drain(drain.share(LoadRank::Running), settling)
            .unwrap();
        session.refresh_diagnostics(None);
    };
    frame(true, &mut session);
    assert_eq!(session.controller().counters().drawn_not_resident, 0);
    // The parked batch returns before the next frame drains.
    session
        .take_drain_batch_for_renderer()
        .expect("the settling frame parks a batch");
    session
        .apply_outcome(LightmapDrainOutcome {
            target_units_applied: session.controller().units_sent(),
            pool: headroom(8),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    frame(false, &mut session);
    assert_eq!(
        session.controller().counters().drawn_not_resident,
        2,
        "the first presented frame counts both cold drawn blocks"
    );
}

/// One entry drain over a level of more blocks than a play drain's reset
/// slice, every block drawn: the first batch's target reset.
fn entry_reset_of_an_oversized_level(settling: bool, lifted: bool) -> (usize, usize) {
    use crate::lightmap_streaming::controller::TARGET_UNITS_PER_DRAIN;

    // `TARGET_UNITS_PER_DRAIN + 1` cells in a row, cell c owning block c and
    // baking only itself, so every block is targeted once drawn.
    let blocks_total = TARGET_UNITS_PER_DRAIN as u32 + 1;
    let rows: Vec<(u32, u32, u32)> = (0..blocks_total).map(|cell| (cell, cell, 0)).collect();
    let blocks = (0..blocks_total)
        .map(|block| BlockSpec::standard(block, block, 64, true))
        .collect();
    let set = residency_set(blocks_total, &rows, 32);
    let source = TestBlockSource::new(blocks);
    let mut session = LightmapStreamingSession::with_source(
        Arc::clone(&source) as Arc<dyn LightmapBlockSource>,
        &set,
        None,
    )
    .unwrap();
    let visible = VisibleCells::Culled((0..blocks_total).collect());
    let mut drain = SharedDrain::default();
    drain.begin();
    session
        .begin_drain(
            DemandFrame {
                lead: crate::streaming::cell_demand::DEFAULT_LEAD,
                residency_set: &set,
                camera_cell: 0,
                path: PORTAL,
                visible_cells: &visible,
                main_view_cells: None,
            },
            settling,
            lifted,
            &mut drain.offers(LoadRank::Running),
        )
        .unwrap();
    drain.admit().unwrap();
    session
        .finish_drain(drain.share(LoadRank::Running), lifted)
        .unwrap();
    let reset = session
        .take_drain_batch_for_renderer()
        .expect("the drain parks the generation's first batch")
        .target_reset
        .expect("the first batch carries the target reset");
    (reset.len(), blocks_total as usize)
}

// The session hands the frame's settling flag to the controller: a level
// entry's reset reaches the renderer whole, so it reserves the entry's room
// in one pass.
#[test]
fn a_settling_session_drain_sends_the_whole_target_reset_in_its_first_batch() {
    let (sent, targeted) = entry_reset_of_an_oversized_level(true, true);
    assert_eq!(sent, targeted, "every target rides the first batch");
}

// A play drain slices the same reset, so a hitch-free frame never carries a
// whole level's targets. A settle beside a running level shares its frame, so
// it slices too.
#[test]
fn a_play_session_drain_sends_one_slice_of_the_target_reset_in_its_first_batch() {
    use crate::lightmap_streaming::controller::TARGET_UNITS_PER_DRAIN;

    for settling in [false, true] {
        let (sent, targeted) = entry_reset_of_an_oversized_level(settling, false);
        assert!(targeted > TARGET_UNITS_PER_DRAIN);
        assert_eq!(sent, TARGET_UNITS_PER_DRAIN, "settling: {settling}");
    }
}
