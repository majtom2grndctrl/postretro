//! Placed pairs at the controller: a miss on the stream, permit and bytes
//! held, room charged once, until the outcome that lands them.
//! See: context/lib/testing_guide.md

use std::collections::BTreeSet;

use postretro_level_loader::LightmapDrainOutcome;
use postretro_render_cpu::lightmap_pool::LightmapPoolModel;

use super::*;
use crate::lightmap_streaming::test_fixtures::*;

/// Camera 6's mandatory pair (blocks 5 and 6) read and in the renderer's
/// hands.
fn rig_with_pairs_in_drain() -> Rig {
    let mut rig = Rig::corridor(None);
    let batch = rig.portal(6, &[]).unwrap();
    rig.install_all(&batch, headroom(8));
    rig.complete_all();
    let batch = rig.portal(6, &[6]).unwrap();
    let mut blocks: Vec<u32> = batch.ready.iter().map(|pair| pair.block).collect();
    blocks.sort_unstable();
    assert_eq!(blocks, vec![5, 6]);
    rig
}

fn outcome(placed: &[u32], installed: &[u32], evicted: &[u32]) -> LightmapDrainOutcome {
    LightmapDrainOutcome {
        placed: placed.to_vec(),
        installed: installed.to_vec(),
        evicted: evicted.to_vec(),
        pool: headroom(8),
        ..LightmapDrainOutcome::default()
    }
}

// AC 2 and 11 (P3, P22): a placed pair is a miss in the stream-wait bucket
// alone, and keeps its permit and in-hand bytes; its room, already out of the
// reported headroom, is not charged twice. The landing releases the rest.
#[test]
fn a_placed_pair_waits_on_the_stream_and_holds_its_permit_until_it_lands() {
    let mut rig = rig_with_pairs_in_drain();
    let (permits, bytes) = (rig.controller.permits_in_use, rig.controller.in_hand_bytes);
    assert!(permits >= 2);
    rig.controller
        .apply_outcome(outcome(&[5, 6], &[], &[]))
        .unwrap();
    assert_eq!(rig.controller.phase(6), BlockPhase::Placed);
    assert_eq!(rig.controller.permits_in_use, permits);
    assert_eq!(rig.controller.in_hand_bytes, bytes);
    assert_eq!(rig.controller.never_refused_texels, PerPool::default());
    // P26: a settle waits for the landing, not the placement.
    assert_eq!(rig.controller.unsettled_blocks(), Some(2));
    rig.controller.count_visible_misses();
    let buckets = rig.controller.counters().last_frame_miss_buckets;
    assert_eq!((buckets.waiting_on_stream, buckets.total()), (1, 1));

    rig.portal(6, &[6]).unwrap();
    assert!(rig.requested_blocks().iter().all(|&block| block < 5));
    rig.controller
        .apply_outcome(outcome(&[], &[5, 6], &[]))
        .unwrap();
    assert_eq!(rig.controller.phase(6), BlockPhase::Installed);
    rig.controller.count_visible_misses();
    let counters = rig.controller.counters();
    assert_eq!(counters.last_frame_miss_buckets.total(), 0);
    assert_eq!(counters.installs, 2);
    assert_eq!(rig.controller.unsettled_blocks(), Some(0));
    assert_eq!(rig.controller.never_refused_texels, PerPool::default());
}

// AC 10 (P21): a pair that left the targets while its batch was out is
// installed, then freed, in one outcome; its permit releases once.
#[test]
fn a_pair_freed_at_its_own_landing_installs_then_evicts_once() {
    let mut rig = rig_with_pairs_in_drain();
    rig.controller
        .apply_outcome(outcome(&[5, 6], &[], &[]))
        .unwrap();
    let batch = rig.portal(0, &[0]).unwrap();
    assert!(batch.target_remove.contains(&6), "{batch:?}");
    let permits = rig.controller.permits_in_use;
    rig.controller
        .apply_outcome(outcome(&[], &[5, 6], &[5, 6]))
        .unwrap();
    assert_eq!(rig.controller.phase(6), BlockPhase::Absent);
    let counters = rig.controller.counters();
    assert_eq!((counters.installs, counters.evictions), (2, 2));
    assert_eq!(rig.controller.permits_in_use, permits - 2);
}

