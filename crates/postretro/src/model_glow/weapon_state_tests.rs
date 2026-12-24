// Tests: what the weapon-state lookup answers on a machine that simulates and
// on a client, and that charge agrees with the HUD's.
// See: context/lib/networking.md

use postretro_entities::ScriptCtx;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_resource::WeaponCell;
use postretro_foundation::{ActivationInput, ActivationRelease, HealthDescriptor};
use postretro_scripting_core::slot_table::SlotValue;
use postretro_sim::scripting_systems::ui_proxy::PlayerHudStatePublisher;

use super::super::glow_test_fixtures::*;
use super::*;

const REST: WeaponGlowReading = WeaponGlowReading {
    heat: None,
    charge: None,
    cell: None,
};

fn heat(fraction: f32, overheated: bool) -> WeaponGlowReading {
    WeaponGlowReading {
        heat: Some(WeaponHeatReading {
            fraction,
            overheated,
        }),
        ..REST
    }
}

fn sample<T>(slot: usize, value: T) -> Option<SlotSample<T>> {
    Some(SlotSample { slot, value })
}

#[test]
fn a_simulating_machine_answers_for_every_holder() {
    let mut stage = Stage::new(vec![
        heat_weapon("blaster", None),
        cell_weapon("bolter"),
        charge_weapon("lance"),
    ]);
    let (local, remote) = (stage.spawn_pawn(), stage.spawn_pawn());
    let npc = stage.registry.spawn(Default::default());
    let hot = stage.give(local, 0, "blaster");
    stage.set_heat(hot, 25.0, false);
    let drained = stage.give(local, 1, "bolter");
    stage.edit::<WeaponComponent>(drained, |weapon| {
        let WeaponCell { charge, .. } = weapon.cell.as_mut().unwrap();
        *charge = 5.0;
    });
    let latched = stage.give(remote, 0, "blaster");
    stage.set_heat(latched, 50.0, true);
    let blaster = stage.descriptor("blaster");
    let component = stage.ai.carry_weapon(npc, "blaster", &blaster);
    component.heat.as_mut().unwrap().heat = 75.0;
    let lance = stage.descriptor("lance");
    hold_charge(stage.ai.carry_weapon(npc, "lance", &lance), 30);

    let states = WeaponStates::for_simulation(&stage.registry, &stage.ai, None);
    assert_eq!(states.reading(local, "blaster"), heat(0.25, false));
    assert_eq!(
        states.reading(local, "bolter"),
        WeaponGlowReading {
            cell: Some(0.25),
            ..REST
        },
        "carried, not in hand"
    );
    assert_eq!(states.reading(remote, "blaster"), heat(0.5, true));
    assert_eq!(states.reading(npc, "blaster"), heat(0.75, false));
    assert_eq!(
        states.reading(npc, "lance"),
        WeaponGlowReading {
            charge: Some(0.5),
            ..REST
        }
    );
    assert_eq!(states.reading(remote, "bolter"), REST, "not carried");
}

#[test]
fn a_client_answers_for_its_own_pawn_alone() {
    let mut stage = Stage::new(vec![heat_weapon("blaster", None), cell_weapon("bolter")]);
    let (own, other) = (stage.spawn_pawn(), stage.spawn_pawn());
    // The client's own components never carry the host's heat or cell.
    stage.give(own, 0, "blaster");
    stage.give(own, 1, "bolter");
    stage.give(other, 0, "blaster");
    let host = ReplicatedWeaponProjection {
        heat: sample(0, Some(40.0)),
        overheat_at: sample(0, Some(80.0)),
        overheated: sample(0, true),
        cell: sample(1, Some(5.0)),
        cell_capacity: sample(1, Some(20.0)),
        ..Default::default()
    };
    let states = WeaponStates::for_client(&stage.registry, host, None);
    assert_eq!(states.reading(own, "blaster"), heat(0.5, true));
    assert_eq!(
        states.reading(own, "bolter"),
        WeaponGlowReading {
            cell: Some(0.25),
            ..REST
        }
    );
    assert_eq!(states.reading(other, "blaster"), REST);

    // A sample still naming the slot switched away from answers nothing.
    let trailing = ReplicatedWeaponProjection {
        overheat_at: sample(1, Some(80.0)),
        ..host
    };
    let states = WeaponStates::for_client(&stage.registry, trailing, None);
    assert_eq!(states.reading(own, "blaster"), REST);
}

