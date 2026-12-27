// The capped synthetic pool: the hallway's block mix crowded into four layers and driven to a compaction.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// Compaction planning is expensive when hundreds of small blocks crowd each
// layer of a small capped pool: one held a frame for about 190 ms on a pool of
// four layers holding 919 blocks, 891 of them mandatory. The hallway's
// extents are shrunk so about 900 fill four 2048² layers as that pool's did. A
// history fills the pool with mandatory demand up to what still packs from
// scratch, cycles a few dozen band blocks through its gaps so it fragments,
// and runs until a ready mandatory pair forces a compaction, or, built to
// stop there, until one forces the first downward repack. The doubled size
// draws twice the blocks at half the texels each: per-layer fill stays, and
// blocks per layer double.

use std::sync::OnceLock;

use postretro_level_loader::LightmapTarget;

use super::compaction_scale_tests::{
    Rng, SCALE_ALIGN, SCALE_EDGE, hallway_mix, scratch_layers,
};
use super::pool_test_fixtures::*;
use super::*;

/// The pool under test's layers, plus its spare.
pub(super) const CAPPED_LAYERS: u32 = 4;

/// The hallway's extents shrink by this on each side at the first size: about
/// 1,040 of them, aligned, cover four layers.
const SHRINK: u32 = 5;

/// Blocks drawn at the first size. The demand settles near 900, so arrivals
/// keep finding blocks nobody targets.
const CANDIDATES: usize = 1400;

/// Band targets at the first size. Mandatory arrivals evict most of them from
/// a full pool, so under 3% of what it holds is band: at least 97% is
/// mandatory, as on the hallway's pool.
const BAND_TARGETS: usize = 40;

/// Drains a history may take to reach its compaction.
const MAX_DRAINS: usize = 2000;

const SEED: u64 = 7;

/// Which capped pool: about 900 blocks, or twice that at half the texels each;
/// or the first draw with one block in [`LARGE_EVERY`] a large one, a mix
/// whose mean area its few large blocks set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CappedSize {
    Base,
    Doubled,
    Bimodal,
}

impl CappedSize {
    pub(super) fn factor(self) -> usize {
        match self {
            CappedSize::Base | CappedSize::Bimodal => 1,
            CappedSize::Doubled => 2,
        }
    }
}

/// One drawn block in this many is large in the bimodal mix.
const LARGE_EVERY: usize = 20;

/// The bimodal mix's large block: half a layer wide, a quarter tall.
const LARGE: (u32, u32) = (SCALE_EDGE / 2, SCALE_EDGE / 4);

/// One drain of a history, as the controller would send it.
#[derive(Debug, Default)]
struct Step {
    set: Vec<LightmapTarget>,
    remove: Vec<u32>,
    ready: Vec<u32>,
}

/// The drain a capped pool's history stops before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CappedDrain {
    /// Its first compaction, planned or rolled back.
    Compaction,
    /// Its first downward repack, whose copies the drain schedules: earlier
    /// than its first compaction.
    Downward,
}

/// A capped pool one drain before its compaction, or another
/// [`CappedDrain`]: the model as the history left it, and that drain.
pub(super) struct CappedPool {
    pub model: LightmapPoolModel,
    pub set: Vec<LightmapTarget>,
    pub remove: Vec<u32>,
    pub ready: Vec<u32>,
    /// Drains the history ran before the one it stops at.
    pub drains: usize,
}

/// A capped pool's history through its first compaction. Choosing the drains
/// packs the demand from scratch for every arrival tried, which costs far
/// more than planning them.
struct Recording {
    extents: Vec<(u32, u32)>,
    /// Every drain in order; the last is the first compaction.
    steps: Vec<Step>,
    /// The first downward repack's index in `steps`.
    downward: Option<usize>,
}

/// By [`CappedSize`]. A recording's first caller makes it while any other
/// caller of the same one waits.
static RECORDINGS: [OnceLock<Recording>; 3] = [const { OnceLock::new() }; 3];

impl Recording {
    /// The draw and the history are seeded and fixed, so one recording serves
    /// the whole process.
    fn of(size: CappedSize) -> &'static Self {
        RECORDINGS[size as usize].get_or_init(|| Self::run(size))
    }

    /// Run the history to its first compaction, planned or rolled back.
    fn run(size: CappedSize) -> Self {
        let extents = capped_extents(size);
        let mut steps = Vec::new();
        let mut downward = None;
        let mut model = capped_model(&extents);
        let mut history = History::new(size);
        loop {
            assert!(
                steps.len() < MAX_DRAINS,
                "the {size:?} capped pool reached no compaction in {MAX_DRAINS} drains"
            );
            let step = history.next(&extents, &model);
            let plan = model.plan_drain(request(&step));
            let pool = &plan.pools[POOL];
            assert_eq!(pool.growth, None, "the demand packs, so it needs no growth");
            if downward.is_none() && pool.repack == Some(RepackKind::Downward) {
                downward = Some(steps.len());
            }
            let compacts = matches!(pool.repack, Some(RepackKind::Compaction(_)))
                || pool.compaction_rolled_back;
            steps.push(step);
            if compacts {
                return Self {
                    extents,
                    steps,
                    downward,
                };
            }
        }
    }

    /// `stop`'s first drain, as an index in `steps`.
    fn index_of(&self, stop: CappedDrain) -> usize {
        match stop {
            CappedDrain::Compaction => self.steps.len() - 1,
            CappedDrain::Downward => self
                .downward
                .expect("the history repacks downward before it compacts"),
        }
    }
}

