// The engine's read of a sky module against the build's, and what a level script
// that imports a sky does in the engine's VMs.
// See: context/lib/scripting.md §2 (Sky declarations)

use std::fs;
use std::sync::atomic::AtomicUsize;

use postretro_script_compiler::sky_document::evaluate_sky_document;
use serde_json::{Value, json};

use super::*;
use crate::luau::build_lua_state;
use crate::watcher::run_ts_compiler;

struct Mod(PathBuf);

impl Mod {
    fn new(files: &[(&str, &str)]) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("postretro-sky-module-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Self(root)
    }
}

impl Drop for Mod {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sdk() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk")
}

fn example(language: &str) -> PathBuf {
    match language {
        "ts" => sdk().join("type-tests/sky"),
        _ => sdk().join("type-tests/luau/sky"),
    }
}

fn compiler() -> TsCompilerPath {
    TsCompilerPath::ScriptsBuildOnPath(postretro_test_built_binary::built_binary("scripts-build"))
}

fn engine_read(mod_root: &Path) -> SkyModuleRead {
    evaluate_sky_module_with(mod_root, Some(&compiler()))
        .unwrap_or_else(|error| panic!("{error}"))
        .expect("the mod has a sky module")
}

fn build_read(mod_root: &Path) -> SkyDocument {
    let mut entry = sky_module(mod_root).unwrap().expect("a sky module");
    if entry.extension().is_some_and(|ext| ext == "ts") {
        entry = entry.canonicalize().unwrap();
    }
    let text = evaluate_sky_document(&entry, mod_root, Some(&sdk().join("lib")))
        .unwrap_or_else(|error| panic!("{error:#}"));
    SkyDocument::from_json(&text).unwrap()
}

/// Clock and random numbers in the data, a layer that throws, one with no name,
/// and the empty and nested lists the two languages spell differently.
const AWKWARD_TS: &str = r#"
    import { defineSky, defineSkyControl, defineSkyLayer, drivenBy, overheadLayer } from "postretro/sky";
    const power = defineSkyControl({ start: 0.1 });
    const broken = defineSkyLayer(() => { throw "gone"; });
    const deck = defineSkyLayer(() => [overheadLayer({ image: "skies/a", height: 1 + Math.random(), texel: 1 / 3,
      speed: Date.now(), glow: [] as any, visible: drivenBy(power) }), []]);
    const rooftop = defineSky({
      zenith: [Math.random(), 0 / 0, 1e-7], horizon: [0, -0, 1e21], wind: new Date().getTime(),
      moon: { angles: [-40, 200, 0], color: [0.1, 0.16, 0.17] },
      cityGlow: { color: [0.62, 0.2, 0.075], strength: drivenBy(power, { from: 0.14, to: 1 }) },
      layers: [deck(), broken(), defineSkyLayer(() => overheadLayer({ image: "skies/b", height: 2, texel: 2 }))()],
    });
    export default [rooftop];
"#;

const AWKWARD_LUAU: &str = r#"
    local Sky = require("postretro/sky")
    local power = Sky.defineSkyControl("power", { start = 0.1 })
    local broken = Sky.defineSkyLayer("broken", function() error("gone") end)
    local deck = Sky.defineSkyLayer("deck", function()
      return { Sky.overheadLayer({ image = "skies/a", height = 1 + math.random(), texel = 1 / 3,
        speed = os.time(), glow = {}, visible = Sky.drivenBy(power) }), {} }
    end)
    return { Sky.defineSky("rooftop", {
      zenith = { math.random(), 0 / 0, 1e-7 }, horizon = { 0, -0, 1e21 }, wind = os.clock(),
      moon = { angles = { -40, 200, 0 }, color = { 0.1, 0.16, 0.17 } },
      cityGlow = { color = { 0.62, 0.2, 0.075 }, strength = Sky.drivenBy(power, { from = 0.14, to = 1 }) },
      layers = { deck(), broken(), Sky.defineSkyLayer(function()
        return Sky.overheadLayer({ image = "skies/b", height = 2, texel = 2 })
      end)() },
    }) }
