// A pool's planned shrink cut short: what an abort, a reset, a given-up generation, a failed install or a dropped layout leaves.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::{Lightmap, Mask};

use super::shrink_fixtures::*;
use super::unheld_growth_fixtures::*;
use super::*;

/// Every phase of a shrink, each a rig about to plan the drain that ends it,
/// with the request that drain takes.
fn phases(hold: GrowthHold) -> Vec<(&'static str, Rig)> {
    let asked = || {
        let mut rig = sparse(hold);
        rig.model.set_repack_copies_per_drain(2);
        rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
        rig
    };
    let mut phases = vec![("asked", asked())];
    let mut rig = asked();
    rig.drain(DrainRequest::default(), 1);
    phases.push(("laid out", rig));
    let mut rig = asked();
    rig.drain(DrainRequest::default(), 1);
    rig.run_chain();
    phases.push(("offered", rig));
    let begun = || {
        let mut rig = asked();
        rig.drain(DrainRequest::default(), 1);
        rig.run_chain();
        rig.drain(DrainRequest::default(), 1);
        rig
    };
    phases.push(("begun", begun()));
    let mut rig = begun();
    rig.model.generation_arrived(Lightmap);
    phases.push(("arrived", rig));
    for drains in 1..3 {
        let mut rig = begun();
        rig.model.generation_arrived(Lightmap);
        for _ in 0..drains {
            rig.drain(DrainRequest::default(), 0);
        }
        phases.push((if drains == 1 { "copying" } else { "swap out" }, rig));
    }
    phases
}

// A drain aborted in any phase leaves both generations, the queue and the ask
// as it found them, and the shrink ends as it would have.
#[test]
fn an_aborted_drain_in_any_phase_leaves_the_shrink_as_it_was() {
    for hold in HOLDS {
        for (phase, mut rig) in phases(hold) {
            let set = [mandatory(4), mandatory(8)];
            let work = request(&set, &[0], &[4, 8]);
            let drain = match rig.model.level_held() {
                true => DrainRequest::default(),
                false => work,
            };
            for _ in 0..2 {
                rig.plan(drain, 0);
                rig.abort();
            }
            assert_eq!(
                rig.model.asked_resize(Lightmap),
                Some(PoolResize::Shrink(2)),
                "{phase}"
            );
            rig.run_chain();
            rig.drain(DrainRequest::default(), 1);
            rig.run_chain();
            rig.drain(DrainRequest::default(), 1);
            let awaited = rig.model.shrink_snapshot().progress();
            if awaited.is_some_and(|(arrived, ..)| !arrived) {
                rig.model.generation_arrived(Lightmap);
            }
            finish(&mut rig);
            assert_eq!(rig.model.live_layers(Lightmap), 2, "{phase} {hold:?}");
        }
    }
}

// A new generation of the level drops the shrink in any phase, what it had out
// landing unheard, and leaves the live pool at its own layers. The ask stands,
// for the new residency to begin.
#[test]
fn a_reset_in_any_phase_drops_the_shrink_and_keeps_its_ask() {
    for hold in HOLDS {
        for (phase, mut rig) in phases(hold) {
            let open = rig.model.shrinking(Lightmap).is_some();
            let targets = [mandatory(5)];
            let reset = DrainRequest {
                target_reset: Some(&targets),
                ready: &[5],
                ..DrainRequest::default()
            };
            rig.plan_reset(reset, 0);
            rig.abort();
            let plan = rig.plan_reset(reset, 0);
            assert_eq!(plan.pools.lightmap.shrink_dropped, open, "{phase}");
            assert_eq!(plan.installed, vec![5]);
            rig.send_reset();
            assert!(!rig.model.size_change_open() && !rig.model.level_held());
            assert_eq!(rig.model.live_layers(Lightmap), 4);
            while rig.jobs_out() {
                rig.land(1);
            }
            assert_eq!(rig.reached.shrink_swaps, 0, "{phase}");
            let ask = Some(PoolResize::Shrink(2));
            assert_eq!(rig.model.asked_resize(Lightmap), ask);
            // Entries of the old residency clear first.
            for _ in 0..3 {
                rig.drain(DrainRequest::default(), 1);
            }
            assert!(rig.run_chain(), "{phase}: it is laid out anew");
            rig.drain(DrainRequest::default(), 1);
            rig.model.generation_arrived(Lightmap);
            finish(&mut rig);
            assert_eq!(rig.model.live_layers(Lightmap), 2);
        }
    }
}

// The caller could not build the generation. The next drain drops the shrink,
// held or not, with the live pool as it was, installs in it since included. The
// ask, or one made anew, is refused as after a misfit until demand falls.
#[test]
fn a_shrink_whose_generation_is_given_up_waits_for_demand_to_fall() {
    for hold in HOLDS {
        let mut rig = sparse(hold);
        lay_out(&mut rig, Lightmap, 2);
        if hold == GrowthHold::WhilePlanning {
            rig.drain(request(&[mandatory(4)], &[], &[4]), 1);
        }
        rig.model.abandon_generation(Lightmap);
        rig.plan(DrainRequest::default(), 1);
        assert!(rig.model.shrinking(Lightmap).is_none());
        rig.abort();
        assert!(rig.model.shrinking(Lightmap).is_some());
        let plan = rig.drain(DrainRequest::default(), 0);
        assert!(plan.pools.lightmap.shrink_dropped && plan.evicted.is_empty());
        for _ in 0..4 {
            rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
            let plan = rig.drain(DrainRequest::default(), 1);
            let refused = plan.pools.lightmap.resize_refused;
            assert_eq!(refused, Some(ResizeRefusal::DoesNotFit));
            assert!(!rig.model.level_held() && !rig.model.size_change_open());
        }
        assert_eq!(rig.model.live_layers(Lightmap), 4);
        rig.drain(request(&[], &[0], &[]), 1);
        assert!(rig.model.plan_out(), "demand fell");
    }
}

