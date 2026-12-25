// Property tests over random demand, evictions, landings and slices: a growth, a shrink and a regrow lose no block's texels, whatever holds the level while they copy.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_loader::{LightmapBlockClass, LightmapTarget};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;

use super::unheld_growth_fixtures::*;
use super::*;

const BLOCKS: usize = 14;

type Blocks = Vec<((u32, u32), [bool; 2])>;

#[derive(Debug, Clone)]
struct Step {
    /// `(block, class, lead)`: class 0 untargets, 1 mandatory, 2 visible, 3
    /// band.
    changes: Vec<(u32, u8, u32)>,
    /// Bit `b` makes targeted, non-resident block `b` ready.
    ready: u32,
    /// Drains whose jobs land ahead of this one.
    lands: usize,
    /// The generations asked for arrive, the retired ones are released, and
    /// the worker's plan is offered.
    arrives: bool,
    releases: bool,
    plans: bool,
    permits: bool,
    aborts: bool,
    ask: Option<(PoolKind, Ask)>,
    permits_resize: bool,
    /// The generation asked for is given up, if it has not arrived.
    gives_up: bool,
    /// The drain opens a new generation of the level.
    resets: bool,
    /// The shrink's generation asked for arrives.
    shrink_arrives: bool,
    /// The blocks the last drain's changes untargeted are mandatory again.
    returns: bool,
    /// The hold asked for from here on, in a run that switches.
    hold: Option<GrowthHold>,
}

#[derive(Debug, Clone, Copy)]
enum Ask {
    Shrink(u32),
    /// To the level's full bound.
    Regrow,
    Withdraw,
}

#[derive(Debug, Clone)]
struct Case {
    blocks: Blocks,
    layers: (u32, u32),
    copies_per_drain: usize,
    layers_per_drain: u32,
    slices_first: bool,
    evictions_per_drain: usize,
    steps: Vec<Step>,
}

/// With `resizes`, some steps ask for a planned resize, give a generation up
/// or reset the level.
fn step(resizes: bool) -> impl Strategy<Value = Step> {
    let rare = move |weight: f64| prop::bool::weighted(weight).prop_map(move |it| it && resizes);
    let kind = prop_oneof![Just(PoolKind::Lightmap), Just(PoolKind::Mask)];
    let ask = prop_oneof![
        5 => (1u32..4).prop_map(Ask::Shrink),
        4 => Just(Ask::Regrow),
        2 => Just(Ask::Withdraw),
    ];
    let resize = (
        prop::option::weighted(0.25, (kind, ask)).prop_map(move |ask| ask.filter(|_| resizes)),
        prop::bool::weighted(0.8),
        rare(0.03),
        rare(0.02),
        rare(0.15),
        rare(0.75),
        prop::option::weighted(
            0.1,
            prop_oneof![
                Just(GrowthHold::ThroughSwap),
                Just(GrowthHold::OnceBegun),
                Just(GrowthHold::WhilePlanning),
            ],
        ),
    );
    let drain = (
        prop::collection::vec((0..BLOCKS as u32, 0u8..4, 0u32..8), 0..4),
        any::<u32>(),
        prop_oneof![3 => Just(1usize), 2 => Just(0), 1 => 2usize..5],
        prop::bool::weighted(0.5),
        prop::bool::weighted(0.5),
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.08),
    );
    (drain, resize).prop_map(
        |(
            (changes, ready, lands, arrives, releases, plans, permits, aborts),
            (ask, permits_resize, gives_up, resets, shrink_arrives, returns, hold),
        )| Step {
            changes,
            ready,
            lands,
            arrives,
            releases,
            plans,
            permits,
            aborts,
            ask,
            permits_resize,
            gives_up,
            resets,
            shrink_arrives,
            returns,
            hold,
        },
    )
}

fn case(resizes: bool) -> impl Strategy<Value = Case> {
    let extent = prop_oneof![
        2 => (1u32..=64, 1u32..=64),
        1 => (33u32..=64, 33u32..=64),
    ];
    (
        prop::collection::vec((extent, any::<[bool; 2]>()), BLOCKS),
        (1u32..=5, 1u32..=4),
        1usize..=4,
        1u32..=2,
        any::<bool>(),
        1usize..=2,
        prop::collection::vec(step(resizes), 8..48),
    )
        .prop_map(
            |(
                blocks,
                layers,
                copies_per_drain,
                layers_per_drain,
                slices_first,
                evictions_per_drain,
                steps,
            )| Case {
                blocks,
                layers,
                copies_per_drain,
                layers_per_drain,
                slices_first,
                evictions_per_drain,
                steps,
            },
        )
}

