//! What the world keeps of a player whose seat is released: a character's takes
//! and weapons, and nothing of anybody else's.

use glam::Vec3;
use postretro_entities::components::item_spawn::{ItemPointKeys, ItemSpawnComponent, PointPrice};
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{
    EntityId, NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType,
    SlotValue, Taker, TouchMode, Transform,
};
use postretro_foundation::{
    DroppedRule, DroppedVisibility, DroppedWieldables, GiveDescriptor, NumberOrIr, Seat,
};

use super::dropped_scene::{REACH, Scene};
use super::non_weapon_descriptor;
use crate::item_spawner::{item_remains_on_point, resolve_item_spawns_for_level};
use crate::level_memory::read_level;

const HERE: Vec3 = Vec3::new(0.0, 1.0, 0.5);
const RUNNER: Taker = Taker::Character([7; 16]);
const NAMELESS: Taker = Taker::Seat(Seat(2));
const KEY_SLOT: &str = "keys.red";

/// Two players who stand where things lie: one a character, one not.
fn pair() -> Scene {
    let mut scene = Scene::new(WhenFull::Leave, 3);
    let second = scene.add_player(Vec3::new(0.0, 1.3, 1.0), 3);
    let first = scene.pawns[0];
    let mut registry = scene.ctx.registry.borrow_mut();
    registry.bind_pawn_seat(first, Seat(1));
    registry.set_pawn_character(first, Some([7; 16]));
    registry.bind_pawn_seat(second, Seat(2));
    drop(registry);
    scene
}

/// A key that gives one of [`KEY_SLOT`], which is `persist`ed or not.
fn with_key(scene: &mut Scene, persist: bool) {
    let record = SlotRecord::new(SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(0.0)),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist,
        readonly: false,
        ownership: SlotOwnership::Mod,
        network: ReplicationScope::None,
        per_owner: true,
        accumulate: None,
    });
    let mut slots = scene.ctx.slot_table.borrow_mut();
    slots.insert(KEY_SLOT.into(), record).unwrap();
    drop(slots);
    let give = GiveDescriptor::Slot {
        slot: KEY_SLOT.into(),
        amount: NumberOrIr::Literal(1.0),
    };
    let key = non_weapon_descriptor("key", TouchMode::Auto, REACH, vec![give]);
    scene.descriptors.push(key);
}

/// A point of `item` at `HERE` that both players have taken from.
fn taken_by_both(scene: &mut Scene, item: &str, keys: ItemPointKeys) -> EntityId {
    let mut registry = scene.ctx.registry.borrow_mut();
    let point = registry.spawn(Transform {
        position: HERE,
        ..Transform::default()
    });
    let spawner = ItemSpawnComponent {
        item_name: item.into(),
        keys,
        ..ItemSpawnComponent::default()
    };
    registry.set_component(point, spawner).unwrap();
    resolve_item_spawns_for_level(&mut registry, &scene.descriptors, None, &scene.spawns, true);
    drop(registry);
    for _ in 0..3 {
        scene.tick(&[]);
    }
    point
}

fn takers(scene: &Scene, point: EntityId) -> Vec<Taker> {
    let registry = scene.ctx.registry.borrow();
    let point = registry.get_component::<ItemSpawnComponent>(point).unwrap();
    point.takes.iter().map(|take| take.taker).collect()
}

fn forget(scene: &mut Scene, player: Taker) {
    let Scene {
        system,
        ctx,
        descriptors,
        spawns,
        ..
    } = scene;
    // As the mod's own descriptors are where the engine has them.
    ctx.data_registry.borrow_mut().entities = descriptors.clone();
    system.forget_player(&mut ctx.registry.borrow_mut(), ctx, spawns, player);
}

const EACH: ItemPointKeys = ItemPointKeys {
    respawn_ms: None,
    per_player: Some(true),
    keep_taken: None,
};

