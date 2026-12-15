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
