--!strict
-- Data-script vocabulary: pure descriptor builders for `ModManifest` and
-- `setupLevel`. `defineReaction` and `defineEntity` construct
-- typed plain tables that the engine deserializes from the script's
-- return value. They never call back into Rust -- the FFI boundary is the
-- `return` statement of the script entry point.
-- See: context/lib/scripting.md §2 (Data context lifecycle)
--
-- ---------------------------------------------------------------------
-- Canonical author example -- entity types registered via the mod manifest,
-- per-level reactions via `setupLevel`.
--
-- ```lua
-- return defineMod({
--   name = "MyMod",
--   id = "example.my-mod",
--   version = "1.0.0",
--   -- Entity types are returned from the mod manifest and survive level
--   -- unload. Use `defineEntity` for a typed construction site at the FFI
--   -- boundary.
--   entities = {
--     defineEntity({
--       classname = "light_dynamic",
--       components = { light = { color = { x = 1, y = 0.8, z = 0.6 }, intensity = 1.0, range = 6.0, is_dynamic = true } },
--     }),
--   },
-- })
--
-- function setupLevel(_ctx)
--   -- The manifest carries only per-level reactions.
--   return {
--     reactions = {
--       defineReaction("reactorWave1", {
--         progress = { tag = "reactorWave1Monsters", at = 1.0, fire = "wave1Complete" },
--       }),
--       defineReaction("wave1Complete", {
--         primitive = "moveGeometry",
--         tag = "reactorChambers",
--         onComplete = "wave2Revealed",
--       }),
--     },
--   }
-- end
-- ```
-- ---------------------------------------------------------------------

-- Empty Luau tables have no sequence/map distinction. Runtime states provide
-- mlua's private array metatable while this SDK module loads; capturing it here
-- preserves only builder-owned descriptor arrays across serde. Standalone SDK
-- evaluation used by focused tests falls back to ordinary tables.
local DESCRIPTOR_ARRAY_METATABLE = rawget(_G, "__postretroArrayMetatable")

local function descriptorArray(values: any): any
  if DESCRIPTOR_ARRAY_METATABLE == nil then
    return values
  end
  return setmetatable(values, DESCRIPTOR_ARRAY_METATABLE)
end

--- Progress-subscription reaction body: fires `fire` when entities tagged
--- `tag` cross the kill ratio `at` (0.0–1.0).
export type ProgressReactionDescriptor = {
  progress: { tag: string, at: number, fire: string },
}

--- Primitive reaction body: invokes the named Rust primitive. A group command
--- (`npcs(...)`, `players()`) carries `kind` and an optional `tag` filter; a
--- subject-token command (`on.activators`, `on.trigger`, `on.teleporter`,
--- `on.player`) carries `target = "@activators"`, `"@trigger"`,
--- `"@teleporter"` or `"@player"`. A raw descriptor with only a non-empty `tag` resolves over every entity
--- carrying it (fog, emitter and animation primitives have no typed builder).
--- True system reactions carry neither and enqueue typed engine commands such
--- as `playSound`, `rumble`, `flashScreen`, and the UI-stack reactions. `args`
--- carries the primitive's typed payload (e.g. `{ scale = 0 }` for
--- `setEmitterRate`).
export type PrimitiveReactionDescriptor = {
  primitive: string,
  kind: GroupKind?,
  tag: string?,
  target: SubjectTokenTarget?,
  args: { [string]: any }?,
  onComplete: string?,
}

--- A system reaction (`playSound`, `updateState`, the Ghost bus setter, ...): a
--- body on its own, and a step in a list, doing what the same reaction does as
--- a body. It names no target.
export type SystemReactionStep = {
  primitive: string,
  args: { [string]: any }?,
}

--- Kinds a group command addresses.
export type GroupKind = "npc" | "player"

--- One group command: a primitive descriptor carrying `kind` (and an optional
--- `tag` filter) instead of a target. Legal both as a reaction body and
--- directly as a sequence entry; the group resolves when the command takes
--- effect.
export type GroupCommand = {
  primitive: string,
  kind: GroupKind,
  tag: string?,
  args: { [string]: any },
}

--- The subject a token command addresses: this fire's activators, the volume
--- that fired, the teleporter that fired, the seam or item point it
--- fired on, or the event's player.
export type SubjectTokenTarget = "@activators" | "@trigger" | "@teleporter" | "@seam" | "@itemSpawn" | "@player"

--- One subject-token command (`on.activators`, `on.trigger`, `on.teleporter`,
--- `on.player`): a primitive
--- descriptor whose `target` names the fire's subject. Legal both as a reaction
--- body and directly as a sequence entry, but only before any `wait`.
export type SubjectTokenCommand = {
  primitive: string,
  target: SubjectTokenTarget,
  args: { [string]: any },
}

--- Selects the NPCs a group command reaches. Omit `tag` for every NPC.
export type NpcGroupFilter = { tag: string? }

--- Typed, additive partial for NPC state updates.
export type NpcStateUpdateArgs = { aggro: boolean? }

--- Brain-driven characters that are not players. Opaque: no members, no
--- length; indexing anything but a verb raises.
export type NpcGroup = {
  equip: (self: NpcGroup, set: Equipment) -> GroupCommand,
  wield: (self: NpcGroup, weapon: WeaponEntityDescriptor) -> GroupCommand,
  update: (self: NpcGroup, fields: NpcStateUpdateArgs) -> GroupCommand,
  damage: (self: NpcGroup, amount: number, options: DamageOptions?) -> GroupCommand,
  on: (self: NpcGroup, source: NpcEventSource, fire: {NpcEventReaction}) -> NpcEventDescriptor,
}

--- An NPC event source built with `entersLifeState`.
export type NpcEventSource = { __npcEventSource: true }

--- A reaction name or a handle that needs no event subject.
export type NpcEventReaction = Reaction<{}> | string

--- One `npcEvents` entry, built with `npcs():on`.
export type NpcEventDescriptor = {
  tag: string?,
  source: { kind: "entersLifeState", state: string },
  fire: {string},
}

--- Options for relocating a player to its seat placement on the next tick.
--- `health` lies in (0, max] and defaults to the pawn's maximum; a value
--- outside that range, or a non-finite one, warns and restores the maximum.
--- `lifeState` names the state to enter at elapsed zero and defaults to the
--- descriptor's `initial`.
export type RespawnOptions = { health: number?, lifeState: string? }

--- Every seat-bound player pawn. Opaque: no members, no length; indexing
--- anything but a verb raises.
export type PlayerGroup = {
  damage: (self: PlayerGroup, amount: number, options: DamageOptions?) -> GroupCommand,
  grantHealth: (self: PlayerGroup, amount: number) -> GroupCommand,
  setLifeState: (self: PlayerGroup, name: string) -> GroupCommand,
  respawn: (self: PlayerGroup, options: RespawnOptions?) -> GroupCommand,
  grantResource: (self: PlayerGroup, resource: Resource, amount: number) -> GroupCommand,
  takeResource: (self: PlayerGroup, resource: Resource, amount: number) -> GroupCommand,
  grantLayer: (self: PlayerGroup, layer: DefenseLayer, amount: number?) -> GroupCommand,
  addSlot: (self: PlayerGroup, slot: StateRef<number>, delta: number) -> GroupCommand,
  on: (self: PlayerGroup, edge: PlayerEventEdge, fire: {Reaction<any> | string}, options: PlayerEventOptions?) -> PlayerEventDescriptor,
}

