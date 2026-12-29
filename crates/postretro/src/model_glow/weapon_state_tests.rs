// Tests: what the weapon-state lookup answers on a machine that simulates and
// on a client, and that charge agrees with the HUD's.
// See: context/lib/networking.md

use postretro_entities::ScriptCtx;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_resource::WeaponCell;
use postretro_foundation::{ActivationInput, ActivationRelease, HealthDescriptor};
use postretro_render_cpu::model_glow::WeaponGlowReading;
use postretro_scripting_core::slot_table::SlotValue;
use postretro_sim::scripting_systems::ui_proxy::PlayerHudStatePublisher;

use super::super::glow_test_fixtures::*;
use super::super::known_readings::KnownReadings;
use super::super::weapon_glows::NameId;
use super::*;

const UNANSWERED: WeaponAnswer = WeaponAnswer {
    heat: None,
    charge: None,
    cell: None,
};

/// Answered, by a weapon that runs neither heat nor a cell.
const NEITHER: WeaponAnswer = WeaponAnswer {
    heat: Some(None),
    charge: None,
    cell: Some(None),
};

fn heat(fraction: f32, overheated: bool) -> WeaponAnswer {
    WeaponAnswer {
        heat: Some(Some(WeaponHeatReading {
            fraction,
            overheated,
        })),
        ..NEITHER
    }
}

fn cell(fraction: f32) -> WeaponAnswer {
    WeaponAnswer {
        cell: Some(Some(fraction)),
        ..NEITHER
    }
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

    let states = WeaponStates::for_simulation(&stage.registry, stage.ai.weapons(), None);
    assert_eq!(states.answer(local, "blaster"), heat(0.25, false));
    assert_eq!(
        states.answer(local, "bolter"),
        cell(0.25),
        "carried, not in hand"
    );
    assert_eq!(states.answer(remote, "blaster"), heat(0.5, true));
    assert_eq!(states.answer(npc, "blaster"), heat(0.75, false));
    assert_eq!(
        states.answer(npc, "lance"),
        WeaponAnswer {
            charge: Some(0.5),
            ..NEITHER
        }
    );
    assert_eq!(states.answer(remote, "bolter"), UNANSWERED, "not carried");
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
    let blaster = states.answer(own, "blaster");
    assert_eq!(blaster.heat, heat(0.5, true).heat);
    assert_eq!(blaster.cell, None, "the cell samples name another slot");
    assert_eq!(states.answer(own, "bolter").cell, cell(0.25).cell);
    assert_eq!(states.answer(other, "blaster"), UNANSWERED);

    // A sample still naming the slot switched away from answers nothing, the
    // latch's included.
    for trailing in [
        ReplicatedWeaponProjection {
            overheat_at: sample(1, Some(80.0)),
            ..host
        },
        ReplicatedWeaponProjection {
            overheated: sample(1, false),
            ..host
        },
    ] {
        let states = WeaponStates::for_client(&stage.registry, trailing, None);
        assert_eq!(states.answer(own, "blaster").heat, None);
    }

    // The host naming the slot with no value says the weapon runs no heat.
    let coolant = ReplicatedWeaponProjection {
        heat: sample(0, None),
        overheat_at: sample(0, None),
        overheated: sample(0, false),
        ..host
    };
    let states = WeaponStates::for_client(&stage.registry, coolant, None);
    assert_eq!(states.answer(own, "blaster").heat, Some(None));
}