fn class_of(code: u8) -> Option<LightmapBlockClass> {
    match code {
        1 => Some(LightmapBlockClass::Mandatory),
        2 => Some(LightmapBlockClass::Visible),
        3 => Some(LightmapBlockClass::Band),
        _ => None,
    }
}

/// The drains' caller: the demand it has sent, and the pairs a hold handed
/// back.
struct Driver {
    rig: Rig,
    targets: Vec<Option<(LightmapBlockClass, u32)>>,
    waiters: Vec<u32>,
    /// Blocks the last drain untargeted.
    untargeted: Vec<u32>,
    /// Every drain's plan, for a run that keeps them.
    plans: Option<Vec<String>>,
}

impl Driver {
    fn drain(&mut self, step: &Step) {
        let rig = &mut self.rig;
        rig.model.permit_growth(step.permits);
        rig.model.permit_resize(step.permits_resize);
        match step.ask {
            Some((kind, Ask::Shrink(layers))) => {
                rig.model.ask_resize(kind, PoolResize::Shrink(layers));
            }
            Some((kind, Ask::Regrow)) => {
                let full = rig.model.first_layers(kind);
                rig.model.ask_resize(kind, PoolResize::Regrow(full));
            }
            Some((kind, Ask::Withdraw)) => {
                let asked = rig.model.asked_resize(kind).is_some();
                let withdrawn = rig.model.withdraw_resize(kind) && asked;
                rig.reached.withdrawn_layouts += u32::from(withdrawn && rig.model.plan_out());
            }
            None => {}
        }
        for kind in PoolKind::ALL {
            if step.releases && rig.model.retiring(kind) {
                rig.model.release_retirement(kind);
            }
            let shrink = rig.model.shrink_snapshot().progress();
            let shrink = shrink.filter(|_| rig.model.shrinking(kind).is_some());
            let grows =
                rig.model.growing(kind).is_some() && rig.model.growth_layers_asked(kind) == 0;
            let shrinks = shrink.is_some_and(|(arrived, ..)| !arrived);
            if (grows || shrinks) && step.gives_up {
                rig.model.abandon_generation(kind);
            } else if (grows && step.arrives) || (shrinks && step.shrink_arrives) {
                rig.model.generation_arrived(kind);
            }
        }
        if step.plans {
            rig.run_chain();
        }
        let held = rig.model.level_held() && !step.resets;
        let mut next = self.targets.clone();
        if !held {
            for &block in self.untargeted.iter().filter(|_| step.returns) {
                next[block as usize] = Some((LightmapBlockClass::Mandatory, 0));
            }
            for &(block, code, lead) in &step.changes {
                next[block as usize] = class_of(code).map(|class| (class, lead));
            }
        }
        let changed = |b: &u32| step.resets || next[*b as usize] != self.targets[*b as usize];
        let all = 0..BLOCKS as u32;
        let set: Vec<LightmapTarget> = all
            .clone()
            .filter(changed)
            .filter_map(|block| {
                next[block as usize].map(|(class, lead)| LightmapTarget { block, class, lead })
            })
            .collect();
        let remove: Vec<u32> = all
            .clone()
            .filter(|b| !step.resets && changed(b))
            .filter(|&b| next[b as usize].is_none())
            .collect();
        let waiters: Vec<u32> = match held || step.resets {
            true => Vec::new(),
            false => self.waiters.clone(),
        };
        let ready: Vec<u32> = all
            .filter(|&b| {
                !held
                    && (step.resets || !rig.model.is_resident(b))
                    && next[b as usize].is_some()
                    && (step.ready & (1 << b) != 0 || waiters.contains(&b))
            })
            .collect();
        let mut request = DrainRequest {
            target_set: &set,
            target_remove: &remove,
            ready: &ready,
            waiters: &waiters,
            ..DrainRequest::default()
        };
        if step.resets {
            request.target_reset = Some(&set);
            request.target_set = &[];
            let mut plan = rig.plan_reset(request, step.lands).clone();
            if step.aborts {
                // It dropped any plan out for good, so it goes again as it was.
                rig.abort();
                plan = rig.plan_reset(request, 0).clone();
            }
            self.check(&plan, &next, &ready, &[]);
            self.rig.send_reset();
        } else {
            let resident: Vec<u32> = rig.model.resident_blocks().to_vec();
            let plan = rig.plan(request, step.lands).clone();
            self.check(&plan, &next, &ready, &resident);
            if step.aborts {
                return self.rig.abort();
            }
            self.rig.send();
        }
        let rig = &mut self.rig;
        let plan = rig.model.plan();
        if let Some(plans) = &mut self.plans {
            plans.push(format!("{plan:?}"));
        }
        self.targets = next;
        if !held {
            self.untargeted = remove;
        }
        if !held {
            self.waiters.clear();
        }
        if rig.model.level_held() {
            self.waiters.extend(&plan.deferred);
            self.waiters.sort_unstable();
        }
    }

