// A headless batch run simulates under the mod's own declarations: its entity
// descriptors, its factions and its models' animation clips reach every tick.
// See: context/lib/entity_model.md §7c · docs/agent-runs.md

use std::process::Command;

#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use support::{compile_dev_map, workspace_root};

/// The document `--headless` prints for `ticks` ticks of `map` with no input,
/// holding only the `brain` components.
fn brains_after(map: &std::path::Path, ticks: u32) -> serde_json::Value {
    components_after(map, ticks, "brain", serde_json::json!([]))
}

/// The document `--headless` prints for `ticks` ticks of `map` under `commands`,
/// holding only the `component` components.
fn components_after(
    map: &std::path::Path,
    ticks: u32,
    component: &str,
    commands: serde_json::Value,
) -> serde_json::Value {
    let temp = tempfile::tempdir().expect("create runspec directory");
    let runspec = temp.path().join("runspec.json");
    std::fs::write(
        &runspec,
        serde_json::json!({
            "map": map.display().to_string(),
            "ticks": ticks,
            "commands": commands,
            "dump": { "component": component, "events": false, "slots": false }
        })
        .to_string(),
    )
    .expect("write runspec");
    let run = Command::new(env!("CARGO_BIN_EXE_postretro-engine"))
        .arg("--headless")
        .arg(&runspec)
        .current_dir(workspace_root())
        .output()
        .expect("launch postretro --headless");
    assert!(
        run.status.success(),
        "headless run failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    serde_json::from_slice(&run.stdout).expect("stdout is one JSON document")
}

fn components_tagged<'a>(
    document: &'a serde_json::Value,
    tag: &'a str,
) -> impl Iterator<Item = &'a serde_json::Value> {
    document["entities"]
        .as_array()
        .expect("entities is a list")
        .iter()
        .filter(move |record| {
            record["tags"]
                .as_array()
                .is_some_and(|tags| tags.iter().any(|entry| entry == tag))
        })
        .map(|record| &record["component"])
}

/// The authored name of the activity a dumped brain is in. A path entry indexes
/// the graph's activities in name order, which is how the dump prints them.
fn activity(brain: &serde_json::Value) -> String {
    let index = brain["active_activity_path"][0]
        .as_u64()
        .expect("an active activity") as usize;
    brain["graph"]["activities"]
        .as_object()
        .expect("the graph's activities")
        .keys()
        .nth(index)
        .expect("the path names an activity")
        .clone()
}

// Regression: the batch driver passed the tick no entity descriptors, so no
// weapon name resolved. An NPC with an equipment set fought as if unarmed and
// its weapon switches were dropped.
#[test]
fn an_armed_npc_switches_weapon_and_fires_in_a_headless_run() {
    let map = compile_dev_map(&workspace_root(), "npc-equipment-test");

    // `squad_b` spawns wielding the plasma rifle. Its graph enters `snipe` only
    // while it wields the other rifle, so the switch must have landed. A stay
    // in `snipe` lasts 54 ticks: sampling every 40 cannot step over one.
    let runs: Vec<_> = (80..=240)
        .step_by(40)
        .map(|ticks| brains_after(&map, ticks))
        .collect();
    let seen: Vec<String> = runs
        .iter()
        .flat_map(|run| components_tagged(run, "squad_b").map(activity))
        .collect();
    assert_eq!(seen.len(), runs.len(), "the map places one squad_b NPC");
    assert!(seen.iter().any(|name| name == "snipe"), "{seen:?}");
    assert!(seen.iter().all(|name| name != "unarmed"), "{seen:?}");

    let health = &runs.last().expect("five runs")["player"]["health"];
    let (current, max) = (health["current"].as_f64(), health["max"].as_f64());
    assert!(
        current.expect("player health") < max.expect("player max health"),
        "the squads' shots land: {health}"
    );
}

// Regression: the batch driver gave every tick a default faction table, under
// which each NPC is hostile to the player whatever the mod declares.
#[test]
fn an_npc_the_mod_allies_with_the_player_leaves_them_alone_in_a_headless_run() {
    let map = compile_dev_map(&workspace_root(), "allegiance-companion");
    let document = brains_after(&map, 180);
    let drones: Vec<_> = components_tagged(&document, "allegiance-drone").collect();
    assert!(!drones.is_empty(), "the map places drone companions");
    for drone in drones {
        assert_eq!(activity(drone), "idle");
        assert!(drone["acquired_target"].is_null(), "{drone}");
    }
}

// Regression: the batch driver filled no clip table and stamped no animation
// state. Every NPC stayed in its idle state at the model's rest pose, so a hit
// never made one react and its hit zones never moved.
#[test]
fn npcs_animate_in_a_headless_run() {
    let map = compile_dev_map(&workspace_root(), "npc-equipment-test");
    // From the player spawn's eye to the chest of the one `squad_a` NPC.
    let shot = serde_json::json!([{
        "tick": 0,
        "aim": { "origin": [-9.75, 1.6, -2.44], "direction": [0.2576, -0.0238, -0.9660] },
        "fire": true
    }]);
    let animation = |ticks: u32, tag: &str| {
        let document = components_after(&map, ticks, "mesh", shot.clone());
        let found: Vec<_> = components_tagged(&document, tag)
            .map(|mesh| {
                let animation = &mesh["animation"];
                (
                    animation["current_state"].as_str().map(str::to_string),
                    animation["entered_at"].as_f64(),
                )
            })
            .collect();
        assert_eq!(found.len(), 1, "the map places one {tag} NPC");
        found.into_iter().next().expect("one NPC")
    };

    // `squad_b` spawns drawing its rifle, on the run's first tick.
    assert_eq!(
        animation(1, "squad_b"),
        (Some("draw_rifle".to_string()), Some(0.0))
    );
    assert_eq!(
        animation(1, "squad_a"),
        (Some("idle".to_string()), Some(0.0))
    );
    let document = components_after(&map, 1, "mesh", shot.clone());
    let drawing = components_tagged(&document, "squad_b").next();
    assert_eq!(
        drawing.expect("one squad_b NPC")["animation"]["previous_state"],
        "idle",
        "a switch on the first tick fades out of the spawn state"
    );
    let (state, entered_at) = animation(6, "squad_a");
    assert_ne!(state.as_deref(), Some("idle"), "the hit NPC reacts");
    assert!(
        entered_at > Some(0.0),
        "{state:?} entered at {entered_at:?}"
    );
}

// Regression: the batch driver created no map-light entities. Every later entity
// had another id than in play, and with it another phase in its looping clips.
#[test]
fn map_lights_take_the_first_entity_ids_in_a_headless_run() {
    let map = compile_dev_map(&workspace_root(), "npc-equipment-test");
    let ids = |component: &str| -> Vec<u64> {
        components_after(&map, 1, component, serde_json::json!([]))["entities"]
            .as_array()
            .expect("entities is a list")
            .iter()
            .map(|record| record["entity"].as_u64().expect("an entity id"))
            .collect()
    };

    let lights = ids("light");
    assert_eq!(lights.len(), 2, "the map places two lights");
    let first_other = ids("transform")
        .into_iter()
        .filter(|id| !lights.contains(id))
        .min();
    assert!(
        lights.iter().max() < first_other.as_ref(),
        "lights {lights:?}, first other entity {first_other:?}"
    );
}
