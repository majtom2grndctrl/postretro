// Attack-mode capture: a live execution keeps the mode it started in.
// See: context/lib/entity_model.md §Components (Attack modes, Weapon activations)
use super::FireButtonState;
use super::activation_prediction::advance_predicted_weapon_tick;
use super::execution::*;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationRelease, ActivationToken, ResolutionMode,
    WeaponDescriptor,
};
use serde_json::{Value, json};

pub(super) fn action(trigger: &str, recovery: f32, count: usize) -> Value {
    let mut steps = Vec::new();
    for ordinal in 0..count {
        if ordinal > 0 {
            steps.push(json!({"kind":"wait","durationMs":32.0}));
        }
        steps.push(json!({"kind":"shot"}));
    }
    json!({"trigger":trigger,"recoveryMs":recovery,"steps":steps})
}

pub(super) fn modal_weapon(mut descriptor: Value) -> WeaponComponent {
    let base = json!({"damage":10.0,"range":100.0,"resolution":"hitscan","primary":action("press", 100.0, 1)});
    let object = descriptor.as_object_mut().unwrap();
    for (key, value) in base.as_object().unwrap() {
        object.entry(key.clone()).or_insert(value.clone());
    }
    let descriptor: WeaponDescriptor = serde_json::from_value(descriptor).unwrap();
    WeaponComponent::from_descriptor_with_canonical(
        &descriptor.validate().unwrap(),
        Some("attack-mode-test"),
    )
}

/// semi (the weapon's own lanes), then burst: three shots, reach scaled by 2.
fn selector() -> WeaponComponent {
    modal_weapon(json!({
        "modes": [
            {"name":"semi"},
            {"name":"burst","rangeScale":2.0,"primary":action("press", 400.0, 3)},
        ],
    }))
}

pub(super) fn start(tick: u32, lane: ActivationLane) -> ActivationCommand {
    ActivationCommand {
        quick: Default::default(),
        tick,
        pawn: 7,
        real_command: true,
        input: ActivationInput {
            initiation: Some(ActivationToken {
                start_tick: tick,
                lane,
            }),
            ..Default::default()
        },
        controller_starts: false,
        primary: FireButtonState {
            pressed: false,
            active: false,
        },
        secondary: FireButtonState {
            pressed: false,
            active: false,
        },
    }
}

pub(super) fn next(tick: u32) -> ActivationCommand {
    let mut command = start(tick, ActivationLane::Primary);
    command.input = Default::default();
    command
}

/// Ticks one execution to its end, returning each shot's flight range.
fn run_execution(
    weapon: &mut WeaponComponent,
    first_tick: u32,
    mid: impl Fn(&mut WeaponComponent),
) -> Vec<f32> {
    let mut ranges = Vec::new();
    let first = advance_weapon_activation(
        weapon,
        start(first_tick, ActivationLane::Primary),
        16.0,
        false,
        true,
    );
    ranges.extend(first.shot.map(|shot| shot.values.range));
    mid(weapon);
    let mut tick = first_tick + 1;
    while weapon.state.activation_cursor().is_some() {
        let advanced = advance_weapon_activation(weapon, next(tick), 16.0, false, true);
        ranges.extend(advanced.shot.map(|shot| shot.values.range));
        tick += 1;
        assert!(tick < first_tick + 200, "execution never ended");
    }
    ranges
}

#[test]
fn a_fresh_instance_applies_the_default_mode() {
    let weapon = modal_weapon(json!({
        "modes": [{"name":"semi"}, {"name":"burst"}],
        "defaultMode": "burst",
    }));
    assert_eq!(weapon.applied_mode, Some(1));
    assert_eq!(weapon.effective().mode.unwrap().name, "burst");
    assert_eq!(selector().applied_mode, Some(0));
    let modeless = modal_weapon(json!({}));
    assert_eq!(modeless.applied_mode, None);
    assert!(modeless.effective().mode.is_none());
}

#[test]
fn a_start_runs_the_applied_modes_program_and_reach() {
    let mut weapon = selector();
    assert_eq!(run_execution(&mut weapon, 0, |_| {}), vec![100.0]);
    weapon.cooldown_remaining_ms = 0.0;
    assert!(weapon.apply_attack_mode(1));
    assert_eq!(run_execution(&mut weapon, 100, |_| {}), vec![200.0; 3]);
}

#[test]
fn live_execution_keeps_its_captured_mode() {
    let mut weapon = selector();
    weapon.apply_attack_mode(1);
    // A selection after the burst's first shot changes nothing in flight.
    let ranges = run_execution(&mut weapon, 0, |weapon| {
        assert!(weapon.apply_attack_mode(0));
    });
    assert_eq!(ranges, vec![200.0; 3]);
    assert!(weapon.cooldown_remaining_ms > 300.0);
    // The next start fires the newly applied mode.
    weapon.cooldown_remaining_ms = 0.0;
    assert_eq!(run_execution(&mut weapon, 100, |_| {}), vec![100.0]);
}

