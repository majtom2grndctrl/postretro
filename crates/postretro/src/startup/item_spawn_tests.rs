//! First-slice `item_spawn` compilation (without a project FGD), TS & Luau
//! manifest parity (`defineResource`, `player.health.amount`, `<res>.amount`),
//! `start_empty` / `TriggerCommand::Fire` idempotence while full, once-warnings
//! on unknown/untouchable/enemy items, and end-to-end single-player take/refuse.
//! See: context/lib/items.md §1–§3

use postretro_entities::components::health::{HealthComponent, set_health_absolute};
use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::{AmmoReserve, ComponentKind, Transform};
use postretro_sim::item_spawner::fire_item_spawn_member;
use postretro_test_log_capture::LogCapture;

use super::fluids_swim_surface_tests::run_manifest;
use super::item_level_fixture_tests::{
    AWAY, fire, health, holds, install, mod_of, place, point, set_health, stand_on, standing,
};
use super::level_host::Level;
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

    for (start_script, source) in [
        ("start-script.js", bundled_js.as_str()),
        ("start-script.luau", LUAU_FIRST_SLICE_MOD),
    ] {
        let world = load(&single_prl_bytes);
        let mut level = Level::install_mod(start_script, source, world, false);
        assert_eq!(
            standing(&level, "medkit"),
            1,
            "the single item_spawn yields its medkit at level start"
        );

        // At 100/100 HP, standing on the medkit refuses it and leaves it in the world.
        level.frame();
        assert_eq!(standing(&level, "medkit"), 1);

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
        assert_eq!(standing(&level, "medkit"), 0);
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
    let mut level = Level::install_mod("start-script.js", &bundled_js, rules_world, false);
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
        standing(&level, "shell_box"),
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
        standing(&level, "shell_box"),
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
        standing(&level, "shell_box"),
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
    assert_eq!(standing(&level, "shell_box"), 0);

    fire_item_spawn_member(
        &mut level.ctx.registry.borrow_mut(),
        delayed_point,
        &spawn_context,
    );
    assert_eq!(
        standing(&level, "shell_box"),
        1,
        "firing after the item is taken spawns a fresh item"
    );
}

#[test]
fn a_price_resource_with_no_price_warns_once_naming_its_point_and_the_item_is_free() {
    let mut map = RoomMap::for_copies(4);
    let spot = |index: usize| [index as i32 * 128, 0];
    let resource = ("price_resource", "shells");
    let item = ("item", "medkit");
    let shelves = [
        ("item_spawn", vec![item, resource, ("_tags", "shelf0")]),
        (
            "item_spawn",
            vec![item, resource, ("price", ""), ("_tags", "shelf1")],
        ),
        ("medkit", vec![resource, ("_tags", "shelf2")]),
    ];
    for (index, (classname, keys)) in shelves.iter().enumerate() {
        place(&mut map, classname, spot(index), keys);
    }
    let world = map.compile();
    let log = LogCapture::start();
    let mut level = install(&mod_of(""), world);

    for index in 0..shelves.len() {
        let point = point(&level, &format!("shelf{index}"));
        let at = level
            .ctx
            .registry
            .borrow()
            .get_component::<Transform>(point)
            .unwrap()
            .position;
        log.assert_logged_once(
            log::Level::Warn,
            &format!(
                "@ ({:.3}, {:.3}, {:.3}): `price_resource` `shells` is set but `price` is blank; the item `medkit` is free",
                at.x, at.y, at.z
            ),
        );

        assert!(holds(&level, point), "shelf{index}");
        set_health(&level, 50.0);
        stand_on(&level, spot(index));
        level.run(3);
        assert!(!holds(&level, point), "shelf{index} is taken");
        assert!(health(&level) > 50.0, "shelf{index} gives");
    }
}

/// A price nobody can be asked for, and what the warning says of it.
const BAD_PRICES: [(&str, &str, &str); 7] = [
    ("0", "shells", "`price` value `0`"),
    ("-5", "shells", "`price` value `-5`"),
    ("1.5", "shells", "`price` value `1.5`"),
    ("cheap", "shells", "`price` value `cheap`"),
    ("50", "gold", "`price_resource` `gold` of `medkit`"),
    ("50", "", "`price` 50 of `medkit` needs a `price_resource`"),
    // By classname it is the same point.
    ("half", "shells", "`price` value `half`"),
];

#[test]
fn a_price_that_cannot_be_asked_warns_once_naming_its_point_and_never_gives_the_item_away() {
    let mut map = RoomMap::for_copies(4);
    let spot = |index: usize| [index as i32 * 64, 0];
    for (index, (price, resource, _)) in BAD_PRICES.iter().enumerate() {
        let classname = if *price == "half" {
            "medkit"
        } else {
            "item_spawn"
        };
        let tag = format!("shelf{index}");
        let mut keys = vec![
            ("price", *price),
            ("price_resource", *resource),
            ("_tags", tag.as_str()),
        ];
        if classname == "item_spawn" {
            keys.push(("item", "medkit"));
        }
        place(&mut map, classname, spot(index), &keys);
    }
    let world = map.compile();
    let log = LogCapture::start();
    let mut level = install(&mod_of(""), world);

    for (index, (_, _, says)) in BAD_PRICES.iter().enumerate() {
        let point = point(&level, &format!("shelf{index}"));
        let at = level
            .ctx
            .registry
            .borrow()
            .get_component::<Transform>(point)
            .unwrap()
            .position;
        let named = format!("@ ({:.3}, {:.3}, {:.3})", at.x, at.y, at.z);
        let warned = log
            .records()
            .iter()
            .filter(|record| {
                record.level == log::Level::Warn
                    && record.message.contains(&named)
                    && record.message.contains(says)
            })
            .count();
        assert_eq!(warned, 1, "{says} {named}: {:?}", log.records());

        set_health(&level, 50.0);
        fire(&level, point);
        stand_on(&level, spot(index));
        level.use_pressed = true;
        level.run(3);
        assert!(!holds(&level, point), "{says}: fired, it is still empty");
        assert_eq!(health(&level), 50.0, "{says}");
    }
    stand_on(&level, AWAY);
    assert_eq!(standing(&level, "medkit"), 0);
}
