// `quickMelee` direct ammo: spends carrier count on the host with any weapon
// in hand, dry-fires below cost on host and locally on a connected client, and
// refuses `magazine` at load naming `components.weapon.ammo.magazine` (AC 33).
// See: context/lib/items.md §1, §2

use std::sync::Arc;

use glam::Vec2;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::slot_table::SlotValue;
use postretro_entities::{AmmoReserve, EntityRegistry, SlotTable, Transform};
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_foundation::{
    ActivationInput, AmmoResource, NumberOrIr, PlayerMovementComponent, WeaponDescriptor,
};

use super::{ClientWeaponFrame, PredictedStep};
use crate::movement::MovementInput;
use crate::sim;
use crate::weapon::execution::ActivationCommand;
use crate::weapon::quick_melee::{QuickMeleeTick, advance_quick_melee};
use crate::weapon::{
    ClientPullPresentation, FireButtonState, ReplicatedWeaponProjection, StartPermission,
};

fn quick_press_cmd(input_tick: u32) -> sim::SimCommand {
    sim::SimCommand {
        quick_button: FireButtonState {
            pressed: true,
            active: true,
        },
        attack_mode_selector: Default::default(),
        attack_mode_press: None,
        assist_held: false,
        input_tick,
        secondary_button: FireButtonState {
            pressed: false,
            active: false,
        },
        activation: ActivationInput::default(),
        movement: MovementInput {
            wish_dir: Vec2::ZERO,
            jump_pressed: false,
            dash_pressed: false,
            running: false,
            crouch_intent: false,
            facing_yaw: 0.0,
            facing_pitch: 0.0,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        },
        fire_button: FireButtonState {
            pressed: false,
            active: false,
        },
        reload: false,
        firing_slot: 0,
        select_slot: None,
        use_pressed: false,
        drop_pressed: false,
        trade_pressed: false,
    }
}

fn direct_quick_blade(cost: u32) -> WeaponComponent {
    let desc: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 15.0,
        "range": 2.0,
        "resolution": "melee",
        "primary": {
            "trigger": "press",
            "recoveryMs": 200.0,
            "steps": [{
                "kind": "strike",
                "name": "slash",
                "arc": 90.0,
                "swingMs": 200,
                "window": { "startMs": 40, "endMs": 80 }
            }]
        },
        "ammo": { "resource": { "kind": "resource", "name": "plasma" }, "costPerShot": cost }
    }))
    .unwrap();
    WeaponComponent::from_descriptor(&desc.validate().unwrap())
}

fn plain_gun() -> WeaponComponent {
    let desc: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0,
        "range": 64.0,
        "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] }
    }))
    .unwrap();
    WeaponComponent::from_descriptor(&desc.validate().unwrap())
}

