//! A shop whose buttons ask the host for things, played by one player, by a
//! host, and by guests who press on their own engine and ask over their own
//! connection.
//! See: context/lib/testing_guide.md §4 · context/lib/items.md §5 · context/lib/ui.md §4

#[path = "menu_ask_tests/menu_ask_commit_tests.rs"]
mod menu_ask_commit_tests;
#[path = "menu_ask_tests/menu_ask_crossing_tests.rs"]
mod menu_ask_crossing_tests;
#[path = "menu_ask_tests/menu_ask_fire_step_tests.rs"]
mod menu_ask_fire_step_tests;
#[path = "menu_ask_tests/menu_ask_leave_tests.rs"]
mod menu_ask_leave_tests;
#[path = "menu_ask_tests/menu_ask_place_tests.rs"]
mod menu_ask_place_tests;
#[path = "menu_ask_tests/menu_ask_queue_tests.rs"]
mod menu_ask_queue_tests;
#[path = "menu_ask_tests/menu_ask_rate_tests.rs"]
mod menu_ask_rate_tests;
#[path = "menu_ask_tests/menu_ask_shop_tests.rs"]
mod menu_ask_shop_tests;
#[path = "menu_ask_tests/menu_ask_stock_tests.rs"]
mod menu_ask_stock_tests;
#[path = "menu_ask_tests/menu_transaction_tests.rs"]
mod menu_transaction_tests;
#[path = "menu_ask_tests/player_request_tests.rs"]
mod player_request_tests;
#[path = "menu_ask_tests/shared_plate_tests.rs"]
mod shared_plate_tests;
#[path = "menu_ask_tests/taken_menu_tests.rs"]
mod taken_menu_tests;

use postretro_entities::{AmmoReserve, EntityId, SlotValue};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::ui::expressions::retain_trees_with_bound_expressions;
use postretro_sim::life_state_commands::set_life_state;
use postretro_sim::scripting_systems::reaction_scheduler::SchedulerRole;
use postretro_ui::modal_stack::ScopeTier;

use super::lifecycle_test_fixtures::script_ctx;
use super::open_menu_test_fixtures::*;
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::app::window_modes::menu_tests::draw_data;
use crate::coop_fixture_tests::initialize_mod;
use crate::netcode::NetEndpoint;
use crate::startup::item_level_fixture_tests::mod_with;

const NEAR: u64 = 41;
const FAR: u64 = 42;

/// The mod over the item tests' own: what is for sale, what may be asked for,
/// the menus that ask, and a per-player resource that counts each thing heard.
const SHOP_TS: &str = r#"
import {
  definePlayerRequest, defineTransaction, fire, inLifeState, refused, requested, transacted, wait,
} from "postretro";
import {
  Button, Text, Tree, VStack, closeDialog, defineUiTree, loadLevel, openMenu, playSound, showDialog,
} from "postretro/ui";

const { occupancy } = getGameState();
const cash = defineResource({ max: 999 });
const slugs = defineResource({ max: 24 });
const xp = defineResource({ max: 999 });
const snacks = defineResource({ max: 99 });
const heard = (name: string) => defineResource(name, { max: 999 });
const tallies = {
  sold: heard("sold"), denied: heard("denied"), vended: heard("vended"), empty: heard("empty"),
  called: heard("called"), calledUp: heard("calledUp"),
};

const skills = defineStore("skills", {
  vigor: { type: "number", default: 0, range: [0, 2], perOwner: true, network: "ownerPrivate" },
  lamp: { type: "number", default: 0, range: [0, 1], perOwner: true, network: "ownerPrivate" },
});
const stock = defineStore("stock", {
  bombs: { type: "number", default: 1, range: [0, 9], network: "shared" },
  pass: { type: "number", default: 0, range: [0, 1], network: "shared", persist: "run" },
});

const tradeGun = defineEntity({
  canonicalName: "trade_gun",
  components: {
    weapon: { damage: 1, range: 64, resolution: "hitscan", primary: shot },
    touchable: { mode: "press", radius: 1, ifOwned: [slugs.amount(8)] },
  },
});

