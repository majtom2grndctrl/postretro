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
        npc_movement: None,
        movement: None,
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
        glow: None,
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
        holstered: None,
    }
}
fn check(entities: &[EntityTypeDescriptor]) -> Result<(), String> {
    super::super::attack_availability::check_attack_availability(entities)
}
/// Run the reader's own validation over the graph `guard` holds.
fn validate_graph(guard: &mut EntityTypeDescriptor) {
    let graph = std::sync::Arc::unwrap_or_clone(guard.behavior.take().unwrap());
    guard.behavior = Some(std::sync::Arc::new(graph.validate().unwrap()));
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
        holstered: None,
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
    let messages = warnings(&capture, "resolves to no weapon descriptor");
    assert_eq!(
        messages.len(),
        2,
        "one warning per load attempt, not per hand"
    );
    for message in messages {
        for name in ["grunt", "kit", "rifle"] {
            assert!(message.contains(name));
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
    let messages = warnings(&capture, "unfireable by AI");
    assert_eq!(messages.len(), 2, "two sets, not four hand states");
    for message in messages {
        for name in ["grunt", "shot", "rifle"] {
            assert!(message.contains(name));
        }
    }
}

#[test]
fn npc_equipment_load_judges_the_last_duplicate_once_the_snapshot_is_deduplicated() {
    use crate::data_registry::DataRegistry;
    let mut guard = guard("grunt", &["rifle"]);
    graph(&mut guard, |graph| graph["initial"] = json!("shot"));
    let deduplicated = |entities: Vec<EntityTypeDescriptor>| {
        let entities = DataRegistry::dedup_entity_type_snapshot(entities);
        assert_eq!(entities.len(), 2, "one descriptor of each name remains");
        check(&entities)
    };
    deduplicated(vec![guard.clone(), descriptor("rifle"), rifle("rifle")]).unwrap();
    assert!(deduplicated(vec![guard, rifle("rifle"), descriptor("rifle")]).is_err());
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
        holstered: None,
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
    // Two gear items naming one model on a socket draw the same thing.
    let mut same_model = guard.clone();
    same_model.mesh = Some(mesh(vec![
        mount("visor", "head", "visor.gltf"),
        mount("helmet", "head", "visor.gltf"),
    ]));
    check(&[same_model, rifle("rifle")]).unwrap();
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
fn npc_equipment_load_unavailable_ancestor_frees_its_rest_and_its_initial_off_the_root_descent() {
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
    validate_graph(&mut guard);
    check(&[guard.clone(), rifle("rifle"), rifle("pistol")]).unwrap();
    let mut unmarked = guard.clone();
    graph(&mut unmarked, |graph| {
        graph["activities"]["outer"]
            .as_object_mut()
            .unwrap()
            .remove("attackTurn");
    });
    validate_graph(&mut unmarked);
    let reason = check(&[unmarked, rifle("rifle"), rifle("pistol")]).unwrap_err();
    assert!(reason.contains("rest `rest`"), "{reason}");
    graph(&mut guard, |graph| {
        graph["activities"]["outer"]["layers"]["offense"]["initial"] = json!("childShot")
    });
    validate_graph(&mut guard);
    // `outer` is off the root's initial descent: under the pistol its row is
    // skipped, so its rifle initial never strands the NPC.
    check(&[guard, rifle("rifle"), rifle("pistol")]).unwrap();
}

fn slung(item: &str, socket: &str, model: &str) -> MountDescriptor {
    let mut entry = mount(item, socket, model);
    entry.holstered = entry.attachments.take();
    entry
}
fn add_set(guard: &mut EntityTypeDescriptor, name: &str, weapons: &[&str], gear: &[&str]) {
    guard.equipment.as_mut().unwrap().push(
        serde_json::from_value(json!({"set":{"name":name,"weapons":weapons,"gear":gear}})).unwrap(),
    );
}
fn warnings(capture: &LogCapture, needle: &str) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == log::Level::Warn && record.message.contains(needle))
        .map(|record| record.message)
        .collect()
}

#[test]
fn npc_equipment_mounts_reject_holstered_collisions_only_within_one_set() {
    let mut guard = guard("grunt", &["rifle", "pistol"]);
    let mut rifle_mount = slung("rifle", "back", "rifle_back.gltf");
    rifle_mount.attachments = mount("rifle", "hand", "rifle.gltf").attachments;
    let mut pistol_mount = slung("pistol", "back", "pistol_back.gltf");
    pistol_mount.attachments = mount("pistol", "hand", "pistol.gltf").attachments;
    guard.mesh = Some(mesh(vec![rifle_mount, pistol_mount]));
    let reason = check(&[guard.clone(), rifle("rifle"), rifle("pistol")]).unwrap_err();
    for identity in ["grunt", "kit", "back", "holstered", "rifle", "pistol"] {
        assert!(reason.contains(identity), "{reason}");
    }
    // Different in-hand models are alternatives; identical slung models may coexist.
    guard.mesh.as_mut().unwrap().mounts.as_mut().unwrap()[1]
        .holstered
        .as_mut()
        .unwrap()
        .insert("back".into(), "rifle_back.gltf".into());
    check(&[guard.clone(), rifle("rifle"), rifle("pistol")]).unwrap();
    // Distinct sets never draw these holstered models together.
    guard.mesh.as_mut().unwrap().mounts.as_mut().unwrap()[1]
        .holstered
        .as_mut()
        .unwrap()
        .insert("back".into(), "pistol_back.gltf".into());
    guard.equipment.as_mut().unwrap()[0].set.weapons = vec!["rifle".into()];
    add_set(&mut guard, "pistolKit", &["pistol"], &[]);
    check(&[guard, rifle("rifle"), rifle("pistol")]).unwrap();
}

#[test]
fn npc_equipment_mounts_reject_slung_only_gear_and_warn_once_when_hand_map_exists() {
    let capture = LogCapture::start();
    let mut guard = guard("grunt", &["rifle"]);
    guard.equipment.as_mut().unwrap()[0].set.gear = vec!["visor".into()];
    add_set(&mut guard, "other", &["rifle"], &["visor"]);
    guard.mesh = Some(mesh(vec![slung("visor", "head", "ignored.gltf")]));
    let reason = check(&[guard.clone(), rifle("rifle")]).unwrap_err();
    for identity in ["grunt", "visor", "holstered", "attachments"] {
        assert!(reason.contains(identity), "{reason}");
    }
    assert!(warnings(&capture, "ignored for gear").is_empty());
    guard.mesh.as_mut().unwrap().mounts.as_mut().unwrap()[0].attachments =
        mount("visor", "head", "visor.gltf").attachments;
    check(&[guard, rifle("rifle")]).unwrap();
    let messages = warnings(&capture, "ignored for gear");
    assert_eq!(
        messages.len(),
        1,
        "once per character and gear item: {messages:?}"
    );
    assert!(messages[0].contains("grunt") && messages[0].contains("visor"));
}

#[test]
fn npc_equipment_mounts_unused_warning_names_only_known_roles_and_only_declared_sets() {
    let capture = LogCapture::start();
    let mut grunt = guard("grunt", &["rifle"]);
    grunt.mesh = Some(mesh(vec![
        mount("pistol", "hand", "pistol.gltf"),
        mount("helmet", "head", "helmet.gltf"),
        slung("unknown", "head", "unknown.gltf"),
    ]));
    let mut teacher = guard("teacher", &["rifle"]);
    teacher.equipment.as_mut().unwrap()[0].set.name = "teacherKit".into();
    teacher.equipment.as_mut().unwrap()[0].set.gear = vec!["helmet".into()];
    // Another set does not multiply the unused-item warning.
    add_set(&mut grunt, "other", &["rifle"], &[]);
    let mut unconfigured = grunt.clone();
    unconfigured.canonical_name = Some("unconfigured".into());
    unconfigured.equipment = None;
    check(&[
        grunt,
        unconfigured,
        teacher,
        rifle("rifle"),
        rifle("pistol"),
    ])
    .unwrap();
    let messages = warnings(&capture, "unused by every declared equipment set");
    assert_eq!(messages.len(), 2, "one per valid unused item: {messages:?}");
    for message in &messages {
        assert!(
            message.contains("grunt")
                && !message.contains("unconfigured")
                && !message.contains("unknown")
        );
    }
    assert!(messages.iter().any(|message| message.contains("pistol")));
    assert!(messages.iter().any(|message| message.contains("helmet")));
    // Unknown entries and missing table entries remain level-install diagnostics.
    assert_eq!(warnings(&capture, "[Equipment]").len(), 2);
}

#[test]
fn npc_equipment_mounts_gear_overlap_warns_per_set_gear_weapon_socket_once() {
    let capture = LogCapture::start();
    let mut guard = guard("grunt", &["rifle", "pistol", "missing"]);
    guard.equipment.as_mut().unwrap()[0].set.gear = vec!["visor".into()];
    add_set(&mut guard, "other", &["rifle"], &["visor"]);
    add_set(&mut guard, "plain", &["pistol"], &[]);
    let mut rifle_mount = mount("rifle", "hand", "rifle.gltf");
    rifle_mount.holstered = slung("rifle", "hand", "slung.gltf").holstered;
    let mut visor = mount("visor", "hand", "visor.gltf");
    visor
        .attachments
        .as_mut()
        .unwrap()
        .insert("back".into(), "visor_back.gltf".into());
    guard.mesh = Some(mesh(vec![
        rifle_mount,
        slung("pistol", "back", "pistol.gltf"),
        visor,
        mount("missing", "hand", "missing.gltf"),
    ]));
    check(&[guard, rifle("rifle"), rifle("pistol")]).unwrap();
    let messages = warnings(&capture, "covers weapon");
    assert_eq!(
        messages.len(),
        3,
        "hand+slung same socket counts once; no unresolved weapon or gearless-set overlap: {messages:?}"
    );
    for message in &messages {
        assert!(
            message.contains("grunt") && message.contains("visor") && message.contains("gear wins")
        );
    }
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("set `kit`")
                && message.contains("weapon `rifle`")
                && message.contains("socket `hand`"))
            .count(),
        1
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("set `kit`")
                && message.contains("weapon `pistol`")
                && message.contains("socket `back`"))
            .count(),
        1
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("set `other`") && message.contains("weapon `rifle`"))
            .count(),
        1
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("missing") || message.contains("plain"))
    );
}

