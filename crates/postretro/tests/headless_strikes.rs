// The `strikes` section of a headless run's dump: the timing of every weapon
// strike the run's own mod declares, and of the engine's fists.
// See: context/lib/entity_model.md §Components (Weapon activations) · docs/agent-runs.md

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use support::{compile_dev_map, workspace_root};

/// A three-strike blade whose low stance swings a strike of its own, and a pike
/// whose thrust authors no length.
const START_SCRIPT: &str = r#"
local slash = defineStrike("slash", {
  arc = 100, swingMs = 400,
  window = { startMs = 120, endMs = 200 },
  chain = { startMs = 260, endMs = 650 },
})
local overhead = defineStrike("overhead", {
  arc = 50, reach = 2.6, damage = 55, swingMs = 600,
  window = { startMs = 250, endMs = 330 },
  knockback = { speed = 9, direction = { forward = 1, up = 0.6 } },
})
local rising = defineStrike("rising", { arc = 60, swingMs = 350, window = { startMs = 90, endMs = 170 } })
local thrust = defineStrike("thrust", { arc = 20, window = { startMs = 80, endMs = 140 } })

local highStance = defineAttackMode("highStance", { label = "High" })
local lowStance = defineAttackMode("lowStance", {
  label = "Low",
  primary = { trigger = "press", recoveryMs = 500, steps = { rising } },
})

local blade = defineEntity({
  canonicalName = "blade",
  components = {
    weapon = {
      resolution = "melee", damage = 30, range = 2.2,
      knockback = { speed = 3 },
      primary = { trigger = "press", recoveryMs = 700, steps = { slash, slash, overhead } },
      secondary = attackMode.cycle(),
      modes = { highStance, lowStance },
    },
  },
})
local pike = defineEntity({
  canonicalName = "pike",
  components = {
    weapon = {
      resolution = "melee", damage = 40, range = 3,
      primary = { trigger = "press", recoveryMs = 900, steps = { overhead } },
      secondary = { trigger = "press", recoveryMs = 400, steps = { thrust } },
    },
  },
})

return defineMod({ name = "Strikes", id = "strikes", version = "1", entities = { blade, pike } })
"#;

/// The document of a one-tick run of the mod at `root`, filtered by `dump`.
fn document(root: &Path, dump: Value) -> Value {
    let runspec = json!({ "map": "mod/maps/level.prl", "ticks": 1, "dump": dump });
    std::fs::write(root.join("runspec.json"), runspec.to_string()).expect("write runspec");
    let run = Command::new(env!("CARGO_BIN_EXE_postretro-engine"))
        .args(["--headless", "runspec.json"])
        .current_dir(root)
        .output()
        .expect("launch postretro --headless");
    assert!(
        run.status.success(),
        "headless run failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    serde_json::from_slice(&run.stdout).expect("stdout is one JSON document")
}

#[test]
fn a_headless_dump_lists_every_strike_with_its_timing_unless_told_not_to() {
    let map = compile_dev_map(&workspace_root(), "wedge-shared-plane");
    let root = tempfile::tempdir().expect("create mod directory");
    std::fs::create_dir_all(root.path().join("mod/maps")).expect("create the mod");
    std::fs::copy(&map, root.path().join("mod/maps/level.prl")).expect("copy the level");
    std::fs::write(root.path().join("mod/start-script.luau"), START_SCRIPT)
        .expect("write start script");

    let row = |owner, mode, action, step, strike, length, window: [u32; 2], chain| {
        json!({
            "owner": owner, "mode": mode, "action": action, "step": step, "strike": strike,
            "length_ms": length, "window_ms": window, "chain_ms": chain,
            "clip": null, "source": "ms",
        })
    };
    let none = Value::Null;
    let slash = |step| {
        let chain = json!([260, 650]);
        row(
            "blade",
            &none,
            "primary",
            step,
            "slash",
            400,
            [120, 200],
            chain,
        )
    };
    let low = json!("lowStance");
    let mut listed = document(root.path(), json!({}));
    assert_eq!(
        listed["strikes"],
        json!([
            slash(0),
            slash(1),
            row(
                "blade",
                &none,
                "primary",
                2,
                "overhead",
                600,
                [250, 330],
                json!(null)
            ),
            row(
                "blade",
                &low,
                "primary",
                0,
                "rising",
                350,
                [90, 170],
                json!(null)
            ),
            row(
                "pike",
                &none,
                "primary",
                0,
                "overhead",
                600,
                [250, 330],
                json!(null)
            ),
            row(
                "pike",
                &none,
                "secondary",
                0,
                "thrust",
                140,
                [80, 140],
                json!(null)
            ),
            // The engine's own, in every mod.
            row(
                "fists",
                &none,
                "primary",
                0,
                "punch",
                350,
                [80, 160],
                json!(null)
            ),
        ])
    );

    let omitted = document(root.path(), json!({ "strikes": false }));
    listed.as_object_mut().unwrap().remove("strikes");
    assert_eq!(omitted, listed, "nothing else changes");
}