const vigorPrice = read(skills.vigor).plus(1).times(100);
const vend = defineTransaction({ cost: [cash.amount(50)], gives: [slugs.amount(8)] });
const vendHere = defineTransaction({
  cost: [cash.amount(50)], gives: [slugs.amount(8)], when: read(occupancy.tag("counter").inside),
});
const snack = defineTransaction({ cost: [cash.amount(50)], gives: [snacks.amount(1)] });
const penny = defineTransaction({ cost: [cash.amount(1)], gives: [xp.amount(1)] });
const bomb = defineTransaction({ cost: [cash.amount(20), stock.bombs.amount(1)], gives: [xp.amount(1)] });
const pass = defineTransaction({ cost: [cash.amount(100)], gives: [stock.pass.amount(1)] });
const raiseVigor = defineTransaction({ cost: [xp.amount(vigorPrice)], gives: [skills.vigor.amount(1)] });
const gunForSlugs = defineTransaction({ cost: [slugs.amount(20)], gives: [tradeGun] });
const gunForCash = defineTransaction({ cost: [cash.amount(50)], gives: [tradeGun] });
// For sale at no button and no dialog.
const openVault = defineTransaction({ cost: [cash.amount(500)], gives: [xp.amount(500)] });

const respawnMe = definePlayerRequest();
const useLamp = definePlayerRequest();
const callOut = definePlayerRequest();
const shopAndGo = definePlayerRequest();
const nobodyHears = definePlayerRequest();

const reactions: unknown[] = [];
const react = (name: string, body: unknown) => {
  const reaction = defineReaction(name, body as never);
  reactions.push(reaction);
  return reaction as never;
};
const tally = (name: keyof typeof tallies) =>
  react(`tally.${name}`, (on: PlayerEventParams) => on.player.grantResource(tallies[name], 1));
react("shop.buyAndClose", [playSound("click"), fire(vend), closeDialog()]);
react("shop.buyLater", [wait(200), fire(vend)]);
react("shop.offerLamp", showDialog("confirm", useLamp));

const events = [
  players().on(transacted(), [tally("sold")]),
  players().on(transacted(vend), [tally("vended")]),
  players().on(refused(), [tally("denied"), react("buzz", openMenu("buzzer"))]),
  players().on(becomes(read(slugs.current).lt(1)), [tally("empty")]),
  players().on(requested(respawnMe, { when: read(player.health).le(0) }), [
    react("life.again", (on: PlayerEventParams) => on.player.respawn()),
  ]),
  players().on(requested(useLamp, { when: read(skills.lamp).lt(1) }), [
    react("lamp.on", (on: PlayerEventParams) => on.player.addSlot(skills.lamp, 1)),
  ]),
  players().on(requested(useLamp, { when: read(skills.lamp).ge(1) }), [
    react("lamp.off", (on: PlayerEventParams) => on.player.addSlot(skills.lamp, -1)),
  ]),
  players().on(requested(callOut), [tally("called")]),
  players().on(requested(shopAndGo), [
    react("shop.andGo", (on: PlayerEventParams) => [on.player.transact(vend), loadLevel("seam-destination")]),
  ]),
];

