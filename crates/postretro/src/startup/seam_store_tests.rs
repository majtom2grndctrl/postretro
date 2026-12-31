//! One value of a mod's store, which the scripts of two maps with a seam between
//! them both read and write: real scripts, compiled and run by the engine's own
//! runtime, and whole frames.
//! See: context/lib/scripting.md §5 (Durable State Store), §12

use std::path::Path;
use std::sync::OnceLock;

use postretro_entities::SlotValue;
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_loader::LevelWorld;
use postretro_sim::scripting::save_files::{SaveDir, read_document};
use postretro_sim::scripting::state_persistence::PersistedValue;

use super::lifecycle_test_fixtures::script_ctx;
use super::seam_coop_walk_tests::Walk;
use super::seam_doorway_test_fixtures::{INSIDE, OUTSIDE, arrives_from};
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::session_entry_tests::{press, single_player_at_menu};
use super::spawn_pose_handoff_fixtures::MOD_ID;
use super::*;
use crate::scripting::reactions::system_commands::register_system_reaction_primitives;
use crate::session::saves::test_fixtures::{PLAYER, boot};

/// The value. Each write puts one more digit behind the ones it read: 1 from map
/// A, 2 from map B, 3 from the mod. So it holds who wrote it, in order.
const TALLY: &str = "passage.tally";
/// What each map's `levelLoad` found it at.
const FOUND: &str = "passage.found";
/// How often each map's own crossings on it fired.
const HEARD: [&str; 2] = ["passage.heardA", "passage.heardB"];
/// What sets off the mod's own write.
const NUDGE: &str = "passage.nudge";
const DURABLE_KEY: &str = "k00000000000000a1";

const TS_STORE: &str = r#"
import { defineStore } from "postretro";

export const store = defineStore("passage", {
  tally: { type: "number", default: 0, persist: true, network: "shared" },
  found: { type: "number", default: 0 },
  heardA: { type: "number", default: 0 },
  heardB: { type: "number", default: 0 },
  nudge: { type: "number", default: 0 },
});
"#;

const TS_MOD: &str = r#"
import { defineMod, defineReaction, read, updateState } from "postretro";
import { onStateCrossing } from "postretro/ui";
import { store } from "./store";

const nudged = defineReaction("nudged", [
  updateState(store.tally, read(store.tally).times(10).plus(3)),
]);

export default defineMod({
  id: "MOD_ID",
  name: "Passage",
  version: "1",
  stores: [store],
  reactions: [nudged],
  crossings: [onStateCrossing(read(store.nudge).ge(1), [nudged])],
});
"#;

const TS_MAP: &str = r#"
import { defineReaction, read, updateState } from "postretro";
import { onStateCrossing } from "postretro/ui";
import { store } from "./store";

export function setupLevel() {
  const tally = read(store.tally);
  const write = updateState(store.tally, tally.times(10).plus(DIGIT));
  const heard = defineReaction("heard", [
    updateState(store.heardMAP, read(store.heardMAP).plus(1)),
  ]);
  return {
    reactions: [
      defineReaction("levelLoad", [updateState(store.found, tally), write]),
      defineReaction("turn", [write]),
      heard,
    ],
    // One more digit crosses one more of these.
    crossings: [1, 10, 100, 1000, 10000, 100000].map((least) =>
      onStateCrossing(tally.ge(least), [heard]),
    ),
  };
}
"#;

const LUAU_STORE: &str = r#"
local Postretro = require("postretro")
local UI = require("postretro/ui")
local store = Postretro.defineStore("passage", {
  tally = { type = "number", default = 0, persist = true, network = "shared" },
  found = { type = "number", default = 0 },
  heardA = { type = "number", default = 0 },
  heardB = { type = "number", default = 0 },
  nudge = { type = "number", default = 0 },
})
local read, updateState = Postretro.read, Postretro.updateState
"#;

const LUAU_MOD: &str = r#"
local nudged = Postretro.defineReaction("nudged", {
  updateState(store.tally, read(store.tally):times(10):plus(3)),
})

return Postretro.defineMod({
  id = "MOD_ID",
  name = "Passage",
  version = "1",
  stores = { store },
  reactions = { nudged },
  crossings = { UI.onStateCrossing(read(store.nudge):ge(1), { nudged }) },
})
"#;

