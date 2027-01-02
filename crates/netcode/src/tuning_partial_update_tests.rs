// Partial tuning updates: touched-slot-only diffs at 64 carried weapons
// (AC 113), P8 combined/queued/same-name/demotion parity (AC 114),
// malformed/uninstalled clearing client prediction (AC 115), and epoch 25
// rejection (AC 116 epoch slice).

use postretro_combat_model::{EnvironmentTuning, TUNING_PAYLOAD_EPOCH, TuningPayload};
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::inventory::{
    HandQuickMelee, Inventory, WIELDABLE_SLOT_CAPACITY,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    ActivationTrigger, QuickMeleeChoice, ResolutionMode, WeaponActivationDescriptor,
    WeaponDescriptor,
};
use postretro_net::wire::{self, ServerControlMessage};

use crate::tuning_payload::{TuningPayloadError, decode_and_apply_tuning, encode_tuning_payload};
use crate::tuning_resend::{
    SentTuning, WEAPON_SPEED_RESEND_TICKS, diff_live_for_test, tuning_control_if_changed,
};
use crate::{replace_client_tuning, tuning_payload_for_pawn};

pub(crate) fn empty_desc(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        faction: None,
        tolerance: None,
        canonical_name: Some(name.to_string()),
        ghost: false,
        inventory: None,
        light: None,
        emitter: None,
        movement: None,
        npc_movement: None,
        life_states: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

pub(crate) fn provenance(name: &str, spawn_path: DescriptorSpawnPath) -> DescriptorProvenance {
    DescriptorProvenance {
        canonical_name: name.to_string(),
        owned_components: Default::default(),
        map_overrides: Default::default(),
        spawn_path,
    }
}

pub(crate) fn weapon_desc(
    name: &str,
    quick_melee: QuickMeleeChoice,
    damage: f32,
) -> EntityTypeDescriptor {
    let mut desc = empty_desc(name);
    desc.weapon = Some(WeaponDescriptor {
        secondary_route: None,
        sounds: None,
        knockback: None,
        damage,
        pellet_count: 1,
        spread_degrees: 0.0,
        bloom_per_shot_degrees: 0.0,
        bloom_max_degrees: 0.0,
        bloom_decay_degrees_per_second: 0.0,
        bloom_decay_delay_ms: 0.0,
        movement_spread_degrees: 0.0,
        spread_vertical_bias: 0.0,
        range: 64.0,
        primary: WeaponActivationDescriptor::single(ActivationTrigger::Press, 120.0),
        secondary: None,
        resolution: ResolutionMode::Hitscan,
        projectile: None,
        splash: None,
        credit_source: None,
        viewmodel: None,
        placement: None,
        viewmodel_motion: None,
        quick_melee,
        clips: None,
        glow: None,
        impact: None,
        muzzle_offset: None,
        ammo: None,
        heat: None,
        lower_ms: 0,
        raise_ms: 0,
        block_during_reload: None,
        damage_type: None,
        modes: Vec::new(),
        default_mode: None,
        mode_switch_ms: 0,
    });
    desc
}

pub(crate) fn spawn_weapon(reg: &mut EntityRegistry, desc: &EntityTypeDescriptor) -> EntityId {
    let name = desc.canonical_name.as_deref().unwrap();
    let id = reg.spawn(Transform::default());
    reg.set_component(
        id,
        WeaponComponent::from_descriptor(desc.weapon.as_ref().unwrap()),
    )
    .unwrap();
    reg.set_component(id, provenance(name, DescriptorSpawnPath::MapPlacement))
        .unwrap();
    id
}

pub(crate) fn env(gravity: f32) -> EnvironmentTuning {
    EnvironmentTuning {
        level_gravity: gravity,
        fluids: Default::default(),
        status_names: Vec::new(),
    }
}

pub(crate) fn unwrap_tuning_bytes(message: Vec<u8>) -> Vec<u8> {
    match wire::decode::<ServerControlMessage>(&message).unwrap() {
        ServerControlMessage::Tuning(bytes) => bytes,
        other => panic!("expected Tuning control message, got {other:?}"),
    }
}

fn full_arsenal() -> (
    EntityRegistry,
    EntityId,
    Vec<EntityTypeDescriptor>,
    EntityId,
) {
    let mut reg = EntityRegistry::new();
    let pawn = reg.spawn(Transform::default());
    reg.set_component(pawn, provenance("player", DescriptorSpawnPath::NetworkSlot))
        .unwrap();
    let knife_desc = weapon_desc("knife", QuickMeleeChoice::Off, 15.0);
    let knife = spawn_weapon(&mut reg, &knife_desc);
    let mut descriptors = vec![empty_desc("player"), knife_desc];
    let mut inv = Inventory {
        own_quick_melee: Some(knife),
        max_slots: WIELDABLE_SLOT_CAPACITY as u8,
        ..Inventory::default()
    };
    for slot in 0..(WIELDABLE_SLOT_CAPACITY - 1) {
        let desc = weapon_desc(&format!("gun_{slot}"), QuickMeleeChoice::Omitted, 10.0);
        let w = spawn_weapon(&mut reg, &desc);
        inv.wieldables[slot] = Some(w);
        inv.hand_quick_melee[slot] = HandQuickMelee::Pawns;
        descriptors.push(desc);
    }
    reg.set_component(pawn, inv).unwrap();
    (reg, pawn, descriptors, knife)
}

#[test]
fn pickup_drop_trade_mode_send_touched_slots_only_speeds_and_gravity_send_no_rows_and_quick_melee_isolated()
 {
    let (mut reg, pawn, mut descriptors, knife) = full_arsenal();
    let initial_env = env(-9.81);
    let sent_full = tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &initial_env, &[], 0);
    let mut client = Some(Box::new(sent_full.clone()));

    // Unchanged frame: zero diff bytes.
    assert!(
        diff_live_for_test(
            &sent_full,
            &reg,
            pawn,
            &descriptors,
            None,
            &initial_env,
            &[],
            0
        )
        .is_none()
    );

    // Pickup into slot 63 with 63 other weapons carried: ONLY row 63 travels.
    let gun63_desc = weapon_desc("gun_63", QuickMeleeChoice::Omitted, 25.0);
    let gun63 = spawn_weapon(&mut reg, &gun63_desc);
    descriptors.push(gun63_desc);
    let mut inv = reg.get_component::<Inventory>(pawn).unwrap().clone();
    inv.wieldables[63] = Some(gun63);
    inv.hand_quick_melee[63] = HandQuickMelee::Pawns;
    reg.set_component(pawn, inv).unwrap();

    let pickup_bytes = diff_live_for_test(
        &sent_full,
        &reg,
        pawn,
        &descriptors,
        None,
        &initial_env,
        &[],
        0,
    )
    .expect("pickup diff");
    let pickup_json: serde_json::Value = serde_json::from_slice(&pickup_bytes).unwrap();
    assert!(pickup_json.get("wieldables").is_none());
    let rows = pickup_json["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][0], 63);
    let host_after_pickup =
        tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &initial_env, &[], 0);
    client = Some(Box::new(
        decode_and_apply_tuning(client.as_deref(), &pickup_bytes).unwrap(),
    ));
    assert_eq!(client.as_deref().unwrap(), &host_after_pickup);

    // Drop slot 5: ONLY row 5 with null.
    let mut inv = reg.get_component::<Inventory>(pawn).unwrap().clone();
    inv.wieldables[5] = None;
    inv.hand_quick_melee[5] = HandQuickMelee::Unresolved;
    reg.set_component(pawn, inv).unwrap();
    let drop_bytes = diff_live_for_test(
        &host_after_pickup,
        &reg,
        pawn,
        &descriptors,
        None,
        &initial_env,
        &[],
        0,
    )
    .expect("drop diff");
    let drop_json: serde_json::Value = serde_json::from_slice(&drop_bytes).unwrap();
    let rows = drop_json["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][0], 5);
    assert!(rows[0][1].is_null());
    let host_after_drop =
        tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &initial_env, &[], 0);
    client = Some(Box::new(
        decode_and_apply_tuning(client.as_deref(), &drop_bytes).unwrap(),
    ));
    assert_eq!(client.as_deref().unwrap(), &host_after_drop);

    // Gravity change: NO rows.
    let low_grav = env(-3.5);
    let grav_bytes = diff_live_for_test(
        &host_after_drop,
        &reg,
        pawn,
        &descriptors,
        None,
        &low_grav,
        &[],
        0,
    )
    .expect("gravity diff");
    let grav_json: serde_json::Value = serde_json::from_slice(&grav_bytes).unwrap();
    assert!(grav_json.get("rows").is_none());
    assert!(grav_json.get("quick_weapons").is_none());
    let host_after_grav =
        tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &low_grav, &[], 0);
    client = Some(Box::new(
        decode_and_apply_tuning(client.as_deref(), &grav_bytes).unwrap(),
    ));
    assert_eq!(client.as_deref().unwrap(), &host_after_grav);

    // Speed change: NO rows.
    reg.set_component(
        pawn,
        WeaponSpeedComponent {
            descriptor: None,
            switch: 1.5,
            attack: 1.25,
            reload: 1.0,
        },
    )
    .unwrap();
    let speed_bytes = diff_live_for_test(
        &host_after_grav,
        &reg,
        pawn,
        &descriptors,
        None,
        &low_grav,
        &[],
        0,
    )
    .expect("speed diff");
    let speed_json: serde_json::Value = serde_json::from_slice(&speed_bytes).unwrap();
    assert!(speed_json.get("rows").is_none());
    assert_eq!(speed_json["weapon_switch_speed"], 1.5);
    assert_eq!(speed_json["weapon_attack_speed"], 1.25);
    let host_after_speed =
        tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &low_grav, &[], 0);
    client = Some(Box::new(
        decode_and_apply_tuning(client.as_deref(), &speed_bytes).unwrap(),
    ));
    assert_eq!(client.as_deref().unwrap(), &host_after_speed);

    // Quick-melee weapon retune: ONLY `quick_weapons` carries `knife`, NO `rows`.
    let mut knife_comp = reg.get_component::<WeaponComponent>(knife).unwrap().clone();
    knife_comp.damage = 42.0;
    reg.set_component(knife, knife_comp).unwrap();
    let qm_bytes = diff_live_for_test(
        &host_after_speed,
        &reg,
        pawn,
        &descriptors,
        None,
        &low_grav,
        &[],
        0,
    )
    .expect("quick melee diff");
    let qm_json: serde_json::Value = serde_json::from_slice(&qm_bytes).unwrap();
    assert!(qm_json.get("rows").is_none());
    let qw = qm_json["quick_weapons"].as_array().unwrap();
    assert_eq!(qw.len(), 1);
    assert_eq!(qw[0]["canonical_name"], "knife");
    let host_after_qm = tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &low_grav, &[], 0);
    client = Some(Box::new(
        decode_and_apply_tuning(client.as_deref(), &qm_bytes).unwrap(),
    ));
    assert_eq!(client.as_deref().unwrap(), &host_after_qm);
}

