// Source gate: no shipped map, script, SDK file or generator names a field that
// moved onto an effect's layers, and every map emitter names a declared effect.
// See: context/lib/scripting.md §10.1

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{CLASSNAME, LAYER_OWNED_EMITTER_KEYS, SPLIT_LAYER_OWNED_KEYS};

/// Names that meant only an emitter's own parameters. A layer or a mover still
/// says `rate`, `drag` or `spin_rate`, so those are checked where they sit.
const RETIRED_NAMES: [&str; 9] = [
    "smokeEmitter",
    "sparkEmitter",
    "dustEmitter",
    "buoyancy",
    "spinRate",
    "spinAnimation",
    "SpinAnimation",
    "size_over_lifetime",
    "opacity_over_lifetime",
];

/// How far past its classname a generator's line of code may author the entity.
const GENERATOR_ENTITY_LINES: usize = 6;

/// Every file of one of `extensions` under `content/`, `sdk/` and `tools/`, as
/// its path from the workspace root and its text.
fn sources(extensions: &[&str]) -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = ["content", "sdk", "tools"].map(|dir| root.join(dir)).into();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() {
                if !name.starts_with('.') && name != "node_modules" && name != "target" {
                    stack.push(path);
                }
            } else if extensions
                .iter()
                .any(|extension| path.extension().is_some_and(|held| held == *extension))
            {
                let relative = path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((relative, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    out
}

fn layer_owned_keys() -> impl Iterator<Item = &'static str> {
    LAYER_OWNED_EMITTER_KEYS
        .into_iter()
        .chain(SPLIT_LAYER_OWNED_KEYS)
}

/// The key and value of a `.map` line, `"key" "value"`.
fn key_value(line: &str) -> Option<(&str, &str)> {
    let mut quoted = line.trim().strip_prefix('"')?.split('"');
    Some((quoted.next()?, quoted.nth(1)?))
}

/// The key-values of each `billboard_emitter` in a `.map`.
fn map_emitters(map: &str) -> Vec<Vec<(&str, &str)>> {
    let mut emitters = Vec::new();
    let mut depth = 0;
    let mut entity = Vec::new();
    for line in map.lines() {
        match line.trim() {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    let entity = std::mem::take(&mut entity);
                    if entity.contains(&("classname", CLASSNAME)) {
                        emitters.push(entity);
                    }
                }
            }
            _ if depth == 1 => entity.extend(key_value(line)),
            _ => {}
        }
    }
    emitters
}

/// Every name a script passes to `defineParticles`.
fn declared_effects() -> BTreeSet<String> {
    sources(&["ts", "luau"])
        .iter()
        .flat_map(|(_, text)| {
            text.split("defineParticles(\"")
                .skip(1)
                .filter_map(|rest| rest.split('"').next())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn every_map_emitter_names_a_declared_effect_and_no_layer_owned_key() {
    let effects = declared_effects();
    let mut emitters = 0;
    let mut faults = Vec::new();
    for (path, map) in sources(&["map"]) {
        for entity in map_emitters(&map) {
            emitters += 1;
            let value = |wanted: &str| {
                entity
                    .iter()
                    .find(|(key, _)| *key == wanted)
                    .map(|(_, value)| *value)
            };
            let origin = value("origin").unwrap_or("nowhere");
            for key in layer_owned_keys().filter(|key| value(key).is_some()) {
                faults.push(format!("{path}: emitter at {origin} authors `{key}`"));
            }
            let particles = value("particles").unwrap_or("");
            if !effects.contains(particles) {
                faults.push(format!(
                    "{path}: emitter at {origin} names `{particles}`, which no script declares"
                ));
            }
        }
    }
    assert!(emitters > 0, "the scan must reach the shipped maps");
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn no_script_sdk_file_or_generator_names_a_retired_emitter_field() {
    let mut faults = Vec::new();
    let mut classes = 0;
    for (path, text) in sources(&["ts", "luau", "py", "fgd"]) {
        for name in text
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|word| RETIRED_NAMES.contains(word))
            .collect::<BTreeSet<_>>()
        {
            faults.push(format!("{path}: `{name}`"));
        }
        // A mover's step names its own primitive, `moverSetSpinRate`.
        if text.contains("\"setSpinRate\"") {
            faults.push(format!("{path}: the emitter's `setSpinRate` step"));
        }
        for step in text.split("\"setEmitterRate\"").skip(1) {
            if !step.split('}').next().unwrap().contains("scale") {
                faults.push(format!("{path}: a `setEmitterRate` step without `scale`"));
            }
        }
        if path.ends_with(".fgd") {
            for class in text.split(&format!("= {CLASSNAME} :")).skip(1) {
                classes += 1;
                let body = class.split("\n]").next().unwrap();
                for key in layer_owned_keys() {
                    if body
                        .lines()
                        .any(|line| line.trim().starts_with(&format!("{key}(")))
                    {
                        faults.push(format!("{path}: `{CLASSNAME}` declares `{key}`"));
                    }
                }
            }
        }
        if path.ends_with(".py") {
            let lines: Vec<&str> = text.lines().collect();
            for (at, _) in lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line.contains(CLASSNAME))
            {
                let entity = lines[at..lines.len().min(at + GENERATOR_ENTITY_LINES)].join("\n");
                for key in layer_owned_keys() {
                    if entity.contains(&format!("\"{key}\" \""))
                        || entity.contains(&format!(" {key}="))
                    {
                        faults.push(format!("{path}:{}: an emitter's `{key}`", at + 1));
                    }
                }
            }
        }
    }
    assert_eq!(classes, 1, "the scan must reach the FGD's emitter class");
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
