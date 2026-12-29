// What a runspec's commands make of the player's weapons over whole headless
// ticks: which one is in hand, what each press starts, and where a shot starts.
// See: context/lib/testing_guide.md · context/lib/entity_model.md §7b

use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_entities::{EntityId, EntityRegistry, ScriptCtx, Transform};
use postretro_foundation::{HitboxDescriptor, WeaponDescriptor};
use postretro_sim::weapon::muzzle_world_origin;
use serde_json::json;

use super::player_test_fixtures::{
    commands, give, gun, launcher, player_facing, rocket, run_ticks, script_ctx,
};
use super::tick_loop::TICK_DT;
use crate::App;
use crate::camera::Camera;
use crate::viewmodel::test_support::placement;

/// How long each weapon takes. The tick of the press counts toward the lower,
/// and the tick of the swap does not count toward the raise.
const LOWER_TICKS: u32 = 6;
const RAISE_TICKS: u32 = 9;

/// The slot in hand, counted from 1, and what its weapon is doing.
type InHand = (usize, WieldableState);

fn in_hand(registry: &EntityRegistry, pawn: EntityId) -> InHand {
    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    let weapon = inventory.active_wieldable().expect("a weapon in hand");
    let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
    (inventory.active_slot + 1, weapon.state)
}

/// A player with the first slot in hand and `others` filled beside it.
fn armed(others: &[usize]) -> (App, EntityId) {
    let (app, pawn) = player_facing(0.0);
    for slot in std::iter::once(1).chain(others.iter().copied()) {
        pick_up(&script_ctx(&app), pawn, slot);
    }
    (app, pawn)
}

/// Fills `slot`, counted from 1.
fn pick_up(ctx: &ScriptCtx, pawn: EntityId, slot: usize) {
    let ticks_ms = |ticks: u32| (ticks as f32 * TICK_DT * 1000.0) as u32;
    let weapon = gun(|weapon| {
        weapon.lower_ms = ticks_ms(LOWER_TICKS);
        weapon.raise_ms = ticks_ms(RAISE_TICKS);
    });
    give(&mut ctx.registry.borrow_mut(), pawn, slot - 1, &weapon);
}

/// What is in hand after each tick.
fn hands(app: &mut App, pawn: EntityId, entries: serde_json::Value, ticks: u32) -> Vec<InHand> {
    let mut hands = Vec::new();
    run_ticks(app, &commands(entries), ticks, |_, _, ctx| {
        hands.push(in_hand(&ctx.registry.borrow(), pawn));
    });
    hands
}

/// A switch to the fifth slot that starts on tick `on`, at play's own pace.
fn assert_switches_to_the_fifth(hands: &[InHand], on: u32) {
    for (tick, &hand) in (0_u32..).zip(hands) {
        let expected = match tick.checked_sub(on) {
            None => (1, WieldableState::Idle),
            Some(since) if since < LOWER_TICKS - 1 => (1, WieldableState::Lowering),
            Some(since) if since < LOWER_TICKS - 1 + RAISE_TICKS => (5, WieldableState::Raising),
            Some(_) => (5, WieldableState::Idle),
        };
        assert_eq!(hand, expected, "tick {tick}");
    }
}

#[test]
fn select_slot_puts_the_slots_weapon_in_hand_after_the_lower_and_raise() {
    let (mut app, pawn) = armed(&[2, 5]);
    let entries = json!([{ "tick": 3, "select_slot": 5 }]);
    assert_switches_to_the_fifth(&hands(&mut app, pawn, entries, 30), 3);
}

#[test]
fn select_slot_of_an_empty_slot_or_the_one_in_hand_changes_nothing() {
    for slot in [4, 1, 10] {
        let (mut app, pawn) = armed(&[2, 5]);
        let entries = json!([{ "tick": 3, "select_slot": slot }]);
        for (tick, hand) in hands(&mut app, pawn, entries, 30).into_iter().enumerate() {
            assert_eq!(hand, (1, WieldableState::Idle), "slot {slot}, tick {tick}");
        }
    }
}

