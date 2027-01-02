//! A mod's shop on a compiled level: plates that sell, a gun on a shelf, and
//! what each player event heard of it.
//! See: context/lib/testing_guide.md · context/lib/items.md §4

mod transaction_events_tests;
mod transaction_hot_reload_tests;
mod transaction_inside_tests;
mod transaction_life_gate_tests;
mod transaction_preread_tests;
mod transaction_reentry_and_order_tests;
mod transaction_upgrade_tests;
mod transaction_vault_tests;
mod transaction_vending_tests;

use postretro_entities::{AmmoReserve, PlayerKey};
use postretro_foundation::Seat;
use postretro_foundation::asks::Ask;
use postretro_level_loader::LevelWorld;

use super::item_level_fixture_tests::{AWAY, carried, install, mod_with, stand_on};
use super::level_host::Level;
use super::map_groups_test_map::{RoomMap, box_brush};

/// What is for sale, and a resource that counts each event heard.
const SHOP_TS: &str = r#"
import { defineTransaction, refused, transacted } from "postretro";
import { loadLevel } from "postretro/ui";

const cash = defineResource({ max: 999 });
const slugs = defineResource({ max: 50 });
const xp = defineResource({ max: 999 });
const heard = (name: string) => defineResource(name, { max: 999 });
const tallies = {
  sold: heard("sold"), vended: heard("vended"), denied: heard("denied"), machineDenied: heard("machineDenied"),
  rackDenied: heard("rackDenied"), racked: heard("racked"), opened: heard("opened"),
};
const tally = (name: keyof typeof tallies) =>
  defineReaction(`tally.${name}`, (on: PlayerEventParams) => on.player.grantResource(tallies[name], 1));

const skills = defineStore("skills", {
  vigor: { type: "number", default: 0, range: [0, 2], perOwner: true, network: "ownerPrivate" },
});
const vault = defineStore("vault", {
  open: { type: "number", default: 0, range: [0, 1], network: "shared", persist: "run" },
});

const vend = defineTransaction({ cost: [cash.amount(50)], gives: [slugs.amount(8)] });
const raiseVigor = defineTransaction({
  cost: [xp.amount(read(skills.vigor).plus(1).times(100))], gives: [skills.vigor.amount(1)],
});
const openVault = defineTransaction({ cost: [cash.amount(500)], gives: [vault.open.amount(1)] });
const penny = defineTransaction({ cost: [cash.amount(1)], gives: [xp.amount(1)] });
const gift = defineTransaction({ gives: [xp.amount(1)] });

const rackGun = defineEntity({
  canonicalName: "rack_gun",
  components: {
    weapon: { damage: 1, range: 64, resolution: "hitscan", primary: shot },
    touchable: { mode: "press", radius: 3 },
  },
});
// What its second part gives is counted before its first is handed over.
const bundled = [slugs.amount(5), xp.amount(read(slugs.current))];
const bundle = defineEntity({ canonicalName: "bundle", components: { touchable: { gives: bundled, radius: 0.5 } } });
const sellBundle = defineTransaction({ cost: [slugs.amount(2)], gives: [cash.amount(5), xp.amount(read(slugs.current))] });
const { occupancy } = getGameState();
// Sold at the counter alone, for more to each in the queue.
const atCounter = defineTransaction({
  cost: [cash.amount(read(occupancy.tag("queue").occupants).plus(10))], gives: [xp.amount(1)],
  when: read(occupancy.tag("counter").inside),
});
const counts = [
  players().on(transacted(), [tally("sold")]),
  players().on(transacted(vend), [tally("vended")]),
  players().on(refused(), [tally("denied")]),
  players().on(refused(vend), [tally("machineDenied")]),
  players().on(refused(rackGun), [tally("rackDenied")]),
  players().on(pickedUp(rackGun), [tally("racked")]),
  players().on(becomes(read(vault.open).ge(1)), [tally("opened")]),
];
const shopWith = (reactions: unknown[], playerEvents: unknown[], player = body([])) => defineMod({
  ...base,
  resources: [...base.resources, cash, slugs, xp, ...Object.values(tallies)],
  stores: [skills, vault],
  transactions: [vend, raiseVigor, openVault, penny, gift, sellBundle, atCounter],
  entities: [...items, rackGun, bundle, player],
  reactions: [
    ...(Object.keys(tallies) as (keyof typeof tallies)[]).map(tally), ...reactions,
  ],
  playerEvents: [...counts, ...playerEvents],
} as never);
"#;

