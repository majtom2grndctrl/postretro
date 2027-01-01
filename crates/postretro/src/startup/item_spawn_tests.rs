//! First-slice `item_spawn` compilation (without a project FGD), TS & Luau
//! manifest parity (`defineResource`, `player.health.amount`, `<res>.amount`),
//! `start_empty` / `TriggerCommand::Fire` idempotence while full, once-warnings
//! on unknown/untouchable/enemy items, and end-to-end single-player take/refuse.
//! See: context/lib/items.md §1–§3 · context/plans/in-progress/E16--item-pickups/index.md (AC 91)

use std::cell::RefCell;
use std::rc::Rc;

use postretro_entities::components::health::{HealthComponent, set_health_absolute};
use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::{AmmoReserve, ComponentKind, DescriptorProvenance, Transform};
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::runtime::ModManifestResult;
use postretro_sim::item_spawner::fire_item_spawn_member;
use postretro_test_log_capture::LogCapture;

use super::fluids_swim_surface_tests::run_manifest;
use super::level_host::Level;
use super::lifecycle::tests::{script_ctx, test_app};
use super::map_groups_test_map::{RoomMap, box_brush, load};

const TS_FIRST_SLICE_MOD: &str = r#"
import { defineEntity, defineMod, defineResource, getGameState } from "postretro";

const { player } = getGameState();

export const shells = defineResource({ max: 50 });

export const medkit = defineEntity({
  canonicalName: "medkit",
  components: {
    mesh: { model: "models/decraniated_low_poly_retro_pixel/scene.gltf" },
    touchable: { gives: [player.health.amount(25)], sound: "items/medkit" },
  },
});

export const shellBox = defineEntity({
  canonicalName: "shell_box",
  components: {
    mesh: { model: "models/decraniated_low_poly_retro_pixel/scene.gltf" },
    touchable: { gives: [shells.amount(8)] },
  },
});

export const crateProp = defineEntity({
  canonicalName: "crate_prop",
  components: {
    mesh: { model: "models/decraniated_low_poly_retro_pixel/scene.gltf" },
  },
});

export const playerPawn = defineEntity({
  canonicalName: "player",
  components: {
    health: { max: 100 },
    movement: {
      capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
      ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 10, stepHeight: 0.3 },
      air: { forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5 },
      fall: { terminalVelocity: 40 },
    },
  },
});

export default defineMod({
  id: "first-slice-items",
  name: "First Slice Items",
  version: "0.1.0",
  resources: [shells],
  entities: [medkit, shellBox, crateProp, playerPawn],
});
"#;

const LUAU_FIRST_SLICE_MOD: &str = r#"
local Postretro = require("postretro")
local player = Postretro.getGameState().player

local shells = Postretro.defineResource("shells", { max = 50 })

local medkit = Postretro.defineEntity({
  canonicalName = "medkit",
  components = {
    mesh = { model = "models/decraniated_low_poly_retro_pixel/scene.gltf" },
    touchable = { gives = { player.health:amount(25) }, sound = "items/medkit" },
  },
})

local shellBox = Postretro.defineEntity({
  canonicalName = "shell_box",
  components = {
    mesh = { model = "models/decraniated_low_poly_retro_pixel/scene.gltf" },
    touchable = { gives = { shells:amount(8) } },
  },
})

local crateProp = Postretro.defineEntity({
  canonicalName = "crate_prop",
  components = {
    mesh = { model = "models/decraniated_low_poly_retro_pixel/scene.gltf" },
  },
})

local playerPawn = Postretro.defineEntity({
  canonicalName = "player",
  components = {
    health = { max = 100 },
    movement = {
      capsule = { radius = 0.4, halfHeight = 0.8, eyeHeight = 0.5 },
      ground = { speed = { walk = 7, run = 11, crouch = 3 }, accel = 10, stepHeight = 0.3 },
      air = { forwardSteer = 0, accel = 0.7, maxControlSpeed = 0.5, bunnyHop = false, jumps = 0, jumpVelocity = 5.5 },
      fall = { terminalVelocity = 40 },
    },
  },
})

return Postretro.defineMod({
  id = "first-slice-items",
  name = "First Slice Items",
  version = "0.1.0",
  resources = { shells },
  entities = { medkit, shellBox, crateProp, playerPawn },
})
"#;

