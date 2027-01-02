//! The dev mod's item map, `maps/supply-yard.map`: what it names is registered,
//! and a walk through it goes as its README says.
//! See: context/lib/items.md · content/dev/maps/supply-yard.README.md

use std::collections::BTreeSet;

use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::{ComponentKind, DescriptorProvenance, Transform};
use postretro_level_loader::LevelWorld;
use postretro_test_log_capture::LogCapture;

use super::fluids_swim_surface_tests::dev_manifest;
use super::ghost_links_surface_tests::UNRELATED_WARNINGS;
use super::item_level_fixture_tests::{carries, set_health, standing};
use super::item_play_fixture_tests::Play;
use super::level_host::{Level, SETTLE};
use super::map_groups_test_map::METRES_PER_MAP_UNIT;
use super::teleporters_surface_tests::{compile, workspace};
use crate::coop_fixture_tests::{authored_entities, tags};

const MAP: &str = "supply-yard";
/// From one room's south-west corner to the next one's, in map units.
const PITCH: i32 = 320;
/// Metres from the middle of a standing player to their eye.
const EYE: f32 = 0.5;

/// `x`, `y` within the room `east` rooms along and `north` rooms up.
fn room([east, north]: [i32; 2], [x, y]: [i32; 2]) -> [i32; 2] {
    [east * PITCH + x, north * PITCH + y]
}

const START: [i32; 2] = [0, 0];
const CLINIC: [i32; 2] = [1, 0];
const AMMO: [i32; 2] = [2, 0];
const CASH: [i32; 2] = [3, 0];
const PILE: [i32; 2] = [3, 1];
const KEY: [i32; 2] = [3, 2];
const SHELF: [i32; 2] = [2, 1];
const DELIVERY: [i32; 2] = [1, 1];
const SHOP: [i32; 2] = [0, 1];
const TOLL: [i32; 2] = [0, 2];

fn world() -> LevelWorld {
    let out = tempfile::tempdir().unwrap();
    compile(MAP, out.path())
}

fn yard() -> Level {
    Level::install(world())
}

/// What lies in the room for somebody to take, each by its name.
fn items_in(level: &Level, room: [i32; 2]) -> Vec<(String, Vec3)> {
    let registry = level.ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::Touchable)
        .filter_map(|(id, _)| {
            let provenance = registry.get_component::<DescriptorProvenance>(id).ok()?;
            let at = registry.get_component::<Transform>(id).ok()?.position;
            let corner = [-at.z, -at.x]
                .map(|metres| ((metres / METRES_PER_MAP_UNIT) as i32).div_euclid(PITCH));
            (corner == room).then(|| (provenance.canonical_name.clone(), at))
        })
        .collect()
}

fn lying_in(level: &Level, room: [i32; 2]) -> Vec<String> {
    let mut names: Vec<String> = items_in(level, room)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    names.sort();
    names
}

fn weapons(level: &Level) -> usize {
    let registry = level.ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(level.pawn).unwrap();
    inventory.wieldables.iter().flatten().count()
}

/// Look at the one item called `name` in the room.
fn look_at(play: &mut Play, name: &str, room: [i32; 2]) {
    let items = items_in(&play.level, room);
    let found: Vec<Vec3> = items
        .iter()
        .filter(|(item, _)| item == name)
        .map(|&(_, at)| at)
        .collect();
    let [target] = found[..] else {
        panic!("one `{name}` in the room, not {}", found.len());
    };
    let eye = play.level.position() + Vec3::Y * EYE;
    let to = (target - eye).normalize();
    play.level.look = ((-to.x).atan2(-to.z), to.y.asin());
    // A press finds what the player was shown.
    play.level.run(1);
}

