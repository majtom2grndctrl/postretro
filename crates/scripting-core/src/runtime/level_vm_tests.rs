//! A level VM built a unit at a time against one built whole, in both languages.

use std::collections::BTreeSet;
use std::path::Path;

use postretro_entities::ScriptCtx;

use super::*;
use crate::data_descriptors::LevelManifest;
use crate::primitives_registry::{ContextScope, PrimitiveRegistry};
use crate::quickjs::{SDK_PRELUDE_JS, evaluate_prelude};
use crate::runtime::ScriptRuntimeConfig;
#[cfg(debug_assertions)]
use crate::runtime::mod_root_test_fixtures::ModRoot;

fn runtime() -> ScriptRuntime {
    runtime_with(&ScriptRuntimeConfig::default())
}

/// One primitive, so that an install that is left out shows.
fn runtime_with(cfg: &ScriptRuntimeConfig) -> ScriptRuntime {
    let mut registry = PrimitiveRegistry::new();
    registry
        .register("sayFour", || -> Result<i32, ScriptError> { Ok(4) })
        .scope(ContextScope::Both)
        .finish();
    ScriptRuntime::new(&registry, cfg, &ScriptCtx::new()).unwrap()
}

fn script(name: &str, source: &str) -> DataScriptSection {
    DataScriptSection {
        compiled_bytes: source.as_bytes().to_vec(),
        source_path: name.to_owned(),
    }
}

/// The VM for `section`, built as a held level's is: a unit at a time, another
/// level's going up between them.
fn built_in_units(runtime: &ScriptRuntime, section: &DataScriptSection) -> LevelScriptVm {
    let mut vm = LevelScriptVm::for_script(section, Path::new(""));
    let mut other = LevelScriptVm::for_script(section, Path::new(""));
    while !vm.is_built() {
        runtime.build_level_vm_unit(&mut vm);
        runtime.build_level_vm_unit(&mut other);
    }
    vm
}

/// `section` run whole, then in a VM built in units.
fn both_ways(section: &DataScriptSection) -> [Result<LevelManifest, String>; 2] {
    let runtime = runtime();
    let whole = LevelScriptVm::for_script(section, Path::new(""));
    let units = built_in_units(&runtime, section);
    [whole, units].map(|vm| {
        let ran = runtime.run_level_script(vm, section);
        ran.map_err(|error| error.to_string())
    })
}

/// What a script that only throws said, both ways.
fn said_both_ways(section: &DataScriptSection) -> String {
    let [whole, units] = both_ways(section).map(|ran| ran.expect_err("the script throws"));
    assert_eq!(whole, units);
    units
}

#[test]
fn a_script_makes_the_same_manifest_in_a_vm_built_in_units() {
    let js = r#"function setupLevel() {
        return { reactions: [defineReaction("hum", { primitive: "say", args: { n: sayFour() } })] };
    }"#;
    let luau = r#"function setupLevel()
        return { reactions = { defineReaction("hum", { primitive = "say", args = { n = sayFour() } }) } }
    end"#;
    for section in [script("a.js", js), script("a.luau", luau)] {
        let [whole, units] = both_ways(&section).map(Result::unwrap);
        assert_eq!(whole.reactions.len(), 1, "{}", section.source_path);
        assert_eq!(whole.reactions, units.reactions, "{}", section.source_path);
    }
}

#[test]
fn a_script_sees_the_same_globals_in_a_vm_built_in_units() {
    let js = r#"function setupLevel() {
        throw new Error(Object.getOwnPropertyNames(globalThis).sort().join(" "));
    }"#;
    let said = said_both_ways(&script("a.js", js));
    assert!(said.contains(" sayFour ") && said.contains(" defineReaction "));

    // Strict globals hide the rest of the table: ask for each by name.
    let luau = r#"function setupLevel()
        local seen = {}
        for _, name in { "sayFour", "defineReaction", "getMapEntities", "runtime", "print", "os" } do
            table.insert(seen, name .. ":" .. type(getfenv()[name]))
        end
        for _, name in { "postretro", "postretro/ui", "postretro/audio", "postretro/combat", "postretro/sky" } do
            for export in require(name) do
                table.insert(seen, name .. "/" .. export)
            end
        end
        table.sort(seen)
        error(table.concat(seen, " "))
    end"#;
    let said = said_both_ways(&script("a.luau", luau));
    assert!(said.contains("sayFour:function"), "{said}");
    assert!(said.contains("postretro/ui/Text"), "{said}");
}