impl CappedPool {
    /// The pool one drain before its history's first compaction. Every build
    /// replays the same recorded drains on a fresh model, so every build
    /// returns the same pool and shares nothing with another.
    pub(super) fn build(size: CappedSize) -> Self {
        Self::build_to(size, CappedDrain::Compaction)
    }

    /// [`build`](Self::build), stopping before `stop`'s first drain.
    pub(super) fn build_to(size: CappedSize, stop: CappedDrain) -> Self {
        let recording = Recording::of(size);
        let drains = recording.index_of(stop);
        let mut model = capped_model(&recording.extents);
        for step in &recording.steps[..drains] {
            model.plan_drain(request(step));
        }
        let stop = &recording.steps[drains];
        Self {
            model,
            set: stop.set.clone(),
            remove: stop.remove.clone(),
            ready: stop.ready.clone(),
            drains,
        }
    }

    /// Plan the drain the history stopped before: the compacting one, for a
    /// pool from [`build`](Self::build).
    pub(super) fn plan_compaction(&mut self) -> &DrainPlan {
        self.model.plan_drain(DrainRequest {
            target_reset: None,
            target_set: &self.set,
            target_remove: &self.remove,
            ready: &self.ready,
            waiters: &[],
            cut: &[],
            bounds: DrainBounds::Play,
        })
    }
}

fn request(step: &Step) -> DrainRequest<'_> {
    DrainRequest {
        target_reset: None,
        target_set: &step.set,
        target_remove: &step.remove,
        ready: &step.ready,
        waiters: &[],
        cut: &[],
        bounds: DrainBounds::Play,
    }
}

/// A capped pool's model. Its history applies every repack in the drain that
/// plans it, so the pool it reaches stands one drain before its compaction; a
/// test that slices that compaction sets the bound back.
fn capped_model(extents: &[(u32, u32)]) -> LightmapPoolModel {
    let mut model = test_model(extents.to_vec(), SCALE_ALIGN, SCALE_EDGE, CAPPED_LAYERS, u32::MAX)
        .expect("every capped extent fits a layer");
    assert_eq!(model.pool(POOL).layers(), CAPPED_LAYERS);
    model.set_repack_copies_per_drain(usize::MAX);
    model
}

/// The hallway mix drawn with replacement and shrunk. The doubled size halves
/// each block's longer side, so it holds half the texels. The bimodal mix
/// swaps one draw in [`LARGE_EVERY`] for a [`LARGE`] block.
fn capped_extents(size: CappedSize) -> Vec<(u32, u32)> {
    let mix = hallway_mix();
    let mut rng = Rng::new(SEED);
    (0..CANDIDATES * size.factor())
        .map(|at| {
            let (w, h) = mix[rng.below(mix.len())];
            let (w, h) = (w.div_ceil(SHRINK), h.div_ceil(SHRINK));
            match size {
                CappedSize::Base => (w, h),
                CappedSize::Doubled if w >= h => (w.div_ceil(2), h),
                CappedSize::Doubled => (w, h.div_ceil(2)),
                CappedSize::Bimodal if at % LARGE_EVERY == 0 => LARGE,
                CappedSize::Bimodal => (w, h),
            }
        })
        .collect()
}

/// What a history has targeted, and the generator that draws its drains.
struct History {
    rng: Rng,
    factor: usize,
    /// Mandatory targets: every one packs from scratch into the pool.
    demand: Vec<u32>,
    band: Vec<u32>,
}

impl History {
    fn new(size: CappedSize) -> Self {
        Self {
            // Its own stream: the draw of extents does not shift the history.
            rng: Rng::new(SEED.wrapping_add(1)),
            factor: size.factor(),
            demand: Vec::new(),
            band: Vec::new(),
        }
    }

    /// The next drain: a few band targets leave and a few mandatory ones,
    /// arrivals join while the demand still packs into the pool, and new band
    /// targets refill the band. Every new target's pair is ready at once.
    fn next(&mut self, extents: &[(u32, u32)], model: &LightmapPoolModel) -> Step {
        let rng = &mut self.rng;
        let mut step = Step::default();
        for _ in 0..rng.below(4 * self.factor) {
            if !self.band.is_empty() {
                step.remove.push(self.band.swap_remove(rng.below(self.band.len())));
            }
        }
        for _ in 0..rng.below(5 * self.factor) {
            if !self.demand.is_empty() {
                step.remove.push(self.demand.swap_remove(rng.below(self.demand.len())));
            }
        }
        let taken = |block: u32, demand: &[u32], band: &[u32], step: &Step| {
            demand.contains(&block)
                || band.contains(&block)
                || step.remove.contains(&block)
                || step.set.iter().any(|t| t.block == block)
        };
        for _ in 0..4 * self.factor + rng.below(30 * self.factor) {
            let block = rng.below(extents.len()) as u32;
            if taken(block, &self.demand, &self.band, &step) {
                continue;
            }
            self.demand.push(block);
            if scratch_layers(extents, &self.demand) <= CAPPED_LAYERS {
                step.set.push(mandatory(block));
                if !model.is_resident(block) {
                    step.ready.push(block);
                }
            } else {
                self.demand.pop();
            }
        }
        let band_targets = BAND_TARGETS * self.factor;
        for _ in 0..band_targets {
            if self.band.len() >= band_targets {
                break;
            }
            let block = rng.below(extents.len()) as u32;
            if taken(block, &self.demand, &self.band, &step) {
                continue;
            }
            self.band.push(block);
            // A baked band lead is never 0.
            step.set.push(band(block, 1 + rng.below(8) as u32));
            if !model.is_resident(block) {
                step.ready.push(block);
            }
        }
        // A band target the pool refused or evicted stays targeted and cycles
        // out at a later band departure, like any other.
        step
    }
}
