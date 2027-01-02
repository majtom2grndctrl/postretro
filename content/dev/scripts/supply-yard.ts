// The supply yard's level script (maps/supply-yard.map): one small room for
// each way a player gains, spends or buys something. What it sells and who walks
// it: scripts/supply-yard-items.ts.
// See: docs/scripting-reference.md (Items)

import { becomes, defineReaction, getMapEntities, npcs, players, read, refused, updateState } from "postretro";
import type { ItemTakenParams, PlayerEventParams, TriggerEventParams } from "postretro";
import { openMenu, playSound } from "postretro/ui";
import { yardCaptions, yardCarried, yardShopMenu } from "./supply-yard-hud";
import { openYardVault, vendYardShells, yardStore } from "./supply-yard-items";

// The map's crate names this one in `on_taken`: taken, it is there again.
const refill = defineReaction("yard.refill", (on: ItemTakenParams) => on.itemSpawn.fire());
const hurt = defineReaction("yard.hurt", (on: TriggerEventParams) => on.activators.damage(40));
const vend = defineReaction("yard.vend", (on: TriggerEventParams) => on.activators.transact(vendYardShells));
const payForVault = defineReaction("yard.payForVault", (on: TriggerEventParams) =>
  on.activators.transact(openYardVault),
);
const openShop = defineReaction("yard.openShop", (on: TriggerEventParams) =>
  openMenu(yardShopMenu.name, { audience: on.activators }),
);
// One buzzer for every purchase refused, heard by who was refused.
const buzz = defineReaction("yard.buzz", (_on: PlayerEventParams) => playSound("weapons/dry_fire"));

export function setupLevel() {
  const closetDoor = getMapEntities("mover", { tag: "yard_closet_door" });
  const vaultDoor = getMapEntities("mover", { tag: "yard_vault_door" });
  const vaultPanel = getMapEntities("trigger", { tag: "yard_vault_panel" });
  const ambushers = npcs({ tag: "yard_ambush" });

  // The vault is for sale again each time the level loads.
  const shutVault = defineReaction("levelLoad", updateState(yardStore.vaultOpen, 0));
  const ambush = defineReaction("yard.ambush", [
    closetDoor.map((door) => door.start()),
    ambushers.update({ aggro: true }),
  ]);
  // Once paid for, the panel goes quiet, or each press on it would buzz.
  const raiseVaultDoor = defineReaction("yard.raiseVaultDoor", [
    vaultDoor.map((door) => door.start()),
    vaultPanel.map((panel) => panel.disarm()),
  ]);
  const onEnter = (tag: string, reaction: typeof vend) =>
    getMapEntities("trigger", { tag }).map((trigger) => trigger.on("enter", [reaction]));

  return {
    reactions: [refill, hurt, vend, payForVault, openShop, buzz, shutVault, ambush, raiseVaultDoor],
    itemEvents: getMapEntities("itemSpawn", { tag: "yard_key_point" }).map((point) => point.on("taken", [ambush])),
    triggerEvents: [
      ...onEnter("yard_hurt", hurt),
      ...onEnter("yard_vending", vend),
      ...onEnter("yard_shop", openShop),
      ...onEnter("yard_vault_panel", payForVault),
    ],
    playerEvents: [
      players().on(becomes(read(yardStore.vaultOpen).ge(1)), [raiseVaultDoor]),
      players().on(refused(), [buzz]),
    ],
    uiTrees: [yardCarried, yardCaptions, yardShopMenu],
  };
}