#[test]
fn a_broken_script_fails_with_the_same_words_in_a_vm_built_in_units() {
    let breaks = [
        ("a.js", "function setupLevel( {"),
        ("a.js", "const nothing = 1;"),
        ("a.js", "function setupLevel() { return misspelled(); }"),
        (
            "a.js",
            "function setupLevel() { return defineAttackMode(); }",
        ),
        ("a.luau", "function setupLevel("),
        ("a.luau", "local nothing = 1"),
        ("a.luau", "function setupLevel() return misspelled end"),
        (
            "a.luau",
            "function setupLevel() return require('./absent') end",
        ),
        (
            "a.luau",
            "function setupLevel() sayFour = nil; _G.sayFour = nil end",
        ),
    ];
    for (name, source) in breaks {
        let [whole, units] = both_ways(&script(name, source)).map(|ran| ran.err());
        assert!(
            whole.is_some() && whole == units,
            "{source}: {whole:?}, {units:?}"
        );
    }
    let strict = said_both_ways(&script(
        "a.luau",
        "function setupLevel() return misspelled end",
    ));
    assert!(strict.contains("misspelled"), "{strict}");
}

// A mistake an SDK function finds names the SDK's file for the SDK's lines, so
// the author's own are told apart.
#[test]
fn a_throw_inside_the_sdk_names_the_sdks_file_in_its_stack() {
    let said = said_both_ways(&script(
        "a.js",
        "function setupLevel() { return defineSky(1); }",
    ));
    assert!(said.contains("postretro/sdk/prelude.js, piece "), "{said}");
}

// The limit is the runtime's, whichever VM of it asks.
#[test]
fn a_vm_built_in_units_has_the_same_memory_limit() {
    let hungry = script(
        "a.js",
        "function setupLevel() { const held = []; for (;;) held.push(new ArrayBuffer(1 << 20)); }",
    );
    let mut cfg = ScriptRuntimeConfig::default();
    cfg.quickjs.memory_limit_bytes = 32 << 20;
    let runtime = runtime_with(&cfg);
    let vm = built_in_units(&runtime, &hungry);
    let error = runtime.run_level_script(vm, &hungry).err().unwrap();
    assert!(error.to_string().contains("out of memory"), "{error}");
}

#[test]
fn two_levels_vms_share_nothing_a_script_changes() {
    let cases = [
        (
            "a.js",
            r#"globalThis.left = 1; Array.prototype.left = 1; runtime.left = 1;
               function setupLevel() { throw new Error("ran"); }"#,
            r#"function setupLevel() {
                throw new Error([typeof left, typeof [].left, typeof runtime.left].join(" "));
            }"#,
            "undefined undefined undefined",
        ),
        (
            "a.luau",
            r#"left = 1
               function setupLevel() error("ran") end"#,
            r#"function setupLevel()
                error(`finds it: {pcall(function() return left end)}`)
            end"#,
            "finds it: false",
        ),
    ];
    for (name, changes, asks, answer) in cases {
        let runtime = runtime();
        let [changes, asks] = [changes, asks].map(|source| script(name, source));
        // Both stand before either script runs, as a level held beside one does.
        let first = built_in_units(&runtime, &changes);
        let second = built_in_units(&runtime, &asks);
        let ran = runtime.run_level_script(first, &changes).err().unwrap();
        assert!(ran.to_string().contains("ran"), "{ran}");
        let said = runtime.run_level_script(second, &asks).err().unwrap();
        assert!(said.to_string().contains(answer), "{said}");
    }
}