// No worker is left to lay a shrink out, and the frame thread packs none: each
// drain refuses the ask. One already begun finishes, and a regrow needs no
// layout.
#[test]
fn a_model_that_lost_its_worker_begins_no_shrink() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    begin(&mut rig, Lightmap, 3);
    rig.model.lose_plan_worker();
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 3);
    rig.model.release_retirement(Lightmap);
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
    for _ in 0..3 {
        let plan = rig.drain(DrainRequest::default(), 1);
        let refused = plan.pools.lightmap.resize_refused;
        assert_eq!(refused, Some(ResizeRefusal::CannotBuild));
        assert!(!rig.model.level_held() && !rig.model.size_change_open());
    }
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(4));
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.growing(Lightmap).is_some());
}

// A caller that runs each plan in its own drain swaps in the drain of the last
// slice. An install that fails there leaves both generations, and a drain that
// aborts there swaps nothing.
#[test]
fn a_swap_in_its_own_drain_undoes_and_fails_an_install_whole() {
    let demand = PoolDemand::new(ALIGN, vec![HALF; 6], None);
    let layers = PerPool {
        lightmap: 4,
        mask: 0,
    };
    let mut model = LightmapPoolModel::new(demand, EDGE, layers).unwrap();
    model.plan_off_thread();
    model.spread_growth();
    model.hold_growth(GrowthHold::WhilePlanning);
    let set: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
    model.plan_drain(request(&set, &[], &[0, 1, 2]));
    model.ask_resize(Lightmap, PoolResize::Shrink(3));
    model.plan_drain(DrainRequest::default());
    let chain = model.take_plan_request().unwrap().run().unwrap();
    model.offer_plan(chain).unwrap();
    model.plan_drain(DrainRequest::default());
    model.generation_arrived(Lightmap);

    let before = model.snapshot();
    let more = [mandatory(4)];
    let last = request(&more, &[0], &[3, 4]);
    let plan = model.plan_drain(last);
    assert!(plan.pools.lightmap.generation_shrunk && !plan.pools.lightmap.shrink_dropped);
    assert_eq!(model.live_layers(Lightmap), 3);
    model.abort_drain();
    assert_eq!(model.snapshot().placement_difference(&before), None);
    assert_eq!(model.live_layers(Lightmap), 4);
    assert!(model.shrinking(Lightmap).is_some());

    assert_eq!(model.plan_drain(last).installed, vec![3, 4]);
    model.fail_install(3).unwrap();
    let plan = model.plan();
    assert!(plan.pools.lightmap.generation_shrunk);
    assert_eq!(plan.pools.lightmap.second_writes.len(), 1);
    let resident: Vec<u32> = (0..6).filter(|&b| model.is_resident(b)).collect();
    assert_eq!(resident, vec![1, 2, 4]);
    let entry = |model: &LightmapPoolModel, block| model.table_entry(block);
    for block in 0..6 {
        assert_eq!(entry(&model, block), model.live_entry(block));
    }
    assert_eq!(model.pool(Lightmap).occupied_layers(), 2);
    model.abort_drain();
    assert_eq!(model.snapshot().placement_difference(&before), None);

    model.plan_drain(last);
    model.fail_install(3).unwrap();
    model.release_retirement(Lightmap);
    model.plan_drain(DrainRequest::default());
    for block in 0..6 {
        assert_eq!(entry(&model, block), model.live_entry(block), "{block}");
    }
}

// The worker checks the cancel flag through every pass of a layout: tripped at
// any check, it returns nothing.
#[test]
fn a_dropped_layout_stops_at_the_workers_next_check() {
    use super::worker_chain::cancel_interval;
    let blocks = [(HALF, AB), (HALF, A), (HALF, AB), (HALF, A), (HALF, NONE)];
    let set = [mandatory(0), mandatory(1), band(2, 1), band(3, 2)];
    let asked = || {
        let mut rig = rig(&blocks, 4, &set, GrowthHold::WhilePlanning);
        rig.model.ask_resize(Mask, PoolResize::Shrink(2));
        rig.drain(request(&[mandatory(4)], &[], &[]), 1);
        rig.model.take_plan_request().unwrap()
    };
    let checks = || super::worker_chain::worker_work()[1];
    cancel_interval::start(None);
    let before = checks();
    assert!(asked().run().is_some());
    let whole = checks() - before;
    assert!(whole > 20, "{whole} checks");
    for trip in 1..=whole {
        let request = asked();
        cancel_interval::start(Some(trip));
        assert!(request.run().is_none(), "tripped at check {trip}");
        assert!(cancel_interval::step_checks_after_trip() <= 1);
    }
    cancel_interval::start(None);
}
