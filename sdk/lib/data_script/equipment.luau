--!nocheck
-- Rig-independent raw equipment declarations; no separate mod registration.
local builders = {}
local function weaponName(value, path)
  if type(value) ~= "table" or rawget(value,"kind") ~= nil or type(rawget(value,"components")) ~= "table"
    or type(rawget(value.components,"weapon")) ~= "table" or type(rawget(value,"canonicalName")) ~= "string" or value.canonicalName == "" then
    error(path .. ": pass the weapon's defineEntity value, never a string",3)
  end
  for key in pairs(value.components.weapon) do
    if type(key) == "number" then error(path .. ": weapon block must be an object",3) end
  end
  return value.canonicalName
end
local function identity(value, kind, path)
  if type(value) ~= "table" or rawget(value,"kind") ~= kind or type(rawget(value,"name")) ~= "string" or value.name == "" then
    error(path .. ": pass a " .. kind .. " handle",3)
  end
  if kind == "gear" then
    for key in pairs(value) do
      if key ~= "kind" and key ~= "name" then error(path .. ": gear handle has unknown keys",3) end
    end
  end
  return value.name
end
local function gearName(value,path) return identity(value,"gear",path) end
local function equipmentName(value,path) return identity(value,"equipment",path) end
function builders.defineGear(...)
  local name = ...
  if select("#",...) ~= 1 or type(name) ~= "string" or name == "" then error("defineGear needs its explicit nonempty name in Luau",2) end
  return table.freeze({kind="gear",name=name})
end
function builders.defineEquipment(name, options)
  if type(name) ~= "string" or name == "" then error("defineEquipment needs its explicit nonempty name in Luau",2) end
  if options == nil then options = {} end
  if type(options) ~= "table" then error("equipment " .. name .. ": options must be a table",2) end
  for key in pairs(options) do
    if key ~= "weapons" and key ~= "wield" and key ~= "gear" and key ~= "layers" then error("equipment " .. name .. ": unknown key " .. tostring(key),2) end
  end
  if type(options.weapons) == "table" then for index,weapon in ipairs(options.weapons) do weaponName(weapon,"equipment " .. name .. ".weapons[" .. tostring(index-1) .. "]") end end
  if options.wield ~= nil then weaponName(options.wield,"equipment " .. name .. ".wield") end
  if type(options.gear) == "table" then for index,gear in ipairs(options.gear) do gearName(gear,"equipment " .. name .. ".gear[" .. tostring(index-1) .. "]") end end
  local fields = table.clone(options)
  setmetatable(fields,nil)
  fields.kind = "equipment"
  fields.name = name
  return table.freeze(fields)
end
return {builders=builders,weaponName=weaponName,gearName=gearName,equipmentName=equipmentName}
