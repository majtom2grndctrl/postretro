--!nocheck
-- Player-event builders: the `becomes` / `ceases` edge words, the discrete
-- `assistReceived` / `assistGiven` / `pickedUp` / `shotFired` / `transacted` /
-- `refused` / `requested` sources, and the `players():on` descriptor. Pure
-- data; effective only when returned under a manifest's `playerEvents`.
-- Part chunk of `data_script.luau`: evaluated first, published through the
-- temporary `__postretroDataScriptParts` bridge (`commands.luau` reads
-- `playerEvent` from it for `players():on`), and its builders merged into the
-- returned table. Type names refer to the declarations in `data_script.luau`.
-- See: context/lib/scripting.md §12 (Player events)

local PlayerEventsSdk = {}

local boolNode = __postretroExpressionRefs.boolNode
local loweredValue = __postretroExpressionRefs.loweredValue
local equipment = __postretroDataScriptParts.equipment
local transactions = __postretroDataScriptParts.transactions
local playerRequestName = __postretroDataScriptParts.playerRequests.playerRequestName

-- Any fluent value (even a NumberRef from untyped code) lowers to IR, so the
-- engine's "condition must produce Bool" check names the event instead of a
-- malformed-descriptor error.
local function lowerCondition(cond: any): any
  if type(cond) == "boolean" then
    return boolNode(cond)
  end
  return loweredValue(cond)
end

-- Only edges built here lower; a hand-built `{ edge, condition }` is rejected
-- at author time rather than reaching the engine as a guess.
local edges = setmetatable({}, { __mode = "k" })

local function edgeWord(edge: string, cond: BoolRef): PlayerEventEdge
  local handle = table.freeze({})
  edges[handle] = { edge = edge, condition = lowerCondition(cond) }
  return handle
end

--- Fire when `cond` turns true for a player. A player first observed while
--- `cond` holds fires too.
function PlayerEventsSdk.becomes(cond: BoolRef): PlayerEventEdge
  return edgeWord("becomes", cond)
end

--- Fire when `cond` turns false for a player who was observed with it true.
function PlayerEventsSdk.ceases(cond: BoolRef): PlayerEventEdge
  return edgeWord("ceases", cond)
end

-- `only` is the one item, weapon or transaction the source hears, by kind.
local function discrete(edge: string, only: { [string]: string }?): PlayerEventEdge
  local handle = table.freeze({})
  local data = table.clone(only or {})
  data.edge = edge
  edges[handle] = data
  return handle
end

--- Fire on the target when an assist completes on them; `on.player` is the
--- target. Host only; carries no condition.
function PlayerEventsSdk.assistReceived(): PlayerEventEdge
  return discrete("assistReceived")
end

--- Fire on the helper when their assist completes; `on.player` is the
--- helper. Host only; carries no condition.
function PlayerEventsSdk.assistGiven(): PlayerEventEdge
  return discrete("assistGiven")
end

--- Fire on a player who took an item, after it gave; `on.player` is the
--- taker. `item` hears that one alone. Host only; carries no condition.
function PlayerEventsSdk.pickedUp(item: EntityTypeDescriptor?): PlayerEventEdge
  return discrete("pickedUp", if item == nil then nil else { item = equipment.itemName(item, "pickedUp") })
end

--- Fire on a player once per shot, however many pellets, and once per melee
--- swing, hit or miss; `on.player` is the shooter. `weapon` hears that one
--- alone. Host only; carries no condition.
function PlayerEventsSdk.shotFired(weapon: WeaponEntityDescriptor?): PlayerEventEdge
  return discrete("shotFired", if weapon == nil then nil else { weapon = equipment.weaponName(weapon, "shotFired") })
end

--- Fire on a player once per sale that went through, after everyone's counts
--- moved; `on.player` is who paid. `transaction` hears that one alone; without
--- it every sale is heard, an item bought off its point among them, which fires
--- `pickedUp` too. Host only; carries no condition.
function PlayerEventsSdk.transacted(transaction: Transaction?): PlayerEventEdge
  return discrete(
    "transacted",
    if transaction == nil
      then nil
      else { transaction = transactions.transactionName(transaction, "transacted") }
  )
end

--- Fire on a player who tried to buy and was sold nothing: short of the price,
--- no use for it, dead, or beaten to it. `what` hears one transaction or one
--- item for sale alone. A free item left lying fires nothing. Host only; carries
--- no condition.
function PlayerEventsSdk.refused(what: (Transaction | EntityTypeDescriptor)?): PlayerEventEdge
  if what == nil then
    return discrete("refused")
  end
  return discrete(
    "refused",
    if transactions.isTransaction(what)
      then { transaction = what.name }
      else { item = equipment.itemName(what, "refused") }
  )
end

--- Fire on a player who asked for `request` from a button or a text entry;
--- `on.player` is the asker. `when` is a condition over them that must hold,
--- read before any reaction to the same press runs. A dead or downed player's
--- request is heard too. Host only.
function PlayerEventsSdk.requested(request: PlayerRequest, options: { when: BoolRef? }?): PlayerEventEdge
  local when = if options ~= nil then options.when else nil
  local handle = table.freeze({})
  edges[handle] = {
    edge = "requested",
    request = playerRequestName(request, "requested"),
    when = if when ~= nil then lowerCondition(when) else nil,
  }
  return handle
end

-- Build the `players():on` descriptor. Reaction handles lower to their
-- dispatch names; bare names pass through.
local function playerEvent(edge: PlayerEventEdge, fire: {any}, options: PlayerEventOptions?): PlayerEventDescriptor
  local data = if type(edge) == "table" then edges[edge] else nil
  if data == nil then
    error(
      "players():on: `edge` must come from becomes(cond), ceases(cond), assistReceived(), assistGiven(), pickedUp(item?), shotFired(weapon?), transacted(transaction?), refused(what?) or requested(request)",
      2
    )
  end
  local names = {}
  for i, reaction in ipairs(fire) do
    names[i] = if type(reaction) == "string" then reaction else reaction.name
  end
  -- A discrete source's data carries no condition, so none is written.
  local out: PlayerEventDescriptor = {
    edge = data.edge,
    condition = data.condition,
    item = data.item,
    weapon = data.weapon,
    transaction = data.transaction,
    request = data.request,
    when = data.when,
    fire = names,
  }
  if options ~= nil and options.levels ~= nil then
    out.levels = options.levels
  end
  return out
end

return {
  builders = PlayerEventsSdk,
  playerEvent = playerEvent,
}
