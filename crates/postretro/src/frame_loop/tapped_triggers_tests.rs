// Weapon triggers tapped between fixed ticks, through the input latch and the tick
// loop the frame runs.
// See: context/lib/input.md §2 (Weapon edges)

use std::time::Instant;

use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, Transform};
use postretro_foundation::{ActivationLane, PlayerMovementComponent, WeaponDescriptor};
use serde_json::{Value, json};

use super::{FrameTimes, fixed_ticks};
use crate::App;
use crate::input::{Action, ActionSnapshot, ButtonState};

const TICK: f32 = 1.0 / 60.0;

/// One frame running `ticks`, its buttons as given and every other one up.
pub(crate) fn run_frame(app: &mut App, buttons: &[(Action, ButtonState)], ticks: u32) {
    let frame = ActionSnapshot::with_button_states(buttons);
    let session = app.session.as_mut().unwrap();
    let ctx = session.scripting.script_ctx.clone();
    let snapshots = session
        .gameplay_input_latch
        .snapshot_for_ticks(&frame, ticks);
    let times = FrameTimes {
        now: Instant::now(),
        frame_dt: TICK * ticks as f32,
        tick_dt: TICK,
        ticks,
        alpha: 0.0,
        frame_anim_time: 0.0,
        frame_script_delta: 0.0,
        frame_script_time: 0.0,
        frozen: false,
    };
    let stages = app.cpu_timer.stages();
    fixed_ticks::run(app, &ctx, snapshots.as_ref(), &times, &stages);
}

/// A strike let go of to swing, recovering for 24 ticks, 12 of them its swing.
pub(crate) fn charged_blade() -> Value {
    json!({
        "damage": 5, "range": 2.0, "resolution": "melee",
        "primary": {
            "trigger": "press", "recoveryMs": 390, "charge": { "minMs": 0, "fullMs": 500 },
            "steps": [{
                "kind": "strike", "name": "cut", "arc": 90, "swingMs": 200,
                "window": { "startMs": 50, "endMs": 100 },
            }],
        },
    })
}

/// A single-player `App` whose pawn holds `hand`, with `quick` for quick melee.
pub(super) fn armed(hand: Value, quick: Option<Value>) -> (App, EntityId, Option<EntityId>) {
    let level = crate::runtime_teleporters::app_tests::level(Vec::new());
    let mut app = crate::startup::lifecycle::tests::test_app();
    app.collision_world = crate::collision::CollisionWorld::from_level(&level).unwrap();
    let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
    ctx.gravity.set(0.0);
    let mut registry = ctx.registry.borrow_mut();
    let mut carry = |authored: Value| {
        let weapon: WeaponDescriptor = serde_json::from_value(authored).unwrap();
        let component = WeaponComponent::from_descriptor(&weapon.validate().unwrap());
        let weapon = registry.spawn(Transform::default());
        registry.set_component(weapon, component).unwrap();
        weapon
    };
    let mut inventory = Inventory::default();
    let hand = carry(hand);
    inventory.wieldables[0] = Some(hand);
    inventory.own_quick_melee = quick.map(&mut carry);
    let quick = inventory.quick_melee();
    let pawn = registry.spawn(Transform::default());
    let body =
        PlayerMovementComponent::from_descriptor(&crate::mod_digest::tests::movement_descriptor());
    registry.set_component(pawn, body).unwrap();
    let health = serde_json::from_value(json!({ "max": 100.0 })).unwrap();
    let health = HealthComponent::from_descriptor(&health);
    registry.set_component(pawn, health).unwrap();
    registry.set_component(pawn, inventory).unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();
    drop(registry);
    (app, hand, quick)
}

fn weapon(app: &App, weapon: EntityId) -> WeaponComponent {
    let registry = &app.session.as_ref().unwrap().scripting.script_ctx.registry;
    let registry = registry.borrow();
    registry
        .get_component::<WeaponComponent>(weapon)
        .unwrap()
        .clone()
}

const DOWN: ButtonState = ButtonState::Pressed;
const LET_GO: ButtonState = ButtonState::Released;

