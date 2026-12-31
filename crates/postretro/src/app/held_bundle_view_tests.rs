// A ready bundle's held view: its own sealed portals, mirror and water, a running level untouched, the settled plane carried by the commit.
// See: context/lib/boot_sequence.md §1 (Presented pose) · context/lib/rendering_pipeline.md §7.3a

use std::sync::Arc;

use glam::Vec3;
use postretro_entities::EntityRegistry;
use postretro_level_loader::{LevelLoadProgress, LevelWorld};
use postretro_render_cpu::planar_reflection::{PlanarPreset, planar_preset};

use crate::App;
use crate::app::held_bundle_view::BundleView;
use crate::app::world_less_frame::HeldLevelView;
use crate::level_load::test_support::{inputs_for, test_pool, write_textured_level};
use crate::level_load::{
    BundleLevel, EntryPoints, LevelBundle, LevelCollision, start_level_load_stages,
};
use crate::lightmap_streaming::controller::BlockPhase;
use crate::lightmap_streaming::test_fixtures::{Rig, headroom};
use crate::render_preparation::VisibleRenderPreparation;
use crate::render_preparation::planar_test_fixtures::{
    MIRROR_ROOMS, PLANAR, ROOM_WATER, WATER_ROOM, WaterRect, camera, camera_aimed, cells,
    play_frame_walk, world, world_with_waters,
};
use crate::runtime_movers::spawn_state_tests::door;
use crate::runtime_movers::{
    ENGINE_AUTO_CLOSE_MS, KinematicMoverRenderCollector, spawn_loaded_kinematic_movers,
};
use crate::startup::lifecycle::tests::{declare_fluids, load_entry, script_ctx, test_app};

fn planar() -> Option<PlanarPreset> {
    planar_preset(PLANAR)
}

fn view() -> HeldLevelView {
    HeldLevelView { camera: camera() }
}

/// Up through the ceiling portals the default pose sees only in the mirror.
fn looking_up() -> HeldLevelView {
    HeldLevelView {
        camera: camera_aimed(Vec3::new(0.5, 1.0, 3.0), Vec3::new(-0.5, 5.0, 0.0)),
    }
}

/// An app whose mod declares the fixture's reflecting water.
fn water_app() -> App {
    let app = test_app();
    declare_fluids(&app, &["water"]);
    app
}

/// `world` with a door closed at spawn over `portal`, the way into a mirror
/// room.
fn sealing(mut world: LevelWorld, portal: u32) -> LevelWorld {
    world.kinematic_geometry = door(Vec3::new(30.0, 0.0, 0.0), Vec3::new(30.0, 9.0, 0.0));
    world.kinematic_geometry.movers[0].sealed_portal_ids = vec![portal];
    world
}

/// `world` as a ready bundle, held across frames.
struct Held {
    world: LevelWorld,
    collision: LevelCollision,
    entry: EntryPoints,
    view: BundleView,
}

impl Held {
    fn new(world: LevelWorld) -> Self {
        let collision = LevelCollision::from_level(&world).unwrap();
        Self {
            entry: EntryPoints::of_level(&world, &collision.spawn_state),
            collision,
            view: BundleView::default(),
            world,
        }
    }

    fn walk(&mut self, app: &App, view: &HeldLevelView) -> VisibleRenderPreparation {
        let load = load_entry("held");
        let bundle = BundleLevel {
            world: &self.world,
            collision: &self.collision,
            entry: &self.entry,
            load: &load,
        };
        app.held_bundle_visibility(bundle, &mut self.view, view, planar())
    }
}

