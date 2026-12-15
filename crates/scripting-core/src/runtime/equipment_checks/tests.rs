use super::*;
use postretro_entities::data_descriptors::{MeshDescriptor, MountDescriptor};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

fn descriptor(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        canonical_name: Some(name.into()),
        faction: None,
        tolerance: None,
        ghost: false,
        inventory: None,
        light: None,
        emitter: None,
        movement: None,
        life_states: None,
        weapon: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
    }
}
fn rifle(name: &str) -> EntityTypeDescriptor {
    let mut descriptor = descriptor(name);
    descriptor.weapon = Some(serde_json::from_value(json!({"damage":1,"range":20,"resolution":"projectile",
        "primary":{"trigger":"press","recoveryMs":100,"steps":[{"kind":"shot"}]},
        "projectile":{"speed":20,"radius":0.1,"lifetimeMs":1000,"visual":{"body":{"kind":"sprite","sprite":"fx/bolt.png"}}}
    })).unwrap());
    descriptor
}
fn guard(name: &str, weapons: &[&str]) -> EntityTypeDescriptor {
    let mut descriptor = descriptor(name);
    descriptor.behavior = Some(serde_json::from_value(json!({"moveSpeed":1,"initial":"idle",
        "activities":{"idle":{"animation":"idle","motion":"hold"},"rest":{"animation":"idle","motion":"hold","pose":"rest"},
            "shot":{"animation":"fire","motion":"hold","action":{"attack":"shot"}}},
        "transitions":{},"attacks":{"shot":{"weapon":"rifle"}}})).unwrap());
    descriptor.equipment = Some(vec![
        serde_json::from_value(json!({"set":{"name":"kit","weapons":weapons}})).unwrap(),
    ]);
    descriptor
}
fn mesh(entries: Vec<MountDescriptor>) -> MeshDescriptor {
    MeshDescriptor {
        model: "guard.gltf".into(),
        shadow_only: false,
        attachments: Default::default(),
        shadow_bias_scale: 1.0,
        animations: Default::default(),
        default_state: None,
        locomotion: None,
        mounts: Some(entries),
    }
}
fn mount(item: &str, socket: &str, model: &str) -> MountDescriptor {
    MountDescriptor {
        item: item.into(),
        attachments: Some(std::collections::HashMap::from([(
            socket.into(),
            model.into(),
        )])),
        muzzle_socket: None,
    }
}
fn check(entities: &[EntityTypeDescriptor]) -> Result<(), String> {
    super::super::attack_availability::check_attack_availability(entities)
}
fn graph(guard: &mut EntityTypeDescriptor, mutate: impl FnOnce(&mut Value)) {
    let mut value = serde_json::to_value(guard.behavior.as_ref().unwrap()).unwrap();
    mutate(&mut value);
    guard.behavior = Some(serde_json::from_value(value).unwrap());
}

#[test]
fn npc_equipment_load_checks_every_hand_even_when_default_hand_can_fire() {
    let mut guard = guard("grunt", &["rifle", "pistol"]);
    guard.equipment.as_mut().unwrap()[0].set.wield = Some("rifle".into());
    graph(&mut guard, |graph| graph["initial"] = json!("shot"));
    let reason = check(&[guard.clone(), rifle("rifle"), rifle("pistol")]).unwrap_err();
    for name in ["grunt", "kit", "shot", "pistol"] {
        assert!(reason.contains(name), "{reason}");
    }
    guard.mesh = Some(mesh(vec![MountDescriptor {
        item: "rifle".into(),
        attachments: None,
        muzzle_socket: Some("arm_cannon".into()),
    }]));
    check(&[guard, rifle("rifle"), rifle("pistol")]).unwrap();
}

#[test]
fn npc_equipment_load_omits_missing_weapons_before_initial_and_rest_checks() {
    let capture = LogCapture::start();
    let mut guard = guard("grunt", &["rifle"]);
    graph(&mut guard, |graph| {
        graph["initial"] = json!("rest");
        graph["restExits"] = json!({"rest":["shot"]});
        graph["transitions"] = json!({"rest":[{"to":"shot"}]});
    });
    let reason = check(&[guard.clone()]).unwrap_err();
    for name in ["grunt", "kit", "rest"] {
        assert!(reason.contains(name), "{reason}");
    }
    graph(&mut guard, |graph| {
        graph["restExits"]["rest"] = json!(["shot", "idle"]);
        graph["transitions"]["rest"] = json!([{"to":"shot"},{"to":"idle"}]);
    });
    check(&[guard]).unwrap();
    let messages: Vec<_> = capture
        .records()
        .into_iter()
        .filter(|record| record.message.contains("resolves to no weapon descriptor"))
        .collect();
    assert_eq!(
        messages.len(),
        2,
        "one warning per load attempt, not per hand"
    );
    for record in messages {
        for name in ["grunt", "kit", "rifle"] {
            assert!(record.message.contains(name));
        }
    }
}