#[test]
fn predicted_execution_keeps_its_captured_mode() {
    let mut weapon = selector();
    weapon.apply_attack_mode(1);
    let first = advance_predicted_weapon_tick(
        &mut weapon,
        start(0, ActivationLane::Primary),
        false,
        16.0,
        true,
    );
    assert!(first.shot.is_some());
    weapon.apply_attack_mode(0);
    let mut shots = 1;
    for tick in 1..20 {
        if advance_predicted_weapon_tick(&mut weapon, next(tick), false, 16.0, true)
            .shot
            .is_some()
        {
            shots += 1;
        }
    }
    assert_eq!(shots, 3);
}

#[test]
fn charge_released_after_a_selection_fires_the_started_modes_action() {
    let mut charged = action("press", 300.0, 1);
    charged["charge"] = json!({"minMs":0.0,"fullMs":160.0});
    let mut weapon = modal_weapon(json!({
        "modes": [{"name":"plain"}, {"name":"charged","primary":charged}],
        "defaultMode": "charged",
    }));
    let command = start(0, ActivationLane::Primary);
    let token = command.input.initiation.unwrap();
    advance_weapon_activation(&mut weapon, command, 16.0, false, true);
    assert!(matches!(weapon.state, WieldableState::Charging(_)));
    // Selecting an uncharged mode mid-charge neither cancels nor retargets it.
    assert!(weapon.apply_attack_mode(0));
    for tick in 1..20 {
        advance_weapon_activation(&mut weapon, next(tick), 16.0, false, true);
        assert!(matches!(weapon.state, WieldableState::Charging(_)));
    }
    let mut release = next(20);
    release.input.release = Some(ActivationRelease {
        token,
        release_tick: 20,
    });
    let shot = advance_weapon_activation(&mut weapon, release, 16.0, false, true)
        .shot
        .expect("the charged mode's release fires");
    assert_eq!(shot.charge, 1.0);
    assert_eq!(shot.recovery_ms, 300.0);
    assert!(shot.action.charge.is_some());
}

#[test]
fn a_mode_overriding_only_secondary_leaves_primary_on_the_weapons_action() {
    let mut weapon = modal_weapon(json!({
        "secondary": action("press", 200.0, 1),
        "modes": [{"name":"plain"}, {"name":"alt","secondary":action("press", 900.0, 2)}],
        "defaultMode": "alt",
    }));
    let primary = advance_weapon_activation(
        &mut weapon,
        start(0, ActivationLane::Primary),
        16.0,
        false,
        true,
    )
    .shot
    .unwrap();
    assert_eq!(primary.recovery_ms, 100.0);
    weapon.cooldown_remaining_ms = 0.0;
    let secondary = advance_weapon_activation(
        &mut weapon,
        start(10, ActivationLane::Secondary),
        16.0,
        false,
        true,
    )
    .shot
    .unwrap();
    assert_eq!(secondary.recovery_ms, 900.0);
}

#[test]
fn effective_stats_resolve_the_applied_mode() {
    let projectile = json!({
        "speed": 40.0, "radius": 0.1, "lifetimeMs": 1000.0,
        "visual": {"body": {"kind": "sprite", "sprite": "fx/bolt.png", "size": 0.2}},
    });
    let mut weapon = modal_weapon(json!({
        "damageType": {"kind":"damageType","name":"ballistic"},
        "modes": [
            {"name":"semi"},
            {"name":"bolt","rangeScale":0.5,"projectile":projectile,
             "damageType":{"kind":"damageType","name":"shock"},
             "primary":action("hold", 50.0, 1)},
        ],
    }));
    let semi = weapon.effective();
    assert_eq!(
        (
            semi.range,
            semi.resolution,
            semi.projectile.is_none(),
            semi.damage_type
        ),
        (100.0, ResolutionMode::Hitscan, true, Some("ballistic"))
    );
    assert_eq!(semi.primary.recovery_ms, 100.0);
    weapon.apply_attack_mode(1);
    let bolt = weapon.effective();
    assert_eq!(
        (
            bolt.range,
            bolt.resolution,
            bolt.projectile.is_some(),
            bolt.damage_type
        ),
        (50.0, ResolutionMode::Projectile, true, Some("shock"))
    );
    assert_eq!(bolt.primary.recovery_ms, 50.0);
    assert_eq!(bolt.mode.unwrap().index, 1);
}