--- What a player event fires on. Build it with `becomes(cond)`,
--- `ceases(cond)`, `assistReceived()`, `assistGiven()`, `pickedUp(item?)`,
--- `shotFired(weapon?)`, `transacted(transaction?)`, `refused(what?)` or
--- `requested(request)`.
export type PlayerEventEdge = { __playerEventEdge: true }

--- `levels` scopes a `ModManifest` entry to matching map tags; a level
--- script's entry must omit it.
export type PlayerEventOptions = { levels: {string}? }

--- One `playerEvents` entry, as `players():on` builds it. A discrete source
--- (`assistReceived` / `assistGiven` / `pickedUp` / `shotFired` / `transacted` /
--- `refused` / `requested`) carries no `condition`; `requested` may carry `when`.
export type PlayerEventDescriptor = {
  edge: "becomes" | "ceases" | "assistReceived" | "assistGiven" | "pickedUp" | "shotFired" | "transacted" | "refused" | "requested",
  condition: RuntimeValue?,
  item: string?,
  weapon: string?,
  transaction: string?,
  request: string?,
  when: RuntimeValue?,
  fire: {string},
  levels: {string}?,
}

--- One step in a `sequence` reaction body. Sequence steps target a single
--- `EntityId`; tag-targeted primitives (`setEmitterRate`) belong on the
--- `reactions:` -> `Primitive` path, not on `sequence`.
export type SetLightAnimationStep = {
  id: number,
  primitive: "setLightAnimation",
  args: any,
}

--- Fog sequence step shapes accepted by sequence reactions. Mirrors the
--- generated step types in `postretro.d.luau`; new sequenced fog
--- primitives extend both unions in lockstep.
--- `SetFogAnimationStep` is declared in `postretro.d.luau` (SDK lib block)
--- and included in `SequenceStep` below — no local redeclaration needed.
export type SetFogDensityStep = {
  id: number,
  primitive: "setFogDensity",
  args: { density: number },
}

export type SetFogGlowStep = {
  id: number,
  primitive: "setFogGlow",
  args: { glow: number },
}

export type SetFogEdgeSoftnessStep = {
  id: number,
  primitive: "setFogEdgeSoftness",
  args: { edgeSoftness: number },
}

export type SetFogFalloffStep = {
  id: number,
  primitive: "setFogFalloff",
  args: { falloff: number },
}

export type SetFogParamsStep = {
  id: number,
  primitive: "setFogParams",
  args: { density: number?, glow: number?, edgeSoftness: number?, falloff: number?, tint: {number}?, saturation: number?, minBrightness: number?, lightRange: number? },
}

--- Emissive sequence step shapes. `SetEmissiveAnimationStep` is declared in
--- `postretro.d.luau` (SDK lib block) and included in `SequenceStep` below.
export type SetEmissiveBrightnessStep = {
  id: number,
  primitive: "setEmissiveBrightness",
  args: { brightness: number },
}

export type SetEmissiveColorStep = {
  id: number,
  primitive: "setEmissiveColor",
  args: { color: {number} },
}

export type MoverStartStep = {
  id: number,
  primitive: "moverStart",
  args: {},
}

export type MoverStopStep = {
  id: number,
  primitive: "moverStop",
  args: {},
}

export type MoverReverseStep = {
  id: number,
  primitive: "moverReverse",
  args: {},
}

export type MoverGoToPathNodeStep = {
  id: number,
  primitive: "moverGoToPathNode",
  args: { node: string },
}

export type MoverSetSpinRateStep = {
  id: number,
  primitive: "moverSetSpinRate",
  args: { rate: number },
}

export type MoverSetBlockPolicyStep = {
  id: number,
  primitive: "moverSetBlockPolicy",
  args: { policy: "displace" | "reverse" | "stop" | "crush" },
}

export type ArmTeleporterStep = { id: EntityId, primitive: "armTeleporter", args: {} }
export type DisarmTeleporterStep = { id: EntityId, primitive: "disarmTeleporter", args: {} }
export type ArmSeamStep = { id: EntityId, primitive: "armSeam", args: {} }
export type DisarmSeamStep = { id: EntityId, primitive: "disarmSeam", args: {} }
--- Member categories a ghost link shows; an omitted category keeps its value.
export type GhostLinkMembersArgs = { players: boolean?, entities: boolean?, projectiles: boolean?, movers: boolean? }
--- A ghost link's colour filter: each named field ramps on its own over
--- `periodMs` (default 0); an omitted field keeps its value and any ramp in
--- flight. `tint` is `{ r, g, b }`; `tint` components, `opacity` and `saturation`
--- lie in 0..=1, and `periodMs` is finite and at least 0. Naming none of
--- `tint`, `opacity` and `saturation` warns and drops the step.
export type GhostColorFilterArgs = { tint: {number}?, opacity: number?, saturation: number?, periodMs: number? }
export type ArmGhostLinkStep = { id: EntityId, primitive: "armGhostLink", args: {} }
export type DisarmGhostLinkStep = { id: EntityId, primitive: "disarmGhostLink", args: {} }
export type SetGhostLinkMembersStep = { id: EntityId, primitive: "setGhostLinkMembers", args: GhostLinkMembersArgs }
export type SetGhostLinkColorFilterStep = { id: EntityId, primitive: "setGhostLinkColorFilter", args: GhostColorFilterArgs }
export type ArmTriggerStep = {
  id: number,
  primitive: "armTrigger",
  args: {},
}

export type DisarmTriggerStep = {
  id: number,
  primitive: "disarmTrigger",
  args: {},
}

--- Member step: spawn one batch from one spawner (`s:fire()`).
export type SpawnFromSpawnerStep = {
  id: number,
  primitive: "spawnFromSpawner",
}

--- Sequence step that puts a fresh item on one item point (`s:fire()`).
export type FireItemSpawnStep = {
  id: EntityId,
  primitive: "fireItemSpawn",
}

--- Member steps on one projectile trap (`t:fire()`, `t:start(options)`,
--- `t:stop()`). Every trap step is host-only.
export type FireTrapStep = {
  id: number,
  primitive: "fireTrap",
}

export type StartTrapStep = {
  id: number,
  primitive: "startTrap",
  args: { intervalMs: number?, phaseMs: number? }?,
}

export type StopTrapStep = {
  id: number,
  primitive: "stopTrap",
}

--- Member steps on one attack pool (`p:start()`, `p:stop()`). Every attack
--- pool step is host-only.
export type StartAttackPoolStep = {
  id: number,
  primitive: "startAttackPool",
}

export type StopAttackPoolStep = {
  id: number,
  primitive: "stopAttackPool",
}

export type WaitArgs = { durationMs: number, interruptible: boolean }
export type FireArgs = { event: string } | { ask: Transaction | PlayerRequest }

