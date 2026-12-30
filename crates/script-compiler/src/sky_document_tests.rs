// The sky module evaluated as the build evaluates it, read back through the
// validator the compiler uses.
// See: context/lib/scripting.md §2 (Sky declarations)

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_sky::{CheckedSky, SkyDocument};
use serde_json::{Value, json};

use super::evaluate_sky_document;

const TS: &str = "skies.ts";
const LUAU: &str = "skies.luau";

struct Mod(PathBuf);

impl Mod {
    fn new(files: &[(&str, &str)]) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("postretro-sky-document-{}-{n}", std::process::id()));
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

fn sdk_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/lib")
}

fn evaluate(mod_root: &Path, entry: &str) -> anyhow::Result<String> {
    let mut path = mod_root.join(entry);
    // swc resolves imports against a canonical entry. A Luau `require` joins
    // onto the mod root, which must not be a `\\?\` path on Windows.
    if entry.ends_with(".ts") {
        path = path.canonicalize().unwrap();
    }
    evaluate_sky_document(&path, mod_root, Some(&sdk_root()))
}

fn document(mod_root: &Path, entry: &str) -> Value {
    let text = evaluate(mod_root, entry).unwrap_or_else(|error| panic!("{entry}: {error:#}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{entry}: {error}\n{text}"))
}

/// Every sky the module lists, and what the validator says.
fn checked(mod_root: &Path, entry: &str) -> (Vec<CheckedSky>, Vec<String>) {
    let text = evaluate(mod_root, entry).unwrap_or_else(|error| panic!("{entry}: {error:#}"));
    let (skies, warnings) = SkyDocument::from_json(&text).unwrap().check(|_| true);
    (skies, warnings.iter().map(ToString::to_string).collect())
}

fn labels(sky: &CheckedSky) -> Vec<&str> {
    sky.layers
        .iter()
        .map(|layer| layer.label.as_str())
        .collect()
}

/// The Scripting surface example, which the type tests also check.
fn example(language: &str) -> (PathBuf, &'static str) {
    let types = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/type-tests");
    match language {
        "ts" => (types.join("sky"), TS),
        _ => (types.join("luau/sky"), LUAU),
    }
}

#[test]
fn the_example_builds_without_a_warning_and_both_languages_read_alike() {
    let [ts, luau] = ["ts", "luau"].map(|language| {
        let (root, entry) = example(language);
        let (skies, warnings) = checked(&root, entry);
        assert_eq!(warnings, Vec::<String>::new(), "{language}");
        skies
    });
    let [rooftop] = ts.as_slice() else {
        panic!("one sky: {ts:?}");
    };
    assert_eq!(rooftop.descriptor.name, "rooftop");
    assert_eq!(
        labels(rooftop),
        [
            "layer 1 (skies/stars)",
            "layer 2 'cloudDeck' (skies/clouds)",
            "layer 3 'cloudDeck' (skies/clouds)",
            "layer 4 'downtown' (skies/far_city)",
            "layer 5 'downtown' (skies/near_city)",
            "layer 6 (skies/dust)",
        ]
    );
    assert_eq!(ts, luau);
}

#[test]
fn a_control_and_a_sky_take_their_consts_name_or_the_one_passed_first() {
    let root = Mod::new(&[(
        TS,
        r#"
        import { defineSky, defineSkyControl, drivenBy } from "postretro/sky";
        const power = defineSkyControl();
        export const second = defineSkyControl({ start: 0.25 });
        const passed = defineSkyControl("given", {});
        const rooftop = defineSky({ layers: [drivenBy(power), drivenBy(second), drivenBy(passed)] } as any);
        export const harbour = defineSky("docks", { layers: [] } as any);
        export default [rooftop, harbour];
        "#,
    )]);
    let skies = document(&root.0, TS)["skies"].clone();
    assert_eq!(skies[0]["name"], "rooftop");
    assert_eq!(skies[1]["name"], "docks");
    let control = |at: usize| skies[0]["layers"][at]["control"].clone();
    assert_eq!(
        control(0),
        json!({ "kind": "skyControl", "name": "power", "start": 1 })
    );
    assert_eq!(
        control(1),
        json!({ "kind": "skyControl", "name": "second", "start": 0.25 })
    );
    assert_eq!(control(2)["name"], "given");
}

