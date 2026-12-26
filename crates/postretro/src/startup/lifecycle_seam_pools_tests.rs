//! Two levels of a seam sharing the GPU memory target, on a real offscreen
//! renderer: the running one's lightmap pool follows the local eye between its
//! seam window's size and its whole map's, and the one beside it takes its
//! first pools at its own window's.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use std::sync::Arc;

use postretro_entities::{EntityId, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::lightmap::{
    DIRECTION_TEXEL_BYTES, IRRADIANCE_FORMAT_RGBA16F, IRRADIANCE_TEXEL_BYTES, LightmapBlock,
    LightmapMode, LightmapSection,
};
use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_format::lightmap_pool_bound::LightmapPoolBoundSection;
use postretro_level_format::seam_windows::{SeamWindowRecord, SeamWindowsSection};
use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord};
use postretro_level_format::{SectionBlob, SectionId};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::fit_guard::ChangeCause;
use postretro_renderer::WeighedChange;

use super::*;
use crate::lightmap_streaming::controller::{BlockPhase, LightmapResidencyController};
use crate::lightmap_streaming::prl_test_fixture::{FIXTURE_CELLS, StreamedLightmapPrl};
use crate::seam_pools::Crossing;

#[path = "lifecycle_seam_mirror_tests.rs"]
mod mirror;

/// Far past what any wait here takes.
const PATIENCE: Duration = Duration::from_secs(40);

const SEAM: &str = "gate";
const OTHER_SEAM: &str = "hatch";
/// Two blocks never share a pool layer.
const BLOCK_EXTENT: (u16, u16) = (2048, 1028);

// Each cell needs its own block and its neighbours', so an end of the row
// needs two layers and any other cell three.
/// Where the level beyond is wanted.
const REGION: u32 = 0;
/// In the window and past the region, with a demand its size holds.
const HOP_RING: u32 = 4;
/// In the window too, with a demand past its size.
const CROWDED: u32 = 1;
/// Past the window, with a demand past its size.
const OUTSIDE: u32 = 2;

/// One lightmap pool layer: irradiance, and directions at a quarter the texels.
/// A pool takes one more than its size, spare.
const LAYER_BYTES: u64 =
    2048 * 2048 * (IRRADIANCE_TEXEL_BYTES as u64) + 1024 * 1024 * (DIRECTION_TEXEL_BYTES as u64);

/// What offscreen captures may hold past a projection, and no frame a player
/// sees makes. Each makes a color target and a readback buffer, and the ledger
/// counts the last frame's until the GPU reports that frame done. That may come
/// before the change is weighed, so its projection counts neither frame's.
const CAPTURE_BYTES: u64 = 2 * 2 * (64 * 64 * 4);

/// Pool layers of a level at its whole map's bound, and at its window's as the
/// level left and as the one entered.
const WHOLE: u32 = 7;
const EXIT: u32 = 2;
const OTHER_EXIT: u32 = 3;
const ENTRY: u32 = 4;

fn write_big_blocks(sections: &mut [SectionBlob]) {
    let mut replace = |id: SectionId, data: Vec<u8>| {
        let section = sections
            .iter_mut()
            .find(|section| section.section_id == id as u32)
            .expect("the fixture stores it");
        section.data = data;
    };
    let (width, height) = BLOCK_EXTENT;
    let texels = usize::from(width) * usize::from(height);
    let blocks = (0..FIXTURE_CELLS).map(|cell| {
        let irradiance = vec![cell as u8 + 1; texels * IRRADIANCE_TEXEL_BYTES];
        let direction = vec![200 - cell as u8; texels / 4 * DIRECTION_TEXEL_BYTES];
        LightmapBlock::coded(
            cell,
            width,
            height,
            BlockCodec::Zstd,
            &irradiance,
            &direction,
        )
    });
    let lightmap = LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        mode: LightmapMode::Shadowed,
        blocks: blocks.collect(),
    };
    replace(SectionId::Lightmap, lightmap.to_bytes());
    let bound = LightmapPoolBoundSection {
        worst_lightmap_layers: FIXTURE_CELLS,
        worst_mask_layers: 0,
    };
    replace(SectionId::LightmapPoolBound, bound.to_bytes());
}

fn add_seam(world: &mut LevelWorld) {
    add_named_seam(world, SEAM);
}

