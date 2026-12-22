import { defineDamageType, defineMod, defineReaction } from "postretro";
// @ts-expect-error The allegiance names live in `postretro/combat`, not the root module.
import { defineFaction as rootFaction, sentiment as rootSentiment } from "postretro";
// @ts-expect-error The live sentiment verbs left `postretro/ui`.
import { setSentiment as uiSetSentiment } from "postretro/ui";
import {
  adjustSentiment,
  defaultEnemyFaction,
  defineFaction,
  friendlyFire,
  playerFaction,
  sentiment,
  setFriendlyFire,
  setSentiment,
} from "postretro/combat";

const drones = defineFaction("drones");
const mend = defineDamageType("mend", { health: 1 });
const player: "@postretro.player" = playerFaction;
const enemy: "@postretro.default-enemy" = defaultEnemyFaction;

const betrayal = defineReaction("drones.betray", [
  setFriendlyFire(drones.name, playerFaction, { damage: 1 }),
  setSentiment(drones.name, playerFaction, -1),
  adjustSentiment(playerFaction, drones.name, -0.5),
]);

export default defineMod({
  name: "Example",
  id: "example",
  version: "1",
  factions: [drones],
  damageTypes: [mend],
  reactions: [betrayal],
  friendlyFireDefaults: { sameFaction: { damage: 0, shots: "stop" } },
  sentiment: [sentiment(drones.name, playerFaction, { sentiment: 1 })],
  friendlyFire: [
    friendlyFire(drones.name, playerFaction, { damage: 0 }),
    friendlyFire(playerFaction, drones.name, { damage: 0, dispatch: [mend] }),
    friendlyFire(defaultEnemyFaction, drones.name, { damage: 0.5, knockback: 0, dispatch: false, shots: "pass" }),
  ],
});

// @ts-expect-error A row requires `damage`.
const noDamage = friendlyFire(drones.name, playerFaction, { knockback: 1 });
// @ts-expect-error `shots` is "pass" or "stop".
const badShots = setFriendlyFire(drones.name, playerFaction, { damage: 0, shots: "block" });
// @ts-expect-error `dispatch` lists damage-type handles, not names.
const nameDispatch = friendlyFire(playerFaction, drones.name, { damage: 0, dispatch: ["mend"] });

export { badShots, enemy, nameDispatch, noDamage, player, rootFaction, rootSentiment, uiSetSentiment };