"#;

#[test]
fn one_sky_module_gives_the_build_and_the_engine_the_same_document() {
    let awkward = [
        Mod::new(&[("skies.ts", AWKWARD_TS)]),
        Mod::new(&[("skies.luau", AWKWARD_LUAU)]),
    ];
    let roots = [example("ts"), example("luau")];
    for root in roots.iter().chain(awkward.iter().map(|held| &held.0)) {
        let engine = engine_read(root);
        assert!(engine.document.lists("rooftop"), "{}", root.display());
        assert_eq!(engine.document, build_read(root), "{}", root.display());
        assert_eq!(engine.document, engine_read(root).document, "read twice");
    }
}

#[test]
fn the_engines_read_names_every_file_it_came_from() {
    for (language, extension) in [("ts", "ts"), ("luau", "luau")] {
        let dependencies = engine_read(&example(language)).dependencies;
        for file in ["skies", "skies/rooftop", "skies/layers", "skies/tokens"] {
            let wanted = example(language)
                .join(format!("{file}.{extension}"))
                .canonicalize()
                .unwrap();
            assert!(
                dependencies
                    .iter()
                    .any(|path| path.canonicalize().unwrap() == wanted),
                "{language}: {file} is not in {dependencies:?}"
            );
        }
    }
}

#[test]
fn a_mod_with_no_sky_module_reads_as_none_and_one_with_two_is_refused() {
    let none = Mod::new(&[]);
    assert!(evaluate_sky_module_with(&none.0, None).unwrap().is_none());

    let two = Mod::new(&[("skies.ts", ""), ("skies.luau", "")]);
    let error = evaluate_sky_module_with(&two.0, None).unwrap_err();
    assert!(error.to_string().contains("both"), "{error}");
}

/// `setupLevel`'s manifest, as the engine's VMs run the script at `script`.
fn level_manifest(mod_root: &Path, script: &str) -> Value {
    let path = mod_root.join(script);
    let text = if script.ends_with(".luau") {
        let lua = build_lua_state(&[], None, Some(mod_root)).unwrap();
        let encode: LuaFunction = lua.load(LUAU_JSON_ENCODE).eval().unwrap();
        lua.load(fs::read_to_string(&path).unwrap())
            .exec()
            .unwrap_or_else(|error| panic!("{script}: {error}"));
        let setup: LuaFunction = lua.globals().get("setupLevel").unwrap();
        let returned: LuaValue = setup.call(()).unwrap();
        encode.call::<String>(returned).unwrap()
    } else {
        let out = Mod::new(&[]);
        let js = out.0.join("level.js");
        run_ts_compiler(&compiler(), &path, &js).unwrap();
        let source = fs::read_to_string(&js).unwrap();
        let runtime = JsRuntime::new().unwrap();
        JsContext::full(&runtime).unwrap().with(|ctx| {
            evaluate_prelude(&ctx).unwrap();
            ctx.eval::<(), _>(source)
                .catch(&ctx)
                .unwrap_or_else(|error| panic!("{script}: {error}"));
            ctx.eval::<String, _>("JSON.stringify(setupLevel({}))")
                .catch(&ctx)
                .unwrap_or_else(|error| panic!("{script}: {error}"))
        })
    };
    serde_json::from_str(&text).unwrap()
}

/// The `args` of every `primitive` step under `value`, in order.
fn steps<'a>(value: &'a Value, primitive: &str, found: &mut Vec<&'a Value>) {
    match value {
        Value::Array(list) => list.iter().for_each(|held| steps(held, primitive, found)),
        Value::Object(fields) => {
            if fields.get("primitive").and_then(Value::as_str) == Some(primitive) {
                found.push(&value["args"]);
            }
            fields
                .values()
                .for_each(|held| steps(held, primitive, found));
        }
        _ => {}
    }
}