// A door closed at spawn state seals its portal for the camera's walk and the
// mirror's alike; the room beside it stays reachable by both.
#[test]
fn a_bundles_closed_door_seals_its_portal_for_the_camera_and_the_mirror() {
    let app = water_app();
    let [sealed_room, open_room] = MIRROR_ROOMS;

    let mut open = Held::new(world(WATER_ROOM));
    let control = open.walk(&app, &looking_up());
    assert!(cells(&control.visible_cells).contains(&sealed_room));

    let mut closed = Held::new(sealing(world(WATER_ROOM), 0));
    let walked = closed.walk(&app, &looking_up());
    assert!(!cells(&walked.visible_cells).contains(&sealed_room));
    assert!(cells(&walked.visible_cells).contains(&open_room));

    let below = closed.walk(&app, &view());
    let drawn = cells(closed.view.planar().drawn_cells(&below.visible_cells));
    assert!(!drawn.contains(&sealed_room), "{drawn:?}");
    assert!(drawn.contains(&open_room), "{drawn:?}");
}

// The travel a held level is lit by is what its first Running frame would hand
// over with no tick run: a commit leaves its lighting as it settled.
#[test]
fn a_bundles_mover_travel_is_what_its_spawn_would_hand_over() {
    let app = water_app();
    let mut held = Held::new(sealing(world(WATER_ROOM), 0));
    held.walk(&app, &looking_up());
    let mut registry = EntityRegistry::new();
    spawn_loaded_kinematic_movers(&mut registry, &held.world, ENGINE_AUTO_CLOSE_MS).unwrap();
    let mut running = KinematicMoverRenderCollector::new();
    running.collect_mover_travel(&registry, Some(&held.world));
    assert_eq!(held.view.mover_travel().len(), 1);
    assert_eq!(held.view.mover_travel(), running.mover_travel());
}

// Blocks only the bundle's mirror draws are in its settle demand.
#[test]
fn a_bundles_mirror_only_blocks_are_demanded() {
    let app = water_app();
    let mut held = Held::new(world(WATER_ROOM));
    let mut rig = Rig::corridor(None);
    for frame in 0..16 {
        let main = held.walk(&app, &view());
        let drawn = held.view.planar().drawn_cells(&main.visible_cells);
        let batch = rig.settling_frame(main.stats.camera_cell, main.stats.path, drawn);
        if frame == 0 {
            let requested = rig.requested_blocks();
            for room in MIRROR_ROOMS {
                assert!(!cells(&main.visible_cells).contains(&room));
                assert!(requested.contains(&room), "room {room}: {requested:?}");
            }
        }
        if let Some(batch) = batch {
            rig.install_all(&batch, headroom(8));
        }
        rig.complete_all();
    }
    assert_eq!(rig.controller.unsettled_blocks(), Some(0));
    for room in MIRROR_ROOMS {
        assert_eq!(rig.controller.phase(room), BlockPhase::Installed);
    }
}

/// Everything of the running level a held frame could disturb.
fn running_state(app: &App) -> impl PartialEq + std::fmt::Debug + use<> {
    let registry = script_ctx(app).registry.clone();
    let registry = registry.borrow();
    (
        app.presentation.blocked_portals.clone(),
        app.presentation
            .kinematic_mover_render
            .mover_travel()
            .to_vec(),
        app.presentation.planar_render.held_selection().map(|held| {
            let index = held.candidate_index;
            (index, held.h.to_bits())
        }),
        app.presentation
            .planar_render
            .camera()
            .map(|mirror| mirror.h.to_bits()),
        cells(app.presentation.planar_render.visible()).to_vec(),
        app.environment_volumes.clone(),
        (app.camera.position, app.camera.yaw, app.camera.pitch),
        registry
            .iter_with_kind(postretro_entities::ComponentKind::Transform)
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
    )
}

