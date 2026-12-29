// The `strikes` section of a headless run whose mod times its strikes by clips:
// what each `source` reads, and what lengthening one clip's span changes.
// See: context/lib/entity_model.md §Components (Weapon activations) · docs/agent-runs.md

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use support::{compile_dev_map, workspace_root};

/// Two weapons on two copies of the dev blade's view model, and a brute drawn as
/// the second, which the level loads for the weapon. One of its attacks is timed
/// by its clip's span, one by a point event.
const START_SCRIPT: &str = r#"
local function strike(name, clip, fields)
  fields.arc = 90
  fields.view = clip and { clip = clip } or nil
  return defineStrike(name, fields)
end
local function press(...)
  return { trigger = "press", recoveryMs = 700, steps = { ... } }
end
local function numbers()
  return {
    swingMs = 350, window = { startMs = 90, endMs = 170 }, chain = { startMs = 260, endMs = 650 },
  }
end

local slash = strike("slash", "slash", { chain = { startMs = 260, endMs = 650 } })
local held = strike("held", "low_idle", numbers())
local lost = strike("lost", "nowhere", numbers())
local plain = strike("plain", nil, numbers())
local rising = strike("rising", "rising", {})
local lazy = strike("lazy", "high_idle", {})

local sword = defineEntity({
  canonicalName = "sword",
  components = { weapon = {
    resolution = "melee", damage = 30, range = 2.2, viewmodel = "models/sword/view.gltf",
    primary = press(slash, held, lost, plain),
    secondary = attackMode.cycle(),
    modes = {
      defineAttackMode("high", { label = "High" }),
      defineAttackMode("low", { label = "Low", primary = press(rising) }),
    },
  } },
})
local saber = defineEntity({
  canonicalName = "saber",
  components = { weapon = {
    resolution = "melee", damage = 30, range = 2.2, viewmodel = "models/saber/view.gltf",
    primary = press(slash, lazy),
  } },
})

local function attack(name)
  return defineAttack(name, {
    strike = defineStrike(name .. "Strike", { arc = 90, reach = 2, damage = 5, window = { startMs = 0, endMs = 60 } }),
    cooldownMs = 900,
  })
end
local rake, bite = attack("rake"), attack("bite")
local brute = defineEntity({
  canonicalName = "brute",
  components = {
    health = { max = 10, hitbox = { halfExtents = { 0.4, 0.9, 0.4 }, offset = { 0, 0.9, 0 } } },
    mesh = {
      model = "models/saber/view.gltf",
      animations = {
        idle = { clip = "low_idle", loop = true },
        rake = { clip = "rising", loop = false },
        bite = { clip = "overhead", loop = false },
      },
      defaultState = "idle",
    },
    behavior = {
      initial = "idle", moveSpeed = 3, attacks = { rake, bite },
      activities = {
        idle = { animation = "idle", motion = "hold" },
        rake = { animation = "rake", motion = "hold", action = { attack = rake, at = "hit" } },
        bite = { animation = "bite", motion = "hold", action = { attack = bite, at = "hit" } },
      },
      transitions = {},
    },
  },
})

return defineMod({ name = "Strikes", id = "strikes", version = "1", entities = { sword, saber, brute } })
"#;

/// The document of a one-tick run of the mod at `root`, and what it logged.
fn run(root: &Path, dump: Value) -> (Value, String) {
    let runspec = json!({ "map": "mod/maps/level.prl", "ticks": 1, "dump": dump });
    std::fs::write(root.join("runspec.json"), runspec.to_string()).expect("write runspec");
    let run = Command::new(env!("CARGO_BIN_EXE_postretro-engine"))
        .args(["--headless", "runspec.json"])
        .env("RUST_LOG", "warn")
        .current_dir(root)
        .output()
        .expect("launch postretro --headless");
    let logged = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(run.status.success(), "headless run failed\n{logged}");
    let document = serde_json::from_slice(&run.stdout).expect("stdout is one JSON document");
    (document, logged)
}

/// Rewrite the `hit` event of `clip` in the model at `path`.
fn edit_hit(path: &Path, clip: &str, edit: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    let mut model: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let clips = model["animations"].as_array_mut().unwrap();
    let clip = clips.iter_mut().find(|entry| entry["name"] == clip);
    let hit = &mut clip.unwrap()["extras"]["events"][0];
    assert_eq!(hit["name"], "hit", "fixture");
    edit(hit.as_object_mut().unwrap());
    std::fs::write(path, model.to_string()).unwrap();
}

