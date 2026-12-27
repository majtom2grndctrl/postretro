//! Two levels of a seam sharing the GPU memory target, on a real offscreen
//! renderer: the running one's lightmap pool follows the local eye between its
//! seam window's size and its whole map's, and the one beside it takes its
//! first pools at its own window's.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use std::sync::Arc;

use postretro_entities::Transform;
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

use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::prl_test_fixture::{FIXTURE_CELLS, StreamedLightmapPrl};
use crate::seam_pools::Crossing;

#[path = "lifecycle_seam_both_families_tests.rs"]
mod both_families;
#[path = "lifecycle_seam_mirror_tests.rs"]
mod mirror;
#[path = "lifecycle_seam_need_tests.rs"]
mod need;
#[path = "lifecycle_seam_pair_test_fixture.rs"]
mod pair;
#[path = "lifecycle_seam_window_choice_tests.rs"]
mod window_choice;

use pair::{
    CAPTURE_BYTES, LAYER_BYTES, OTHER_SEAM, PATIENCE, Pair, SEAM, joined_player_at, warnings,
};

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

impl Pair {
    fn start(test: &str, running: &CommitCase) -> Option<Self> {
        let mut pair = Self::start_in(test, running, REGION)?;
        pair.until("the region resident", |pair| pair.resident());
        Some(pair)
    }

    /// What the eye's cell needs is all there.
    fn resident(&self) -> bool {
        self.phases()
            .into_iter()
            .zip(0..)
            .filter(|(_, block): &(_, u32)| block.abs_diff(self.eye) <= 1)
            .all(|(phase, _)| phase == BlockPhase::Installed)
    }
}

/// Room to shrink the running level's pool, and then for the pools of the one
/// beside; not for those beside it whole, nor to regrow it beside them. The
/// staging they share takes up to a layer of it.
fn tight(pair: &Pair) -> u64 {
    pair.held_bytes() + 4 * LAYER_BYTES + LAYER_BYTES / 2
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
    let solid = case("left, with a solid cell", |world| {
        add_window(world, 1);
        world.cells[WALL as usize].is_solid = true;
    });
    let exterior = case("left, with an exterior cell", |world| {
        add_window(world, 1);
        world.cells[WALL as usize].is_exterior = true;
    });
    let entered = entry_case();
    for left in [&solid, &exterior] {
        let Some(mut pair) = Pair::start(test, left) else {
            return;
        };
        assert!(pair.begin(&entered));
        pair.until("the held bundle", |pair| held(&pair.app));
        pair.until("its window's size", |pair| pair.layers() == EXIT);
        pair.sizes.clear();
        pair.eye = WALL;
        pair.frame();
        assert!(held(&pair.app), "{}", left.label);
        pair.eye = REGION;
        pair.frames(5);
        assert!(held(&pair.app), "{}", left.label);
        assert_eq!(pair.sizes, [EXIT], "{}", left.label);
    }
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