const menu = (name: string, children: unknown[]) => defineUiTree({
  name,
  tree: Tree(
    { anchor: "center", offset: [0, 0], captureMode: "capture" },
    VStack({ gap: 4, padding: 4, align: "start", focus: { policy: "linear" } }, children as never),
  ),
});
const button = (id: string, onPress: unknown) => Button({ id, label: id, onPress: onPress as never });
const uiTrees = [
  menu("shop", [
    button("vend", vend), button("vendHere", vendHere), button("snack", snack), button("penny", penny),
    button("bomb", bomb), button("pass", pass),
    button("gunForSlugs", gunForSlugs), button("gunForCash", gunForCash),
    button("buyAndClose", "shop.buyAndClose"), button("buyLater", "shop.buyLater"),
    button("offerLamp", "shop.offerLamp"),
    button("respawnMe", respawnMe), button("useLamp", useLamp), button("callOut", callOut),
    button("shopAndGo", shopAndGo), button("nobodyHears", nobodyHears),
  ]),
  menu("gym", [button("raiseVigor", raiseVigor), Text({ id: "price", content: "", bind: vigorPrice })]),
  menu("till", [
    Button({ id: "held", label: "held", onPress: vend, repeatOnHold: { initialDelayMs: 400, intervalMs: 100 } }),
  ]),
  menu("confirm", [button("ok", "ui.commitTextEntry")]),
  menu("buzzer", [button("close", "ui.closeDialog")]),
  menu("welcome", [button("close", "ui.closeDialog")]),
];
const shopWith = (playerEvents: unknown[], who = body([])) => defineMod({
  ...base,
  resources: [...base.resources, cash, slugs, xp, snacks, ...Object.values(tallies)],
  stores: [skills, stock],
  transactions: [vend, vendHere, snack, penny, bomb, pass, raiseVigor, gunForSlugs, gunForCash, openVault],
  playerRequests: [respawnMe, useLamp, callOut, shopAndGo, nobodyHears],
  entities: [...items, tradeGun, who],
  reactions, uiTrees, playerEvents,
} as never);
"#;

/// The mod as most tests play it.
const SHOP: &str = "export default shopWith(events);";

/// A player with a state they can press a button in and may not touch in.
const WITH_STATES: &str = r#"
const whole = body([]);
const standing = players().on(requested(callOut, { when: inLifeState("up") }), [tally("calledUp")]);
export default shopWith([...events, standing], defineEntity({
  ...whole,
  components: {
    ...whole.components,
    lifeStates: { initial: "up", states: { up: {}, down: { touch: false } } },
  },
}) as never);
"#;

/// A player whose vigor raises their health, and a request heard only by who has
/// more than they began with.
const WITH_GROWTH: &str = r#"
const plain = body([]);
const grown = players().on(requested(callOut, { when: read(player.maxHealth).gt(100) }), [tally("calledUp")]);
export default shopWith([...events, grown], defineEntity({
  ...plain,
  components: { ...plain.components, health: { max: read(skills.vigor).times(50).plus(100) } },
}) as never);
"#;

/// `setupLevel` of the source level.
const LEVEL_LUAU: &str = r#"
local Postretro = require('postretro')
local ui = require("postretro/ui")
function setupLevel()
  local reactions, triggerEvents, itemEvents = {}, {}, {}
  local function react(name, body)
    local reaction = Postretro.defineReaction(name, body)
    table.insert(reactions, reaction)
    return reaction
  end
  local function plate(tag, body)
    local does = react("plate." .. tag, body)
    for _, t in ipairs(Postretro.getMapEntities("trigger", { tag = tag })) do
      table.insert(triggerEvents, t:on("enter", { does }))
    end
  end
  plate("counter", ui.openMenu("shop"))
  plate("desk", ui.showDialog("confirm", { kind = "transaction", name = "vend" }))
  plate("machine", function(on)
    return on.activators:transact({ kind = "transaction", name = "snack" })
  end)
  plate("gate", function(on)
    return on.activators:transact({ kind = "transaction", name = "pass" })
  end)
  plate("drain", function(on)
    return on.activators:takeResource({ kind = "resource", name = "slugs" }, 1)
  end)
  local welcome = react("welcome", ui.openMenu("welcome"))
  for _, point in ipairs(Postretro.getMapEntities("itemSpawn", { tag = "greeting" })) do
    table.insert(itemEvents, point:on("taken", { welcome }))
  end
  return { reactions = reactions, triggerEvents = triggerEvents, itemEvents = itemEvents }
end
"#;

/// The source level's plates, in map order.
const PLATES: [&str; 5] = ["counter", "desk", "machine", "drain", "gate"];

/// A plate's middle, where a body stands on it.
fn on_plate(tag: &str) -> Vec3 {
    let index = PLATES.iter().position(|plate| *plate == tag).unwrap();
    Vec3::new(-40.0, 1.2, -40.0 + 8.0 * index as f32)
}

