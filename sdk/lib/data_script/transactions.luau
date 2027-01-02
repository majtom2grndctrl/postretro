--!nocheck
-- Transaction declarations: `defineTransaction`, what a player pays and what
-- they get for it. Pure data; one counts only once
-- `defineMod({ transactions = { ... } })` registers it.
-- Part chunk of `data_script.luau`: evaluated after `entityReferences` and
-- `impactEvents`, which it reads, and before `playerEvents`, which reads it.
-- See: context/lib/items.md §4

local TransactionsSdk = {}

local boolNode = __postretroExpressionRefs.boolNode
local loweredValue = __postretroExpressionRefs.loweredValue
local lowerGives = __postretroDataScriptParts.entityReferences.lowerGives
local BINDING_NAME_SUGAR_DIAGNOSTIC = __postretroDataScriptParts.impactEvents.BINDING_NAME_SUGAR_DIAGNOSTIC

-- Declarations `defineMod({ transactions })` resolves each handle through.
local transactionDeclarations = setmetatable({}, { __mode = "k" })

--- Declare what a player pays and what they get, for a button, a vending
--- machine or a paid door to share. All of it happens or none: it is refused,
--- and costs nothing, when they are short of any part of `cost`, when nothing
--- in `gives` would change a credited player, or when `when` is false. Luau
--- passes the name explicitly. Register it with
--- `defineMod({ transactions = { transaction } })`.
function TransactionsSdk.defineTransaction(...: any): Transaction
  local name, options = ...
  if type(name) ~= "string" then
    error(BINDING_NAME_SUGAR_DIAGNOSTIC, 2)
  end
  local declaration = table.clone(options or {})
  declaration.kind = "transaction"
  declaration.name = name
  for _, key in { "cost", "gives" } do
    declaration[key] = lowerGives(declaration[key], string.format('defineTransaction("%s").%s', name, key))
  end
  local when = declaration.when
  if when ~= nil then
    declaration.when = if type(when) == "boolean" then boolNode(when) else loweredValue(when)
  end
  local handle = table.freeze({ kind = "transaction", name = name })
  transactionDeclarations[handle] = table.freeze(declaration)
  return handle :: any
end

-- The declaration a `transactions` entry carries across the manifest. Anything
-- else passes through, and the engine rejects it naming the list entry.
local function transactionDeclarationOf(entry: any): any
  local declaration = if type(entry) == "table" then transactionDeclarations[entry] else nil
  return if declaration ~= nil then declaration else entry
end

-- Whether `value` is a transaction's handle.
local function isTransaction(value: any): boolean
  return type(value) == "table" and rawget(value, "kind") == "transaction"
end

-- The name of a transaction's handle.
local function transactionName(value: any, path: string): string
  if not isTransaction(value) then
    error(path .. ": pass a defineTransaction value, never a string", 3)
  end
  return value.name
end

return {
  builders = TransactionsSdk,
  transactionDeclarationOf = transactionDeclarationOf,
  isTransaction = isTransaction,
  transactionName = transactionName,
}