fn add_named_seam(world: &mut LevelWorld, name: &str) {
    world.seams.seams.push(SeamRecord {
        source_entity: 0,
        name: name.to_owned(),
        target: "beyond".to_owned(),
        activation: SeamActivation::Touch,
        mode: SeamMode::Seamless,
        enabled_on_spawn: true,
        brushes: Vec::new(),
        landmark_origin: [0.0; 3],
        landmark_yaw: 0.0,
        on_arrive: String::new(),
    });
}

fn add_window(world: &mut LevelWorld, layers: u32) {
    add_seam(world);
    world.seam_windows = Some(SeamWindowsSection {
        records: vec![SeamWindowRecord {
            seam_index: 0,
            seam_cells: vec![REGION],
            region_cells: vec![REGION],
            window_cells: vec![REGION, CROWDED, HOP_RING],
            sh_bound: Vec::new(),
            lightmap_layers: PerPool {
                lightmap: layers,
                mask: 0,
            },
        }],
    });
}

/// Beside [`add_window`]'s, a second seam whose region is the first's hop ring.
fn add_two_windows(world: &mut LevelWorld) {
    add_window(world, 1);
    add_named_seam(world, OTHER_SEAM);
    let records = &mut world.seam_windows.as_mut().unwrap().records;
    let mut other = records[0].clone();
    other.seam_index = 1;
    other.region_cells = vec![HOP_RING];
    other.window_cells = vec![HOP_RING - 1, HOP_RING];
    other.lightmap_layers.lightmap = 2;
    records.push(other);
}

fn case(label: &'static str, edit_world: fn(&mut LevelWorld)) -> CommitCase {
    let level = StreamedLightmapPrl::write_edited(|sections| write_big_blocks(sections));
    CommitCase {
        label,
        map: level.path().to_path_buf(),
        prm_root: dev_prm_root(),
        content_root: dev_content_root(),
        edit_world: Some(edit_world),
        edit_hand_out: None,
        models: &[],
        frame: true,
        _keep: Box::new(level),
    }
}

fn exit_case() -> CommitCase {
    case("left", |world| add_window(world, 1))
}

fn entry_case() -> CommitCase {
    case("entered", |world| add_window(world, 3))
}

/// The running level, its eye in one cell a frame, and every change the guard
/// ended since the last look.
struct Pair {
    app: App,
    exit: TestExit,
    eye: u32,
    /// Cells a planar mirror shows beside the eye's, ascending.
    mirrored: Vec<u32>,
    ended: Vec<WeighedChange>,
    target: u64,
    /// Every size the running level's pool stood at, repeats left out.
    sizes: Vec<u32>,
}

impl Pair {
    fn start(test: &str, running: &CommitCase) -> Option<Self> {
        let (app, exit) = running_level(test, running)?;
        let mut pair = Self {
            app,
            exit,
            eye: REGION,
            mirrored: Vec::new(),
            ended: Vec::new(),
            target: u64::MAX,
            sizes: Vec::new(),
        };
        pair.until("the region resident", |pair| pair.resident());
        Some(pair)
    }

    fn renderer(&self) -> &Renderer {
        self.app.renderer.as_ref().unwrap()
    }

    fn set_target(&mut self, bytes: u64) {
        self.target = bytes;
        let renderer = self.app.renderer.as_mut().unwrap();
        renderer.set_fit_guard_target(bytes);
    }

    fn held_bytes(&self) -> u64 {
        let families = self.renderer().memory_snapshot().families;
        families.iter().map(|family| family.bytes()).sum()
    }

    fn running(&self) -> LevelSetId {
        active_set(&self.app).expect("a running level")
    }

    fn layers_of(&self, set: LevelSetId) -> u32 {
        let counters = self.renderer().lightmap_stream_counters(set).unwrap();
        counters.pool_layers.lightmap
    }

    fn layers(&self) -> u32 {
        self.layers_of(self.running())
    }

    fn need_growths(&self) -> u64 {
        let counters = self.renderer().lightmap_stream_counters(self.running());
        counters.unwrap().growths.lightmap
    }

    /// What the eye's cell needs is all there.
    fn resident(&self) -> bool {
        self.phases()
            .into_iter()
            .zip(0..)
            .filter(|(_, block): &(_, u32)| block.abs_diff(self.eye) <= 1)
            .all(|(phase, _)| phase == BlockPhase::Installed)
    }

