// Map members: `getMapEntities(kind, { tag? })` returns the map-placed
// instances of one kind, each snapshot wrapped in that kind's handle
// (`./entities/*`). `getMapGroups(name)` returns the map groups with a name,
// each answering the same call for what stands inside it. Both sets are fixed
// at install, so these are plain arrays the author inspects in JS.
// See: context/lib/scripting.md §12 (Entity addressing)

import type {
  AttackPoolEntity,
  EmissiveVolumeEntity,
  EmitterEntity,
  FogVolumeEntity,
  LightEntity,
  MoverEntity,
  SpawnerEntity,
  TrapEntity,
  TriggerVolumeEntity,
} from "postretro";
import { wrapTeleporterEntity } from "./entities/teleporters";
import type { TeleporterHandle, TeleporterEntity } from "./entities/teleporters";
import { wrapSeamEntity } from "./entities/seams";
import type { SeamEntity, SeamHandle } from "./entities/seams";
import { wrapItemSpawnEntity } from "./entities/item_spawns";
import type { ItemSpawnEntity, ItemSpawnHandle } from "./entities/item_spawns";
import { wrapGhostLinkEntity } from "./entities/ghost_links";
import type { GhostLinkEntity, GhostLinkHandle } from "./entities/ghost_links";
import { wrapLightEntity } from "./entities/lights";
import type { LightEntityHandle } from "./entities/lights";
import { wrapFogVolumeEntity } from "./entities/fog_volumes";
import type { FogVolumeHandle } from "./entities/fog_volumes";
import { wrapEmissiveVolumeEntity } from "./entities/emissive_volumes";
import type { EmissiveVolumeHandle } from "./entities/emissive_volumes";
import { wrapMoverEntity } from "./entities/movers";
import type { MoverEntityHandle } from "./entities/movers";
import { wrapTriggerVolumeEntity } from "./entities/triggers";
import type { TriggerVolumeHandle } from "./entities/triggers";
import { wrapSpawnerEntity } from "./entities/spawners";
import type { SpawnerEntityHandle } from "./entities/spawners";
import { wrapTrapEntity } from "./entities/traps";
import type { TrapEntityHandle } from "./entities/traps";
import { wrapAttackPoolEntity } from "./entities/attack_pools";
import type { AttackPoolEntityHandle } from "./entities/attack_pools";

// The raw engine queries stay out of the author-facing typedefs:
// `getMapEntities` and `getMapGroups` are the author's spelling. The runtime
// installs both as globals; these declarations are type-only and strip at
// bundle time.
declare function worldQuery(filter: {
  component: string;
  tag: string | null;
  mapGroup: number | null;
}): ReadonlyArray<unknown>;
declare function worldGroupQuery(name: string): ReadonlyArray<{ id: number }>;

/** Map-placed kinds `getMapEntities` accepts. NPCs and players are groups (`npcs`, `players`), not members. */
export type MapEntityKind =
  | "mover"
  | "trigger"
  | "teleporter"
  | "ghostLink"
  | "light"
  | "fog"
  | "emissive"
  | "emitter"
  | "spawner"
  | "trap"
  | "attackPool"
  | "seam"
  | "itemSpawn";

/** The member handle each map kind yields. */
export type MapEntityForKind<K extends MapEntityKind> =
  K extends "mover" ? MoverEntityHandle :
  K extends "trigger" ? TriggerVolumeHandle :
  K extends "teleporter" ? TeleporterHandle :
  K extends "ghostLink" ? GhostLinkHandle :
  K extends "light" ? LightEntityHandle :
  K extends "fog" ? FogVolumeHandle :
  K extends "emissive" ? EmissiveVolumeHandle :
  K extends "emitter" ? EmitterEntity :
  K extends "spawner" ? SpawnerEntityHandle :
  K extends "trap" ? TrapEntityHandle :
  K extends "attackPool" ? AttackPoolEntityHandle :
  K extends "seam" ? SeamHandle :
  K extends "itemSpawn" ? ItemSpawnHandle :
  never;

/** Narrows a member query to instances carrying `tag`. */
export type MapEntityFilter = { tag?: string };

