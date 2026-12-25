// Level scripts that loop over the copies of a map group, compiled, loaded and stepped on.
// See: context/lib/scripting.md §2 (Reaction composition), §12 (Entity addressing)

use postretro_entities::components::light::LightComponent;
use postretro_entities::reactions::system_commands::SystemReactionCommand;
use postretro_entities::{ComponentKind, ScriptCtx, SlotValue};
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ModManifestResult, ScriptRuntime, ScriptRuntimeConfig};

use super::level_host::Level;
use super::map_groups_test_map::{RoomMap, copy_at, copy_of, doors, load, step_on};

const NAME: &str = "dart_trap";

/// Springs one copy's launchers and lamps from any of that copy's plates.
const TRAPS_TS: &str = r#"
import { defineReaction, getMapGroups } from "postretro";

export function setupLevel() {
  const traps = getMapGroups("dart_trap").map((trap) => {
    const plates = trap.getMapEntities("trigger", { tag: "plate" });
    const launchers = trap.getMapEntities("trap", { tag: "launcher" });
    const lamps = trap.getMapEntities("light", { tag: "warning" });
    const spring = defineReaction([
      lamps.map((lamp) => lamp.fade({ from: 0, to: 1, periodMs: 800 })),
      launchers.map((launcher) => launcher.fire()),
    ]);
    return { spring, steps: plates.map((plate) => plate.on("enter", [spring])) };
  });
  return {
    reactions: traps.map((t) => t.spring),
    triggerEvents: traps.flatMap((t) => t.steps),
  };
}
"#;

const TRAPS_LUAU: &str = r#"
local Postretro = require("postretro")

function setupLevel(_ctx)
  local reactions = {}
  local triggerEvents = {}
  for _, trap in Postretro.getMapGroups("dart_trap") do
    local body = {}
    for _, lamp in trap:getMapEntities("light", { tag = "warning" }) do
      table.insert(body, lamp:fade({ from = 0, to = 1, periodMs = 800 }))
    end
    for _, launcher in trap:getMapEntities("trap", { tag = "launcher" }) do
      table.insert(body, launcher:fire())
    end
    local spring = Postretro.defineReaction(body)
    table.insert(reactions, spring)
    for _, plate in trap:getMapEntities("trigger", { tag = "plate" }) do
      table.insert(triggerEvents, plate:on("enter", { spring }))
    end
  end
  return { reactions = reactions, triggerEvents = triggerEvents }
end
"#;

/// Whole traps, the first two linked and the rest plain copies of them.
fn traps(copies: i32) -> RoomMap {
    let mut map = RoomMap::for_copies(copies);
    for copy in 0..copies {
        let id = (copy + 1).to_string();
        map.group(&id, NAME, if copy < 2 { "{dart}" } else { "" });
        map.plate(copy, &id);
        map.launcher(copy, &id);
        map.lamp(copy, &id);
    }
    map
}

/// The copy each shot came from, in order.
fn shots(level: &Level) -> Vec<i32> {
    let shots = level.shots.iter();
    shots.map(|shot| copy_of(level, shot.trap)).collect()
}

/// The copies whose lamp a script has lit.
fn lit(level: &Level) -> Vec<i32> {
    let registry = level.ctx.registry.borrow();
    let mut copies: Vec<i32> = registry
        .query_by_component_and_tag(ComponentKind::Light, Some("warning"))
        .map(|(id, _)| registry.get_component::<LightComponent>(id).unwrap())
        .filter(|light| {
            let animation = light.animation.as_ref();
            animation.is_some_and(|animation| animation.brightness.is_some())
        })
        // A light keeps its place in its component, not in a transform.
        .map(|light| copy_at(light.origin[2]))
        .collect();
    copies.sort_unstable();
    copies
}

/// Every lamp in the level holds a place in the animated bake.
fn assert_every_lamp_is_reserved(world: &LevelWorld, lamps: usize) {
    let warning: Vec<_> = world
        .lights
        .iter()
        .filter(|light| light.tags.iter().any(|tag| tag == "warning"))
        .collect();
    assert_eq!(warning.len(), lamps);
    for light in warning {
        assert!(!light.is_dynamic);
        assert!(
            light.animated_slot.is_some(),
            "the build saw the script light it"
        );
    }
}

