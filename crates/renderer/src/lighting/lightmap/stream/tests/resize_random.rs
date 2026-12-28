// Seeded random runs of shrinks, regrows, demand growths and repacks on the GPU, against a record of what each drain reported resident.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use std::collections::{BTreeMap, BTreeSet};

use postretro_render_cpu::lightmap_pool::{GrowthHold, PoolResize};

use super::resize_fixtures::*;
use super::*;
use crate::render::uploads::stream_landing::LandingPolicy;

const SEEDS: u64 = 6;
const DRAINS: u32 = 60;
/// Usable layers no pool passes, and the most blocks targeted at once.
const MAX_LAYERS: u32 = 5;
const MAX_TARGETS: usize = 9;

/// splitmix64: a run repeats from its seed alone.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % u64::from(sides)) as u32
    }
}

/// A controller's side of the run: what it wants, and what it was told.
#[derive(Default)]
struct Controller {
    /// Each target, and whether it is mandatory.
    targets: BTreeMap<u32, bool>,
    residents: BTreeSet<u32>,
    /// Placed, its batch out.
    placed: BTreeSet<u32>,
    /// Handed back by a hold.
    waiting: BTreeSet<u32>,
}

impl Controller {
    /// The next unheld batch: a few targets change, and every wanted block
    /// not yet resident is offered.
    fn batch(&mut self, stream: &Stream, dice: &mut Dice) -> LightmapDrainBatch {
        let (mut set, mut removed) = (Vec::new(), Vec::new());
        for _ in 0..dice.roll(3) {
            let block = dice.roll(SCATTERED.len() as u32);
            if self.targets.contains_key(&block) {
                self.targets.remove(&block);
                self.waiting.remove(&block);
                removed.push(block);
            } else if self.targets.len() < MAX_TARGETS && !removed.contains(&block) {
                let wanted = dice.roll(4) > 0;
                self.targets.insert(block, wanted);
                set.push(match wanted {
                    true => mandatory(block),
                    false => band(block, block + 1),
                });
            }
        }
        set.retain(|target| !removed.contains(&target.block));
        set.sort_by_key(|target| target.block);
        removed.sort_unstable();
        let offered: Vec<u32> = self
            .targets
            .keys()
            .copied()
            .filter(|block| !self.residents.contains(block) && !self.placed.contains(block))
            .collect();
        LightmapDrainBatch {
            waiters: offered
                .iter()
                .copied()
                .filter(|block| self.waiting.contains(block))
                .collect(),
            ..stream.delta(set, removed, stream.pairs(&offered))
        }
    }

    fn hear(&mut self, outcome: &LightmapDrainOutcome) {
        self.placed.extend(&outcome.placed);
        for block in &outcome.installed {
            self.placed.remove(block);
        }
        follow(&mut self.residents, outcome);
        self.waiting = outcome.deferred.iter().map(|pair| pair.block).collect();
    }
}

#[derive(Debug, Default)]
struct Reached {
    shrinks: u64,
    regrows: u64,
    growths: u64,
    repacks: u64,
}

fn run(stream: &mut Stream, seed: u64, reached: &mut Reached) {
    let mut dice = Dice(seed);
    let mut controller = Controller::default();
    let mut views = PlannedViews::new(stream);
    let first = stream.reset(vec![], vec![]);
    controller.hear(&views.drain(stream, first));
    for _ in 0..DRAINS {
        let kind = PoolKind::ALL[dice.roll(2) as usize];
        match dice.roll(8) {
            0 | 1 => stream.ask(kind, PoolResize::Shrink(1 + dice.roll(3))),
            2 => stream.ask(kind, PoolResize::Regrow(2 + dice.roll(MAX_LAYERS - 1))),
            3 => {
                stream.state.withdraw_resize(kind);
            }
            _ => {}
        }
        stream.state.settle_plan();
        let batch = match stream.state.model().level_held() {
            true => stream.empty(),
            false => controller.batch(stream, &mut dice),
        };
        let before = stream.state.counters();
        let outcome = views.drain(stream, batch);
        controller.hear(&outcome);
        let after = stream.state.counters();
        let swapped = PoolKind::ALL.iter().any(|&kind| {
            after.shrinks[kind] + after.regrows[kind] + after.growths[kind]
                > before.shrinks[kind] + before.regrows[kind] + before.growths[kind]
        });
        if swapped && !stream.state.stream_out() {
            stream.assert_pools_hold(&controller.residents, PerPool::both(false));
        }
    }
    let counters = stream.state.counters();
    reached.shrinks += counters.shrinks.total();
    reached.regrows += counters.regrows.total();
    reached.growths += counters.growths.total();
    reached.repacks += counters.repacks.total();
}

// Whatever order they come in, with batches landing at once or a drain later,
// each drain leaves the GPU's table naming exactly the blocks reported
// resident, each on its own texels, and each swap leaves them whole.
#[test]
fn random_resizes_growths_and_repacks_keep_every_resident_on_its_own_texels() {
    let test = "random_resizes_growths_and_repacks_keep_every_resident_on_its_own_texels";
    let mut reached = Reached::default();
    for seed in 0..SEEDS {
        eprintln!("seed {seed}");
        let Some(mut stream) = Stream::sized(test, &SCATTERED, PerPool::both(2), MAX_LAYERS + 1)
        else {
            return;
        };
        stream.state.model.plan_off_thread();
        stream.state.model.set_repack_copies_per_drain(2);
        stream.state.model.set_shrink_evictions_per_drain(1);
        if seed % 2 == 0 {
            stream.state.hold_growth(GrowthHold::OnceBegun);
        }
        if seed % 3 != 0 {
            stream
                .state
                .set_landing_policy(LandingPolicy::FixedCount(1));
        }
        run(&mut stream, seed, &mut reached);
    }
    eprintln!("{reached:?}");
    assert!(
        reached.shrinks >= 6
            && reached.regrows >= 5
            && reached.growths >= 8
            && reached.repacks >= 6,
        "the seeds reach each kind of move: {reached:?}"
    );
}
