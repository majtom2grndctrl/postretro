--!nocheck
-- Player requests: `definePlayerRequest`, something a button or a text entry
-- asks the host for, heard by `players():on(requested(request), ...)`. Pure
-- data; one counts only once `defineMod({ playerRequests = { ... } })`
-- registers it.
-- Part chunk of `data_script.luau`: evaluated after `impactEvents`, which it
-- reads, and before `playerEvents` and `reactions`, which read it.
-- See: context/lib/items.md §5

local PlayerRequestsSdk = {}

local BINDING_NAME_SUGAR_DIAGNOSTIC = __postretroDataScriptParts.impactEvents.BINDING_NAME_SUGAR_DIAGNOSTIC

--- Declare something a player may ask for from a button or a text entry.
--- Nothing happens until an event hears it:
--- `players():on(requested(request), { ... })`. Luau passes the name
--- explicitly. Register it with `defineMod({ playerRequests = { request } })`.
function PlayerRequestsSdk.definePlayerRequest(...: any): PlayerRequest
  local name = ...
  if type(name) ~= "string" then
    error(BINDING_NAME_SUGAR_DIAGNOSTIC, 2)
  end
  return table.freeze({ kind = "playerRequest", name = name }) :: any
end

-- `value` as the handle a press asks the host by, when it is one: a transaction
-- or a player request.
local function askHandle(value: any): (Transaction | PlayerRequest)?
  if type(value) ~= "table" then
    return nil
  end
  local kind, name = rawget(value, "kind"), rawget(value, "name")
  if (kind ~= "transaction" and kind ~= "playerRequest") or type(name) ~= "string" then
    return nil
  end
  return { kind = kind, name = name } :: any
end

-- The name of a player request's handle.
local function playerRequestName(value: any, path: string): string
  local handle = askHandle(value)
  if handle == nil or handle.kind ~= "playerRequest" then
    error(path .. ": pass a definePlayerRequest value, never a string", 3)
  end
  return handle.name
end

return {
  builders = PlayerRequestsSdk,
  askHandle = askHandle,
  playerRequestName = playerRequestName,
}
