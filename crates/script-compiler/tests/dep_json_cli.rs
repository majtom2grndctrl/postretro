// CLI integration tests for script dependency reporting and dev HUD bundling.
// See: context/lib/scripting.md

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use postretro_level_format::light_membership::{
    LightComponentSnapshot, LightMembershipManifest, LightTable, LightTableLight,
};

fn unique_tempdir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "postretro-script-compiler-cli-{label}-{nanos}-{n}-{}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create tempdir");
    dir
}

fn write_sdk_hud_fixture(dir: &std::path::Path) -> PathBuf {
    let entry = dir.join("start-script.ts");
    fs::write(
        &entry,
        r#"
import {
  Bar,
  Text,
  Tree,
  VStack,
  bindState,
  getGameState,
} from "postretro";

function buildHud() {
  const { player } = getGameState();
  return {
    uiTrees: [
      {
        name: "hud",
        tree: Tree(
          { anchor: "bottomLeft", offset: [24.0, -24.0] },
          VStack(
            { gap: 6.0, padding: 14.0, align: "stretch", fill: "hud.panel" },
            [
              Text({
                content: "HP --",
                color: "hud.text",
                fontSize: 24.0,
                bind: bindState(player.health, { format: "HP {}" }),
              }),
              Bar({
                bind: bindState(player.health, {
                  tween: { durationMs: 180.0, easing: "easeOut" },
                }),
                max: player.maxHealth,
                fill: "ok",
                background: "hud.health.background",
                styleRanges: {
                  max: 1.0,
                  entries: [
                    { upTo: 0.25, color: "critical" },
                    { upTo: 0.5, color: "warning" },
                    { color: "ok" },
                  ],
                },
              }),
            ],
          ),
        ),
        alwaysOn: true,
      },
      {
        name: "hud.reticle",
        tree: Tree(
          { anchor: "center", offset: [0.0, 0.0] },
          Text({ content: "+", font: "mono" }),
        ),
        alwaysOn: true,
      },
    ],
    theme: {
      colors: {
        "hud.panel": [0.018, 0.026, 0.039, 0.82],
        "hud.health.background": [0.035, 0.045, 0.060, 1.0],
        "hud.text": [0.82, 0.95, 0.98, 1.0],
        critical: [0.86, 0.06, 0.12, 1.0],
        warning: [0.95, 0.62, 0.12, 1.0],
        ok: [0.12, 0.72, 0.40, 1.0],
      },
      fonts: { mono: "JetBrains Mono" },
      spacing: {},
    },
  };
}

const hud = buildHud();

export default defineMod({
  name: "hud-fixture",
  uiTrees: hud.uiTrees,
  theme: hud.theme,
  entities: [],
});
"#,
    )
    .expect("write SDK HUD fixture");
    entry
}

