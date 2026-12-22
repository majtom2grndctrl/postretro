--!strict
-- Allegiance vocabulary for `require("postretro/combat")`: factions, sentiment
-- and friendly-fire rows, the built-in faction names, and the live sentiment
-- and friendly-fire verbs.
-- See: context/lib/entity_model.md §Components (Allegiance) · context/lib/scripting.md §7, §10.4

local CombatSdk = {}

--- The faction every player pawn carries. Any faction-name argument accepts it.
CombatSdk.playerFaction = "@postretro.player"

--- The faction a brain without `components.faction` joins. Any faction-name
--- argument accepts it.
CombatSdk.defaultEnemyFaction = "@postretro.default-enemy"

-- A shallow copy, so a later edit to the author's table cannot reach the
-- result; anything else passes through for the engine to refuse by name.
local function withPair(fromKey: string, from: string, toKey: string, to: string, values: any): any
  local result: any = {}
  if type(values) == "table" then
    for key, value in values do
      result[key] = value
    end
  end
  result[fromKey] = from
  result[toKey] = to
  return result
end

--- Pure builder for a stable named faction declaration. Include the result in
--- `defineMod({ factions = { ... } })`; archetypes refer to the name through
--- `components.faction`. Names beginning with `@postretro.` are engine-reserved.
function CombatSdk.defineFaction(name: string): FactionDescriptor
  return { name = name }
end

--- Build one directed faction relationship for `sentiment` in the returned
--- mod manifest. Negative sentiment is hostile, zero neutral, and positive
--- allied; the engine validates both faction names at manifest drain. An
--- optional non-negative `decay` rate overrides `factionSentimentDecay`; zero
--- holds this relationship after a runtime change. Without a `tolerance` the
--- row adds none of its own.
function CombatSdk.sentiment(
  fromFaction: string,
  toFaction: string,
  values: { sentiment: number, tolerance: number?, decay: number? }
): FactionSentimentDescriptor
  return {
    fromFaction = fromFaction,
    toFaction = toFaction,
    sentiment = values.sentiment,
    tolerance = values.tolerance,
    decay = values.decay,
  }
end

--- Build one directed friendly-fire row for `friendlyFire` in the returned mod
--- manifest: what a landed hit from `fromFaction` does to `toFaction`.
--- `damage` scales damage and is required; `knockback` defaults to `damage`;
--- `dispatch` (`true`, `false` or a list of damage types) says which hits
--- register and defaults to `damage > 0`; `shots` (`"pass"` or `"stop"`)
--- defaults to passing a hit the row reduces to nothing. Each name is a
--- declared faction, `playerFaction` or `defaultEnemyFaction`; a pair appears
--- at most once.
function CombatSdk.friendlyFire(
  fromFaction: string,
  toFaction: string,
  values: FriendlyFireRow
): FriendlyFireDescriptor
  return withPair("fromFaction", fromFaction, "toFaction", toFaction, values)
end

--- Set the live sentiment from faction `from` toward faction `to` at the
--- frame-end game-logic drain. This replaces only that directional pair's live
--- value and never changes authored baseline content. Negative values degrade
--- the relationship; positive values bond it. Unknown faction names warn and
--- no-op when the reaction drains.
function CombatSdk.setSentiment(from: string, to: string, value: number): SystemReactionStep
  return { primitive = "setSentiment", args = { from = from, to = to, value = value } }
end

--- Add `delta` to the live sentiment from faction `from` toward faction `to`
--- at the frame-end game-logic drain. It starts from the current live value,
--- or the authored baseline when this directional pair has not diverged.
--- Negative deltas degrade the relationship; positive deltas bond it. Unknown
--- faction names warn and no-op when the reaction drains.
function CombatSdk.adjustSentiment(from: string, to: string, delta: number): SystemReactionStep
  return { primitive = "adjustSentiment", args = { from = from, to = to, delta = delta } }
end

--- Replace the live friendly-fire row from faction `from` toward faction `to`
--- at the frame-end game-logic drain, so the first hit to read it lands on the
--- next tick. `values` takes a manifest row's keys and defaults. The host owns
--- the live table: it replicates, saves with the run and resets with a new
--- run. A write equal to the pair's authored or default row leaves no live
--- row; there is no reset verb. An unknown faction or `dispatch` damage type
--- warns and no-ops when the reaction drains; a malformed row skips that step
--- and the reaction's other steps still run.
function CombatSdk.setFriendlyFire(from: string, to: string, values: FriendlyFireRow): SystemReactionStep
  return { primitive = "setFriendlyFire", args = withPair("from", from, "to", to, values) }
end

return CombatSdk
