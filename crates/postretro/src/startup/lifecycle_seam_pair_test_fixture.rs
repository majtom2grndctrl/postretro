//! Two levels of a seam on a real offscreen renderer: the running one's frames
//! with its eye in one cell, a load through the seam beside it, and what every
//! change the fit guard let start held.
//! See: context/lib/testing_guide.md

use std::collections::BTreeMap;
use std::sync::Arc;

use postretro_entities::{EntityId, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_level_format::lightmap::{DIRECTION_TEXEL_BYTES, IRRADIANCE_TEXEL_BYTES};
use postretro_level_format::memory_target::{
    SHARED_FRAME_STAGING_BYTES, SHARED_UPLOAD_BLOCK_BYTES,
};
use postretro_memory::{Family, Lifetime};
use postretro_render_cpu::fit_guard::ChangeCause;
use postretro_renderer::{ShPoolStepStage, WeighedChange};

use super::*;
use crate::lightmap_streaming::controller::{BlockPhase, LightmapResidencyController};

/// Far past what any wait here takes.
pub(super) const PATIENCE: Duration = Duration::from_secs(40);

pub(super) const SEAM: &str = "gate";
pub(super) const OTHER_SEAM: &str = "hatch";
/// One lightmap pool layer: irradiance, and directions at a quarter the texels.
/// A pool takes one more than its size, spare.
pub(super) const LAYER_BYTES: u64 =
    2048 * 2048 * (IRRADIANCE_TEXEL_BYTES as u64) + 1024 * 1024 * (DIRECTION_TEXEL_BYTES as u64);

/// What offscreen captures may hold past a projection, and no frame a player
/// sees makes. Each makes a color target and a readback buffer, and the ledger
/// counts the last frame's until the GPU reports that frame done. That may come
/// before the change is weighed, so its projection counts neither frame's.
pub(super) const CAPTURE_BYTES: u64 = 2 * 2 * (64 * 64 * 4);

/// The least and the most staging each level held for its own streaming, and
/// the highest target set, while any one change may have been under way.
#[derive(Debug)]
pub(super) struct LevelStaging {
    pub(super) bytes: BTreeMap<Lifetime, (u64, u64)>,
    target: u64,
}

impl LevelStaging {
    fn see(&mut self, now: &BTreeMap<Lifetime, u64>, target: u64) {
        for &level in now.keys() {
            // It held none in the frames that showed none.
            self.bytes.entry(level).or_insert((0, 0));
        }
        for (level, (least, most)) in &mut self.bytes {
            let now = now.get(level).copied().unwrap_or(0);
            (*least, *most) = (now.min(*least), now.max(*most));
        }
        self.target = self.target.max(target);
    }

    pub(super) fn since(now: &BTreeMap<Lifetime, u64>) -> Self {
        let bytes = now.iter().map(|(&level, &bytes)| (level, (bytes, bytes)));
        Self {
            bytes: bytes.collect(),
            target: 0,
        }
    }

    /// What it may have grown by past `change`'s projection. A load's price has
    /// room for its own.
    pub(super) fn unpriced_growth(&self, change: &WeighedChange) -> u64 {
        let priced = change.cause == ChangeCause::FirstAllocation;
        let priced = priced.then(|| change.change.set.lifetime());
        let levels = self.bytes.iter();
        let levels = levels.filter(|(level, _)| Some(**level) != priced);
        levels.map(|(_, (least, most))| most - least).sum()
    }
}

/// The running level, its eye in one cell a frame, and every change the guard
/// ended since the last look.
pub(super) struct Pair {
    pub(super) app: App,
    exit: TestExit,
    pub(super) eye: u32,
    /// Cells a planar mirror shows beside the eye's, ascending.
    pub(super) mirrored: Vec<u32>,
    /// The cell the held level's streaming settles on, if it does.
    pub(super) settled_on: Option<u32>,
    /// Its frames do all play does of a seam, from [`Self::play_toward`] on.
    played: bool,
    pub(super) ended: Vec<WeighedChange>,
    target: u64,
    /// Levels' own staging since the last change ended, for a test whose levels
    /// hold much of it: no projection counts what a running level's grows by.
    pub(super) staging: Option<LevelStaging>,
    /// The staging seen during each of `ended`, in its order.
    pub(super) staged: Vec<LevelStaging>,
    /// Every size the running level's pool stood at, repeats left out.
    pub(super) sizes: Vec<u32>,
    /// A growth the running level needs may pass the target, beside a load that
    /// holds nothing yet.
    pub(super) needs_pass_the_target: bool,
}

impl Pair {
    /// `case` running, the eye in `eye`, and nothing waited for.
    pub(super) fn start_in(test: &str, case: &CommitCase, eye: u32) -> Option<Self> {
        let (app, exit) = running_level(test, case)?;
        Some(Self {
            app,
            exit,
            eye,
            mirrored: Vec::new(),
            settled_on: None,
            played: false,
            ended: Vec::new(),
            target: u64::MAX,
            staging: None,
            staged: Vec::new(),
            sizes: Vec::new(),
            needs_pass_the_target: false,
        })
    }

    pub(super) fn renderer(&self) -> &Renderer {
        self.app.renderer.as_ref().unwrap()
    }

    pub(super) fn set_target(&mut self, bytes: u64) {
        self.target = bytes;
        let renderer = self.app.renderer.as_mut().unwrap();
        renderer.set_fit_guard_target(bytes);
    }

    pub(super) fn held_bytes(&self) -> u64 {
        let families = self.renderer().memory_snapshot().families;
        families.iter().map(|family| family.bytes()).sum()
    }

    /// What the ledger holds but for staging.
    pub(super) fn held_but_staging(&self) -> u64 {
        let families = self.renderer().memory_snapshot().families;
        let rest = families.iter().filter(|row| row.family != Family::Staging);
        rest.map(|row| row.bytes()).sum()
    }

    /// All the staging a change is weighed at: the most the device may hold,
    /// whatever it holds now, and what the levels do. The upload thread lets
    /// its own go after a second of rest, so a target must not read that.
    pub(super) fn staging_weighed(&self) -> u64 {
        let levels: u64 = self.level_staging().values().sum();
        SHARED_UPLOAD_BLOCK_BYTES + SHARED_FRAME_STAGING_BYTES + levels
    }

    /// A target that leaves `room` past what is held.
    pub(super) fn target_with_room_for(&self, room: u64) -> u64 {
        self.held_but_staging() + self.staging_weighed() + room
    }

    /// What each level holds to stage its own streaming in.
    pub(super) fn level_staging(&self) -> BTreeMap<Lifetime, u64> {
        let families = self.renderer().memory_snapshot().families;
        let staging = families.iter().filter(|row| row.family == Family::Staging);
        let levels = staging.filter(|row| row.lifetime != Lifetime::Device);
        levels.map(|row| (row.lifetime, row.bytes())).collect()
    }

    /// Changes of `set`'s pools begun and not over: a new generation is being
    /// made, or the one it replaces has yet to leave the ledger.
    pub(super) fn changing(&self, set: LevelSetId) -> usize {
        let renderer = self.renderer();
        let lightmap = renderer.lightmap_pools_change(set) == Ok(true);
        let step = renderer.sh_pool_step(set).ok().flatten();
        let sh = step.is_some_and(|step| step.stage != ShPoolStepStage::Waiting);
        usize::from(lightmap) + usize::from(sh)
    }

    pub(super) fn running(&self) -> LevelSetId {
        active_set(&self.app).expect("a running level")
    }

    pub(super) fn layers_of(&self, set: LevelSetId) -> u32 {
        let counters = self.renderer().lightmap_stream_counters(set).unwrap();
        counters.pool_layers.lightmap
    }

    pub(super) fn layers(&self) -> u32 {
        self.layers_of(self.running())
    }

    pub(super) fn need_growths(&self) -> u64 {
        let counters = self.renderer().lightmap_stream_counters(self.running());
        counters.unwrap().growths.lightmap
    }

    /// What the frame draws: the eye's cell, and the mirror's.
    pub(super) fn drawn(&self) -> Vec<u32> {
        let drawn = self.mirrored.iter().copied().chain([self.eye]);
        let drawn: std::collections::BTreeSet<u32> = drawn.collect();
        drawn.into_iter().collect()
    }

    pub(super) fn controller(&self) -> &LightmapResidencyController {
        let session = self.app.session.as_ref().unwrap();
        let load = session.streaming.load(self.running()).unwrap();
        load.lightmap().unwrap().controller()
    }

    /// Every lightmap block's, in block order.
    pub(super) fn phases(&self) -> Vec<BlockPhase> {
        let level = self.app.level.as_ref().unwrap();
        let manifest = level.lightmap_stream_manifest().unwrap();
        let blocks = manifest.lightmap_index().records.len() as u32;
        let controller = self.controller();
        (0..blocks).map(|block| controller.phase(block)).collect()
    }

    /// From here the eye alone starts and stops loads: every seam leads to
    /// `beyond`.
    pub(super) fn play_toward(&mut self, beyond: &CommitCase) {
        use_case(&mut self.app, beyond, |_| {});
        let targets = &self.app.level.as_ref().unwrap().seams.seams;
        let path = beyond.map.to_str().expect("a plain path");
        let entries = targets
            .iter()
            .map(|seam| catalog_map(&seam.target, path, "Beyond", &[]));
        let entries = entries.collect();
        let ctx = script_ctx(&self.app);
        ctx.data_registry.borrow_mut().replace_maps(entries);
        self.played = true;
    }

    /// From here no frame starts a load.
    pub(super) fn stop_loading_ahead(&mut self) {
        self.played = false;
    }

    pub(super) fn begin(&mut self, beside: &CommitCase) -> bool {
        self.begin_through(SEAM, beside)
    }

    pub(super) fn begin_through(&mut self, seam: &str, beside: &CommitCase) -> bool {
        self.begin_edited(seam, beside, |_| {})
    }

    pub(super) fn begin_edited(
        &mut self,
        seam: &str,
        beside: &CommitCase,
        extra: impl Fn(&mut LevelPrepInputs) + 'static,
    ) -> bool {
        use_case(&mut self.app, beside, extra);
        let load = beside.beside_load(&self.app);
        self.app
            .begin_level_load_beside(load, SetBuild::ThroughSeam(Arc::from(seam)))
    }

    /// Suspended, and `case` loaded in the level's place once resumed: on a
    /// renderer that knows neither level.
    pub(super) fn suspend_and_load(&mut self, case: &CommitCase) {
        self.app.suspend_platform();
        let resumed = crate::level_load::test_support::offscreen_renderer_or_skip("resume");
        self.app.renderer = Some(resumed.expect("the first renderer built"));
        self.app.boot_state = BootState::Frontend;
        use_case(&mut self.app, case, |_| {});
        request_path(&mut self.app, &case.map);
        run_to_commit(&mut self.app, &self.exit, "the resumed level");
        retire_all(&mut self.app);
        self.target = u64::MAX;
        self.causes();
        self.sizes.clear();
    }

    pub(super) fn loading(&self) -> bool {
        self.app.level_loads.beside_active()
    }

    /// One Running frame. Whatever change ended by it held no more than it was
    /// let start for.
    pub(super) fn frame(&mut self) {
        let before = self.level_staging();
        let cells = VisibleCells::Culled(vec![self.eye]);
        let drawn = VisibleCells::Culled(self.drawn());
        let drawn = if self.mirrored.is_empty() {
            &cells
        } else {
            &drawn
        };
        let beside = self.settled_on.filter(|_| held(&self.app));
        let beside = beside.map(|cell| VisibleCells::Culled(vec![cell]));
        let frame = if self.played {
            running_frame_as_played(&mut self.app, &self.exit, &cells)
        } else {
            running_frame_mirrored(&mut self.app, &self.exit, &cells, drawn, beside.as_ref())
        };
        frame.expect("Running");
        let staging = self.level_staging();
        if let Some(seen) = &mut self.staging {
            seen.see(&staging, self.target);
        }
        let renderer = self.app.renderer.as_mut().unwrap();
        if let Some(change) = renderer.take_weighed_change() {
            let seen = self.staging.as_ref();
            let grown = seen.map_or(0, |seen| seen.unpriced_growth(&change));
            let target = seen.map_or(self.target, |seen| seen.target);
            let past = change.peak_bytes.saturating_sub(change.projected_bytes);
            assert!(
                past <= CAPTURE_BYTES + grown,
                "{past} bytes past its projection, {CAPTURE_BYTES} allowed for captures \
                 and {grown} for levels' own staging: {change:?}, {seen:?}"
            );
            let passes = self.needs_pass_the_target && change.cause == ChangeCause::RunningNeed;
            assert!(passes || change.projected_bytes <= target, "{change:?}");
            self.ended.push(change);
            // The next may have begun in this very frame.
            if let Some(seen) = &mut self.staging {
                let during = std::mem::replace(seen, LevelStaging::since(&before));
                seen.see(&staging, self.target);
                self.staged.push(during);
            }
        }
        let layers = self.layers();
        if self.sizes.last() != Some(&layers) {
            self.sizes.push(layers);
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    /// A frame as play makes it, that draws `cells`.
    pub(super) fn frame_that_draws(&mut self, cells: Vec<u32>) {
        let cells = VisibleCells::Culled(cells);
        running_frame_as_played(&mut self.app, &self.exit, &cells).expect("Running");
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
                "{what}: never happened; {:?}, {} layers, eye in {}, {:?}",
                self.app.level_loads,
                self.layers(),
                self.eye,
                self.phases(),
            );
            self.frame();
        }
    }

    /// What the last load's first pools were weighed at, once they are made.
    pub(super) fn first_pools_weighed(&self) -> Option<u64> {
        let first = |change: &&WeighedChange| change.cause == ChangeCause::FirstAllocation;
        let change = self.ended.iter().rfind(first)?;
        Some(change.projected_bytes)
    }

    pub(super) fn causes(&mut self) -> Vec<ChangeCause> {
        self.staged.clear();
        let ended = std::mem::take(&mut self.ended);
        ended.into_iter().map(|change| change.cause).collect()
    }
}

/// Every warning but those of the fixture level's own missing content.
pub(super) fn warnings(capture: &LogCapture) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level <= log::Level::Warn)
        .map(|record| record.message)
        .filter(|line| line.contains("treaming] ") || line.contains("window"))
        .collect()
}

/// A joined player on a host, their eye `x` metres along the row of cells.
pub(super) fn joined_player_at(app: &mut App, x: f32) -> EntityId {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.spawn(Transform {
        position: Vec3::new(x, 0.0, 0.5),
        ..Transform::default()
    });
    let movement =
        PlayerMovementComponent::from_descriptor(&crate::mod_digest::tests::movement_descriptor());
    registry.set_component(pawn, movement).unwrap();
    let mut seats = crate::netcode::SeatTable::local_only();
    let admission = seats.admit_or_reclaim(7, None, false).expect("a free seat");
    seats.bind_pawn(&mut registry, admission.seat, pawn);
    app.session.as_mut().unwrap().seat_table = Some(seats);
    pawn
}
