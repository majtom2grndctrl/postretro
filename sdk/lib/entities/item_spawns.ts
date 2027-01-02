// Item-point member handles: `fire()` puts a fresh item on the point, and `on`
// hears it taken. What the point holds and when it refills are map data.
// See: context/lib/items.md §3 · context/lib/scripting.md §12 (Entity addressing)
import type { EntityId, Vec3 } from "postretro";
import type { ItemTakenParams, Reaction, SequenceStep } from "../data_script";
import { triggerEventFireNames } from "../data_script/trigger_events";

export type ItemSpawnEntity = { id: EntityId; position: Vec3; tags: ReadonlyArray<string> };
export type ItemEventReaction = Reaction<{}> | Reaction<ItemTakenParams> | string;
export type ItemEventDescriptor = { itemSpawn: EntityId; event: "taken"; fire: string[] };
export interface ItemSpawnHandle extends ItemSpawnEntity {
  fire(): SequenceStep[];
  on(event: "taken", fire: ItemEventReaction[]): ItemEventDescriptor;
}
export function wrapItemSpawnEntity(snapshot: ItemSpawnEntity): ItemSpawnHandle {
  const id = snapshot.id;
  return {
    ...snapshot,
    fire: () => [{ id, primitive: "fireItemSpawn" }],
    on: (event, fire) => ({ itemSpawn: id, event, fire: triggerEventFireNames(fire) }),
  };
}