    fn check(
        &mut self,
        plan: &DrainPlan,
        next: &[Option<(LightmapBlockClass, u32)>],
        ready: &[u32],
        resident: &[u32],
    ) {
        let model = &self.rig.model;
        let never_refused =
            |b: u32| next[b as usize].is_some_and(|(class, _)| class != LightmapBlockClass::Band);
        for &block in ready.iter().filter(|&&b| never_refused(b)) {
            assert!(
                plan.installed.contains(&block) || plan.deferred.contains(&block),
                "never-refused {block} neither installed nor deferred"
            );
        }
        for &block in resident.iter().filter(|&&b| never_refused(b)) {
            assert!(model.is_resident(block), "never-refused {block} lost");
        }
        assert!(plan.awaiting_swap.iter().all(|b| plan.deferred.contains(b)));
        if !model.sizes_growth_apart() {
            return;
        }
        let pools = [&plan.pools.lightmap, &plan.pools.mask];
        let shrinks = PoolKind::ALL.iter().any(|&k| model.shrinking(k).is_some());
        assert!(!(shrinks && model.growth_pending()), "one resize at a time");
        if shrinks || model.growth_pending() {
            assert_eq!(
                model.level_held(),
                !model.grows_unheld(),
                "a copy holds the level, or nothing"
            );
            assert!(!model.plan_out(), "a plan is asked while a pool copies");
            assert!(
                pools.iter().all(|pool| pool.copies.is_empty()),
                "a repack beside a copy"
            );
            let begins = pools
                .iter()
                .any(|pool| pool.shrink_request.is_some() || pool.growth_request.is_some());
            if !model.grows_unheld() && !begins {
                assert!(plan.uploads.is_empty() && plan.evicted.is_empty());
            }
        }
        if !model.grows_unheld() {
            assert!(pools.iter().all(|pool| pool.second_writes.is_empty()));
        }
        let sized = model.sized_growths();
        let sized = sized.lightmap.is_some() || sized.mask.is_some();
        assert!(
            !sized || model.repack_copies_out() || !model.level_held(),
            "a growth that waits holds the level"
        );
        self.rig.reached.refused_drains += u32::from(sized);
    }

    /// Every pair stays ready, everything asked for comes, and each
    /// mandatory and visible block ends resident, its texels its own. A pool
    /// whose growth was given up stays as it is while its demand does.
    fn settle(&mut self) {
        let step = Step {
            changes: Vec::new(),
            ready: u32::MAX,
            lands: 2,
            arrives: true,
            releases: true,
            plans: true,
            permits: true,
            aborts: false,
            ask: None,
            permits_resize: true,
            gives_up: false,
            resets: false,
            shrink_arrives: true,
            returns: false,
            hold: None,
        };
        for _ in 0..200 {
            self.drain(&step);
            let model = &self.rig.model;
            let resident = |(block, target): (usize, &Option<(LightmapBlockClass, u32)>)| {
                target.is_none_or(|(class, _)| class == LightmapBlockClass::Band)
                    || model.is_resident(block as u32)
            };
            let capped = PoolKind::ALL.iter().any(|&k| model.growth_abandoned(k));
            let seated = capped || self.targets.iter().enumerate().all(resident);
            if seated && !model.level_held() && !model.size_change_open() {
                while self.rig.jobs_out() {
                    self.rig.land(1);
                }
                return;
            }
        }
        let model = &self.rig.model;
        panic!(
            "every mandatory and visible block installs: held {}, asked {:?}, last {:?}",
            model.level_held(),
            PerPool::from_fn(|kind| model.asked_resize(kind)),
            model.plan(),
        );
    }
}

