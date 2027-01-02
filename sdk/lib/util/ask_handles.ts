// The handles a press asks the host by.
// See: context/lib/items.md §5

/** What a press may ask the host for: a transaction or a player request. */
export type AskHandle = import("postretro").Transaction | import("postretro").PlayerRequest;

/** `value` as the handle a press asks the host by, when it is one. */
export function askHandle(value: unknown): AskHandle | undefined {
  if (value === null || typeof value !== "object") return undefined;
  const { kind, name } = value as { kind?: unknown; name?: unknown };
  if ((kind !== "transaction" && kind !== "playerRequest") || typeof name !== "string") return undefined;
  return { kind, name } as AskHandle;
}
