// What a player's press does with full hands, and what becomes of a weapon let go.
import { defineMod } from "postretro";
import type {
  DroppedOverrides, DroppedWieldables, InventoryDescriptor, TouchableDescriptor,
} from "postretro";

const droppedWieldables: DroppedWieldables = {
  max: 8, visibleTo: "dropper", despawnMs: 30000, keep: "run",
};
const inventory: InventoryDescriptor = { whenFull: "trade" };
const launcher: TouchableDescriptor = { mode: "press", dropped: { despawnMs: 0 } };
const mod = defineMod({ name: "drops", id: "example.drops", version: "1", droppedWieldables });

// @ts-expect-error one weapon has no limit of its own
const ownMax: DroppedOverrides = { max: 2 };
// @ts-expect-error nobody else can be singled out
const team: DroppedWieldables = { visibleTo: "team" };
// @ts-expect-error `keep` names a load, not a time
const keep: DroppedWieldables = { keep: 5 };
// @ts-expect-error a press leaves the weapon or trades for it
const swap: InventoryDescriptor = { whenFull: "swap" };

void [inventory, launcher, mod, ownMax, team, keep, swap];
