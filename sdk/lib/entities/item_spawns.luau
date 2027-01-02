--!strict
-- Item-point member handles: `s:fire()` puts a fresh item on the point, and
-- `s:on` hears it taken. What the point holds and when it refills are map data.
-- See: context/lib/items.md §3 · context/lib/scripting.md §12 (Entity addressing)
local ItemSpawnsSdk = {}
function ItemSpawnsSdk.wrapItemSpawnEntity(snapshot: ItemSpawnEntity): ItemSpawnHandle
  local id = snapshot.id
  return {
    id = id,
    position = snapshot.position,
    tags = snapshot.tags,
    fire = function(_self) return { { id = id, primitive = "fireItemSpawn" } } end,
    on = function(_self, event, fire)
      local names = {}
      for i, reaction in ipairs(fire) do
        names[i] = if type(reaction) == "string" then reaction else reaction.name
      end
      return { itemSpawn = id, event = event, fire = names }
    end,
  }
end
return ItemSpawnsSdk