#[test]
fn p8_combined_and_queued_updates_resend_same_name_replacement_and_demotion_match_full_payload_without_interrupting_other_slots()
 {
    let mut sent = SentTuning::default();
    let mut tables = crate::life_state_tables::LifeStateTables::default();
    let mut client_tuning: Option<Box<TuningPayload>> = None;
    let mut generation = 0u64;

    let base_env = env(-9.81);
    let mut host = TuningPayload::new(None, TuningPayload::empty_wieldables(), base_env.clone())
        .with_weapon_switch_speed(1.0);
    let mut row0 = weapon_desc("pistol", QuickMeleeChoice::Omitted, 10.0);
    row0.weapon.as_mut().unwrap().range = 50.0;
    let mut reg = EntityRegistry::new();
    let w0 = spawn_weapon(&mut reg, &row0);
    let w0_row = crate::build_wieldable_row(&reg, w0, &[row0.clone()], None).unwrap();
    host.wieldables[0] = Some(w0_row.clone());

    // Initial full send.
    let msg0 =
        unwrap_tuning_bytes(tuning_control_if_changed(&mut sent, 1, host.clone(), 100).unwrap());
    replace_client_tuning(
        &mut client_tuning,
        &mut generation,
        &msg0,
        &mut tables,
        None,
    )
    .unwrap();
    assert_eq!(client_tuning.as_deref().unwrap(), &host);

    // First speed change goes out at tick 101.
    host = host.with_weapon_switch_speed(2.0);
    let msg1 =
        unwrap_tuning_bytes(tuning_control_if_changed(&mut sent, 1, host.clone(), 101).unwrap());
    let gen_before_speed = generation;
    replace_client_tuning(
        &mut client_tuning,
        &mut generation,
        &msg1,
        &mut tables,
        None,
    )
    .unwrap();
    assert_eq!(
        generation, gen_before_speed,
        "speed-only update keeps generation"
    );
    assert_eq!(client_tuning.as_deref().unwrap().weapon_switch_speed, 2.0);

    // P8: Second speed change held back at tick 102, then pickup lands at tick 103.
    host = host.with_weapon_switch_speed(3.0);
    assert!(tuning_control_if_changed(&mut sent, 1, host.clone(), 102).is_none());
    let w1 = spawn_weapon(&mut reg, &row0);
    let mut w1_row = crate::build_wieldable_row(&reg, w1, &[row0.clone()], None).unwrap();
    w1_row.canonical_name = "shotgun".to_string();
    host.wieldables[1] = Some(w1_row);
    let combined =
        unwrap_tuning_bytes(tuning_control_if_changed(&mut sent, 1, host.clone(), 103).unwrap());
    replace_client_tuning(
        &mut client_tuning,
        &mut generation,
        &combined,
        &mut tables,
        None,
    )
    .unwrap();
    assert_eq!(client_tuning.as_deref().unwrap(), &host);
    // Speed clock reset to 103: next speed-only change waits until 103 + WEAPON_SPEED_RESEND_TICKS.
    host = host.with_weapon_switch_speed(4.0);
    assert!(
        tuning_control_if_changed(
            &mut sent,
            1,
            host.clone(),
            103 + WEAPON_SPEED_RESEND_TICKS - 1
        )
        .is_none()
    );
    let msg_due = unwrap_tuning_bytes(
        tuning_control_if_changed(&mut sent, 1, host.clone(), 103 + WEAPON_SPEED_RESEND_TICKS)
            .unwrap(),
    );
    replace_client_tuning(
        &mut client_tuning,
        &mut generation,
        &msg_due,
        &mut tables,
        None,
    )
    .unwrap();
    assert_eq!(client_tuning.as_deref().unwrap(), &host);

    // Same-name weapon replacing slot 0 (new instance id): keeps generation and updates instance.
    let gen_before_replace = generation;
    let w0_replacement = spawn_weapon(&mut reg, &row0);
    let replacement_row = crate::build_wieldable_row(&reg, w0_replacement, &[row0], None).unwrap();
    assert_ne!(replacement_row.instance, w0_row.instance);
    host.wieldables[0] = Some(replacement_row);
    let replace_bytes =
        unwrap_tuning_bytes(tuning_control_if_changed(&mut sent, 1, host.clone(), 130).unwrap());
    replace_client_tuning(
        &mut client_tuning,
        &mut generation,
        &replace_bytes,
        &mut tables,
        None,
    )
    .unwrap();
    assert_eq!(
        generation, gen_before_replace,
        "instance-only replacement must not rebuild untouched slots"
    );
    assert_eq!(client_tuning.as_deref().unwrap(), &host);

    // Demotion clears SentTuning; return sends a full payload carrying "wieldables".
    sent.remove(1);
    let rejoin_bytes =
        unwrap_tuning_bytes(tuning_control_if_changed(&mut sent, 1, host.clone(), 140).unwrap());
    let rejoin_json: serde_json::Value = serde_json::from_slice(&rejoin_bytes).unwrap();
    assert!(rejoin_json.get("wieldables").is_some());
    replace_client_tuning(
        &mut client_tuning,
        &mut generation,
        &rejoin_bytes,
        &mut tables,
        None,
    )
    .unwrap();
    assert_eq!(client_tuning.as_deref().unwrap(), &host);
}