/// Each plate asks for the transaction it is tagged with.
const LEVEL_TS: &str = r#"
import { defineReaction, getMapEntities } from "postretro";
import type { TriggerEventParams } from "postretro";
const names = ["vend", "raiseVigor", "openVault", "penny", "sellBundle", "atCounter"];
const asks = names.map((name) =>
  defineReaction(`ask.${name}`, (on: TriggerEventParams) =>
    on.activators.transact({ kind: "transaction", name })));
export function setupLevel() {
  return {
    reactions: asks,
    triggerEvents: names.flatMap((tag, index) =>
      getMapEntities("trigger", { tag }).map((t) => t.on("enter", [asks[index]]))),
  };
}
"#;

const PLATE: [i32; 2] = [64, 0];

/// A level with one plate, and with `shelf` a gun for 400 cash in sight of it.
fn level_with(plate: &str, shelf: bool) -> LevelWorld {
    level_worked_by("touch", plate, shelf)
}

/// A plate of `tags` at [`PLATE`].
fn add_plate(map: &mut RoomMap, activation: &str, tags: &str) {
    let [x, y] = PLATE;
    map.entity(
        &[
            ("classname", "trigger_volume"),
            ("activation", activation),
            ("fire_mode", "multiple"),
            ("rearm_ms", "0"),
            ("_tags", tags),
        ],
        &box_brush([x - 16, y - 16, 0], [x + 16, y + 16, 48]),
    );
}

/// [`level_with`], its plate worked by `activation`.
fn level_worked_by(activation: &str, plate: &str, shelf: bool) -> LevelWorld {
    let mut map = RoomMap::for_copies(3);
    add_plate(&mut map, activation, plate);
    let [x, y] = PLATE;
    if shelf {
        // A metre ahead of who stands on the plate, at the height of their eye.
        let origin = format!("{} {y} 67", x + 40);
        map.entity(
            &[
                ("classname", "item_spawn"),
                ("origin", origin.as_str()),
                ("item", "rack_gun"),
                ("price", "400"),
                ("price_resource", "cash"),
            ],
            "",
        );
    }
    sells_by_plate(map)
}

fn sells_by_plate(mut map: RoomMap) -> LevelWorld {
    map.script("shop.ts", LEVEL_TS);
    map.compile()
}

/// Put the player's count of `resource` at `count`.
fn hold(level: &Level, resource: &str, count: u32) {
    let mut registry = level.ctx.registry.borrow_mut();
    let mut reserve = registry
        .get_component::<AmmoReserve>(level.pawn)
        .unwrap()
        .clone();
    reserve.set_exact(resource, count);
    registry.set_component(level.pawn, reserve).unwrap();
}

struct Shop {
    level: Level,
}

impl Shop {
    fn open(plate: &str, shelf: bool) -> Self {
        Self::open_with(plate, shelf, "export default shopWith([], []);")
    }

    /// A shop whose mod ends in `rest`.
    fn open_with(plate: &str, shelf: bool, rest: &str) -> Self {
        Self::open_in(level_with(plate, shelf), rest)
    }

    fn open_in(world: LevelWorld, rest: &str) -> Self {
        let source = mod_with(&format!("{SHOP_TS}\n{rest}"));
        let mut level = install(&source, world);
        level
            .ctx
            .registry
            .borrow_mut()
            .bind_pawn_seat(level.pawn, Seat(0));
        level.run(5);
        Self { level }
    }

    fn hold(&self, resource: &str, count: u32) {
        hold(&self.level, resource, count);
    }

    fn count(&self, resource: &str) -> u32 {
        carried(&self.level, resource)
    }

    fn counts<const N: usize>(&self, resources: [&str; N]) -> [u32; N] {
        resources.map(|resource| self.count(resource))
    }

    /// The player's button asks `times` for the transaction `name`, for the next
    /// tick to answer.
    fn press(&self, name: &str, times: usize) {
        let player = PlayerKey::Seat(Seat(0));
        for _ in 0..times {
            let ask = Ask::transaction(name);
            self.level.ctx.asks.borrow_mut().push(player, ask);
        }
    }

    /// Step off the plate if on it, then onto it.
    fn step_on(&mut self) {
        stand_on(&self.level, AWAY);
        self.level.run(3);
        stand_on(&self.level, PLATE);
        self.level.run(1);
    }
}