#[test]
fn a_released_character_has_taken_what_they_took_and_a_nameless_player_has_not() {
    let mut scene = pair();
    let point = taken_by_both(&mut scene, "auto", EACH);
    let mut took = takers(&scene, point);
    took.sort_unstable_by_key(|taker| *taker != RUNNER);
    assert_eq!(took, [RUNNER, NAMELESS]);

    forget(&mut scene, RUNNER);
    forget(&mut scene, NAMELESS);
    assert_eq!(takers(&scene, point), [RUNNER]);
}

#[test]
fn a_key_that_went_with_the_seat_is_there_again_unless_its_point_says_it_stays_taken() {
    for (persist, keep_taken, forgotten) in [
        (false, None, true),
        (true, None, false),
        (false, Some(true), false),
    ] {
        let mut scene = pair();
        with_key(&mut scene, persist);
        let keys = ItemPointKeys { keep_taken, ..EACH };
        let point = taken_by_both(&mut scene, "key", keys);
        assert!(takers(&scene, point).contains(&RUNNER));
        forget(&mut scene, RUNNER);
        assert_eq!(
            !takers(&scene, point).contains(&RUNNER),
            forgotten,
            "persist {persist}, keep_taken {keep_taken:?}"
        );
    }
}

#[test]
fn the_only_key_stands_there_again_once_its_slots_went_with_whoever_took_it() {
    for (persist, keep_taken, back) in [
        (false, None, true),
        (true, None, false),
        (false, Some(true), false),
    ] {
        for character in [Some([7; 16]), None] {
            let mut scene = pair();
            with_key(&mut scene, persist);
            for pawn in scene.pawns.clone() {
                let mut registry = scene.ctx.registry.borrow_mut();
                registry.set_pawn_character(pawn, character);
            }
            let keys = ItemPointKeys {
                per_player: Some(false),
                keep_taken,
                ..EACH
            };
            let point = taken_by_both(&mut scene, "key", keys);
            let took = takers(&scene, point);
            assert_eq!(took.len(), 1, "the first has it");
            forget(&mut scene, took[0]);
            let when = format!("persist {persist}, keep_taken {keep_taken:?}, {character:?}");
            assert_eq!(takers(&scene, point).is_empty(), back, "{when}");
            let registry = scene.ctx.registry.borrow();
            let point = registry.get_component::<ItemSpawnComponent>(point).unwrap();
            let stands = item_remains_on_point(&registry, point.active_item);
            assert_eq!(stands, back, "{when}");
        }
    }
}

// The release is told once, and a registry without room for the key lost it.
#[test]
fn a_key_released_into_a_full_registry_returns_once_there_is_room() {
    let mut scene = pair();
    with_key(&mut scene, false);
    let keys = ItemPointKeys {
        per_player: Some(false),
        ..EACH
    };
    let point = taken_by_both(&mut scene, "key", keys);
    // With a price, a save remembers that it is gone.
    {
        let mut registry = scene.ctx.registry.borrow_mut();
        let mut priced = registry
            .get_component::<ItemSpawnComponent>(point)
            .unwrap()
            .clone();
        priced.price = PointPrice::Asks {
            amount: 5,
            resource: "cash".into(),
        };
        registry.set_component(point, priced).unwrap();
    }
    let stands = |scene: &Scene| {
        let registry = scene.ctx.registry.borrow();
        let point = registry.get_component::<ItemSpawnComponent>(point).unwrap();
        item_remains_on_point(&registry, point.active_item)
    };
    let gone_in_a_save = |scene: &Scene| {
        let map = read_level(
            "arena".into(),
            &scene.ctx.registry.borrow(),
            &scene.system,
            &scene.ctx.data_registry.borrow(),
            &scene.ctx.slot_table.borrow(),
        );
        !map.emptied_points.is_empty()
    };
    scene.ctx.data_registry.borrow_mut().entities = scene.descriptors.clone();
    assert!(gone_in_a_save(&scene), "fixture: a take is remembered");

    fill_registry(&scene, true);
    let took = takers(&scene, point);
    assert_eq!(took.len(), 1, "the first has it");
    forget(&mut scene, took[0]);
    scene.tick(&[]);
    assert!(!stands(&scene), "fixture: no room for it");
    assert!(
        !gone_in_a_save(&scene),
        "the next level puts it there again"
    );

    fill_registry(&scene, false);
    scene.tick(&[]);
    assert!(stands(&scene));
    assert!(takers(&scene, point).is_empty());
}

