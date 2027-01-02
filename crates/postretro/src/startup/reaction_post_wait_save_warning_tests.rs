//! Steps a take or a sale runs after a `wait`, which a quit in between loses,
//! are named as the level loads.
//! See: context/lib/testing_guide.md · context/lib/items.md §6

use postretro_test_log_capture::LogCapture;

use super::item_level_fixture_tests::{install, mod_with, place};
use super::map_groups_test_map::RoomMap;

const MOD: &str = r#"
import { defineTransaction, fire, transacted, wait } from "postretro";
const progress = defineStore("progress", {
  skill: { type: "number", default: 0, perOwner: true, persist: true, network: "ownerPrivate" },
  run: { type: "number", default: 0, persist: "run" },
  door: { type: "number", default: 0 },
});
const sale = defineTransaction({ cost: [tokens.amount(1)], gives: [shells.amount(8)] });
const load = (reactions: unknown[], triggers: unknown[]) => defineMod({
  ...base, entities: [...items, body([])], stores: [progress], transactions: [sale],
  reactions, playerEvents: triggers,
} as never);
const raise = updateState(progress.run, read(progress.run).plus(1));
const openDoor = updateState(progress.door, read(progress.door).plus(1));
"#;

fn warnings(ending: &str) -> Vec<String> {
    warnings_of(ending, None)
}

/// Load the mod with `ending`, on a level that runs `script`, with a door and a
/// medkit whose `on_taken` is `levelTake`. What is said of a quit.
fn warnings_of(ending: &str, script: Option<&str>) -> Vec<String> {
    let log = LogCapture::start();
    let mut map = RoomMap::for_copies(1);
    map.door(0, "", "gate", false, 32);
    if let Some(script) = script {
        map.script("arena.ts", script);
    }
    place(
        &mut map,
        "item_spawn",
        [0, 0],
        &[
            ("item", "medkit"),
            ("on_taken", "levelTake"),
            ("_tags", "kit"),
        ],
    );
    let level = install(&mod_with(&format!("{MOD}\n{ending}")), map.compile());
    drop(level);
    log.records()
        .into_iter()
        .map(|record| record.message)
        .filter(|message| message.contains("a quit in between keeps"))
        .collect()
}

#[test]
fn p37_warns_on_post_wait_persisted_write_or_grant_including_fire_and_example_stays_clean() {
    // Each step past the `wait`, in a reaction of a take.
    for (step, work) in [
        (
            "players().grantHealth(5)",
            "changes what its player carries",
        ),
        (
            "players().grantResource(shells, 1)",
            "changes what its player carries",
        ),
        (
            "players().takeResource(shells, 1)",
            "changes what its player carries",
        ),
        (
            "players().addSlot(progress.skill, 1)",
            "writes saved slot `progress.skill`",
        ),
        ("raise", "writes saved slot `progress.run`"),
    ] {
        for (late, expected) in [(true, 1), (false, 0)] {
            let steps = match late {
                true => format!("[wait(500), {step}]"),
                false => format!("[{step}, wait(500)]"),
            };
            for trigger in ["pickedUp(medkit)", "pickedUp()", "transacted()"] {
                let warned = warnings(&format!(
                    "const late = defineReaction(\"lateStep\", () => {steps} as never);
                     export default load([late], [players().on({trigger}, [late])]);"
                ));
                let case = format!("{trigger}: {steps}");
                assert_eq!(warned.len(), expected, "{case}: {warned:?}");
                for warning in warned {
                    assert!(warning.contains("reaction `lateStep`"), "{warning}");
                    assert!(warning.contains(work), "{warning}");
                }
            }
        }
    }

    // Reached through `fire`, past a `wait` of its own or of what fires it, and
    // through the map's `on_taken`.
    for ending in [
        r#"const heal = defineReaction("heal", () => [wait(500), raise] as never);
           const take = defineReaction("take", () => [fire(heal)] as never);
           export default load([heal, take], [players().on(pickedUp(), [take])]);"#,
        r#"const heal = defineReaction("heal", raise);
           const take = defineReaction("take", () => [wait(500), fire(heal)] as never);
           export default load([heal, take], [players().on(pickedUp(), [take])]);"#,
        r#"const heal = defineReaction("heal", raise);
           const take = defineReaction("levelTake", () => [wait(500), fire(heal)] as never);
           export default load([heal, take], []);"#,
    ] {
        let warned = warnings(ending);
        assert_eq!(warned.len(), 1, "{ending}: {warned:?}");
        assert!(warned[0].contains("reaction `heal`"), "{warned:?}");
    }

    // What Continue undoes in any case, and what no take or sale runs.
    for ending in [
        r#"const take = defineReaction("take", () => [wait(500), openDoor] as never);
           export default load([take], [players().on(pickedUp(), [take])]);"#,
        r#"const shoot = defineReaction("shoot", () => [wait(500), raise] as never);
           export default load([shoot], [players().on(shotFired(), [shoot])]);"#,
    ] {
        assert_eq!(warnings(ending), Vec::<String>::new(), "{ending}");
    }
}

#[test]
fn a_level_scripts_taken_event_warns_for_a_late_heal_and_not_for_a_late_door() {
    let script = |steps: &str| {
        format!(
            r#"import {{ defineReaction, getMapEntities, players, wait }} from "postretro";
            export function setupLevel() {{
              const gate = getMapEntities("mover", {{ tag: "gate" }});
              const kit = getMapEntities("itemSpawn", {{ tag: "kit" }});
              const taken = defineReaction("gateTaken", [{steps}]);
              return {{ reactions: [taken], itemEvents: kit.map((k) => k.on("taken", [taken])) }};
            }}"#
        )
    };
    let door = "gate.flatMap((door) => door.start())";
    let heal = "players().grantHealth(5)";
    for (steps, expected) in [
        (format!("{door}, wait(500), {heal}"), 1),
        (
            format!("{heal}, wait(500), {door}, kit.map((k) => k.fire())"),
            0,
        ),
    ] {
        let warned = warnings_of("export default load([], []);", Some(&script(&steps)));
        assert_eq!(warned.len(), expected, "{steps}: {warned:?}");
        for warning in warned {
            assert!(warning.contains("reaction `gateTaken`"), "{warning}");
        }
    }
}
