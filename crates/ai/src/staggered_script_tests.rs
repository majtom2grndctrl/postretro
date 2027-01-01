// The poise recipe as its two scripts author it: loaded by the production
// script runtimes, compared with each other and with the graph and policy the
// other staggered proofs run, then fought; and the level script's marker.
// See: context/lib/entity_model.md §7c

use std::path::{Path, PathBuf};

use postretro_entities::ReactionDescriptor;
use postretro_level_format::data_script::DataScriptSection;
use postretro_scripting_core::data_descriptors::LevelManifest;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ModManifestResult, ScriptRuntime, ScriptRuntimeConfig};
use postretro_test_log_capture::LogCapture;
use serde_json::Value;

use super::*;

/// One authoring of the recipe, run as a mod's start script and as a level's
/// data script.
struct Authored {
    manifest: ModManifestResult,
    level: LevelManifest,
}

impl Authored {
    fn behavior(&self) -> &BehaviorGraphDescriptor {
        self.manifest.entities[0]
            .behavior
            .as_deref()
            .expect("the champion carries a behavior")
    }

    /// An engaged champion under this authoring's marker, graph and policy.
    fn engaged(&self) -> (Fight, EntityId) {
        let fight = Fight::new(self.manifest.events.clone());
        fight.register_statuses(self.manifest.defense.clone());
        engaged_in(fight, self.behavior())
    }
}

/// `source`, run by a fresh script runtime. TypeScript arrives bundled, as
/// scripts-build hands it to the engine.
fn authored(source: &str, extension: &str) -> Authored {
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let mut runtime = ScriptRuntime::new(
        &primitives,
        &ScriptRuntimeConfig {
            skip_identity_enforcement: true,
            ..Default::default()
        },
        &ctx,
    )
    .expect("script runtime constructs");
    let root = std::env::temp_dir().join(format!(
        "postretro-ai-staggered-{extension}-{}-{:?}",
        std::process::id(),
        std::thread::current().id(),
    ));
    std::fs::create_dir_all(&root).expect("temp mod root");
    std::fs::write(root.join(format!("start-script.{extension}")), source)
        .expect("the start script writes");
    let initialized = runtime.run_mod_init(&root);
    let _ = std::fs::remove_dir_all(&root);
    initialized.unwrap_or_else(|error| panic!("{extension}: the mod initializes: {error}"));
    let level = runtime.run_data_script(
        &DataScriptSection {
            compiled_bytes: source.as_bytes().to_vec(),
            source_path: format!("level.{extension}"),
        },
        Path::new("."),
    );
    let manifest = runtime
        .mod_manifest()
        .expect("mod init commits a manifest")
        .clone();
    Authored { manifest, level }
}