/// Leave the registry no room for another entity, or all it has.
fn fill_registry(scene: &Scene, full: bool) {
    let mut registry = scene.ctx.registry.borrow_mut();
    let limit = if full { 0 } else { usize::from(u16::MAX) };
    registry.set_test_capacity_limit(limit);
    assert_eq!(registry.is_full(), full);
}

#[test]
fn an_item_the_first_player_has_is_still_gone_once_they_are() {
    let mut scene = pair();
    let keys = ItemPointKeys {
        per_player: Some(false),
        ..EACH
    };
    let point = taken_by_both(&mut scene, "auto", keys);
    let took = takers(&scene, point);
    assert_eq!(took.len(), 1);
    forget(&mut scene, took[0]);
    assert_eq!(takers(&scene, point), took);
}

#[test]
fn what_a_player_took_and_dropped_is_their_characters_once_they_are_recognized() {
    let mut scene = pair();
    scene.set_rule(DroppedWieldables {
        rule: DroppedRule {
            visible_to: DroppedVisibility::Dropper,
            ..DroppedRule::default()
        },
        ..DroppedWieldables::default()
    });
    let point = taken_by_both(&mut scene, "auto", EACH);
    let nameless = scene.pawns[1];
    scene.give(nameless, "pistol");
    let weapon = scene.drop_held(nameless);

    let mut registry = scene.ctx.registry.borrow_mut();
    scene
        .system
        .recognize_player(&mut registry, NAMELESS, RUNNER);
    drop(registry);
    assert_eq!(takers(&scene, point), [RUNNER], "one take, not two");
    let registry = scene.ctx.registry.borrow();
    let data = scene.ctx.data_registry.borrow();
    let hidden = scene.system.hidden_items(&registry, &data);
    assert!(!hidden.from(RUNNER).contains(&weapon));
    assert!(hidden.from(NAMELESS).contains(&weapon));
}

#[test]
fn only_a_character_has_their_own_dropped_weapon_kept_for_them() {
    let mut scene = pair();
    scene.set_rule(DroppedWieldables {
        rule: DroppedRule {
            visible_to: DroppedVisibility::Dropper,
            ..DroppedRule::default()
        },
        ..DroppedWieldables::default()
    });
    let [runner, nameless] = [scene.pawns[0], scene.pawns[1]];
    let weapons = [runner, nameless].map(|pawn| {
        scene.give(pawn, "pistol");
        scene.drop_held(pawn)
    });
    let hidden_from = |scene: &Scene, player| {
        let registry = scene.ctx.registry.borrow();
        let data = scene.ctx.data_registry.borrow();
        let hidden = scene.system.hidden_items(&registry, &data).from(player);
        weapons.map(|weapon| hidden.contains(&weapon))
    };
    assert_eq!(hidden_from(&scene, RUNNER), [false, true]);
    assert_eq!(hidden_from(&scene, NAMELESS), [true, false]);
    assert_eq!(hidden_from(&scene, Taker::Seat(Seat(0))), [true, true]);

    forget(&mut scene, RUNNER);
    forget(&mut scene, NAMELESS);
    assert_eq!(
        weapons.map(|weapon| scene.removed(weapon)),
        [false, true],
        "the nameless player's goes with their seat"
    );
    assert_eq!(scene.system.dropped_weapons().count(), 1);

    // The character plays another pawn in another seat now.
    scene.ctx.registry.borrow_mut().despawn(runner).unwrap();
    scene.pawns.clear();
    let back = scene.add_player(Vec3::new(0.0, 1.3, 0.0), 3);
    let mut registry = scene.ctx.registry.borrow_mut();
    registry.bind_pawn_seat(back, Seat(5));
    registry.set_pawn_character(back, Some([7; 16]));
    drop(registry);
    scene.tick(&[]);
    assert_eq!(scene.use_prompt(back), Some(weapons[0]));
}
