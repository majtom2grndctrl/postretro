//! The numbers a mod's impact policies wrote on the host's player and on their
//! weapons go on through a swap, and nothing that reads them sees them gone.
//! They start over behind a loading screen, and for a player who was dead or down.
//! See: context/lib/entity_model.md §7e (What a swap keeps)

use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::weapon_speed::reload_speed;
use postretro_entities::{EntityId, EntityStateComponent, SlotValue};
use postretro_foundation::defense::{DefenseVocabulary, HandleRef};
use postretro_foundation::{
    AuthoredHandle, DefenseLayerEntry, FACTION_STATE_FIELD, ImpactEventDescriptor, NumberOrIr,
    WeaponSpeedDescriptor,
};
use postretro_scripting_core::data_descriptors::{
    CrossingCondition, CrossingDescriptor, PlayerEventDescriptor, PlayerEventEdge,
    PlayerEventTrigger,
};
use postretro_scripting_core::defense_vocabulary::commit_defense_vocabulary;
use postretro_sim::health::reactions::{ApplyDamageArgs, dispatch};
use serde_json::{Value, json};

use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_keep_fixtures::*;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_test_fixtures::*;
use super::*;

const SHIELD: &str = "player.defense.shield";
const CAPACITY: &str = "player.defense.shield.capacity";

/// `base` and what a mod wrote on the reader as `field`.
fn over(base: f32, field: &str) -> Value {
    json!({ "op": "add",
        "a": { "op": "const", "value": base },
        "b": { "op": "input", "name": format!("@state.{field}") } })
}

fn ir(node: Value) -> NumberOrIr {
    NumberOrIr::Ir(serde_json::from_value(node).unwrap())
}

/// A player whose shield holds 100 and their `plating`, and who reloads at 1 and
/// their `haste`, both of which the mod writes. A shield above 150 is `thick`.
fn plated(player: Player, plating: f32) -> Hold {
    let above = json!({ "op": "gt",
        "a": { "op": "input", "name": CAPACITY },
        "b": { "op": "const", "value": 150.0 } });
    let thick = ModSet {
        reactions: ["crossed thick", "became thick"].map(note).into(),
        crossings: vec![CrossingDescriptor {
            slot: Some(CAPACITY.to_string()),
            condition: CrossingCondition::Above { threshold: 0.75 },
            max: 200.0,
            edge: None,
            fire: vec!["crossed thick".to_string()],
        }],
        player_events: vec![PlayerEventDescriptor {
            trigger: PlayerEventTrigger::Edge {
                edge: PlayerEventEdge::Becomes,
                condition: serde_json::from_value(above).unwrap(),
            },
            fire: vec!["became thick".to_string()],
            levels: Vec::new(),
            authored_index: 0,
        }],
    };
    let mut hold = Hold::in_source(thick, |app| {
        arm(app);
        up_or_down(app);
        let ctx = script_ctx(app);
        let shield = HandleRef::DefenseLayer {
            name: "shield".to_string(),
        };
        let vocabulary = DefenseVocabulary {
            layers: vec!["shield".to_string()],
            ..Default::default()
        };
        commit_defense_vocabulary(&ctx, vocabulary);
        let mut data = ctx.data_registry.borrow_mut();
        for class in data
            .entities
            .iter_mut()
            .filter(|class| class.movement.is_some())
        {
            class.health.as_mut().unwrap().layers = vec![DefenseLayerEntry {
                layer: AuthoredHandle::from_handle(&shield),
                capacity: ir(over(100.0, "plating")),
                recharge_delay_ms: None,
                recharge_rate: None,
                resist: Default::default(),
            }];
            class.weapon_speed = Some(WeaponSpeedDescriptor {
                reload: Some(ir(over(1.0, "haste"))),
                ..Default::default()
            });
        }
    });
    let pawn = local_pawn(&hold.app);
    write(&hold.app, pawn, "plating", plating);
    write(&hold.app, pawn, "haste", 0.5);
    let heard = hold.play(1);
    let expected: &[&str] = if plating > 50.0 {
        &["became thick", "crossed thick"]
    } else {
        &[]
    };
    assert_eq!(sorted(heard), expected);
    set_shield(&hold.app, 180.0f32.min(100.0 + plating));
    hold.play(1);
    player.falls(&hold.app);
    hold
}

fn sorted(mut heard: Vec<String>) -> Vec<String> {
    heard.sort();
    heard
}

fn write(app: &App, on: EntityId, field: &str, value: f32) {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    registry.entity_state_mut(on).unwrap().set(field, value);
}

fn read(app: &App, on: EntityId, field: &str) -> Option<f32> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let state = registry.get_component::<EntityStateComponent>(on);
    state.unwrap().get_opt(field)
}

fn set_shield(app: &App, value: f32) {
    let ctx = script_ctx(app);
    let pawn = local_pawn(app);
    let mut registry = ctx.registry.borrow_mut();
    let layers = registry.get_component::<DefenseLayersComponent>(pawn);
    let mut layers = layers.unwrap().clone();
    layers.layers[0].value = value;
    registry.set_component(pawn, layers).unwrap();
}

/// The shield, what it holds, and the speed of a reload, as the engine has them.
fn plate(app: &App) -> [f32; 3] {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let pawn = local_pawn(app);
    let layers = registry.get_component::<DefenseLayersComponent>(pawn);
    let shield = &layers.unwrap().layers[0];
    [shield.value, shield.capacity, reload_speed(&registry, pawn)]
}

/// The shield and what it holds, as the mod's HUD reads them.
fn shown(app: &App) -> [Option<SlotValue>; 2] {
    [SHIELD, CAPACITY].map(|name| slot(app, name))
}