#[test]
fn hot_replacement_keeps_a_still_listed_mode_and_falls_back_otherwise() {
    let mut weapon = selector();
    weapon.apply_attack_mode(1);
    let reordered: WeaponDescriptor = serde_json::from_value(json!({
        "damage":10.0,"range":100.0,"resolution":"hitscan","primary":action("press", 100.0, 1),
        "modes": [{"name":"auto","primary":action("hold", 90.0, 1)}, {"name":"burst"}, {"name":"semi"}],
    }))
    .unwrap();
    weapon.refresh_from_descriptor(&reordered);
    assert_eq!(weapon.effective().mode.unwrap().name, "burst");
    let without_burst: WeaponDescriptor = serde_json::from_value(json!({
        "damage":10.0,"range":100.0,"resolution":"hitscan","primary":action("press", 100.0, 1),
        "modes": [{"name":"semi"}, {"name":"auto"}], "defaultMode": "auto",
    }))
    .unwrap();
    weapon.refresh_from_descriptor(&without_burst);
    assert_eq!(weapon.effective().mode.unwrap().name, "auto");
    // A replacement that lists no modes drops the applied one, with a warning.
    let modeless: WeaponDescriptor = serde_json::from_value(json!({
        "damage":10.0,"range":100.0,"resolution":"hitscan","primary":action("press", 100.0, 1),
    }))
    .unwrap();
    let capture = postretro_test_log_capture::LogCapture::start();
    weapon.refresh_from_descriptor(&modeless);
    assert_eq!(weapon.applied_mode, None);
    assert!(weapon.effective().mode.is_none());
    capture.assert_logged_once(
        log::Level::Warn,
        "attack mode `auto` is no longer listed; the weapon now lists no modes",
    );
}

#[test]
fn a_modes_route_replaces_the_weapons_secondary_activation() {
    use postretro_foundation::AttackModeRoute;
    let weapon = modal_weapon(json!({
        "secondary": action("press", 200.0, 1),
        "modes": [
            {"name": "plain"},
            {"name": "selector", "secondaryRoute": {"route": "select", "mode": "plain"}},
        ],
    }));
    // The plain mode keeps the weapon's alt-fire shot.
    assert!(action_descriptor(&weapon, Some(0), ActivationLane::Secondary).is_some());
    assert!(action_program(&weapon, Some(0), ActivationLane::Secondary).is_some());
    assert!(weapon.effective_in(Some(0)).secondary_route.is_none());
    // The selector mode routes alt-fire instead: no activation, no program.
    assert!(action_descriptor(&weapon, Some(1), ActivationLane::Secondary).is_none());
    assert!(action_program(&weapon, Some(1), ActivationLane::Secondary).is_none());
    assert_eq!(
        weapon.effective_in(Some(1)).secondary_route,
        Some(&AttackModeRoute::Select {
            mode: "plain".to_string()
        })
    );
}

// L1: a component restored through the registry's attachment boundary keeps
// its applied mode, the serialized table naming it, rebuilds its programs and
// never resumes the execution it was serialized in; its restorer re-stamps the
// interned mode numbers serde skips.
#[test]
fn restored_weapon_never_resumes_execution() {
    use super::mode_selection::{attack_mode_press, listed_attack_mode};
    use postretro_entities::{ComponentValue, EntityRegistry, Transform};
    use postretro_foundation::AttackModeNumbers;

    // Stamped as installed content is, after another weapon's mode interned.
    let mut numbers = AttackModeNumbers::default();
    numbers.intern("charged");
    let mut descriptor: WeaponDescriptor = serde_json::from_value(json!({
        "damage":10.0,"range":100.0,"resolution":"hitscan","primary":action("press", 100.0, 1),
        "modes": [
            {"name":"semi"},
            {"name":"burst","rangeScale":2.0,"primary":action("press", 400.0, 3)},
        ],
    }))
    .unwrap();
    numbers.stamp(&mut descriptor);
    let mut weapon = WeaponComponent::from_descriptor_with_canonical(
        &descriptor.validate().unwrap(),
        Some("attack-mode-test"),
    );
    let burst = numbers.number("burst").unwrap();
    assert_eq!(listed_attack_mode(&weapon, burst), Some(1));
    assert!(weapon.apply_attack_mode(1));
    advance_weapon_activation(
        &mut weapon,
        start(10, ActivationLane::Primary),
        1000.0 / 60.0,
        true,
        true,
    );
    assert!(matches!(weapon.state, WieldableState::Executing(_)));
    let json = serde_json::to_value(ComponentValue::Weapon(weapon)).unwrap();
    let restored: ComponentValue = serde_json::from_value(json).unwrap();
    let mut registry = EntityRegistry::new();
    let id = registry.spawn(Transform::default());
    registry.set_component_value(id, restored).unwrap();

    let weapon = registry.get_component::<WeaponComponent>(id).unwrap();
    assert_eq!(weapon.state, WieldableState::Idle, "no execution resumes");
    assert_eq!(weapon.effective().mode.unwrap().name, "burst");
    assert!(weapon.activation_programs.is_installed());
    let mut weapon = weapon.clone();
    // The restorer re-stamps from the game-wide table: a remote press, the
    // press this weapon sends and `attackMode.is` all match by number again.
    weapon.stamp_attack_mode_numbers(&numbers);
    assert_eq!(
        weapon
            .attack_modes
            .iter()
            .map(|mode| mode.number)
            .collect::<Vec<_>>(),
        [numbers.number("semi").unwrap(), burst]
    );
    assert_eq!(listed_attack_mode(&weapon, burst), Some(1));
    assert_eq!(
        attack_mode_press(&mut weapon, 3).map(|press| press.mode),
        Some(burst)
    );
    weapon.cooldown_remaining_ms = 0.0;
    assert_eq!(
        run_execution(&mut weapon, 100, |_| {}),
        vec![200.0; 3],
        "the next start runs the restored mode"
    );
}

