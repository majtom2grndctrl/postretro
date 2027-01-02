//! A [`Pair`] whose levels stream SH and lightmap both, watched every frame:
//! no two pool changes overlap, what the eye's cell needs is resident or
//! counted as missing, and no probe pool changes size.
//! See: context/lib/testing_guide.md

use std::collections::{BTreeMap, BTreeSet};

use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::pool_window_cost::{WindowedLightmapPools, WindowedPools};
use postretro_level_format::reflection_probes::{WATER_PROBE_CEILING, stream_pool_slots};
use postretro_level_format::sh_pool_size::{ShPoolBound, ShPoolLayers, ShPoolLimits, plan_sh_pool};
use postretro_level_loader::LevelWorld;
use postretro_memory::Family;
use postretro_render_cpu::seam_window::SeamWindow;
use postretro_render_cpu::sh_residency::plan_sh_residency;

use super::super::super::parked::parked;
use super::super::super::sh::sh_state;
use super::super::pair::LevelStaging;
use super::level::{CELLS, PROBE_BOUND, SeamLevel, Weight, mandatory};
use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::render::{ShPoolStepKind, ShPoolStepStage};
use crate::session::probe_residency::test_fixture::PROBES;
use crate::sh_streaming::controller::{ClusterResidencyState, ShResidencyCounters};

/// Cells of either level. The lighter one is left from the first and has its
/// other seam in the second; the heavier is entered in the third.
pub(super) const REGION: u32 = 0;
/// In the first seam's window past its region, and the other seam's region.
pub(super) const HOP_RING: u32 = 1;
/// In the other seam's window alone.
pub(super) const OUTSIDE: u32 = 2;
pub(super) const ENTRY_REGION: u32 = 2;
pub(super) const ENTRY_HOP_RING: u32 = 3;

/// The seam's cell of [`left_case_short_of_lightmap`], and one in its window
/// alone whose lightmap demand takes as many texels.
pub(super) const CROWDED_REGION: u32 = 3;
pub(super) const CROWDED_HOP_RING: u32 = 2;

/// What a search for the least target goes up by.
pub(super) const STEP: u64 = 256 * 1024;

/// More than play leaves between a change that ends and the next.
pub(super) const LONG_WAIT: usize = 60;

pub(super) fn left_case() -> CommitCase {
    case(
        "left",
        Weight::Lighter,
        &[(SEAM, REGION), (OTHER_SEAM, HOP_RING)],
    )
}

/// [`left_case`] with the other seam's SH bound cut to the first's, which
/// leaves out the demand of the cell only its own window holds.
pub(super) fn left_case_short_of_sh() -> CommitCase {
    CommitCase {
        edit_world: Some(|world| {
            lit(world);
            let windows = world.seam_windows.as_mut().expect("it has windows");
            windows.records[1].sh_bound = windows.records[0].sh_bound.clone();
        }),
        ..left_case()
    }
}

/// The heavier level with its one seam in the fourth cell, and that window's
/// lightmap bound cut below what the cell's own demand takes.
pub(super) fn left_case_short_of_lightmap() -> CommitCase {
    CommitCase {
        edit_world: Some(|world| {
            lit(world);
            let windows = world.seam_windows.as_mut().expect("it has windows");
            windows.records[0].lightmap_layers.lightmap = 1;
        }),
        ..case("left", Weight::Heavier, &[(SEAM, CROWDED_REGION)])
    }
}

/// The lighter level with its one seam at `cell`.
pub(super) fn left_case_at(cell: u32) -> CommitCase {
    case("left", Weight::Lighter, &[(SEAM, cell)])
}

pub(super) fn entered_case(seam: &str) -> CommitCase {
    case("entered", Weight::Heavier, &[(seam, ENTRY_REGION)])
}