/// [`level`], the source one with its plates.
fn market(id: &str) -> LevelWorld {
    let mut world = level(id);
    if id == SOURCE {
        world.trigger_volumes = PLATES
            .iter()
            .map(|tag| plate_volume(tag, on_plate(tag)))
            .collect();
        world.data_script = Some(DataScriptSection {
            compiled_bytes: LEVEL_LUAU.as_bytes().to_vec(),
            source_path: "market.luau".to_owned(),
        });
    }
    world
}

/// Put a box of eight shells, tagged `greeting`, on `world`'s floor at `at`.
fn with_a_box(mut world: LevelWorld, at: Vec3) -> LevelWorld {
    world.map_entities.push(MapEntityRecord {
        classname: "item_spawn".to_owned(),
        origin: at.to_array(),
        angles: [0.0; 3],
        key_values: vec![("item".to_owned(), "shell_box".to_owned())],
        tags: vec!["greeting".to_owned()],
    });
    world
}

/// `app` has the mod whose start script is `source`.
fn equip(app: &mut App, role: SchedulerRole, source: &str) {
    let ctx = script_ctx(app);
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let manifest = initialize_mod(app, &primitives, "start-script.js", source);
    list_seam_levels(app);
    let trees = retain_trees_with_bound_expressions(manifest.ui_trees, &ctx);
    let session = app.session.as_mut().unwrap();
    session
        .modal_stack
        .register_script_trees(trees, ScopeTier::Mod);
    session.scripting.scheduler.set_role(role);
}

/// The mod ending in `rest`, bundled.
fn shop_mod(rest: &str) -> String {
    mod_with(&format!("{SHOP_TS}\n{rest}"))
}

/// The host and `ids` at the [`market`], clear of its plates.
fn open(ids: &[u64]) -> Party {
    open_as(SHOP, market, ids)
}

/// [`open`] in `levels`, the mod ending in `rest`.
fn open_as(rest: &str, levels: Levels, ids: &[u64]) -> Party {
    let source = shop_mod(rest);
    playing(levels, ids, |app, role| equip(app, role, &source))
}

/// An engine at its frontend, with the mod and no level.
fn at_the_frontend() -> App {
    let mut app = seam_app();
    equip(&mut app, SchedulerRole::Host, &shop_mod(SHOP));
    app
}

/// Whose machine a test acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    Host,
    Guest(u64),
}

/// Do `act` on `who`'s own engine. A guest's asks go out over the connection the
/// relay carries, which its engine does not hold between times.
fn on_machine_of<R>(party: &mut Party, who: Who, act: impl FnOnce(&mut App) -> R) -> R {
    let Who::Guest(id) = who else {
        return act(&mut party.relay.app);
    };
    let Party { relay, guests, .. } = party;
    let guest = guests.iter_mut().find(|guest| guest.id == id).unwrap();
    let app = &mut guest.view.app;
    let mut swap = |app: &mut App| {
        let Some(NetEndpoint::Client { client, .. }) =
            app.session.as_mut().unwrap().net_endpoint.as_mut()
        else {
            panic!("a guest's engine is a client's");
        };
        std::mem::swap(&mut **client, relay.client(id));
    };
    swap(app);
    let done = act(app);
    swap(app);
    done
}

/// Press the button `id` of the menu `tree` at `app`, drawn and laid out. The
/// menu opens first where it is not on top.
pub(in crate::startup) fn press_at(app: &mut App, tree: &str, id: &str) {
    let stack = &mut app.session.as_mut().unwrap().modal_stack;
    if stack.active_name() != Some(tree) {
        stack.push_named(tree, None);
    }
    draw_data(app);
    let rects = app.session.as_ref().unwrap().ui_focus_rects.as_ref();
    let drawn = rects.is_some_and(|rects| rects.rects.iter().any(|rect| rect.id == id));
    assert!(drawn, "`{id}` is on the menu `{tree}`");
    app.fire_focused_button_activation(Some(id));
    app.dispatch_system_commands();
}

