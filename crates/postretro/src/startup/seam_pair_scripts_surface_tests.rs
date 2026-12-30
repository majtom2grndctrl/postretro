//! The level scripts of the airlock and dock seam pairs, as they ship: each
//! TypeScript and Luau twin run by the production script runtime over what its
//! maps place, with one wire between them, and every reaction a map names in it.
//! So do the scripts docs/level-seams.md gives for the same seams.
//! See: context/lib/scripting.md §12 · docs/level-seams.md

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::light::{FalloffKind, LightComponent, LightKind};
use postretro_entities::components::seam::SeamComponent;
use postretro_entities::{
    KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode, ReactionDescriptor,
    ScriptCtx, ScriptError, Transform,
};
use postretro_level_format::data_script::DataScriptSection;
use postretro_scripting_core::data_descriptors::LevelManifest;
use postretro_scripting_core::primitive_adapters::StoreSchemaJson;
use postretro_scripting_core::primitives_registry::{ContextScope, PrimitiveRegistry};
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
use postretro_test_log_capture::LogCapture;
use serde_json::Value;

use crate::scripting::primitives::register_all;

/// Hands the raw value `setupLevel` returns to `__seamPairCapture`.
const JS_CAPTURE: &str = "\n;(function () { const original = globalThis.setupLevel; \
     globalThis.setupLevel = function (ctx) { const result = original(ctx); \
     __seamPairCapture(result); return result; }; })();\n";
const LUAU_CAPTURE: &str = "\ndo local original = setupLevel setupLevel = function(ctx) \
     local result = original(ctx) __seamPairCapture(result) return result end end\n";
/// The keys by which a map names a reaction of its script.
const REACTION_KEYS: [&str; 3] = ["on_arrive", "on_fire", "close_event"];

type KeyValues = BTreeMap<String, String>;

fn dev(path: &str) -> PathBuf {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    content.join(path)
}

/// The key-values of every entity `map` authors. Its brushes are left out.
fn authored(map: &str) -> Vec<KeyValues> {
    let source = std::fs::read_to_string(dev(&format!("maps/{map}.map"))).unwrap();
    let (mut entities, mut entity, mut depth) = (Vec::new(), KeyValues::new(), 0);
    for line in source.lines().map(str::trim) {
        match line {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    entities.push(std::mem::take(&mut entity));
                }
            }
            _ if depth == 1 && line.starts_with('"') => {
                let fields: Vec<_> = line.split('"').collect();
                entity.insert(fields[1].into(), fields[3].into());
            }
            _ => (),
        }
    }
    entities
}

fn key<'a>(entity: &'a KeyValues, key: &str) -> &'a str {
    entity.get(key).map_or("", String::as_str)
}

/// The seam, doors, other movers and lights of `entities`, tagged as they are.
fn placed(entities: &[KeyValues]) -> ScriptCtx {
    let ctx = ScriptCtx::new();
    let mut registry = ctx.registry.borrow_mut();
    for (index, entity) in entities.iter().enumerate() {
        let tags: Vec<String> = key(entity, "_tags")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let mut spawn = || registry.try_spawn(Transform::default(), &tags).unwrap();
        match key(entity, "classname") {
            "level_seam" => {
                let id = spawn();
                let seam = SeamComponent {
                    index: 0,
                    source_entity: index as u32,
                    name: key(entity, "name").to_owned(),
                    armed: true,
                    reactions: Default::default(),
                };
                registry.set_component(id, seam).unwrap();
            }
            "kinematic_mover" => {
                let id = spawn();
                registry.set_component(id, mover(index as u32)).unwrap();
            }
            "light" => {
                let id = spawn();
                registry.set_component(id, lamp()).unwrap();
            }
            _ => (),
        }
    }
    drop(registry);
    ctx
}

fn mover(id: u32) -> KinematicMoverComponent {
    KinematicMoverComponent::new(
        id,
        KinematicMoverConfig {
            waypoints: vec![Vec3::ZERO, Vec3::Y],
            waypoint_names: vec!["shut".into(), "open".into()],
            speed_mps: 1.0,
            wait_ms: 0.0,
            mode: KinematicMoverMode::Once,
            started: false,
            spin_axis: Vec3::ZERO,
            initial_spin_rate_rad_s: 0.0,
            spin_accel_rad_s2: 0.0,
            carry_yaw: false,
        },
    )
}

fn lamp() -> LightComponent {
    LightComponent {
        origin: [0.0; 3],
        light_type: LightKind::Point,
        intensity: 1.0,
        color: [1.0; 3],
        falloff_model: FalloffKind::InverseSquared,
        falloff_range: 6.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        is_dynamic: true,
        animated_slot: None,
        follow_transform: false,
        carrier: None,
        animation: None,
        follow_glow: false,
    }
}

