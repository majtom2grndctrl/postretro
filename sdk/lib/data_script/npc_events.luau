--!nocheck
-- NPC entry events returned through a mod or level manifest.
-- Part chunk used by commands.luau through __postretroDataScriptParts.
-- See: context/lib/scripting.md §12 (NPC life states)

local NpcEventsSdk = {}
local entryStates = setmetatable({}, { __mode = "k" })
local arrayMetatable = rawget(_G, "__postretroArrayMetatable")

--- Fire when an NPC enters `name` through an impact policy.
function NpcEventsSdk.entersLifeState(name: string): NpcEventSource
  if type(name) ~= "string" then
    error("entersLifeState: `name` must be a string", 2)
  end
  local source = table.freeze({})
  entryStates[source] = name
  return source
end

local function npcEvent(tag: string?, source: NpcEventSource, fire: {NpcEventReaction}): NpcEventDescriptor
  local state = if type(source) == "table" then entryStates[source] else nil
  if state == nil then
    error("npcs():on: `source` must come from entersLifeState(name)", 2)
  end
  local names = {}
  for i, reaction in ipairs(fire) do
    names[i] = if type(reaction) == "string" then reaction else reaction.name
  end
  if arrayMetatable ~= nil then
    setmetatable(names, arrayMetatable)
  end
  return { tag = tag, source = { kind = "entersLifeState", state = state }, fire = names }
end

return {
  builders = NpcEventsSdk,
  npcEvent = npcEvent,
}