--- Control step: enrolls the rest of the sequence body with the host
--- scheduler and stops; the tail resumes after `durationMs` (rounded up to
--- whole authoritative ticks).
export type WaitStep = {
  id: "@wait",
  primitive: "wait",
  args: WaitArgs,
}

--- Control step: dispatches a named reaction from inside a sequence body.
export type FireStep = {
  id: "@fire",
  primitive: "fire",
  args: FireArgs,
}

-- `SetFogAnimationStep` is declared in `postretro.d.luau` (the SDK lib
-- block generated from the primitive registry) and is not redeclared here.
--- Ordered member, group, subject-token, system and control steps. Steps
--- begin in array order; `fire` queues a named dispatch, while `wait` stops
--- the current drain and resumes the remaining tail after its delay.
export type SequenceStep = SetLightAnimationStep | SetFogDensityStep | SetFogGlowStep | SetFogEdgeSoftnessStep | SetFogFalloffStep | SetFogParamsStep | SetFogAnimationStep | SetEmissiveBrightnessStep | SetEmissiveColorStep | SetEmissiveAnimationStep | MoverStartStep | MoverStopStep | MoverReverseStep | MoverGoToPathNodeStep | MoverSetSpinRateStep | MoverSetBlockPolicyStep | ArmTeleporterStep | DisarmTeleporterStep | ArmSeamStep | DisarmSeamStep | ArmGhostLinkStep | DisarmGhostLinkStep | SetGhostLinkMembersStep | SetGhostLinkColorFilterStep | ArmTriggerStep | DisarmTriggerStep | SpawnFromSpawnerStep | FireItemSpawnStep | FireTrapStep | StartTrapStep | StopTrapStep | StartAttackPoolStep | StopAttackPoolStep | GroupCommand | SubjectTokenCommand | SystemReactionStep | WaitStep | FireStep

--- Steps in authored order. Nested tables of steps flatten at any depth, so the
--- tables member methods, `wait()` and `fire()` return need no `append`. A
--- reaction handle, a `progress` body, a nested `{ sequence }` and an
--- `onComplete` follow-up are bodies, not steps: `defineReaction` raises.
export type ReactionStepList = { SequenceStep | ReactionStepList }

--- Descriptor produced by `defineReaction`. The `name` field is merged
--- into the descriptor at the top level so the Rust deserializer can read
--- both the event name and the descriptor body from a single flat table.
export type NamedReactionDescriptor = {
  name: string,
  levels: {string}?,
  -- progress shape
  progress: { tag: string, at: number, fire: string }?,
  -- primitive shape
  primitive: string?,
  kind: GroupKind?,
  tag: string?,
  target: SubjectTokenTarget?,
  args: { [string]: any }?,
  onComplete: string?,
  -- sequence shape, as the manifest carries it: one flat list of member,
  -- group, subject-token, system and wait/fire control steps. Only
  -- `defineReaction` flattens nested lists.
  sequence: {SequenceStep}?,
}