// Beside a level with its own mirror and a door sealing one mirror room, a
// bundle with other water and another door resolves its own; the running
// level's mask, mover travel, mirror, water, camera and entities stay put, and
// its next frame draws the cells it drew.
#[test]
fn walking_a_bundle_leaves_the_running_levels_view_as_it_was() {
    let mut app = water_app();
    let running = sealing(world(WATER_ROOM), 0);
    crate::runtime_movers::spawn_loaded_kinematic_movers(
        &mut script_ctx(&app).registry.borrow_mut(),
        &running,
        crate::runtime_movers::ENGINE_AUTO_CLOSE_MS,
    )
    .unwrap();
    app.install_environment_volumes(&running);
    app.level = Some(running);
    let before = play_frame_walk(&mut app, &view().camera, planar());
    let state = running_state(&app);
    let [running_sealed, bundle_sealed] = MIRROR_ROOMS;
    assert!(!cells(app.presentation.planar_render.visible()).contains(&running_sealed));

    let waters: &[(f32, &[WaterRect])] = &[(-0.5, &[ROOM_WATER])];
    let mut held = Held::new(sealing(world_with_waters(WATER_ROOM, waters), 1));
    for _ in 0..2 {
        held.walk(&app, &view());
    }
    let mirrored = cells(held.view.planar().visible());
    assert!(mirrored.contains(&running_sealed), "{mirrored:?}");
    assert!(!mirrored.contains(&bundle_sealed), "{mirrored:?}");
    assert_eq!(running_state(&app), state);

    let after = play_frame_walk(&mut app, &view().camera, planar());
    assert_eq!(cells(&after.visible_cells), cells(&before.visible_cells));
    assert_eq!(running_state(&app), state);
}

/// Two planes 5 cm apart. From the fixture's camera the lower scores over the
/// upper, inside the hysteresis margin; only the upper reaches the room's near
/// end.
fn two_planes() -> LevelWorld {
    const FAR_END: WaterRect = ([-4.0, -4.0], [4.0, 3.0]);
    const WHOLE_LENGTH: WaterRect = ([-2.3, -4.0], [2.3, 4.0]);
    world_with_waters(WATER_ROOM, &[(0.0, &[FAR_END]), (0.05, &[WHOLE_LENGTH])])
}

/// [`two_planes`] through the load's stages, with no renderer.
fn two_plane_bundle() -> LevelBundle {
    let (level, prm_root) = write_textured_level();
    let pool = test_pool();
    let mut inputs = inputs_for(level.path(), prm_root.path());
    inputs.hooks.edit_world = Some(|world| *world = two_planes());
    let progress = Arc::new(LevelLoadProgress::new());
    let mut stages = start_level_load_stages(pool.group(), inputs, None, progress);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Some(outcome) = stages.try_take(None) {
            let bundle = outcome.unwrap_or_else(|failure| panic!("the load failed: {failure}"));
            let mut retirement = stages.cancel(None);
            while !retirement.try_finish() {
                assert!(std::time::Instant::now() < deadline, "never retired");
                std::thread::yield_now();
            }
            return bundle;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the load never yielded"
        );
        std::thread::yield_now();
    }
}

fn selected(app: &App) -> Option<usize> {
    let held = app.presentation.planar_render.held_selection();
    held.map(|plane| plane.candidate_index)
}

// The plane the held frames selected is held by the commit's first frame; a
// fresh mirror at the same pose picks the other, the control.
#[test]
fn the_commit_carries_a_bundles_mirror_selection_into_its_first_frame() {
    let at_near_end = HeldLevelView {
        camera: camera_aimed(Vec3::new(0.0, 1.5, 3.4), Vec3::new(0.0, 0.0, 4.9)),
    };
    for settled in [false, true] {
        let mut app = water_app();
        let mut bundle = app
            .check_level_bundle(two_plane_bundle())
            .unwrap_or_else(|failure| panic!("the checks pass: {failure}"));
        let load = load_entry("held");
        if settled {
            let mut held = std::mem::take(&mut bundle.view);
            for pose in [&at_near_end, &view()] {
                app.held_bundle_visibility(bundle.level(&load), &mut held, pose, planar());
            }
            let plane = held.planar().held_selection().expect("a held plane");
            assert_eq!(plane.candidate_index, 1, "held under the margin");
            bundle.view = held;
        }
        app.commit_checked_level_bundle(bundle);
        play_frame_walk(&mut app, &view().camera, planar());
        let expected = if settled { 1 } else { 0 };
        assert_eq!(selected(&app), Some(expected), "settled: {settled}");
    }
}