// Validation refuses such a weapon, but a client's own is tuned by the host's
// row, which may drop the resource its glow follows.
#[test]
fn a_glow_that_follows_a_resource_its_weapon_lacks_shows_rest() {
    let mut stage = Stage::unlimited(vec![heat_weapon("blaster", None), cell_weapon("bolter")]);
    let pawn = stage.spawn_pawn();
    let blaster = stage.give(pawn, 0, "blaster");
    let bolter = stage.give(pawn, 1, "bolter");
    let shown = |stage: &mut Stage, slot: usize| {
        stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = slot);
        stage.frame();
        stage.glow.first_person().unwrap().strength()
    };
    stage.set_heat(blaster, 75.0, false);
    stage.edit::<WeaponComponent>(bolter, |weapon| {
        weapon.cell.as_mut().unwrap().charge = 5.0;
    });
    assert_eq!(shown(&mut stage, 0), 0.75);
    assert_eq!(shown(&mut stage, 1), 0.25);

    stage.edit::<WeaponComponent>(blaster, |weapon| weapon.heat = None);
    stage.edit::<WeaponComponent>(bolter, |weapon| weapon.cell = None);
    assert_eq!(shown(&mut stage, 0), 0.0, "cold");
    assert_eq!(shown(&mut stage, 1), 1.0, "full");
}

// Regression risk: two readers of one held charge. Every way the HUD's clears,
// the glow's clears with it.
#[test]
fn charge_agrees_with_the_hud_and_clears_with_it() {
    for transition in ["held", "switch", "death", "suppressed", "early release"] {
        for client in [false, true] {
            let mut stage = Stage::new(vec![charge_weapon("lance")]);
            let pawn = stage.spawn_pawn();
            let weapon = stage.give(pawn, 0, "lance");
            stage
                .registry
                .set_component(
                    pawn,
                    HealthComponent::from_descriptor(&HealthDescriptor {
                        max: 100.0,
                        hitbox: None,
                        zone_multipliers: Default::default(),
                        ..Default::default()
                    }),
                )
                .unwrap();
            stage.edit::<WeaponComponent>(weapon, |weapon| hold_charge(weapon, 30));
            let mut suppressed = None;
            match transition {
                "switch" => stage.edit::<Inventory>(pawn, |inventory| {
                    inventory.switch_target = Some(1);
                }),
                "death" => {
                    stage.edit::<HealthComponent>(pawn, |health| health.current = 0.0);
                }
                "suppressed" => suppressed = Some((weapon, CHARGE)),
                "early release" => stage.edit::<WeaponComponent>(weapon, |weapon| {
                    charge_tick(
                        weapon,
                        31,
                        ActivationInput {
                            release: Some(ActivationRelease {
                                token: CHARGE,
                                release_tick: 6,
                            }),
                            ..Default::default()
                        },
                    );
                }),
                _ => {}
            }

            let ctx = ScriptCtx::new();
            std::mem::swap(&mut *ctx.registry.borrow_mut(), &mut stage.registry);
            let mut hud = PlayerHudStatePublisher::new(ctx.clone());
            hud.set_charge_presentation_suppression(suppressed);
            hud.tick_for_role_and_report_sampled_weapon(client, None);
            let slots = ctx.slot_table.borrow();
            let slot = |name: &str| slots.get(name).unwrap().value.clone();
            let shown = match slot("player.weaponCharging") {
                Some(SlotValue::Boolean(true)) => match slot("player.weaponChargeProgress") {
                    Some(SlotValue::Number(progress)) => Some(progress),
                    other => panic!("{other:?}"),
                },
                _ => None,
            };

            let registry = ctx.registry.borrow();
            let states = if client {
                WeaponStates::for_client(&registry, Default::default(), suppressed)
            } else {
                WeaponStates::for_simulation(&registry, &stage.ai, suppressed)
            };
            let charge = states.reading(pawn, "lance").charge;
            assert_eq!(charge, shown, "{transition}, client {client}");
            assert_eq!(charge.is_some(), transition == "held", "{transition}");
        }
    }
}