/// [`entered_case`] with both seams at its one entry.
pub(super) fn entered_case_by_either_seam() -> CommitCase {
    let seams = [(SEAM, ENTRY_REGION), (OTHER_SEAM, ENTRY_REGION)];
    case("entered", Weight::Heavier, &seams)
}

fn case(label: &'static str, weight: Weight, seams: &[(&str, u32)]) -> CommitCase {
    let level = SeamLevel::write(weight, seams);
    CommitCase {
        label,
        map: level.path().to_path_buf(),
        prm_root: dev_prm_root(),
        content_root: dev_content_root(),
        edit_world: Some(lit),
        edit_hand_out: None,
        models: &[],
        frame: true,
        _keep: Box::new(level),
    }
}

/// Every cell drawn, under the one light its sparse rows hold.
pub(super) fn lit(world: &mut LevelWorld) {
    for cell in &mut world.cells {
        cell.is_drawable = true;
    }
    world.lights = vec![postretro_level_loader::MapLight {
        animated_slot: Some(0),
        color: [1.0; 3],
        ..map_light("lamp", [0.0; 3])
    }];
    world.light_influences = vec![postretro_render_data::influence::LightInfluence {
        center: Vec3::ZERO,
        radius: 1000.0,
    }];
}

/// Where a level's pools stand: lightmap layers, then dense SH slots.
pub(super) type Sizes = (u32, u32);

/// What sizes `world`'s pools at any bound.
pub(super) fn windowed(world: &LevelWorld) -> WindowedPools {
    let manifest = world.sh_stream_manifest().expect("its SH streams");
    let plan = plan_sh_residency(manifest, &world.cells, world.baked_max_lead()).unwrap();
    let lightmap = world.lightmap_stream_manifest().expect("it streams");
    let blocks = (lightmap.lightmap_index(), lightmap.shadowmask_index());
    let lightmap = WindowedLightmapPools::of_indices(blocks.0, blocks.1);
    crate::render::windowed_level_pools(world, Some(plan.whole_pool()), lightmap).unwrap()
}

/// The bound a level's whole map was compiled at.
pub(super) fn whole_map(world: &LevelWorld) -> (PerPool<u32>, ShPoolBound) {
    let lightmap = world.lightmap_stream_manifest().unwrap().pool_bound();
    let sh = windowed(world).sh.unwrap().whole_map;
    (lightmap.expect("it stores its bound").layers(), sh)
}

/// The bound compiled for `world`'s window at `seam`.
pub(super) fn window(world: &LevelWorld, seam: &str) -> (PerPool<u32>, ShPoolBound) {
    let window = SeamWindow::of_level(world, seam).expect("it has a window there");
    (window.pools.lightmap, window.pools.sh)
}

/// Where the pools of a level first sized for `first` stand at `bound`.
fn sizes_at(
    world: &LevelWorld,
    first: &(PerPool<u32>, ShPoolBound),
    bound: &(PerPool<u32>, ShPoolBound),
) -> Sizes {
    let pools = windowed(world);
    let map = pools.sh.unwrap().map;
    let shape = |bound, layers| {
        let plan = plan_sh_pool(&map, bound, layers, &ShPoolLimits::ENGINE);
        plan.unwrap().shape
    };
    let session = shape(&first.1, ShPoolLayers::First);
    let slots = shape(&bound.1, ShPoolLayers::Session(session)).slots;
    (pools.lightmap.unwrap().layers_at(bound.0).lightmap, slots)
}

/// The sizes a level's pools take around its seams.
#[derive(Debug, Clone, Copy)]
pub(super) struct SeamSizes {
    pub(super) whole: Sizes,
    pub(super) window: Sizes,
}

impl SeamSizes {
    /// Of a level that was running before its window at `seam` came into it.
    pub(super) fn left(world: &LevelWorld, seam: &str) -> Self {
        let whole = whole_map(world);
        Self {
            whole: sizes_at(world, &whole, &whole),
            window: sizes_at(world, &whole, &window(world, seam)),
        }
    }

