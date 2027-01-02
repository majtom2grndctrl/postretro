--!strict
-- Map members: `getMapEntities(kind, { tag = ... })` returns the map-placed
-- instances of one kind, each snapshot wrapped in that kind's handle
-- (`entities/*.luau`). `getMapGroups(name)` returns the map groups with a name,
-- each answering the same call for what stands inside it. Both sets are fixed
-- at install, so these are plain arrays the author inspects.
--
-- `wrapTeleporterEntity`, `wrapGhostLinkEntity`, `wrapLightEntity`,
-- `wrapFogVolumeEntity`, `wrapEmissiveVolumeEntity`, `wrapMoverEntity`,
-- `wrapTriggerVolumeEntity`, `wrapSpawnerEntity`, `wrapTrapEntity`,
-- `wrapAttackPoolEntity`, `wrapSeamEntity` and `wrapItemSpawnEntity` are installed as temporary globals
-- by the prelude evaluator before this module evaluates, captured below, and
-- nil'd out after it returns so author scripts never see them.
-- See: context/lib/scripting.md §12 (Entity addressing)

--- Map-placed kinds `getMapEntities` accepts. NPCs and players are groups
--- (`npcs`, `players`), not members.
export type MapEntityKind = "mover" | "trigger" | "teleporter" | "ghostLink" | "light" | "fog" | "emissive" | "emitter" | "spawner" | "trap" | "attackPool" | "seam" | "itemSpawn"

--- Narrows a member query to instances carrying `tag`.
export type MapEntityFilter = { tag: string? }

local wrapTeleporterEntity = wrapTeleporterEntity
local wrapGhostLinkEntity = wrapGhostLinkEntity
local wrapLightEntity = wrapLightEntity
local wrapFogVolumeEntity = wrapFogVolumeEntity
local wrapEmissiveVolumeEntity = wrapEmissiveVolumeEntity
local wrapMoverEntity = wrapMoverEntity
local wrapTriggerVolumeEntity = wrapTriggerVolumeEntity
local wrapSpawnerEntity = wrapSpawnerEntity
local wrapTrapEntity = wrapTrapEntity
local wrapAttackPoolEntity = wrapAttackPoolEntity
local wrapSeamEntity = wrapSeamEntity
local wrapItemSpawnEntity = wrapItemSpawnEntity

local function projectEmitter(snapshot: any): any
  return {
    id = snapshot.id,
    position = snapshot.position,
    tags = snapshot.tags,
    component = snapshot.component,
  }
end

-- Each map kind's engine component name and member wrapper.
local MAP_KINDS: { [string]: { component: string, wrap: (any) -> any } } = {
  mover = { component = "kinematic_mover", wrap = wrapMoverEntity },
  trigger = { component = "trigger_volume", wrap = wrapTriggerVolumeEntity },
  teleporter = { component = "teleporter", wrap = wrapTeleporterEntity },
  ghostLink = { component = "ghost_link", wrap = wrapGhostLinkEntity },
  light = { component = "light", wrap = wrapLightEntity },
  fog = { component = "fog_volume", wrap = wrapFogVolumeEntity },
  emissive = { component = "emissive_volume", wrap = wrapEmissiveVolumeEntity },
  emitter = { component = "emitter", wrap = projectEmitter },
  spawner = { component = "spawner", wrap = wrapSpawnerEntity },
  trap = { component = "projectile_trap", wrap = wrapTrapEntity },
  attackPool = { component = "attack_pool", wrap = wrapAttackPoolEntity },
  seam = { component = "seam", wrap = wrapSeamEntity },
  itemSpawn = { component = "item_spawn", wrap = wrapItemSpawnEntity },
}
local KIND_NAMES = '"mover", "trigger", "teleporter", "ghostLink", "light", "fog", "emissive", "emitter", "spawner", "trap", "attackPool", "seam", "itemSpawn"'

--- One map group: a group the author made in the map editor, returned by
--- `getMapGroups`. `group:getMapEntities(kind, filter)` is `getMapEntities`,
--- answering only for what stands inside the group, at any depth.
export type MapGroupHandle = {
  id: number,
  getMapEntities: (self: MapGroupHandle, kind: MapEntityKind, filter: MapEntityFilter?) -> {any},
}

-- An unknown kind is raised at the author's line, one frame past the caller.
local function queryMembers(kind: MapEntityKind, filter: MapEntityFilter?, mapGroup: number?): {any}
  local entry = if type(kind) == "string" then MAP_KINDS[kind] else nil
  if entry == nil then
    error(
      string.format(
        "getMapEntities: unknown kind %s; expected one of %s",
        if type(kind) == "string" then string.format("%q", kind) else tostring(kind),
        KIND_NAMES
      ),
      3
    )
  end
  -- The raw engine query stays out of the author-facing typedefs: its
  -- kindless component spelling is what `getMapEntities` replaces.
  local raw: {any} = (_G :: any).worldQuery({
    component = entry.component,
    tag = if filter ~= nil then filter.tag else nil,
    mapGroup = mapGroup,
  })
  local out: {any} = {}
  for i, snapshot in ipairs(raw) do
    out[i] = entry.wrap(snapshot)
  end
  return out
end

local MapEntitiesSdk = {}

--- Return the map-placed members of `kind`, optionally only those carrying
--- `filter.tag`, in authored map order. An instance a runtime spawn carries
--- never appears. Returns an empty array on no match. Callable only inside a
--- level's data script (module evaluation or `setupLevel`); elsewhere, e.g. a
--- mod start script, it raises.
function MapEntitiesSdk.getMapEntities(kind: MapEntityKind, filter: MapEntityFilter?): {any}
  return queryMembers(kind, filter, nil)
end

--- Return every map group named `name`, in map order, groups inside other
--- groups included. A placed prefab goes by the prefab's name. A group that
--- holds nothing `getMapEntities` can answer is left out. Returns an empty
--- array when no group has the name. Callable where `getMapEntities` is;
--- elsewhere it raises.
function MapEntitiesSdk.getMapGroups(name: string): {MapGroupHandle}
  -- Luau would turn a number into the name it spells.
  if type(name) ~= "string" then
    error("getMapGroups: the name must be a string, got " .. type(name), 2)
  end
  local groups: {MapGroupHandle} = {}
  for i, group in ipairs((_G :: any).worldGroupQuery(name)) do
    groups[i] = {
      id = group.id,
      getMapEntities = function(_self: MapGroupHandle, kind: MapEntityKind, filter: MapEntityFilter?): {any}
        return queryMembers(kind, filter, group.id)
      end,
    }
  end
  return groups
end

return MapEntitiesSdk
