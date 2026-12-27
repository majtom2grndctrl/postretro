--!nocheck
-- Attack, stance, attack-mode and strike declarations: `defineAttack`,
-- `defineStance`, `defineAttackMode`, `defineStrike` and the `attackMode`
-- alt-fire routes. A handle carries its whole declaration, so a behavior or
-- weapon that references it needs no separate registration; load-time lowering
-- in the engine resolves handles to the names the runtime descriptor uses.
-- Part chunk of `data_script.luau`: evaluated before it, its builders merged
-- into the returned table.
-- See: context/lib/scripting.md §2 (Attack and stance declarations)

local AttacksSdk = {}

-- Captured at load: the bridge global is cleared once the SDK prelude returns.
-- A standalone load (a test) has none and builds no refs.
local expressionRefs = rawget(_G, "__postretroExpressionRefs")

local ATTACK_NAME_DIAGNOSTIC =
  "defineAttack needs its name: Luau passes it explicitly, as defineAttack(name, { ... })"
local ATTACK_MODE_NAME_DIAGNOSTIC =
  "defineAttackMode needs its name: Luau passes it explicitly, as defineAttackMode(name, { ... })"
local ATTACK_MODE_IS_DIAGNOSTIC = "attackMode.is takes an attack-mode handle from defineAttackMode"
local STANCE_NAME_DIAGNOSTIC =
  "defineStance needs its name: Luau passes it explicitly, as defineStance(name, { ... })"
local STRIKE_NAME_DIAGNOSTIC =
  "defineStrike needs its name: Luau passes it explicitly, as defineStrike(name, { ... })"

-- A handle is its declaration plus `kind` and `name`, frozen. Nested handles
-- (an attack's stances, its draws' tokens) stay the frozen handles they are.
local function handle(kind: string, name: string, declaration: any): any
  local fields = table.clone(declaration or {})
  setmetatable(fields, nil)
  fields.kind = kind
  fields.name = name
  return table.freeze(fields)
end

--- Declare an attack: its engine fields (`strike`, `cooldownMs`, `queueRange`,
--- `draws`, ... or `weapon`, or a contact attack's `damage` and `maxRange`)
--- plus the stance it begins and ends in and its `release` and `recover`. Luau passes the name explicitly. Reference the
--- handle wherever an attack is meant: `action = { attack = slam }`,
--- `attackTurn`, a behavior's `attacks` list, `attackTurnFree`,
--- `attackTurnHeld`.
function AttacksSdk.defineAttack(...: any): Attack
  local name, declaration = ...
  if type(name) ~= "string" then
    error(ATTACK_NAME_DIAGNOSTIC, 2)
  end
  return handle("attack", name, declaration)
end

--- Declare a stance: a pose an enemy rests in before an attack that names it
--- as its `beginningStance`. Luau passes the name explicitly.
function AttacksSdk.defineStance(...: any): Stance
  local name, options = ...
  if type(name) ~= "string" then
    error(STANCE_NAME_DIAGNOSTIC, 2)
  end
  return handle("stance", name, options)
end

--- Declare an attack mode: a configuration a weapon offers, overriding its
--- `primary`, `secondary`, reach (`rangeScale`), `damageType`, `projectile`,
--- `splash` or idle pose (`clips`). Luau passes the name explicitly: nonempty
--- ASCII of at most 64 bytes in `[A-Za-z0-9_.:-]`. List the handle in a
--- weapon's `modes`; reference it as a weapon's `defaultMode`, in
--- `attackMode.select(mode)` and as an attack's `mode`.
function AttacksSdk.defineAttackMode(...: any): AttackMode
  local name, declaration = ...
  if type(name) ~= "string" then
    error(ATTACK_MODE_NAME_DIAGNOSTIC, 2)
  end
  return handle("attackMode", name, declaration)
end

--- Declare a strike: one swing of a melee weapon or of an enemy's body, with
--- its `arc` in degrees and, optionally, its `reach`, `damage`, `damageType`, `swingMs`, hit
--- `window`, combo `chain`, `knockback` and `scale`. Luau passes the name
--- explicitly. List the handle in the `steps` of a weapon whose `resolution`
--- is `"melee"`; several strikes are a combo, and one handle may stand in many
--- places. Or name it as an attack's `strike`, with its `reach` and `damage`
--- set. The name labels the strike in messages, so two strikes may share
--- one.
function AttacksSdk.defineStrike(...: any): Strike
  local name, options = ...
  if type(name) ~= "string" then
    error(STRIKE_NAME_DIAGNOSTIC, 2)
  end
  local fields = table.clone(options or {})
  setmetatable(fields, nil)
  -- A fluent ref keeps its node outside the table, so it would not survive
  -- serialization. Anything else crosses as authored, for the engine to judge.
  if type(fields.scale) == "table" then
    local scale = {}
    for axis, value in pairs(fields.scale) do
      scale[axis] = expressionRefs.loweredValue(value)
    end
    fields.scale = table.freeze(scale)
  end
  return handle("strike", name, fields)
end

--- Alt-fire routes: a weapon's or mode's `secondary` may take one in place of
--- an activation. A route acts only on a weapon listing two or more modes.
--- `is(mode)` tests the player's applied mode.
AttacksSdk.attackMode = table.freeze({
  cycle = function(): any
    return table.freeze({ kind = "attackModeRoute", route = "cycle" })
  end,
  select = function(mode: any): any
    return table.freeze({ kind = "attackModeRoute", route = "select", mode = mode })
  end,
  is = function(mode: any): any
    if type(mode) ~= "table" or mode.kind ~= "attackMode" then
      error(ATTACK_MODE_IS_DIAGNOSTIC, 2)
    end
    return expressionRefs.boolRef({ op = "input", name = "player.inAttackMode:" .. mode.name })
  end,
})

return {
  builders = AttacksSdk,
}
