// The level-seam examples of docs/level-seams.md in both runtimes: each bundles,
// evaluates against map members, and parses into the same level manifest.
// See: context/lib/entity_model.md §7e (Level Seams) · context/lib/scripting.md §12

use std::fs;

use postretro_entities::EntityId;

use super::tests::temp_mod_root;
use super::*;
use crate::data_descriptors::{LevelManifest, ReactionDescriptor, SeamEvent, SequenceTarget};
use crate::primitive_adapters::{JsonValue, WorldQueryFilterInput};
use crate::primitives_registry::{ContextScope, PrimitiveRegistry};
use crate::quickjs::QuickJsSubsystem;

const AIRLOCK_A: u32 = 40;
const AIRLOCK_B: u32 = 41;
const BUTTON: u32 = 50;
const LAMPS: [u32; 2] = [60, 61];

/// Publishes what `setupLevel` returns, for a test to parse.
const PUBLISH: &str = "\n(globalThis as any).__seamManifest = setupLevel();\n";

/// The one `language` block of docs/level-seams.md that holds `needle`.
fn documented(language: &str, needle: &str) -> String {
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/level-seams.md");
    let docs = fs::read_to_string(docs).expect("docs/level-seams.md reads");
    let docs = docs.replace("\r\n", "\n");
    let opening = format!("```{language}\n");
    let blocks = docs.split(&opening).skip(1);
    let blocks = blocks.map(|rest| rest.split("```").next().unwrap());
    let found: Vec<&str> = blocks.filter(|block| block.contains(needle)).collect();
    assert_eq!(found.len(), 1, "{language} blocks holding {needle}");
    found[0].to_owned()
}

// The Luau mirror: `s:arm()`, `s:disarm()`, `s:on("arrive", { reaction })`,
// `on.seam:disarm()`, `seamEvents` under `setupLevel`.
const SEAM_SURFACE_LUAU: &str = r#"
local function setupLevel()
  local airlock = getMapEntities("seam", { tag = "airlock" })
  local steps = {}
  for _, s in ipairs(airlock) do
    for _, step in ipairs(s:arm()) do
      table.insert(steps, step)
    end
  end
  local cycle = defineReaction("airlock.cycle", { sequence = steps })
  local sealed = defineReaction("airlock.sealed", function(on) return on.seam:disarm() end)
  local triggerEvents = {}
  for i, t in ipairs(getMapEntities("trigger", { tag = "airlock_button" })) do
    triggerEvents[i] = t:on("enter", { cycle })
  end
  local seamEvents = {}
  for i, s in ipairs(airlock) do
    seamEvents[i] = s:on("arrive", { sealed })
  end
  return {
    reactions = { cycle, sealed },
    triggerEvents = triggerEvents,
    seamEvents = seamEvents,
  }
end
"#;

fn snapshot(id: u32, tag: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "position": { "x": 0, "y": 0, "z": 0 },
        "tags": [tag],
    })
}

/// A registry whose `worldQuery` answers two seams tagged `airlock`, one trigger
/// tagged `airlock_button` and two lights tagged `airlock_lamp`, so `getMapEntities` wraps real handles.
fn airlock_registry() -> PrimitiveRegistry {
    let mut registry = PrimitiveRegistry::new();
    registry
        .register(
            "worldQuery",
            |filter: WorldQueryFilterInput| -> Result<JsonValue, ScriptError> {
                Ok(JsonValue(match filter.component.as_str() {
                    "seam" => serde_json::json!([
                        snapshot(AIRLOCK_A, "airlock"),
                        snapshot(AIRLOCK_B, "airlock"),
                    ]),
                    "trigger_volume" => serde_json::json!([snapshot(BUTTON, "airlock_button")]),
                    "light" => serde_json::json!([
                        snapshot(LAMPS[0], "airlock_lamp"),
                        snapshot(LAMPS[1], "airlock_lamp"),
                    ]),
                    _ => serde_json::json!([]),
                }))
            },
        )
        .scope(ContextScope::Both)
        .param("filter", "WorldQueryFilter")
        .finish();
    registry
}

fn bundle_typescript(source: &str) -> String {
    let dir = temp_mod_root("seam_surface_ts");
    fs::write(dir.join("airlock.ts"), source).expect("TypeScript module writes");
    let entry = fs::canonicalize(dir.join("airlock.ts")).expect("entry exists");
    postretro_script_compiler::bundle_entry(&entry).expect("the seam surface example bundles")
}

