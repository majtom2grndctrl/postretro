// Exercise initial-load and staged-commit boundaries, including visual deferral.
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_entities::ScriptCtx;
use serde_json::{Value, json};

use crate::primitives_registry::PrimitiveRegistry;
use crate::runtime::{ScriptRuntime, ScriptRuntimeConfig, StagedManifestCommitOutcome};
use crate::sequence::SequencedPrimitiveRegistry;
use crate::staged_manifest::{
    StagedManifestBuildConfig, StagedManifestBuildLane, StagedManifestBuildStatus,
    build_staged_manifest,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "postretro_npc_availability_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, lua: bool, manifest: Value, health: u32) {
        let source = if lua {
            format!(
                "local manifest = {}\nmanifest.stores = {{ defineStore('reload{health}', {{ score = {{ type = 'number', default = 1 }} }}) }}\nreturn defineMod(manifest)",
                to_lua(&manifest)
            )
        } else {
            format!(
                "const manifest = {manifest};\nmanifest.stores = [defineStore('reload{health}', {{ score: {{ type: 'number', default: 1 }} }})];\nglobalThis.__postretroModManifest = defineMod(manifest);"
            )
        };
        fs::write(
            self.0.join(if lua {
                "start-script.luau"
            } else {
                "start-script.js"
            }),
            source,
        )
        .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn to_lua(value: &Value) -> String {
    match value {
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("[{}] = {}", serde_json::to_string(k).unwrap(), to_lua(v)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Value::Array(items) => format!(
            "{{{}}}",
            items.iter().map(to_lua).collect::<Vec<_>>().join(",")
        ),
        Value::Null => "nil".into(),
        _ => value.to_string(),
    }
}
fn manifest(mode_projectile: bool, base_projectile: bool, health: u32) -> Value {
    let projectile = json!({"speed": 20, "radius": 0.1, "lifetimeMs": 1000,
        "visual": {"body": {"kind": "sprite", "sprite": "fx/bolt.png"}}});
    let mut mode = json!({"kind": "attackMode", "name": "bolt", "label": "BOLT"});
    if mode_projectile {
        mode["projectile"] = projectile.clone();
    }
    let mut weapon = json!({"damage": 1, "range": 20, "resolution": "hitscan",
        "primary": {"trigger": "press", "recoveryMs": 100, "steps": [{"kind": "shot"}]}, "modes": [mode.clone()]});
    if base_projectile {
        weapon["resolution"] = json!("projectile");
        weapon["projectile"] = projectile;
    }
    let rifle = json!({"canonicalName": "rifle", "components": {"weapon": weapon}});
    let rest = json!({"kind": "stance", "name": "rest", "animation": "idle"});
    let shot = json!({"kind": "attack", "name": "shot", "weapon": rifle.clone(), "mode": mode,
        "beginningStance": rest.clone(), "release": {"animation": "fire"}});
    json!({"name": "Availability", "id": "availability", "version": "1", "entities": [rifle,
    {"canonicalName": "guard", "components": {"health": {"max": health}, "behavior": {
        "moveSpeed": 1, "initial": "idle", "activities": {"idle": {"animation": "idle", "motion": "hold"}},
        "transitions": {"idle": [{"to": rest}], "rest": [{"to": shot}]}
    }}}]})
}
fn config() -> ScriptRuntimeConfig {
    ScriptRuntimeConfig {
        skip_identity_enforcement: true,
        ..Default::default()
    }
}

#[test]
fn npc_availability_initial_load_rejects_before_store_mutation_in_both_vms() {
    for lua in [false, true] {
        let fixture = Fixture::new();
        fixture.write(lua, manifest(false, false, 100), 100);
        let ctx = ScriptCtx::new();
        let primitives = PrimitiveRegistry::new();
        let mut runtime = ScriptRuntime::new(&primitives, &config(), &ctx).unwrap();
        let slots = ctx.slot_table.borrow().len();
        let error = runtime.run_mod_init(&fixture.0).unwrap_err().to_string();
        for name in ["guard", "rest", "rifle"] {
            assert!(error.contains(name), "{error}");
        }
        assert_eq!(ctx.slot_table.borrow().len(), slots);
        assert!(ctx.slot_table.borrow().get("reload100.score").is_none());
        assert!(runtime.mod_manifest().is_none());
        assert!(runtime.committed_store_slots.is_empty());
    }
}

#[test]
fn npc_availability_staged_rejection_leaves_live_descriptors_and_stores_unchanged() {
    for lua in [false, true] {
        let fixture = Fixture::new();
        fixture.write(lua, manifest(true, false, 100), 100);
        let ctx = ScriptCtx::new();
        let primitives = PrimitiveRegistry::new();
        let mut runtime = ScriptRuntime::new(&primitives, &config(), &ctx).unwrap();
        runtime.run_mod_init(&fixture.0).unwrap();
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(runtime.mod_manifest().unwrap().entities.clone());
        let before = ctx.data_registry.borrow().entities.clone();
        let generation = ctx.data_registry.borrow().entity_types_generation();
        let slots = ctx.slot_table.borrow().len();
        fixture.write(lua, manifest(false, false, 250), 250);
        let result = build_staged_manifest(&fixture.0, 1, &StagedManifestBuildConfig::default());
        assert!(
            matches!(&result.status, StagedManifestBuildStatus::Built(_)),
            "{result:?}"
        );
        runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(1));
        let outcome = runtime.commit_staged_manifest_result(
            &result,
            &ctx,
            &SequencedPrimitiveRegistry::new(),
        );
        let StagedManifestCommitOutcome::Rejected { reason, .. } = outcome else {
            panic!("{outcome:?}");
        };
        for name in ["guard", "rest", "rifle"] {
            assert!(reason.contains(name), "{reason}");
        }
        assert_eq!(ctx.data_registry.borrow().entities, before);
        assert_eq!(
            ctx.data_registry.borrow().entity_types_generation(),
            generation
        );
        assert_eq!(ctx.slot_table.borrow().len(), slots);
        assert!(ctx.slot_table.borrow().get("reload250.score").is_none());
        assert!(runtime.deferred_mesh_descriptors.is_none());
        assert_eq!(runtime.committed_staged_manifest_generation(), None);
    }
}

#[test]
fn npc_availability_staged_checks_use_the_retained_projectile_not_raw_incoming() {
    for lua in [false, true] {
        let fixture = Fixture::new();
        fixture.write(lua, manifest(false, true, 100), 100);
        let ctx = ScriptCtx::new();
        let primitives = PrimitiveRegistry::new();
        let mut runtime = ScriptRuntime::new(&primitives, &config(), &ctx).unwrap();
        runtime.run_mod_init(&fixture.0).unwrap();
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(runtime.mod_manifest().unwrap().entities.clone());
        fixture.write(lua, manifest(false, false, 250), 250);
        let result = build_staged_manifest(&fixture.0, 1, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(incoming) = &result.status else {
            panic!("{result:?}");
        };
        assert!(super::check_attack_availability(&incoming.entities).is_err());
        runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(1));
        let outcome = runtime.commit_staged_manifest_result(
            &result,
            &ctx,
            &SequencedPrimitiveRegistry::new(),
        );
        assert!(
            matches!(outcome, StagedManifestCommitOutcome::Committed { .. }),
            "{outcome:?}"
        );
        super::check_attack_availability(&ctx.data_registry.borrow().entities).unwrap();
        assert_eq!(
            ctx.data_registry.borrow().entities[1]
                .health
                .as_ref()
                .unwrap()
                .max,
            250.0
        );
        let deferred = runtime.deferred_mesh_descriptors.as_ref().unwrap();
        assert!(super::check_attack_availability(deferred).is_err());
    }
}

fn equipment_manifest(two: bool, builtin: bool, opening_shot: bool, health: u32) -> Value {
    let mut manifest = manifest(true, false, health);
    let rifle = manifest["entities"][0].clone();
    let mut pistol = rifle.clone();
    pistol["canonicalName"] = json!("pistol");
    manifest["entities"]
        .as_array_mut()
        .unwrap()
        .push(pistol.clone());
    let components = &mut manifest["entities"][1]["components"];
    let weapons = if two {
        vec![rifle, pistol]
    } else {
        vec![rifle]
    };
    components["equipment"] = json!([{"set":{"kind":"equipment","name":"kit","weapons":weapons}}]);
    components["mesh"] = if builtin {
        json!({"model":"guard.gltf","mounts":[{"item":"rifle","muzzleSocket":"arm"},{"item":"pistol","attachments":{"hand_r":"pistol.gltf"}}]})
    } else {
        json!({"model":"guard.gltf","mounts":[{"item":"rifle","attachments":{"hand_r":"rifle.gltf"}},{"item":"pistol","attachments":{"hand_r":"pistol.gltf"}}]})
    };
    if opening_shot {
        let shot = components["behavior"]["transitions"]["rest"][0]["to"].clone();
        components["behavior"]["activities"]["openingShot"] =
            json!({"animation":"fire","motion":"hold","action":{"attack":shot}});
        components["behavior"]["initial"] = json!("openingShot");
    }
    manifest
}

#[test]
fn npc_equipment_mod_init_checks_all_hands_before_store_reconciliation_in_both_vms() {
    for lua in [false, true] {
        let fixture = Fixture::new();
        fixture.write(lua, equipment_manifest(true, false, false, 100), 100);
        let ctx = ScriptCtx::new();
        let primitives = PrimitiveRegistry::new();
        let mut runtime = ScriptRuntime::new(&primitives, &config(), &ctx).unwrap();
        let slots = ctx.slot_table.borrow().len();
        let reason = runtime.run_mod_init(&fixture.0).unwrap_err().to_string();
        for name in ["guard", "kit", "rest", "pistol"] {
            assert!(reason.contains(name), "{reason}");
        }
        assert_eq!(ctx.slot_table.borrow().len(), slots);
        assert!(ctx.slot_table.borrow().get("reload100.score").is_none());
        assert!(runtime.mod_manifest().is_none());
    }
}

#[test]
fn npc_equipment_staged_checks_retained_rig_and_rejects_before_live_health_changes() {
    use postretro_entities::components::{brain::attach_brain_graph, health::HealthComponent};
    use postretro_entities::{
        DescriptorComponentKind, DescriptorProvenance, DescriptorSpawnPath, Transform,
    };
    use std::collections::BTreeSet;
    for lua in [false, true] {
        let fixture = Fixture::new();
        fixture.write(lua, equipment_manifest(false, false, true, 100), 100);
        let ctx = ScriptCtx::new();
        let primitives = PrimitiveRegistry::new();
        let mut runtime = ScriptRuntime::new(&primitives, &config(), &ctx).unwrap();
        runtime.run_mod_init(&fixture.0).unwrap();
        let before = runtime.mod_manifest().unwrap().entities.clone();
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(before.clone());
        // Registry installation assigns canonical mode numbers.
        let before = ctx.data_registry.borrow().entities.clone();
        let actor = {
            let mut registry = ctx.registry.borrow_mut();
            let actor = registry.spawn(Transform::default());
            registry
                .set_component(
                    actor,
                    HealthComponent::from_descriptor(before[1].health.as_ref().unwrap()),
                )
                .unwrap();
            attach_brain_graph(&mut registry, actor, before[1].behavior.as_ref().unwrap()).unwrap();
            registry
                .set_component(
                    actor,
                    DescriptorProvenance {
                        canonical_name: "guard".into(),
                        owned_components: BTreeSet::from([DescriptorComponentKind::Health]),
                        map_overrides: BTreeSet::new(),
                        spawn_path: DescriptorSpawnPath::MapPlacement,
                    },
                )
                .unwrap();
            actor
        };
        let health_before = ctx
            .registry
            .borrow()
            .get_component::<HealthComponent>(actor)
            .unwrap()
            .clone();
        let generation = ctx.data_registry.borrow().entity_types_generation();
        let slots = ctx.slot_table.borrow().len();
        // The raw incoming rig makes the rifle built-in and passes under its
        // pistol hand. The active level retains the old held-rifle mount.
        fixture.write(lua, equipment_manifest(true, true, true, 250), 250);
        let result = build_staged_manifest(&fixture.0, 1, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(incoming) = &result.status else {
            panic!("{result:?}");
        };
        super::check_attack_availability(&incoming.entities).unwrap();
        runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(1));
        let outcome = runtime.commit_staged_manifest_result(
            &result,
            &ctx,
            &SequencedPrimitiveRegistry::new(),
        );
        let StagedManifestCommitOutcome::Rejected { reason, .. } = outcome else {
            panic!("{outcome:?}");
        };
        for name in ["guard", "kit", "openingShot", "pistol"] {
            assert!(reason.contains(name), "{reason}");
        }
        assert!(
            ctx.data_registry.borrow().entities == before,
            "rejected commit changed descriptors"
        );
        assert_eq!(
            ctx.data_registry.borrow().entity_types_generation(),
            generation
        );
        assert_eq!(
            ctx.registry
                .borrow()
                .get_component::<HealthComponent>(actor)
                .unwrap(),
            &health_before
        );
        assert_eq!(ctx.slot_table.borrow().len(), slots);
        assert!(ctx.slot_table.borrow().get("reload250.score").is_none());
        assert!(runtime.deferred_mesh_descriptors.is_none());
    }
}

/// Exercise the staged boundary with live carried state, not just descriptors.
fn assert_equipment_reload_rejected(
    lua: bool,
    original: Value,
    incoming: Value,
    store_marker: u32,
    expected: &[&str],
    build_rejects: bool,
) {
    use postretro_entities::components::{brain::attach_brain_graph, health::HealthComponent};
    use postretro_entities::{
        DescriptorComponentKind, DescriptorProvenance, DescriptorSpawnPath, NpcEquipmentItems,
        NpcEquipmentSpawn, Transform,
    };
    use std::collections::BTreeSet;

    let fixture = Fixture::new();
    fixture.write(lua, original, 100);
    let ctx = ScriptCtx::new();
    let mut runtime = ScriptRuntime::new(&PrimitiveRegistry::new(), &config(), &ctx).unwrap();
    runtime.run_mod_init(&fixture.0).unwrap();
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(runtime.mod_manifest().unwrap().entities.clone());
    let before = ctx.data_registry.borrow().entities.clone();
    let guard = before
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some("guard"))
        .unwrap();
    let actor = {
        let mut registry = ctx.registry.borrow_mut();
        let actor = registry.spawn(Transform::default());
        let mut health = HealthComponent::from_descriptor(guard.health.as_ref().unwrap());
        health.current = 61.0;
        registry.set_component(actor, health).unwrap();
        attach_brain_graph(&mut registry, actor, guard.behavior.as_ref().unwrap()).unwrap();
        registry
            .set_component(
                actor,
                DescriptorProvenance {
                    canonical_name: "guard".into(),
                    owned_components: BTreeSet::from([DescriptorComponentKind::Health]),
                    map_overrides: BTreeSet::new(),
                    spawn_path: DescriptorSpawnPath::MapPlacement,
                },
            )
            .unwrap();
        let set = &guard.equipment.as_ref().unwrap()[0].set;
        registry
            .install_npc_equipment(
                actor,
                NpcEquipmentItems {
                    carried_weapons: set.weapons.clone(),
                    wielded_weapon: Some("rifle".into()),
                    worn_gear: set.gear.clone(),
                    ..Default::default()
                },
                NpcEquipmentSpawn {
                    draw_seed: 31,
                    key: Some("kit".into()),
                    spawner: None,
                },
            )
            .unwrap();
        actor
    };
    let equipment_before = ctx.registry.borrow().npc_equipment(actor).unwrap().clone();
    let health_before = ctx
        .registry
        .borrow()
        .get_component::<HealthComponent>(actor)
        .unwrap()
        .clone();
    let generation = ctx.data_registry.borrow().entity_types_generation();
    let slots = ctx.slot_table.borrow().len();
    let declarations = runtime.committed_store_slots.clone();
    fixture.write(lua, incoming, store_marker);
    let result = build_staged_manifest(&fixture.0, 1, &StagedManifestBuildConfig::default());
    assert_eq!(
        matches!(&result.status, StagedManifestBuildStatus::Failed),
        build_rejects,
        "{result:?}"
    );
    if !build_rejects {
        assert!(matches!(
            &result.status,
            StagedManifestBuildStatus::Built(_)
        ));
    }
    runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(1));
    let outcome =
        runtime.commit_staged_manifest_result(&result, &ctx, &SequencedPrimitiveRegistry::new());
    let reason = if build_rejects {
        assert!(matches!(
            outcome,
            StagedManifestCommitOutcome::FailedBuild { .. }
        ));
        format!("{:?}", result.diagnostics)
    } else {
        let StagedManifestCommitOutcome::Rejected { reason, .. } = outcome else {
            panic!("{outcome:?}");
        };
        reason
    };
    for name in expected {
        assert!(reason.contains(name), "{reason}");
    }
    assert_eq!(ctx.data_registry.borrow().entities, before);
    assert_eq!(
        ctx.data_registry.borrow().entity_types_generation(),
        generation
    );
    assert_eq!(
        ctx.registry.borrow().npc_equipment(actor).unwrap(),
        &equipment_before
    );
    assert_eq!(
        ctx.registry
            .borrow()
            .get_component::<HealthComponent>(actor)
            .unwrap(),
        &health_before
    );
    assert_eq!(ctx.slot_table.borrow().len(), slots);
    assert_eq!(runtime.committed_store_slots, declarations);
    if store_marker != 100 {
        assert!(
            ctx.slot_table
                .borrow()
                .get(&format!("reload{store_marker}.score"))
                .is_none()
        );
    }
    assert!(runtime.deferred_mesh_descriptors.is_none());
    assert_eq!(runtime.committed_staged_manifest_generation(), None);
}

