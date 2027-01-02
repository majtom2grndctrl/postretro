//! What a run remembers of a level's items, and what quitting does to it: one
//! mod on compiled levels, played through its saves.
//! See: context/lib/testing_guide.md · context/lib/items.md §6

mod dropped_wieldables_persistence_tests;
mod item_save_atomic_quit_tests;
mod item_save_keep_taken_tests;
mod item_save_level_takes_tests;
mod item_save_quit_routes_tests;
mod item_save_transaction_tests;
mod ledger_takes_and_drops_compat_tests;
mod saved_player_limits_tests;
mod saves_on_quit_revert_tests;

use postretro_level_loader::LevelWorld;

use super::item_level_fixture_tests::{AWAY, carried, holds, mod_with, place, point, stand_on};
use super::map_groups_test_map::RoomMap;
use super::saved_game_fixture_tests::{Game, Playing};

/// Each key below is heard by a reaction that raises one slot.
const SAVE_TS: &str = r#"
import { checkpoint, defineAttackMode, defineTransaction, transacted } from "postretro";
const cash = defineResource({ max: 999 });
const xp = defineResource({ max: 999 });
const bullets = defineResource({ max: 999 });
const progress = defineStore("progress", {
  run: { type: "number", default: 0, persist: "run" },
  skill: { type: "number", default: 0, perOwner: true, persist: true, network: "ownerPrivate" },
  world: { type: "number", default: 0, persist: true },
  door: { type: "number", default: 0 },
});
const item = (canonicalName: string, gives: unknown[], keys = {}) => defineEntity({
  canonicalName, components: { touchable: { gives, radius: 0.5, ...keys } },
} as never);
const cashStack = item("cash_stack", [cash.amount(100)]);
const runKey = item("run_key", []);
const cashKey = item("cash_key", [cash.amount(10)]);
const paidKey = item("paid_key", [], { mode: "press", radius: 3 });
const manual = item("manual", []);
const lever = item("lever", [progress.door.amount(1)]);
const cashLever = item("cash_lever", [progress.door.amount(1), cash.amount(10)]);
const doorKey = item("door_key", []);
const shrine = item("shrine", []);
const shellDeal = item("shell_deal", []);
const vigorDeal = item("vigor_deal", []);
const savingDeal = item("saving_deal", []);

const buyShells = defineTransaction({ cost: [cash.amount(50)], gives: [shells.amount(8)] });
const raiseVigor = defineTransaction({ cost: [cash.amount(50)], gives: [progress.skill.amount(1)] });

const raise = (slot: keyof typeof progress, by: number) =>
  defineReaction(`raise.${slot}.${by}`, updateState(progress[slot] as never, read(progress[slot] as never).plus(by) as never));
const raises = [raise("run", 1), raise("run", 10), raise("run", 100), raise("door", 10), raise("world", 1)];
const teach = defineReaction("teach", (on: PlayerEventParams) => on.player.addSlot(progress.skill, 1));
const sells = (name: string, deal: never, ...then: unknown[]) =>
  defineReaction(name, (on: PlayerEventParams) => [on.player.transact(deal), ...then] as never);
const sellShells = sells("sellShells", buyShells as never);
const sellVigor = sells("sellVigor", raiseVigor as never);
const sellAndSave = sells("sellAndSave", buyShells as never, checkpoint("counter"));