/// What both languages' `setupLevel` returns, the same in each.
fn manifest(typescript: &str, luau: &str) -> LevelManifest {
    let registry = airlock_registry();
    let bundled = bundle_typescript(&format!("{typescript}{PUBLISH}"));
    let subsystem = QuickJsSubsystem::new(&registry, &QuickJsConfig::default()).unwrap();
    let ts = subsystem.definition_ctx().with(|ctx| {
        run_script::<()>(&ctx, &bundled, "airlock.js").expect("the level script evaluates");
        let value: rquickjs::Value = ctx.globals().get("__seamManifest").unwrap();
        LevelManifest::from_js_value(&ctx, value).expect("the level manifest parses")
    });
    let primitives: Vec<_> = registry.iter().cloned().collect();
    let lua = crate::luau::build_lua_state(&primitives, None, None).expect("luau state");
    let value: mlua::Value = lua
        .load(format!("{luau}\nreturn setupLevel()\n"))
        .set_name("airlock.luau")
        .eval()
        .expect("the level script evaluates");
    let luau = LevelManifest::from_lua_value(value).expect("the level manifest parses");
    assert_eq!(ts, luau, "TypeScript and Luau seam manifests diverged");
    ts
}

// Lamps that pulse while the door waits and stand at their own brightness as it
// opens: each seam binds three events, each lamp one step to a reaction.
#[test]
fn the_documented_wait_events_example_parses_identically_in_both_runtimes() {
    let example = "airlock.powering";
    let parsed = manifest(
        &documented("typescript", example),
        &documented("luau", example),
    );
    let names: Vec<_> = parsed.reactions.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["airlock.powering", "airlock.idle"]);
    for (reaction, once) in parsed.reactions.iter().zip([None, Some(1)]) {
        let ReactionDescriptor::Sequence(steps) = &reaction.descriptor else {
            panic!("{} is a sequence: {:?}", reaction.name, reaction.descriptor);
        };
        assert_eq!(steps.len(), LAMPS.len());
        for (step, lamp) in steps.iter().zip(LAMPS) {
            assert_eq!(step.id, SequenceTarget::Entity(EntityId::from_raw(lamp)));
            assert_eq!(step.primitive, "setLightAnimation");
            assert_eq!(step.args["playCount"].as_u64(), once);
            let ends = step.args["brightness"].as_array().unwrap().last().cloned();
            assert_eq!(ends.unwrap().as_f64() == Some(1.0), once.is_some());
        }
    }
    let told: Vec<_> = parsed
        .seam_events
        .iter()
        .map(|told| (told.seam.to_raw(), told.event, told.fire.join(",")))
        .collect();
    let expected: Vec<_> = [AIRLOCK_A, AIRLOCK_B]
        .into_iter()
        .flat_map(|seam| {
            [
                (SeamEvent::Waiting, "airlock.powering"),
                (SeamEvent::Ready, "airlock.idle"),
                (SeamEvent::Cancelled, "airlock.idle"),
            ]
            .map(|(event, fire)| (seam, event, fire.to_owned()))
        })
        .collect();
    assert_eq!(told, expected);
}

#[test]
fn seam_scripting_surface_example_parses_identically_in_both_runtimes() {
    let ts = manifest(
        &documented("typescript", "airlock.cycle"),
        SEAM_SURFACE_LUAU,
    );

    let names: Vec<_> = ts.reactions.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["airlock.cycle", "airlock.sealed"]);
    let ReactionDescriptor::Sequence(steps) = &ts.reactions[0].descriptor else {
        panic!(
            "airlock.cycle is a sequence: {:?}",
            ts.reactions[0].descriptor
        );
    };
    assert_eq!(steps.len(), 2, "one arm step per airlock seam: {steps:?}");
    for (step, id) in steps.iter().zip([AIRLOCK_A, AIRLOCK_B]) {
        assert_eq!(step.id, SequenceTarget::Entity(EntityId::from_raw(id)));
        assert_eq!(step.primitive, "armSeam");
    }
    let ReactionDescriptor::Primitive(sealed) = &ts.reactions[1].descriptor else {
        panic!(
            "airlock.sealed is a token command: {:?}",
            ts.reactions[1].descriptor
        );
    };
    assert_eq!(sealed.primitive, "disarmSeam");
    assert_eq!(sealed.target.as_deref(), Some("@seam"));

    assert_eq!(ts.trigger_events.len(), 1);
    assert_eq!(ts.trigger_events[0].trigger, EntityId::from_raw(BUTTON));
    assert_eq!(ts.trigger_events[0].event, "enter");
    assert_eq!(ts.trigger_events[0].fire, ["airlock.cycle"]);

    let seams: Vec<_> = ts.seam_events.iter().map(|event| event.seam).collect();
    assert_eq!(
        seams,
        [EntityId::from_raw(AIRLOCK_A), EntityId::from_raw(AIRLOCK_B)]
    );
    for event in &ts.seam_events {
        assert_eq!(event.event, SeamEvent::Arrive);
        assert_eq!(event.fire, ["airlock.sealed"]);
    }
    assert!(ts.teleport_events.is_empty());
}
