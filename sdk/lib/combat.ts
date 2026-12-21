// Allegiance vocabulary for the `postretro/combat` module: factions, sentiment
// and friendly-fire rows, the built-in faction names, and the live sentiment
// and friendly-fire verbs.
// See: context/lib/entity_model.md §Components (Allegiance) · context/lib/scripting.md §7, §10.4

import type { SystemReactionStep } from "./data_script";

/** The faction every player pawn carries. Any faction-name argument accepts it. */
export const playerFaction = "@postretro.player";

/** The faction a brain without `components.faction` joins. Any faction-name argument accepts it. */
export const defaultEnemyFaction = "@postretro.default-enemy";

/** Pure builder for a stable named faction declaration. Include the result in `defineMod({ factions: [...] })`; archetypes refer to it by `components.faction`. Names beginning with `@postretro.` are reserved by the engine. */
export function defineFaction(name: string): import("postretro").FactionDescriptor {
  return { name };
}

/** Build one directed faction relationship for `defineMod({ sentiment: [...] })`.
 * Negative values are hostile, zero is neutral, and positive is allied. An
 * optional non-negative `decay` rate overrides the manifest-wide return rate;
 * zero holds this relationship after it changes at runtime. Without a
 * `tolerance` the row adds none of its own. */
export function sentiment(
  fromFaction: string,
  toFaction: string,
  values: Pick<
    import("postretro").FactionSentimentDescriptor,
    "sentiment" | "tolerance" | "decay"
  >,
): import("postretro").FactionSentimentDescriptor {
  return { fromFaction, toFaction, ...values };
}

/** Build one directed friendly-fire row for `defineMod({ friendlyFire: [...] })`:
 * what a landed hit from `fromFaction` does to `toFaction`. `damage` scales
 * damage and is required; `knockback` defaults to `damage`; `dispatch`
 * (`true`, `false` or a list of damage types) says which hits register and
 * defaults to `damage > 0`; `shots` (`"pass"` or `"stop"`) defaults to passing
 * a hit the row reduces to nothing. Each name is a declared faction,
 * `playerFaction` or `defaultEnemyFaction`; a pair appears at most once. */
export function friendlyFire(
  fromFaction: string,
  toFaction: string,
  values: import("postretro").FriendlyFireRow,
): import("postretro").FriendlyFireDescriptor {
  return { ...values, fromFaction, toFaction };
}

/**
 * Set the live sentiment from faction `from` toward faction `to` at the
 * frame-end game-logic drain. This replaces only that directional pair's live
 * value; it never changes the authored baseline. Negative values degrade the
 * relationship, while positive values bond it. Unknown faction names warn and
 * no-op when the reaction drains.
 */
export function setSentiment(from: string, to: string, value: number): SystemReactionStep {
  return { primitive: "setSentiment", args: { from, to, value } };
}

/**
 * Add `delta` to the live sentiment from faction `from` toward faction `to`
 * at the frame-end game-logic drain. It reads the current live value, falling
 * back to the authored baseline when this directional pair has not diverged.
 * Negative deltas degrade the relationship; positive deltas bond it. Unknown
 * faction names warn and no-op when the reaction drains.
 */
export function adjustSentiment(from: string, to: string, delta: number): SystemReactionStep {
  return { primitive: "adjustSentiment", args: { from, to, delta } };
}

/**
 * Replace the live friendly-fire row from faction `from` toward faction `to`
 * at the frame-end game-logic drain, so the first hit to read it lands on the
 * next tick. `values` takes a manifest row's keys and defaults. The host owns
 * the live table: it replicates, saves with the run and resets with a new run.
 * A write equal to the pair's authored or default row leaves no live row;
 * there is no reset verb. An unknown faction or `dispatch` damage type warns
 * and no-ops when the reaction drains; a malformed row skips that step and the
 * reaction's other steps still run.
 */
export function setFriendlyFire(
  from: string,
  to: string,
  values: import("postretro").FriendlyFireRow,
): SystemReactionStep {
  return { primitive: "setFriendlyFire", args: { ...values, from, to } };
}