const LUAU_MAP: &str = r#"
function setupLevel(_ctx)
  local tally = read(store.tally)
  local write = updateState(store.tally, tally:times(10):plus(DIGIT))
  local heard = Postretro.defineReaction("heard", {
    updateState(store.heardMAP, read(store.heardMAP):plus(1)),
  })
  -- One more digit crosses one more of these.
  local crossings = {}
  for i, least in ipairs({ 1, 10, 100, 1000, 10000, 100000 }) do
    crossings[i] = UI.onStateCrossing(tally:ge(least), { heard })
  end
  return {
    reactions = {
      Postretro.defineReaction("levelLoad", { updateState(store.found, tally), write }),
      Postretro.defineReaction("turn", { write }),
      heard,
    },
    crossings = crossings,
  }
end
"#;

/// The mod's start script and its two maps' scripts, as the build ships them.
struct Scripts {
    start: (&'static str, Vec<u8>),
    maps: [DataScriptSection; 2],
}

/// A map's script, with its own name and digit.
fn map_script(source: &str, map: usize) -> String {
    let (name, digit) = [("A", "1"), ("B", "2")][map];
    source.replace("MAP", name).replace("DIGIT", digit)
}

fn typescript() -> &'static Scripts {
    static SCRIPTS: OnceLock<Scripts> = OnceLock::new();
    SCRIPTS.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let bundle = |name: &str, source: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, source).unwrap();
            postretro_script_compiler::bundle_entry(&path)
                .expect("the script bundles")
                .into_bytes()
        };
        std::fs::write(dir.path().join("store.ts"), TS_STORE).unwrap();
        let start = bundle("start-script.ts", &TS_MOD.replace("MOD_ID", MOD_ID));
        Scripts {
            start: ("start-script.js", start),
            maps: [0, 1].map(|map| DataScriptSection {
                compiled_bytes: bundle("map.ts", &map_script(TS_MAP, map)),
                source_path: "map.ts".to_string(),
            }),
        }
    })
}

fn luau() -> &'static Scripts {
    static SCRIPTS: OnceLock<Scripts> = OnceLock::new();
    SCRIPTS.get_or_init(|| {
        let start = [LUAU_STORE, LUAU_MOD].concat().replace("MOD_ID", MOD_ID);
        Scripts {
            start: ("start-script.luau", start.into_bytes()),
            maps: [0, 1].map(|map| DataScriptSection {
                compiled_bytes: map_script(&[LUAU_STORE, LUAU_MAP].concat(), map).into_bytes(),
                source_path: "map.luau".to_string(),
            }),
        }
    })
}

/// The level `id`, with its script of `scripts`.
fn scripted(id: &str, scripts: &Scripts) -> LevelWorld {
    let mut world = level(id);
    let map = usize::from(id != SOURCE);
    world.data_script = Some(scripts.maps[map].clone());
    world
}

/// One language's scripts, compiled once.
type ScriptsOf = fn() -> &'static Scripts;

/// How each language's levels are read, and its scripts.
const LANGUAGES: [(Levels, ScriptsOf); 2] = [
    (|id| scripted(id, typescript()), typescript),
    (|id| scripted(id, luau()), luau),
];