/// The longest program a lane may hold: every shot the ceiling allows, the
/// steps left over spread as waits between them.
fn ceiling_program() -> Value {
    use postretro_foundation::{MAX_ACTIVATION_SHOTS, MAX_ACTIVATION_STEPS};
    let gaps = MAX_ACTIVATION_SHOTS - 1;
    let mut waits = MAX_ACTIVATION_STEPS - MAX_ACTIVATION_SHOTS;
    let mut steps = vec![json!({"kind":"shot"})];
    for gap in 0..gaps {
        let here = waits / (gaps - gap);
        waits -= here;
        steps.extend((0..here).map(|_| json!({"kind":"wait","durationMs":32.0})));
        steps.push(json!({"kind":"shot"}));
    }
    assert_eq!(steps.len(), MAX_ACTIVATION_STEPS);
    json!({"trigger":"press","recoveryMs":100.0,"steps":steps})
}

// B2: the largest list a weapon may carry, every mode named at the name bound
// with both lanes at the activation ceilings, installs, selects each mode by
// index, wraps a saturated cycle count into the list, and runs any mode's
// program to its end in bounded ticks.
#[test]
fn attack_mode_boundary_fixtures() {
    use super::mode_selection::{AttackModeSelectorInput, resolve_attack_mode_selection};
    use postretro_foundation::{MAX_ACTIVATION_SHOTS, MAX_ATTACK_MODES};
    let names: Vec<String> = (0..MAX_ATTACK_MODES)
        .map(|index| format!("{index}{}", "m".repeat(63)))
        .collect();
    assert!(names.iter().all(|name| name.len() == 64));
    let modes: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            json!({
                "name": name,
                "primary": ceiling_program(),
                "secondary": ceiling_program(),
                "rangeScale": 1.0 + index as f32,
            })
        })
        .collect();
    let last = MAX_ATTACK_MODES - 1;
    let mut weapon = modal_weapon(json!({"modes": modes, "defaultMode": names[last]}));
    assert_eq!(weapon.attack_mode_count(), MAX_ATTACK_MODES);
    assert_eq!(weapon.applied_mode, Some(last as u8));

    for index in 0..MAX_ATTACK_MODES {
        let input = AttackModeSelectorInput {
            index: Some(index as u8),
            ..Default::default()
        };
        assert_eq!(
            resolve_attack_mode_selection(&weapon, input, false),
            (index != last).then_some(index as u8),
            "select_attack_mode_{} reaches its mode",
            index + 1
        );
    }
    // The render-rate carry saturates its counts; any count lands in the list.
    let saturated = AttackModeSelectorInput {
        index: None,
        next: u8::MAX,
        previous: u8::MAX - 1,
    };
    let expected = (last + usize::from(u8::MAX) - usize::from(u8::MAX - 1)) % MAX_ATTACK_MODES;
    assert_eq!(
        resolve_attack_mode_selection(&weapon, saturated, false),
        (expected != last).then_some(expected as u8)
    );

    for (first_tick, mode) in [(0, 0usize), (1000, last)] {
        weapon.apply_attack_mode(mode as u8);
        weapon.cooldown_remaining_ms = 0.0;
        let ranges = run_execution(&mut weapon, first_tick, |_| {});
        assert_eq!(
            ranges,
            vec![100.0 * (1.0 + mode as f32); MAX_ACTIVATION_SHOTS],
            "mode {mode} fires every shot of its ceiling program at its reach"
        );
    }
}