#[test]
fn a_plate_springs_its_own_copy_of_the_trap_in_both_languages() {
    for (file, script) in [("traps.ts", TRAPS_TS), ("traps.luau", TRAPS_LUAU)] {
        let mut map = traps(3);
        map.script(file, script);
        let world = map.compile();
        assert_every_lamp_is_reserved(&world, 3);

        let mut level = Level::install(world);
        level.run(1);
        assert_eq!((shots(&level), lit(&level)), (vec![], vec![]), "{file}");
        step_on(&mut level, 1);
        assert_eq!((shots(&level), lit(&level)), (vec![1], vec![1]), "{file}");
        step_on(&mut level, 0);
        assert_eq!(shots(&level), [1, 0], "{file}");
        assert_eq!(lit(&level), [0, 1], "{file}");

        // Reactions are copied from the registry again; the members they name stay.
        level.app.rebuild_reactions_after_staged_commit();
        step_on(&mut level, 2);
        assert_eq!(shots(&level), [1, 0, 2], "{file}");
        assert_eq!(lit(&level), [0, 1, 2], "{file}");
    }
}

// The script stays as it was: a fourth copy joins, one gains a second plate,
// and two each lose a part.
#[test]
fn uneven_copies_load_and_each_whole_one_still_works() {
    let mut map = RoomMap::for_copies(5);
    let parts = [
        // Copy, its plates' spots, whether it has a launcher.
        (0, vec![0, 4], true),
        (1, vec![], true),
        (2, vec![2], false),
        (3, vec![3], true),
    ];
    for (copy, plates, launcher) in &parts {
        let id = (copy + 1).to_string();
        map.group(&id, NAME, "");
        for &spot in plates {
            map.plate(spot, &id);
        }
        if *launcher {
            map.launcher(*copy, &id);
        }
        map.lamp(*copy, &id);
    }
    map.script("traps.ts", TRAPS_TS);

    let mut level = Level::install(map.compile());
    // The launcher with two plates gets its weapon's recovery time between them.
    for (spot, shot, lamps) in [
        (4, vec![0], vec![0]),
        (3, vec![0, 3], vec![0, 3]),
        (2, vec![0, 3], vec![0, 2, 3]),
        (0, vec![0, 3, 0], vec![0, 2, 3]),
    ] {
        step_on(&mut level, spot);
        assert_eq!(shots(&level), shot, "after spot {spot}");
        assert_eq!(lit(&level), lamps, "after spot {spot}");
    }
}

#[test]
fn a_level_change_and_a_restart_leave_no_map_group_behind() {
    let mut map = traps(2);
    map.script("traps.ts", TRAPS_TS);
    let with_groups = map.compile_bytes();
    let mut bare = RoomMap::for_copies(1);
    bare.script(
        "bare.ts",
        r#"
        import { defineReaction, getMapGroups } from "postretro";
        import { playSound } from "postretro/ui";
        export const setupLevel = () => ({
          reactions: [defineReaction(`${getMapGroups("dart_trap").length} traps`, playSound("ding"))],
        });
        "#,
    );

    let mut level = Level::install(load(&with_groups));
    level.reinstall(bare.compile());
    let wire = level.wire.clone().expect("the script ran");
    assert!(wire.contains("0 traps"), "{wire}");
    assert!(level.ctx.registry.borrow().map_groups().groups().is_empty());

    // Back to the first level, then a restart of it.
    for _ in 0..2 {
        level.reinstall(load(&with_groups));
        assert_eq!(level.ctx.registry.borrow().map_groups().groups().len(), 2);
        level.shots.clear();
        for copy in [1, 0] {
            step_on(&mut level, copy);
        }
        assert_eq!(shots(&level), [1, 0]);
    }
}