// The contract: a landing names only pairs this controller placed, once each.
#[test]
fn an_outcome_that_lands_a_pair_never_placed_is_refused() {
    for bad in [outcome(&[5, 6], &[1], &[]), outcome(&[5], &[6, 6], &[])] {
        let mut rig = rig_with_pairs_in_drain();
        assert!(matches!(
            rig.controller.apply_outcome(bad),
            Err(LightmapResidencyError::InvalidDrainOutcome(_))
        ));
    }
}

/// Seven layers hold the widest mandatory set's mask planes, two a block:
/// one more leaves room to pack it, and little for anything else.
const CROWDED_LAYERS: u32 = 8;

/// The corridor with blocks of unlike heights over a pool of `layers` layers
/// a full block tall, which can grow no further: a cell change evicts, and
/// often repacks.
fn crowded_corridor(layers: u32) -> (Rig, LateRenderer) {
    let blocks = [64, 32, 48, 16, 64, 32, 48]
        .into_iter()
        .zip(0..)
        .map(|(height, block)| BlockSpec {
            height,
            ..BlockSpec::standard(block, block, 64, true)
        })
        .collect();
    let rig = Rig::new(blocks, corridor_set(), None);
    let mut model = LightmapPoolModel::with_layer_limit(
        source_demand(&rig.source),
        64,
        PerPool::both(layers),
        layers,
    )
    .expect("the blocks fit a layer");
    model.set_repack_copies_per_drain(1);
    (rig, LateRenderer::new(model))
}

/// The controller's permits, its installed set and its residency agree with
/// each other and with what the outcomes said landed.
fn assert_agrees(rig: &Rig, landed: &BTreeSet<u32>, when: &str) {
    let controller = &rig.controller;
    let blocks = |wanted: fn(BlockPhase) -> bool| -> BTreeSet<u32> {
        (0..controller.slots.len() as u32)
            .filter(|&block| wanted(controller.phase(block)))
            .collect()
    };
    assert_eq!(
        &blocks(|phase| phase == BlockPhase::Installed),
        landed,
        "{when}: installed is what landed"
    );
    let in_hand = blocks(|phase| {
        matches!(
            phase,
            BlockPhase::InFlight | BlockPhase::Ready | BlockPhase::InDrain | BlockPhase::Placed
        )
    });
    assert_eq!(controller.permits_in_use, in_hand.len(), "{when}: permits");
}

// P3, P4, P21, P22, P35 over a history: batches land none, one or several
// drains after they are asked for while the camera walks, targets come and go
// with pairs out, repacks hold the level, and the controller is replaced with
// batches out. No outcome breaks the contract, each install and eviction is
// heard once, a permit lasts from read to landing, and once the camera stands
// still every mandatory pair lands.
#[test]
fn a_history_of_late_landings_never_breaks_the_drain_contract() {
    let (mut rig, mut renderer) = crowded_corridor(CROWDED_LAYERS);
    let mut landed = BTreeSet::new();
    let mut random = 0x5eed_u64;
    let mut next = |below: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random % below
    };
    let (mut camera, mut most_out, mut held, mut freed_at_landing) = (0u32, 0, 0, 0);
    for frame in 0..4_000 {
        if next(6) == 0 {
            camera = next(7) as u32;
        }
        if frame % 701 == 700 {
            rig = crowded_corridor(CROWDED_LAYERS).0;
            landed.clear();
        }
        let drawn: Vec<u32> = (0..7).filter(|_| next(3) == 0).collect();
        let batch = rig.portal(camera, &drawn).expect("no outcome outstanding");
        let outcome = renderer.drain(batch, next(3) as usize);
        for &block in &outcome.installed {
            assert!(landed.insert(block), "{frame}: {block} installed twice");
        }
        for &block in &outcome.evicted {
            assert!(landed.remove(&block), "{frame}: {block} freed unheard");
            freed_at_landing += u32::from(outcome.installed.contains(&block));
        }
        held += u32::from(outcome.held);
        rig.controller.apply_outcome(outcome).unwrap();
        assert_agrees(&rig, &landed, &format!("frame {frame}"));
        most_out = most_out.max(renderer.out());
        if next(2) == 0 {
            rig.complete_all();
        }
    }
    assert!(
        most_out > 1 && held > 0 && freed_at_landing > 0,
        "{most_out} {held} {freed_at_landing}"
    );

    for _ in 0..64 {
        let batch = rig.portal(2, &[2]).expect("no outcome outstanding");
        let outcome = renderer.drain(batch, 1);
        rig.controller.apply_outcome(outcome).unwrap();
        rig.complete_all();
    }
    assert!(rig.controller.settled(), "every mandatory pair landed");
}