fn install_first_slice_level(manifest: &ModManifestResult, world: LevelWorld) -> Level {
    let mut app = test_app();
    let ctx = script_ctx(&app);
    let captured = Rc::new(RefCell::new(None));
    Level::prepare(&mut app, &ctx, &captured);
    {
        let session = app.session.as_mut().unwrap();
        let spawn_context = session.scripting.spawn_context.clone();
        let auto_close = session.scripting.auto_close_timers.clone();
        session.trigger_system =
            postretro_sim::trigger_system::TriggerSystem::with_mover_auto_close_timers(auto_close)
                .with_spawn_context(spawn_context);
    }
    postretro_scripting_core::resource_vocabulary::commit_resource_vocabulary(
        &ctx,
        manifest.resources.clone(),
    );
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(manifest.entities.clone());
    let wire = Level::load(&mut app, &ctx, &captured, world, false);
    let pawn = Level::boot_pawn(&ctx);
    Level {
        app,
        ctx,
        pawn,
        wire,
        captured,
        tick: 0,
        anim_time: 0.0,
        shots: Vec::new(),
        fire_cues: Vec::new(),
        own_shots: 0,
        use_pressed: false,
        level_tags: Vec::new(),
    }
}

fn count_touchables_named(registry: &postretro_entities::EntityRegistry, name: &str) -> usize {
    registry
        .iter_with_kind(ComponentKind::Touchable)
        .filter(|&(id, _)| {
            !registry
                .is_marked_for_end_of_frame_removal(id)
                .unwrap_or(true)
                && registry
                    .get_component::<DescriptorProvenance>(id)
                    .is_ok_and(|provenance| provenance.canonical_name == name)
        })
        .count()
}