    /// Of a level whose first pools take its window at `seam`.
    pub(super) fn entered(world: &LevelWorld, seam: &str) -> Self {
        let window = window(world, seam);
        Self {
            whole: sizes_at(world, &window, &whole_map(world)),
            window: sizes_at(world, &window, &window),
        }
    }
}

pub(super) struct Walk {
    pub(super) pair: Pair,
    /// The memory target, but for staging. How much a level holds of its own
    /// depends on how soon the GPU gives it back, so the renderer's target
    /// rises and falls with it: the pools alone decide what fits.
    target: u64,
    weight: Weight,
    /// Every size the running level's pools stood at, repeats left out.
    pub(super) sizes: Vec<Sizes>,
    /// Set once all the eye's cell needs is resident: from there to the next
    /// move, none of it may go missing.
    settled: bool,
    /// Each level's probe pool bytes, which never change.
    probes: BTreeMap<LevelSetId, u64>,
    /// The level whose first pools are being made.
    making: Option<LevelSetId>,
    /// Levels whose first pools were made.
    made: BTreeSet<LevelSetId>,
}

impl Walk {
    /// The level left, alone and settled with the eye in `eye`.
    pub(super) fn start(test: &str, case: &CommitCase, eye: u32) -> Option<Self> {
        Self::start_as(test, case, Weight::Lighter, eye)
    }

    /// The level entered, in the other's place.
    pub(super) fn start_heavier(test: &str, case: &CommitCase, eye: u32) -> Option<Self> {
        Self::start_as(test, case, Weight::Heavier, eye)
    }

    fn start_as(test: &str, case: &CommitCase, weight: Weight, eye: u32) -> Option<Self> {
        let mut pair = Pair::start_in(test, case, eye)?;
        pair.staging = Some(LevelStaging::since(&pair.level_staging()));
        let mut walk = Self {
            pair,
            target: u64::MAX,
            weight,
            sizes: Vec::new(),
            settled: false,
            probes: BTreeMap::new(),
            making: None,
            made: BTreeSet::new(),
        };
        walk.until("what the eye needs", Self::resident);
        Some(walk)
    }

    pub(super) fn world(&self) -> &LevelWorld {
        self.pair.app.level.as_ref().unwrap()
    }

    pub(super) fn set_target(&mut self, bytes: u64) {
        self.target = bytes;
        self.follow_staging();
    }

    pub(super) fn target(&self) -> u64 {
        self.target
    }

    /// What the ledger holds but for staging.
    pub(super) fn held_bytes(&self) -> u64 {
        self.pair.held_but_staging()
    }

    fn follow_staging(&mut self) {
        let staging = self.pair.staging_weighed();
        self.pair.set_target(self.target.saturating_add(staging));
    }

    /// The eye's next cell.
    pub(super) fn look_from(&mut self, cell: u32) {
        self.settled &= self.pair.eye == cell;
        self.pair.eye = cell;
    }

    /// The load beside's set, once one is reserved for it.
    pub(super) fn beside(&self) -> Option<LevelSetId> {
        let loads = &self.pair.app.level_loads;
        if held(&self.pair.app) {
            return Some(held_set(&self.pair.app));
        }
        loads.staged().and_then(|stages| stages.set())
    }

    /// The held level commits, and the running one leaves.
    pub(super) fn commit(&mut self) {
        commit_held(&mut self.pair.app);
        self.entered(Weight::Heavier);
    }

    pub(super) fn entered(&mut self, weight: Weight) {
        self.weight = weight;
        self.settled = false;
        self.sizes.clear();
    }

    /// The frame that makes the swap the last one queued, to a level of the
    /// other weight, its eye in `eye`.
    pub(super) fn swap(&mut self, eye: u32) {
        assert!(self.pair.app.seam_transition.swap_queued());
        let left = self.pair.running();
        self.pair.eye = eye;
        self.follow_staging();
        self.pair.frame();
        assert_ne!(self.pair.running(), left, "it swapped");
        self.entered(match self.weight {
            Weight::Lighter => Weight::Heavier,
            Weight::Heavier => Weight::Lighter,
        });
    }

