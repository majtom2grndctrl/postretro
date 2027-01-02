--!nocheck
-- Entity descriptor reference lowering; internal SDK part, no public builders.
-- See: context/lib/scripting.md §1 (Handles over strings).
local equipment = __postretroDataScriptParts.equipment
local boolNode = __postretroExpressionRefs.boolNode
local loweredValue = __postretroExpressionRefs.loweredValue

-- Lists and entries these builders already lowered. A defined entity's
-- `components`, `inventory` or `mesh` fed into another `defineEntity` passes
-- them through; an authored string never lands here, so it still rejects.
local loweredLoadouts = setmetatable({}, { __mode = "k" })
local loweredMountEntries = setmetatable({}, { __mode = "k" })

local function hasNumericKey(value: any): boolean
  for key in pairs(value) do
    if type(key) == "number" then
      return true
    end
  end
  return false
end

local function lowerLoadoutReferences(descriptor: EntityTypeDescriptor)
  local components = descriptor.components
  if components == nil or components.inventory == nil or components.inventory.loadout == nil then
    return
  end

  local loadout = components.inventory.loadout
  if loweredLoadouts[loadout] then
    return
  end
  for index, entry in ipairs(loadout) do
    local entryName = "components.inventory.loadout[" .. tostring(index - 1) .. "]"
    if type(entry) ~= "table" or hasNumericKey(entry) then
      error(entryName .. " must reference an entity descriptor", 3)
    end
    if type(entry.components) ~= "table"
      or type(entry.components.weapon) ~= "table"
      or hasNumericKey(entry.components.weapon)
    then
      error(entryName .. " must reference a descriptor with a weapon block", 3)
    end
    if type(entry.canonicalName) ~= "string" or entry.canonicalName == "" then
      error(entryName .. " must reference a descriptor with a canonical name", 3)
    end
    (loadout :: any)[index] = entry.canonicalName
  end
  loweredLoadouts[loadout] = true
end

-- Validate the `quickMelee` of `components.inventory` and of
-- `components.weapon`: a weapon `defineEntity` value or `false`. The handle
-- stays for native lowering, as in the TS twin.
local function validateQuickMeleeReferences(descriptor: EntityTypeDescriptor)
  local components = (descriptor :: any).components
  if type(components) ~= "table" then
    return
  end
  for _, name in { "inventory", "weapon" } do
    local block = components[name]
    local choice = if type(block) == "table" then block.quickMelee else nil
    if choice ~= nil and choice ~= false then
      equipment.weaponName(choice, `components.{name}.quickMelee`)
    end
  end
end

-- Lower each `components.mesh.mounts` entry's `item` reference to its
-- canonical name, with the same by-value checks as the loadout. It lowers a
-- copy: the authored list, its entries, and a shared or spread `mesh` or
-- `components` table stay untouched, so one list serves several
-- `defineEntity` calls. The lowered copy lands on this descriptor only, and
-- its entries pass through a later `defineEntity` unchanged.
local function lowerMountReferences(descriptor: EntityTypeDescriptor)
  local components = (descriptor :: any).components
  if type(components) ~= "table" or type(components.mesh) ~= "table" then
    return
  end
  local mesh = components.mesh
  local mounts = mesh.mounts
  if type(mounts) ~= "table" then
    return
  end

  -- Keys outside the sequence stay as authored, so the descriptor reader
  -- still rejects a table that is not a list.
  local lowered = table.clone(mounts)
  for index, entry in ipairs(mounts) do
    if type(entry) ~= "table" or hasNumericKey(entry) or loweredMountEntries[entry] then
      continue
    end
    local weaponName = "components.mesh.mounts[" .. tostring(index - 1) .. "].item"
    local weapon = entry.item
    if type(weapon) == "table" and rawget(weapon,"kind") == "gear" then
      local copy = table.clone(entry)
      copy.item = equipment.gearName(weapon,weaponName)
      loweredMountEntries[copy] = true
      lowered[index] = copy
      continue
    end
    if type(weapon) ~= "table" or hasNumericKey(weapon) then
      error(weaponName .. " must reference an entity descriptor", 3)
    end
    if type(weapon.components) ~= "table"
      or type(weapon.components.weapon) ~= "table"
      or hasNumericKey(weapon.components.weapon)
    then
      error(weaponName .. " must reference a descriptor with a weapon block", 3)
    end
    if type(weapon.canonicalName) ~= "string" or weapon.canonicalName == "" then
      error(weaponName .. " must reference a descriptor with a canonical name", 3)
    end
    local loweredEntry = table.clone(entry)
    loweredEntry.item = weapon.canonicalName
    loweredMountEntries[loweredEntry] = true
    lowered[index] = loweredEntry
  end

  local loweredMesh = table.clone(mesh)
  loweredMesh.mounts = lowered
  local loweredComponents = table.clone(components)
  -- The `;` ends this statement: without it Luau reads the parenthesized cast
  -- below as a call on `loweredMesh`.
  loweredComponents.mesh = loweredMesh;
  (descriptor :: any).components = loweredComponents
end

-- Replace each fluent ref in a life state's `assistable` with its IR: a ref
-- keeps its node outside the table, so it would not survive serialization.
local function lowerAssistableReferences(descriptor: EntityTypeDescriptor)
  local components = (descriptor :: any).components
  if type(components) ~= "table" or type(components.lifeStates) ~= "table" then
    return
  end
  local states = components.lifeStates.states
  if type(states) ~= "table" then
    return
  end
  for _, profile in pairs(states) do
    local assistable = if type(profile) == "table" then profile.assistable else nil
    if type(assistable) == "table" then
      for _, field in { "radius", "holdMs" } do
        if assistable[field] ~= nil then
          assistable[field] = loweredValue(assistable[field])
        end
      end
    end
  end