#[test]
fn npc_equipment_mounts_mutually_exclusive_gear_and_weapon_do_not_warn_overlap() {
    let capture = LogCapture::start();
    let mut guard = guard("grunt", &["rifle"]);
    add_set(&mut guard, "visorKit", &[], &["visor"]);
    guard.mesh = Some(mesh(vec![
        mount("rifle", "head", "rifle.gltf"),
        mount("visor", "head", "visor.gltf"),
    ]));
    check(&[guard, rifle("rifle")]).unwrap();
    assert!(warnings(&capture, "covers weapon").is_empty());
    assert!(warnings(&capture, "unused by every declared equipment set").is_empty());
}

#[test]
fn npc_equipment_wield_load_validates_declared_union_and_no_equipment_rules() {
    let mut actor = guard("grunt", &["rifle"]);
    graph(&mut actor, |graph| {
        graph["activities"]["draw"] = json!({"animation":"draw","action":{"wield":"rifle"}})
    });
    check(&[actor.clone(), rifle("rifle")]).unwrap();
    actor.equipment = None;
    let error = check(&[actor.clone(), rifle("rifle")]).unwrap_err();
    assert!(
        error.contains("grunt") && error.contains("requires equipment"),
        "{error}"
    );
    actor.equipment = Some(vec![
        serde_json::from_value(json!({"set":{"name":"pistolKit","weapons":["pistol"]}})).unwrap(),
    ]);
    assert!(
        check(&[actor.clone(), rifle("pistol"), rifle("rifle")])
            .unwrap_err()
            .contains("no equipment set lists")
    );
    // A declared but unresolved reference is allowed; effective availability
    // still excludes it when a rest/initial would actually need the switch.
    actor.equipment.as_mut().unwrap()[0]
        .set
        .weapons
        .push("rifle".into());
    check(&[actor, rifle("pistol")]).unwrap();
}