#[test]
fn dep_json_stdout_is_single_dependency_report() {
    let dir = unique_tempdir("dep-json");
    let entry = dir.join("entry.ts");
    let dep = dir.join("dep.ts");
    let output = dir.join("entry.js");

    fs::write(&dep, "export const value: number = 42;\n").unwrap();
    fs::write(
        &entry,
        r#"
        import { value } from "./dep";
        const doubled = value * 2;
        "#,
    )
    .unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_scripts-build"))
        .arg("--in")
        .arg(&entry)
        .arg("--out")
        .arg(&output)
        .arg("--dep-json")
        .output()
        .expect("run scripts-build");

    assert!(
        result.status.success(),
        "scripts-build failed: stderr={}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).trim().is_empty(),
        "success should not emit human diagnostics to stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );

    let stdout = String::from_utf8(result.stdout).expect("stdout is utf-8");
    let report: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("stdout should be exactly one JSON object");
    assert!(
        report.is_object(),
        "dep-json stdout must be an object: {stdout}"
    );
    assert_eq!(stdout.trim(), serde_json::to_string(&report).unwrap());

    assert_eq!(
        report["entry"],
        fs::canonicalize(&entry).unwrap().to_string_lossy().as_ref()
    );
    assert_eq!(
        report["output"],
        fs::canonicalize(&output)
            .unwrap()
            .to_string_lossy()
            .as_ref()
    );

    let expected_deps = vec![
        fs::canonicalize(&dep)
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        fs::canonicalize(&entry)
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    ];
    assert_eq!(
        report["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        expected_deps
    );
    assert!(output.is_file(), "bundled output should still be written");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sdk_hud_fixture_bundles_without_generated_sibling() {
    let dir = unique_tempdir("sdk-hud");
    let output = dir.join("start-script.js");
    let entry = write_sdk_hud_fixture(&dir);
    let generated_sibling = dir.join("start-script.generated.js");

    let result = Command::new(env!("CARGO_BIN_EXE_scripts-build"))
        .arg("--in")
        .arg(&entry)
        .arg("--out")
        .arg(&output)
        .output()
        .expect("run scripts-build");

    assert!(
        result.status.success(),
        "scripts-build failed: stderr={}",
        String::from_utf8_lossy(&result.stderr)
    );

    let bundled = fs::read_to_string(&output).expect("bundled output exists");
    assert!(
        bundled.contains("getGameState"),
        "HUD builder obtains engine refs through getGameState: {bundled}",
    );
    assert!(
        bundled.contains("hud.reticle"),
        "reticle registration is bundled from the HUD fixture: {bundled}",
    );
    for removed in ["postretro/game-state", "player.ammo", "intro.flashColor"] {
        assert!(
            !bundled.contains(removed),
            "HUD bundle must not reference legacy surface {removed:?}: {bundled}",
        );
    }
    assert!(
        !generated_sibling.exists(),
        "compiler fixture writes only to the requested temp output",
    );

    let _ = fs::remove_dir_all(&dir);
}

fn write_light_table(path: &std::path::Path) {
    let table = LightTable::new(vec![LightTableLight {
        index: 4,
        tags: vec!["arena".to_string()],
        position: [1.0, 2.0, 3.0],
        is_dynamic: false,
        component: LightComponentSnapshot {
            origin: [1.0, 2.0, 3.0],
            light_type: "Point".to_string(),
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: "InverseSquared".to_string(),
            falloff_range: 8.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            is_dynamic: false,
            animated_slot: None,
            animation: None,
        },
        map_group: None,
    }]);
    fs::write(path, serde_json::to_vec(&table).unwrap()).expect("write light table");
}

#[test]
fn manifest_flags_require_a_pair_and_compile_only_mode_stays_sidecar_free() {
    let dir = unique_tempdir("manifest-cli-pair");
    let entry = dir.join("data.ts");
    let output = dir.join("data.js");
    let table = dir.join("lights.json");
    let manifest = dir.join("membership.json");
    fs::write(&entry, "const value: number = 42;\n").expect("write source");
    write_light_table(&table);

    let compile_only = Command::new(env!("CARGO_BIN_EXE_scripts-build"))
        .arg("--in")
        .arg(&entry)
        .arg("--out")
        .arg(&output)
        .output()
        .expect("run compile-only mode");
    assert!(compile_only.status.success(), "{compile_only:?}");
    assert!(output.is_file(), "compile-only mode writes script output");
    assert!(
        !manifest.exists(),
        "compile-only mode must not infer a sidecar path"
    );

    let missing_manifest = Command::new(env!("CARGO_BIN_EXE_scripts-build"))
        .arg("--in")
        .arg(&entry)
        .arg("--out")
        .arg(&output)
        .arg("--light-table")
        .arg(&table)
        .output()
        .expect("run invalid one-sided flags");
    assert!(!missing_manifest.status.success());
    assert!(
        String::from_utf8_lossy(&missing_manifest.stderr).contains("must be supplied together"),
        "stderr={}",
        String::from_utf8_lossy(&missing_manifest.stderr)
    );

    let missing_table = Command::new(env!("CARGO_BIN_EXE_scripts-build"))
        .arg("--in")
        .arg(&entry)
        .arg("--out")
        .arg(&output)
        .arg("--manifest-out")
        .arg(&manifest)
        .output()
        .expect("run invalid one-sided flags");
    assert!(!missing_table.status.success());
    assert!(
        String::from_utf8_lossy(&missing_table.stderr).contains("must be supplied together"),
        "stderr={}",
        String::from_utf8_lossy(&missing_table.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn manifest_flags_emit_resolved_typescript_membership() {
    let dir = unique_tempdir("manifest-cli-membership");
    let entry = dir.join("data.ts");
    fs::write(
        &entry,
        r#"
        import { defineReaction, getMapEntities } from "postretro";
        export function setupLevel() {
          const light = getMapEntities("light", { tag: "arena" })[0];
          return { reactions: [
            defineReaction("levelLoad", { sequence: light.pulse({ min: 0.2, max: 1.0, periodMs: 500 }) }),
          ] };
        }
        "#,
    )
    .expect("write source");
    let result = run_membership_build(&entry);
    assert!(
        result.status.success(),
        "scripts-build failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let sidecar: LightMembershipManifest =
        serde_json::from_slice(&fs::read(dir.join("membership.json")).expect("read manifest"))
            .expect("parse manifest");
    assert_eq!(sidecar.version, LightMembershipManifest::VERSION);
    assert_eq!(sidecar.lights.len(), 1);
    assert_eq!(sidecar.lights[0].index, 4);
    assert_eq!(sidecar.lights[0].start_active, Some(true));
    assert!(sidecar.stubbed_primitives.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

fn run_membership_build(entry: &std::path::Path) -> std::process::Output {
    let dir = entry.parent().expect("entry directory");
    let table = dir.join("lights.json");
    write_light_table(&table);
    Command::new(env!("CARGO_BIN_EXE_scripts-build"))
        .arg("--in")
        .arg(entry)
        .arg("--out")
        .arg(dir.join("data.js"))
        .arg("--light-table")
        .arg(&table)
        .arg("--manifest-out")
        .arg(dir.join("membership.json"))
        .output()
        .expect("run scripts-build manifest mode")
}

// Regression: publishing the entry overwrote the imported `setupLevel`, causing recursion.
#[test]
fn manifest_build_calls_aliased_setup_level_import() {
    let dir = unique_tempdir("manifest-cli-setup-alias");
    fs::write(
        dir.join("base.ts"),
        r#"
        import { defineReaction, getMapEntities } from "postretro";
        export function setupLevel(ctx: { animate?: boolean }) {
          if (!ctx.animate) return { reactions: [] };
          const light = getMapEntities("light", { tag: "arena" })[0];
          return { reactions: [
            defineReaction("levelLoad", { sequence: light.pulse({ min: 0.2, max: 1.0, periodMs: 500 }) }),
          ] };
        }
        "#,
    )
    .expect("write imported module");
    let entry = dir.join("derived.ts");
    fs::write(
        &entry,
        r#"
        import { setupLevel as setupBase } from "./base";
        export function setupLevel(ctx: { animate?: boolean }) {
          ctx.animate = true;
          return setupBase(ctx);
        }
        "#,
    )
    .expect("write level entry");

    let result = run_membership_build(&entry);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let sidecar: LightMembershipManifest =
        serde_json::from_slice(&fs::read(dir.join("membership.json")).expect("read manifest"))
            .expect("parse manifest");
    assert_eq!(sidecar.lights.len(), 1);
    assert_eq!(sidecar.lights[0].index, 4);
    let _ = fs::remove_dir_all(&dir);
}

// Regression: an infinitely recursive `setupLevel` overflowed the native stack.
#[test]
fn manifest_build_reports_recursive_script_with_source_name() {
    let dir = unique_tempdir("manifest-cli-recursion");
    let entry = dir.join("recursive.ts");
    fs::write(
        &entry,
        "export function setupLevel(ctx: unknown) { return setupLevel(ctx); }",
    )
    .expect("write recursive entry");

    let result = run_membership_build(&entry);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("recursive.ts"), "{stderr}");
    assert!(stderr.contains("setupLevel threw"), "{stderr}");
    assert!(
        stderr.contains("Maximum call stack size exceeded"),
        "{stderr}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn manifest_build_allows_ordinary_recursion() {
    let dir = unique_tempdir("manifest-cli-bounded-recursion");
    let entry = dir.join("nested.ts");
    fs::write(
        &entry,
        r#"
        function f(n: number): unknown { return n ? f(n - 1) : { reactions: [] }; }
        export function setupLevel() { return f(40); }
        "#,
    )
    .expect("write nested entry");

    let result = run_membership_build(&entry);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).expect("create copy destination");
    for entry in fs::read_dir(from).expect("read copy source") {
        let entry = entry.expect("read copy entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("stat copy entry").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

// A downloaded SDK bundle runs on a machine without the checkout it was built
// from, so a TypeScript data script's prelude must come from the `sdk/lib/`
// beside the binary (or `--sdk-root`), never from a path baked at build time.
// The first run is the one that tells: with nothing beside it, a binary that
// still reads its build checkout would succeed here.
#[test]
fn a_relocated_scripts_build_reads_the_prelude_beside_it() {
    let bundle = unique_tempdir("manifest-cli-relocated");
    let bin = bundle.join("bin");
    fs::create_dir_all(&bin).expect("create bin");
    let binary = bin.join(
        std::path::Path::new(env!("CARGO_BIN_EXE_scripts-build"))
            .file_name()
            .expect("binary has a file name"),
    );
    fs::copy(env!("CARGO_BIN_EXE_scripts-build"), &binary).expect("copy scripts-build");

    let project = unique_tempdir("manifest-cli-relocated-project");
    let entry = project.join("data.ts");
    let table = project.join("lights.json");
    fs::write(
        &entry,
        r#"
        import { defineReaction, getMapEntities } from "postretro";
        export function setupLevel() {
          const light = getMapEntities("light", { tag: "arena" })[0];
          return { reactions: [
            defineReaction("levelLoad", { sequence: light.pulse({ min: 0.2, max: 1.0, periodMs: 500 }) }),
          ] };
        }
        "#,
    )
    .expect("write source");
    write_light_table(&table);
    let checkout_sdk_lib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/lib");

    let run = |sdk_root: Option<&std::path::Path>| {
        let mut command = Command::new(&binary);
        command
            .arg("--in")
            .arg(&entry)
            .arg("--out")
            .arg(project.join("data.js"))
            .arg("--light-table")
            .arg(&table)
            .arg("--manifest-out")
            .arg(project.join("membership.json"));
        if let Some(sdk_root) = sdk_root {
            command.arg("--sdk-root").arg(sdk_root);
        }
        command.output().expect("run relocated scripts-build")
    };

    // A Luau script runs no prelude, so it needs nothing beside the binary.
    let luau_entry = project.join("data.luau");
    fs::write(
        &luau_entry,
        r#"
        function setupLevel(_)
          local light = getMapEntities("light", { tag = "arena" })[1]
          return { reactions = {
            defineReaction("levelLoad", { sequence = light:pulse({ min = 0.2, max = 1.0, periodMs = 500 }) }),
          } }
        end
        "#,
    )
    .expect("write Luau source");
    let luau = Command::new(&binary)
        .arg("--in")
        .arg(&luau_entry)
        .arg("--out")
        .arg(project.join("data-luau.out"))
        .arg("--light-table")
        .arg(&table)
        .arg("--manifest-out")
        .arg(project.join("membership-luau.json"))
        .output()
        .expect("run relocated scripts-build on Luau");
    assert!(
        luau.status.success(),
        "a Luau data script needs no sdk/lib: {}",
        String::from_utf8_lossy(&luau.stderr)
    );

    let alone = run(None);
    assert!(
        !alone.status.success(),
        "with no sdk/lib beside it, scripts-build must not find a prelude"
    );
    assert!(
        String::from_utf8_lossy(&alone.stderr).contains("--sdk-root"),
        "stderr={}",
        String::from_utf8_lossy(&alone.stderr)
    );

    let named = run(Some(&checkout_sdk_lib));
    assert!(
        named.status.success(),
        "an explicit --sdk-root is read: {}",
        String::from_utf8_lossy(&named.stderr)
    );

    copy_tree(&checkout_sdk_lib, &bundle.join("sdk").join("lib"));
    let bundled = run(None);
    assert!(
        bundled.status.success(),
        "the bundle's own sdk/lib is read: {}",
        String::from_utf8_lossy(&bundled.stderr)
    );
    let sidecar: LightMembershipManifest =
        serde_json::from_slice(&fs::read(project.join("membership.json")).expect("read manifest"))
            .expect("parse manifest");
    assert_eq!(sidecar.lights[0].start_active, Some(true));

    let _ = fs::remove_dir_all(&bundle);
    let _ = fs::remove_dir_all(&project);
}

// A level script that indexes trigger and spawner members evaluates through
// the CLI when the light-table file carries `mapMembers`, and its light
// records match the light-only script's exactly.
#[test]
fn manifest_flags_answer_member_queries_from_the_map_member_table() {
    let dir = unique_tempdir("manifest-cli-members");
    let table = dir.join("lights.json");
    write_light_table(&table);
    let mut document: serde_json::Value =
        serde_json::from_slice(&fs::read(&table).expect("read light table")).expect("parse");
    document["mapMembers"] = serde_json::json!([
        { "kind": "trigger_volume", "tags": ["plate"], "position": [1, 2, 3] },
        { "kind": "spawner", "tags": ["closet"], "position": [4, 5, 6], "spawnedTags": ["wave_1"] },
    ]);
    fs::write(&table, serde_json::to_vec(&document).unwrap()).expect("write member table");

    let run = |name: &str, source: &str| -> LightMembershipManifest {
        let entry = dir.join(format!("{name}.ts"));
        let output = dir.join(format!("{name}.js"));
        let manifest = dir.join(format!("{name}.membership.json"));
        fs::write(&entry, source).expect("write source");
        let result = Command::new(env!("CARGO_BIN_EXE_scripts-build"))
            .arg("--in")
            .arg(&entry)
            .arg("--out")
            .arg(&output)
            .arg("--light-table")
            .arg(&table)
            .arg("--manifest-out")
            .arg(&manifest)
            .output()
            .expect("run scripts-build manifest mode");
        assert!(
            result.status.success(),
            "scripts-build failed for {name}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice(&fs::read(&manifest).expect("read manifest"))
            .expect("parse manifest")
    };

    let baseline = run(
        "lights",
        r#"
        import { defineReaction, getMapEntities } from "postretro";
        export function setupLevel() {
          const light = getMapEntities("light", { tag: "arena" })[0];
          return { reactions: [
            defineReaction("levelLoad", { sequence: light.pulse({ min: 0.2, max: 1.0, periodMs: 500 }) }),
          ] };
        }
        "#,
    );
    let members = run(
        "members",
        r#"
        import { defineReaction, getMapEntities } from "postretro";
        export function setupLevel() {
          const light = getMapEntities("light", { tag: "arena" })[0];
          const bind = getMapEntities("trigger", { tag: "plate" })[0].on("enter", ["levelLoad"]);
          const [closet] = getMapEntities("spawner", { tag: "closet" });
          return {
            reactions: [
              defineReaction("levelLoad", { sequence: [
                ...light.pulse({ min: 0.2, max: 1.0, periodMs: 500 }),
                ...closet.fire(),
              ] }),
            ],
            triggerEvents: [bind],
          };
        }
        "#,
    );
    assert_eq!(baseline.lights.len(), 1);
    assert_eq!(members.lights, baseline.lights);
    assert!(members.stubbed_primitives.is_empty());

    let _ = fs::remove_dir_all(&dir);
}
