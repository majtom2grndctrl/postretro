//! A band pair the renderer refuses while demand moves under its batch: what
//! the controller releases, re-reads, or files
//! (streaming-frame-bounds--lightmap-pool AC 8, 15).
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_loader::{LightmapBlockClass, LightmapDrainOutcome};
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::hold_tests::blocks_of;
use super::*;
use crate::lightmap_streaming::test_fixtures::*;

/// Camera 0's mandatory pairs are installed and block 3, a band block, rides
/// a batch the renderer has yet to answer.
fn band_batch_out() -> Rig {
    let mut rig = Rig::corridor(None);
    let batch = rig
        .portal(0, &[])
        .expect("no batch is outstanding at the start");
    rig.install_all(&batch, headroom(1));
    rig.complete_all();
    // The mandatory pairs install, then block 3 is read into the band room.
    for _ in 0..2 {
        let batch = rig
            .portal(0, &[])
            .expect("the last outcome was applied: no batch is outstanding");
        rig.install_all(&batch, headroom(1));
        rig.complete_all();
    }
    let batch = rig
        .portal(0, &[])
        .expect("the last outcome was applied: no batch is outstanding");
    assert_eq!(blocks_of(&batch), vec![3]);
    rig
}

/// The renderer refuses block 3's band pair, its pool at one block of headroom.
fn refuse_block_3(rig: &mut Rig) {
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            target_units_applied: rig.controller.units_sent(),
            refused: vec![refusal(3)],
            pool: headroom(1),
            ..LightmapDrainOutcome::default()
        })
        .expect("the refusal outcome is valid");
}

// A refused band pair whose block left its targets while its batch was out
// is released, as a deferred one is. Filed, it would sit Refused and indexed
// with no target, counted refused for the rest of the level, since no
// retarget would take it out.
#[test]
fn a_refused_pair_whose_target_left_while_its_batch_was_out_is_released() {
    let mut rig = band_batch_out();
    // Camera 6 untargets 0 to 4 while the batch is out.
    assert!(rig.portal(6, &[]).is_none(), "the batch is outstanding");
    assert_eq!(rig.controller.target(3), None);
    let before = rig.controller.counters();
    refuse_block_3(&mut rig);
    assert_eq!(rig.controller.phase(3), BlockPhase::Absent, "released");
    assert_eq!(rig.controller.refused_blocks, 0, "no refusal filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.departed_reads - before.departed_reads
        ),
        (0, 1),
        "released, not refused"
    );
}

// A refused band pair held only by a non-portal frame, whose baked entry left
// while its batch was out, has no demand left: its slot target is the held
// one, which reads visible, but demand names it no longer. It is released as
// a departed read, not filed Refused for the next retarget to unfile.
#[test]
fn a_refused_held_pair_whose_demand_left_while_its_batch_was_out_is_released() {
    let mut rig = band_batch_out();
    // Camera 6 untargets 0 to 4 as a non-portal frame draws cell 3: the pair
    // in the batch holds it targeted, though no demand names it.
    let path = VisibilityPath::NoPortalsFallback;
    assert!(
        rig.frame(6, path, &VisibleCells::Culled(vec![3])).is_none(),
        "the batch is outstanding"
    );
    let held = rig.controller.target(3).expect("block 3 is held targeted");
    assert_eq!(held.class, LightmapBlockClass::Visible, "held by its pair");
    assert_eq!(
        rig.controller.demand.target(&rig.controller.map, 3),
        None,
        "no demand names block 3"
    );
    let before = rig.controller.counters();
    refuse_block_3(&mut rig);
    assert_eq!(rig.controller.phase(3), BlockPhase::Absent, "released");
    assert_eq!(rig.controller.refused_blocks, 0, "no refusal filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.deferrals - before.deferrals,
            counters.departed_reads - before.departed_reads
        ),
        (0, 0, 1),
        "released, not refused"
    );

    // The next frame has the pair gone, so the held target is dropped.
    rig.frame(6, path, &VisibleCells::Culled(vec![3]))
        .expect("the outcome was applied: no batch is outstanding");
    assert_eq!(rig.controller.target(3), None);
    assert_eq!(rig.controller.phase(3), BlockPhase::Absent);
    assert_eq!(rig.controller.refused_blocks, 0);
}

