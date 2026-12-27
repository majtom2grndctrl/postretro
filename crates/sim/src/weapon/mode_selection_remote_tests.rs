// The host's apply of an owner's selection press: by interned number, on the
// instance it names, its hold counted from the press's client tick.
// See: context/lib/entity_model.md §Components (Attack modes)
use super::*;
use crate::weapon::execution::{ActivationCommand, advance_weapon_activation};
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationToken, AttackModeNumbers, WeaponDescriptor,
};

const DT: f32 = 1.0 / 60.0;

/// semi, burst, auto with a 250 ms switch delay, numbered by a table that
/// interned `burst` first, so numbers and indices differ.
fn rifle() -> WeaponComponent {
    let mut descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0, "range": 100.0, "resolution": "hitscan",
        "primary": {"trigger":"press","recoveryMs":0.0,"steps":[{"kind":"shot"}]},
        "modes": [{"name":"semi"}, {"name":"burst"}, {"name":"auto"}],
        "modeSwitchMs": 250,
    }))
    .unwrap();
    let mut numbers = AttackModeNumbers::default();
    numbers.intern("burst");
    numbers.stamp(&mut descriptor);
    WeaponComponent::from_descriptor_with_canonical(&descriptor.validate().unwrap(), Some("rifle"))
}

fn number(weapon: &WeaponComponent, name: &str) -> u32 {
    weapon
        .attack_modes
        .iter()
        .find(|mode| &*mode.name == name)
        .unwrap()
        .number
}

/// A host-side start of the owner's token stamped `client_tick`, run on host
/// tick `host_tick`: the two clocks differ on purpose.
fn host_start(weapon: &mut WeaponComponent, client_tick: u32, host_tick: u32) -> bool {
    advance_weapon_activation(
        weapon,
        ActivationCommand {
            quick: Default::default(),
            tick: host_tick,
            pawn: 1,
            real_command: true,
            input: ActivationInput {
                initiation: Some(ActivationToken {
                    start_tick: client_tick,
                    lane: ActivationLane::Primary,
                }),
                ..ActivationInput::default()
            },
            controller_starts: false,
            primary: crate::weapon::FireButtonState {
                pressed: true,
                active: true,
            },
            secondary: crate::weapon::FireButtonState {
                pressed: false,
                active: false,
            },
        },
        DT * 1000.0,
        false,
        true,
    )
    .initiated
    .is_some()
}

// The host converges on the owner's resulting mode by its number, never by an
// index or a step; a number the instance no longer lists, or none, changes
// nothing and holds nothing.
#[test]
fn host_applies_the_pressed_mode_by_its_number() {
    let mut weapon = rifle();
    let auto = number(&weapon, "auto");
    assert_eq!(
        apply_remote_attack_mode_press(
            &mut weapon,
            AttackModePress {
                tick: 10,
                mode: auto
            },
            DT
        ),
        Some(2)
    );
    assert_eq!(weapon.applied_mode, Some(2));
    let held = weapon.mode_switch_hold_until;
    assert!(held.is_some());

    for ignored in [0, 99, auto] {
        assert_eq!(
            apply_remote_attack_mode_press(
                &mut weapon,
                AttackModePress {
                    tick: 40,
                    mode: ignored
                },
                DT
            ),
            None,
            "mode {ignored}"
        );
        assert_eq!(weapon.applied_mode, Some(2));
        assert_eq!(weapon.mode_switch_hold_until, held, "mode {ignored}");
    }
    assert_eq!(
        attack_mode_press(&mut weapon, 41),
        Some(AttackModePress {
            tick: 41,
            mode: auto
        })
    );
}

// A press the host applies late, behind a burst, holds the owner's starts to
// the same client tick it held them on the owner: the hold counts from the
// press's client tick and judges each start by its own (research O13).
#[test]
fn late_applied_selection_holds_to_the_press_tick() {
    let mut weapon = rifle();
    let burst = number(&weapon, "burst");
    // Applied on host tick 900, many ticks after its client tick 10 resolved.
    apply_remote_attack_mode_press(
        &mut weapon,
        AttackModePress {
            tick: 10,
            mode: burst,
        },
        DT,
    );
    // 250 ms is fifteen ticks: client tick 24 is still held, 25 is not.
    let mut held = weapon.clone();
    assert!(!host_start(&mut held, 24, 905));
    assert!(host_start(&mut weapon, 25, 905));
}