#[test]
fn select_slot_held_past_a_pickup_does_not_take_it_up() {
    let (mut app, pawn) = armed(&[2]);
    let entries = json!([{ "tick": 3, "select_slot": 5, "movement": { "wish_dir": [0, 1] } }]);
    run_ticks(&mut app, &commands(entries), 40, |tick, _, ctx| {
        let hand = in_hand(&ctx.registry.borrow(), pawn);
        assert_eq!(hand, (1, WieldableState::Idle), "tick {tick}");
        if tick == 10 {
            pick_up(ctx, pawn, 5);
        }
    });
    let ctx = script_ctx(&app);
    let registry = ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    assert!(inventory.wieldables[4].is_some(), "the pickup is carried");
}

/// A mod whose number key only moves the selection.
const MOVE_ONLY_MOD: &str = r#"
return defineMod({
  name = "Move only", id = "move-only", version = "1",
  switching = { commitOnDirectSelect = false, cycleCommitDwellMs = 0, blockDuringReload = false },
})
"#;

#[test]
fn select_slot_switches_where_a_number_key_only_moves_the_selection() {
    let (mut app, pawn) = armed(&[2, 5]);
    let mod_root = tempfile::tempdir().expect("temporary directory");
    std::fs::write(mod_root.path().join("start-script.luau"), MOVE_ONLY_MOD).unwrap();
    let runtime = &mut app.session.as_mut().unwrap().scripting.script_runtime;
    runtime
        .run_mod_init(mod_root.path())
        .expect("the mod loads");
    let switching = runtime.mod_manifest().expect("a manifest").switching;
    assert!(!switching.commit_on_direct_select);
    let entries = json!([{ "tick": 3, "select_slot": 5 }]);
    assert_switches_to_the_fifth(&hands(&mut app, pawn, entries, 30), 3);
}

/// Fills the player's hand with `weapon` and stands someone 1 m ahead of them.
fn with_target_ahead(weapon: serde_json::Value) -> (App, EntityId, EntityId) {
    let (app, pawn) = player_facing(0.0);
    let ctx = script_ctx(&app);
    let weapon: WeaponDescriptor = serde_json::from_value(weapon).expect("a weapon");
    give(&mut ctx.registry.borrow_mut(), pawn, 0, &weapon);
    let eye = crate::pawn_eye_position(&ctx.registry.borrow(), pawn, Vec3::ZERO).expect("an eye");
    let target = spawn_target(&app, eye - Vec3::Z);
    (app, pawn, target)
}

/// A strike for 1 that lands as it starts and leaves the weapon free 6 ticks on.
fn tap() -> serde_json::Value {
    json!({
        "damage": 1, "range": 2, "resolution": "melee",
        "primary": {
            "trigger": "hold", "recoveryMs": 100,
            "steps": [{ "kind": "strike", "name": "tap", "arc": 90 }],
        },
    })
}

/// The ticks on which `target` loses health.
fn hurt_on(app: &mut App, target: EntityId, entries: serde_json::Value, ticks: u32) -> Vec<u32> {
    let mut before = 10.0;
    let mut hurt = Vec::new();
    run_ticks(app, &commands(entries), ticks, |tick, _, ctx| {
        let registry = ctx.registry.borrow();
        let health = registry
            .get_component::<HealthComponent>(target)
            .unwrap()
            .current;
        if health < std::mem::replace(&mut before, health) {
            hurt.push(tick);
        }
    });
    hurt
}