// A refused band pair whose block became mandatory while its batch was out
// is not filed Refused: the renderer turned away a band target that no
// longer stands. It counts as a deferral. The renderer dropped its payload,
// so it is read again; the next batch carries its new target, and the batch
// after the read offers the pair.
#[test]
fn a_refused_pair_promoted_out_of_the_band_while_its_batch_was_out_is_read_again() {
    let mut rig = band_batch_out();
    // Camera 1 makes block 3 mandatory while the batch is out.
    assert!(rig.portal(1, &[]).is_none(), "the batch is outstanding");
    let promoted = rig.controller.target(3).expect("block 3 is targeted");
    assert_eq!(promoted.class, LightmapBlockClass::Mandatory);
    let before = rig.controller.counters();
    refuse_block_3(&mut rig);
    assert_eq!(
        rig.controller.phase(3),
        BlockPhase::Absent,
        "to be read again"
    );
    assert_eq!(rig.controller.refused_blocks, 0, "no refusal filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.deferrals - before.deferrals,
            counters.departed_reads - before.departed_reads
        ),
        (0, 1, 0),
        "a deferral, not a refusal"
    );

    let batch = rig
        .portal(1, &[])
        .expect("the outcome was applied: no batch is outstanding");
    assert!(
        batch.target_set.contains(&promoted),
        "the next batch carries the new target: {batch:?}"
    );
    assert!(rig.requested_blocks().contains(&3), "block 3 is read again");
    rig.install_all(&batch, headroom(1));
    rig.complete_all();
    let batch = rig
        .portal(1, &[])
        .expect("the outcome was applied: no batch is outstanding");
    assert!(
        blocks_of(&batch).contains(&3),
        "the pair is offered at its new target: {batch:?}"
    );
}

// A band block a portal frame draws while its batch was out is promoted to
// visible through the drawn set, not held by its pair: the pair's refusal
// ends nothing. It counts as a deferral, and is read again at visible.
#[test]
fn a_refused_pair_portal_drawn_while_its_batch_was_out_is_read_again_visible() {
    let mut rig = band_batch_out();
    // A portal frame draws cell 3 while the batch is out.
    assert!(rig.portal(0, &[3]).is_none(), "the batch is outstanding");
    let promoted = rig.controller.target(3).expect("block 3 is targeted");
    assert_eq!(promoted.class, LightmapBlockClass::Visible, "drawn");
    let before = rig.controller.counters();
    refuse_block_3(&mut rig);
    assert_eq!(
        rig.controller.phase(3),
        BlockPhase::Absent,
        "to be read again"
    );
    assert_eq!(rig.controller.refused_blocks, 0, "no refusal filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.deferrals - before.deferrals,
            counters.departed_reads - before.departed_reads
        ),
        (0, 1, 0),
        "a deferral, not a refusal"
    );

    let batch = rig
        .portal(0, &[3])
        .expect("the outcome was applied: no batch is outstanding");
    assert!(
        batch.target_set.contains(&promoted),
        "the next batch carries block 3 at visible: {batch:?}"
    );
    assert!(rig.requested_blocks().contains(&3), "block 3 is read again");
}

// A drawn band block reads visible while it holds a pair, though demand still
// names it band. Refused while its batch was out, it is no promotion: the
// hold ends with the pair, the target reverts to band, and the refusal is
// filed as any band refusal is, with no deferral counted.
#[test]
fn a_refused_band_pair_held_by_a_non_portal_frame_is_filed_refused() {
    let mut rig = band_batch_out();
    // A frame with no portal walk draws cell 3 while the batch is out.
    let path = VisibilityPath::NoPortalsFallback;
    assert!(
        rig.frame(0, path, &VisibleCells::Culled(vec![3])).is_none(),
        "the batch is outstanding"
    );
    let held = rig.controller.target(3).expect("block 3 is targeted");
    assert_eq!(held.class, LightmapBlockClass::Visible, "held by its pair");
    let before = rig.controller.counters();
    refuse_block_3(&mut rig);
    assert_eq!(rig.controller.phase(3), BlockPhase::Refused);
    assert_eq!(rig.controller.refused_blocks, 1, "the refusal is filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.deferrals - before.deferrals,
            counters.departed_reads - before.departed_reads
        ),
        (1, 0, 0),
        "a refusal, not a deferral"
    );

    // The pair is gone, so the next frame reverts the target to band and the
    // refusal stands.
    rig.frame(0, path, &VisibleCells::Culled(vec![3]));
    let target = rig.controller.target(3).expect("block 3 is targeted");
    assert_eq!(target.class, LightmapBlockClass::Band);
    assert_eq!(rig.controller.phase(3), BlockPhase::Refused);
}