export type CrossingParams = { rising: RuntimeRead }
export type TickParams = { dt: RuntimeRead }
--- The pawns that caused the current trigger edge. Legal only before any `wait`.
export type ActivatorsTarget = {
  damage: (self: ActivatorsTarget, amount: number, options: DamageOptions?) -> SubjectTokenCommand,
  grantHealth: (self: ActivatorsTarget, amount: number) -> SubjectTokenCommand,
  setLifeState: (self: ActivatorsTarget, name: string) -> SubjectTokenCommand,
  respawn: (self: ActivatorsTarget, options: RespawnOptions?) -> SubjectTokenCommand,
  grantResource: (self: ActivatorsTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  takeResource: (self: ActivatorsTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  grantLayer: (self: ActivatorsTarget, layer: DefenseLayer, amount: number?) -> SubjectTokenCommand,
  addSlot: (self: ActivatorsTarget, slot: StateRef<number>, delta: number) -> SubjectTokenCommand,
  transact: (self: ActivatorsTarget, transaction: Transaction) -> SubjectTokenCommand,
}
--- The player a player event fired for (`on.player`): a command target, and
--- the owner `byPlayer(on.player)` reads. Legal only before any `wait`.
export type PlayerTarget = {
  __playerTarget: true,
  damage: (self: PlayerTarget, amount: number, options: DamageOptions?) -> SubjectTokenCommand,
  grantHealth: (self: PlayerTarget, amount: number) -> SubjectTokenCommand,
  setLifeState: (self: PlayerTarget, name: string) -> SubjectTokenCommand,
  respawn: (self: PlayerTarget, options: RespawnOptions?) -> SubjectTokenCommand,
  grantResource: (self: PlayerTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  takeResource: (self: PlayerTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  grantLayer: (self: PlayerTarget, layer: DefenseLayer, amount: number?) -> SubjectTokenCommand,
  addSlot: (self: PlayerTarget, slot: StateRef<number>, delta: number) -> SubjectTokenCommand,
  transact: (self: PlayerTarget, transaction: Transaction) -> SubjectTokenCommand,
}
--- Dispatch values published by a player event: the player it fired for.
export type PlayerEventParams = { player: PlayerTarget }
--- The trigger volume that fired the current edge. Legal only before any `wait`.
export type TriggerTarget = {
  arm: (self: TriggerTarget) -> SubjectTokenCommand,
  disarm: (self: TriggerTarget) -> SubjectTokenCommand,
}
export type TeleporterTarget = {
  arm: (self: TeleporterTarget) -> SubjectTokenCommand,
  disarm: (self: TeleporterTarget) -> SubjectTokenCommand,
}
export type TeleportEventParams = { activators: ActivatorsTarget, teleporter: TeleporterTarget }
export type TeleportEventDescriptor = { teleporter: EntityId, event: "teleport", fire: {string} }
--- The level seam the event fired on (`on.seam`). Legal only before any `wait`.
export type SeamTarget = {
  arm: (self: SeamTarget) -> SubjectTokenCommand,
  disarm: (self: SeamTarget) -> SubjectTokenCommand,
}
--- Dispatch values published by a level seam's event: the seam it fired on, and
--- the players it fired for. `arrive` carries the arriving pawn. `waiting`,
--- `ready` and `cancelled` carry every player inside the seam, which is nobody
--- when a wait is given up because the seam emptied.
export type SeamEventParams = { activators: ActivatorsTarget, seam: SeamTarget }
export type SeamEventDescriptor = { seam: EntityId, event: "arrive" | "waiting" | "ready" | "cancelled", fire: {string} }
--- The item point whose item was taken (`on.itemSpawn`). Legal only before any
--- `wait`.
export type ItemSpawnTarget = {
  --- Put a fresh item on the point. Does nothing while its item is there.
  fire: (self: ItemSpawnTarget) -> SubjectTokenCommand,
}
--- Dispatch values published when an item point's item is taken: the taker, and
--- the point it was taken from.
export type ItemTakenParams = { activators: ActivatorsTarget, itemSpawn: ItemSpawnTarget }
export type ItemEventDescriptor = { itemSpawn: EntityId, event: "taken", fire: {string} }
export type TriggerEventParams = {
  activators: ActivatorsTarget,
  trigger: TriggerTarget,
  occupancy: RuntimeRead,
}
--- Opaque anchor for where the current named gameplay event happened. Legal
--- only as the `at` of `playSound` and `spawnParticles`.
export type EmitterTarget = { __emitterTarget: true }
--- Dispatch values published by a named gameplay event: weapon, reload,
--- impact, enemy, movement and mover events.
export type EmitterParams = { emitter: EmitterTarget }
export type Reaction<S> = NamedReactionDescriptor

export type NumberValue = number | NumberRef | RuntimeValue
export type BoolValue = boolean | BoolRef | RuntimeValue

export type NumberRef = {
  plus: (self: NumberRef, n: NumberValue) -> NumberRef,
  minus: (self: NumberRef, n: NumberValue) -> NumberRef,
  times: (self: NumberRef, n: NumberValue) -> NumberRef,
  dividedBy: (self: NumberRef, n: NumberValue) -> NumberRef,
  clamp: (self: NumberRef, lo: NumberValue, hi: NumberValue) -> NumberRef,
  lerp: (self: NumberRef, to: NumberValue, t: NumberValue) -> NumberRef,
  lt: (self: NumberRef, n: NumberValue) -> BoolRef,
  le: (self: NumberRef, n: NumberValue) -> BoolRef,
  gt: (self: NumberRef, n: NumberValue) -> BoolRef,
  ge: (self: NumberRef, n: NumberValue) -> BoolRef,
  eq: (self: NumberRef, n: NumberValue) -> BoolRef,
  ne: (self: NumberRef, n: NumberValue) -> BoolRef,
}

export type BoolRef = {
  --- `and`, `or`, and `not` are Luau keywords. Call this as
  --- `ref["and"](ref, other)`, not `ref:and(other)`.
  ["and"]: (self: BoolRef, other: BoolValue) -> BoolRef,
  ["or"]: (self: BoolRef, other: BoolValue) -> BoolRef,
  ["not"]: (self: BoolRef) -> BoolRef,
  select: (self: BoolRef, whenTrue: NumberValue, whenFalse: NumberValue) -> NumberRef,
}

--- Lift raw `runtime.*` output into the fluent impact-expression algebra.
--- The `number` and `bool` helpers select the expected result kind; Rust
--- validates the resulting IR when it binds the descriptor.
export type RuntimeExpressionRefs = {
  number: (value: RuntimeValue) -> NumberRef,
  bool: (value: RuntimeValue) -> BoolRef,
}

type ImpactEffectWire =
  { primitive: "despawn", target: "@impact.target", args: { afterMs: number? } }
  | { primitive: "playAnim", target: "@impact.target", args: { clip: string } }
  | { primitive: "present", target: "@impact.target", args: { template: string, value: any } }
  | { primitive: "setHealth", target: "@impact.target", args: { value: any, afterMs: number? } }
  | { primitive: "setLifeState", target: "@impact.target", args: { state: string, after_ms: number? } }
  | { primitive: "setState", target: "@impact.target", args: { name: string, value: any } }
  | { primitive: "grantHealth", target: "@impact.target", args: { amount: any } }
  | { primitive: "grantHealth", target: "@impact.source", args: { amount: any } }
  | { primitive: "grantResource" | "takeResource", target: "@impact.source", args: { resource: Resource, amount: any } }
  | { primitive: "grantLayer", target: "@impact.source", args: { layer: DefenseLayer, amount: any? } }
  | { primitive: "setLifeState", target: "@impact.source", args: { state: string } }
  | { primitive: "adjustSentiment", target: "@impact.target" | "@impact.source", args: { toward: "@impact.target" | "@impact.source", delta: any } }
  | { primitive: "slot.set", args: { slot: string, value: any } }
  | { primitive: "slot.set", target: "@impact.source", args: { slot: string, value: any } }
type ImpactEffectCapability = { __impactEffectCapability: true }
-- Constructors retain the only lowering capability. A hand-authored table is
-- not an Effect, and every value that type-checks lowers to one closed wire arm.
export type Effect = (ImpactEffectCapability) -> ImpactEffectWire
export type GatedEffect = { when: BoolRef?, ["do"]: {Effect} }
export type EffectOrGroup = Effect | GatedEffect
export type ImpactEventFilter = { tag: string?, levels: {string}? }
export type ImpactEventOverrideFilter = { tag: string, levels: {string}? }

export type TargetHandle = {
  healthBefore: NumberRef,
  healthAfter: NumberRef,
  maxHealth: NumberRef,
  despawn: (self: TargetHandle, opts: { afterMs: number? }?) -> Effect,
  --- Draw the mesh animation state `clip`. On a living enemy it is a short
  --- flinch: the enemy stands still and attacks nothing until the clip has
  --- played through or 600 ms have passed, whichever is sooner, then draws its
  --- own animation again. On a staggered enemy it does nothing. A dead one
  --- keeps it.
  playAnim: (self: TargetHandle, clip: string) -> Effect,
  --- Clamp to the health range. A positive stored result re-arms HP death
  --- detection; zero preserves its latch. A settled stateless NPC refuses revival.
  --- Health writes preserve named life states. Literals must be finite, and
  --- non-finite IR arithmetic resolves to zero.
  setHealth: (self: TargetHandle, value: NumberValue, opts: { afterMs: number? }?) -> Effect,
  --- Add health to the hit entity through the grant chokepoint pickups use, so
  --- a mend weapon heals what it hits: `impact.target:grantHealth(impact.raw)`.
  --- A target without health warns and skips; a settled stateless NPC refuses
  --- revival. Health grants leave named life states in place.
  grantHealth: (self: TargetHandle, amount: NumberValue) -> Effect,
  --- Whether the target NPC already occupies this state when the impact is evaluated.
  inLifeState: (self: TargetHandle, name: string) -> BoolRef,
  --- Enter an authored NPC life state. Omit `afterMs` for an immediate change; a present zero defers it.
  setLifeState: (self: TargetHandle, name: string, opts: { afterMs: number? }?) -> Effect,
  --- Adjust this faction's sentiment toward another impact recipient. Negative
  --- values degrade the relationship; positive values strengthen its bond.
  adjustSentimentToward: (self: TargetHandle, toward: TargetHandle | SourceHandle, delta: NumberValue) -> Effect,
  state: (self: TargetHandle, name: string) -> NumberRef,
  defense: (self: TargetHandle, layer: DefenseLayer) -> { current: NumberRef, capacity: NumberRef },
  setState: (self: TargetHandle, name: string, value: NumberValue) -> Effect,
}

export type SourceHandle = {
  __impactSourceBrand: true,
  --- Add health to the impact damager. A fire with no damager skips this
  --- effect. Every impact runs its policies whatever produced it. Script
  --- `applyDamage` evaluates on the host where it lands (in-tick right after
  --- its damage, otherwise at the next tick start or frame end) and has no
  --- damager, so a grant on it reaches no one. A status tick's damager is its
  --- applier, so a grant there reaches the applier.
  grantHealth: (self: SourceHandle, amount: NumberValue) -> Effect,
  --- Add an ammo-pool balance to the impact damager. A fire with no damager
  --- skips this effect. Script damage has no damager, so a grant on it reaches
  --- no one; a status tick's damager is its applier, so a grant there reaches
  --- the applier.
  grantResource: (self: SourceHandle, resource: Resource, amount: NumberValue) -> Effect,
  takeResource: (self: SourceHandle, resource: Resource, amount: NumberValue) -> Effect,
  grantLayer: (self: SourceHandle, layer: DefenseLayer, amount: NumberValue?) -> Effect,
  --- Whether the damager is a player pawn in life state `name` at this fire.
  --- False for a damager that is not a player. An unknown name skips the policy.
  inLifeState: (self: SourceHandle, name: string) -> BoolRef,
  --- Put the damager player pawn into life state `name` in-tick, as
  --- `setLifeState`: a change restarts its elapsed time, the current state is a
  --- no-op. A fire with no damager skips it; a damager lacking the state warns
  --- and skips.
  setLifeState: (self: SourceHandle, name: string) -> Effect,
  --- Adjust this faction's sentiment toward another impact recipient. Negative
  --- values degrade the relationship; positive values strengthen its bond.
  adjustSentimentToward: (self: SourceHandle, toward: TargetHandle | SourceHandle, delta: NumberValue) -> Effect,
}

--- One side of an assist pair expression, evaluated on the host for each
--- helper and target.
export type AssistSide = {
  __assistSideBrand: true,
  --- Whether this side's pawn is in life state `name`. An unknown name rejects
  --- the mod at load.
  inLifeState: (self: AssistSide, name: string) -> BoolRef,
}
--- The two sides an `assistable` `radius` or `holdMs` expression reads:
--- `store.slot:byPlayer(assist.helper)`, `assist.target:inLifeState(name)`.
export type Assist = { helper: AssistSide, target: AssistSide }

export type Impact = {
  target: TargetHandle,
  source: SourceHandle,
  amount: NumberRef,
}

export type ImpactEvent = {
  kind: "impact",
  isOverride: boolean,
  levels: {string}?,
  override: (self: ImpactEvent, filter: ImpactEventOverrideFilter, build: (Impact) -> {EffectOrGroup}) -> ImpactEvent,
}

--- Bundle returned from `setupLevel`. The engine deserializes
--- this shape in one pass at level load and drops the data-script VM
--- context after the return.
--- `entities` is absent: entity-type registrations belong in
--- `ModManifest.entities`, not here.
export type LevelManifest = {
  reactions: {NamedReactionDescriptor},
  events: {ImpactEvent}?,
  -- State-crossing watchers (HUD dynamics). `CrossingDescriptor` is declared
  -- in postretro.d.luau (the generated SDK-lib type block). See
  -- `onStateCrossing`.
  crossings: {CrossingDescriptor}?,
  -- Level trigger events, keyed by volume: build each with a trigger member's `on`.
  triggerEvents: {VolumeTriggerEventDescriptor}?,
  teleportEvents: {TeleportEventDescriptor}?,
  -- Level seam events, keyed by seam: build each with a seam member's `on`.
  seamEvents: {SeamEventDescriptor}?,
  -- Item point events, keyed by point: build each with an item point member's
  -- `on`.
  itemEvents: {ItemEventDescriptor}?,
  triggerPools: {TriggerPoolDescriptor}?,
  -- Per-player events, built with `players():on`. A level's entries belong to
  -- that level; an entry carrying `levels` is skipped with a warning (its
  -- siblings install).
  playerEvents: {PlayerEventDescriptor}?,
  -- NPC state-entry events for this level, built with `npcs():on`.
  npcEvents: {NpcEventDescriptor}?,
  -- Per-level UI trees (name + `AnchoredTree` + optional `alwaysOn` / `hideBelow`). Optional; same shape
  -- as `ModManifest.uiTrees` but level-scoped (cleared on unload). Malformed
  -- entries are logged and skipped.
  uiTrees: {ModUiTree}?,
}

--- One slot inside a `defineStore` schema. Every slot needs `default`.
--- `type = "number"` accepts a finite numeric default plus optional inclusive
--- `range = {min, max}`; `"boolean"` and `"string"` require matching defaults;
--- `"enum"` requires non-empty `values` and a default in that list; `"array"` is
--- a finite-number array. `persist = true` saves a global slot in
--- the world file and a per-owner slot in the character; `persist = "run"`
--- saves a global slot in the current run and is refused on a per-owner slot.
--- On connected clients, `perOwner = true, persist = true` saves the local
--- owner's value every ~60 seconds and on clean exit; it travels via that
--- player's join seed. `readonly` blocks script writes. A mod-owned persisted
--- writable or replicated slot requires a minted `<mod-root>/identity.json`
--- entry; run
--- `postretro mint-identity <mod>`. Keep its durable key when
--- renaming the store or slot.
--- `perOwner = true` creates a separate host-side value for each player seat.
--- It permits omitted `network` (host-local) or `"ownerPrivate"`; `"shared"`
--- is reserved for global slots.
export type StoreSlotSchema = (
  { type: "number", readonly: boolean?, network: "shared"?, perOwner: false?, persist: (boolean | "run")?, accumulate: nil? }
  | { type: "number", readonly: boolean?, network: "ownerPrivate"?, perOwner: true, persist: boolean?, accumulate: nil? }
  | { type: "number", readonly: false?, network: "shared"?, perOwner: false?, persist: (boolean | "run")?, accumulate: (TickParams) -> RuntimeValue }
  | { type: "boolean" | "string" | "enum" | "array", readonly: boolean?, network: "shared"?, perOwner: false?, persist: (boolean | "run")?, accumulate: nil? }
  | { type: "boolean" | "string" | "enum" | "array", readonly: boolean?, network: "ownerPrivate"?, perOwner: true, persist: boolean?, accumulate: nil? }
) & { [string]: any }
export type StoreDeclaration = {
  namespace: string,
  schema: { [string]: StoreSlotSchema },
}
export type StateRefKind = "number" | "boolean" | "string" | "enum" | "array"
export type ComputedRef<T> = { slot: string, kind: StateRefKind, __stateRefValueBrand: T? }
export type Ref<T> = ComputedRef<T> & { __writableStateRefBrand: T }
export type OwnerToken = "@impact.source" | "@player" | "@assist.helper" | "@assist.target"
export type OwnerAddressedComputedRef<T> = ComputedRef<T> & { owner: OwnerToken }
export type OwnerAddressedRef<T> = Ref<T> & { owner: OwnerToken }
--- Who `byPlayer` addresses: the impact damager (`impact.source`), a player
--- event's player (`on.player`), or a side of an assist pair expression
--- (`assist.helper`, `assist.target`).
export type PlayerOwner = SourceHandle | PlayerTarget | AssistSide
type StoreComputedRef<T> = ComputedRef<T> & {
  byPlayer: (self: StoreComputedRef<T>, owner: PlayerOwner) -> OwnerAddressedComputedRef<T>,
}
type StoreRef<T> = Ref<T> & {
  byPlayer: (self: StoreRef<T>, owner: PlayerOwner) -> OwnerAddressedRef<T>,
}
export type StateRef<T> = StoreComputedRef<T> | StoreRef<T>
export type StoreDefinition = {
  [string]: StateRef<any>,
}

local DataScriptSdk = {}
local defenseLayerDeclarations = setmetatable({}, { __mode = "k" })
local resourceDeclarations = setmetatable({}, { __mode = "k" })
local damageTypeDeclarations = setmetatable({}, { __mode = "k" })
local statusDeclarations = setmetatable({}, { __mode = "k" })
local storeDeclarations = setmetatable({}, { __mode = "k" })
-- Part chunks (`data_script/*.luau`) evaluate before this module and publish
-- through the temporary `__postretroDataScriptParts` bridge; the host clears it
-- once this module returns. `defineStore` traces accumulators with the same
-- shared dispatch params as `defineReaction`.
local dataScriptParts = __postretroDataScriptParts
local DISPATCH_PARAMS = dataScriptParts.reactions.DISPATCH_PARAMS

local expressionRefs = __postretroExpressionRefs
local numberNode = expressionRefs.numberNode
local boolNode = expressionRefs.boolNode
local numberRef = expressionRefs.numberRef
local boolRef = expressionRefs.boolRef
local loweredValue = expressionRefs.loweredValue

local BINDING_NAME_SUGAR_DIAGNOSTIC = dataScriptParts.impactEvents.BINDING_NAME_SUGAR_DIAGNOSTIC

local lowerLoadoutReferences = dataScriptParts.entityReferences.lowerLoadoutReferences
local lowerMountReferences = dataScriptParts.entityReferences.lowerMountReferences
local lowerAssistableReferences = dataScriptParts.entityReferences.lowerAssistableReferences
local lowerDefenseLayerReferences = dataScriptParts.entityReferences.lowerDefenseLayerReferences
local lowerWeaponSpeedReferences = dataScriptParts.entityReferences.lowerWeaponSpeedReferences
local lowerInventoryReferences = dataScriptParts.entityReferences.lowerInventoryReferences
local lowerTouchableReferences = dataScriptParts.entityReferences.lowerTouchableReferences


--- Identity builder for an entity type. Validates each behavior `action.wield`
--- and each `quickMelee` and leaves the handle for the engine to lower;
--- lowers loadout weapons and mount `item` weapons or gear to canonical names;
--- lowers fluent refs in life states, health, `weaponSpeed` and
--- `inventory.slots` to IR.
function DataScriptSdk.defineEntity<T>(descriptor: T & EntityTypeDescriptor): T
  dataScriptParts.entityReferences.validateWieldReferences(descriptor)
  dataScriptParts.entityReferences.validateQuickMeleeReferences(descriptor)
  lowerLoadoutReferences(descriptor)
  lowerMountReferences(descriptor)
  lowerAssistableReferences(descriptor)
  lowerDefenseLayerReferences(descriptor)
  lowerWeaponSpeedReferences(descriptor)
  lowerInventoryReferences(descriptor)
  lowerTouchableReferences(descriptor)
  return descriptor
end

--- Identity builder for the mod manifest consumed from the chunk return.
--- `config.name`, `config.id`, and `config.version` are required. The id gates
--- multiplayer admission; the version is display-only and never compared. The
--- first committed id and version remain active across staged reloads. Optional
--- arrays include `entities`, `factions`, `sentiment`, `friendlyFire`, `fluids`, `ghostStyles`, `particles`, `surfaces`, `maps`, `uiTrees`, `presentationTemplates`,
--- `reactions`, `events`, `crossings`, `triggerEvents`, `triggerPools`,
--- `playerEvents`, `npcEvents`, and `stores`; `presentationOverlays` accepts one descriptor or an array of them, at most one per source kind. Pure: no engine side
--- effects until the manifest is returned and validated. `factionSentimentDecay`
--- is an optional non-negative global return-to-baseline rate; it defaults to
--- zero (hold), and an individual sentiment row may override it with `decay`.
--- `friendlyFireDefaults` holds the `sameFaction` and `crossFaction` rows a
--- pair without its own `friendlyFire` row takes.
function DataScriptSdk.defineMod<T>(config: T & { stores: any?, defenseLayers: any?, resources: any?, damageTypes: any?, statuses: any?, attackTokens: any?, transactions: any? }): T
  if
    config.stores == nil
    and config.defenseLayers == nil
    and config.resources == nil
    and config.damageTypes == nil
    and config.statuses == nil
    and config.attackTokens == nil
    and config.transactions == nil
  then
    return config
  end

  local manifest = table.clone(config)
  -- A handle crosses as `{ kind, name }`; each list carries its whole
  -- declaration. A bare string or a handle of the other kind passes through,
  -- and the engine rejects it naming the list entry.
  local function resolve(list: any, declarations: any): any
    if list == nil then
      return nil
    end
    local resolved = {}
    for key, entry in pairs(list) do
      local declaration = if type(entry) == "table" then declarations[entry] else nil
      resolved[key] = if declaration ~= nil then declaration else entry
    end
    return resolved
  end
  manifest.stores = resolve(config.stores, storeDeclarations)
  manifest.defenseLayers = resolve(config.defenseLayers, defenseLayerDeclarations)
  manifest.resources = resolve(config.resources, resourceDeclarations)
  manifest.damageTypes = resolve(config.damageTypes, damageTypeDeclarations)
  manifest.statuses = resolve(config.statuses, statusDeclarations)
  if config.attackTokens ~= nil then
    local resolved = {}
    for key, entry in pairs(config.attackTokens) do
      resolved[key] = dataScriptParts.attackBudget.attackTokenDeclarationOf(entry)
    end
    manifest.attackTokens = resolved
  end
  if config.transactions ~= nil then
    local resolved = {}
    for key, entry in pairs(config.transactions) do
      resolved[key] = dataScriptParts.transactions.transactionDeclarationOf(entry)
    end
    manifest.transactions = resolved
  end
  return manifest
end

--- Configure one engine command for `input.commands` in the returned mod
--- manifest: its default bindings on each device class, and its label,
--- category, order and visibility in the controls panel. The command already
--- exists; this sets how the mod presents it. Pure: returns one entry and
--- registers nothing, so a result that is never listed configures nothing.
--- List order is manifest order: of two conflicting entries the later is
--- unbound, and equal `order` values list in list order. A command listed
--- again replaces its earlier entry in that entry's place, so its conflicts
--- and `order` ties rank from there.
function DataScriptSdk.configureCommand(
  command: CommandId,
  settings: ModInputCommandSettings?
): ModInputCommand
  local entry = {}
  -- Settings that are not a table configure nothing, rather than failing the
  -- start script; in TypeScript a spread primitive leaves only keys the
  -- manifest ignores. Only named fields
  -- carry over: a positional item would make the entry a mixed table, which
  -- the manifest drain refuses.
  if type(settings) == "table" then
    for key, value in settings do
      if type(key) == "string" then
        entry[key] = value
      end
    end
  end
  -- The first argument names the command, whatever `settings` carries.
  entry.command = command
  return entry :: any
end

--- Identity builder for a fluid declaration in `fluids` on the returned mod
--- manifest. A map's `fluid_volume` names it through its `fluid` key;
--- declaration order assigns its index. `viscosity` is drag while swimming
--- (1/s, >= 0); `viewTint` is rgb plus strength, `muffle` and
--- `surfaceOpacity` each in [0, 1]; `enterSound` and `exitSound` are optional
--- sound keys. Optional presentation: `surfaceReflectivity` (0..50, default
--- 1: 0 none, 1 water, 50 a mirror) scales how strongly the surface reflects
--- the room around it; `fogDistance` (metres seen into the
--- fluid from outside, > 0) and `fogColor` (rgb in `viewTint`'s space;
--- omitted, `viewTint`'s rgb) add murk; `wavePeriod` (seconds, >= 6) turns on
--- a slow surface wave whose `waveAmplitude` (texels, 0..16, default 8) and
--- `waveLength` (texels: a number or positional `{ min, max }`, e.g.
--- `{ 48, 80 }`; at most 128, min >= 8 x amplitude) shape it. A field out of range, or a repeated name, is rejected
--- with a warning naming the field, and the first declaration stands.
--- `status`, a status handle, is the exception: one naming a status
--- `defineMod` does not register fails the load. Pure.
function DataScriptSdk.defineFluid(desc: FluidDescriptor): FluidDescriptor
  return desc
end

--- Identity builder for a ghost style in `ghostStyles` on the returned mod
--- manifest. A map's `ghost_link` names it through its `ghost_style` key.
--- `name` is required; every other field is optional and an omitted one takes
--- the floor style's value: `tint` (rgb, default `{ 1, 1, 1 }`), `opacity`
--- (default 0.5) and `saturation` (default 0, greyscale), each in [0, 1];
--- `audio` (default false) plays members' sounds through the Ghost bus, and
--- `impactAudio` (default false) adds their impact sounds, only when `audio`
--- is true. A malformed field drops the whole style with a warning naming it,
--- a repeated name is dropped and the first declaration stands, and a link
--- naming no declared style uses the floor style. Pure.
function DataScriptSdk.defineGhostStyle(desc: GhostStyleDescriptor): GhostStyleDescriptor
  return desc
end

--- Identity builder for a mod map catalog. `entries` are `ModMapEntry` tables
--- with required `id`, `path`, and `name`; optional `tags` default to empty and
--- drive filtering plus `levels` selectors. Pure: no engine side effects.
function DataScriptSdk.defineMapCatalog(entries: {ModMapEntry}): {ModMapEntry}
  return entries
end

--- Pure identity builder for reusable first-person weapon placement data. The
--- returned descriptor may be shared by weapon `placement` fields and
--- `defineMod({ defaultWeaponPlacement = ... })`; no engine registration occurs.
function DataScriptSdk.defineWeaponPlacement(desc: WeaponPlacementDescriptor): WeaponPlacementDescriptor
  return desc
end

--- Pure identity builder for a reusable first-person motion profile. The
--- returned descriptor may be shared by weapon `viewmodelMotion` fields and
--- `defineMod({ defaultViewmodelMotion = ... })`; no engine registration occurs.
function DataScriptSdk.defineViewmodelMotion(desc: ViewmodelMotionDescriptor): ViewmodelMotionDescriptor
  return desc
end

local MAGIC_SCHEMA_KEYS = {
  __proto__ = true,
  constructor = true,
  prototype = true,
}

local function schemaPath(parent: string, key: any): string
  if type(key) == "string" then
    if string.match(key, "^[%a_][%w_]*$") ~= nil then
      return parent .. "." .. key
    end
    return parent .. "[" .. string.format("%q", key) .. "]"
  end
  return parent .. "[" .. tostring(key) .. "]"
end

local function rejectMagicSchemaKey(key: any, path: string)
  if type(key) == "string" and MAGIC_SCHEMA_KEYS[key] then
    error("defineStore schema key " .. schemaPath(path, key) .. " is reserved", 3)
  end
end

local function cloneAndFreeze(value: any, seenOrNil: any?, visitingOrNil: any?, pathOrNil: string?): any
  if type(value) ~= "table" then
    return value
  end
  local seen = seenOrNil or {}
  local visiting = visitingOrNil or {}
  local path = pathOrNil or "schema"
  if visiting[value] then
    error("defineStore schema contains a cycle at " .. path, 2)
  end
  local cached = seen[value]
  if cached ~= nil then
    return cached
  end
  visiting[value] = true
  local clone = {}
  seen[value] = clone
  for key, child in pairs(value) do
    rejectMagicSchemaKey(key, path)
    clone[key] = cloneAndFreeze(child, seen, visiting, schemaPath(path, key))
  end
  visiting[value] = nil
  return table.freeze(clone)
end

-- Owner tokens `byPlayer` accepts, by the `__wire` spelling each owner handle
-- carries. The drift guard in postretro-sim holds this list to the engine's
-- `BY_PLAYER_OWNER_TOKENS`.
local BY_PLAYER_OWNER_TOKENS = table.freeze({ ["@player"] = true, ["@impact.source"] = true, ["@assist.helper"] = true, ["@assist.target"] = true })

local function storeRef(slot: string, kind: StateRefKind, perOwner: boolean): StateRef<any>
  local ref = { slot = slot, kind = kind }
  local methods: any = {
    byPlayer = function(_self: any, owner: PlayerOwner): OwnerAddressedRef<any>
      if not perOwner then
        error("state slot `" .. slot .. "` is global and cannot be addressed with byPlayer", 2)
      end
      -- `pcall`: an opaque SDK target raises on any field it does not serve.
      local wire = nil
      if type(owner) == "table" then
        local ok, value = pcall(function()
          return (owner :: any).__wire
        end)
        wire = if ok then value else nil
      end
      local token = if type(wire) == "string" and BY_PLAYER_OWNER_TOKENS[wire] then wire else "@invalid"
      return table.freeze({
        slot = slot,
        kind = kind,
        owner = token,
      }) :: any
    end,
  }
  if kind == "number" then
    methods.amount = function(_self: any, amount: any)
      return { kind = "slot", slot = slot, amount = loweredValue(amount) }
    end
  end
  return table.freeze(setmetatable(ref, { __index = methods })) :: any
end

--- Pure state-store builder. `namespace` prefixes every returned state ref as
--- `namespace.slotName`; neither it nor a slot name may contain `:`. Luau
--- requires the explicit-namespace form.
--- Pass the returned handle through `defineMod({ stores = { store } })` to
--- resolve its declaration; unreturned handles disappear with the setup VM.
function DataScriptSdk.defineStore(...: any): StoreDefinition
  if select("#", ...) == 1 then
    error(BINDING_NAME_SUGAR_DIAGNOSTIC, 2)
  end
  local namespace, schema = ...
  if string.find(namespace, ":", 1, true) ~= nil then
    error("defineStore `namespace` must not contain `:`", 2)
  end
  local tracedSchema = {}
  for slotName, input in pairs(schema) do
    if string.find(slotName, ":", 1, true) ~= nil then
      error("defineStore slot name " .. string.format("%q", slotName) .. " must not contain `:`", 2)
    end
    if type(input) == "table" and type((input :: any).accumulate) == "function" then
      local tracedInput = {}
      for key, value in pairs(input :: any) do
        tracedInput[key] = value
      end
      tracedInput.accumulate = (input :: any).accumulate(DISPATCH_PARAMS)
      tracedSchema[slotName] = tracedInput
    else
      tracedSchema[slotName] = input
    end
  end
  local frozenSchema = cloneAndFreeze(tracedSchema)
  local store: { [string]: StateRef<any> } = {}
  for slotName in pairs(frozenSchema) do
    store[slotName] = storeRef(
      namespace .. "." .. slotName,
      (frozenSchema[slotName] :: any).type,
      (frozenSchema[slotName] :: any).perOwner == true
    )
  end
  local handle = table.freeze(store)
  storeDeclarations[handle] = table.freeze({
    namespace = namespace,
    schema = frozenSchema,
  })
  return handle
end

--- Write `value` to the writable state reference at the game-logic stage.
--- Pure: returns the existing `setState` system reaction (a body on its own or
--- a step in a sequence or array body), no engine side effect. Literal values
--- use the normal runtime readonly gate, coercion, and range path. A fluent
--- value (`read(...)` and its operators, including `byPlayer(on.player)` reads
--- in a player-event reaction) or a raw `RuntimeValue` binds once at level
--- install. Known Number and Boolean slots, including readonly slots, project
--- as inputs. The write target must be writable; unknown or nonprojectable
--- inputs and readonly targets reject the IR before it can fire.
function DataScriptSdk.updateState(ref: any, value: any): SystemReactionStep
  if type(ref) == "table" and ref.owner ~= nil then
    error("updateState: a byPlayer ref cannot be written; write a per-owner slot with on.player.addSlot")
  end
  if type(ref) ~= "table" or type(ref.slot) ~= "string" or #ref.slot == 0 then
    error("updateState: expected a state reference with a nonempty `slot`")
  end
  return {
    primitive = "setState",
    args = { slot = ref.slot, value = loweredValue(value) },
  }
end

--- Declare a defense layer kind: a shield, armor or any pool that drains
--- before health. Luau passes the name explicitly. Register it with
--- `defineMod({ defenseLayers = { layer } })`, then attach it to descriptors in
--- `components.health.layers`. `current` and `capacity` read the local
--- player's layer. `options` is reserved and must be empty.
function DataScriptSdk.defineDefenseLayer(...: any): DefenseLayer
  local name, options = ...
  if type(name) ~= "string" then
    error(BINDING_NAME_SUGAR_DIAGNOSTIC, 2)
  end
  local handle: any
  local accessors = {
    current = storeRef("player.defense." .. name, "number", true),
    capacity = storeRef("player.defense." .. name .. ".capacity", "number", true),
    amount = function(_self: any, amount: any)
      return {
        kind = "layer",
        layer = handle,
        amount = loweredValue(amount),
      }
    end,
  }
  handle = table.freeze(setmetatable({ kind = "defenseLayer", name = name }, { __index = accessors }))
  defenseLayerDeclarations[handle] = table.freeze({ kind = "defenseLayer", name = name, options = options or {} })
  return handle :: any
end

--- Declare a carried resource (`max` default 250, optional `refill`). Luau
--- passes the name explicitly. Register it with
--- `defineMod({ resources = { resource } })`.
function DataScriptSdk.defineResource(...: any): Resource
  local name, options = ...
  if type(name) ~= "string" then
    error(BINDING_NAME_SUGAR_DIAGNOSTIC, 2)
  end
  if options ~= nil and type(options) ~= "table" then
    error('defineResource("' .. name .. '"): options must be a table, such as { max = 50 }', 2)
  end
  local handle: any
  local accessors = {
    current = storeRef("player.resource." .. name, "number", true),
    max = storeRef("player.resource." .. name .. ".max", "number", true),
    amount = function(_self: any, amount: any)
      return {
        kind = "resource",
        resource = handle,
        amount = loweredValue(amount),
      }
    end,
  }
  handle = table.freeze(setmetatable({ kind = "resource", name = name }, { __index = accessors }))
  local declaration = if options ~= nil then table.clone(options) else {}
  declaration.kind = "resource"
  declaration.name = name
  if declaration.max ~= nil then
    declaration.max = loweredValue(declaration.max)
  end
  if type(declaration.refill) == "table" then
    local refill = table.clone(declaration.refill)
    if refill.perSecond ~= nil then
      refill.perSecond = loweredValue(refill.perSecond)
    end
    if refill.delayMs ~= nil then
      refill.delayMs = loweredValue(refill.delayMs)
    end
    declaration.refill = refill
  end
  resourceDeclarations[handle] = table.freeze(declaration)
  return handle :: any
end

--- Declare a damage type by its matrix: how much one raw point takes from
--- each pool kind, keyed by layer name or `health`. Each value is a
--- multiplier in [0, 64] or, on a layer only, `"bypass"`; a missing pool is
--- ×1. Luau passes the name explicitly. Register it with
--- `defineMod({ damageTypes = { type } })`. `options` is reserved and must be
--- empty.
function DataScriptSdk.defineDamageType(...: any): DamageType
  local name, matrix, options = ...
  if type(name) ~= "string" then
    error(BINDING_NAME_SUGAR_DIAGNOSTIC, 2)
  end
  local handle = table.freeze({ kind = "damageType", name = name })
  damageTypeDeclarations[handle] =
    table.freeze({ kind = "damageType", name = name, matrix = table.clone(matrix or {}), options = options or {} })
  return handle :: any
end

--- Declare a status kind: damage over time, or with `damage = 0` a marker
--- other policies read. Luau passes the name explicitly. Register it with
--- `defineMod({ statuses = { status } })`, then apply it from impact
--- policies (`impact.target:applyStatus`), reactions
--- (`players():applyStatus`) or a fluid's `status`. `active` reads whether
--- the local player carries it.
--- `maxStacks` is a whole number in [1, 64], default 1.
function DataScriptSdk.defineStatus(...: any): Status
  local name, options = ...
  if type(name) ~= "string" then
    error(BINDING_NAME_SUGAR_DIAGNOSTIC, 2)
  end
  local accessors = {
    -- A local-only read: no `byPlayer`, as `player.lifeState` has none.
    active = table.freeze({ slot = "player.status." .. name, kind = "boolean" }),
  }
  local handle = table.freeze(setmetatable({ kind = "status", name = name }, { __index = accessors }))
  local declaration = table.clone(options or {})
  declaration.kind = "status"
  declaration.name = name
  statusDeclarations[handle] = table.freeze(declaration)
  return handle :: any
end

-- Merge the part chunks' public builders. Field names are disjoint from the
-- builders declared above; `data_script_export_inventory_matches_returned_sdk_fields`
-- pins the merged set.
for _, part in ipairs({
  dataScriptParts.impactEvents,
  dataScriptParts.attackBudget,
  dataScriptParts.transactions,
  dataScriptParts.fists,
  dataScriptParts.attacks,
  dataScriptParts.particles,
  dataScriptParts.equipment,
  dataScriptParts.playerRequests,
  dataScriptParts.playerEvents,
  dataScriptParts.npcEvents,
  dataScriptParts.commands,
  dataScriptParts.reactions,
  dataScriptParts.triggerEvents,
}) do
  for name, builder in pairs(part.builders) do
    DataScriptSdk[name] = builder
  end
end

return DataScriptSdk