// A script edited while a level is held: its VM read none of the mod's files yet.
#[cfg(debug_assertions)]
#[test]
fn a_module_edited_after_the_vm_was_built_is_read_as_it_stands() {
    let mod_root = ModRoot::with_script("shared.luau", "return 'before'");
    let module = mod_root.0.join("shared.luau");
    let section = script(
        "a.luau",
        "function setupLevel() error(require('./shared')) end",
    );
    let runtime = runtime();
    let mut vm = LevelScriptVm::for_script(&section, &mod_root.0);
    while !vm.is_built() {
        runtime.build_level_vm_unit(&mut vm);
    }
    std::fs::write(&module, "return 'after'").unwrap();
    let said = runtime.run_level_script(vm, &section).err().unwrap();
    assert!(said.to_string().contains("after"), "{said}");
}

#[test]
fn a_run_builds_only_what_its_vm_lacks() {
    let runtime = runtime();
    for name in ["a.js", "a.luau"] {
        let section = script(name, "");
        let root = Path::new("");
        let before = runtime.level_vm_units_built();
        runtime.run_data_script(&section, root);
        let whole = runtime.level_vm_units_built() - before;
        assert!(whole > 5, "{name} goes up in {whole} units");

        for ahead in [1, whole] {
            let mut vm = LevelScriptVm::for_script(&section, root);
            for _ in 0..ahead {
                assert!(!vm.is_built(), "{name}");
                runtime.build_level_vm_unit(&mut vm);
            }
            assert_eq!(vm.is_built(), ahead == whole, "{name}");
            let before = runtime.level_vm_units_built();
            runtime.run_data_script_in(Some(vm), &section, root);
            let built = runtime.level_vm_units_built() - before;
            assert_eq!(built, whole - ahead, "{name}, {ahead} ahead");
        }

        // One that could not run this script is not run in.
        let other = match name {
            "a.js" => "a.luau",
            _ => "a.js",
        };
        let vm = built_in_units(&runtime, &script(other, ""));
        let before = runtime.level_vm_units_built();
        runtime.run_data_script_in(Some(vm), &section, root);
        assert_eq!(runtime.level_vm_units_built() - before, whole, "{name}");
    }
}

/// Every name the prelude declares at its top level.
fn prelude_names() -> BTreeSet<&'static str> {
    let declared = SDK_PRELUDE_JS.lines().filter_map(|line| {
        let mut words = line.split([' ', '(', '=', ';']);
        let keyword = words.next()?;
        ["const", "let", "class", "function"]
            .contains(&keyword)
            .then(|| words.next())?
    });
    declared.collect()
}

// Cutting the script moves no name and calls nothing before it is there.
#[test]
fn the_quickjs_prelude_in_pieces_leaves_what_it_does_in_one_script() {
    let names = prelude_names();
    assert!(names.contains("defineReaction") && names.len() > 100);
    let report = format!(
        r#"[{}].map((is) => {{
            try {{
                const it = is();
                return typeof it === "object" ? JSON.stringify(it) : String(it);
            }} catch (error) {{ return "threw " + error; }}
        }}).concat(Object.getOwnPropertyNames(globalThis).sort()).join("\n")"#,
        names
            .iter()
            .map(|name| format!("() => {name}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let [cut, whole] = [true, false].map(|cut| {
        // One each: a runtime's first context has a global its others lack.
        let runtime = rquickjs::Runtime::new().unwrap();
        let ctx = JsContext::full(&runtime).unwrap();
        ctx.with(|ctx| {
            if cut {
                evaluate_prelude(&ctx).unwrap();
            } else {
                crate::game_state_refs::install_quickjs_bridge(&ctx).unwrap();
                ctx.eval::<(), _>(SDK_PRELUDE_JS).unwrap();
            }
            ctx.eval::<String, _>(report.as_str()).unwrap()
        })
    });
    assert!(!whole.contains("threw "), "{whole}");
    assert_eq!(cut, whole);
}
