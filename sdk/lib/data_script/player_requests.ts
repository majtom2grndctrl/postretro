// Player requests: `definePlayerRequest`, something a button or a text entry
// asks the host for, heard by `players().on(requested(request), ...)`. Pure
// data; one counts only once `defineMod({ playerRequests })` registers it.
// See: context/lib/items.md §5

import { askHandle } from "../util/ask_handles";
import { BINDING_NAME_SUGAR_DIAGNOSTIC } from "./impact_events";

type PlayerRequest = import("postretro").PlayerRequest;

/** Declare something a player may ask for from a button or a text entry. Nothing happens until an event hears it: `players().on(requested(request), [...])`. Omit `name` only in a TypeScript direct top-level binding declaration; scripts-build names it by its binding. Register it with `defineMod({ playerRequests: [request] })`. */
export function definePlayerRequest(): PlayerRequest;
export function definePlayerRequest(name: string): PlayerRequest;
export function definePlayerRequest(name?: string): PlayerRequest {
  if (typeof name !== "string") throw new TypeError(BINDING_NAME_SUGAR_DIAGNOSTIC);
  return Object.freeze({ kind: "playerRequest", name }) as PlayerRequest;
}

/** The name of a player request's handle. */
export function playerRequestName(value: unknown, path: string): string {
  const handle = askHandle(value);
  if (handle?.kind !== "playerRequest") {
    throw new TypeError(`${path}: pass a definePlayerRequest value, never a string`);
  }
  return handle.name;
}