fn driver(case: &Case, hold: GrowthHold) -> Driver {
    let layers = PerPool {
        lightmap: case.layers.0,
        mask: case.layers.1,
    };
    let mut rig = Rig::new(&case.blocks, layers, hold);
    rig.model.set_repack_copies_per_drain(case.copies_per_drain);
    rig.model.set_growth_layers_per_drain(case.layers_per_drain);
    rig.model
        .set_shrink_evictions_per_drain(case.evictions_per_drain);
    rig.slices_first = case.slices_first;
    Driver {
        rig,
        targets: vec![None; BLOCKS],
        waiters: Vec::new(),
        untargeted: Vec::new(),
        plans: None,
    }
}

fn run(case: &Case, hold: GrowthHold) -> Reached {
    let mut driver = driver(case, hold);
    for step in &case.steps {
        driver.drain(step);
    }
    driver.settle();
    driver.rig.reached
}

/// [`run`], the hold changing under whatever the drains have open.
fn run_switching(case: &Case) -> Reached {
    let mut driver = driver(case, GrowthHold::ThroughSwap);
    for step in &case.steps {
        if let Some(hold) = step.hold {
            let model = &mut driver.rig.model;
            let (was, open) = (model.growth_hold(), model.size_change_open());
            model.hold_growth(hold);
            assert!(
                !open || model.growth_hold() == was,
                "what is open keeps its"
            );
        }
        driver.drain(step);
    }
    driver.settle();
    driver.rig.reached
}