fn copy_model(root: &Path, name: &str) {
    let from = workspace_root().join("content/dev/models/blade");
    let to = root.join("mod/models").join(name);
    std::fs::create_dir_all(&to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

fn row(owner: &str, mode: Value, step: u8, strike: &str, timing: (u32, [u32; 2], Value)) -> Value {
    let (length, window, chain) = timing;
    json!({
        "owner": owner, "mode": mode, "action": "primary", "step": step, "strike": strike,
        "length_ms": length, "window_ms": window, "chain_ms": chain,
    })
}

/// `row`, timed by `clip` as `source` reads it.
fn timed(mut row: Value, clip: Value, source: &str) -> Value {
    row["clip"] = clip;
    row["source"] = json!(source);
    row
}

#[test]
fn a_headless_dump_says_what_timed_each_strike_and_a_longer_span_changes_its_row_alone() {
    let map = compile_dev_map(&workspace_root(), "wedge-shared-plane");
    let root = tempfile::tempdir().expect("create mod directory");
    let root = root.path();
    std::fs::create_dir_all(root.join("mod/maps")).expect("create the mod");
    std::fs::copy(&map, root.join("mod/maps/level.prl")).expect("copy the level");
    std::fs::write(root.join("mod/start-script.luau"), START_SCRIPT).expect("write start script");
    for name in ["sword", "saber"] {
        copy_model(root, name);
    }
    let point = root.join("mod/models/saber/view.gltf");
    edit_hit(&point, "overhead", |hit| {
        hit.remove("end").expect("fixture: it was a span");
    });

    let (mut before, logged) = run(root, json!({}));
    let own = Value::Null;
    let none = || Value::Null;
    let chain = || json!([260, 650]);
    let slash = |owner, window| {
        let slash = row(owner, Value::Null, 0, "slash", (400, window, chain()));
        timed(slash, json!("slash"), "clip")
    };
    let numbers = |chain| (350, [90, 170], chain);
    let expected = [
        slash("sword", [120, 200]),
        timed(
            row("sword", own.clone(), 1, "held", numbers(chain())),
            json!("low_idle"),
            "ms_clip_lacks_hit",
        ),
        timed(
            row("sword", own.clone(), 2, "lost", numbers(chain())),
            json!("nowhere"),
            "ms_clip_missing",
        ),
        timed(
            row("sword", own.clone(), 3, "plain", numbers(none())),
            none(),
            "ms",
        ),
        timed(
            row(
                "sword",
                json!("low"),
                0,
                "rising",
                (420, [110, 190], none()),
            ),
            json!("rising"),
            "clip",
        ),
        slash("saber", [120, 200]),
        timed(
            row("saber", own.clone(), 1, "lazy", (1800, [0, 0], none())),
            json!("high_idle"),
            "ms_clip_lacks_hit",
        ),
        // A point times no swing, so the attack's own window does.
        timed(
            row(
                "brute:bite",
                own.clone(),
                0,
                "biteStrike",
                (60, [0, 60], none()),
            ),
            none(),
            "ms",
        ),
        timed(
            row("brute:rake", own, 0, "rakeStrike", (80, [0, 80], none())),
            json!("rising"),
            "clip",
        ),
    ];
    let rows = before["strikes"].as_array().unwrap();
    for expected in &expected {
        assert!(rows.contains(expected), "{expected}\nin {rows:#?}");
    }
    // The engine's fists besides.
    assert_eq!(rows.len(), expected.len() + 1, "{rows:#?}");
    let warned: Vec<&str> = logged
        .lines()
        .filter(|line| line.contains("[Strikes]"))
        .collect();
    assert_eq!(warned.len(), 3, "{warned:#?}");
    for clip in ["low_idle", "nowhere", "high_idle"] {
        assert!(warned.iter().any(|line| line.contains(clip)), "{warned:#?}");
    }

    let sword = root.join("mod/models/sword/view.gltf");
    edit_hit(&sword, "slash", |hit| {
        hit.insert("end".to_string(), json!(0.24));
    });
    let (after, _) = run(root, json!({}));
    let edited = before["strikes"].as_array_mut().unwrap();
    let row = edited
        .iter_mut()
        .find(|row| row["owner"] == "sword")
        .unwrap();
    assert_eq!(row["strike"], "slash", "its first");
    row["window_ms"] = json!([120, 240]);
    assert_eq!(after, before, "that row and nothing else");

    let (omitted, _) = run(root, json!({ "strikes": false }));
    before.as_object_mut().unwrap().remove("strikes");
    assert_eq!(omitted, before);
}
