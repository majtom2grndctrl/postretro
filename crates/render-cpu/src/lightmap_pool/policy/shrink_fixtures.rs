// Pools set up for a planned shrink, and its steps driven: ask, layout, generation, finish.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_loader::LightmapTarget;

use super::unheld_growth_fixtures::*;
use super::*;

pub(super) const HALF: (u32, u32) = (EDGE, EDGE / 2);
pub(super) const AB: [bool; 2] = [true, true];
pub(super) const HOLDS: [GrowthHold; 3] = [
    GrowthHold::WhilePlanning,
    GrowthHold::ThroughSwap,
    GrowthHold::OnceBegun,
];

/// `blocks` in pools of `layers`, those of `set` resident and landed.
pub(super) fn rig(
    blocks: &[((u32, u32), [bool; 2])],
    layers: u32,
    set: &[LightmapTarget],
    hold: GrowthHold,
) -> Rig {
    let mut rig = Rig::new(blocks, PerPool::both(layers), hold);
    let ready: Vec<u32> = set.iter().map(|target| target.block).collect();
    let plan = rig.drain(request(set, &[], &ready), 0);
    assert_eq!(plan.installed.len(), ready.len());
    rig.land(1);
    rig
}

/// Ask for `kind`'s shrink and land its layout: two drains, held between.
/// Returns the landing drain's plan.
pub(super) fn lay_out(rig: &mut Rig, kind: PoolKind, layers: u32) -> DrainPlan {
    rig.model.ask_resize(kind, PoolResize::Shrink(layers));
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.level_held(), "the worker reads the pools");
    assert!(rig.run_chain(), "the drain asked for a layout");
    rig.drain(DrainRequest::default(), 1).clone()
}

/// [`lay_out`] a shrink that fits, its generation arrived.
pub(super) fn begin(rig: &mut Rig, kind: PoolKind, layers: u32) {
    let plan = lay_out(rig, kind, layers);
    assert_eq!(plan.pools[kind].shrink_request, rig.model.shrinking(kind));
    assert!(rig.model.shrinking(kind).is_some(), "the layout fits");
    rig.model.generation_arrived(kind);
}

/// Empty drains, each landing one drain's jobs, until nothing is open.
pub(super) fn finish(rig: &mut Rig) {
    for _ in 0..64 {
        for kind in PoolKind::ALL {
            if rig.model.growing(kind).is_some() && rig.model.growth_layers_asked(kind) == 0 {
                rig.model.generation_arrived(kind);
            }
        }
        rig.drain(DrainRequest::default(), 1);
        if !rig.model.size_change_open() && !rig.model.level_held() {
            while rig.jobs_out() {
                rig.land(1);
            }
            return;
        }
    }
    panic!("the resize ends");
}

pub(super) fn slice(plan: &DrainPlan, kind: PoolKind) -> &ShrinkSlice {
    plan.pools[kind].shrink_slice.as_ref().expect("a slice")
}

/// Four half-layer blocks, each alone in a layer of four.
pub(super) fn sparse(hold: GrowthHold) -> Rig {
    // Blocks 4..8 fill the other halves, then leave.
    let mut blocks = vec![(HALF, NONE); 8];
    blocks.extend([(FULL, NONE); 4]);
    let set: Vec<LightmapTarget> = (0..8).map(mandatory).collect();
    let mut rig = Rig::new(&blocks, PerPool::both(4), hold);
    for pair in [[0, 4], [1, 5], [2, 6], [3, 7]] {
        let set = pair.map(|block| set[block as usize]);
        rig.drain(request(&set, &[], &pair), 1);
    }
    rig.drain(request(&[], &[4, 5, 6, 7], &[]), 1);
    rig.land(1);
    let layers: Vec<u32> = (0..4)
        .map(|b| rig.model.placement(b).unwrap().layer)
        .collect();
    assert_eq!(layers, vec![0, 1, 2, 3]);
    rig
}

/// The mask pool holds blocks 0 and 1 around a gap that block 2 fits only once
/// repacked. The lightmap pool holds them and blocks 3 to 5, half layers, and
/// has room for 6.
pub(super) fn mask_pool_due_a_repack() -> Rig {
    let blocks = [
        ((64, 24), A),
        ((64, 16), A),
        ((64, 40), A),
        (HALF, NONE),
        (HALF, NONE),
        (HALF, NONE),
        (HALF, NONE),
    ];
    let layers = PerPool {
        lightmap: 4,
        mask: 1,
    };
    let mut rig = Rig::new(&blocks, layers, GrowthHold::WhilePlanning);
    rig.model.set_repack_copies_per_drain(1);
    let set = [0, 1, 3, 4, 5].map(mandatory);
    rig.drain(request(&set, &[], &[0, 1, 3, 4, 5]), 0);
    rig.land(1);
    rig
}
