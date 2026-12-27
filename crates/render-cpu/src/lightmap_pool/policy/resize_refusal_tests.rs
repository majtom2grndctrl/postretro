// A planned resize the model cannot begin says so in the drain that finds out, holds nothing, and begins once what refused it has lifted.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::{Lightmap, Mask};
use postretro_level_loader::LightmapTarget;

use super::shrink_fixtures::*;
use super::unheld_growth_fixtures::*;
use super::*;

/// An empty drain that begins no resize, and what it says of each pool's ask.
fn refused(rig: &mut Rig) -> PerPool<Option<ResizeRefusal>> {
    let plans = rig.model.plan_counts();
    let plan = rig.drain(DrainRequest::default(), 1);
    let refused = PerPool::from_fn(|kind| plan.pools[kind].resize_refused);
    assert!(!plan.allocates_texture() && plan.evicted.is_empty());
    assert!(!rig.model.level_held() && !rig.model.size_change_open());
    assert_eq!(rig.model.plan_counts(), plans);
    refused
}

/// [`sparse`], with a mask pool of four layers that nothing demanded needs.
fn sparse_with_idle_masks() -> Rig {
    let mut blocks = vec![(HALF, NONE); 5];
    blocks.push((HALF, A));
    let set: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
    rig(&blocks, 4, &set, GrowthHold::OnceBegun)
}

fn lightmap(refusal: ResizeRefusal) -> PerPool<Option<ResizeRefusal>> {
    PerPool {
        lightmap: Some(refusal),
        mask: None,
    }
}

// The eye leaves a size its demand did not fit, and the ask with it, then comes
// back to as much demand. The shrink asked for anew is refused at once, not
// planned, and not left without an answer. An ask that only waits for its
// permit is refused nothing, nor is the other pool's.
#[test]
fn a_shrink_asked_again_at_the_demand_it_misfit_is_refused_in_that_drain() {
    let mut rig = sparse_with_idle_masks();
    rig.drain(request(&[mandatory(4)], &[], &[4]), 1);
    assert!(lay_out(&mut rig, Lightmap, 2).pools.lightmap.shrink_misfit);
    assert!(rig.model.withdraw_resize(Lightmap));
    rig.drain(request(&[], &[4], &[]), 1);
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(4));
    assert_eq!(refused(&mut rig), PerPool::default(), "it stands there");
    rig.drain(request(&[mandatory(4)], &[], &[4]), 1);

    rig.model.permit_resize(false);
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
    assert_eq!(refused(&mut rig), PerPool::default(), "it waits");
    rig.model.permit_resize(true);
    rig.plan(DrainRequest::default(), 1);
    let refusal = |rig: &Rig| rig.model.plan().pools.lightmap.resize_refused;
    assert_eq!(refusal(&rig), Some(ResizeRefusal::DoesNotFit));
    rig.abort();
    assert_eq!(refusal(&rig), None, "undone with its drain");
    for _ in 0..3 {
        assert_eq!(refused(&mut rig), lightmap(ResizeRefusal::DoesNotFit));
    }

    rig.model.ask_resize(Mask, PoolResize::Shrink(1));
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.pools.lightmap.resize_refused.is_some());
    assert!(rig.model.plan_out(), "the other pool's turn");
    assert!(rig.run_chain());
    rig.drain(DrainRequest::default(), 1);
    rig.model.generation_arrived(Mask);
    finish(&mut rig);
    rig.model.release_retirement(Mask);

    rig.drain(request(&[], &[4], &[]), 1);
    assert!(rig.model.plan_out(), "demand fell");
    assert!(rig.run_chain());
    rig.drain(DrainRequest::default(), 1);
    rig.model.generation_arrived(Lightmap);
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 2);
}

// The mask pool's demand is nothing, and its smaller generation could not be
// built. The ask that stands is refused rather than tried without end. Demand
// has nowhere to fall, so the next ask is tried.
#[test]
fn a_shrink_given_up_at_no_demand_is_tried_again_when_asked_anew() {
    let mut rig = sparse_with_idle_masks();
    assert!(
        lay_out(&mut rig, Mask, 2)
            .pools
            .mask
            .shrink_request
            .is_some()
    );
    rig.model.abandon_generation(Mask);
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.pools.mask.shrink_dropped);
    for _ in 0..3 {
        let refused = refused(&mut rig);
        assert_eq!(refused.mask, Some(ResizeRefusal::DoesNotFit));
    }
    assert!(rig.model.shrink_may_fit(Mask), "asked anew");
    begin(&mut rig, Mask, 2);
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Mask), 2);
}

// A growth given up stops the pool at the layers it has. A regrow is refused
// there until the pool may grow again.
#[test]
fn a_regrow_of_a_pool_that_stopped_growing_is_refused_until_it_may_grow() {
    let mut rig = full_pool_held(8, 4, false, GrowthHold::OnceBegun);
    size_growth(&mut rig, &[mandatory(4), mandatory(5)], &[4]);
    rig.model.abandon_generation(Lightmap);
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.growth_abandoned(Lightmap));
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(6));
    for _ in 0..3 {
        assert_eq!(refused(&mut rig), lightmap(ResizeRefusal::CannotBuild));
    }
    let plan = rig.drain(request(&[], &[4, 5], &[]), 1);
    assert_eq!(plan.pools.lightmap.resize_refused, None);
    assert!(rig.model.regrows(Lightmap), "a layer less is wanted");
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 6);
}

// A regrow begun toward one size is no beginning of the one asked for in its
// place, which is taken back while the first finishes. One the pool's limit cut
// is still the one asked for: it finishes, and then the rest is refused.
#[test]
fn only_the_regrow_asked_for_counts_as_begun() {
    let shrunk = || {
        let mut rig = sparse(GrowthHold::OnceBegun);
        begin(&mut rig, Lightmap, 2);
        finish(&mut rig);
        rig.model.release_retirement(Lightmap);
        rig
    };
    let begun = |rig: &mut Rig, layers| {
        rig.model.ask_resize(Lightmap, PoolResize::Regrow(layers));
        rig.drain(DrainRequest::default(), 1);
        assert!(rig.model.regrows(Lightmap));
        assert!(!rig.model.withdraw_resize(Lightmap), "it has begun");
    };
    let mut rig = shrunk();
    begun(&mut rig, 4);
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(3));
    assert!(rig.model.withdraw_resize(Lightmap));
    assert_eq!(rig.model.asked_resize(Lightmap), None);
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 4);

    let mut rig = shrunk();
    rig.model.pools.lightmap.max_layers = 3;
    begun(&mut rig, 4);
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 3);
    rig.model.release_retirement(Lightmap);
    assert_eq!(refused(&mut rig), lightmap(ResizeRefusal::CannotBuild));
}