#[test]
fn npc_equipment_wield_load_rest_and_initial_checks_each_hand_and_builtin() {
    let mut actor = guard("grunt", &["rifle", "pistol"]);
    graph(&mut actor, |graph| {
        graph["activities"]["draw"] = json!({"animation":"draw","action":{"wield":"rifle"}});
        graph["transitions"]["rest"] = json!([{"to":"draw"},{"to":"shot"}]);
        graph["restExits"] = json!({"rest":["draw","shot"]});
    });
    check(&[actor.clone(), rifle("rifle"), rifle("pistol")]).unwrap();
    let mut stuck = actor.clone();
    graph(&mut stuck, |graph| {
        graph["restExits"]["rest"] = json!(["draw"]);
    });
    let error = check(&[stuck, rifle("rifle"), rifle("pistol")]).unwrap_err();
    for name in ["grunt", "kit", "rest", "rifle"] {
        assert!(error.contains(name), "{error}");
    }
    actor.mesh = Some(mesh(vec![MountDescriptor {
        item: "rifle".into(),
        attachments: None,
        holstered: None,
        muzzle_socket: Some("tip".into()),
    }]));
    check(&[actor.clone(), rifle("rifle"), rifle("pistol")]).unwrap();
    // A built-in weapon is never in hand nor a switch's target, so a `wield`
    // of it on the root's initial descent can never stay seated.
    graph(&mut actor, |graph| graph["initial"] = json!("draw"));
    let error = check(&[actor.clone(), rifle("rifle"), rifle("pistol")]).unwrap_err();
    assert!(error.contains("initial descent activity `draw`"), "{error}");
    graph(&mut actor, |graph| {
        graph["initial"] = json!("outer");
        graph["activities"]["outer"] = json!({"layers":{"offense":{"initial":"nestedDraw","activities":{"nestedDraw":{"animation":"draw","action":{"wield":"rifle"}}},"transitions":{}}}});
    });
    let error = check(&[actor.clone(), rifle("rifle"), rifle("pistol")]).unwrap_err();
    assert!(
        error.contains("initial descent activity `nestedDraw`"),
        "{error}"
    );
    // Held, the rifle keeps that `wield` seated while in hand, and the
    // pistol hand can switch to it.
    actor.mesh = None;
    check(&[actor.clone(), rifle("rifle"), rifle("pistol")]).unwrap();
    graph(&mut actor, |graph| graph["initial"] = json!("draw"));
    check(&[actor, rifle("rifle"), rifle("pistol")]).unwrap();
}

#[test]
fn npc_equipment_wield_guard_load_checks_union_and_implicit_attack_weapons() {
    for prefix in ["@carries.", "@wields."] {
        for equipment in [false, true] {
            let mut actor = guard("grunt", &["rifle"]);
            if !equipment {
                actor.equipment = None;
            }
            for (name, valid) in [("rifle", true), ("pistol", false), ("", false)] {
                graph(
                    &mut actor,
                    |graph| graph["transitions"]["idle"] = json!([{"to":"shot","when":{"op":"input","name":format!("{prefix}{name}")}}]),
                );
                let result = check(&[actor.clone(), rifle("rifle")]);
                assert_eq!(result.is_ok(), valid, "{result:?}");
            }
            if equipment {
                actor.equipment.as_mut().unwrap().push(
                    serde_json::from_value(json!({"set":{"name":"spare","weapons":["pistol"]}}))
                        .unwrap(),
                );
                graph(
                    &mut actor,
                    |graph| graph["transitions"]["idle"] = json!([{"to":"shot","when":{"op":"input","name":format!("{prefix}pistol")}}]),
                );
                check(&[actor, rifle("rifle")]).unwrap();
            }
        }
    }
}
