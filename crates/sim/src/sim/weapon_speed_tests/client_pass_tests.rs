// The connected client's equip pass composes with the switch speed it is
// handed, never with a speed its own registry holds.
// See: context/lib/entity_model.md §5 · context/lib/networking.md §Combat authority

use super::action_timing_tests::{Host, weapon};
use super::*;
use crate::weapon::FireButtonState;

/// A client whose own descriptor binds literal speeds of 4, as a spawn does
/// with no host to ask.
fn client() -> Host {
    Host::with(
        speeds(Some(lit(4.0)), Some(lit(4.0))),
        &[
            weapon("rifle", [200, 300, 100], "perShell"),
            weapon("shotgun", [200, 300, 100], "perShell"),
        ],
        Vec::new(),
    )
}

fn equip_pass(client: &Host, select: Option<usize>, speed: f32) -> Option<AcceptedSwitch> {
    simulate_client_wieldable_tick(
        client.ctx.registry.clone(),
        &CollisionWorld::new(),
        &HitZoneStore::new(),
        Some(client.pawn),
        false,
        select,
        FireButtonState {
            pressed: false,
            active: false,
        },
        false,
        0.0,
        DT,
        speed,
    )
    .0
}

#[test]
fn a_client_switch_composes_with_the_speed_it_is_handed() {
    for (speed, lower_ms, raise_ms) in [(1.0, 200, 300), (2.0, 100, 150), (0.5, 400, 600)] {
        let client = client();
        assert_eq!(read(&client.ctx, client.pawn), (4.0, 4.0));
        let accepted = equip_pass(&client, Some(1), speed).unwrap();
        assert_eq!(accepted.durations, EquipDurations { lower_ms, raise_ms });
    }
}

#[test]
fn a_client_shell_restarts_at_its_authored_time_between_host_samples() {
    let client = client();
    let held = {
        let mut registry = client.ctx.registry.borrow_mut();
        let inventory = registry.get_component::<Inventory>(client.pawn).unwrap();
        let held = inventory.wieldables[inventory.active_slot].unwrap();
        let mut weapon = registry
            .get_component::<WeaponComponent>(held)
            .unwrap()
            .clone();
        weapon.magazine = 0;
        weapon.state = WieldableState::ShellLoading;
        weapon.state_remaining_ms = 5;
        weapon.state_total_ms = 25;
        registry.set_component(held, weapon).unwrap();
        held
    };
    equip_pass(&client, None, 2.0);
    let registry = client.ctx.registry.borrow();
    let weapon = registry.get_component::<WeaponComponent>(held).unwrap();
    assert_eq!(weapon.state, WieldableState::ShellLoading);
    assert_eq!(weapon.state_total_ms, 100);
}