#[test]
fn npc_equipment_staged_removal_rejects_two_attack_weapons_or_graph_wield_atomically() {
    for lua in [false, true] {
        for graph_wield in [false, true] {
            let mut original = equipment_manifest(true, false, false, 100);
            let rifle = original["entities"][0].clone();
            let pistol = original["entities"][2].clone();
            let behavior = &mut original["entities"][1]["components"]["behavior"];
            if graph_wield {
                behavior["activities"]["drawRifle"] =
                    json!({"animation":"draw","motion":"hold","action":{"wield":rifle}});
                behavior["transitions"]["rest"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"to":"drawRifle"}));
            } else {
                let mut second = behavior["transitions"]["rest"][0]["to"].clone();
                second["name"] = json!("pistolShot");
                second["weapon"] = pistol;
                behavior["transitions"]["rest"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"to":second}));
            }
            let mut incoming = original.clone();
            incoming["entities"][1]["components"]
                .as_object_mut()
                .unwrap()
                .remove("equipment");
            incoming["entities"][1]["components"]["health"]["max"] = json!(250);
            let expected: &[&str] = if graph_wield {
                &["guard", "wield", "requires equipment"]
            } else {
                &["guard", "rifle", "pistol"]
            };
            // The local one-wieldable rule rejects during descriptor reading;
            // graph reference checks reject the post-deferral union at commit.
            assert_equipment_reload_rejected(lua, original, incoming, 250, expected, !graph_wield);
        }
    }
}