/// The numbers the menu `tree` shows at `app`, which opens it where it is not on
/// top.
pub(super) fn shown_numbers(app: &mut App, tree: &str) -> String {
    let stack = &mut app.session.as_mut().unwrap().modal_stack;
    if stack.active_name() != Some(tree) {
        stack.push_named(tree, None);
    }
    let texts = draw_data(app).texts.into_iter().map(|text| text.content);
    texts
        .filter(|text| text.trim().parse::<f32>().is_ok())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `who` presses the button `id` of the shop on their own screen.
fn press_shop(party: &mut Party, who: Who, id: &str) {
    on_machine_of(party, who, |app| press_at(app, "shop", id));
}

/// `count` frames of `who`'s own engine, as far as its `wait`s go. A host's run
/// in the party's.
fn wait_at(party: &mut Party, who: Who, count: usize) {
    for _ in 0..count {
        if who != Who::Host {
            on_machine_of(party, who, |app| {
                let ctx = script_ctx(app);
                let scripting = &app.session.as_ref().unwrap().scripting;
                scripting.scheduler.begin_frame();
                scripting.scheduler.evaluate(&[]);
                scripting.scheduler.drain_landings(
                    &ctx.data_registry.borrow(),
                    &scripting.sequence_registry,
                    &scripting.reaction_registry,
                    &scripting.system_registry,
                    &ctx,
                );
                app.dispatch_system_commands();
            });
        }
        party.frame();
    }
}

/// `who`'s pawn, on the host.
fn pawn(party: &Party, who: Who) -> EntityId {
    match who {
        Who::Host => local_pawn(&party.relay.app),
        Who::Guest(id) => party.relay.pawn(id).expect("the guest plays"),
    }
}

fn stand_at(party: &mut Party, who: Who, position: Vec3) {
    match who {
        Who::Host => party.stand_host(position),
        Who::Guest(id) => party.stand(id, position),
    }
}

fn hold_in(app: &App, pawn: EntityId, resource: &str, count: u32) {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let mut reserve = registry.get_component::<AmmoReserve>(pawn).unwrap().clone();
    reserve.set_exact(resource, count);
    registry.set_component(pawn, reserve).unwrap();
}

fn count_in(app: &App, pawn: EntityId, resource: &str) -> u32 {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let reserve = registry.get_component::<AmmoReserve>(pawn);
    reserve.map_or(0, |reserve| reserve.available(resource))
}

/// `who` has exactly `count` of `resource`.
fn hold(party: &Party, who: Who, resource: &str, count: u32) {
    hold_in(&party.relay.app, pawn(party, who), resource, count);
}

fn counts<const N: usize>(party: &Party, who: Who, resources: [&str; N]) -> [u32; N] {
    let pawn = pawn(party, who);
    resources.map(|resource| count_in(&party.relay.app, pawn, resource))
}

fn number(value: Option<&SlotValue>) -> f32 {
    match value {
        Some(SlotValue::Number(value)) => *value,
        other => panic!("a number slot holds {other:?}"),
    }
}

/// The shared slot `name`, as the host has it.
fn shared(party: &Party, name: &str) -> f32 {
    let ctx = script_ctx(&party.relay.app);
    let slots = ctx.slot_table.borrow();
    number(slots.get(name).unwrap().value.as_ref())
}

/// `who`'s own value of the per-player slot `name`, as the host has it.
fn own(party: &Party, who: Who, name: &str) -> f32 {
    let ctx = script_ctx(&party.relay.app);
    let seat = ctx.registry.borrow().seat_for_pawn(pawn(party, who));
    let slots = ctx.slot_table.borrow();
    number(slots.get(name).unwrap().per_seat_value(seat.unwrap()))
}

/// `who` enters the life state `state`.
fn enter_state(party: &Party, who: Who, state: &str) {
    let ctx = script_ctx(&party.relay.app);
    let pawn = pawn(party, who);
    set_life_state(&ctx, &mut ctx.registry.borrow_mut(), &[pawn], state);
}

/// The menus up on `who`'s screen, bottom first.
fn menus_of(party: &Party, who: Who) -> Vec<String> {
    match who {
        Who::Host => menus(&party.relay.app),
        Who::Guest(id) => guest_menus(party, id),
    }
}

/// Close every menu on `who`'s screen.
fn clear_menus(party: &mut Party, who: Who) {
    on_machine_of(party, who, |app| {
        app.session.as_mut().unwrap().modal_stack.clear_pushed();
    });
}