#[test]
fn a_sky_and_a_control_with_no_name_are_refused_in_both_languages() {
    for (entry, call, definer) in [
        (TS, "export default [defineSky({} as any)];", "defineSky"),
        (
            TS,
            "export default [defineSkyControl()];",
            "defineSkyControl",
        ),
        (LUAU, "return { Sky.defineSky({}) }", "defineSky"),
        (
            LUAU,
            "return { Sky.defineSkyControl() }",
            "defineSkyControl",
        ),
    ] {
        let import = if entry == TS {
            "import { defineSky, defineSkyControl } from \"postretro/sky\";"
        } else {
            "local Sky = require(\"postretro/sky\")"
        };
        let root = Mod::new(&[(entry, &format!("{import}\n{call}"))]);
        let error = format!("{:#}", evaluate(&root.0, entry).expect_err(call));
        assert!(
            error.contains(&format!("{definer} takes")),
            "{call}: {error}"
        );
    }
}

const BROKEN_TS: &str = r#"
    import { defineSky, defineSkyLayer, overheadLayer } from "postretro/sky";
    const sheet = () => overheadLayer({ image: "skies/clouds", height: 300, texel: 4 });
    const broken = defineSkyLayer(() => { throw new Error("no deck today"); });
    const rooftop = defineSky({
      zenith: [0, 0, 0], horizon: [0, 0, 0], wind: 0,
      moon: { angles: [0, 0, 0], color: [0, 0, 0] },
      cityGlow: { color: [0, 0, 0], strength: 0 },
      layers: [sheet(), broken(), defineSkyLayer(() => { throw "nor this"; })(), sheet()],
    });
    export default [rooftop];
"#;

const BROKEN_LUAU: &str = r#"
    local Sky = require("postretro/sky")
    local function sheet()
      return Sky.overheadLayer({ image = "skies/clouds", height = 300, texel = 4 })
    end
    local broken = Sky.defineSkyLayer("broken", function() error("no deck today") end)
    return { Sky.defineSky("rooftop", {
      zenith = { 0, 0, 0 }, horizon = { 0, 0, 0 }, wind = 0,
      moon = { angles = { 0, 0, 0 }, color = { 0, 0, 0 } },
      cityGlow = { color = { 0, 0, 0 }, strength = 0 },
      layers = { sheet(), broken(), Sky.defineSkyLayer(function() error("nor this") end)(), sheet() },
    }) }
"#;

#[test]
fn a_layer_function_that_throws_drops_its_own_layer_and_is_named() {
    for (entry, source) in [(TS, BROKEN_TS), (LUAU, BROKEN_LUAU)] {
        let root = Mod::new(&[(entry, source)]);
        let (skies, warnings) = checked(&root.0, entry);
        assert_eq!(
            labels(&skies[0]),
            ["layer 1 (skies/clouds)", "layer 4 (skies/clouds)"],
            "{entry}"
        );
        assert_eq!(skies[0].dropped_layers, 2, "{entry}");
        let [named, unnamed] = warnings.as_slice() else {
            panic!("{entry}: two warnings: {warnings:?}");
        };
        for part in ["layer 2 'broken'", "no deck today", "the layer is dropped"] {
            assert!(named.contains(part), "{entry}: {named}");
        }
        for part in ["layer 3 from a defineSkyLayer with no name", "nor this"] {
            assert!(unnamed.contains(part), "{entry}: {unnamed}");
        }
        let layers = document(&root.0, entry)["skies"][0]["layers"].clone();
        assert_eq!(layers[2]["from"], Value::Null, "{entry}");
        assert!(layers[0].get("from").is_none(), "{entry}: written inline");
    }
}

/// The build's light pass evaluates a level script that imports the controls.
#[test]
fn the_example_level_script_evaluates_at_build_in_both_languages() {
    for language in ["ts", "luau"] {
        let root = example(language).0;
        let script = root.join(format!("maps/rooftop.{language}"));
        let source = if language == "ts" {
            crate::bundle_entry(&script.canonicalize().unwrap()).unwrap()
        } else {
            fs::read_to_string(&script).unwrap()
        };
        crate::light_membership::emit_light_membership_manifest(
            &source,
            &script,
            &root,
            Some(&sdk_root()),
            &postretro_level_format::light_membership::LightTable::new(Vec::new()),
        )
        .unwrap_or_else(|error| panic!("{language}: {error:#}"));
    }
}