    /// What the frame draws: the eye's cell, and the mirror's.
    fn drawn(&self) -> Vec<u32> {
        let drawn = self.mirrored.iter().copied().chain([self.eye]);
        let drawn: std::collections::BTreeSet<u32> = drawn.collect();
        drawn.into_iter().collect()
    }

    fn controller(&self) -> &LightmapResidencyController {
        let session = self.app.session.as_ref().unwrap();
        let load = session.streaming.load(self.running()).unwrap();
        load.lightmap().unwrap().controller()
    }

    fn phases(&self) -> Vec<BlockPhase> {
        let controller = self.controller();
        (0..FIXTURE_CELLS)
            .map(|block| controller.phase(block))
            .collect()
    }

    fn begin(&mut self, beside: &CommitCase) -> bool {
        self.begin_through(SEAM, beside)
    }

    fn begin_through(&mut self, seam: &str, beside: &CommitCase) -> bool {
        use_case(&mut self.app, beside, |_| {});
        self.app.begin_level_load_beside(
            beside.map.clone(),
            beside.content_root.clone(),
            SetBuild::ThroughSeam(Arc::from(seam)),
        )
    }

    fn loading(&self) -> bool {
        self.app.level_loads.beside_active()
    }

    /// One Running frame. Whatever change ended by it held no more than it was
    /// let start for.
    fn frame(&mut self) {
        let cells = VisibleCells::Culled(vec![self.eye]);
        let drawn = VisibleCells::Culled(self.drawn());
        let drawn = if self.mirrored.is_empty() {
            &cells
        } else {
            &drawn
        };
        running_frame_mirrored(&mut self.app, &self.exit, &cells, drawn, None).expect("Running");
        let renderer = self.app.renderer.as_mut().unwrap();
        if let Some(change) = renderer.take_weighed_change() {
            let most = change.projected_bytes + CAPTURE_BYTES;
            assert!(change.peak_bytes <= most, "{change:?}");
            assert!(change.projected_bytes <= self.target, "{change:?}");
            self.ended.push(change);
        }
        let layers = self.layers();
        if self.sizes.last() != Some(&layers) {
            self.sizes.push(layers);
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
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

    fn causes(&mut self) -> Vec<ChangeCause> {
        let ended = std::mem::take(&mut self.ended);
        ended.into_iter().map(|change| change.cause).collect()
    }
}

/// Every warning but those of the fixture level's own missing content.
fn warnings(capture: &LogCapture) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level <= log::Level::Warn)
        .map(|record| record.message)
        .filter(|line| line.contains("treaming] ") || line.contains("window"))
        .collect()
}

/// Room to shrink the running level's pool, and then for the pools of the one
/// beside; not for those beside it whole, nor to regrow it beside them.
fn tight(pair: &Pair) -> u64 {
    pair.held_bytes() + 3 * LAYER_BYTES + LAYER_BYTES / 2
}