#[test]
fn a_path_node_command_on_one_copys_door_moves_that_door_alone() {
    let mut map = RoomMap::for_copies(2);
    for copy in 0..2 {
        let id = (copy + 1).to_string();
        map.group(&id, "blast_door", "");
        map.door(copy, &id, "door", false, 64);
        map.plate(copy, &id);
    }
    map.script(
        "doors.ts",
        r#"
        import { defineReaction, getMapGroups } from "postretro";
        export function setupLevel() {
          const doors = getMapGroups("blast_door").map((group) => {
            const [door] = group.getMapEntities("mover");
            const [plate] = group.getMapEntities("trigger");
            const open = defineReaction(door.goToPathNode("open"));
            return { open, step: plate.on("enter", [open]) };
          });
          return { reactions: doors.map((d) => d.open), triggerEvents: doors.map((d) => d.step) };
        }
        "#,
    );
    let mut level = Level::install(map.compile());
    let closed = doors(&level);
    step_on(&mut level, 1);
    level.run(60);
    let moved: Vec<bool> = doors(&level)
        .iter()
        .zip(&closed)
        .map(|(now, closed)| now.position != closed.position)
        .collect();
    assert_eq!(moved, [false, true]);
}

/// Sounds queued since the last call, in name order.
fn sounds(level: &Level) -> Vec<String> {
    let mut sounds: Vec<String> = level
        .ctx
        .system_commands
        .take_ordered()
        .into_iter()
        .filter_map(|(_, command)| match command {
            SystemReactionCommand::PlaySound { sound, .. } => Some(sound),
            _ => None,
        })
        .collect();
    sounds.sort_unstable();
    sounds
}

/// `copies` plates, each in its own copy of a group named `bell`.
fn bells(copies: i32, file: &'static str, script: &str) -> RoomMap {
    let mut map = RoomMap::for_copies(copies);
    for copy in 0..copies {
        let id = (copy + 1).to_string();
        map.group(&id, "bell", "");
        map.plate(copy, &id);
    }
    map.script(file, script);
    map
}

// Each unnamed reaction is defined once per copy and bound to that copy's plate.
#[test]
fn an_unnamed_reaction_defined_for_every_copy_runs_once_a_press() {
    let map = bells(
        3,
        "bells.ts",
        r#"
        import { defineReaction, defineStore, fire, getMapGroups, runtime, updateState } from "postretro";
        import { playSound } from "postretro/ui";
        const store = defineStore("closetReveal", {
          alarm: { type: "number", default: 0, network: "shared" },
        });
        export function setupLevel() {
          const bells = getMapGroups("bell").map((bell) => {
            const chime = defineReaction(playSound("chime"));
            const bound = [
              defineReaction(playSound("ding")),
              defineReaction(playSound("dong")),
              defineReaction(updateState(store.alarm, runtime.add(runtime.read(store.alarm), 1))),
              defineReaction(fire(chime)),
            ];
            const steps = bell.getMapEntities("trigger").map((plate) => plate.on("enter", bound));
            return { reactions: [chime, ...bound], steps };
          });
          return {
            reactions: bells.flatMap((b) => b.reactions),
            triggerEvents: bells.flatMap((b) => b.steps),
          };
        }
        "#,
    );
    let logs = postretro_test_log_capture::LogCapture::start();
    let mut level = Level::install(map.compile());
    logs.assert_not_logged(log::Level::Warn, "duplicate active reaction name");
    sounds(&level);
    for (press, copy) in [(1.0, 2), (2.0, 0)] {
        step_on(&mut level, copy);
        assert_eq!(sounds(&level), ["chime", "ding", "dong"], "copy {copy}");
        let slots = level.ctx.slot_table.borrow();
        let counter = slots.get("closetReveal.alarm").unwrap();
        assert_eq!(counter.value, Some(SlotValue::Number(press)));
    }
}

#[test]
fn a_shared_unnamed_wait_runs_for_each_copys_plate() {
    let map = bells(
        2,
        "bells.ts",
        r#"
        import { defineReaction, getMapGroups, wait } from "postretro";
        import { playSound } from "postretro/ui";
        export function setupLevel() {
          const bells = getMapGroups("bell").map((bell) => {
            const late = defineReaction([wait(1500), playSound("late")]);
            const [plate] = bell.getMapEntities("trigger");
            return { late, step: plate.on("enter", [late]) };
          });
          return { reactions: bells.map((b) => b.late), triggerEvents: bells.map((b) => b.step) };
        }
        "#,
    );
    let mut level = Level::install(map.compile());
    sounds(&level);
    step_on(&mut level, 0);
    step_on(&mut level, 1);
    assert!(sounds(&level).is_empty(), "both waits are still running");
    level.run(120);
    assert_eq!(sounds(&level), ["late", "late"]);
}