/// The recipe in TypeScript and in Luau.
fn both() -> [(&'static str, Authored); 2] {
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/type-tests");
    let typescript = std::fs::canonicalize(examples.join("staggered-knockdown.ts"))
        .expect("the TypeScript recipe exists");
    let bundle =
        postretro_script_compiler::bundle_entry(&typescript).expect("the TypeScript bundles");
    let luau = std::fs::read_to_string(examples.join("luau/staggered-knockdown.luau"))
        .expect("the Luau recipe reads");
    [
        ("TypeScript", authored(&bundle, "js")),
        ("Luau", authored(&luau, "luau")),
    ]
}

/// The recipe the scripting reference prints, in TypeScript and in Luau, with
/// what a reader supplies around it: the attack it calls `blast` and the mod.
fn documented() -> [(&'static str, Authored); 2] {
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/scripting-reference.md");
    let docs = std::fs::read_to_string(docs)
        .expect("the reference reads")
        .replace("\r\n", "\n");
    let section = docs
        .split_once("\n### Recipe: poise and a knockdown\n")
        .expect("the reference has the recipe")
        .1;
    let section = section.split("\n### ").next().unwrap();
    let block = |language: &str| -> String {
        section
            .split(&format!("```{language}\n"))
            .skip(1)
            .map(|rest| rest.split("```").next().unwrap())
            .find(|block| block.contains("POISE_LIMIT"))
            .unwrap_or_else(|| panic!("the recipe has its {language} block"))
            .to_string()
    };
    let typescript = format!(
        r#"import {{ defineAttack, defineEntity, defineMod, defineStrike }} from "postretro";
const blast = defineAttack({{ strike: defineStrike("blastStrike", {{ arc: 90, reach: 50, damage: 8 }}), cooldownMs: 500 }});
{}
const champion = defineEntity({{
  canonicalName: "champion",
  components: {{
    health: {{ max: 1000 }},
    behavior: {{ initial: "idle", moveSpeed: 3.5, activities, transitions }},
  }},
}});
export default defineMod({{
  name: "Recipe", id: "recipe", version: "1",
  statuses: [broken], entities: [champion], events: [poise],
}});
export function setupLevel() {{ return {{ reactions: [] }}; }}
"#,
        block("typescript")
    );
    let entry = std::env::temp_dir().join(format!(
        "postretro-ai-documented-recipe-{}-{:?}.ts",
        std::process::id(),
        std::thread::current().id(),
    ));
    std::fs::write(&entry, typescript).expect("the TypeScript recipe writes");
    let bundle = postretro_script_compiler::bundle_entry(&entry);
    let _ = std::fs::remove_file(&entry);
    let luau = format!(
        r#"local Postretro = require("postretro")
local blast = Postretro.defineAttack("blast", {{ strike = Postretro.defineStrike("blastStrike", {{ arc = 90, reach = 50, damage = 8 }}), cooldownMs = 500 }})
{}
local champion = Postretro.defineEntity({{
  canonicalName = "champion",
  components = {{
    health = {{ max = 1000 }},
    behavior = {{ initial = "idle", moveSpeed = 3.5, activities = activities, transitions = transitions }},
  }},
}})
function setupLevel(_ctx) return {{ reactions = {{}} }} end
return Postretro.defineMod({{
  name = "Recipe", id = "recipe", version = "1",
  statuses = {{ broken }}, entities = {{ champion }}, events = {{ poise }},
}})
"#,
        block("lua")
    );
    [
        (
            "TypeScript",
            authored(&bundle.expect("the TypeScript bundles"), "js"),
        ),
        ("Luau", authored(&luau, "luau")),
    ]
}

/// `value` with every number a float: a script's `60` and a fixture's `60.0`
/// are one number to the policy.
fn floats(value: &Value) -> Value {
    match value {
        Value::Number(number) => Value::from(number.as_f64().unwrap()),
        Value::Array(items) => items.iter().map(floats).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (key.clone(), floats(value)))
            .collect(),
        other => other.clone(),
    }
}

#[test]
fn both_scripts_lower_to_the_recipe_the_other_proofs_run() {
    let capture = LogCapture::start();
    let [(_, typescript), (_, luau)] = both();
    assert!(
        !capture
            .records()
            .iter()
            .any(|record| record.level <= log::Level::Warn),
        "{:?}",
        capture.records()
    );

    assert_eq!(typescript.behavior(), luau.behavior());
    assert_eq!(typescript.manifest.events, luau.manifest.events);
    assert_eq!(typescript.manifest.defense, luau.manifest.defense);
    assert_eq!(typescript.level.reactions, luau.level.reactions);

    assert_eq!(typescript.behavior(), &recipe());
    let [policy] = &typescript.manifest.events[..] else {
        panic!("one policy: {:?}", typescript.manifest.events);
    };
    let fixture = poise();
    assert_eq!(
        (
            &policy.id,
            policy.is_override,
            &policy.levels,
            &policy.filter_tag
        ),
        (
            &fixture.id,
            fixture.is_override,
            &fixture.levels,
            &fixture.filter_tag
        ),
    );
    let groups = |policy: &ImpactEventDescriptor| -> Vec<Value> {
        policy.policy.iter().map(floats).collect()
    };
    assert_eq!(groups(policy), groups(&fixture));
}

/// The blocks a reader copies out of the reference are the proven recipe, so an
/// edit to either cannot leave the other behind.
#[test]
fn the_reference_prints_the_recipe_the_proofs_run() {
    let [(_, example), _] = both();
    for (language, documented) in documented() {
        assert_eq!(documented.behavior(), example.behavior(), "{language}");
        assert_eq!(
            documented.manifest.events, example.manifest.events,
            "{language}"
        );
        assert_eq!(
            documented.manifest.defense, example.manifest.defense,
            "{language}"
        );
    }
}

#[test]
fn the_recipe_as_scripted_puts_the_enemy_down_once_and_it_re_engages() {
    for (language, authored) in both() {
        assert_poise_fight(language, || authored.engaged());
    }
}

#[test]
fn the_level_scripts_reaction_brings_the_enemy_down() {
    for (language, authored) in both() {
        let [bring_down] = &authored.level.reactions[..] else {
            panic!("{language}: one reaction: {:?}", authored.level.reactions);
        };
        assert!(matches!(
            bring_down.descriptor,
            ReactionDescriptor::Primitive(_)
        ));
        let (mut fight, enemy) = authored.engaged();
        fight.fire("boss.bringDown", authored.level.reactions.clone());
        let log = fight.run(enemy, WHOLE);
        assert_eq!(
            route(&log),
            [ENGAGE, FALL, SIT, RISE, ENGAGE],
            "{language}: {:?}",
            paths(&log)
        );
        assert_down_is_harmless(&log, language);
        assert_eq!(
            fight.health_of(enemy),
            1000.0,
            "{language}: a marker hurts no one"
        );
        let up = log.iter().rposition(Seen::down).unwrap();
        assert!(
            log[up..].iter().any(|seen| seen.attacked),
            "{language}: it attacks once up"
        );
    }
}