/// The mod's start script runs in `app`, as at boot.
fn start_mod(app: &mut App, scripts: &Scripts) {
    let root = tempfile::tempdir().unwrap();
    let (name, source) = &scripts.start;
    std::fs::write(root.path().join(name), source).unwrap();
    let ledger = format!(r#"{{ "version": 1, "slots": {{ "{TALLY}": "{DURABLE_KEY}" }} }}"#);
    std::fs::write(root.path().join("identity.json"), ledger).unwrap();
    let scripting = &mut app.session.as_mut().unwrap().scripting;
    scripting
        .script_runtime
        .run_mod_init(root.path())
        .expect("the mod starts");
    register_system_reaction_primitives(&mut scripting.system_registry);
    scripting.drain_manifest_registrations();
    list_seam_levels(app);
    give_health(app);
}

/// A party of one in map A, whose progress is saved under `dir`.
fn hosted(levels: Levels, scripts: &Scripts, dir: &Path) -> Party {
    let mut app = seam_app();
    start_mod(&mut app, scripts);
    let session = app.session.as_mut().unwrap();
    session.data_dir = Some(dir.to_path_buf());
    session.player_options.player_id = Some(PLAYER);
    boot(&mut app, None);
    let mut party = Party::hosted_by(app, levels);
    party.stand_host(OUTSIDE);
    party.frames(3);
    party
}

fn number(app: &App, slot: &str) -> f32 {
    let ctx = script_ctx(app);
    let slots = ctx.slot_table.borrow();
    match slots.get(slot).expect("the mod declares it").value {
        Some(SlotValue::Number(value)) => value,
        ref other => panic!("{slot} holds {other:?}"),
    }
}

fn heard(app: &App) -> [f32; 2] {
    HEARD.map(|slot| number(app, slot))
}

/// The value as the world's file holds it, once a save on its way is there.
fn saved(app: &mut App, dir: &Path) -> Option<PersistedValue> {
    crate::session::saves::write_owed_save(app.session.as_mut().unwrap());
    let world = read_document(&SaveDir::new(dir, MOD_ID).world_path());
    world.unwrap()?.slots.get(DURABLE_KEY).cloned()
}

fn nudge(app: &App) {
    let ctx = script_ctx(app);
    let mut slots = ctx.slot_table.borrow_mut();
    let slot = slots.get_mut(NUDGE).unwrap();
    slot.write_value(Some(SlotValue::Number(1.0)));
}

/// The running level's script writes the value.
fn turn(party: &mut Party) {
    press(party.app(), "turn");
    party.frames(3);
}

#[test]
fn each_maps_script_reads_what_the_other_wrote_last_there_and_back() {
    for (levels, scripts) in LANGUAGES {
        let dir = tempfile::tempdir().unwrap();
        let mut party = hosted(levels, scripts(), dir.path());
        assert_eq!(number(party.app(), FOUND), 0.0);
        assert_eq!(number(party.app(), TALLY), 1.0);
        assert_eq!(heard(party.app()), [1.0, 0.0]);
        turn(&mut party);
        assert_eq!(number(party.app(), TALLY), 11.0);
        assert_eq!(heard(party.app()), [2.0, 0.0]);

        party.swap(&[]);
        assert_eq!(number(party.app(), TALLY), 11.0, "the swap keeps it");
        nudge(party.app());
        party.frame();
        assert!(party.app().swap_under_way().is_some());
        assert_eq!(number(party.app(), TALLY), 113.0, "the mod wrote it");
        assert_eq!(
            saved(party.app(), dir.path()),
            Some(PersistedValue::Number(11.0)),
            "the swap's save is what the swap frame read"
        );
        while party.app().swap_under_way().is_some() {
            assert_eq!(heard(party.app()), [2.0, 0.0], "no map's own is live");
            party.frame();
        }
        party.frames(3);
        assert_eq!(number(party.app(), FOUND), 113.0, "B found the last of it");
        assert_eq!(number(party.app(), TALLY), 1132.0, "and went on from there");
        // The mod's write while B was held, and B's own.
        assert_eq!(heard(party.app()), [2.0, 2.0]);
        turn(&mut party);
        assert_eq!(number(party.app(), TALLY), 11322.0);
        assert_eq!(heard(party.app()), [2.0, 3.0]);

        // Out of the door they came by, and back into it.
        party.stand_host(arrives_from(OUTSIDE));
        party.frames(3);
        party.stand_host(arrives_from(INSIDE));
        party.until("the swap back", |party| {
            party.relay.app.running_level_identity() == identity(SOURCE)
        });
        assert!(party.app().swap_under_way().is_some(), "no loading screen");
        party.until_all_play_at(SOURCE);
        assert_eq!(number(party.app(), FOUND), 11322.0, "A found what B left");
        assert_eq!(number(party.app(), TALLY), 113_221.0);
        assert_eq!(heard(party.app()), [3.0, 3.0]);
        assert_eq!(
            saved(party.app(), dir.path()),
            Some(PersistedValue::Number(11322.0))
        );
    }
}

/// The guest's own engine shows `value`, as the host's does.
#[track_caller]
fn both_read(walk: &mut Walk, value: f32) {
    walk.until("the guest reads what the host holds", |walk| {
        number(&walk.walker.view.app, TALLY) == value
    });
    assert_eq!(number(&walk.party.relay.app, TALLY), value);
}

#[test]
fn a_guest_reads_the_shared_value_as_the_host_holds_it_on_both_sides_of_a_swap() {
    for (levels, scripts) in LANGUAGES {
        let dir = tempfile::tempdir().unwrap();
        let party = hosted(levels, scripts(), dir.path());
        let mut view = single_player_at_menu(Vec::new());
        start_mod(&mut view.app, scripts());
        let mut walk = Walk::between(party, view);
        both_read(&mut walk, 1.0);

        walk.party.stand_in_the_door(&[]);
        walk.until("the swap frame", |walk| {
            walk.party.relay.app.swap_under_way().is_some()
        });
        nudge(walk.party.app());
        walk.until("the guest is told of the next level", |walk| {
            walk.walker.loads.last().map(String::as_str) == Some(DESTINATION)
        });
        walk.until("the guest plays there", |walk| {
            walk.walker.runs() == Some(identity(DESTINATION)) && walk.own_pawn().is_some()
        });
        both_read(&mut walk, 132.0);
        press(walk.party.app(), "turn");
        both_read(&mut walk, 1322.0);
    }
}
