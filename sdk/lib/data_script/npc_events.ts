// NPC entry events returned through a mod or level manifest.
// See: context/lib/scripting.md §12 (NPC life states)

import type { Reaction } from "../data_script";
import { triggerEventFireNames } from "./trigger_events";

declare const npcEventSourceBrand: unique symbol;

/** An NPC event source built with `entersLifeState`. */
export type NpcEventSource = Readonly<{ readonly [npcEventSourceBrand]: true }>;

/** A reaction name or a handle that needs no event subject. */
export type NpcEventReaction = Reaction<{}> | string;

/** One `npcEvents` entry, built with `npcs().on`. */
export type NpcEventDescriptor = {
  tag?: string;
  source: { kind: "entersLifeState"; state: string };
  fire: string[];
};

const entryStates = new WeakMap<NpcEventSource, string>();

/** Fire when an NPC enters `name` through an impact policy. */
export function entersLifeState(name: string): NpcEventSource {
  if (typeof name !== "string") throw new TypeError("entersLifeState: `name` must be a string");
  const source = Object.freeze({}) as NpcEventSource;
  entryStates.set(source, name);
  return source;
}

export function npcEvent(
  tag: string | undefined,
  source: NpcEventSource,
  fire: readonly NpcEventReaction[],
): NpcEventDescriptor {
  const state = entryStates.get(source);
  if (state === undefined) {
    throw new TypeError("npcs().on: `source` must come from entersLifeState(name)");
  }
  const event: NpcEventDescriptor = { source: { kind: "entersLifeState", state }, fire: triggerEventFireNames(fire) };
  if (tag !== undefined) event.tag = tag;
  return event;
}
