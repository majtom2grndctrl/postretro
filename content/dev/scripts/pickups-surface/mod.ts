// The mod itself: everything the other files declare, registered once.
// Luau twin: mod.luau.

import { defineMod } from "postretro";
import { armor } from "../defenses";
import { deathScreen, holdToTrade, hud, shopMenu } from "./hud";
import {
  bullets, cash, cashStack, fieldKit, healed, hero, learned, medkit, pickupEvents, plasma, plasmaRifle, shells, shotgun,
  skills,
} from "./items";
import {
  askRespawn, buyFieldKit, buyShells, buyShotgun, buzz, died, hunt, huntDeath, npcLifeStates, openVault, raiseVigor,
  respawn, respawnEvents, respawnMe, sellShells, shopEvents, vault, vendShells,
} from "./shop";

export default defineMod({
  name: "pickups-surface-fixture",
  id: "postretro.dev-pickups-surface",
  version: "dev",
  defenseLayers: [armor],
  resources: [shells, bullets, cash, plasma],
  stores: [skills, vault, hunt],
  entities: [medkit, cashStack, fieldKit, shotgun, plasmaRifle, hero],
  transactions: [buyShells, sellShells, buyShotgun, buyFieldKit, raiseVigor, vendShells, openVault],
  playerRequests: [respawnMe],
  reactions: [healed, learned, buzz, askRespawn, died, respawn],
  playerEvents: [...pickupEvents, ...shopEvents, ...respawnEvents],
  events: [huntDeath],
  defaultNpcLifeStates: npcLifeStates,
  droppedWieldables: { max: 64 },
  input: { commands: [holdToTrade] },
  uiTrees: [hud, shopMenu, deathScreen],
});
