// A headless batch run simulates under the mod's own declarations: its entity
// descriptors, its factions and its models' animation clips reach every tick,
// and its per-player stores and the `player.*` slots end up as play leaves them.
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
    let dump = serde_json::json!({ "component": component, "events": false, "slots": false });
    document_after(map, ticks, commands, dump)
}

/// The document `--headless` prints for `ticks` ticks of `map` under `commands`,
/// filtered by `dump`.
fn document_after(
    map: &std::path::Path,
    ticks: u32,
    commands: serde_json::Value,
    dump: serde_json::Value,
) -> serde_json::Value {
    let temp = tempfile::tempdir().expect("create runspec directory");
    let runspec = temp.path().join("runspec.json");
    std::fs::write(
        &runspec,
        serde_json::json!({
            "map": map.display().to_string(),
            "ticks": ticks,
            "commands": commands,
            "dump": dump
        })
        .to_string(),
    )
    .expect("write runspec");
    #[cfg(not(debug_assertions))]
    support::compile_dev_start_script(&workspace_root());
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

    // Both spawn in the state their first fade leaves from.
    for squad in ["squad_a", "squad_b"] {
        assert_eq!(animation(1, squad), (Some("idle".to_string()), Some(0.0)));
    }
    // `squad_b` draws its rifle once it notices the player, a second into the run.
    let (state, entered_at) = animation(64, "squad_b");
    assert_eq!(state.as_deref(), Some("draw_rifle"));
    assert!(entered_at > Some(1.0), "entered at {entered_at:?}");
    let document = components_after(&map, 64, "mesh", shot.clone());
    let drawing = components_tagged(&document, "squad_b").next();
    assert_eq!(
        drawing.expect("one squad_b NPC")["animation"]["previous_state"],
        "idle",
        "the draw fades out of the spawn state"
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

// Regression: the batch driver gave the player no seat, so an impact policy could
// not resolve whose per-player slot to write and `slots` kept the default.
#[test]
fn a_paid_kill_moves_the_players_own_slot_in_a_headless_run() {
    let map = compile_dev_map(&workspace_root(), "e10-enemy-death-horde");
    // Seven shotgun shots a magazine at a dormant enemy, a metre from its chest,
    // with time to reload between magazines.
    const MAGAZINES: u32 = 5;
    const SHOTS: u32 = 7;
    const SHOT_TICKS: u32 = 50;
    const MAGAZINE_TICKS: u32 = 650;
    let mut commands = vec![serde_json::json!({
        "tick": 0,
        "aim": { "origin": [-8.23, 1.2, -5.52], "direction": [0, 0, 1] },
        "fire": true
    })];
    for magazine in 0..MAGAZINES {
        let start = magazine * MAGAZINE_TICKS;
        for shot in 0..SHOTS {
            let tick = start + shot * SHOT_TICKS;
            if tick > 0 {
                commands.push(serde_json::json!({ "tick": tick, "fire": true }));
            }
            commands.push(serde_json::json!({ "tick": tick + 3 }));
        }
        let reload = start + SHOTS * SHOT_TICKS;
        commands.push(serde_json::json!({ "tick": reload, "reload": true }));
        commands.push(serde_json::json!({ "tick": reload + 1 }));
    }
    let ticks = (MAGAZINES - 1) * MAGAZINE_TICKS + SHOTS * SHOT_TICKS + 2;
    let document = document_after(
        &map,
        ticks,
        commands.into(),
        serde_json::json!({ "component": "health", "events": false }),
    );

    // The policy removes the corpse once a later shot tears it apart.
    let living: Vec<_> = components_tagged(&document, "e10-story-ordinary")
        .filter(|health| health["current"].as_f64() > Some(0.0))
        .collect();
    assert!(living.is_empty(), "the shots kill the enemy: {living:?}");
    let xp = &document["slots"]["progression.xp"];
    assert!(xp.as_f64() > Some(0.0), "the kill pays XP: {xp}");
}

// Regression: the batch driver never retired the reload endpoints the `player.*`
// slots show for one frame, so a finished reload printed as still running.
#[test]
fn a_finished_reload_prints_as_finished_in_a_headless_run() {
    let map = compile_dev_map(&workspace_root(), "npc-equipment-test");
    let run = |ticks: u32| {
        let commands = serde_json::json!([
            { "tick": 0, "fire": true },
            { "tick": 1 },
            { "tick": 30, "reload": true },
            { "tick": 31 }
        ]);
        let dump = serde_json::json!({ "component": "weapon" });
        document_after(&map, ticks, commands, dump)
    };
    let reload_slots = |document: &serde_json::Value| {
        let slots = &document["slots"];
        (
            slots["player.reloadActive"].as_bool(),
            slots["player.reloadProgress"].as_f64(),
        )
    };

    let settled = run(300);
    let completed = settled["events"]
        .as_array()
        .expect("events is a list")
        .iter()
        .find(|record| {
            record["weapon"]
                .as_array()
                .is_some_and(|names| names.iter().any(|name| name == "reload_completed"))
        })
        .and_then(|record| record["tick"].as_u64())
        .expect("the reload completes") as u32;
    assert_eq!(reload_slots(&settled), (Some(false), Some(0.0)));

    // `completed` ticks stop one short of the tick that ends the reload.
    let (active, progress) = reload_slots(&run(completed));
    assert_eq!(active, Some(true), "the slot follows a running reload");
    assert!(progress > Some(0.0), "{progress:?}");
    assert_eq!(
        reload_slots(&run(completed + 1)),
        (Some(false), Some(0.0)),
        "a run that ends as the reload completes prints it finished"
    );
}

// Regression: the batch driver dropped the aim's pitch from the player's input, so
// a swimmer moved level wherever the runspec aimed.
#[test]
fn a_swimmer_follows_the_aim_upward_in_a_headless_run() {
    let map = compile_dev_map(&workspace_root(), "e24-environment-test");
    // The player walks off the ledge into the pool ahead and sinks to its floor.
    let height_after = |direction: [f32; 3]| {
        let commands = serde_json::json!([{
            "tick": 0,
            "movement": { "wish_dir": [0.0, 1.0] },
            "aim": { "origin": [0.0, 0.0, 0.0], "direction": direction }
        }]);
        let dump = serde_json::json!({ "component": "health", "events": false, "slots": false });
        document_after(&map, 130, commands, dump)["player"]["position"][1]
            .as_f64()
            .expect("the map has a player")
    };
    let level = height_after([0.0, 0.0, -1.0]);
    let upward = height_after([0.0, 1.0, -1.0]);
    assert!(upward > level + 0.5, "level {level}, upward {upward}");
}
