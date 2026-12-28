//! The planar mirror's own cells as an optional lightmap demand, and the switch
//! between that and demanding them as the main view's.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use postretro_level_loader::{LightmapBlockClass, LightmapDrainOutcome, LightmapTarget};
use postretro_visibility::{VisibilityPath, VisibleCells};

use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::test_fixtures::*;

fn cells(cells: &[u32]) -> VisibleCells {
    VisibleCells::Culled(cells.to_vec())
}

fn target(block: u32, class: LightmapBlockClass, lead: u32) -> Option<LightmapTarget> {
    Some(LightmapTarget { block, class, lead })
}

fn mirror(block: u32) -> Option<LightmapTarget> {
    target(block, LightmapBlockClass::Band, 0)
}

fn visible(block: u32) -> Option<LightmapTarget> {
    target(block, LightmapBlockClass::Visible, 0)
}

/// A frame at camera cell 0, then every pair of its batch installed and every
/// read delivered.
fn step(rig: &mut Rig, drawn: &[u32], room: u64) {
    let batch = rig.portal(0, drawn).expect("no outcome outstanding");
    rig.install_all(&batch, headroom(room));
    rig.complete_all();
}

/// Frames until a drain carries `block`, which the renderer then refuses.
fn refuse(rig: &mut Rig, drawn: &[u32], block: u32) {
    for _ in 0..8 {
        let batch = rig.portal(0, drawn).expect("no outcome outstanding");
        if batch.ready.iter().any(|pair| pair.block == block) {
            let rest = batch.ready.iter().map(|pair| pair.block);
            rig.controller
                .apply_outcome(LightmapDrainOutcome {
                    installed: rest.filter(|&other| other != block).collect(),
                    refused: vec![refusal(block)],
                    target_units_applied: batch.target_units(),
                    pool: headroom(0),
                    ..LightmapDrainOutcome::default()
                })
                .unwrap();
            assert_eq!(rig.controller.phase(block), BlockPhase::Refused);
            rig.complete_all();
            return;
        }
        rig.install_all(&batch, headroom(0));
        rig.complete_all();
    }
    panic!("block {block} never reached a drain");
}

#[test]
fn an_optional_mirrors_blocks_rank_behind_the_main_views_and_ahead_of_the_band() {
    let mut rig = Rig::corridor(None);
    rig.main_view = Some(cells(&[0, 5]));
    // Block 2 is mandatory from cell 0, 4 in its band, 6 in no set of it.
    let batch = rig.portal(0, &[0, 2, 4, 5, 6]).unwrap();
    assert_eq!(
        rig.controller.target(2).unwrap().class,
        LightmapBlockClass::Mandatory
    );
    assert_eq!(rig.controller.target(5), visible(5), "the main view's too");
    assert_eq!(rig.controller.target(6), mirror(6));
    assert_eq!(rig.controller.target(4), mirror(4), "no longer by its lead");
    let band = rig.controller.target(3).unwrap();
    assert!(band.class == LightmapBlockClass::Band && band.lead > 0);
    assert_eq!(rig.requested_blocks()[0], 5);
    // No band headroom at all: the mirror's are asked for all the same.
    rig.install_all(&batch, headroom(0));
    rig.complete_all();
    for _ in 0..4 {
        step(&mut rig, &[0, 2, 4, 5, 6], 0);
    }
    for block in [0, 1, 2, 4, 5, 6] {
        assert_eq!(rig.controller.phase(block), BlockPhase::Installed);
    }
    assert_eq!(rig.controller.phase(3), BlockPhase::Absent);
}

#[test]
fn a_refused_optional_mirror_block_is_a_miss_of_its_own_and_is_not_read_again() {
    let mut rig = Rig::corridor(None);
    rig.main_view = Some(cells(&[0]));
    refuse(&mut rig, &[0, 5], 5);
    let reads = rig.controller.counters().reads_requested;
    rig.controller.count_visible_misses();
    let before = rig.controller.counters();
    for _ in 0..3 {
        step(&mut rig, &[0, 5], 0);
        rig.controller.count_visible_misses();
    }
    let after = rig.controller.counters();
    assert_eq!(after.mirror_misses - before.mirror_misses, 3);
    assert_eq!(after.drawn_not_resident, before.drawn_not_resident);
    assert_eq!(after.last_frame_drawn_not_resident, 0);
    assert_eq!(after.miss_buckets, before.miss_buckets);
    assert_eq!(after.reads_requested, reads, "refused, and left alone");

    // Demanded as any drawn block again, it is read, and missed as one.
    rig.main_view = None;
    rig.portal(0, &[0, 5]);
    rig.controller.count_visible_misses();
    assert_eq!(rig.controller.target(5), visible(5));
    assert_eq!(rig.requested_blocks(), [5]);
    let counters = rig.controller.counters();
    assert_eq!(counters.last_frame_drawn_not_resident, 1);
    assert_eq!(counters.mirror_misses, after.mirror_misses);
}