// ---- What a number sets

#[test]
fn a_shield_and_a_speed_that_read_a_mods_numbers_never_see_them_gone() {
    // Above what the class alone would hold, so an empty read would cut it.
    let mut hold = cross(plated(Player::Alive, 100.0), By::Swap);
    let numbers = |[value, capacity]: [f32; 2]| [value, capacity].map(SlotValue::Number).map(Some);
    let seen = |hold: &Hold| (plate(&hold.app), shown(&hold.app));
    let kept = ([180.0, 200.0, 1.5], numbers([180.0, 200.0]));
    assert_eq!(seen(&hold), kept, "on the swap frame");
    for frame in 0..5 {
        assert_eq!(hold.play(1), [""; 0], "frame {frame}");
        assert_eq!(seen(&hold), kept, "frame {frame}");
    }

    // Below it, where an empty read would show room there is not.
    let mut hold = cross(plated(Player::Alive, -60.0), By::Swap);
    assert_eq!(plate(&hold.app), [40.0, 40.0, 1.5]);
    hold.play(1);
    assert_eq!(plate(&hold.app), [40.0, 40.0, 1.5]);
}

// The frame a swap lands on sees the shield as thick as it was, so what fired for it
// stays quiet; were it thin for a frame, both would fire on the first tick after.
#[test]
fn a_mark_a_mods_number_had_met_is_not_met_again() {
    let mut hold = plated(Player::Alive, 100.0).with_beyond(beyond());
    let mut heard = hold.swap(0);
    heard.extend(hold.finish(1));
    for _ in 0..5 {
        heard.extend(hold.play(1));
    }
    assert_eq!(heard, [""; 0]);
    let thick = Some(SlotValue::Number(200.0));
    assert_eq!(slot(&hold.app, CAPACITY), thick, "and it is met");

    // It is still watched: thin once more and then thick again.
    let pawn = local_pawn(&hold.app);
    write(&hold.app, pawn, "plating", 0.0);
    assert_eq!(hold.play(1), [""; 0]);
    write(&hold.app, pawn, "plating", 100.0);
    assert_eq!(sorted(hold.play(1)), ["became thick", "crossed thick"]);
}

// ---- What crosses, and what does not

/// A number on the pawn, the pawn's faction, and one on the rifle and the blaster.
fn numbers(app: &App) -> [Option<f32>; 4] {
    let pawn = local_pawn(app);
    let hands = inventory(app).wieldables;
    [
        read(app, pawn, "plating"),
        read(app, pawn, FACTION_STATE_FIELD),
        read(app, hands[0].unwrap(), "shots"),
        read(app, hands[1].unwrap(), "shots"),
    ]
}

#[test]
fn a_mods_numbers_cross_with_a_player_on_their_feet_alone() {
    let ready = |player| {
        let hold = plated(player, 100.0);
        let app = &hold.app;
        // The faction is not a mod's to write: the next level's spawn gives it.
        let given = numbers(app)[1].expect("a spawn gives a faction");
        write(app, local_pawn(app), FACTION_STATE_FIELD, given + 5.0);
        let rifle = inventory(app).wieldables[0].unwrap();
        write(app, rifle, "shots", 7.0);
        (hold, given)
    };
    for player in [Player::Alive, Player::Dead, Player::Down] {
        for by in EACH {
            let (hold, given) = ready(player);
            let mut hold = cross(hold, by);
            let log = format!("{player:?} by {by:?}");
            let kept = player == Player::Alive && by == By::Swap;
            let (own, rifles) = (kept.then_some(100.0), kept.then_some(7.0));
            for _ in 0..3 {
                let expected = [own, Some(given), rifles, None];
                assert_eq!(numbers(&hold.app), expected, "{log}");
                let [_, capacity, speed] = plate(&hold.app);
                let expected = if kept { [200.0, 1.5] } else { [100.0, 1.0] };
                assert_eq!([capacity, speed], expected, "{log}");
                hold.play(1);
            }
        }
    }
}

// ---- A policy that counts

/// Each hit adds one to the `hits` of whoever it lands on.
fn counting_hits(hold: &mut Hold) {
    let policy = json!({ "primitive": "setState", "target": "@impact.target",
        "args": { "name": "hits", "value": over(1.0, "hits") } });
    let events = vec![ImpactEventDescriptor {
        id: "count".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: None,
        policy: vec![policy],
    }];
    let scripting = &mut hold.app.session.as_mut().unwrap().scripting;
    scripting
        .impact_policy_runtime
        .replace_global_events(events);
}

/// The player is hit, and the mod counts it.
fn hit(hold: &mut Hold) -> Option<f32> {
    let pawn = local_pawn(&hold.app);
    let args = ApplyDamageArgs {
        amount: 1.0,
        damage_type: None,
    };
    let ctx = script_ctx(&hold.app);
    dispatch(&mut ctx.registry.borrow_mut(), &[pawn], &args).unwrap();
    hold.play(1);
    read(&hold.app, pawn, "hits")
}

#[test]
fn a_policy_goes_on_counting_past_a_swap_alone() {
    for (by, next) in [(By::Swap, 3.0), (By::LoadingScreen, 1.0)] {
        let mut hold = Hold::in_source(ModSet::default(), arm);
        counting_hits(&mut hold);
        assert_eq!([hit(&mut hold), hit(&mut hold)], [Some(1.0), Some(2.0)]);
        let mut hold = cross(hold, by);
        assert_eq!(hit(&mut hold), Some(next), "{by:?}");
    }
}