#[test]
fn compiles_without_project_fgd_start_empty_fire_idempotent_while_full_and_unknown_or_untouchable_warns_once()
 {
    let ts_dir = tempfile::tempdir().unwrap();
    let ts_entry = ts_dir.path().join("start-script.ts");
    std::fs::write(&ts_entry, TS_FIRST_SLICE_MOD).unwrap();
    let bundled_js = postretro_script_compiler::bundle_entry(&ts_entry).expect("TS mod bundles");
    let ts_manifest = run_manifest("start-script.js", &bundled_js).expect("TS mod runs");
    let luau_manifest =
        run_manifest("start-script.luau", LUAU_FIRST_SLICE_MOD).expect("Luau mod runs");
    assert_eq!(
        ts_manifest.resources, luau_manifest.resources,
        "TS and Luau defineResource lower identically"
    );
    assert_eq!(
        ts_manifest.entities, luau_manifest.entities,
        "TS and Luau touchable.gives lower identically"
    );

    // 1. Minimal map in a bare temp directory (no project FGD) with one `item_spawn`
    //    compiles via `prl-build`, loads, and yields its item at the player's spawn.
    let mut single_map = RoomMap::for_copies(1);
    single_map.entity(
        &[
            ("classname", "item_spawn"),
            ("origin", "-32 -160 32"),
            ("item", "medkit"),
        ],
        "",
    );
    let single_prl_bytes = single_map.compile_bytes();

    for manifest in [&ts_manifest, &luau_manifest] {
        let mut level = install_first_slice_level(manifest, load(&single_prl_bytes));
        assert_eq!(
            count_touchables_named(&level.ctx.registry.borrow(), "medkit"),
            1,
            "the single item_spawn yields its medkit at level start"
        );

        // At 100/100 HP, standing on the medkit refuses it and leaves it in the world.
        level.frame();
        assert_eq!(
            count_touchables_named(&level.ctx.registry.borrow(), "medkit"),
            1
        );

        // Hurt the player to 60/100 and tick once without moving: the medkit heals to 85 and is removed.
        set_health_absolute(&mut level.ctx.registry.borrow_mut(), level.pawn, 60.0);
        level.frame();
        let hp = level
            .ctx
            .registry
            .borrow()
            .get_component::<HealthComponent>(level.pawn)
            .unwrap()
            .current;
        assert!((hp - 85.0).abs() < 1.0e-5, "expected 85.0 HP, got {hp}");
        assert_eq!(
            count_touchables_named(&level.ctx.registry.borrow(), "medkit"),
            0
        );
    }

    // 2. `start_empty "1"`, `fire` idempotence while item remains, trigger-driven `fire`,
    //    and once-warnings on unknown & non-touchable names.
    let mut rules_map = RoomMap::for_copies(1);
    rules_map.entity(
        &[
            ("classname", "item_spawn"),
            ("origin", "64 0 32"),
            ("item", "shell_box"),
            ("start_empty", "1"),
            ("_tags", "delayed_shells"),
        ],
        "",
    );
    rules_map.entity(
        &[
            ("classname", "trigger_volume"),
            ("name", "shells_plate"),
            ("activation", "touch"),
            ("command", "fire"),
            ("target_tag", "delayed_shells"),
            ("fire_mode", "multiple"),
            ("rearm_ms", "0"),
        ],
        &box_brush([-16, 80, 0], [16, 112, 48]),
    );
    for origin in ["0 -64 32", "32 -64 32"] {
        rules_map.entity(
            &[
                ("classname", "item_spawn"),
                ("origin", origin),
                ("item", "no_such_item"),
            ],
            "",
        );
    }
    for origin in ["0 64 32", "32 64 32"] {
        rules_map.entity(
            &[
                ("classname", "item_spawn"),
                ("origin", origin),
                ("item", "crate_prop"),
            ],
            "",
        );
    }
    let rules_world = rules_map.compile();

    let logs = LogCapture::start();
    let mut level = install_first_slice_level(&ts_manifest, rules_world);
    let captured_records = logs.records();

    let unknown_warnings = captured_records
        .iter()
        .filter(|record| {
            record.level == log::Level::Warn && record.message.contains("no_such_item")
        })
        .count();
    let untouchable_warnings = captured_records
        .iter()
        .filter(|record| record.level == log::Level::Warn && record.message.contains("crate_prop"))
        .count();
    assert_eq!(
        unknown_warnings, 1,
        "duplicate points naming an unknown item warn once: {captured_records:?}"
    );
    assert_eq!(
        untouchable_warnings, 1,
        "duplicate points naming a non-touchable descriptor warn once: {captured_records:?}"
    );
    assert_eq!(
        count_touchables_named(&level.ctx.registry.borrow(), "shell_box"),
        0,
        "start_empty point yields nothing until fired"
    );
    assert_eq!(
        level
            .ctx
            .registry
            .borrow()
            .iter_with_kind(ComponentKind::Touchable)
            .count(),
        0,
        "unknown and non-touchable points yield nothing"
    );

    let delayed_point = level
        .ctx
        .registry
        .borrow()
        .query_by_component_and_tag(ComponentKind::ItemSpawn, Some("delayed_shells"))
        .next()
        .unwrap()
        .0;
    let spawn_context = level
        .app
        .session
        .as_ref()
        .unwrap()
        .scripting
        .spawn_context
        .clone();

    // Step the player onto `shells_plate` (`trigger_volume` with `command "fire"`): spawns one `shell_box`.
    let (_, plate_min, plate_max) = level.trigger("shells_plate");
    let plate_center = (plate_min + plate_max) * 0.5;
    {
        let mut registry = level.ctx.registry.borrow_mut();
        let mut pawn_transform = *registry.get_component::<Transform>(level.pawn).unwrap();
        pawn_transform.position.x = plate_center.x;
        pawn_transform.position.z = plate_center.z;
        registry.set_component(level.pawn, pawn_transform).unwrap();
    }
    level.frame();
    assert_eq!(
        count_touchables_named(&level.ctx.registry.borrow(), "shell_box"),
        1,
        "one trigger fire produces one item"
    );
    let first_spawned = level
        .ctx
        .registry
        .borrow()
        .get_component::<ItemSpawnComponent>(delayed_point)
        .unwrap()
        .active_item
        .unwrap();

    // Firing again while the item remains on the point is a no-op.
    fire_item_spawn_member(
        &mut level.ctx.registry.borrow_mut(),
        delayed_point,
        &spawn_context,
    );
    assert_eq!(
        count_touchables_named(&level.ctx.registry.borrow(), "shell_box"),
        1,
        "firing while the item remains on the point spawns no second copy"
    );
    assert_eq!(
        level
            .ctx
            .registry
            .borrow()
            .get_component::<ItemSpawnComponent>(delayed_point)
            .unwrap()
            .active_item,
        Some(first_spawned)
    );

    // Move the player onto the point to take the 8 shells, then fire again to refill a fresh copy.
    let point_pos = level
        .ctx
        .registry
        .borrow()
        .get_component::<Transform>(delayed_point)
        .unwrap()
        .position;
    {
        let mut registry = level.ctx.registry.borrow_mut();
        let mut pawn_transform = *registry.get_component::<Transform>(level.pawn).unwrap();
        pawn_transform.position = point_pos;
        registry.set_component(level.pawn, pawn_transform).unwrap();
        registry
            .set_component(level.pawn, AmmoReserve::default())
            .unwrap();
    }
    level.frame();
    assert_eq!(
        level
            .ctx
            .registry
            .borrow()
            .get_component::<AmmoReserve>(level.pawn)
            .unwrap()
            .available("shells"),
        8
    );
    assert_eq!(
        count_touchables_named(&level.ctx.registry.borrow(), "shell_box"),
        0
    );

    fire_item_spawn_member(
        &mut level.ctx.registry.borrow_mut(),
        delayed_point,
        &spawn_context,
    );
    assert_eq!(
        count_touchables_named(&level.ctx.registry.borrow(), "shell_box"),
        1,
        "firing after the item is taken spawns a fresh item"
    );
}
