// A held level with the planar mirror: its frames run the mirror, their drawn set is the settle set, and the commit frame reads nothing more.
// See: context/lib/boot_sequence.md §1 (Settling) · context/lib/rendering_pipeline.md §4

use std::time::Instant;

use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::planar_reflection::{PlanarPreset, planar_preset};
use postretro_visibility::{MirrorVisibilityPath, VisibilityPath, VisibleCells};

use crate::App;
use crate::app::held_bundle_view::BundleView;
use crate::app::world_less_frame::HeldLevelView;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::test_fixtures::{Rig, headroom};
use crate::render_preparation::planar_test_fixtures::{
    EMPTY_ATTIC, MIRROR_ROOMS, PLANAR, SOLID_CAMERA_CELL, WATER_ROOM, camera, cells, is_height,
    play_frame_walk, world,
};
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};
use crate::session::level_streaming::settle::mirror_only_cells;
use crate::startup::lifecycle::tests::{declare_fluids, test_app};
use crate::startup::settle_test_fixtures::{SETTLED, hold_level, load};

fn planar() -> Option<PlanarPreset> {
    planar_preset(PLANAR)
}

/// An app whose load holds the planar fixture level, its water reflecting, with
/// the main locator answering `locator_cell`.
fn held_app(locator_cell: u32) -> App {
    let mut app = test_app();
    declare_fluids(&app, &["water"]);
    hold_level(&mut app, load(), world(locator_cell), Instant::now());
    app
}

fn held_view() -> HeldLevelView {
    HeldLevelView { camera: camera() }
}

/// One held frame's walk, with the view state it leaves in the bundle taken
/// out as the held frame takes it.
fn held_walk(
    app: &mut App,
    preset: Option<PlanarPreset>,
) -> (VisibleRenderPreparation, BundleView) {
    let bundle = app.level_loads.held_bundle_mut().expect("a held bundle");
    let mut view = std::mem::take(&mut bundle.view);
    let level = app.held_level().expect("a held level");
    let main = app.held_bundle_visibility(level, &mut view, &held_view(), preset);
    (main, view)
}

fn put_back(app: &mut App, view: BundleView) {
    app.level_loads.held_bundle_mut().unwrap().view = view;
}

/// Held frames at the held pose until the lightmap's settle set is installed:
/// each runs the held frame's visibility and hands its drawn set (main and
/// mirror) to the settle demand. Returns the plane they selected.
fn settle(app: &mut App, rig: &mut Rig, path: fn(&VisibilityPath) -> bool) -> Option<f32> {
    let mut plane = None;
    for frame in 0..16 {
        let (held, view) = held_walk(app, planar());
        let mirror = view.planar();
        assert!(path(&held.stats.path), "{:?}", held.stats.path);
        assert_eq!(
            mirror.path(),
            Some(MirrorVisibilityPath::Walked),
            "the held pose's mirror walk completes"
        );
        let drawn = mirror.drawn_cells(&held.visible_cells);
        for room in MIRROR_ROOMS {
            assert!(cells(drawn).contains(&room), "frame {frame}: room {room}");
            assert!(!cells(&held.visible_cells).contains(&room));
        }
        plane = mirror.camera().map(|camera| camera.h);
        let batch = rig.settling_frame(held.stats.camera_cell, held.stats.path, drawn);
        if frame == 0 {
            let requested = rig.requested_blocks();
            assert!(
                MIRROR_ROOMS.iter().all(|room| requested.contains(room)),
                "a held frame reads the mirror's blocks on {:?}: {requested:?}",
                held.stats.path
            );
        }
        if let Some(batch) = batch {
            rig.install_all(&batch, headroom(8));
        }
        rig.complete_all();
        put_back(app, view);
    }
    assert_eq!(
        rig.controller.unsettled_blocks(),
        Some(0),
        "the settle set settles"
    );
    for room in MIRROR_ROOMS {
        assert_eq!(rig.controller.phase(room), BlockPhase::Installed);
    }
    plane
}

/// The mirror's drawable cells, as the `[Settling]` line reads them: none
/// without a mirror view.
fn mirror_cells(mirror: &PlanarRenderPreparation) -> &[u32] {
    match mirror.visible() {
        VisibleCells::Culled(cells) if mirror.camera().is_some() => cells,
        _ => &[],
    }
}

/// The held pose's mirror-only blocks outside the camera cell's baked set,
/// as the `[Settling]` line counts them.
fn mirror_only_blocks(app: &mut App, rig: &Rig) -> Option<usize> {
    let (held, view) = held_walk(app, planar());
    let mirror = view.planar();
    let only: Vec<u32> = mirror_only_cells(&held.visible_cells, mirror_cells(mirror)).collect();
    assert!(
        mirror.reach().contains(&EMPTY_ATTIC),
        "the mirror reaches the empty attic"
    );
    assert_eq!(
        only,
        MIRROR_ROOMS.to_vec(),
        "the mirror draws what the camera does not; its empty reach adds no cell"
    );
    let outside = rig
        .controller
        .blocks_outside_camera_set(mirror_only_cells(&held.visible_cells, mirror_cells(mirror)));
    put_back(app, view);
    outside
}