/// Every plan of a level alone. With `guarded` its caller refuses growths as
/// the case says, and asks for another hold and takes that back ahead of each
/// drain.
fn plans_alone(case: &Case, guarded: bool) -> Vec<String> {
    let mut driver = driver(case, GrowthHold::default());
    driver.plans = Some(Vec::new());
    for step in &case.steps {
        let mut step = step.clone();
        if guarded {
            driver.rig.model.hold_growth(GrowthHold::OnceBegun);
            driver.rig.model.hold_growth(GrowthHold::ThroughSwap);
        } else {
            step.permits = true;
        }
        driver.drain(&step);
    }
    driver.plans.unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // The rig checks at every landing that each resident entry samples its
    // own texels in the live generations, the swap's landing among them; at
    // every drain that no two items own one rect and none sits past the live
    // layers before the swap.
    #[test]
    fn a_growth_beside_installs_carries_every_resident_blocks_texels(case in case(false)) {
        run(&case, GrowthHold::WhilePlanning);
    }

    #[test]
    fn a_growth_held_to_its_swap_carries_every_resident_blocks_texels(case in case(false)) {
        run(&case, GrowthHold::ThroughSwap);
    }

    #[test]
    fn a_resize_held_to_its_swap_carries_every_resident_blocks_texels(case in case(true)) {
        run(&case, GrowthHold::ThroughSwap);
    }

    // Sized apart, then held: no drain of its copy uploads, evicts or writes
    // twice, and one that waits holds nothing.
    #[test]
    fn a_growth_held_once_begun_carries_every_resident_blocks_texels(case in case(false)) {
        run(&case, GrowthHold::OnceBegun);
    }

    #[test]
    fn a_resize_held_once_begun_carries_every_resident_blocks_texels(case in case(true)) {
        run(&case, GrowthHold::OnceBegun);
    }

    #[test]
    fn a_hold_switched_under_open_work_loses_no_texels(case in case(true)) {
        run_switching(&case);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    // A level alone asks nobody for its growth. What a caller weighs growths
    // with, a refusal and a hold asked for and taken back, changes no drain of
    // one that holds through its swap.
    #[test]
    fn a_level_alone_plans_the_same_drains_under_a_guard_as_without(case in case(false)) {
        prop_assert_eq!(plans_alone(&case, false), plans_alone(&case, true));
    }
}

proptest! {
    // More of them: a block back at another rect before its slice is rare.
    #![proptest_config(ProptestConfig::with_cases(2048))]

    // The rig also checks, at every landing, that each entry of the second
    // table samples its own texels in the generation about to go live; and at
    // every drain, that a shrinking pool's generations hold the same items.
    #[test]
    fn a_resize_beside_installs_carries_every_resident_blocks_texels(case in case(true)) {
        run(&case, GrowthHold::WhilePlanning);
    }
}

fn reached(resizes: bool, run: impl Fn(&Case) -> Reached) -> Reached {
    let mut runner = TestRunner::deterministic();
    let mut total = Reached::default();
    for _ in 0..768 {
        let case = case(resizes).new_tree(&mut runner).unwrap().current();
        total.add(&run(&case));
    }
    println!("{total:?}");
    total
}

fn assert_reached(total: &Reached, counts: &[(&str, u32)]) {
    for (what, count) in counts {
        assert!(*count >= 20, "only {count} {what}: {total:?}");
    }
}

// The cases above reach the orders they are about: a slice asked for with
// uploads out, a second write past its swap, a rect re-tenanted in the
// growing generation, a repack, and a growth refused.
#[test]
fn the_random_cases_reach_every_order_a_growth_can_meet() {
    let total = reached(false, |case| run(case, GrowthHold::WhilePlanning));
    assert_reached(
        &total,
        &[
            ("swaps", total.swaps),
            ("second writes", total.second_writes),
            (
                "second writes past their swap",
                total.second_writes_past_swap,
            ),
            ("slices behind uploads", total.slices_behind_uploads),
            ("rects re-tenanted", total.retenanted),
            ("repack copies", total.repack_copies),
            ("refused drains", total.refused_drains),
        ],
    );
}

// Held once begun, the cases reach a growth made to wait and one that swaps,
// with a repack beside them; and switched between holds, every kind of copy.
#[test]
fn the_random_cases_reach_a_growth_that_waits_and_then_holds() {
    let total = reached(false, |case| run(case, GrowthHold::OnceBegun));
    assert_reached(
        &total,
        &[
            ("swaps", total.swaps),
            ("repack copies", total.repack_copies),
            ("refused drains", total.refused_drains),
        ],
    );
    assert_eq!(total.second_writes, 0);
    let total = reached(true, run_switching);
    assert_reached(
        &total,
        &[
            ("swaps", total.swaps),
            ("second writes", total.second_writes),
            ("refused drains", total.refused_drains),
            ("shrink swaps", total.shrink_swaps),
            ("shrink second writes", total.shrink_second_writes),
        ],
    );
}

// Those with resizes reach a shrink's own orders under either hold: a block
// evicted or back before its slice, a copy over a rect re-tenanted, a layout
// that does not fit, one withdrawn while the worker has it, one whose band
// blocks take more than a drain to leave; then a regrow, a
// pair's growth and a repack in the smaller pool; and a shrink dropped, or a
// drain of its aborted.
#[test]
fn the_random_cases_reach_every_order_a_shrink_can_meet() {
    for hold in [
        GrowthHold::WhilePlanning,
        GrowthHold::ThroughSwap,
        GrowthHold::OnceBegun,
    ] {
        let total = reached(true, |case| run(case, hold));
        assert_reached(
            &total,
            &[
                ("shrink swaps", total.shrink_swaps),
                ("shrink copies", total.shrink_copies),
                ("layouts that do not fit", total.misfits),
                ("layouts withdrawn", total.withdrawn_layouts),
                ("drains evicting for a layout", total.eviction_drains),
                ("regrows", total.regrows),
                ("growths in a shrunk pool", total.growths_while_shrunk),
                ("repacks in a shrunk pool", total.repacks_while_shrunk),
                ("shrinks dropped", total.dropped_shrinks),
                ("drains aborted mid-shrink", total.aborts_while_shrinking),
            ],
        );
        if hold != GrowthHold::WhilePlanning {
            assert_eq!(total.shrink_second_writes + total.second_writes, 0);
            continue;
        }
        assert_reached(
            &total,
            &[
                ("second writes", total.shrink_second_writes),
                (
                    "second writes past their swap",
                    total.shrink_second_writes_past_swap,
                ),
                ("queued blocks passed over", total.passed_over),
                ("sources reused before their slice", total.reused_sources),
                (
                    "destinations reused before their slice",
                    total.reused_destinations,
                ),
                ("installs queued before arrival", total.queued_installs),
                ("blocks moved before arrival", total.moved_while_queued),
            ],
        );
    }
}