#[test]
fn npc_equipment_staged_weapon_only_mode_projectile_strip_rejects_stuck_rest() {
    for lua in [false, true] {
        let mut original = equipment_manifest(false, false, false, 100);
        // The unused pistol would declare the same mode body and turn this
        // into a duplicate-mode declaration rejection rather than graph proof.
        original["entities"].as_array_mut().unwrap().pop();
        let mut incoming = original.clone();
        // Only the registered weapon changes. The retained graph still names
        // bolt, whose missing projectile is not covered by visual deferral.
        incoming["entities"][0]["components"]["weapon"]["modes"][0]
            .as_object_mut()
            .unwrap()
            .remove("projectile");
        assert_equipment_reload_rejected(
            lua,
            original,
            incoming,
            100,
            &["guard", "kit", "rest", "rifle"],
            false,
        );
    }
}

#[test]
fn npc_equipment_staged_named_mode_removal_fails_build_without_live_mutation() {
    for lua in [false, true] {
        let original = equipment_manifest(false, false, false, 100);
        let mut incoming = original.clone();
        incoming["entities"][0]["components"]["weapon"]["modes"] = json!([]);
        let weapon = incoming["entities"][0].clone();
        // The attack still names bolt, but its weapon handle now lists none.
        incoming["entities"][1]["components"]["behavior"]["transitions"]["rest"][0]["to"]["weapon"] =
            weapon.clone();
        incoming["entities"][1]["components"]["equipment"][0]["set"]["weapons"][0] = weapon;
        assert_equipment_reload_rejected(
            lua,
            original,
            incoming,
            250,
            &["shot", "bolt", "rifle", "does not list"],
            true,
        );
    }
}