end

-- Replace each fluent ref in a health layer's parameters and in each `resist`
-- (a layer's and health's own) with its IR, as `assistable` does.
local function lowerDefenseLayerReferences(descriptor: EntityTypeDescriptor)
  local components = (descriptor :: any).components
  local health = if type(components) == "table" then components.health else nil
  if type(health) ~= "table" then
    return
  end
  if health.max ~= nil then
    health.max = loweredValue(health.max)
  end
  local function lowerResist(resist: any)
    if type(resist) ~= "table" then
      return
    end
    for key, value in pairs(resist) do
      resist[key] = loweredValue(value)
    end
  end
  if type(health.layers) == "table" then
    for _, entry in ipairs(health.layers) do
      if type(entry) == "table" then
        for _, field in { "capacity", "rechargeDelayMs", "rechargeRate" } do
          if entry[field] ~= nil then
            entry[field] = loweredValue(entry[field])
          end
        end
        lowerResist(entry.resist)
      end
    end
  end
  lowerResist(health.resist)
end

-- Replace each fluent ref in a `weaponSpeed` entry with its IR, as
-- `assistable` does.
local function lowerWeaponSpeedReferences(descriptor: EntityTypeDescriptor)
  local components = (descriptor :: any).components
  local speed = if type(components) == "table" then components.weaponSpeed else nil
  if type(speed) ~= "table" then
    return
  end
  for _, field in { "switch", "reload", "attack" } do
    if speed[field] ~= nil then
      speed[field] = loweredValue(speed[field])
    end
  end
end

-- Replace a fluent ref in `inventory.slots` with its IR, as `assistable` does.
local function lowerInventoryReferences(descriptor: EntityTypeDescriptor)
  local components = (descriptor :: any).components
  local inventory = if type(components) == "table" then components.inventory else nil
  if type(inventory) == "table" and inventory.slots ~= nil then
    inventory.slots = loweredValue(inventory.slots)
  end
end

-- Weapon entries this builder made, which a later `defineEntity` passes
-- through; an authored one names its weapon by string, so it rejects.
local loweredWeaponGives = setmetatable({}, { __mode = "k" })

-- Lower a copy of a `gives` list: a weapon's `defineEntity` value becomes an
-- entry naming it, and each fluent `amount` its IR. `path` is the list's
-- authored key path.
local function lowerGives(gives: any, path: string): any
  if type(gives) ~= "table" then
    return gives
  end
  local lowered = table.clone(gives)
  for index, entry in ipairs(gives) do
    if type(entry) ~= "table" or hasNumericKey(entry) or loweredWeaponGives[entry] then
      continue
    end
    if entry.kind == nil or entry.kind == "weapon" then
      local weapon = equipment.weaponName(entry, path .. "[" .. tostring(index - 1) .. "]")
      local give = table.freeze({ kind = "weapon", weapon = weapon })
      loweredWeaponGives[give] = true
      lowered[index] = give
      continue
    end
    local copy = table.clone(entry)
    if copy.amount ~= nil then
      copy.amount = loweredValue(copy.amount)
    end
    lowered[index] = copy
  end
  return lowered
end

-- Lower what `components.touchable` gives and its `takeWhen`, on a copy: the
-- authored lists and a shared or spread `touchable` stay untouched.
local function lowerTouchableReferences(descriptor: EntityTypeDescriptor)
  local components = (descriptor :: any).components
  local touchable = if type(components) == "table" then components.touchable else nil
  if type(touchable) ~= "table" then
    return
  end
  local loweredTouchable = table.clone(touchable)
  for _, key in { "gives", "ifOwned" } do
    loweredTouchable[key] = lowerGives(touchable[key], "components.touchable." .. key)
  end
  local takeWhen = touchable.takeWhen
  if takeWhen ~= nil then
    loweredTouchable.takeWhen = if type(takeWhen) == "boolean" then boolNode(takeWhen) else loweredValue(takeWhen)
  end
  local loweredComponents = table.clone(components)
  loweredComponents.touchable = loweredTouchable;
  (descriptor :: any).components = loweredComponents
end

-- Validate each wield action before the bridge: closed keys and a weapon
-- `defineEntity` value. The handle stays for native lowering, as in the TS
-- twin; the native reader rejects a non-string `at`.
local function validateWieldReferences(descriptor)
  local seen = {}
  local function visit(value,path,depth)
    if type(value) ~= "table" or depth >= 64 or seen[value] then return end
    seen[value] = true
    local action = rawget(value,"action")
    if type(action) == "table" and rawget(action,"wield") ~= nil then
      for key in pairs(action) do
        if key ~= "wield" and key ~= "at" then error(path .. ".action: unknown key " .. tostring(key),3) end
      end
      equipment.weaponName(action.wield,path .. ".action.wield")
    end
    for key,child in pairs(value) do visit(child,path .. "." .. tostring(key),depth+1) end
  end
  local components = descriptor.components
  visit(if type(components)=="table" then components.behavior else nil,"components.behavior",0)
end

return {
  builders = {},
  validateWieldReferences = validateWieldReferences,
  validateQuickMeleeReferences = validateQuickMeleeReferences,
  lowerLoadoutReferences = lowerLoadoutReferences,
  lowerMountReferences = lowerMountReferences,
  lowerAssistableReferences = lowerAssistableReferences,
  lowerDefenseLayerReferences = lowerDefenseLayerReferences,
  lowerWeaponSpeedReferences = lowerWeaponSpeedReferences,
  lowerInventoryReferences = lowerInventoryReferences,
  lowerGives = lowerGives,
  lowerTouchableReferences = lowerTouchableReferences,
}