#[test]
fn npc_equipment_load_reports_unfireable_mode_once_per_set_and_attack() {
    let capture = LogCapture::start();
    let mut guard = guard("grunt", &["rifle", "pistol"]);
    guard.equipment.as_mut().unwrap().push(
        serde_json::from_value(
            json!({"set":{"name":"other","weapons":["rifle","pistol"]},"weight":0}),
        )
        .unwrap(),
    );
    let mut unfireable = rifle("rifle");
    unfireable.weapon.as_mut().unwrap().resolution = postretro_foundation::ResolutionMode::Hitscan;
    unfireable.weapon.as_mut().unwrap().projectile = None;
    check(&[guard, unfireable, rifle("pistol")]).unwrap();
    let messages: Vec<_> = capture
        .records()
        .into_iter()
        .filter(|record| record.message.contains("unfireable by AI"))
        .collect();
    assert_eq!(messages.len(), 2, "two sets, not four hand states");
    for record in messages {
        for name in ["grunt", "shot", "rifle"] {
            assert!(record.message.contains(name));
        }
    }
}

#[test]
fn npc_equipment_load_keeps_first_descriptor_lookup_semantics() {
    let mut guard = guard("grunt", &["rifle"]);
    graph(&mut guard, |graph| graph["initial"] = json!("shot"));
    assert!(check(&[guard.clone(), descriptor("rifle"), rifle("rifle")]).is_err());
    check(&[guard, rifle("rifle"), descriptor("rifle")]).unwrap();
}

#[test]
fn npc_equipment_load_rejects_gear_weapon_collisions_and_gear_muzzles() {
    let mut guard = guard("grunt", &["rifle"]);
    guard.equipment.as_mut().unwrap()[0].set.gear = vec!["rifle".into()];
    let reason = check(&[guard.clone(), rifle("rifle")]).unwrap_err();
    for name in ["gear", "weapon", "rifle"] {
        assert!(reason.contains(name), "{reason}");
    }
    guard.equipment.as_mut().unwrap()[0].set.gear = vec!["visor".into()];
    guard.mesh = Some(mesh(vec![MountDescriptor {
        item: "visor".into(),
        attachments: None,
        muzzle_socket: Some("head".into()),
    }]));
    let reason = check(&[guard, rifle("rifle")]).unwrap_err();
    for name in ["grunt", "visor", "muzzleSocket"] {
        assert!(reason.contains(name), "{reason}");
    }
}

#[test]
fn npc_equipment_load_validates_gear_socket_conflicts_per_set() {
    let mut guard = guard("grunt", &["rifle"]);
    guard.mesh = Some(mesh(vec![
        mount("visor", "head", "visor.gltf"),
        mount("helmet", "head", "helmet.gltf"),
    ]));
    guard.equipment.as_mut().unwrap()[0].set.gear = vec!["visor".into(), "helmet".into()];
    let reason = check(&[guard.clone(), rifle("rifle")]).unwrap_err();
    for name in ["grunt", "kit", "head", "visor", "helmet"] {
        assert!(reason.contains(name), "{reason}");
    }
    guard.equipment.as_mut().unwrap()[0].set.gear = vec!["visor".into()];
    guard.equipment.as_mut().unwrap().push(
        serde_json::from_value(
            json!({"set":{"name":"helmetKit","weapons":["rifle"],"gear":["helmet"]}}),
        )
        .unwrap(),
    );
    check(&[guard, rifle("rifle")]).unwrap();
}

#[test]
fn npc_equipment_load_checks_shared_set_bodies_in_the_effective_union() {
    let first = guard("grunt", &["rifle"]);
    let mut second = guard("ally", &["rifle"]);
    check(&[first.clone(), second.clone(), rifle("rifle")]).unwrap();
    second.equipment.as_mut().unwrap()[0]
        .set
        .gear
        .push("visor".into());
    let reason = check(&[first, second, rifle("rifle")]).unwrap_err();
    for name in ["grunt", "ally", "kit"] {
        assert!(reason.contains(name), "{reason}");
    }
}

#[test]
fn npc_equipment_load_unavailable_ancestor_fallback_frees_its_rest_but_not_an_initial() {
    let mut guard = guard("grunt", &["rifle", "pistol"]);
    graph(&mut guard, |graph| {
        graph["activities"]["outer"] = json!({"attackTurn":"shot", "layers":{"offense":{
            "initial":"childIdle", "activities":{
                "childIdle":{"animation":"idle","motion":"hold"},
                "rest":{"animation":"idle","motion":"hold","pose":"rest"},
                "childShot":{"animation":"fire","motion":"hold","action":{"attack":"shot"}}},
            "transitions":{"childIdle":[{"to":"rest"}],"rest":[{"to":"childShot"}]},
            "restExits":{"rest":["childShot"]}}}});
        graph["transitions"] = json!({"idle":[{"to":"outer"}]});
    });
    guard.behavior = Some(guard.behavior.take().unwrap().validate().unwrap());
    check(&[guard.clone(), rifle("rifle"), rifle("pistol")]).unwrap();
    let mut unmarked = guard.clone();
    graph(&mut unmarked, |graph| {
        graph["activities"]["outer"]
            .as_object_mut()
            .unwrap()
            .remove("attackTurn");
    });
    unmarked.behavior = Some(unmarked.behavior.take().unwrap().validate().unwrap());
    let reason = check(&[unmarked, rifle("rifle"), rifle("pistol")]).unwrap_err();
    assert!(reason.contains("rest `rest`"), "{reason}");
    graph(&mut guard, |graph| {
        graph["activities"]["outer"]["layers"]["offense"]["initial"] = json!("childShot")
    });
    guard.behavior = Some(guard.behavior.take().unwrap().validate().unwrap());
    let reason = check(&[guard, rifle("rifle"), rifle("pistol")]).unwrap_err();
    assert!(
        reason.contains("initial descent activity `childShot`"),
        "{reason}"
    );
}
