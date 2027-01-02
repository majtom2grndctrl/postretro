# Postretro — Items and Shops

Recipes for what players pick up, buy and lose. Each one has the script to paste and the map keys it needs.

- **New to items?** Start with [From no item to one in your level](scripting-reference.md#from-no-item-to-one-in-your-level).
- **Looking up a field?** See [Items](scripting-reference.md#items-componentstouchable), [Resources](scripting-reference.md#resources), [Item points](scripting-reference.md#item-points) and [Transactions](scripting-reference.md#transactions) in the scripting reference.
- **Designing a level with keys or rewards?** Read [What quitting keeps](#what-quitting-keeps) before you place them.

| I want | Recipe |
|---|---|
| Tap to pick up, hold to swap weapons | [Hold to trade](#hold-to-trade) |
| Items that return: after a while, after kills, when a door opens | [Bringing items back](#bringing-items-back) |
| Weapons that restock, or that each player finds once | [Weapons on the floor](#weapons-on-the-floor) |
| A gun that recharges | [A weapon with a battery of its own](#a-weapon-with-a-battery-of-its-own) |
| Something to buy | [A shop shelf](#a-shop-shelf), [a vending machine](#a-vending-machine), [a shop menu](#a-shop-menu) |
| A door that costs money | [Paid doors](#paid-doors) |
| A stat that costs more each time | [An upgrade whose price rises](#an-upgrade-whose-price-rises) |
| Choose what a quit keeps | [Two ways to save](#two-ways-to-save) |

---

## How the recipes fit together

**A recipe has up to three parts.**

- **The mod's script** declares items, prices and menus. Put it in a file of its own and import that from your `start-script`. Each recipe says what to list in `defineMod`.
- **The level's script** ties them to one map. It is the file the map's `data_script` key names. A map has one, and a mod one `defineMod`, so add a recipe's lists to those you have.
- **The map keys** go on entities in TrenchBroom.

**Mint the slots that are saved or shared.** A store slot with `persist`, or a `network` other than none, needs an identity before the mod loads. Run this after you add one, with your mod's folder name for `<mod>`, and commit the `identity.json` it writes:

```bash
bin/postretro mint-identity <mod>
```

**The shared files.** The recipes import from these three. Swap in your own models and numbers.

```typescript
// resources.ts
import { defineResource } from "postretro";

export const cash = defineResource({ max: 999999 });
export const shells = defineResource({ max: 50 });
```

```typescript
// skills.ts — one set of values for each player, kept with their character
import { defineStore } from "postretro";

export const skills = defineStore("skills", {
  xp: { type: "number", default: 0, range: [0, 100000], perOwner: true, network: "ownerPrivate", persist: true },
  vigor: { type: "number", default: 0, range: [0, 5], perOwner: true, network: "ownerPrivate", persist: true },
});
```

```typescript
// items.ts
import { activation, defineEntity, getGameState } from "postretro";
import { shells } from "./resources";

const { player } = getGameState();

export const medkit = defineEntity({
  canonicalName: "medkit",
  components: {
    mesh: { model: "models/items/medkit.gltf" },
    touchable: { label: "Medkit", gives: [player.health.amount(25)] },
  },
});

export const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: {
      damage: 8, range: 40, pelletCount: 8, spreadDegrees: 5, resolution: "hitscan",
      primary: { trigger: "press", recoveryMs: 800, steps: [activation.shot()] },
      ammo: { resource: shells, magazine: 8, reserve: 16, reloadMs: 400, reloadStyle: "perShell" },
    },
    mesh: { model: "models/shotgun.gltf" },
    // A player who has one gets 8 shells instead.
    touchable: { mode: "press", label: "Shotgun", ifOwned: [shells.amount(8)] },
  },
});
```

```lua
-- resources.luau
local Postretro = require("postretro")

return {
  cash = Postretro.defineResource("cash", { max = 999999 }),
  shells = Postretro.defineResource("shells", { max = 50 }),
}
```

```lua
-- skills.luau — one set of values for each player, kept with their character
local Postretro = require("postretro")

return Postretro.defineStore("skills", {
  xp = { type = "number", default = 0, range = { 0, 100000 }, perOwner = true, network = "ownerPrivate", persist = true },
  vigor = { type = "number", default = 0, range = { 0, 5 }, perOwner = true, network = "ownerPrivate", persist = true },
})
```

```lua
-- items.luau
local Postretro = require("postretro")
local shells = require("./resources").shells
local player = Postretro.getGameState().player

return {
  medkit = Postretro.defineEntity({
    canonicalName = "medkit",
    components = {
      mesh = { model = "models/items/medkit.gltf" },
      touchable = { label = "Medkit", gives = { player.health:amount(25) } },
    },
  }),
  shotgun = Postretro.defineEntity({
    canonicalName = "shotgun",
    components = {
      weapon = {
        damage = 8, range = 40, pelletCount = 8, spreadDegrees = 5, resolution = "hitscan",
        primary = { trigger = "press", recoveryMs = 800, steps = { Postretro.activation.shot() } },
        ammo = { resource = shells, magazine = 8, reserve = 16, reloadMs = 400, reloadStyle = "perShell" },
      },
      mesh = { model = "models/shotgun.gltf" },
      -- A player who has one gets 8 shells instead.
      touchable = { mode = "press", label = "Shotgun", ifOwned = { shells:amount(8) } },
    },
  }),
}
```

In `defineMod`: `resources: [cash, shells]`, `stores: [skills]`, `entities: [player, medkit, shotgun]`, where `player` is your own.

---

## Hold to trade

Tap E to pick up what fits. Hold E for a second to take the weapon in front of you and put down the one in hand.

This is one line of input settings, in the scripting reference with the rest of the action key: [Hold to trade](scripting-reference.md#hold-to-trade).

Prompt for it, or nobody will find it. The prompt shows only when a hold would cost the player a weapon, and hides beside a downed teammate, where E revives:

```typescript
// trade-prompt.ts
import { getGameState } from "postretro";
import { Glyph, HStack, Text, Tree, bindState, defineUiTree, stateEquals } from "postretro/ui";

const { player } = getGameState();

export const tradePrompt = defineUiTree({
  name: "tradePrompt",
  alwaysOn: true,
  tree: Tree(
    { anchor: "center", offset: [0, 80], captureMode: "passthrough" },
    HStack({ visibleWhen: stateEquals(player.assistAvailable, false) }, [
      HStack({ gap: 8, visibleWhen: stateEquals(player.trade.available, true) }, [
        Text({ content: "HOLD" }),
        Glyph({ command: "trade_wieldable" }),
        Text({ content: "", bind: bindState(player.trade.label) }),
      ]),
    ]),
  ),
});
```

```lua
-- trade-prompt.luau
local Postretro = require("postretro")
local UI = require("postretro/ui")
local player = Postretro.getGameState().player

return UI.defineUiTree({
  name = "tradePrompt",
  alwaysOn = true,
  tree = UI.Tree(
    { anchor = "center", offset = { 0, 80 }, captureMode = "passthrough" },
    UI.HStack({ visibleWhen = UI.stateEquals(player.assistAvailable, false) }, {
      UI.HStack({ gap = 8, visibleWhen = UI.stateEquals(player.trade.available, true) }, {
        UI.Text({ content = "HOLD" }),
        UI.Glyph({ command = "trade_wieldable" }),
        UI.Text({ content = "", bind = UI.bindState(player.trade.label) }),
      }),
    })
  ),
})
```

In `defineMod`: `uiTrees: [tradePrompt]`, and the command in `input.commands`.

---

## Bringing items back

A taken item is gone until something fires its point. Everything here is a way to fire it, except the last, which makes sure nothing does. Mix them as you like: a fire on a point that still has its item does nothing.

### After a while

On one point, in milliseconds:

```
{
"classname" "item_spawn"
"origin" "256 256 32"
"item" "medkit"
"respawn_ms" "30000"
}
```

On every point in the game, in `defineMod`:

```typescript
itemSpawns: { respawnMs: 30000 },
```

A point's own `respawn_ms` wins, and `0` there means never.

### After so many kills or shots

Count them in a shared slot, and fire the points when the count gets there.

```typescript
// hunt.ts
import { defineImpactEvent, defineStore } from "postretro";
import type { NpcLifeStatesDescriptor } from "postretro";

export const hunt = defineStore("hunt", {
  kills: { type: "number", default: 0, network: "shared" },
  shots: { type: "number", default: 0, network: "shared" },
});

// A kill is an enemy entering `dead`, so something has to put it there.
export const defaultNpcLifeStates = {
  initial: "alive",
  states: { alive: {}, dead: { body: "corpse" } },
} satisfies NpcLifeStatesDescriptor;

export const enemyDeath = defineImpactEvent("enemyDeath", { tag: "enemy" }, ({ target }) => [
  {
    when: target.inLifeState("alive").and(target.healthAfter.le(0)),
    do: [target.setLifeState("dead")],
  },
]);
```

```typescript
// The level's script
import {
  defineReaction, entersLifeState, getMapEntities, npcs, players, read, shotFired, updateState,
} from "postretro";
import { onStateCrossing } from "postretro/ui";
import { hunt } from "./hunt";

export function setupLevel() {
  const medkits = getMapEntities("itemSpawn", { tag: "arena_health" });
  const countKill = defineReaction("hunt.countKill", updateState(hunt.kills, read(hunt.kills).plus(1)));
  const countShot = defineReaction("hunt.countShot", updateState(hunt.shots, read(hunt.shots).plus(1)));
  const restock = defineReaction("hunt.restock", [
    updateState(hunt.kills, 0), updateState(hunt.shots, 0), medkits.map((m) => m.fire()),
  ]);
  return {
    reactions: [countKill, countShot, restock],
    npcEvents: [npcs().on(entersLifeState("dead"), [countKill])],
    playerEvents: [players().on(shotFired(), [countShot])],
    crossings: [
      onStateCrossing(read(hunt.kills).ge(20), [restock]),
      onStateCrossing(read(hunt.shots).ge(200), [restock]),
    ],
  };
}
```

```lua
-- hunt.luau
local Postretro = require("postretro")

return {
  hunt = Postretro.defineStore("hunt", {
    kills = { type = "number", default = 0, network = "shared" },
    shots = { type = "number", default = 0, network = "shared" },
  }),
  -- A kill is an enemy entering `dead`, so something has to put it there.
  defaultNpcLifeStates = {
    initial = "alive",
    states = { alive = {}, dead = { body = "corpse" } },
  },
  enemyDeath = Postretro.defineImpactEvent("enemyDeath", { tag = "enemy" }, function(impact)
    local target = impact.target
    local alive = target:inLifeState("alive")
    return {
      {
        -- `and`, `or` and `do` are Luau keywords, so these names are written in brackets.
        when = alive["and"](alive, target.healthAfter:le(0)),
        ["do"] = { target:setLifeState("dead") },
      },
    }
  end),
}
```

```lua
-- The level's script
local Postretro = require("postretro")
local UI = require("postretro/ui")
local hunt = require("./hunt").hunt

function setupLevel(_ctx)
  local read, updateState = Postretro.read, Postretro.updateState
  local refill = { updateState(hunt.kills, 0), updateState(hunt.shots, 0) }
  for _, medkit in ipairs(Postretro.getMapEntities("itemSpawn", { tag = "arena_health" })) do
    table.insert(refill, medkit:fire())
  end
  local countKill = Postretro.defineReaction("hunt.countKill", updateState(hunt.kills, read(hunt.kills):plus(1)))
  local countShot = Postretro.defineReaction("hunt.countShot", updateState(hunt.shots, read(hunt.shots):plus(1)))
  local restock = Postretro.defineReaction("hunt.restock", refill)
  return {
    reactions = { countKill, countShot, restock },
    npcEvents = { Postretro.npcs():on(Postretro.entersLifeState("dead"), { countKill }) },
    playerEvents = { Postretro.players():on(Postretro.shotFired(), { countShot }) },
    crossings = {
      UI.onStateCrossing(read(hunt.kills):ge(20), { restock }),
      UI.onStateCrossing(read(hunt.shots):ge(200), { restock }),
    },
  }
end
```

In `defineMod`: `stores: [hunt]`, `events: [enemyDeath]`, `defaultNpcLifeStates`. Both slots are shared, so mint them.

In the map: `_tags "arena_health"` on each `item_spawn`, and `_tags "enemy"` on the enemies. An `entity_spawner` tags what it releases with its `spawned_tags`.

Use one count or both. Both counts go back to zero on a restock. Leave a kill count out and you need no life states.

### When a door opens, a wave starts or a switch is pressed

**Without a script.** Tag the point and aim a `trigger_volume` or `switch` at it:

| Entity | Keys |
|---|---|
| `item_spawn` | `item` `medkit`, `start_empty` `1`, `_tags` `arena_health` |
| `trigger_volume` | `target_tag` `arena_health`, `command` `fire`, `fire_mode` `multiple` |

`start_empty` keeps the point bare until the first fire. Leave `fire_mode` at `once` for a reward that should appear one time.

**With a door.** Name a reaction in the door's `open_event`. It runs each time the door is fully open:

```typescript
// The level's script; the door has open_event "restockArena"
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel() {
  const medkits = getMapEntities("itemSpawn", { tag: "arena_health" });
  return {
    reactions: [defineReaction("restockArena", medkits.map((m) => m.fire()))],
  };
}
```

```lua
-- The level's script; the door has open_event "restockArena"
local Postretro = require("postretro")

function setupLevel(_ctx)
  local steps = {}
  for _, medkit in ipairs(Postretro.getMapEntities("itemSpawn", { tag = "arena_health" })) do
    table.insert(steps, medkit:fire())
  end
  return { reactions = { Postretro.defineReaction("restockArena", steps) } }
end
```

**With a wave.** Put the same `fire()` steps in the reaction that releases it.

### When a player runs out

A player event watches each player's own count:

```typescript
// The level's script
import { becomes, defineReaction, getMapEntities, players, read } from "postretro";
import { shells } from "./resources";

export function setupLevel() {
  const boxes = getMapEntities("itemSpawn", { tag: "arena_shells" });
  const restock = defineReaction("restockShells", boxes.map((box) => box.fire()));
  return {
    reactions: [restock],
    playerEvents: [players().on(becomes(read(shells.current).lt(1)), [restock])],
  };
}
```

```lua
-- The level's script
local Postretro = require("postretro")
local shells = require("./resources").shells

function setupLevel(_ctx)
  local steps = {}
  for _, box in ipairs(Postretro.getMapEntities("itemSpawn", { tag = "arena_shells" })) do
    table.insert(steps, box:fire())
  end
  local restock = Postretro.defineReaction("restockShells", steps)
  return {
    reactions = { restock },
    playerEvents = {
      Postretro.players():on(Postretro.becomes(Postretro.read(shells.current):lt(1)), { restock }),
    },
  }
end
```

It counts the shells a player carries, not those in the gun. It also fires for a player who arrives with none. For a medkit when somebody is hurt, watch `read(player.health).lt(25)` instead.

### A crate that never runs out

Set `on_taken` `refill` on the point. The reaction puts the next one there as the last is taken:

```typescript
// The level's script; the crate has on_taken "refill"
import { defineReaction } from "postretro";
import type { ItemTakenParams } from "postretro";

const refill = defineReaction("refill", (on: ItemTakenParams) => on.itemSpawn.fire());

export function setupLevel() {
  return { reactions: [refill] };
}
```

```lua
-- The level's script; the crate has on_taken "refill"
local Postretro = require("postretro")

local refill = Postretro.defineReaction("refill", function(on)
  return on.itemSpawn:fire()
end)

function setupLevel(_ctx)
  return { reactions = { refill } }
end
```

A player who stands on it is topped up until they are full.

### Never again in this run

`keep_taken` `1` on a point remembers the take for the whole run. Restarting the level, leaving and coming back, and Continue all find it gone. For every point in the game:

```typescript
itemSpawns: { keepTaken: true },
```

That reaches your keys too, and can lock a player out of a level. Put `keep_taken` `0` on each key's point, and read [What quitting keeps](#what-quitting-keeps).

---

## Weapons on the floor

Two whole-game rules that suit different games. Both go in `defineMod`.

**Weapons that restock.** Every weapon is back half a minute after it was taken, and a dropped one is swept away after as long. Good for arenas, where nobody should lie in wait over a pile of guns.

```typescript
itemSpawns: { respawnMs: 30000 },
droppedWieldables: { despawnMs: 30000, keep: "never" },
```

**One for each player, once a run.** Everybody finds every item for themselves, and nobody can take a friend's. What a player drops only they can see, and it waits for them until the run ends. Good for co-op campaigns.

```typescript
itemSpawns: { perPlayer: true, keepTaken: true },
droppedWieldables: { visibleTo: "dropper", keep: "run" },
```

Keep `keepTaken` and `keep: "run"` together. With `keep: "run"` alone, each restart puts the weapon back on its point beside the one the player dropped.

Both rules reach medkits and ammo as well as weapons. A point's own keys win: `per_player` `0` on a crate the party must share, `keep_taken` `0` on a key. One weapon can break the dropped-weapon rule with `dropped` in its `touchable` block, such as `dropped: { despawnMs: 0 }` for one that never despawns.

---

## A weapon with a battery of its own

A gun that recharges is a gun with no magazine, on a resource that refills. Give the resource to one weapon and it is that weapon's battery:

```typescript
// arc-gun.ts
import { activation, defineEntity, defineResource, glow } from "postretro";

// Full at 100. Refills 25 a second, from 600 ms after the last shot.
export const arcBattery = defineResource({ max: 100, refill: { perSecond: 25, delayMs: 600 } });

export const arcGun = defineEntity({
  canonicalName: "arc_gun",
  components: {
    weapon: {
      damage: 14, range: 48, resolution: "hitscan",
      primary: { trigger: "hold", recoveryMs: 90, steps: [activation.shot()] },
      ammo: { resource: arcBattery, costPerShot: 5 },
      glow: glow.byAmmo({ empty: { strength: 0.1 }, full: { strength: 1 } }),
    },
    mesh: { model: "models/arc_gun.gltf" },
    touchable: { mode: "press", label: "Arc gun" },
  },
});
```

```lua
-- arc-gun.luau
local Postretro = require("postretro")

-- Full at 100. Refills 25 a second, from 600 ms after the last shot.
local arcBattery = Postretro.defineResource("arcBattery", { max = 100, refill = { perSecond = 25, delayMs = 600 } })

local arcGun = Postretro.defineEntity({
  canonicalName = "arc_gun",
  components = {
    weapon = {
      damage = 14, range = 48, resolution = "hitscan",
      primary = { trigger = "hold", recoveryMs = 90, steps = { Postretro.activation.shot() } },
      ammo = { resource = arcBattery, costPerShot = 5 },
      glow = Postretro.glow.byAmmo({ empty = { strength = 0.1 }, full = { strength = 1 } }),
    },
    mesh = { model = "models/arc_gun.gltf" },
    touchable = { mode = "press", label = "Arc gun" },
  },
})

return { arcBattery = arcBattery, arcGun = arcGun }
```

In `defineMod`: `resources: [arcBattery]`, `entities: [arcGun]`.

- **The battery belongs to the player.** It refills while the gun is put away, and stays with the player when they drop the gun.
- **Two guns on one resource share the charge.** Declare one resource for each gun that should have its own.
- **The gun's glow** needs a model whose material glows ([Glow strength](level_design.md#glow-strength)). Leave `glow` out otherwise.
- **For the HUD,** show `arcBattery.current` against `arcBattery.max`, or the bar in [The readonly ammo and heat slots](scripting-reference.md#the-readonly-ammo-and-heat-slots).

---

## A shop shelf

To sell an item where it lies, give its point a price. There is no script beyond the item and the cash.

```
{
"classname" "item_spawn"
"origin" "512 256 56"
"angles" "0 90 0"
"item" "shotgun"
"price" "400"
"price_resource" "cash"
"respawn_ms" "1000"
}
```

- **Place it where a player can look straight at it,** near eye height and in reach. They buy by looking at it and pressing `use`. More than 20 degrees off the centre of the view, it is not for sale to that press.
- **Put one thing in front of the player at a time.** Of several for sale, a press buys the one nearest the centre of the view.
- **`respawn_ms`** restocks the shelf. Leave it out to sell one.
- **Nobody pays for nothing.** A player short of cash, or with no use for the item, pays nothing and it stays. With this shotgun a second sale gives its `ifOwned` shells, at the full price.

Show the price. This prompt covers free items as well, and turns red when the player is short:

```typescript
// item-prompt.ts
import { getGameState, read } from "postretro";
import { Glyph, HStack, Text, Tree, bindState, defineUiTree, stateCompare, stateEquals } from "postretro/ui";
import { cash } from "./resources";

const { action } = getGameState().player;

export const itemPrompt = defineUiTree({
  name: "itemPrompt",
  alwaysOn: true,
  tree: Tree(
    { anchor: "center", offset: [0, 48], captureMode: "passthrough" },
    HStack({ gap: 8, visibleWhen: stateEquals(action.kind, "item") }, [
      Glyph({ command: "use" }),
      Text({ content: "", bind: bindState(action.label) }),
      HStack({ gap: 8, visibleWhen: stateCompare(action.price, "greaterThan", 0) }, [
        Text({ content: "", bind: bindState(action.price) }),
        // This shop takes only cash. With more currencies, test `action.priceResource` too.
        Text({
          content: "CAN'T AFFORD", color: [1, 0.3, 0.3, 1],
          visibleWhen: read(action.price).gt(read(cash.current)),
        }),
      ]),
    ]),
  ),
});
```

```lua
-- item-prompt.luau
local Postretro = require("postretro")
local UI = require("postretro/ui")
local cash = require("./resources").cash
local action = Postretro.getGameState().player.action

return UI.defineUiTree({
  name = "itemPrompt",
  alwaysOn = true,
  tree = UI.Tree(
    { anchor = "center", offset = { 0, 48 }, captureMode = "passthrough" },
    UI.HStack({ gap = 8, visibleWhen = UI.stateEquals(action.kind, "item") }, {
      UI.Glyph({ command = "use" }),
      UI.Text({ content = "", bind = UI.bindState(action.label) }),
      UI.HStack({ gap = 8, visibleWhen = UI.stateCompare(action.price, "greaterThan", 0) }, {
        UI.Text({ content = "", bind = UI.bindState(action.price) }),
        -- This shop takes only cash. With more currencies, test `action.priceResource` too.
        UI.Text({
          content = "CAN'T AFFORD", color = { 1, 0.3, 0.3, 1 },
          visibleWhen = Postretro.read(action.price):gt(Postretro.read(cash.current)),
        }),
      }),
    })
  ),
})
```

In `defineMod`: `uiTrees: [itemPrompt]`.

---

## A vending machine

A machine is a `switch` whose press sells a transaction.

```typescript
// vending.ts
import { defineTransaction } from "postretro";
import { cash, shells } from "./resources";

export const vendShells = defineTransaction({ cost: [cash.amount(50)], gives: [shells.amount(8)] });
```

```typescript
// The level's script
import { defineReaction, getMapEntities } from "postretro";
import type { TriggerEventParams } from "postretro";
import { vendShells } from "./vending";

const vend = defineReaction((on: TriggerEventParams) => on.activators.transact(vendShells));

export function setupLevel() {
  return {
    reactions: [vend],
    triggerEvents: getMapEntities("trigger", { tag: "vending" }).map((t) => t.on("enter", [vend])),
  };
}
```

```lua
-- vending.luau
local Postretro = require("postretro")
local resources = require("./resources")

return {
  vendShells = Postretro.defineTransaction("vendShells", {
    cost = { resources.cash:amount(50) },
    gives = { resources.shells:amount(8) },
  }),
}
```

```lua
-- The level's script
local Postretro = require("postretro")
local vendShells = require("./vending").vendShells

local vend = Postretro.defineReaction(function(on)
  return on.activators:transact(vendShells)
end)

function setupLevel(_ctx)
  local triggerEvents = {}
  for _, t in ipairs(Postretro.getMapEntities("trigger", { tag = "vending" })) do
    table.insert(triggerEvents, t:on("enter", { vend }))
  end
  return { reactions = { vend }, triggerEvents = triggerEvents }
end
```

In `defineMod`: `transactions: [vendShells]`.

| Entity | Keys |
|---|---|
| `switch` (the machine's brushes) | `fire_mode` `multiple`, `rearm_ms` `300`, `_tags` `vending` |

- **`fire_mode` must be `multiple`.** A switch works once by default, so the machine would take one press and go dead, even if that press bought nothing.
- **A press at full shells costs nothing,** nor does one by a player short of cash. To let them know, answer `refused(vendShells)` with a sound: see [A shop menu](#a-shop-menu).

---

## Paid doors

The purchase raises a slot, and the door follows the slot. That split matters. A level loads with its doors shut, and a door that follows the slot opens itself again if it was paid for.

### One that stays open for the run

```typescript
// vault.ts
import { defineStore, defineTransaction } from "postretro";
import { cash } from "./resources";

// The range ends at 1, so it sells once. `persist: "run"` keeps it for the run.
export const vault = defineStore("vault", {
  open: { type: "number", default: 0, range: [0, 1], network: "shared", persist: "run" },
});
export const openVault = defineTransaction({ cost: [cash.amount(500)], gives: [vault.open.amount(1)] });
```

```typescript
// The level's script
import { becomes, defineReaction, getMapEntities, players, read } from "postretro";
import type { TriggerEventParams } from "postretro";
import { openVault, vault } from "./vault";

const payForVault = defineReaction((on: TriggerEventParams) => on.activators.transact(openVault));

export function setupLevel() {
  const plates = getMapEntities("trigger", { tag: "vault_plate" });
  // The plate goes quiet once the door is paid for, or each step on it would be a refused sale.
  const raiseDoor = defineReaction("raiseVaultDoor", [
    getMapEntities("mover", { tag: "vault_door" }).map((m) => m.start()),
    plates.map((t) => t.disarm()),
  ]);
  return {
    reactions: [payForVault, raiseDoor],
    triggerEvents: plates.map((t) => t.on("enter", [payForVault])),
    playerEvents: [players().on(becomes(read(vault.open).ge(1)), [raiseDoor])],
  };
}
```

```lua
-- vault.luau
local Postretro = require("postretro")
local cash = require("./resources").cash

-- The range ends at 1, so it sells once. `persist = "run"` keeps it for the run.
local vault = Postretro.defineStore("vault", {
  open = { type = "number", default = 0, range = { 0, 1 }, network = "shared", persist = "run" },
})

return {
  vault = vault,
  openVault = Postretro.defineTransaction("openVault", {
    cost = { cash:amount(500) },
    gives = { vault.open:amount(1) },
  }),
}
```

```lua
-- The level's script
local Postretro = require("postretro")
local Vault = require("./vault")

local payForVault = Postretro.defineReaction(function(on)
  return on.activators:transact(Vault.openVault)
end)

function setupLevel(_ctx)
  local triggerEvents, steps = {}, {}
  for _, m in ipairs(Postretro.getMapEntities("mover", { tag = "vault_door" })) do
    table.insert(steps, m:start())
  end
  -- The plate goes quiet once the door is paid for, or each step on it would be a refused sale.
  for _, t in ipairs(Postretro.getMapEntities("trigger", { tag = "vault_plate" })) do
    table.insert(triggerEvents, t:on("enter", { payForVault }))
    table.insert(steps, t:disarm())
  end
  local raiseDoor = Postretro.defineReaction("raiseVaultDoor", steps)
  return {
    reactions = { payForVault, raiseDoor },
    triggerEvents = triggerEvents,
    playerEvents = {
      Postretro.players():on(Postretro.becomes(Postretro.read(Vault.vault.open):ge(1)), { raiseDoor }),
    },
  }
end
```

In `defineMod`: `stores: [vault]`, `transactions: [openVault]`. Mint the slot.

| Entity | Keys |
|---|---|
| `kinematic_mover` | `name` `vault_door`, `path` `vault_shut`, `move_mode` `once`, `start_on_spawn` `0`, `auto_close_ms` `0`, `_tags` `vault_door` |
| `kinematic_waypoint` | `name` `vault_shut`, `next` `vault_open` |
| `kinematic_waypoint` | `name` `vault_open` |
| `trigger_volume` in front of it | `activation` `use`, `fire_mode` `multiple`, `_tags` `vault_plate` |

- **`start_on_spawn` must be `0`.** It is on by default, and the door would open by itself.
- **`auto_close_ms` must be `0`** if your mod closes doors by default. The slot rises once, so a door that shut would stay shut.
- **`fire_mode` must be `multiple`,** or a player who tries without the cash uses the plate up.
- **Two players on the plate** pay once between them.
- **A new run** sells it again.

### One that sells again each time the level loads

Leave `persist` off, and put the slot back as the level loads. A slot without `persist` starts over on Continue, but not on `restartLevel` or when players come back to the level. The reset covers those.

```typescript
// toll.ts
import { defineStore, defineTransaction } from "postretro";
import { cash } from "./resources";

export const toll = defineStore("toll", {
  paid: { type: "number", default: 0, range: [0, 1], network: "shared" },
});
export const payToll = defineTransaction({ cost: [cash.amount(100)], gives: [toll.paid.amount(1)] });
```

```typescript
// The level's script
import { becomes, defineReaction, getMapEntities, players, read, updateState } from "postretro";
import type { TriggerEventParams } from "postretro";
import { payToll, toll } from "./toll";

// `levelLoad` runs by itself as the level starts.
const sellAgain = defineReaction("levelLoad", updateState(toll.paid, 0));
const payAtGate = defineReaction((on: TriggerEventParams) => on.activators.transact(payToll));

export function setupLevel() {
  const plates = getMapEntities("trigger", { tag: "toll_plate" });
  const raiseGate = defineReaction("raiseTollGate", [
    getMapEntities("mover", { tag: "toll_gate" }).map((m) => m.start()),
    plates.map((t) => t.disarm()),
  ]);
  return {
    reactions: [sellAgain, payAtGate, raiseGate],
    triggerEvents: plates.map((t) => t.on("enter", [payAtGate])),
    playerEvents: [players().on(becomes(read(toll.paid).ge(1)), [raiseGate])],
  };
}
```

```lua
-- toll.luau
local Postretro = require("postretro")
local cash = require("./resources").cash

local toll = Postretro.defineStore("toll", {
  paid = { type = "number", default = 0, range = { 0, 1 }, network = "shared" },
})

return {
  toll = toll,
  payToll = Postretro.defineTransaction("payToll", {
    cost = { cash:amount(100) },
    gives = { toll.paid:amount(1) },
  }),
}
```

```lua
-- The level's script
local Postretro = require("postretro")
local Toll = require("./toll")

-- `levelLoad` runs by itself as the level starts.
local sellAgain = Postretro.defineReaction("levelLoad", Postretro.updateState(Toll.toll.paid, 0))
local payAtGate = Postretro.defineReaction(function(on)
  return on.activators:transact(Toll.payToll)
end)

function setupLevel(_ctx)
  local triggerEvents, steps = {}, {}
  for _, m in ipairs(Postretro.getMapEntities("mover", { tag = "toll_gate" })) do
    table.insert(steps, m:start())
  end
  for _, t in ipairs(Postretro.getMapEntities("trigger", { tag = "toll_plate" })) do
    table.insert(triggerEvents, t:on("enter", { payAtGate }))
    table.insert(steps, t:disarm())
  end
  local raiseGate = Postretro.defineReaction("raiseTollGate", steps)
  return {
    reactions = { sellAgain, payAtGate, raiseGate },
    triggerEvents = triggerEvents,
    playerEvents = {
      Postretro.players():on(Postretro.becomes(Postretro.read(Toll.toll.paid):ge(1)), { raiseGate }),
    },
  }
end
```

In `defineMod`: `stores: [toll]`, `transactions: [payToll]`. Mint the slot. The map is the vault's, with the tags `toll_gate` and `toll_plate`, and waypoints of its own.

Cash is saved on a quit and the toll's slot is not. A player who pays and quits has paid, and finds the gate shut. That is right for a toll and wrong for a vault.

---

## A shop menu

A counter opens a menu for the player who used it. Each button is a sale, and the host decides whether it goes through.

```typescript
// shop.ts
import {
  defineReaction, defineTransaction, getGameState, players, read, refused,
} from "postretro";
import type { PlayerEventParams } from "postretro";
import { Button, CLOSE_DIALOG_ACTION, HStack, Text, Tree, VStack, defineUiTree, playSound } from "postretro/ui";
import { shotgun } from "./items";
import { cash, shells } from "./resources";

// Only for a player still at the counter, whose trigger is tagged `shop`.
const atShop = read(getGameState().occupancy.tag("shop").inside);

const shellsPrice = 50;
const shotgunPrice = 400;
export const buyShells = defineTransaction({
  cost: [cash.amount(shellsPrice)], gives: [shells.amount(8)], when: atShop,
});
export const sellShells = defineTransaction({
  cost: [shells.amount(8)], gives: [cash.amount(25)], when: atShop,
});
export const buyShotgun = defineTransaction({
  cost: [cash.amount(shotgunPrice)], gives: [shotgun], when: atShop,
});

// One buzzer for every refused purchase in the game.
export const buzz = defineReaction("shop.buzz", (_on: PlayerEventParams) => playSound("ui/denied"));
export const shopEvents = [players().on(refused(), [buzz])];

export const shopMenu = defineUiTree({
  name: "shop",
  tree: Tree(
    {
      anchor: "center", offset: [0, 0], captureMode: "capture",
      initialFocus: "buyShells", accessibleName: "Shop", role: "group",
    },
    VStack({ gap: 8, padding: 16, align: "stretch", fill: [0.02, 0.03, 0.04, 0.92], focus: { policy: "linear" } }, [
      HStack({ gap: 8 }, [Text({ content: "CASH" }), Text({ content: "", bind: cash.current })]),
      Button({
        id: "buyShells", label: `8 shells, ${shellsPrice} cash`, onPress: buyShells,
        disabled: read(shells.current).ge(read(shells.max)).or(read(cash.current).lt(shellsPrice)),
      }),
      Button({
        id: "sellShells", label: "Sell 8 shells, 25 cash", onPress: sellShells,
        disabled: read(shells.current).lt(8),
      }),
      Button({
        id: "buyShotgun", label: `Shotgun, ${shotgunPrice} cash`, onPress: buyShotgun,
        disabled: read(cash.current).lt(shotgunPrice),
      }),
      Button({ id: "leaveShop", label: "Leave", onPress: CLOSE_DIALOG_ACTION }),
    ]),
  ),
});
```

```typescript
// The level's script
import { defineReaction, getMapEntities } from "postretro";
import type { TriggerEventParams } from "postretro";
import { openMenu } from "postretro/ui";

const openShop = defineReaction((on: TriggerEventParams) => openMenu("shop", { audience: on.activators }));

export function setupLevel() {
  return {
    reactions: [openShop],
    triggerEvents: getMapEntities("trigger", { tag: "shop" }).map((t) => t.on("enter", [openShop])),
  };
}
```

```lua
-- shop.luau
local Postretro = require("postretro")
local UI = require("postretro/ui")
local shotgun = require("./items").shotgun
local resources = require("./resources")
local cash, shells = resources.cash, resources.shells
local read = Postretro.read

-- Only for a player still at the counter, whose trigger is tagged `shop`.
local atShop = read(Postretro.getGameState().occupancy:tag("shop").inside)

-- `or` is a Luau keyword, so the method's name is written in brackets.
local function either(a, b) return a["or"](a, b) end

local M = {}
M.buyShells = Postretro.defineTransaction("buyShells", {
  cost = { cash:amount(50) }, gives = { shells:amount(8) }, when = atShop,
})
M.sellShells = Postretro.defineTransaction("sellShells", {
  cost = { shells:amount(8) }, gives = { cash:amount(25) }, when = atShop,
})
M.buyShotgun = Postretro.defineTransaction("buyShotgun", {
  cost = { cash:amount(400) }, gives = { shotgun }, when = atShop,
})

-- One buzzer for every refused purchase in the game.
M.buzz = Postretro.defineReaction("shop.buzz", function(_on)
  return UI.playSound("ui/denied")
end)
M.shopEvents = { Postretro.players():on(Postretro.refused(), { M.buzz }) }

M.shopMenu = UI.defineUiTree({
  name = "shop",
  tree = UI.Tree(
    {
      anchor = "center", offset = { 0, 0 }, captureMode = "capture",
      initialFocus = "buyShells", accessibleName = "Shop", role = "group",
    },
    UI.VStack({ gap = 8, padding = 16, align = "stretch", fill = { 0.02, 0.03, 0.04, 0.92 }, focus = { policy = "linear" } }, {
      UI.HStack({ gap = 8 }, { UI.Text({ content = "CASH" }), UI.Text({ content = "", bind = cash.current }) }),
      UI.Button({
        id = "buyShells", label = "8 shells, 50 cash", onPress = M.buyShells,
        disabled = either(read(shells.current):ge(read(shells.max)), read(cash.current):lt(50)),
      }),
      UI.Button({
        id = "sellShells", label = "Sell 8 shells, 25 cash", onPress = M.sellShells,
        disabled = read(shells.current):lt(8),
      }),
      UI.Button({
        id = "buyShotgun", label = "Shotgun, 400 cash", onPress = M.buyShotgun,
        disabled = read(cash.current):lt(400),
      }),
      UI.Button({ id = "leaveShop", label = "Leave", onPress = UI.CLOSE_DIALOG_ACTION }),
    })
  ),
})

return M
```

```lua
-- The level's script
local Postretro = require("postretro")
local UI = require("postretro/ui")

local openShop = Postretro.defineReaction(function(on)
  return UI.openMenu("shop", { audience = on.activators })
end)

function setupLevel(_ctx)
  local triggerEvents = {}
  for _, t in ipairs(Postretro.getMapEntities("trigger", { tag = "shop" })) do
    table.insert(triggerEvents, t:on("enter", { openShop }))
  end
  return { reactions = { openShop }, triggerEvents = triggerEvents }
end
```

In `defineMod`: `transactions: [buyShells, sellShells, buyShotgun]`, `reactions: [buzz]`, `playerEvents: shopEvents`, `uiTrees: [shopMenu]`.

| Entity | Keys |
|---|---|
| `trigger_volume` in front of the counter | `activation` `use`, `fire_mode` `multiple`, `_tags` `shop` |

- **Make the trigger deep enough to stand in.** `when` tests whether the player's body is inside it at the moment the sale is made.
- **`disabled` only explains.** It greys a button out on that player's screen. The host checks again, so a stale screen sells nothing wrong.
- **A full set of weapon slots** refuses the shotgun, for a player who does not own one. To grey that out too, add `.or(read(player.weaponSlots.current).ge(read(player.weaponSlots.max)))`. It also greys out the extra shells for an owner.
- **In co-op** each player has a menu of their own. The game does not pause behind it.
- **Equal sales made by reactions in one tick are heard once.** If two reactions to a sale each sell the player the same transaction, both sales go through, and `transacted` fires for them once, on the next tick. Count what was sold with a slot in `gives`, not with a reaction.

---

## An upgrade whose price rises

The price is an expression over the level the player already has. This one is paid in XP and raises maximum health:

```typescript
// vigor.ts
import { defineReaction, defineTransaction, pickedUp, players, read } from "postretro";
import type { PlayerEventParams } from "postretro";
import { Button, HStack, Text } from "postretro/ui";
import { medkit } from "./items";
import { skills } from "./skills";

// 100 XP for the first level, 200 for the second, and so on.
export const vigorPrice = read(skills.vigor).plus(1).times(100);
export const raiseVigor = defineTransaction({
  cost: [skills.xp.amount(vigorPrice)], gives: [skills.vigor.amount(1)],
});

// Somewhere to earn XP: 10 for each medkit.
export const learn = defineReaction("skills.learn", (on: PlayerEventParams) => on.player.addSlot(skills.xp, 10));
export const skillEvents = [players().on(pickedUp(medkit), [learn])];

// A row for your shop or character menu.
export const raiseVigorRow = HStack({ gap: 8 }, [
  Button({
    id: "raiseVigor", label: "Raise vigor", onPress: raiseVigor,
    disabled: read(skills.vigor).ge(5).or(read(skills.xp).lt(vigorPrice)),
  }),
  Text({ content: "", bind: vigorPrice }),
]);
```

```lua
-- vigor.luau
local Postretro = require("postretro")
local UI = require("postretro/ui")
local medkit = require("./items").medkit
local skills = require("./skills")
local read = Postretro.read

-- 100 XP for the first level, 200 for the second, and so on.
local vigorPrice = read(skills.vigor):plus(1):times(100)
local atTop, short = read(skills.vigor):ge(5), read(skills.xp):lt(vigorPrice)

local M = {}
M.raiseVigor = Postretro.defineTransaction("raiseVigor", {
  cost = { skills.xp:amount(vigorPrice) },
  gives = { skills.vigor:amount(1) },
})

-- Somewhere to earn XP: 10 for each medkit.
M.learn = Postretro.defineReaction("skills.learn", function(on)
  return on.player:addSlot(skills.xp, 10)
end)
M.skillEvents = { Postretro.players():on(Postretro.pickedUp(medkit), { M.learn }) }

-- A row for your shop or character menu.
M.raiseVigorRow = UI.HStack({ gap = 8 }, {
  UI.Button({
    id = "raiseVigor", label = "Raise vigor", onPress = M.raiseVigor,
    disabled = atTop["or"](atTop, short), -- `or` is a Luau keyword, hence the brackets
  }),
  UI.Text({ content = "", bind = vigorPrice }),
})

return M
```

Make the level count, in your player's `components`:

```typescript
health: { max: read(skills.vigor).times(25).plus(100) },
```

In `defineMod`: `transactions: [raiseVigor]`, `reactions: [learn]`, `playerEvents: skillEvents`. Put `raiseVigorRow` in a menu, such as the shop's `VStack`.

- **It stops at the top of the range.** `vigor` ends at 5, so the sixth purchase is refused and costs nothing.
- **A higher maximum heals nothing.** The player finds a medkit for that.
- **The level goes with the character** into any run, because the slot has `persist: true`.

---

## Two ways to save

What should happen when a player quits in the middle of a level? Pick one for the whole game, in `defineMod`.

**No way back.** What the player spent, took and lost is kept, and quitting undoes none of it. This is the default.

```typescript
saves: { characterSlots: 4, runSlots: 3, onQuit: "keep" },
```

**Retry freely.** A quit throws away everything since the last save. Players can leave a fight that went badly, and Continue finds them as they were at that save.

```typescript
saves: { characterSlots: 4, runSlots: 3, onQuit: "revert" },
```

With `"revert"`, save where progress should stick. `saveRun()` saves the moment without moving where Continue arrives. A save station is a trigger with one reaction:

```typescript
// The level's script
import { defineReaction, getMapEntities } from "postretro";
import { saveRun } from "postretro/ui";

const save = defineReaction("saveStation", saveRun());

export function setupLevel() {
  return {
    reactions: [save],
    triggerEvents: getMapEntities("trigger", { tag: "save_station" }).map((t) => t.on("enter", [save])),
  };
}
```

```lua
-- The level's script
local Postretro = require("postretro")
local UI = require("postretro/ui")

local save = Postretro.defineReaction("saveStation", UI.saveRun())

function setupLevel(_ctx)
  local triggerEvents = {}
  for _, t in ipairs(Postretro.getMapEntities("trigger", { tag = "save_station" })) do
    table.insert(triggerEvents, t:on("enter", { save }))
  end
  return { reactions = { save }, triggerEvents = triggerEvents }
end
```

| Entity | Keys |
|---|---|
| `switch` or `trigger_volume` | `activation` `use` (on a `trigger_volume`), `fire_mode` `multiple`, `_tags` `save_station` |

Either way the game saves at every level start and every `checkpoint(name)`. See [Characters, runs and checkpoints](scripting-reference.md#characters-runs-and-checkpoints).

---

## What quitting keeps

Players quit anywhere: with the key in hand, in front of a door they have just paid for, halfway through an ambush. Continue must leave them a level they can finish, and nothing to collect twice. These eight rules keep both true.

Here `persist` means either setting of it. `persist: "run"` lasts for the run. `persist: true` lasts beyond it.

### 1. Continue builds the level again, but not the player

| Starts over | Comes back as it was |
|---|---|
| Doors, lifts and triggers | What the player carries: health, weapons, ammo, cash |
| Enemies | Slots with `persist` |
| Slots without `persist` | Which items were taken, for items [a save remembers](scripting-reference.md#what-a-save-remembers-of-items) |

"As it was" means at the quit, or under `onQuit: "revert"` at the last save.

A save remembers a take when the item gives something it holds (health, a resource, a defense layer, a weapon, a slot with `persist`), when the item had a price, or when its point has `keep_taken`. Anything else is back on the floor.

Check each item you place against that table. Trouble starts when its two halves disagree: the item gone for good, and what it did undone.

### 2. Make a key an item of its own

A plain key only raises a slot without `persist`, or only runs a reaction. Quit with it, and Continue brings back the key and the locked door together. That always works.

Do not let the key do anything else. A key that also gives cash or XP, that has a price, or that lies on a `keep_taken` point is remembered as taken. Its door is locked again and the key is gone, so the level cannot be finished.

`keepTaken: true` in `itemSpawns` reaches every key in the game. There a restart is enough to lock a player out, without quitting. Put `keep_taken` `0` on the point of every key.

### 3. Let the door follow the slot

`restartLevel`, and leaving the level and coming back, put doors, triggers and enemies back. They do not put slots back. So a player can return with the key's slot still raised and the door shut. The key then lies on the floor and cannot be taken, since it would change nothing, and a reaction on it never runs.

Do one of two things:

- Open the door from the slot: `players().on(becomes(read(keys.red).ge(1)), [openRedDoor])`. It opens again by itself whenever the slot is raised.
- Or reset the slot as the level loads: `defineReaction("levelLoad", updateState(keys.red, 0))`. The player then needs the key again.

### 4. Keep the way forward out of a pickup's reaction

A reaction to a take or a sale runs once. After Continue, an item that a save remembers is gone, and its reaction does not run again. So do not use one to open the only way on, arm the exit, fill another item point or start a wave.

Steps after a `wait` are weaker still: quit during the wait and they never run, even the ones a save would hold. Put a saved slot or a grant before the `wait`. The level load warns about one that comes after.

For the way forward, raise a slot with `persist: "run"` instead, and let `becomes` do the rest. That is how [the vault](#one-that-stays-open-for-the-run) works. Two details go with it:

- **Give the door it opens `auto_close_ms` `0`.** The slot rises once, and a door that closes behind the player has nothing left to open it.
- **Do not sell a slot without `persist`,** unless you mean to sell it again. The cash is saved as spent, and the slot starts over.

### 5. Do not pay from a trigger

A trigger starts over on Continue, and pays again. A player can collect, quit and repeat.

For a reward that comes once a run, place the item from the start, behind a door, with `keep_taken` `1` on its point. Let the trigger open the door. It opens again after Continue, and there is nothing behind it.

### 6. Put the reward in `gives`

What only a reaction gives is not part of the item. The save does not see it, so it does not remember the item for it. The item comes back after a quit, and the reward with it.

- **List the reward in the item's `gives`,** such as `gives: [skills.xp.amount(50)]`. The save then remembers the take.
- **Use an item that is not a key,** by rule 2.
- **Name the item in `pickedUp`.** A `pickedUp()` with nothing in it hears every item, plain keys included. XP given there can be earned again from a key after each quit. `pickedUp(medkit)` is safe, as a medkit is remembered.

### 7. Use `keep: "run"` together with `keepTaken`

`keep: "run"` makes a dropped weapon outlast a restart. If its point does not remember the take, the restart also puts a fresh one there. Drop, restart and repeat, and the floor fills with shotguns. Set both, or neither: see [Weapons on the floor](#weapons-on-the-floor).

### 8. Know where a quit can still split things

The engine saves a take together with what it gave. Two cases escape that:

- **Under `onQuit: "revert"`, a take or sale that changes a `persist: true` slot shared by everyone.** That slot belongs to no run and saves on every quit. The player finds the slot changed, and the cash they paid for it back in their pocket. Use `persist: "run"` for what a sale unlocks.
- **A guest in co-op, under either setting.** Their gear is saved on their own machine, and the level on the host's. When the host goes back to an earlier save, a guest can keep what the level offers again.

### Before you ship a level

Quit and Continue at each of these moments, then finish the level:

- with each key in hand, before its door
- after each purchase
- after each once-a-run reward
- in the middle of each ambush

Then do the same with a restart.