#[test]
fn an_unanswered_heat_or_cell_keeps_the_last_one_known() {
    let mut stage = Stage::new(vec![]);
    let (holder, other) = (stage.spawn_pawn(), stage.spawn_pawn());
    let (blaster, bolter) = (NameId(0), NameId(1));
    let mut known = KnownReadings::default();
    let rest = WeaponGlowReading::default();
    assert_eq!(
        known.settle((holder, blaster), UNANSWERED),
        rest,
        "never known"
    );

    let latched = WeaponGlowReading {
        heat: heat(0.75, true).heat.flatten(),
        ..rest
    };
    let held = WeaponAnswer {
        charge: Some(0.5),
        ..heat(0.75, true)
    };
    let charging = WeaponGlowReading {
        charge: Some(0.5),
        ..latched
    };
    assert_eq!(known.settle((holder, blaster), held), charging);
    for _ in 0..3 {
        known.end_frame(&stage.registry);
        let kept = known.settle((holder, blaster), UNANSWERED);
        assert_eq!(kept, latched, "the latch with it, the charge not");
    }
    // Each resource alone: a cell answered beside an unanswered heat.
    let drained = WeaponAnswer {
        heat: None,
        ..cell(0.25)
    };
    let both = known.settle((holder, blaster), drained);
    assert_eq!((both.heat, both.cell), (latched.heat, Some(0.25)));
    assert_eq!(
        known.settle((holder, bolter), UNANSWERED),
        rest,
        "another weapon"
    );
    assert_eq!(
        known.settle((other, blaster), UNANSWERED),
        rest,
        "another holder"
    );

    assert_eq!(
        known.settle((holder, blaster), NEITHER),
        rest,
        "a weapon that runs no heat has answered"
    );
    known.settle((holder, blaster), heat(0.75, true));
    stage.registry.despawn(holder).unwrap();
    known.end_frame(&stage.registry);
    assert_eq!(
        known.settle((holder, blaster), UNANSWERED),
        rest,
        "forgotten with its holder"
    );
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
        stage.in_hand().unwrap().strength()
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

#[test]
fn a_quick_weapon_glows_by_its_own_state_while_the_view_draws_it() {
    let mut stage = Stage::unlimited(vec![
        heat_weapon("blaster", None),
        heat_weapon("torch", None),
    ]);
    let pawn = stage.spawn_pawn();
    let blaster = stage.give(pawn, 0, "blaster");
    let torch = stage.give(pawn, 1, "torch");
    stage.edit::<Inventory>(pawn, |inventory| {
        inventory.own_quick_melee = inventory.wieldables[1].take();
    });
    stage.set_heat(blaster, 25.0, false);
    stage.set_heat(torch, 75.0, false);
    for quick in [None, Some(torch), None] {
        stage.quick = quick;
        stage.frame();
        let strength = |weapon| stage.glow.first_person(weapon).map(|glow| glow.strength());
        assert_eq!(
            strength(blaster),
            Some(0.25),
            "the one in hand stays in view"
        );
        assert_eq!(strength(torch), quick.map(|_| 0.75));
    }
}

#[test]
fn a_quick_weapon_glows_by_the_charge_it_holds() {
    let mut stage = Stage::new(vec![charge_weapon("lance"), charge_weapon("maul")]);
    let pawn = stage.spawn_pawn();
    stage.give(pawn, 0, "lance");
    let maul = stage.give(pawn, 1, "maul");
    stage.edit::<Inventory>(pawn, |inventory| {
        inventory.own_quick_melee = inventory.wieldables[1].take();
    });
    stage.edit::<WeaponComponent>(maul, |weapon| hold_charge(weapon, 30));
    for states in [
        WeaponStates::for_client(&stage.registry, Default::default(), None),
        WeaponStates::for_simulation(&stage.registry, stage.ai.weapons(), None),
    ] {
        assert_eq!(states.answer(pawn, "lance").charge, None);
        assert_eq!(
            states.answer(pawn, "maul").charge,
            held_charge::held_charge(stage.registry.get_component(maul).unwrap())
                .map(|(_, held)| held)
        );
        assert!(states.answer(pawn, "maul").charge.is_some());
    }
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
                WeaponStates::for_simulation(&registry, stage.ai.weapons(), suppressed)
            };
            let charge = states.answer(pawn, "lance").charge;
            assert_eq!(charge, shown, "{transition}, client {client}");
            assert_eq!(charge.is_some(), transition == "held", "{transition}");
        }
    }
}
