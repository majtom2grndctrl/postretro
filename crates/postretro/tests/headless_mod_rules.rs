// A headless batch run simulates under the mod's own declarations: its entity
// descriptors and its factions reach every tick.
// See: context/lib/entity_model.md §7c · docs/agent-runs.md

use std::process::Command;

#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use support::{compile_dev_map, workspace_root};

/// The document `--headless` prints for `ticks` ticks of `map` with no input,
/// holding only the `brain` components.
fn brains_after(map: &std::path::Path, ticks: u32) -> serde_json::Value {
    let temp = tempfile::tempdir().expect("create runspec directory");
    let runspec = temp.path().join("runspec.json");
    std::fs::write(
        &runspec,
        serde_json::json!({
            "map": map.display().to_string(),
            "ticks": ticks,
            "dump": { "component": "brain", "events": false, "slots": false }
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

fn brains_tagged<'a>(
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
        .flat_map(|run| brains_tagged(run, "squad_b").map(activity))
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
    let drones: Vec<_> = brains_tagged(&document, "allegiance-drone").collect();
    assert!(!drones.is_empty(), "the map places drone companions");
    for drone in drones {
        assert_eq!(activity(drone), "idle");
        assert!(drone["acquired_target"].is_null(), "{drone}");
    }
}