const calm = defineAttackMode("calm", { label: "CALM" });
const fan = defineAttackMode("fan", { label: "FAN" });
const revolver = defineEntity({
  canonicalName: "revolver",
  components: {
    weapon: {
      damage: 1, range: 64, resolution: "hitscan", primary: shot,
      modes: [calm, fan], defaultMode: calm,
      ammo: { resource: bullets, magazine: 6, reserve: 12 },
    },
    touchable: { mode: "auto", radius: 0.5 },
  },
});
const heirloom = defineEntity({
  canonicalName: "heirloom",
  components: {
    weapon: { damage: 1, range: 64, resolution: "hitscan", primary: shot },
    touchable: { mode: "auto", radius: 0.5, dropped: { keep: "run" } },
  },
});
const saveMod = (keys: object, loadout: WeaponEntityDescriptor[] = [], more: unknown[] = []) => defineMod({
  ...base,
  resources: [...base.resources, cash, xp, bullets],
  stores: [progress],
  transactions: [buyShells, raiseVigor],
  entities: [
    ...items, cashStack, runKey, cashKey, paidKey, manual, lever, cashLever, doorKey, shrine, shellDeal, vigorDeal,
    savingDeal, revolver, heirloom, ...more, body(loadout),
  ],
  reactions: [...raises, teach, sellShells, sellVigor, sellAndSave],
  playerEvents: [
    players().on(pickedUp(runKey), [raises[0]]),
    players().on(pickedUp(cashKey), [raises[1]]),
    players().on(pickedUp(paidKey), [raises[2]]),
    players().on(pickedUp(doorKey), [raises[3]]),
    players().on(pickedUp(shrine), [raises[4]]),
    players().on(pickedUp(manual), [teach]),
    players().on(pickedUp(shellDeal), [sellShells]),
    players().on(pickedUp(vigorDeal), [sellVigor]),
    players().on(pickedUp(savingDeal), [sellAndSave]),
    players().on(transacted(buyShells), [raises[0]]),
  ],
  ...keys,
} as never);
"#;

const KEEP: &str = "saves: { characterSlots: 2, runSlots: 2 }";
const REVERT: &str = "saves: { characterSlots: 2, runSlots: 2, onQuit: \"revert\" }";
const KEEP_IN_ONE_RUN: &str = "saves: { onQuit: \"keep\" }";
const REVERT_IN_ONE_RUN: &str = "saves: { onQuit: \"revert\" }";

/// An item of the level: its name, where, and the keys of its point.
type Placed = (
    &'static str,
    [i32; 2],
    &'static [(&'static str, &'static str)],
);

/// A point for each of `items`, tagged with its item's name.
fn room(items: &[Placed]) -> LevelWorld {
    let mut map = RoomMap::for_copies(3);
    for &(item, [x, y], keys) in items {
        let own = [("item", item), ("_tags", item)];
        let keys = [&own[..], keys].concat();
        if item == "paid_key" {
            // A metre ahead of who stands there, at the height of their eye.
            let origin = format!("{} {y} 67", x + 40);
            let at = [("classname", "item_spawn"), ("origin", origin.as_str())];
            map.entity(&[&at[..], &keys].concat(), "");
        } else {
            place(&mut map, "item_spawn", [x, y], &keys);
        }
    }
    map.compile()
}

/// A game of two levels, `arena` holding `items` and `hall` nothing, whose mod
/// adds `keys` to its manifest.
fn game(keys: &str, items: &'static [Placed]) -> Game {
    game_ending(&format!("export default saveMod({{ {keys} }});"), items)
}

/// [`game`], its mod ending in `rest`.
fn game_ending(rest: &str, items: &'static [Placed]) -> Game {
    Game {
        source: mod_with(&format!("{SAVE_TS}\n{rest}")),
        levels: vec![
            ("arena", Box::new(move || room(items))),
            ("hall", Box::new(|| room(&[]))),
        ],
        run_slots: &["progress.run"],
    }
}

impl Playing<'_> {
    /// Walk onto what stands at `at`, and off it again.
    fn take_at(&mut self, at: [i32; 2]) {
        stand_on(&self.level, at);
        self.level.frame();
        stand_on(&self.level, AWAY);
        self.level.frame();
    }

    /// Press for what is for sale ahead of `at`.
    fn buy_at(&mut self, at: [i32; 2]) {
        stand_on(&self.level, at);
        self.level.frame();
        self.level.use_pressed = true;
        self.level.frame();
        stand_on(&self.level, AWAY);
        self.level.frame();
    }

    /// Whether the point of `item` has it.
    fn there(&self, item: &str) -> bool {
        holds(&self.level, point(&self.level, item))
    }

    fn cash(&self) -> u32 {
        carried(&self.level, "cash")
    }

    /// The checkpoint the run's file says it reached, and in what level.
    fn saved_at(&self) -> (String, Option<String>) {
        let level = self.run_file().level.unwrap();
        (level.catalog_id, level.checkpoint)
    }
}
