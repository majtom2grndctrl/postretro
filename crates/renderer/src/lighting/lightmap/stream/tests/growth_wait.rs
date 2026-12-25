// GPU proof of a growth sized apart from its beginning, as a level beside another grows: made to wait it holds nothing and creates nothing, and permitted it holds the level to its swap.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use std::panic::{AssertUnwindSafe, catch_unwind};

use postretro_render_cpu::lightmap_pool::GrowthHold;

use super::growth_spread::full_pool;
use super::*;

const LIVE: u32 = 4;

// The size comes back from the planning worker and the growth is refused: the
// hold ends there. The level drains on, its outcomes naming the wait, and no
// generation is made for the pair that keeps coming back. Permitted, the
// growth begins in the next drain without another plan and holds the level.
// No held drain uploads, so no copy needs a second write, and every resident
// block samples its own texels throughout.
#[test]
fn a_growth_made_to_wait_creates_nothing_and_then_holds_to_its_swap() {
    let test = "a_growth_made_to_wait_creates_nothing_and_then_holds_to_its_swap";
    let Some(mut stream) = full_pool(test, LIVE) else {
        return;
    };
    stream.state.model.plan_off_thread();
    stream.state.hold_growth(GrowthHold::OnceBegun);
    stream.state.permit_growth(false);

    let asked =
        stream.drain(stream.delta(vec![mandatory(LIVE)], vec![], vec![stream.prepared(LIVE)]));
    assert!(asked.held && !asked.growth_waits, "held while it is sized");
    let sized = stream.drain_out_hold().pop().expect("the plan held it");
    assert!(sized.growth_waits && !sized.held);
    let plans = stream.state.model().plan_counts();
    for _ in 0..3 {
        let waiting = stream.drain(stream.waiters(&[LIVE]));
        assert!(waiting.growth_waits && !waiting.held && !waiting.held_for_resize);
        assert!(waiting.installed.is_empty());
        assert_eq!(stream.state.model().growing(PoolKind::Lightmap), None);
        assert_eq!(stream.state.counters().growing_pool_bytes.total(), 0);
    }
    assert_eq!(stream.state.model().plan_counts(), plans, "the size stands");
    stream.assert_samples_own_texels();

    stream.state.permit_growth(true);
    let begun = stream.drain(stream.waiters(&[LIVE]));
    assert!(begun.held && !begun.growth_waits && !begun.held_for_resize);
    assert!(stream.state.model().growing(PoolKind::Lightmap).is_some());
    let mut swaps = 0;
    while stream.state.model().level_held() {
        stream.state.settle_plan();
        let outcome = stream.drain(stream.delta(vec![], vec![], vec![]));
        let plan = stream.state.model().plan();
        assert!(plan.uploads.is_empty() && plan.evicted.is_empty());
        assert!(plan.pools.lightmap.second_writes.is_empty());
        swaps += u32::from(outcome.pool.lightmap.grew);
        stream.assert_samples_own_texels();
    }
    assert_eq!(swaps, 1);
    assert_eq!(stream.state.model().plan_counts(), plans);
    assert_eq!(stream.drain(stream.waiters(&[LIVE])).installed, vec![LIVE]);
    stream.assert_samples_own_texels();
}

// Installs beside a copy need a second write, which no job here makes: the
// mode that asks for them is refused where it is chosen, not at a wrong texel.
#[test]
fn a_hold_that_installs_beside_a_copy_is_refused() {
    let test = "a_hold_that_installs_beside_a_copy_is_refused";
    let Some(mut stream) = full_pool(test, LIVE) else {
        return;
    };
    let state = &mut stream.state;
    let refused = catch_unwind(AssertUnwindSafe(|| {
        state.hold_growth(GrowthHold::WhilePlanning)
    }));
    assert!(refused.is_err());
    assert_eq!(state.model().growth_hold(), GrowthHold::ThroughSwap);
    state.hold_growth(GrowthHold::OnceBegun);
    assert_eq!(state.model().growth_hold(), GrowthHold::OnceBegun);
}