#[test]
fn the_example_level_script_moves_the_controls_in_both_runtimes() {
    for language in ["ts", "luau"] {
        let manifest = level_manifest(&example(language), &format!("maps/rooftop.{language}"));
        assert_eq!(manifest["reactions"].as_array().unwrap().len(), 3);
        let mut sets = Vec::new();
        steps(&manifest, "setSkyControl", &mut sets);
        let set = |control: &str, value: u32, period: u32| json!({ "control": control, "value": value, "periodMs": period });
        assert_eq!(
            sets,
            [
                &set("power", 0, 6000),
                &set("tower", 0, 4000),
                &set("dust", 1, 4000),
                &set("clouds", 0, 10000),
                &set("dust", 0, 8000),
            ],
            "{language}"
        );
        let mut plays = Vec::new();
        steps(&manifest, "playSkyControl", &mut plays);
        assert_eq!(
            plays,
            [&json!({ "control": "strike", "periodMs": 400 })],
            "{language}"
        );
    }
}

#[test]
fn a_level_script_that_imports_a_sky_with_a_broken_layer_keeps_its_reactions() {
    let ts = Mod::new(&[
        (
            "sky.ts",
            r#"
            import { defineSky, defineSkyControl, defineSkyLayer, drivenBy } from "postretro/sky";
            export const power = defineSkyControl();
            const broken = defineSkyLayer(() => drivenBy((undefined as any).control) as any);
            export const rooftop = defineSky({ layers: [broken()] } as any);
            "#,
        ),
        (
            "level.ts",
            r#"
            import { defineReaction } from "postretro";
            import { power, rooftop } from "./sky";
            export function setupLevel(_ctx: unknown) {
              return { reactions: [defineReaction(rooftop.name, power.set(0))] };
            }
            "#,
        ),
    ]);
    let luau = Mod::new(&[
        (
            "sky.luau",
            r#"
            local Sky = require("postretro/sky")
            local power = Sky.defineSkyControl("power")
            local broken = Sky.defineSkyLayer("broken", function()
              local nothing: any = nil
              return nothing.control
            end)
            return { power = power, rooftop = Sky.defineSky("rooftop", { layers = { broken() } }) }
            "#,
        ),
        (
            "level.luau",
            r#"
            local defineReaction = require("postretro").defineReaction
            local sky = require("sky")
            function setupLevel(_ctx)
              return { reactions = { defineReaction(sky.rooftop.name, sky.power.set(0)) } }
            end
            "#,
        ),
    ]);
    for (root, script) in [(&ts, "level.ts"), (&luau, "level.luau")] {
        let manifest = level_manifest(&root.0, script);
        assert_eq!(
            manifest["reactions"].as_array().unwrap().len(),
            1,
            "{script}"
        );
        assert_eq!(manifest["reactions"][0]["name"], "rooftop", "{script}");
        let mut sets = Vec::new();
        steps(&manifest, "setSkyControl", &mut sets);
        assert_eq!(
            sets,
            [&json!({ "control": "power", "value": 0 })],
            "{script}"
        );
    }
}

// Regression: the QuickJS default stack limit is the whole Windows main-thread
// stack, so the engine overflowed before the module could throw. The thread here
// has what the engine leaves of it.
#[test]
fn a_module_that_calls_itself_without_end_throws() {
    let root = Mod::new(&[(
        "skies.ts",
        "function f(): any { return f(); } export default [f()];",
    )]);
    let path = root.0.clone();
    let compiler = compiler();
    let error = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || {
            evaluate_sky_module_with(&path, Some(&compiler))
                .unwrap_err()
                .to_string()
        })
        .unwrap()
        .join()
        .expect("the evaluator returns after recursion");
    assert!(
        error.contains("Maximum call stack size exceeded"),
        "{error}"
    );
}