#[test]
fn quick_melee_is_held_through_its_entry_and_works_the_quick_weapon() {
    let (mut app, pawn, target) = with_target_ahead(tap());
    {
        let ctx = script_ctx(&app);
        let mut registry = ctx.registry.borrow_mut();
        let mut inventory = registry.get_component::<Inventory>(pawn).cloned().unwrap();
        // The hand is left empty: only the quick weapon can hurt anyone.
        inventory.own_quick_melee = inventory.wieldables[0].take();
        registry.set_component(pawn, inventory).unwrap();
    }
    let entries = json!([
        { "tick": 3, "quick_melee": true }, { "tick": 16 },
        { "tick": 40, "quick_melee": true }, { "tick": 41 },
    ]);
    assert_eq!(hurt_on(&mut app, target, entries, 60), [3, 9, 15, 40]);
}

// Regression: a charge drew back and never came down, since no command let go of it.
#[test]
fn letting_go_of_a_trigger_lets_its_charge_go() {
    for (lane, trigger) in [("primary", "fire"), ("secondary", "alt_fire")] {
        let mut weapon = tap();
        let mut held = weapon["primary"].clone();
        held["trigger"] = json!("press");
        held["charge"] = json!({ "minMs": 0, "fullMs": 200 });
        weapon[lane] = held;
        let (mut app, _, target) = with_target_ahead(weapon);
        let entries = json!([{ "tick": 3, trigger: true }, { "tick": 30 }]);
        assert_eq!(hurt_on(&mut app, target, entries, 60), [30], "{trigger}");
    }
}

#[test]
fn alt_fire_is_held_through_its_entry_and_works_the_secondary_action() {
    let mut weapon = tap();
    weapon["secondary"] = weapon["primary"].take();
    weapon["primary"] = json!({
        "trigger": "press", "recoveryMs": 100,
        "steps": [{ "kind": "strike", "name": "still", "arc": 90, "damage": 0 }],
    });
    let (mut app, _, target) = with_target_ahead(weapon);
    let entries = json!([{ "tick": 3, "alt_fire": true }, { "tick": 16 }]);
    assert_eq!(hurt_on(&mut app, target, entries, 40), [3, 9, 15]);
}

#[test]
fn an_alt_fire_route_changes_the_mode_once_a_press() {
    let mut weapon = tap();
    weapon["modes"] = json!([{ "name": "high" }, { "name": "low" }]);
    weapon["secondaryRoute"] = json!({ "route": "cycle" });
    let (mut app, pawn, _) = with_target_ahead(weapon);
    let entries = json!([
        { "tick": 3, "alt_fire": true },
        { "tick": 12 },
        { "tick": 20, "alt_fire": true },
    ]);
    run_ticks(&mut app, &commands(entries), 30, |tick, _, ctx| {
        let registry = ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        let weapon = inventory.active_wieldable().expect("a weapon in hand");
        let mode = registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .applied_mode;
        let low = (3..20).contains(&tick);
        assert_eq!(mode, Some(u8::from(low)), "tick {tick}");
    });
}

/// The tick the player fires on, at a run and strafing across the aim.
const FIRED_ON: u32 = 20;
const YAW_DEG: f32 = -70.0;
const PITCH_DEG: f32 = 12.0;

/// Runs a player who holds `weapon` and fires it once on [`FIRED_ON`].
fn run_and_fire(
    app: &mut App,
    pawn: EntityId,
    weapon: &WeaponDescriptor,
    ticks: u32,
    mut ended: impl FnMut(u32, &EntityRegistry),
) {
    let ctx = script_ctx(app);
    give(&mut ctx.registry.borrow_mut(), pawn, 0, weapon);
    let run = json!({ "wish_dir": [1, 0.5], "running": true });
    let entries = json!([
        { "tick": 0, "movement": run, "aim": { "yaw_deg": YAW_DEG, "pitch_deg": PITCH_DEG } },
        { "tick": FIRED_ON, "movement": run, "fire": true },
        { "tick": FIRED_ON + 1, "movement": run },
    ]);
    run_ticks(app, &commands(entries), ticks, |tick, _, ctx| {
        ended(tick, &ctx.registry.borrow());
    });
}

