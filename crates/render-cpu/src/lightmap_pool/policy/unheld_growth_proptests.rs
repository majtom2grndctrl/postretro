// Property tests over random demand, evictions, landings and slices: a growth that copies beside installs loses no block's texels.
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
}

#[derive(Debug, Clone)]
struct Case {
    blocks: Blocks,
    layers: (u32, u32),
    copies_per_drain: usize,
    layers_per_drain: u32,
    slices_first: bool,
    steps: Vec<Step>,
}

fn step() -> impl Strategy<Value = Step> {
    (
        prop::collection::vec((0..BLOCKS as u32, 0u8..4, 0u32..8), 0..4),
        any::<u32>(),
        prop_oneof![3 => Just(1usize), 2 => Just(0), 1 => 2usize..5],
        prop::bool::weighted(0.5),
        prop::bool::weighted(0.5),
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.8),
        prop::bool::weighted(0.08),
    )
        .prop_map(
            |(changes, ready, lands, arrives, releases, plans, permits, aborts)| Step {
                changes,
                ready,
                lands,
                arrives,
                releases,
                plans,
                permits,
                aborts,
            },
        )
}

fn case() -> impl Strategy<Value = Case> {
    let extent = prop_oneof![
        2 => (1u32..=64, 1u32..=64),
        1 => (33u32..=64, 33u32..=64),
    ];
    (
        prop::collection::vec((extent, any::<[bool; 2]>()), BLOCKS),
        (1u32..=4, 1u32..=3),
        1usize..=4,
        1u32..=2,
        any::<bool>(),
        prop::collection::vec(step(), 8..48),
    )
        .prop_map(
            |(blocks, layers, copies_per_drain, layers_per_drain, slices_first, steps)| Case {
                blocks,
                layers,
                copies_per_drain,
                layers_per_drain,
                slices_first,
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
}

impl Driver {
    fn drain(&mut self, step: &Step) {
        let rig = &mut self.rig;
        rig.model.permit_growth(step.permits);
        for kind in PoolKind::ALL {
            if step.releases && rig.model.retiring(kind) {
                rig.model.release_retirement(kind);
            }
            if step.arrives
                && rig.model.growing(kind).is_some()
                && rig.model.growth_layers_asked(kind) == 0
            {
                rig.model.generation_arrived(kind);
            }
        }
        if step.plans {
            rig.run_chain();
        }
        let held = rig.model.level_held();
        let mut next = self.targets.clone();
        if !held {
            for &(block, code, lead) in &step.changes {
                next[block as usize] = class_of(code).map(|class| (class, lead));
            }
        }
        let changed = |b: &u32| next[*b as usize] != self.targets[*b as usize];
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
            .filter(changed)
            .filter(|&b| next[b as usize].is_none())
            .collect();
        let waiters: Vec<u32> = match held {
            true => Vec::new(),
            false => self.waiters.clone(),
        };
        let ready: Vec<u32> = all
            .filter(|&b| {
                !held
                    && !rig.model.is_resident(b)
                    && next[b as usize].is_some()
                    && (step.ready & (1 << b) != 0 || waiters.contains(&b))
            })
            .collect();
        let request = DrainRequest {
            target_set: &set,
            target_remove: &remove,
            ready: &ready,
            waiters: &waiters,
            ..DrainRequest::default()
        };
        let resident: Vec<u32> = rig.model.resident_blocks().to_vec();
        let plan = rig.plan(request, step.lands).clone();
        self.check(&plan, &next, &ready, &resident);
        let rig = &mut self.rig;
        if step.aborts {
            rig.abort();
            return;
        }
        rig.send();
        self.targets = next;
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
        if !model.grows_unheld() {
            return;
        }
        let begun = model.growth_pending() || PoolKind::ALL.iter().any(|&k| plan.grew()[k]);
        if begun {
            assert!(
                !model.level_held() || !model.growth_pending(),
                "a copy holds nothing"
            );
        }
        if model.growth_pending() {
            assert!(!model.plan_out(), "a plan is asked while a pool copies");
            for kind in PoolKind::ALL {
                assert!(plan.pools[kind].copies.is_empty(), "a repack beside a copy");
            }
        }
        let sized = model.sized_growths();
        self.rig.reached.refused_drains +=
            u32::from(sized.lightmap.is_some() || sized.mask.is_some());
    }

    /// Every pair stays ready, everything asked for comes, and each
    /// mandatory and visible block ends resident, its texels its own.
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
        };
        for _ in 0..200 {
            self.drain(&step);
            let model = &self.rig.model;
            let resident = |(block, target): (usize, &Option<(LightmapBlockClass, u32)>)| {
                target.is_none_or(|(class, _)| class == LightmapBlockClass::Band)
                    || model.is_resident(block as u32)
            };
            let seated = self.targets.iter().enumerate().all(resident);
            if seated && !model.level_held() && !model.size_change_open() {
                while self.rig.jobs_out() {
                    self.rig.land(1);
                }
                return;
            }
        }
        panic!("every mandatory and visible block installs");
    }
}

fn run(case: &Case, hold: GrowthHold) -> Reached {
    let layers = PerPool {
        lightmap: case.layers.0,
        mask: case.layers.1,
    };
    let mut rig = Rig::new(&case.blocks, layers, hold);
    rig.model.set_repack_copies_per_drain(case.copies_per_drain);
    rig.model.set_growth_layers_per_drain(case.layers_per_drain);
    rig.slices_first = case.slices_first;
    let mut driver = Driver {
        rig,
        targets: vec![None; BLOCKS],
        waiters: Vec::new(),
    };
    for step in &case.steps {
        driver.drain(step);
    }
    driver.settle();
    driver.rig.reached
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // The rig checks at every landing that each resident entry samples its
    // own texels in the live generations, the swap's landing among them; at
    // every drain that no two items own one rect and none sits past the live
    // layers before the swap.
    #[test]
    fn a_growth_beside_installs_carries_every_resident_blocks_texels(case in case()) {
        run(&case, GrowthHold::WhilePlanning);
    }

    #[test]
    fn a_growth_held_to_its_swap_carries_every_resident_blocks_texels(case in case()) {
        run(&case, GrowthHold::ThroughSwap);
    }
}

// The cases above reach the orders they are about: a slice asked for with
// uploads out, a second write past its swap, a rect re-tenanted in the
// growing generation, a repack, and a growth refused.
#[test]
fn the_random_cases_reach_every_order_a_growth_can_meet() {
    let mut runner = TestRunner::deterministic();
    let mut total = Reached::default();
    for _ in 0..256 {
        let case = case().new_tree(&mut runner).unwrap().current();
        let reached = run(&case, GrowthHold::WhilePlanning);
        total.swaps += reached.swaps;
        total.second_writes += reached.second_writes;
        total.second_writes_past_swap += reached.second_writes_past_swap;
        total.slices_behind_uploads += reached.slices_behind_uploads;
        total.retenanted += reached.retenanted;
        total.repack_copies += reached.repack_copies;
        total.refused_drains += reached.refused_drains;
    }
    println!("{total:?}");
    for (what, count) in [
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
    ] {
        assert!(count >= 20, "only {count} {what}: {total:?}");
    }
}