/// Run the `setupLevel` of the script at `path` as a level load does over `ctx`:
/// the manifest it parses to, and the value it returned.
fn run(ctx: &ScriptCtx, path: &Path) -> (LevelManifest, Value) {
    let captured = Rc::<RefCell<Option<Value>>>::default();
    let mut primitives = PrimitiveRegistry::new();
    register_all(&mut primitives, ctx.clone());
    primitives
        .register("__seamPairCapture", {
            let captured = captured.clone();
            move |value: StoreSchemaJson| -> Result<(), ScriptError> {
                *captured.borrow_mut() = Some(value.0);
                Ok(())
            }
        })
        .scope(ContextScope::Both)
        .doc("test capture of the raw setupLevel return")
        .param("value", "unknown")
        .finish();
    let runtime = ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), ctx).unwrap();
    let source = if path.extension().is_some_and(|language| language == "luau") {
        std::fs::read_to_string(path).unwrap() + LUAU_CAPTURE
    } else {
        postretro_script_compiler::bundle_entry(path).unwrap() + JS_CAPTURE
    };
    let section = DataScriptSection {
        compiled_bytes: source.into_bytes(),
        source_path: path.to_string_lossy().into_owned(),
    };
    let manifest = runtime.run_data_script(&section, path.parent().unwrap());
    let raw = captured.borrow_mut().take();
    (
        manifest,
        raw.unwrap_or_else(|| panic!("{}: no value", path.display())),
    )
}

/// The script `docs/level-seams.md` gives in `language` that defines `reaction`.
fn documented(language: &str, reaction: &str) -> String {
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/level-seams.md");
    let docs = std::fs::read_to_string(docs).unwrap().replace("\r\n", "\n");
    let opening = format!("```{language}\n");
    let blocks = docs.split(&opening).skip(1);
    let mut blocks = blocks.map(|rest| rest.split("```").next().unwrap().to_owned());
    let named = format!("\"{reaction}\"");
    blocks.find(|block| block.contains(&named)).expect(reaction)
}

/// Both languages' `scripts` over what `entities` place: one wire, no warning,
/// and no reaction that does nothing. The reactions' names, and the wire.
fn agreed(scripts: [&Path; 2], entities: &[KeyValues], label: &str) -> (Vec<String>, Value) {
    let log = LogCapture::start();
    let [(manifest, ts_wire), (_, luau_wire)] =
        scripts.map(|script| run(&placed(entities), script));
    assert_eq!(ts_wire, luau_wire, "{label}: one wire");
    let warned: Vec<_> = log
        .records()
        .into_iter()
        .filter(|line| line.level <= log::Level::Warn)
        .map(|line| line.message)
        .collect();
    assert_eq!(warned, [""; 0], "{label}");
    for reaction in &manifest.reactions {
        if let ReactionDescriptor::Sequence(steps) = &reaction.descriptor {
            assert!(
                !steps.is_empty(),
                "{label}: `{}` does nothing",
                reaction.name
            );
        }
    }
    let names = manifest.reactions.into_iter().map(|each| each.name);
    (names.collect(), ts_wire)
}

#[test]
fn each_seam_pair_script_says_the_same_in_both_languages_on_both_its_maps() {
    for (pair, seam_events) in [("airlock-seam", 3), ("dock-seam", 0)] {
        let [typescript, luau] =
            ["ts", "luau"].map(|language| dev(&format!("scripts/{pair}.{language}")));
        for side in ["a", "b"] {
            let map = format!("{pair}-{side}");
            let entities = authored(&map);
            let (reactions, wire) = agreed([&typescript, &luau], &entities, &map);
            let events = wire["seamEvents"].as_array().map_or(0, Vec::len);
            assert_eq!(events, seam_events, "{map}: what it hears of its seam");
            for entity in &entities {
                for named in REACTION_KEYS.map(|name| key(entity, name)) {
                    let defined = reactions.iter().any(|reaction| reaction == named);
                    assert!(named.is_empty() || defined, "{map}: {named}");
                }
            }
        }
    }
}

#[test]
fn the_scripts_the_docs_give_for_these_seams_say_the_same_in_both_languages() {
    let dir = tempfile::tempdir().unwrap();
    for (reaction, map) in [
        ("fight.won", "airlock-seam-a"),
        ("dock.call", "dock-seam-a"),
    ] {
        let [typescript, luau] =
            [("typescript", "ts"), ("luau", "luau")].map(|(block, language)| {
                let path = dir.path().join(format!("{reaction}.{language}"));
                std::fs::write(&path, documented(block, reaction)).unwrap();
                path
            });
        let (reactions, _) = agreed([&typescript, &luau], &authored(map), reaction);
        assert!(reactions.iter().any(|name| name == reaction));
    }
}