#[test]
fn everything_the_yard_names_is_registered_and_it_loads_without_a_warning() {
    let entities = authored_entities(MAP);
    let manifest = dev_manifest();
    let descriptor = |name: &str| {
        manifest
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some(name))
    };
    let on_map: BTreeSet<String> = entities.iter().flat_map(tags).collect();

    let log = LogCapture::start();
    let level = yard();
    let warnings: Vec<String> = log
        .records()
        .into_iter()
        .filter(|record| record.level <= log::Level::Warn)
        .map(|record| record.message)
        .filter(|message| {
            !UNRELATED_WARNINGS
                .iter()
                .chain(&["[Material] Unknown prefix 'glow'"])
                .any(|unrelated| message.contains(unrelated))
        })
        .collect();
    assert!(warnings.is_empty(), "{warnings:#?}");
    let script = level.wire.expect("the level script runs");

    let mut items = BTreeSet::new();
    for entity in &entities {
        let value = |key: &str| {
            entity
                .get(key)
                .map(String::as_str)
                .filter(|value| !value.is_empty())
        };
        if let Some(item) = value("item") {
            let found = descriptor(item).unwrap_or_else(|| panic!("no `{item}`"));
            assert!(found.touchable.is_some(), "`{item}` can be taken");
            items.insert(item);
        }
        if let Some(class) = value("entity_class") {
            let found = descriptor(class).unwrap_or_else(|| panic!("no `{class}`"));
            assert!(found.movement.is_some(), "`{class}` is a player");
        }
        if let Some(resource) = value("price_resource") {
            assert!(
                manifest.resources.get(resource).is_some(),
                "`{resource}` is registered"
            );
        }
        if let Some(reaction) = value("on_taken") {
            assert!(
                script.contains(&format!("\"{reaction}\"")),
                "the script declares `{reaction}`"
            );
        }
        if let Some(tag) = value("target_tag") {
            assert!(on_map.contains(tag), "something carries `{tag}`");
        }
    }
    assert!(items.len() > 8, "fixture: the yard's items, {items:?}");

    // Each tag its scripts name is on the map: one that is not finds nothing.
    for file in ["supply-yard", "supply-yard-hud", "supply-yard-items"] {
        let path = workspace().join(format!("content/dev/scripts/{file}.ts"));
        let source = std::fs::read_to_string(path).unwrap();
        for name in source.split('"').filter(|word| {
            word.strip_prefix("yard_")
                .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        }) {
            assert!(
                on_map.contains(name) || descriptor(name).is_some(),
                "{file}.ts names `{name}`, which the map does not"
            );
        }
    }
}

