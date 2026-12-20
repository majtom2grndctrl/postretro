#!/usr/bin/env python3
"""Recreate the temporary native S01 equipment-doc validation inputs.

This script only extracts current documentation fences, writes the temporary
project stubs/wrappers/bundles and emits the exact Rust harness text. Pass
--install-test to copy that harness into the crate's integration-test folder;
remove that temporary file after the focused cargo test.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import shutil
import subprocess

REPO = Path(__file__).resolve().parents[5]
DEFAULT_SCRATCH = Path("/private/tmp/s01-native-validation")

WEAPONS = '''import { activation, defineEntity } from "postretro";
const projectile = { speed: 20, radius: 0.1, lifetimeMs: 1000, visual: { body: { kind: "sprite", sprite: "fx/bolt.png" } } };
const weapon = (canonicalName: string) => defineEntity({ canonicalName, components: { weapon: { damage: 8, range: 48, resolution: "projectile", projectile, primary: { trigger: "press", recoveryMs: 240, steps: [activation.shot()] } } } });
export const rifle = weapon("rifle");
export const pistol = weapon("pistol");
'''

DEFENSES = '''import { defineDefenseLayer } from "postretro";
export const armor = defineDefenseLayer();
'''

NATIVE_TEST = r'''use std::path::Path;

use postretro_scripting_core::ctx::ScriptCtx;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};

fn load(root_var: &str) -> postretro_scripting_core::runtime::ModManifestResult {
    let root = std::env::var(root_var).expect("test root env var");
    let ctx = ScriptCtx::new();
    let primitives = PrimitiveRegistry::new();
    let mut runtime = ScriptRuntime::new(
        &primitives,
        &ScriptRuntimeConfig {
            skip_identity_enforcement: true,
            ..Default::default()
        },
        &ctx,
    )
    .unwrap();
    runtime.run_mod_init(Path::new(&root)).unwrap();
    runtime.mod_manifest().unwrap().clone()
}

fn entity<'a>(manifest: &'a postretro_scripting_core::runtime::ModManifestResult, name: &str) -> &'a postretro_scripting_core::data_descriptors::EntityTypeDescriptor {
    manifest.entities.iter().find(|entity| entity.canonical_name.as_deref() == Some(name)).unwrap_or_else(|| panic!("missing entity {name}; got {:?}", manifest.entities.iter().map(|e| e.canonical_name.as_deref()).collect::<Vec<_>>()))
}

#[test]
fn complete_documentation_equipment_examples_initialize_natively() {
    let reference = load("S01_REFERENCE_ROOT");
    assert_eq!(reference.id, "s01.reference");
    for name in ["rifle", "pistol", "grunt"] { entity(&reference, name); }
    let grunt = entity(&reference, "grunt");
    let choices = grunt.equipment.as_ref().unwrap();
    assert_eq!(choices.len(), 3);
    assert_eq!(choices[0].set.name, "rifleKit");
    assert_eq!(choices[1].set.name, "patrolKit");
    assert_eq!(choices[1].set.wield.as_deref(), Some("pistol"));
    assert_eq!(choices[1].set.gear, ["visor"]);
    assert_eq!(choices[1].set.layers[0].layer, "armor");
    assert_eq!(choices[1].set.layers[0].capacity, 40.0);
    assert_eq!(choices[2].set.name, "unarmedKit");

    let mounts = load("S01_MOUNTS_ROOT");
    assert_eq!(mounts.id, "s01.mounts");
    for name in ["rifle", "pistol", "trooper"] { entity(&mounts, name); }
    let trooper = entity(&mounts, "trooper");
    assert_eq!(trooper.equipment.as_ref().unwrap()[0].set.name, "trooperKit");
    assert_eq!(trooper.equipment.as_ref().unwrap()[0].set.weapons, ["rifle", "pistol"]);
    assert_eq!(trooper.equipment.as_ref().unwrap()[0].set.gear, ["visor"]);
}
'''


def extract_fence(doc: Path, heading: str) -> str:
    text = doc.read_text()
    start = text.index(heading)
    fence = text.index("```typescript", start) + len("```typescript")
    end = text.index("```", fence)
    return text[fence:end].strip() + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", type=Path, default=DEFAULT_SCRATCH)
    parser.add_argument("--install-test", action="store_true", help="copy the harness to crates/scripting-core/tests")
    parser.add_argument("--bundle", action="store_true", help="run existing target/debug/scripts-build on both entries")
    args = parser.parse_args()

    scratch = args.scratch.resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    snippets = {
        "reference": extract_fence(REPO / "docs/scripting-reference.md", "## NPC equipment sets"),
        "mounts": extract_fence(REPO / "docs/weapon-mounts.md", "## NPCs carry weapons the same way"),
    }
    registrations = {
        "reference": '\nimport { defineMod } from "postretro";\nexport default defineMod({ name: "S01 reference", id: "s01.reference", version: "1", defenseLayers: [armor], reactions: [rearm], entities: [rifle, pistol, grunt] });\n',
        "mounts": '\nimport { defineMod } from "postretro";\nexport default defineMod({ name: "S01 mounts", id: "s01.mounts", version: "1", entities: [rifle, pistol, trooper] });\n',
    }
    for name in ("reference", "mounts"):
        project = scratch / name
        project.mkdir(exist_ok=True)
        (project / "example.ts").write_text(snippets[name] + registrations[name])
        (project / "weapons.ts").write_text(WEAPONS)
        if name == "reference":
            (project / "defenses.ts").write_text(DEFENSES)
        if args.bundle:
            compiler = REPO / "target/debug/scripts-build"
            subprocess.run([str(compiler), "--in", str(project / "example.ts"), "--out", str(project / "start-script.js")], cwd=REPO, check=True)
        runtime_root = scratch / f"{name}-root"
        runtime_root.mkdir(exist_ok=True)
        bundled = project / "start-script.js"
        if bundled.exists():
            shutil.copyfile(bundled, runtime_root / "start-script.js")
    (scratch / "native_s01_equipment_docs.rs").write_text(NATIVE_TEST)
    if args.install_test:
        test_path = REPO / "crates/scripting-core/tests/native_s01_equipment_docs.rs"
        test_path.parent.mkdir(exist_ok=True)
        test_path.write_text(NATIVE_TEST)
        print(f"Installed temporary harness: {test_path}")
    print(f"Recreated temporary inputs under {scratch}")
    print(f"Exact native harness: {scratch / 'native_s01_equipment_docs.rs'}")
    if args.bundle:
        print("Bundled JavaScript into each project root's start-script.js")


if __name__ == "__main__":
    main()