#[test]
fn a_refused_mirror_block_is_read_again_once_a_band_block_may_make_way() {
    let mut rig = Rig::corridor(None);
    rig.main_view = Some(cells(&[1]));
    // From cell 1, blocks 0 to 3 are mandatory; from cell 0, block 3 is band.
    let drawn = cells(&[1, 5]);
    for _ in 0..6 {
        let batch = rig.frame(1, PORTAL, &drawn).unwrap();
        let (refused, installed): (Vec<u32>, Vec<u32>) = batch
            .ready
            .iter()
            .map(|pair| pair.block)
            .partition(|&block| block == 5);
        rig.controller
            .apply_outcome(LightmapDrainOutcome {
                installed,
                refused: refused.into_iter().map(refusal).collect(),
                target_units_applied: batch.target_units(),
                pool: headroom(0),
                ..LightmapDrainOutcome::default()
            })
            .unwrap();
        rig.complete_all();
    }
    assert_eq!(rig.controller.phase(3), BlockPhase::Installed);
    assert_eq!(rig.controller.phase(5), BlockPhase::Refused);
    rig.main_view = Some(cells(&[0]));
    rig.portal(0, &[0, 5]);
    assert_eq!(
        rig.controller.target(3).unwrap().class,
        LightmapBlockClass::Band
    );
    assert_eq!(rig.requested_blocks(), [5]);
}

#[test]
fn turning_the_mirror_optional_and_back_keeps_every_pair_and_reads_none_twice() {
    let mut rig = Rig::corridor(None);
    let drawn = [0, 5];
    // Block 5 is settled; 6 joins the view and is being read as it turns.
    for _ in 0..6 {
        step(&mut rig, &drawn, 8);
    }
    let batch = rig.portal(0, &[0, 5, 6]).unwrap();
    rig.install_all(&batch, headroom(8));
    assert_eq!(rig.requested_blocks(), [6]);
    let reads = rig.controller.counters().reads_requested;
    let turns = [
        (Some(cells(&[0])), mirror as fn(u32) -> _),
        (None, visible),
        (Some(cells(&[0])), mirror),
        (None, visible),
    ];
    for (turn, (main_view, wanted)) in turns.into_iter().enumerate() {
        rig.main_view = main_view;
        let batch = rig.portal(0, &[0, 5, 6]).unwrap();
        assert_eq!(rig.controller.target(5), wanted(5), "turn {turn}");
        assert_eq!(rig.controller.target(6), wanted(6), "turn {turn}");
        assert!(batch.target_remove.is_empty(), "turn {turn}");
        rig.install_all(&batch, headroom(8));
        if turn == 1 {
            rig.complete_all();
        }
    }
    step(&mut rig, &[0, 5, 6], 8);
    for block in [0, 1, 2, 3, 4, 5, 6] {
        assert_eq!(rig.controller.phase(block), BlockPhase::Installed);
    }
    let counters = rig.controller.counters();
    assert_eq!(counters.reads_requested, reads);
    assert_eq!(counters.departed_reads, 0);
}

#[test]
fn a_held_frame_holds_what_the_main_view_draws_and_not_an_optional_mirrors_own() {
    let mut rig = Rig::corridor(None);
    for _ in 0..8 {
        step(&mut rig, &[0, 5, 6], 8);
    }
    rig.main_view = Some(cells(&[5]));
    let batch = rig
        .frame(7, VisibilityPath::SolidCellFallback, &cells(&[5, 6]))
        .unwrap();
    rig.install_all(&batch, headroom(8));
    assert_eq!(rig.controller.target(5), visible(5));
    assert_eq!(rig.controller.target(6), mirror(6));
    assert!(rig.requested_blocks().is_empty());
}