#[test]
fn malformed_or_uninstalled_update_clears_client_prediction() {
    let mut tables = crate::life_state_tables::LifeStateTables::default();
    let mut generation = 0u64;

    // Update arriving with nothing installed fails and increments generation.
    let mut empty_client: Option<Box<TuningPayload>> = None;
    let orphan_update = serde_json::to_vec(&serde_json::json!({
        "epoch": TUNING_PAYLOAD_EPOCH,
        "weapon_switch_speed": 1.5
    }))
    .unwrap();
    let err = replace_client_tuning(
        &mut empty_client,
        &mut generation,
        &orphan_update,
        &mut tables,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, TuningPayloadError::UpdateWithoutBase));
    assert!(empty_client.is_none());
    assert_eq!(generation, 1);

    // Install a valid base, then send a malformed update (out-of-range slot 64).
    let base = TuningPayload::new(None, TuningPayload::empty_wieldables(), env(-9.81));
    let base_bytes = encode_tuning_payload(&base);
    replace_client_tuning(
        &mut empty_client,
        &mut generation,
        &base_bytes,
        &mut tables,
        None,
    )
    .unwrap();
    assert!(empty_client.is_some());

    let bad_row = serde_json::to_vec(&serde_json::json!({
        "epoch": TUNING_PAYLOAD_EPOCH,
        "rows": [[64, null]]
    }))
    .unwrap();
    let gen_before = generation;
    let err = replace_client_tuning(
        &mut empty_client,
        &mut generation,
        &bad_row,
        &mut tables,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, TuningPayloadError::InvalidRow(_)));
    assert!(
        empty_client.is_none(),
        "malformed update must clear prediction"
    );
    assert_eq!(generation, gen_before + 1);
}