/// The running player's eye after the tick before they fire and after the tick
/// they fire on, and the way they aim.
fn eyes_and_aim() -> ([Vec3; 2], Vec3) {
    let (mut app, pawn) = player_facing(0.0);
    let mut eyes = Vec::new();
    run_and_fire(&mut app, pawn, &gun(|_| {}), FIRED_ON + 1, |_, registry| {
        eyes.push(crate::pawn_eye_position(registry, pawn, Vec3::ZERO).expect("an eye"));
    });
    let eyes = [eyes[FIRED_ON as usize - 1], eyes[FIRED_ON as usize]];
    let camera = Camera::new(eyes[1], YAW_DEG.to_radians(), PITCH_DEG.to_radians());
    let (_, aim) = camera.aim_ray();
    let step = eyes[1] - eyes[0];
    let across = (step - aim * step.dot(aim)).length();
    assert!(across > 4.0 * TARGET, "one tick clears a target: {across}");
    (eyes, aim)
}

/// Half a target's side: small enough that only a ray through its middle hits.
const TARGET: f32 = 0.03;

fn spawn_target(app: &App, at: Vec3) -> EntityId {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let target = registry.spawn(Transform {
        position: at,
        ..Transform::default()
    });
    let health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 10.0,
        hitbox: Some(HitboxDescriptor {
            half_extents: [TARGET; 3],
            offset: None,
        }),
        ..Default::default()
    });
    registry.set_component(target, health).unwrap();
    target
}

fn is_hurt(registry: &EntityRegistry, target: EntityId) -> bool {
    let health = registry.get_component::<HealthComponent>(target).unwrap();
    health.current < health.max
}

// The ray starts at the eye the tick's own movement left, so a target just in
// front of that eye is hit as one far along its aim is, and one behind it or on
// the last tick's aim is not.
#[test]
fn scripted_shot_leaves_the_eye() {
    let ([before, eye], aim) = eyes_and_aim();
    for (from, distance, hit) in [
        (eye, 0.1, true),
        (eye, 8.0, true),
        (eye, -0.1, false),
        (before, 8.0, false),
    ] {
        let (mut app, pawn) = player_facing(0.0);
        let target = spawn_target(&app, from + aim * distance);
        let mut hurt = None;
        run_and_fire(
            &mut app,
            pawn,
            &gun(|_| {}),
            FIRED_ON + 5,
            |tick, registry| {
                if is_hurt(registry, target) {
                    hurt.get_or_insert(tick);
                }
            },
        );
        assert_eq!(hurt, hit.then_some(FIRED_ON), "{distance} m from {from}");
    }
}

#[test]
fn scripted_rocket_leaves_the_muzzle() {
    const MUZZLE: [f32; 3] = [0.0, 0.1, -0.5];
    let ([_, eye], aim) = eyes_and_aim();
    let placement = placement(0.3, -0.25, 0.4, 0.0);
    let weapon = launcher(|weapon| weapon.muzzle_offset = Some(MUZZLE));
    let (mut app, pawn) = player_facing(0.0);
    let ctx = script_ctx(&app);
    ctx.data_registry.borrow_mut().default_weapon_placement = Some(placement.clone());
    let met = eye + aim * 4.0;
    let target = spawn_target(&app, met);
    let mut launched = None;
    let mut hurt = false;
    run_and_fire(&mut app, pawn, &weapon, FIRED_ON + 60, |_, registry| {
        if launched.is_none() {
            launched = rocket(registry);
        }
        hurt |= is_hurt(registry, target);
    });

    let muzzle = muzzle_world_origin(eye, aim, &placement, Vec3::from_array(MUZZLE));
    let (at, heading) = launched.expect("a rocket flies");
    assert!((at - muzzle).length() < 1.0e-4, "{at} left {muzzle}");
    assert!((muzzle - eye).cross(aim).length() > 0.2, "off the aim");
    assert!(
        heading.dot((met - muzzle).normalize()) > 0.9999,
        "{heading}"
    );
    assert!(hurt, "it meets the aim");
}
