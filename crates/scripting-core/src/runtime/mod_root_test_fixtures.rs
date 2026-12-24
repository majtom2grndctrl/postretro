//! Mod roots on disk for tests that load one JSON manifest through both runtimes
//! and both commit gates: first load and staged reload.
//! See: context/lib/scripting.md §2 (Data context lifecycle)

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_entities::ScriptCtx;
use serde_json::{Value, json};

use crate::primitives_registry::PrimitiveRegistry;
use crate::runtime::{ScriptRuntime, ScriptRuntimeConfig, StagedManifestCommitOutcome};
use crate::sequence::SequencedPrimitiveRegistry;
use crate::staged_manifest::{
    StagedManifestBuildConfig, StagedManifestBuildLane, build_staged_manifest,
};

/// A minimal valid `components.movement` block.
pub(super) fn player_movement() -> Value {
    json!({
        "capsule": { "radius": 0.4, "halfHeight": 0.8, "eyeHeight": 0.5 },
        "ground": { "speed": { "walk": 7, "run": 11, "crouch": 3 }, "accel": 10, "stepHeight": 0.3, "maxSlope": 45 },
        "air": { "forwardSteer": 0, "accel": 0.7, "maxControlSpeed": 0.5, "bunnyHop": false, "jumps": 0, "jumpVelocity": 5.5, "jumpCeiling": 0 },
        "fall": { "terminalVelocity": 40 },
    })
}

/// Render JSON as a Luau table constructor.
pub(super) fn luau_table(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let fields: Vec<String> = map
                .iter()
                .map(|(key, value)| format!("[{key:?}] = {}", luau_table(value)))
                .collect();
            format!("{{ {} }}", fields.join(", "))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(luau_table).collect();
            format!("{{ {} }}", items.join(", "))
        }
        other => other.to_string(),
    }
}

/// A temporary mod root holding one start script, removed on drop.
pub(super) struct ModRoot(pub(super) PathBuf);

impl ModRoot {
    pub(super) fn new(manifest: &Value, lua: bool) -> Self {
        if lua {
            Self::with_script(
                "start-script.luau",
                &format!("return {}", luau_table(manifest)),
            )
        } else {
            Self::with_script(
                "start-script.js",
                &format!("globalThis.__postretroModManifest = {manifest};"),
            )
        }
    }

    pub(super) fn with_script(file: &str, source: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "postretro-mod-root-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(file), source).unwrap();
        Self(root)
    }
}

impl Drop for ModRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn runtime(ctx: &ScriptCtx) -> ScriptRuntime {
    ScriptRuntime::new(
        &PrimitiveRegistry::new(),
        &ScriptRuntimeConfig {
            skip_identity_enforcement: true,
            ..Default::default()
        },
        ctx,
    )
    .unwrap()
}

/// Build and commit `root` as a staged reload. An error is the commit's
/// rejection, or the build's diagnostics when the manifest did not parse.
pub(super) fn reload(
    runtime: &mut ScriptRuntime,
    ctx: &ScriptCtx,
    root: &ModRoot,
) -> Result<(), String> {
    let generation = 1;
    let result = build_staged_manifest(&root.0, generation, &StagedManifestBuildConfig::default());
    runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(generation));
    match runtime.commit_staged_manifest_result(&result, ctx, &SequencedPrimitiveRegistry::new()) {
        StagedManifestCommitOutcome::Committed { .. } => Ok(()),
        StagedManifestCommitOutcome::Rejected { reason, .. } => Err(reason),
        StagedManifestCommitOutcome::FailedBuild { .. } => Err(result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect::<Vec<_>>()
            .join("\n")),
        other => panic!("a reload commits or is refused: {other:?}"),
    }
}