#[test]
fn a_walk_through_the_yard_pays_heals_arms_and_sells_as_its_readme_says() {
    let mut play = Play::in_level(yard());
    play.level.run(SETTLE);

    // The plasma rifle is each player's own.
    play.go(room(START, [208, 208]));
    assert_eq!(carries(&play.level, "reference_plasma_bolt"), 1);

    // Nothing in the clinic is used up before it helps.
    play.go(room(CLINIC, [64, 200]));
    play.go(room(CLINIC, [192, 200]));
    assert_eq!(lying_in(&play.level, CLINIC), ["yard_armor", "yard_medkit"]);
    play.go(room(CLINIC, [128, 48]));
    assert_eq!(play.health(), 100.0, "the armour took it");
    play.go(room(CLINIC, [192, 200]));
    assert_eq!(lying_in(&play.level, CLINIC), ["yard_medkit"]);
    set_health(&play.level, 50.0);
    play.go(room(CLINIC, [64, 200]));
    assert_eq!(play.health(), 75.0);

    // One pile of shells, and a crate that is never empty.
    play.go(room(AMMO, [56, 208]));
    assert_eq!(play.counts(["shellsBuck"]), [8]);
    play.go(room(AMMO, [128, 40]));
    play.level.run(10);
    assert!(play.counts(["shellsBuck"]) > [24]);
    assert!(lying_in(&play.level, AMMO).contains(&"yard_shells".to_owned()));

    for at in [[48, 40], [128, 40], [208, 40], [224, 224]] {
        play.go(room(CASH, at));
    }
    assert_eq!(play.counts(["cash"]), [400]);

    // Two weapons of the pile fill the slots; the third takes a trade.
    play.go(room(PILE, [68, 128]));
    play.press_use();
    assert_eq!(carries(&play.level, "reference_shotgun"), 1);
    play.go(room(PILE, [184, 128]));
    play.press_use();
    assert_eq!(carries(&play.level, "reference_rocket"), 1);
    play.go(room(PILE, [128, 192]));
    play.press_use();
    assert_eq!(standing(&play.level, "yard_smg"), 1, "no slot is free");
    play.level.trade_pressed = true;
    play.level.run(2);
    assert_eq!(carries(&play.level, "yard_smg"), 1);
    assert_eq!(weapons(&play.level), 4);
    assert_eq!(lying_in(&play.level, PILE).len(), 1, "what was in hand");

    let shut = play.door_height("yard_closet_door");
    play.go(room(KEY, [160, 176]));
    play.press_use();
    assert_eq!(play.slot("supplyYard.keys"), 1.0);
    play.level.run(90);
    assert!(play.door_height("yard_closet_door") > shut + 2.0);

    // The shelf sells to who looks at the thing and can pay.
    play.sounds();
    play.go(room(SHELF, [176, 220]));
    look_at(&mut play, "reference_rocket", SHELF);
    play.press_use();
    assert_eq!(play.counts(["cash"]), [400]);
    assert_eq!(play.sounds(), ["weapons/dry_fire"]);
    play.go(room(CLINIC, [128, 48]));
    play.go(room(SHELF, [80, 220]));
    look_at(&mut play, "yard_armor", SHELF);
    play.press_use();
    assert_eq!(play.counts(["cash"]), [300]);
    assert_eq!(lying_in(&play.level, SHELF), ["reference_rocket"]);

    let [shells] = play.counts(["shellsBuck"]);
    play.go(room(SHELF, [128, 52]));
    play.press_use();
    assert_eq!(play.counts(["cash", "shellsBuck"]), [250, shells + 8]);

    // The button brings cash, one stack at a time.
    play.go(room(DELIVERY, [128, 224]));
    assert!(lying_in(&play.level, DELIVERY).is_empty());
    play.press_use();
    play.level.run(20);
    play.press_use();
    play.level.run(2);
    assert_eq!(lying_in(&play.level, DELIVERY), ["yard_cash"]);
    play.go(room(DELIVERY, [128, 48]));
    assert_eq!(play.counts(["cash"]), [350]);

    play.go(room(SHOP, [80, 128]));
    play.press_use();
    play.level.app.dispatch_system_commands();
    assert_eq!(play.menu().as_deref(), Some("supplyYardShop"));
    play.press_button("supplyYardShop", "buyShells");
    assert_eq!(play.counts(["cash", "shellsBuck"]), [300, shells + 16]);
    play.press_button("supplyYardShop", "close");
    assert_eq!(play.menu(), None);

    // The vault opens once for its price, and its panel goes quiet.
    let shut = play.door_height("yard_vault_door");
    play.go(room(TOLL, [224, 52]));
    play.press_use();
    assert_eq!(play.counts(["cash"]), [0]);
    play.level.run(90);
    assert!(play.door_height("yard_vault_door") > shut + 2.0);
    play.sounds();
    play.press_use();
    play.level.run(2);
    assert!(play.sounds().is_empty());
}

#[test]
fn a_vault_paid_for_opens_by_itself_when_the_level_loads_again() {
    let mut play = Play::in_level(yard());
    let shut = play.door_height("yard_vault_door");
    play.level.run(90);
    assert_eq!(play.door_height("yard_vault_door"), shut);
    play.hold("cash", 300);
    play.go(room(TOLL, [224, 52]));
    play.press_use();
    assert_eq!(play.counts(["cash"]), [0]);

    play.level.reinstall(world());
    assert_eq!(play.door_height("yard_vault_door"), shut);
    let mut play = Play::in_level(play.level);
    play.level.run(90);
    assert!(play.door_height("yard_vault_door") > shut + 2.0);
}