    pub(super) fn bytes(&self, set: LevelSetId, family: Family) -> u64 {
        let families = self.pair.renderer().memory_snapshot().families;
        let of_set = families.iter().filter(|row| row.lifetime == set.lifetime());
        let rows = of_set.filter(|row| row.family == family);
        rows.map(|row| row.bytes()).sum()
    }

    /// What `set` holds of its lightmap, and of its SH: the pools, and the
    /// little that goes with them.
    pub(super) fn family_bytes(&self, set: LevelSetId) -> (u64, u64) {
        (
            self.bytes(set, Family::Lightmap),
            self.bytes(set, Family::Sh),
        )
    }

    pub(super) fn pool_bytes(&self, set: LevelSetId) -> u64 {
        let (lightmap, sh) = self.family_bytes(set);
        lightmap + sh
    }

    pub(super) fn sh_counters(&self) -> ShResidencyCounters {
        sh_state(&self.pair.app, self.pair.running()).counters
    }

    pub(super) fn sizes_of(&self, set: LevelSetId) -> Sizes {
        let sh = self.pair.renderer().sh_residency_snapshot(set).unwrap();
        (self.pair.layers_of(set), sh.dense_slot_capacity)
    }

    pub(super) fn sizes_now(&self) -> Sizes {
        self.sizes_of(self.pair.running())
    }

    pub(super) fn changing(&self, set: LevelSetId) -> usize {
        self.pair.changing(set)
    }

    /// Whether `set`'s SH pools are growing for what its demand needs.
    pub(super) fn sh_grows_for_a_need(&self, set: LevelSetId) -> bool {
        let step = self.pair.renderer().sh_pool_step(set).ok().flatten();
        step.is_some_and(|step| {
            step.kind == ShPoolStepKind::Need && step.stage != ShPoolStepStage::Waiting
        })
    }

    fn cluster(&self, cluster: u32) -> Option<ClusterResidencyState> {
        let session = self.pair.app.session.as_ref().unwrap();
        let load = session.streaming.load(self.pair.running()).unwrap();
        load.sh().unwrap().controller().state(cluster)
    }

    pub(super) fn cluster_is_sampled(&self, cluster: u32) -> bool {
        self.cluster(cluster) == Some(ClusterResidencyState::Sampleable)
    }

    fn block_is_in(&self, block: u32) -> bool {
        self.pair.controller().phase(block) == BlockPhase::Installed
    }

    /// Blocks and clusters of `cells` that are not resident.
    fn missing(&self, cells: impl IntoIterator<Item = u32>) -> (Vec<u32>, Vec<u32>) {
        let cells: BTreeSet<u32> = cells.into_iter().collect();
        let blocks = cells.iter().flat_map(|&cell| self.weight.blocks_of(cell));
        (
            blocks.filter(|&block| !self.block_is_in(block)).collect(),
            cells
                .iter()
                .copied()
                .filter(|&cell| !self.cluster_is_sampled(cell))
                .collect(),
        )
    }

    /// Everything the eye's cell cannot do without is there.
    pub(super) fn resident(&self) -> bool {
        self.missing(mandatory(self.pair.eye)) == (Vec::new(), Vec::new())
    }

    /// The held level streams all its entry needs.
    pub(super) fn beside_settled(&self) -> bool {
        let session = self.pair.app.session.as_ref().unwrap();
        let load = self.beside().and_then(|set| session.streaming.load(set));
        load.is_some_and(|load| {
            let settle = load.settle_report();
            [StreamResource::Sh, StreamResource::LightmapBlock]
                .into_iter()
                .all(|resource| settle[resource] == ResourceSettle::Settled)
        })
    }