// Each map kind's engine component name.
const MAP_KIND_COMPONENTS: Readonly<Record<MapEntityKind, string>> = Object.freeze({
  mover: "kinematic_mover",
  trigger: "trigger_volume",
  teleporter: "teleporter",
  ghostLink: "ghost_link",
  light: "light",
  fog: "fog_volume",
  emissive: "emissive_volume",
  emitter: "emitter",
  spawner: "spawner",
  trap: "projectile_trap",
  attackPool: "attack_pool",
  seam: "seam",
  itemSpawn: "item_spawn",
});

function projectEmitter(snapshot: EmitterEntity): EmitterEntity {
  return {
    id: snapshot.id,
    position: snapshot.position,
    tags: snapshot.tags,
    component: snapshot.component,
  };
}

/** One map group: a group the author made in the map editor, returned by `getMapGroups`. */
export interface MapGroupHandle {
  readonly id: number;
  /**
   * `getMapEntities`, answering only for what stands inside this group, at any
   * depth. Never reaches outside it.
   */
  getMapEntities<K extends MapEntityKind>(kind: K, filter?: MapEntityFilter): MapEntityForKind<K>[];
}

/**
 * Return the map-placed members of `kind`, optionally only those carrying
 * `tag`, in authored map order. An instance a runtime spawn carries never
 * appears. Returns `[]` on no match. Callable only inside a level's
 * data script (module evaluation or `setupLevel`); elsewhere, e.g. a mod start
 * script, it raises.
 */
export function getMapEntities<K extends MapEntityKind>(
  kind: K,
  filter?: MapEntityFilter,
): MapEntityForKind<K>[] {
  return queryMembers(kind, filter, null);
}

/**
 * Return every map group named `name`, in map order, groups inside other
 * groups included. A placed prefab goes by the prefab's name. A group that
 * holds nothing `getMapEntities` can answer is left out. Returns `[]` when no
 * group has the name. Callable where `getMapEntities` is; elsewhere it raises.
 */
export function getMapGroups(name: string): MapGroupHandle[] {
  return worldGroupQuery(name).map(({ id }) => ({
    id,
    getMapEntities: <K extends MapEntityKind>(kind: K, filter?: MapEntityFilter) =>
      queryMembers(kind, filter, id),
  }));
}

function queryMembers<K extends MapEntityKind>(
  kind: K,
  filter: MapEntityFilter | undefined,
  mapGroup: number | null,
): MapEntityForKind<K>[] {
  if (!Object.prototype.hasOwnProperty.call(MAP_KIND_COMPONENTS, kind)) {
    throw new TypeError(
      `getMapEntities: unknown kind ${JSON.stringify(kind)}; expected one of ` +
        Object.keys(MAP_KIND_COMPONENTS).map((k) => JSON.stringify(k)).join(", "),
    );
  }
  const raw = worldQuery({ component: MAP_KIND_COMPONENTS[kind], tag: filter?.tag ?? null, mapGroup });
  const members: unknown[] = (() => {
    switch (kind as MapEntityKind) {
      case "mover":
        return (raw as ReadonlyArray<MoverEntity>).map(wrapMoverEntity);
      case "trigger":
        return (raw as ReadonlyArray<TriggerVolumeEntity>).map(wrapTriggerVolumeEntity);
      case "teleporter":
        return (raw as ReadonlyArray<TeleporterEntity>).map(wrapTeleporterEntity);
      case "ghostLink":
        return (raw as ReadonlyArray<GhostLinkEntity>).map(wrapGhostLinkEntity);
      case "light":
        return (raw as ReadonlyArray<LightEntity>).map(wrapLightEntity);
      case "fog":
        return (raw as ReadonlyArray<FogVolumeEntity>).map(wrapFogVolumeEntity);
      case "emissive":
        return (raw as ReadonlyArray<EmissiveVolumeEntity>).map(wrapEmissiveVolumeEntity);
      case "emitter":
        return (raw as ReadonlyArray<EmitterEntity>).map(projectEmitter);
      case "spawner":
        return (raw as ReadonlyArray<SpawnerEntity>).map(wrapSpawnerEntity);
      case "trap":
        return (raw as ReadonlyArray<TrapEntity>).map(wrapTrapEntity);
      case "attackPool":
        return (raw as ReadonlyArray<AttackPoolEntity>).map(wrapAttackPoolEntity);
      case "seam":
        return (raw as ReadonlyArray<SeamEntity>).map(wrapSeamEntity);
      case "itemSpawn":
        return (raw as ReadonlyArray<ItemSpawnEntity>).map(wrapItemSpawnEntity);
    }
  })();
  return members as MapEntityForKind<K>[];
}
