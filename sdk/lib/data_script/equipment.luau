--!nocheck
-- Rig-independent raw declarations. The strict native adapter owns equipment
-- validation against each archetype's health/rig; no mod registration is needed.
-- See: context/lib/scripting.md §2 (Equipment set and gear declarations).
local builders = {}

local function weaponName(value, path)
  if type(value) ~= "table" or rawget(value, "kind") ~= nil
    or type(rawget(value, "components")) ~= "table"
    or type(rawget(value.components, "weapon")) ~= "table"
    or type(rawget(value, "canonicalName")) ~= "string" or value.canonicalName == ""
  then
    error(path .. ": pass the weapon's defineEntity value, never a string", 3)
  end
  for key in pairs(value.components.weapon) do
    if type(key) == "number" then
      error(path .. ": weapon block must be an object", 3)
    end
  end
  return value.canonicalName
end

-- The name of an item: a weapon, or an entity with a `touchable` block.
local function itemName(value, path)
  local components = if type(value) == "table" then rawget(value, "components") else nil
  if type(components) ~= "table" or rawget(value, "kind") ~= nil
    or not (type(rawget(components, "weapon")) == "table" or type(rawget(components, "touchable")) == "table")
    or type(rawget(value, "canonicalName")) ~= "string" or value.canonicalName == ""
  then
    error(path .. ": pass the defineEntity value of a weapon or a touchable, never a string", 3)
  end
  return value.canonicalName
end

local function identity(value, kind, path)
  if type(value) ~= "table" or rawget(value, "kind") ~= kind
    or type(rawget(value, "name")) ~= "string" or value.name == ""
  then
    local article = if kind == "equipment" then "an " else "a "
    error(path .. ": pass " .. article .. kind .. " handle", 3)
  end
  if kind == "gear" then
    for key in pairs(value) do
      if key ~= "kind" and key ~= "name" then
        error(path .. ": gear handle has unknown keys", 3)
      end
    end
  end
  return value.name
end

local function gearName(value, path)
  return identity(value, "gear", path)
end

local function equipmentName(value, path)
  return identity(value, "equipment", path)
end

local function lowerLayerOverrides(value, path)
  if type(value) ~= "table" then return value end
  local layers = table.clone(value)
  setmetatable(layers, nil)
  for index, entry in ipairs(value) do
    if type(entry) == "table" then
      local layer = rawget(entry, "layer")
      local name = identity(layer, "defenseLayer", path .. "[" .. tostring(index - 1) .. "].layer")
      for key in pairs(layer) do
        if key ~= "kind" and key ~= "name" then
          error(path .. "[" .. tostring(index - 1) .. "].layer: unknown key " .. tostring(key), 3)
        end
      end
      local copy = table.clone(entry)
      setmetatable(copy, nil)
      copy.layer = { kind = "defenseLayer", name = name }
      layers[index] = copy
    end
  end
  return layers
end

function builders.defineGear(...)
  local name = ...
  if select("#", ...) ~= 1 or type(name) ~= "string" or name == "" then
    error("defineGear needs its explicit nonempty name in Luau", 2)
  end
  return table.freeze({ kind = "gear", name = name })
end

function builders.defineEquipment(name, options)
  if type(name) ~= "string" or name == "" then
    error("defineEquipment needs its explicit nonempty name in Luau", 2)
  end
  if options == nil then options = {} end
  if type(options) ~= "table" then
    error("equipment " .. name .. ": options must be a table", 2)
  end
  for key in pairs(options) do
    if key ~= "weapons" and key ~= "wield" and key ~= "gear" and key ~= "layers" then
      error("equipment " .. name .. ": unknown key " .. tostring(key), 2)
    end
  end
  if type(options.weapons) == "table" then
    for index, weapon in ipairs(options.weapons) do
      weaponName(weapon, "equipment " .. name .. ".weapons[" .. tostring(index - 1) .. "]")
    end
  end
  if options.wield ~= nil then weaponName(options.wield, "equipment " .. name .. ".wield") end
  if type(options.gear) == "table" then
    for index, gear in ipairs(options.gear) do
      gearName(gear, "equipment " .. name .. ".gear[" .. tostring(index - 1) .. "]")
    end
  end
  -- Clone preserves unknown-value types rather than passing through JSON.
  local fields = table.clone(options)
  setmetatable(fields, nil)
  if rawget(options, "layers") ~= nil then
    fields.layers = lowerLayerOverrides(options.layers, "equipment " .. name .. ".layers")
  end
  fields.kind = "equipment"
  fields.name = name
  return table.freeze(fields)
end

return { builders = builders, weaponName = weaponName, itemName = itemName, gearName = gearName, equipmentName = equipmentName }