/// The same six layers, once flat and once three lists deep.
#[test]
fn a_nested_list_of_layers_is_the_same_sky_as_a_flat_one() {
    let ts = |layers: &str| {
        format!(
            r#"
            import {{ defineSky, overheadLayer }} from "postretro/sky";
            const at = (height: number) => overheadLayer({{ image: "skies/clouds", height, texel: 4 }});
            export default [defineSky("rooftop", {{
              zenith: [0, 0, 0], horizon: [0, 0, 0], wind: 0,
              moon: {{ angles: [0, 0, 0], color: [0, 0, 0] }},
              cityGlow: {{ color: [0, 0, 0], strength: 0 }},
              layers: {layers},
            }})];
            "#
        )
    };
    let luau = |layers: &str| {
        format!(
            r#"
            local Sky = require("postretro/sky")
            local function at(height)
              return Sky.overheadLayer({{ image = "skies/clouds", height = height, texel = 4 }})
            end
            return {{ Sky.defineSky("rooftop", {{
              zenith = {{ 0, 0, 0 }}, horizon = {{ 0, 0, 0 }}, wind = 0,
              moon = {{ angles = {{ 0, 0, 0 }}, color = {{ 0, 0, 0 }} }},
              cityGlow = {{ color = {{ 0, 0, 0 }}, strength = 0 }},
              layers = {layers},
            }}) }}
            "#
        )
    };
    for (entry, flat, nested) in [
        (
            TS,
            ts("[at(1), at(2), at(3), at(4)]"),
            ts("[at(1), [at(2), [[at(3)], []]], at(4)]"),
        ),
        (
            LUAU,
            luau("{ at(1), at(2), at(3), at(4) }"),
            luau("{ at(1), { at(2), { { at(3) }, {} } }, at(4) }"),
        ),
    ] {
        let [flat, nested] = [flat, nested].map(|source| {
            let root = Mod::new(&[(entry, &source)]);
            checked(&root.0, entry)
        });
        assert_eq!(flat.1, Vec::<String>::new(), "{entry}");
        assert_eq!(flat.0[0].layers.len(), 4, "{entry}");
        assert_eq!(flat, nested, "{entry}");
    }
}

#[test]
fn the_clock_and_random_numbers_are_pinned_on_every_read() {
    for (entry, source) in [
        (
            TS,
            "export default [Math.random(), Math.random(), Date.now(), new Date().getTime()];",
        ),
        (
            LUAU,
            "return { math.random(), math.random(), os.time(), os.clock() }",
        ),
    ] {
        let root = Mod::new(&[(entry, source)]);
        let read = document(&root.0, entry)["skies"].clone();
        assert_eq!(read, document(&root.0, entry)["skies"], "{entry}");
        assert_ne!(read[0], read[1], "{entry}: a sequence, not a constant");
        assert_eq!((&read[2], &read[3]), (&json!(0), &json!(0)), "{entry}");
    }
}

#[test]
fn a_value_json_cannot_hold_is_null_and_an_empty_luau_table_is_a_list() {
    for (entry, source) in [
        (TS, "export default [{ a: 0 / 0, b: 1 / 0, layers: [] }];"),
        (LUAU, "return { { a = 0 / 0, b = math.huge, layers = {} } }"),
    ] {
        let root = Mod::new(&[(entry, source)]);
        assert_eq!(
            document(&root.0, entry)["skies"],
            json!([{ "a": null, "b": null, "layers": [] }]),
            "{entry}"
        );
    }
}

#[test]
fn a_module_that_throws_outside_a_layer_function_fails() {
    for (entry, source) in [
        (TS, "throw new Error(\"broken sky\"); export default [];"),
        (LUAU, "error(\"broken sky\")"),
    ] {
        let root = Mod::new(&[(entry, source)]);
        let error = format!("{:#}", evaluate(&root.0, entry).expect_err(entry));
        assert!(error.contains("broken sky"), "{entry}: {error}");
    }
}

// Regression: the QuickJS default stack limit is the whole Windows main-thread
// stack, so the process overflowed before the module could throw.
#[test]
fn a_module_that_calls_itself_without_end_throws() {
    let root = Mod::new(&[(
        TS,
        "function f(): any { return f(); } export default [f()];",
    )]);
    let path = root.0.clone();
    let error = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || format!("{:#}", evaluate(&path, TS).expect_err(TS)))
        .unwrap()
        .join()
        .expect("the evaluator returns after recursion");
    assert!(
        error.contains("Maximum call stack size exceeded"),
        "{error}"
    );
}
