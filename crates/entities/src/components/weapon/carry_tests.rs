// What a weapon carried into the next level goes on with, and what it does not.

use postretro_foundation::{
    ActivationCursor, ActivationLane, ActivationPhase, ActivationToken, ShotId,
};

use super::*;

fn weapon() -> WeaponComponent {
    let mut weapon = WeaponComponent::from_descriptor(&postretro_foundation::fists_weapon());
    weapon.activation_clock = 41;
    weapon.cooldown_remaining_ms = 250.0;
    weapon
}

fn swinging(pawn: EntityId) -> WieldableState {
    WieldableState::Executing(ActivationCursor {
        token: ActivationToken {
            start_tick: 40,
            lane: ActivationLane::Primary,
        },
        pawn: pawn.to_raw(),
        accepted_tick: 40,
        last_real_tick: 41,
        last_advanced_tick: Some(41),
        phase: ActivationPhase::Swinging,
        step: 1,
        ordinal: 1,
        due_tick: 55,
        charge: 0.0,
        mode: None,
        strike: None,
    })
}

#[test]
fn a_swing_runs_on_for_the_new_pawn_and_forgets_the_bodies_it_left() {
    let [old, heir] = [3, 9].map(EntityId::from_raw);
    let mut held = weapon();
    held.state = swinging(old);
    let strike = ShotId::from_parts(old.to_raw(), 40, ActivationLane::Primary, 0);
    held.struck.of(strike).add(EntityId::from_raw(17));

    let carried = held.carried_by(heir, &weapon(), false);

    assert_eq!(carried.state, swinging(heir));
    assert!(carried.struck.bodies().is_empty());
    let same_but = WeaponComponent {
        state: held.state,
        struck: held.struck,
        ..carried
    };
    assert_eq!(same_but, held, "everything else runs on as it was");
}

#[test]
fn a_reload_and_a_raise_run_on_and_a_lower_while_the_switch_does() {
    let heir = EntityId::from_raw(9);
    let mut held = weapon();
    held.state_remaining_ms = 700;
    held.state_total_ms = 900;
    held.state_elapsed_sub_ms = 0.25;
    let fresh = weapon();
    for state in [
        WieldableState::Reloading,
        WieldableState::ShellLoading,
        WieldableState::Raising,
    ] {
        held.state = state;
        assert_eq!(held.carried_by(heir, &fresh, false), held, "{state:?}");
    }
    held.state = WieldableState::Lowering;
    assert_eq!(held.carried_by(heir, &fresh, true), held);
    let up = held.carried_by(heir, &fresh, false);
    assert_eq!(up, fresh, "with no switch to end it, it is up");
}