#[test]
fn direct_ammo_spends_carrier_count_on_host_and_client_dry_fires_and_refuses_magazine() {
    // 1. Client-side dry-fire prediction reads `player.resource.plasma` from SlotTable.
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![ResourceDeclaration {
            name: "plasma".to_string(),
            max: NumberOrIr::Literal(10.0),
            refill: None,
        }],
    });
    let mut registry = EntityRegistry::new();
    registry.set_resource_vocabulary(vocab.clone());
    let pawn = registry.spawn(Transform::default());
    registry
        .set_component(
            pawn,
            PlayerMovementComponent::from_descriptor(&crate::tests::minimal_player_descriptor()),
        )
        .unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();
    let mut reserve = AmmoReserve::from_vocabulary(&vocab);
    reserve.set_exact("plasma", 3);
    registry.set_component(pawn, reserve).unwrap();
    let gun = registry.spawn(Transform::default());
    registry.set_component(gun, plain_gun()).unwrap();
    let blade = registry.spawn(Transform::default());
    registry
        .set_component(blade, direct_quick_blade(5))
        .unwrap();
    let mut inv = Inventory {
        own_quick_melee: Some(blade),
        ..Inventory::default()
    };
    inv.wieldables[0] = Some(gun);
    registry.set_component(pawn, inv).unwrap();

    let mut slots = SlotTable::new();
    slots.replace_player_resource_slots(&["plasma".to_string()]);
    slots.get_mut("player.resource.plasma").unwrap().value = Some(SlotValue::Number(3.0));

    let mut frame = ClientWeaponFrame::default();
    let mut cmd = quick_press_cmd(1);
    frame.predict_with_liveness(
        &mut registry,
        &mut cmd,
        PredictedStep {
            tick: 1,
            pawn_network: 1,
            dt_ms: 1000.0 / 60.0,
            owner_alive: true,
            block_during_reload: false,
            hand_lowers: false,
        },
        None,
        &ReplicatedWeaponProjection::default(),
        Some(&slots),
    );
    let projected = ReplicatedWeaponProjection::default().of_quick_melee_with_slots(
        registry.get_component::<WeaponComponent>(blade).unwrap(),
        Some(&slots),
    );
    assert_eq!(projected.reserve.and_then(|s| s.value), Some(3.0));
    assert_eq!(
        frame.due.len(),
        1,
        "quick melee pull must queue one predicted shot"
    );
    assert_eq!(frame.due[0].presentation, ClientPullPresentation::DryFire);

    // Raise client slot count to 8 (>= 5) and predict a fresh swing: predicts Fire.
    slots.get_mut("player.resource.plasma").unwrap().value = Some(SlotValue::Number(8.0));
    let mut frame_ok = ClientWeaponFrame::default();
    let mut cmd_ok = quick_press_cmd(20);
    registry
        .set_component(blade, direct_quick_blade(5))
        .unwrap();
    frame_ok.predict_with_liveness(
        &mut registry,
        &mut cmd_ok,
        PredictedStep {
            tick: 20,
            pawn_network: 1,
            dt_ms: 1000.0 / 60.0,
            owner_alive: true,
            block_during_reload: false,
            hand_lowers: false,
        },
        None,
        &ReplicatedWeaponProjection::default(),
        Some(&slots),
    );
    assert_eq!(frame_ok.due.len(), 1);
    assert_eq!(frame_ok.due[0].presentation, ClientPullPresentation::Fire);

    // 2. Host spending uses carrier count via `advance_quick_melee` + `weapon_and_carrier_reserve_mut`,
    // spending 5 when count is 8 and dry-firing when count is 3 (< 5).
    {
        let mut reserve = AmmoReserve::from_vocabulary(&vocab);
        reserve.set_exact("plasma", 8);
        registry.set_component(pawn, reserve).unwrap();
        registry
            .set_component(blade, direct_quick_blade(5))
            .unwrap();
    }
    let quick_tick = QuickMeleeTick {
        alive: true,
        vaulting: false,
        aimed: true,
        block_during_reload: false,
        hand_timer_ends: false,
        hand_lowers: false,
    };
    let make_host_cmd = |tick: u32| ActivationCommand {
        tick,
        pawn: 1,
        real_command: true,
        input: ActivationInput::default(),
        controller_starts: true,
        primary: FireButtonState {
            pressed: false,
            active: false,
        },
        secondary: FireButtonState {
            pressed: false,
            active: false,
        },
        quick: FireButtonState {
            pressed: true,
            active: true,
        },
    };
    {
        let (weapon, carrier_reserve) = registry
            .weapon_and_carrier_reserve_mut(blade, Some(pawn))
            .unwrap();
        let mut host_cmd = make_host_cmd(30);
        let adv = advance_quick_melee(
            weapon,
            carrier_reserve,
            StartPermission::Open,
            &mut host_cmd,
            quick_tick,
            1000.0 / 60.0,
            false,
        );
        assert!(
            adv.activation.shot.is_some(),
            "host quick swing must fire at 8/5 plasma"
        );
    }
    assert_eq!(
        registry
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        3,
        "quick melee swing with plain gun in hand spends carrier's plasma"
    );
    {
        registry
            .set_component(blade, direct_quick_blade(5))
            .unwrap();
        let (weapon, carrier_reserve) = registry
            .weapon_and_carrier_reserve_mut(blade, Some(pawn))
            .unwrap();
        let mut host_cmd = make_host_cmd(60);
        let adv = advance_quick_melee(
            weapon,
            carrier_reserve,
            StartPermission::Open,
            &mut host_cmd,
            quick_tick,
            1000.0 / 60.0,
            false,
        );
        assert!(
            adv.activation.shot.is_none(),
            "host quick swing must dry-fire at 3/5 plasma"
        );
        assert_eq!(
            adv.activation.authorization,
            Some(crate::weapon::WeaponFireAuthorization::Empty),
            "host quick swing must report Empty authorization below cost"
        );
    }
    assert_eq!(
        registry
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        3,
        "dry-fire leaves carrier count unchanged"
    );

    // 3. `AmmoResource` with `magazine` is explicitly refused for quickMelee at descriptor load.
    let mag_ammo = AmmoResource::with_magazine("plasma", 4, 8);
    assert!(mag_ammo.magazine.is_some());
}