#[test]
fn npc_equipment_staged_removed_projectile_descriptor_keeps_the_rest_exit_after_deferral() {
    for lua in [false, true] {
        let fixture = Fixture::new();
        let mut original = equipment_manifest(false, false, false, 100);
        // This removal must be deferred: its base projectile owns installed
        // presentation, unlike a weapon whose only projectile is on a mode.
        let projectile =
            original["entities"][0]["components"]["weapon"]["modes"][0]["projectile"].clone();
        original["entities"][0]["components"]["weapon"]["resolution"] = json!("projectile");
        original["entities"][0]["components"]["weapon"]["projectile"] = projectile;
        fixture.write(lua, original.clone(), 100);
        let ctx = ScriptCtx::new();
        let mut runtime = ScriptRuntime::new(&PrimitiveRegistry::new(), &config(), &ctx).unwrap();
        runtime.run_mod_init(&fixture.0).unwrap();
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(runtime.mod_manifest().unwrap().entities.clone());
        let generation = ctx.data_registry.borrow().entity_types_generation();
        original["entities"].as_array_mut().unwrap().remove(0);
        fixture.write(lua, original, 250);
        let result = build_staged_manifest(&fixture.0, 1, &StagedManifestBuildConfig::default());
        let StagedManifestBuildStatus::Built(incoming) = &result.status else {
            panic!("{result:?}")
        };
        assert!(
            !incoming
                .entities
                .iter()
                .any(|entity| entity.canonical_name.as_deref() == Some("rifle"))
        );
        assert!(super::check_attack_availability(&incoming.entities).is_err());
        runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(1));
        let outcome = runtime.commit_staged_manifest_result(
            &result,
            &ctx,
            &SequencedPrimitiveRegistry::new(),
        );
        assert!(
            matches!(outcome, StagedManifestCommitOutcome::Committed { .. }),
            "{outcome:?}"
        );
        let data = ctx.data_registry.borrow();
        assert!(data.entity_types_generation() > generation);
        let weapon = data
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some("rifle"))
            .unwrap()
            .weapon
            .as_ref()
            .unwrap();
        assert!(
            weapon
                .resolve_projectile_attack_mode(Some("bolt"))
                .is_some()
        );
        super::check_attack_availability(&data.entities).unwrap();
        assert!(
            runtime
                .deferred_mesh_descriptors
                .as_ref()
                .unwrap()
                .iter()
                .all(|entity| entity.canonical_name.as_deref() != Some("rifle"))
        );
        assert!(ctx.slot_table.borrow().get("reload250.score").is_some());
    }
}

#[test]
fn npc_equipment_staged_immediate_descriptor_deletion_rejects_the_only_rest_exit_atomically() {
    for lua in [false, true] {
        let original = equipment_manifest(false, false, false, 100);
        assert!(
            original["entities"][0]["components"]["weapon"]
                .get("projectile")
                .is_none()
        );
        let mut incoming = original.clone();
        incoming["entities"].as_array_mut().unwrap().remove(0);
        assert_equipment_reload_rejected(
            lua,
            original,
            incoming,
            250,
            &["guard", "kit", "rest", "<none>"],
            false,
        );
    }
}