/// Tap `trigger` on a frame with no tick, let go of on the next, which runs `ticks`.
pub(crate) fn tap(app: &mut App, trigger: Action, ticks: u32) {
    run_frame(app, &[(trigger, DOWN)], 0);
    run_frame(app, &[(trigger, LET_GO)], ticks);
}

// Regression: a kept press began on the frame's second tick, which still read the
// trigger as down, and the charge held on with nothing to let go of it.
#[test]
fn tapped_charge_kept_to_a_frames_second_tick_is_let_go_of() {
    for (trigger, quick) in [(Action::Shoot, false), (Action::QuickMelee, true)] {
        let mut began_on_the_second = 0;
        for wait in 17..26 {
            let (mut app, hand, knife) = armed(charged_blade(), Some(charged_blade()));
            let swung = if quick { knife.unwrap() } else { hand };
            tap(&mut app, trigger, 1);
            for _ in 1..wait {
                run_frame(&mut app, &[], 1);
            }
            let first = weapon(&app, swung).finished_strike;
            assert!(first.is_some(), "fixture: the first tap swings");
            tap(&mut app, trigger, 2);
            let live = weapon(&app, swung).state.activation_cursor();
            if live.is_some_and(|cursor| cursor.token.start_tick == wait + 1) {
                began_on_the_second += 1;
            }
            for _ in 0..40 {
                run_frame(&mut app, &[], 1);
            }
            let after = weapon(&app, swung);
            assert!(after.state.activation_cursor().is_none(), "after {wait}");
            assert_ne!(after.finished_strike, first, "after {wait}");
            assert!(after.finished_strike.is_some(), "after {wait}");
        }
        assert_eq!(began_on_the_second, 1, "fixture: one wait ends there");
    }
}

// Regression: a pad lost right after a quick tap took over the hand's charge cancelled
// that dead charge, and the quick one held on.
#[test]
fn input_lost_after_a_quick_tap_took_over_a_charge_cancels_the_quick_charge() {
    let (mut app, hand, knife) = armed(charged_blade(), Some(charged_blade()));
    run_frame(&mut app, &[(Action::Shoot, DOWN)], 1);
    run_frame(&mut app, &[(Action::Shoot, ButtonState::Held)], 3);
    assert!(weapon(&app, hand).state.activation_cursor().is_some());
    let held = (Action::Shoot, ButtonState::Held);
    run_frame(&mut app, &[held, (Action::QuickMelee, DOWN)], 1);
    let knife = knife.unwrap();
    let live = weapon(&app, knife).state.activation_cursor().unwrap().token;
    assert_eq!(live.lane, ActivationLane::Quick);

    let session = app.session.as_mut().unwrap();
    app.client_weapon.suspend(
        &session.scripting.script_ctx.registry.borrow(),
        &mut session.gameplay_input_latch.activation,
    );
    run_frame(&mut app, &[], 1);
    for weapon_of in [hand, knife] {
        let cursor = weapon(&app, weapon_of).state.activation_cursor();
        assert_eq!(cursor, None);
    }
}

// Regression: the release of a trigger tapped beside quick melee was lost, and with no
// quick weapon to start, its charge held on.
#[test]
fn shoot_tapped_beside_quick_melee_lets_go_of_its_own_charge() {
    for quick in [None, Some(charged_blade())] {
        let (mut app, hand, knife) = armed(charged_blade(), quick);
        let both = |state| [(Action::Shoot, state), (Action::QuickMelee, state)];
        run_frame(&mut app, &both(DOWN), 0);
        run_frame(&mut app, &both(LET_GO), 1);
        for _ in 0..30 {
            run_frame(&mut app, &[], 1);
        }
        let swung = weapon(&app, knife.unwrap_or(hand));
        assert!(swung.finished_strike.is_some());
        for weapon_of in [Some(hand), knife].into_iter().flatten() {
            assert!(weapon(&app, weapon_of).state.activation_cursor().is_none());
        }
    }
}