/// The commit, then its frame at the held pose: no new read, no visible miss,
/// and the plane the held frames selected.
fn assert_the_commit_frame_reads_nothing(app: &mut App, rig: &mut Rig, held_plane: Option<f32>) {
    app.advance_settle(SETTLED, Instant::now());
    app.commit_held_level_without_renderer();
    rig.requests.clear();
    let committed = play_frame_walk(app, &held_view().camera, planar());
    assert_eq!(
        app.presentation
            .planar_render
            .camera()
            .map(|mirror| mirror.h),
        held_plane,
        "the commit frame selects the held frames' plane"
    );
    let drawn = app
        .presentation
        .planar_render
        .drawn_cells(&committed.visible_cells);
    for room in MIRROR_ROOMS {
        assert!(
            cells(drawn).contains(&room),
            "the commit frame's mirror draws {room}"
        );
    }
    let batch = rig.frame(committed.stats.camera_cell, committed.stats.path, drawn);
    if let Some(batch) = batch {
        rig.install_all(&batch, headroom(8));
    }
    rig.controller.count_visible_misses();
    assert!(
        rig.requests.is_empty(),
        "the commit frame requests no block it did not hold: {:?}",
        rig.requested_blocks()
    );
    assert_eq!(
        rig.controller.counters().last_frame_drawn_not_resident,
        0,
        "the commit frame draws every mirror block resident"
    );
}

// AC 24 (O3): with the main view on its solid-cell fallback and the mirror
// walk completed, the held frame's drawn set carries the mirror's cells, so
// the lightmap settle set holds the mirror rooms' blocks, which the play
// path rules would never read on this path. On the commit frame on the
// same fallback the mirror requests no block it did not already hold, and
// draws them all resident.
#[test]
fn planar_hold_on_a_main_fallback_settles_the_mirror_blocks_and_the_commit_reads_none() {
    let mut app = held_app(SOLID_CAMERA_CELL);
    let mut rig = Rig::corridor(None);
    let held_plane = settle(&mut app, &mut rig, |path| {
        matches!(path, VisibilityPath::SolidCellFallback)
    });
    assert!(is_height(held_plane, 0.0));
    // The solid camera cell has no baked set: both mirror rooms' blocks lie
    // outside it; the attic has none.
    assert_eq!(mirror_only_blocks(&mut app, &rig), Some(2));
    assert_the_commit_frame_reads_nothing(&mut app, &mut rig, held_plane);
    for room in MIRROR_ROOMS {
        assert_eq!(rig.controller.phase(room), BlockPhase::Installed);
    }
}

// O2 on a walk path: the held frames' settle set holds the mirror-only
// rooms' blocks (outside camera 0's baked set), the commit frame selects the
// plane the held frames selected and draws zero lightmap misses.
#[test]
fn planar_hold_on_a_walk_path_settles_the_mirror_blocks_and_commits_on_the_same_plane() {
    let mut app = held_app(WATER_ROOM);
    let mut rig = Rig::corridor(None);
    let held_plane = settle(&mut app, &mut rig, |path| {
        matches!(path, VisibilityPath::PrlPortal { .. })
    });
    assert!(is_height(held_plane, 0.0));
    assert_eq!(
        mirror_only_blocks(&mut app, &rig),
        Some(2),
        "rooms 5 and 6 lie outside camera 0's baked set"
    );
    assert_the_commit_frame_reads_nothing(&mut app, &mut rig, held_plane);
}

// Control for both: below very high the held frame runs no mirror, so its
// settle set is the main view's alone and holds no mirror room's block.
#[test]
fn planar_hold_below_very_high_settles_the_main_view_alone() {
    let mut app = held_app(SOLID_CAMERA_CELL);
    let mut rig = Rig::corridor(None);
    let (held, view) = held_walk(&mut app, planar_preset(FluidReflectionQuality::High));
    let mirror = view.planar();
    assert!(mirror.camera().is_none());
    let drawn = mirror.drawn_cells(&held.visible_cells);
    assert!(std::ptr::eq(drawn, &held.visible_cells));
    rig.settling_frame(held.stats.camera_cell, held.stats.path, drawn);
    let requested = rig.requested_blocks();
    assert!(
        MIRROR_ROOMS.iter().all(|room| !requested.contains(room)),
        "{requested:?}"
    );
    assert!(
        mirror_only_cells(&held.visible_cells, mirror_cells(mirror))
            .next()
            .is_none()
    );
    assert!(
        mirror_only_cells(&VisibleCells::DrawAll, &MIRROR_ROOMS)
            .next()
            .is_none(),
        "a main view that draws all leaves the mirror nothing of its own"
    );
}