/// What a mod's TypeScript start script hands the engine.
fn mod_manifest(source: &str) -> ModManifestResult {
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let config = ScriptRuntimeConfig {
        skip_identity_enforcement: true,
        ..Default::default()
    };
    let mut runtime = ScriptRuntime::new(&primitives, &config, &ctx).unwrap();
    let mod_root = tempfile::tempdir().unwrap();
    let entry = mod_root.path().join("mod.ts");
    std::fs::write(&entry, source).unwrap();
    let bundle = postretro_script_compiler::bundle_entry(&entry).expect("the mod bundles");
    std::fs::write(mod_root.path().join("start-script.js"), bundle).unwrap();
    runtime
        .run_mod_init(mod_root.path())
        .expect("the mod starts");
    runtime.mod_manifest().unwrap().clone()
}

const LEVEL_DING_TS: &str = r#"
import { defineReaction, getMapEntities } from "postretro";
import { playSound } from "postretro/ui";
export function setupLevel() {
  const ding = defineReaction(playSound("ding"));
  return {
    reactions: [ding],
    triggerEvents: getMapEntities("trigger").map((plate) => plate.on("enter", [ding])),
  };
}
"#;

const LEVEL_DING_LUAU: &str = r#"
local Postretro = require("postretro")
local UI = require("postretro/ui")
function setupLevel(_ctx)
  local ding = Postretro.defineReaction(UI.playSound("ding"))
  local steps = {}
  for _, plate in Postretro.getMapEntities("trigger") do
    table.insert(steps, plate:on("enter", { ding }))
  end
  return { reactions = { ding }, triggerEvents = steps }
end
"#;

#[test]
fn an_unnamed_reaction_in_two_mod_sets_and_the_level_runs_once() {
    let manifest = mod_manifest(
        r#"
        import { defineMod, defineReaction, scopeReactions } from "postretro";
        import { playSound } from "postretro/ui";
        const ding = defineReaction(playSound("ding"));
        export default defineMod({
          name: "bells", id: "test.bells", version: "1",
          reactions: [...scopeReactions(["crypt"], [ding]), ...scopeReactions(["attic"], [ding])],
        });
        "#,
    );
    assert_eq!(manifest.reactions.len(), 2);
    let world = bells(2, "bells.ts", LEVEL_DING_TS).compile_bytes();
    let mut level = Level::install(load(&world));
    for tags in [&["crypt"][..], &["attic"], &["crypt", "attic"]] {
        level.level_tags = tags.iter().map(|tag| tag.to_string()).collect();
        let replace = |level: &Level, reactions| {
            let mut data = level.ctx.data_registry.borrow_mut();
            data.replace_global_reactions(reactions);
        };
        replace(&level, manifest.reactions.clone());
        level.reinstall(load(&world));
        sounds(&level);
        step_on(&mut level, 0);
        assert_eq!(sounds(&level), ["ding"], "in {tags:?}");

        replace(&level, Vec::new());
        level.app.rebuild_reactions_after_staged_commit();
        step_on(&mut level, 1);
        assert_eq!(sounds(&level), ["ding"], "in {tags:?}, dropped by the mod");
    }
}

// The two languages derive different names from one body.
#[test]
fn a_typescript_mod_and_a_luau_level_each_run_their_own_unnamed_reaction() {
    let manifest = mod_manifest(
        r#"
        import { defineMod, defineReaction, defineTriggerEvent } from "postretro";
        import { playSound } from "postretro/ui";
        const ding = defineReaction(playSound("ding"));
        export default defineMod({
          name: "bells", id: "test.bells", version: "1",
          reactions: [ding],
          triggerEvents: [defineTriggerEvent({ tag: "plate", event: "enter", fire: [ding] })],
        });
        "#,
    );
    let world = bells(1, "bells.luau", LEVEL_DING_LUAU).compile_bytes();
    let mut level = Level::install(load(&world));
    {
        let mut data = level.ctx.data_registry.borrow_mut();
        data.replace_global_reactions(manifest.reactions.clone());
        data.replace_global_trigger_events(manifest.trigger_events.clone());
    }
    level.reinstall(load(&world));
    sounds(&level);
    step_on(&mut level, 0);
    assert_eq!(sounds(&level), ["ding", "ding"]);
}