#[test]
fn epoch_25_full_and_partial_tuning_messages_are_rejected() {
    let base = TuningPayload::new(None, TuningPayload::empty_wieldables(), env(-9.81));
    let mut full_json: serde_json::Value =
        serde_json::from_slice(&encode_tuning_payload(&base)).unwrap();
    full_json["epoch"] = serde_json::json!(25);
    assert!(matches!(
        decode_and_apply_tuning(Some(&base), &serde_json::to_vec(&full_json).unwrap()),
        Err(TuningPayloadError::EpochMismatch {
            expected: TUNING_PAYLOAD_EPOCH,
            received: 25
        })
    ));

    let partial_stale = serde_json::to_vec(&serde_json::json!({
        "epoch": 25,
        "weapon_switch_speed": 2.0
    }))
    .unwrap();
    assert!(matches!(
        decode_and_apply_tuning(Some(&base), &partial_stale),
        Err(TuningPayloadError::EpochMismatch {
            expected: TUNING_PAYLOAD_EPOCH,
            received: 25
        })
    ));
}

/// One weapon for each part a tuning row carries: a magazine, a direct count,
/// heat, strikes, modes that replace what they can, and projectiles with the
/// presentation a row leaves out.
fn every_kind_of_weapon() -> Vec<EntityTypeDescriptor> {
    let shot = serde_json::json!({
        "trigger": "press", "recoveryMs": 200,
        "charge": { "minMs": 100, "fullMs": 900 },
        "steps": [
            { "kind": "shot", "scale": { "damage": 3.0 } },
            { "kind": "wait", "durationMs": 50 },
            { "kind": "shot" },
        ],
    });
    let bolt = serde_json::json!({
        "speed": 30.0, "radius": 0.1, "lifetimeMs": 2000.0, "ghost": true,
        "visual": {
            "body": { "kind": "model", "model": "models/rocket.glb",
                "glow": { "strength": 2.0, "color": [1.0, 0.4, 0.1] } },
            "light": { "color": [1.0, 0.5, 0.2], "intensity": 2.0, "falloffRange": 6.0,
                "followGlow": true },
        },
    });
    let swing = |name: &str| {
        serde_json::json!({ "trigger": "press", "recoveryMs": 500, "steps": [
            { "kind": "strike", "name": name, "arc": 90.0, "view": { "clip": "slash" } },
        ] })
    };
    let resource = serde_json::json!({ "kind": "resource", "name": "rounds" });
    [
        (
            "rifle",
            serde_json::json!({
                "resolution": "hitscan", "primary": shot, "secondary": shot,
                "ammo": { "resource": resource, "magazine": 8, "reserve": 40,
                    "reloadMs": 700, "reloadStyle": "perShell" },
                "modes": [
                    { "name": "semi" },
                    { "name": "grenade", "label": "Grenade", "primary": shot,
                      "rangeScale": 0.5, "projectile": bolt,
                      "splash": { "radius": 3.0, "damage": 20.0 } },
                ],
                "defaultMode": "grenade", "modeSwitchMs": 120,
            }),
        ),
        (
            "plasma",
            serde_json::json!({
                "resolution": "projectile", "primary": shot, "projectile": bolt,
                "ammo": { "resource": resource, "costPerShot": 5 },
            }),
        ),
        (
            "blaster",
            serde_json::json!({
                "resolution": "hitscan", "primary": shot,
                "heat": { "perShot": 20, "overheatAt": 100, "coolPerSecond": 40 },
            }),
        ),
        (
            "blade",
            serde_json::json!({
                "resolution": "melee", "primary": swing("slash"), "secondary": swing("poke"),
                "modes": [{ "name": "wide", "primary": swing("sweep") }],
            }),
        ),
    ]
    .into_iter()
    .map(|(name, mut weapon)| {
        let base = serde_json::json!({ "damage": 10.0, "range": 20.0 });
        weapon
            .as_object_mut()
            .unwrap()
            .extend(base.as_object().unwrap().clone());
        let mut weapon: WeaponDescriptor = serde_json::from_value(weapon).unwrap();
        for (index, mode) in weapon.modes.iter_mut().enumerate() {
            mode.number = index as u32 + 1;
        }
        let mut descriptor = empty_desc(name);
        descriptor.weapon = Some(weapon.validate().unwrap());
        descriptor
    })
    .collect()
}

// A row that never matched its weapon would go out again on every host frame.
#[test]
fn an_unchanged_pawn_sends_nothing_whatever_its_weapons_carry() {
    let descriptors = every_kind_of_weapon();
    let mut reg = EntityRegistry::new();
    let pawn = reg.spawn(Transform::default());
    reg.set_component(pawn, provenance("player", DescriptorSpawnPath::NetworkSlot))
        .unwrap();
    let mut inventory = Inventory::default();
    for (slot, desc) in descriptors.iter().enumerate() {
        inventory.wieldables[slot] = Some(spawn_weapon(&mut reg, desc));
    }
    inventory.own_quick_melee = Some(spawn_weapon(&mut reg, &descriptors[3]));
    reg.set_component(pawn, inventory).unwrap();

    let env = env(-9.81);
    let sent = tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &env, &[], 0);
    let update = diff_live_for_test(&sent, &reg, pawn, &descriptors, None, &env, &[], 0);
    assert_eq!(update.map(|bytes| String::from_utf8(bytes).unwrap()), None);
}