#[test]
fn a_pair_that_only_fits_at_window_size_loads_swaps_and_regrows_without_a_warning() {
    let test = "a_pair_that_only_fits_at_window_size_loads_swaps_and_regrows_without_a_warning";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert_eq!(pair.layers(), WHOLE);
    let target = tight(&pair);
    pair.set_target(target);

    let capture = LogCapture::start();
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    let first = [ChangeCause::Shrink, ChangeCause::FirstAllocation];
    assert_eq!(pair.causes(), first);
    let beside = held_set(&pair.app);
    assert_eq!((pair.layers(), pair.layers_of(beside)), (EXIT, ENTRY));
    let whole = pair.renderer().lightmap_whole_map_bound(beside).unwrap();
    assert_eq!(
        whole.lightmap, FIXTURE_CELLS,
        "its whole map's bound stands"
    );
    assert!(pair.app.seam_pools.at_window_size());

    // Past the region the regrow is asked, does not fit, and waits.
    pair.eye = HOP_RING;
    pair.frames(60);
    assert_eq!(pair.layers(), EXIT);
    assert!(held(&pair.app), "a planned regrow releases nothing");
    pair.eye = REGION;
    pair.frames(4);

    // Swapped, the level entered stays at its window's size in its region.
    commit_held(&mut pair.app);
    assert_eq!(pair.running(), beside);
    pair.sizes.clear();
    pair.until("the level left is gone", |pair| {
        !pair.renderer().guards_residency()
    });
    pair.frames(20);
    assert_eq!(pair.sizes, [ENTRY]);
    pair.eye = HOP_RING;
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.frames(4);
    assert!(!pair.app.seam_pools.at_window_size());
    assert_eq!(pair.need_growths(), 0);
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn the_level_entered_regrows_only_once_the_one_left_has_let_go_of_its_pools() {
    let test = "the_level_entered_regrows_only_once_the_one_left_has_let_go_of_its_pools";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    commit_held(&mut pair.app);
    pair.eye = HOP_RING;
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    assert!(!pair.renderer().guards_residency());
    // Again, watching each frame of the wait.
    let next = exit_case();
    pair.eye = REGION;
    pair.frames(1);
    assert!(pair.begin(&next));
    pair.until("the next held bundle", |pair| held(&pair.app));
    commit_held(&mut pair.app);
    assert!(pair.renderer().guards_residency());
    pair.eye = HOP_RING;
    let deadline = Instant::now() + PATIENCE;
    while pair.layers() != WHOLE {
        assert!(Instant::now() < deadline, "it never regrew");
        pair.frame();
        if pair.renderer().guards_residency() {
            let asked = pair
                .renderer()
                .asked_lightmap_pool_resize(pair.running(), PoolKind::Lightmap);
            assert_eq!(asked, Ok(None), "asked beside pools on their way out");
        }
    }
}

#[test]
fn the_running_level_regrows_beside_the_held_one_where_it_fits_and_shrinks_back() {
    let test = "the_running_level_regrows_beside_the_held_one_where_it_fits_and_shrinks_back";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let capture = LogCapture::start();
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
    pair.sizes.clear();
    pair.eye = HOP_RING;
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    assert!(held(&pair.app));
    pair.eye = REGION;
    pair.until("its window's size again", |pair| pair.layers() == EXIT);
    assert_eq!(pair.sizes, [EXIT, WHOLE, EXIT]);
    assert!(held(&pair.app));
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn an_eye_gone_from_the_window_at_once_releases_the_held_level_and_warns_of_nothing() {
    let test = "an_eye_gone_from_the_window_at_once_releases_the_held_level_and_warns_of_nothing";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let target = tight(&pair);
    pair.set_target(target);
    let capture = LogCapture::start();
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.causes();
    pair.sizes.clear();
    pair.eye = OUTSIDE;
    pair.frame();
    assert!(!pair.loading(), "no eye is left in the window");
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.until("the cell resident", |pair| pair.resident());
    assert!(
        pair.causes().is_empty(),
        "nothing is weighed against a level gone"
    );
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn an_eye_clipped_into_a_wall_past_the_window_keeps_the_held_level() {
    const WALL: u32 = 3;
    let test = "an_eye_clipped_into_a_wall_past_the_window_keeps_the_held_level";
    let left = case("left", |world| {
        add_window(world, 1);
        world.cells[WALL as usize].is_solid = true;
    });
    let entered = entry_case();
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
    pair.sizes.clear();
    pair.eye = WALL;
    pair.frame();
    assert!(held(&pair.app));
    pair.eye = REGION;
    pair.frames(5);
    assert!(held(&pair.app));
    assert_eq!(pair.sizes, [EXIT]);
}

#[test]
fn a_shrink_the_eyes_demand_does_not_fit_is_taken_back_until_that_falls() {
    let test = "a_shrink_the_eyes_demand_does_not_fit_is_taken_back_until_that_falls";
    let left = case("left", |world| {
        add_window(world, 1);
        let records = &mut world.seam_windows.as_mut().unwrap().records;
        records[0].region_cells = vec![REGION, CROWDED];
    });
    let entered = entry_case();
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    pair.eye = CROWDED;
    pair.until("the cell resident", |pair| pair.resident());
    let capture = LogCapture::start();
    assert!(pair.begin(&entered));
    let may_fit = |pair: &Pair| {
        let renderer = pair.renderer();
        renderer.lightmap_shrink_may_fit(pair.running(), PoolKind::Lightmap)
    };
    pair.until("a shrink without room", |pair| may_fit(pair) == Ok(false));
    pair.until("the held bundle", |pair| held(&pair.app));
    for _ in 0..20 {
        pair.frame();
        let set = pair.running();
        let next = pair.renderer().lightmap_pool_step(set, PoolKind::Lightmap);
        assert_eq!(next, Ok(None), "nothing is left asked");
    }
    assert_eq!(pair.sizes, [WHOLE]);

    pair.eye = REGION;
    pair.until("its window's size", |pair| pair.layers() == EXIT);
    assert!(held(&pair.app));
    assert_eq!(warnings(&capture), [""; 0]);
}

/// The one warning of a held level released for a growth, and the growth net's.
fn release_and_growth_warnings(capture: &LogCapture) -> (Vec<String>, Vec<String>) {
    let (release, rest) = warnings(capture)
        .into_iter()
        .partition(|line| line.contains("the level beside is released"));
    (release, rest)
}

#[test]
fn a_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size() {
    let test = "a_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let target = tight(&pair);
    pair.set_target(target);
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.sizes.clear();

    let capture = LogCapture::start();
    // Too little for any growth beside the held level.
    let full = pair.held_bytes() + LAYER_BYTES;
    pair.set_target(full);
    pair.eye = CROWDED;
    pair.until("the held level released", |pair| !pair.loading());
    pair.until("the growth", |pair| pair.need_growths() == 1);
    let grown = pair.layers();
    assert!(grown > EXIT);
    let (release, growth) = release_and_growth_warnings(&capture);
    assert_eq!(release.len(), 1, "{release:?}");
    let map = entered.map.display().to_string();
    assert!(release[0].contains(&map) && release[0].contains("lightmap pools"));
    assert!(release[0].contains("bytes"), "{release:?}");
    assert_eq!(growth.len(), 1, "the net's own, its eye in the window");
    assert!(
        growth[0].contains("The lightmap pool grew to"),
        "{growth:?}"
    );

    // Held again, the shrink stops where the need took it, and the same
    // demand asks for nothing more.
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.set_target(u64::MAX);
    pair.eye = REGION;
    let again = entry_case();
    assert!(pair.begin(&again));
    pair.until("the next held bundle", |pair| held(&pair.app));
    pair.until("the size the need left", |pair| pair.layers() == grown);
    pair.frames(20);
    assert_eq!(pair.layers(), grown);
    assert_eq!(release_and_growth_warnings(&capture).0.len(), 1);

    // The window rule ends it.
    pair.eye = OUTSIDE;
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.until("the last level gone", |pair| {
        !pair.renderer().guards_residency()
    });
    pair.eye = REGION;
    assert!(pair.begin(&again));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
}

#[test]
fn a_need_past_the_window_grows_beside_a_held_level_that_is_kept_without_a_warning() {
    let test = "a_need_past_the_window_grows_beside_a_held_level_that_is_kept_without_a_warning";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
    pair.causes();
    // Room for what the need takes, and not for the regrow that would take it
    // in.
    let growth_only = pair.held_bytes() + 6 * LAYER_BYTES + LAYER_BYTES / 2;
    pair.set_target(growth_only);
    let capture = LogCapture::start();
    // Someone else keeps it: here a crossing that waits.
    pair.app.seam_pools.set_crossing(Crossing {
        wait_open: true,
        swap_queued: false,
    });
    pair.eye = OUTSIDE;
    pair.until("the growth", |pair| pair.need_growths() == 1);
    pair.frames(10);
    assert!(held(&pair.app));
    pair.set_target(u64::MAX);
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.frames(4);
    assert!(held(&pair.app));
    assert_eq!(
        pair.causes(),
        [ChangeCause::RunningNeed, ChangeCause::Regrow]
    );
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn a_need_that_does_not_fit_with_a_swap_queued_releases_nothing() {
    let test = "a_need_that_does_not_fit_with_a_swap_queued_releases_nothing";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let target = tight(&pair);
    pair.set_target(target);
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    let full = pair.held_bytes() + LAYER_BYTES;
    pair.set_target(full);
    let capture = LogCapture::start();
    pair.app.seam_pools.set_crossing(Crossing {
        wait_open: false,
        swap_queued: true,
    });
    pair.eye = OUTSIDE;
    pair.frames(60);
    assert!(held(&pair.app));
    assert_eq!((pair.layers(), pair.need_growths()), (EXIT, 0));
    let records = capture.records();
    let refused = records
        .iter()
        .filter(|record| record.message.contains("swap queued"));
    assert_eq!(refused.count(), 1);
    let warned = warnings(&capture);
    assert!(
        !warned
            .iter()
            .any(|line| line.contains("released") || line.contains("grew")),
        "{warned:?}"
    );
}

#[test]
fn a_level_without_a_window_at_the_seam_is_dropped_with_one_warning_and_makes_no_pool() {
    let test = "a_level_without_a_window_at_the_seam_is_dropped_with_one_warning_and_makes_no_pool";
    let (left, entered) = (exit_case(), case("windowless", add_seam));
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let before = pair.held_bytes();
    let capture = LogCapture::start();
    assert!(pair.begin(&entered));
    let mut most = before;
    let deadline = Instant::now() + PATIENCE;
    while pair.loading() {
        assert!(Instant::now() < deadline, "it was never dropped");
        pair.frame();
        most = most.max(pair.held_bytes());
    }
    pair.until("nothing of it is left", |pair| {
        !pair.renderer().guards_residency()
    });
    pair.frames(10);
    assert!(most < before + LAYER_BYTES, "it made its pools");
    assert_eq!(pair.sizes, [WHOLE], "nothing shrank for it");
    let warned = warnings(&capture);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains(&entered.map.display().to_string()));
    assert!(warned[0].contains("`gate`"), "{warned:?}");
    assert!(!pair.loading(), "nothing retries");
}

#[test]
fn a_seam_the_running_level_has_no_window_at_starts_no_load_beside_it() {
    let test = "a_seam_the_running_level_has_no_window_at_starts_no_load_beside_it";
    let (left, entered) = (case("windowless", add_seam), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let capture = LogCapture::start();
    assert!(!pair.begin(&entered));
    assert!(!pair.loading());
    assert_eq!(warnings(&capture).len(), 1);
}

#[test]
fn a_level_held_for_someone_else_waits_until_the_local_eye_enters_the_region() {
    let test = "a_level_held_for_someone_else_waits_until_the_local_eye_enters_the_region";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    pair.eye = OUTSIDE;
    pair.until("the cell resident", |pair| pair.resident());
    let target = tight(&pair);
    pair.set_target(target);
    let capture = LogCapture::start();
    pair.app.seam_pools.set_crossing(Crossing {
        wait_open: true,
        swap_queued: false,
    });
    assert!(pair.begin(&entered));
    pair.until("its price", |pair| {
        let stages = pair.app.level_loads.staged();
        stages.is_some_and(|stages| stages.seam_load().is_some())
    });
    pair.frames(60);
    assert_eq!(pair.sizes.last(), Some(&WHOLE));
    assert!(pair.causes().is_empty(), "nothing started");
    assert!(pair.loading() && !held(&pair.app));

    pair.eye = REGION;
    pair.until("the held bundle", |pair| held(&pair.app));
    let first = [ChangeCause::Shrink, ChangeCause::FirstAllocation];
    assert_eq!(pair.causes(), first);
    assert_eq!(warnings(&capture), [""; 0]);
}

/// A joined player whose eye stands in `cell` on a host.
fn joined_player_in(app: &mut App, cell: u32) -> EntityId {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.spawn(Transform {
        position: Vec3::new(cell as f32 + 0.5, 0.0, 0.5),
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

#[test]
fn a_joined_player_in_the_window_keeps_the_held_level_and_the_running_one_whole() {
    let test = "a_joined_player_in_the_window_keeps_the_held_level_and_the_running_one_whole";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    pair.eye = OUTSIDE;
    let player = joined_player_in(&mut pair.app, REGION);
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.frames(10);
    assert!(held(&pair.app));
    assert_eq!(pair.sizes, [WHOLE]);

    let ctx = script_ctx(&pair.app);
    let away = Transform {
        position: Vec3::new(OUTSIDE as f32 + 0.5, 0.0, 0.5),
        ..Transform::default()
    };
    ctx.registry
        .borrow_mut()
        .set_component(player, away)
        .unwrap();
    pair.frame();
    assert!(!pair.loading(), "no eye is left in the window");
}

#[test]
fn a_load_beside_with_no_seam_takes_its_whole_maps_size() {
    let test = "a_load_beside_with_no_seam_takes_its_whole_maps_size";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    begin_beside(&mut pair.app, &entered, |_| {});
    pair.until("the held bundle", |pair| held(&pair.app));
    assert_eq!(pair.layers_of(held_set(&pair.app)), WHOLE);
    pair.eye = OUTSIDE;
    pair.frames(10);
    assert!(held(&pair.app), "no window rules it");
    assert_eq!(pair.sizes, [WHOLE]);
}

#[test]
fn a_level_held_at_the_next_seam_takes_over_without_a_regrow_to_the_whole_map() {
    let test = "a_level_held_at_the_next_seam_takes_over_without_a_regrow_to_the_whole_map";
    let left = case("left", add_two_windows);
    let (first, second) = (
        entry_case(),
        case("second", |world| {
            add_window(world, 3);
            world.seams.seams[0].name = OTHER_SEAM.to_owned();
        }),
    );
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    // Too little for the pools of both levels beside.
    let target = tight(&pair);
    pair.set_target(target);
    let capture = LogCapture::start();
    assert!(pair.begin(&first));
    pair.until("the first held bundle", |pair| held(&pair.app));
    pair.causes();
    pair.sizes.clear();
    let superseded = held_set(&pair.app);

    pair.eye = HOP_RING;
    assert!(pair.begin_through(OTHER_SEAM, &second));
    pair.until("the second held bundle", |pair| held(&pair.app));
    assert_ne!(held_set(&pair.app), superseded);
    assert_eq!(pair.causes(), [ChangeCause::FirstAllocation]);
    pair.set_target(u64::MAX);
    pair.until("the second window's size", |pair| {
        pair.layers() == OTHER_EXIT
    });
    pair.frames(10);
    assert_eq!(pair.sizes, [EXIT, OTHER_EXIT]);
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn a_superseding_level_with_no_window_leaves_the_running_one_regrowing_where_the_eye_is() {
    let test =
        "a_superseding_level_with_no_window_leaves_the_running_one_regrowing_where_the_eye_is";
    let left = case("left", add_two_windows);
    let (first, second) = (entry_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&first));
    pair.until("the first held bundle", |pair| held(&pair.app));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
    let capture = LogCapture::start();
    pair.eye = HOP_RING;
    // Its own seam is the first's: it has none of this name.
    assert!(pair.begin_through(OTHER_SEAM, &second));
    pair.until("it is dropped", |pair| !pair.loading());
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    let warned = warnings(&capture);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("has no window at seam"), "{warned:?}");
}

/// The one-cluster level with a window as large as its map.
fn add_sh_window(world: &mut LevelWorld) {
    world.cells[0].is_drawable = true;
    add_window(world, 0);
    let manifest = world.sh_stream_manifest().expect("its SH streams");
    let sh_bound = manifest.cluster_directory().mandatory_bound.clone();
    window_of(world).sh_bound = sh_bound;
}

fn window_of(world: &mut LevelWorld) -> &mut SeamWindowRecord {
    &mut world.seam_windows.as_mut().unwrap().records[0]
}

#[test]
fn a_level_that_streams_only_sh_moves_that_family_alone() {
    let test = "a_level_that_streams_only_sh_moves_that_family_alone";
    let (mut left, mut entered) = (super::sh::sh_case(), super::sh::sh_case());
    left.edit_world = Some(add_sh_window);
    // Its only cell is outside its region: it regrows once it may.
    entered.edit_world = Some(|world| {
        add_sh_window(world);
        window_of(world).region_cells = vec![9];
    });
    let Some((mut app, exit)) = running_level(test, &left) else {
        return;
    };
    let capture = LogCapture::start();
    let set_build = SetBuild::ThroughSeam(Arc::from(SEAM));
    begin_beside_building(&mut app, &entered, set_build, |_| {});
    run_running_until(&mut app, &exit, "the held bundle", held, |_, _| {});
    let at_window = |app: &App| app.seam_pools.at_window_size();
    // At window size from the ask, and done once the renderer has none.
    let shrunk = |app: &App| {
        let set = active_set(app).expect("a running level");
        let step = app.renderer.as_ref().unwrap().sh_pool_step(set);
        at_window(app) && step.expect("a pool").is_none()
    };
    run_running_until(&mut app, &exit, "its window's size", shrunk, |_, _| {});
    commit_held(&mut app);
    running_frame(&mut app, &exit).expect("Running");
    assert!(at_window(&app), "the level left still holds its pools");
    let whole = |app: &App| !at_window(app);
    run_running_until(&mut app, &exit, "its whole map's size", whole, |_, _| {});
    assert_eq!(warnings(&capture), [""; 0]);
}
