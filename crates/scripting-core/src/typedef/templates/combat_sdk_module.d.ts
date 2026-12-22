declare module "postretro/combat" {
  import type {
    FactionDescriptor,
    FactionSentimentDescriptor,
    FriendlyFireDescriptor,
    FriendlyFireRow,
    SystemReactionStep,
  } from "postretro";

  /** The faction every player pawn carries. Any faction-name argument accepts it. */
  export const playerFaction: "@postretro.player";
  /** The faction a brain without `components.faction` joins. Any faction-name argument accepts it. */
  export const defaultEnemyFaction: "@postretro.default-enemy";

  /** Build a stable named faction declaration for `ModManifest.factions`. Entity archetypes refer to its name through `components.faction`; the engine assigns the numeric storage index at manifest commit. Names beginning with `@postretro.` are engine-reserved. */
  export function defineFaction(name: string): FactionDescriptor;
  /** Build one directed relationship for `ModManifest.sentiment`; negative sentiment is hostile, zero neutral, and positive allied. Optional non-negative `decay` overrides the global return-to-baseline rate; zero holds the pair. Without a `tolerance` the row adds none of its own. */
  export function sentiment(fromFaction: string, toFaction: string, values: Pick<FactionSentimentDescriptor, "sentiment" | "tolerance" | "decay">): FactionSentimentDescriptor;
  /** Build one directed row for `ModManifest.friendlyFire`: what a landed hit from `fromFaction` does to `toFaction`. `damage` scales damage and is required; `knockback` defaults to `damage`; `dispatch` (`true`, `false` or a list of damage types) says which hits register and defaults to `damage > 0`; `shots` (`"pass"` or `"stop"`) defaults to passing a hit the row reduces to nothing. Each name is a declared faction, `playerFaction` or `defaultEnemyFaction`; a pair appears at most once. */
  export function friendlyFire(fromFaction: string, toFaction: string, values: FriendlyFireRow): FriendlyFireDescriptor;
  /** Set the live sentiment from `from` toward `to` at frame end. The pair is directional and baseline content remains immutable. Negative values degrade the relationship; positive values bond it. Unknown faction names warn and no-op. */
  export function setSentiment(from: string, to: string, value: number): SystemReactionStep;
  /** Add `delta` to the current live sentiment from `from` toward `to` at frame end (or its authored baseline when unchanged). The pair is directional. Negative deltas degrade the relationship; positive deltas bond it. Unknown faction names warn and no-op. */
  export function adjustSentiment(from: string, to: string, delta: number): SystemReactionStep;
  /** Replace the live friendly-fire row from `from` toward `to` at frame end; the first hit to read it lands on the next tick. `values` takes a manifest row's keys and defaults. Host-owned: it replicates, saves with the run and resets with a new run. A write equal to the pair's authored or default row leaves no live row. An unknown faction or `dispatch` damage type warns and no-ops; a malformed row skips that step and the reaction's other steps still run. */
  export function setFriendlyFire(from: string, to: string, values: FriendlyFireRow): SystemReactionStep;
}