    pub(super) fn frame(&mut self) {
        let running = self.pair.running();
        let beside = self.beside();
        self.follow_staging();
        self.pair.frame();
        self.check_changes(running, beside);
        self.check_demand();
        self.check_probes(running, beside);
        let sizes = self.sizes_now();
        if self.sizes.last() != Some(&sizes) {
            self.sizes.push(sizes);
        }
    }

    fn check_changes(&mut self, running: LevelSetId, beside: Option<LevelSetId>) {
        let ended = self.pair.ended.last().map(|ended| ended.change.set);
        self.made
            .extend(self.making.take_if(|making| ended == Some(*making)));
        if let Some(set) = beside.filter(|set| ended != Some(*set) && !self.made.contains(set))
            && self.pool_bytes(set) > 0
        {
            self.making = Some(set);
        }
        let changing = [Some(running), beside].into_iter().flatten();
        let changing: usize = changing.map(|set| self.changing(set)).sum();
        let changing = changing + usize::from(self.making.is_some());
        // Alone, only planned changes take turns: what each family's demand
        // needs starts at once, as in any level.
        let alone = !self.pair.renderer().guards_residency();
        let needed = usize::from(alone && self.sh_grows_for_a_need(running));
        let changing = changing - needed;
        assert!(changing <= 1, "{changing} at once: {}", self.standing());
    }

    fn check_demand(&mut self) {
        if self.resident() {
            self.settled = true;
            return;
        }
        assert!(!self.settled, "it went missing: {}", self.standing());
        let (blocks, clusters) = self.missing([self.pair.eye]);
        let sh = self.sh_counters();
        let lightmap = self.pair.controller().counters();
        for (missing, counted) in [
            (blocks, lightmap.last_frame_drawn_not_resident),
            (clusters, sh.last_frame_drawn_not_resident),
        ] {
            let told = missing.is_empty() || counted > 0;
            assert!(told, "{missing:?} go uncounted: {}", self.standing());
        }
    }

    fn check_probes(&mut self, running: LevelSetId, beside: Option<LevelSetId>) {
        // A level still being built has not made them all.
        let beside = beside.filter(|_| held(&self.pair.app));
        for set in [Some(running), beside].into_iter().flatten() {
            let bytes = self.bytes(set, Family::ReflectionProbes);
            if bytes > 0 {
                let first = *self.probes.entry(set).or_insert(bytes);
                assert_eq!(bytes, first, "{set:?}'s probe pools changed size");
            }
        }
        let report = self.pair.renderer().reflection_probe_residency_report();
        let whole_map = stream_pool_slots(PROBE_BOUND, WATER_PROBE_CEILING, PROBES as usize);
        assert_eq!(report.unwrap().pools[0].slots as usize, whole_map);
    }

    fn standing(&self) -> String {
        format!(
            "eye in {}, at {:?}, missing {:?} of {:?}, ended {:?}, {:?}",
            self.pair.eye,
            self.sizes_now(),
            self.missing(0..CELLS),
            mandatory(self.pair.eye).collect::<Vec<_>>(),
            self.pair.ended,
            self.pair.app.level_loads,
        )
    }

    pub(super) fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    pub(super) fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "{what}: never happened; {}",
                self.standing()
            );
            self.frame();
        }
    }

    /// The load beside waits for its pools alone, and has none.
    pub(super) fn until_beside_waits_for_its_pools(&mut self) {
        self.until("the load beside waiting for its pools", |walk| {
            parked(&walk.pair.app)
        });
        let beside = self.beside().expect("a load beside");
        assert_eq!(self.pool_bytes(beside), 0, "{}", self.standing());
    }

    /// Frames until `done`, the target [`STEP`] higher every few of them.
    pub(super) fn raise_target_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "{what}: at no target; {}",
                self.standing()
            );
            self.set_target(self.target + STEP);
            self.frames(3);
        }
    }
}
