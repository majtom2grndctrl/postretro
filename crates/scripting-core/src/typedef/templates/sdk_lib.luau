
-- ---------------------------------------------------------------------------
-- SDK library — embedded into every Luau context via `include_str!` and
-- evaluated during state construction. `map_entities.luau` supplies
-- `getMapEntities`, `gravity.luau` supplies `getGravity` / `setGravity`, and
-- `util/keyframes.luau` supplies `timeline` and `sequence`.
-- Animation curve construction lives on entity handles
-- (`LightEntityHandle`, `FogVolumeHandle`) as capability methods, not as
-- bare globals.

--- Capability for entities with a scalar animation channel. `Channel` is
--- type-level documentation only; the handle's implementation knows which
--- channel to drive. Composed by `LightEntityHandle` (brightness) and
--- `FogVolumeHandle` (density) and `EmissiveVolumeHandle` (brightness in
--- [0, 1]).
export type AnimatableScalar<Channel> = {
  pulse: (self: any, opts: { min: number, max: number, periodMs: number }) -> {SequenceStep},
  fade: (self: any, opts: { from: number, to: number, periodMs: number }) -> {SequenceStep},
  flicker: (self: any, opts: { min: number, max: number, rate: number }) -> {SequenceStep},
}

--- Capability for entities with a vec3 animation channel.
export type AnimatableVec3<Channel> = {
  cycle: (self: any, opts: { values: {Vec3}, periodMs: number }) -> {SequenceStep},
}

--- Light member returned by `getMapEntities("light")`.
--- Composes the brightness scalar capability with vec3 channels declared
--- directly (Luau lacks TS-style multiple-interface extension; secondary
--- channels are inlined).
export type LightEntityHandle = {
  id: EntityId,
  position: Vec3,
  isDynamic: boolean,
  tags: {string},
  component: LightComponent,

  pulse: (self: LightEntityHandle, opts: { min: number, max: number, periodMs: number }) -> {SetLightAnimationStep},
  fade: (self: LightEntityHandle, opts: { from: number, to: number, periodMs: number }) -> {SetLightAnimationStep},
  flicker: (self: LightEntityHandle, opts: { min: number, max: number, rate: number }) -> {SetLightAnimationStep},
  colorShift: (self: LightEntityHandle, opts: { values: {Vec3}, periodMs: number }) -> {SetLightAnimationStep},
  --- Sweep the `direction` channel through unit vectors over `periodMs`. Refused with InvalidArgument on an area light (`lightType` `"Area"`), which has no direction.
  sweep: (self: LightEntityHandle, opts: { values: {Vec3}, periodMs: number }) -> {SetLightAnimationStep},
}

--- Emissive member returned by `getMapEntities("emissive")`.
--- Composes the brightness scalar capability: `pulse`, `fade` and `flicker`
--- take brightness in [0, 1] across the volume's authored
--- `emissive_min`..`emissive_max`, unlike lights and fog, whose methods take
--- absolute values. Out-of-range values clamp.
export type EmissiveVolumeHandle = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  component: EmissiveVolumeComponent,

  pulse: (self: EmissiveVolumeHandle, opts: { min: number, max: number, periodMs: number }) -> {SetEmissiveAnimationStep},
  fade: (self: EmissiveVolumeHandle, opts: { from: number, to: number, periodMs: number }) -> {SetEmissiveAnimationStep},
  flicker: (self: EmissiveVolumeHandle, opts: { min: number, max: number, rate: number }) -> {SetEmissiveAnimationStep},
}

--- Fog member returned by `getMapEntities("fog")`.
--- Composes the density scalar capability with secondary saturation
--- methods declared directly.
export type FogVolumeHandle = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  component: FogVolumeComponent,

  pulse: (self: FogVolumeHandle, opts: { min: number, max: number, periodMs: number }) -> {SetFogAnimationStep},
  fade: (self: FogVolumeHandle, opts: { from: number, to: number, periodMs: number }) -> {SetFogAnimationStep},
  flicker: (self: FogVolumeHandle, opts: { min: number, max: number, rate: number }) -> {SetFogAnimationStep},
  pulseSaturation: (self: FogVolumeHandle, opts: { min: number, max: number, periodMs: number }) -> {SetFogAnimationStep},
  fadeSaturation: (self: FogVolumeHandle, opts: { from: number, to: number, periodMs: number }) -> {SetFogAnimationStep},
}

--- Mover member returned by `getMapEntities("mover")`.
--- Raw mover phase is engine-managed; methods return closed command steps.
export type MoverEntityHandle = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  start: (self: MoverEntityHandle) -> {MoverStartStep},
  stop: (self: MoverEntityHandle) -> {MoverStopStep},
  reverse: (self: MoverEntityHandle) -> {MoverReverseStep},
  goToPathNode: (self: MoverEntityHandle, node: string) -> {MoverGoToPathNodeStep},
  --- Sets degrees per second. A nonzero rate requires a nonzero `spin_axis`
  --- on the mover's authored map entity.
  setSpinRate: (self: MoverEntityHandle, rate: number) -> {MoverSetSpinRateStep},
  --- Sets the host-authoritative response when the mover contacts an entity.
  --- Under every policy but `"crush"`, a player the mover would press into
  --- geometry or another mover holds it until the player is clear; `"reverse"`
  --- backs off instead when its way back is clear.
  setBlockPolicy: (self: MoverEntityHandle, policy: "displace" | "reverse" | "stop" | "crush") -> {MoverSetBlockPolicyStep},
}

--- Trigger member returned by `getMapEntities("trigger")`.
--- Arming state remains engine-owned; methods return closed command steps.
--- Switch entities also emit a trigger volume and are indistinguishable from
--- authored trigger volumes here; separate them with a tag convention.
export type TriggerVolumeHandle = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  arm: (self: TriggerVolumeHandle) -> {ArmTriggerStep},
  disarm: (self: TriggerVolumeHandle) -> {DisarmTriggerStep},
  --- Fire `fire` on this volume's `event` edge, and on no sibling volume
  --- sharing its tag. Return the entry from `setupLevel`'s `triggerEvents`.
  on: (self: TriggerVolumeHandle, event: "enter" | "exit", fire: {Reaction<any> | string}) -> VolumeTriggerEventDescriptor,
}

--- Snapshot of a map-placed teleporter: id, position and tags.
export type TeleporterEntity = { id: EntityId, position: Vec3, tags: {string} }
--- Teleporter member returned by `getMapEntities("teleporter")`. Arming state
--- is host-authoritative and replicated; methods return closed command steps.
export type TeleporterHandle = {
  id: EntityId, position: Vec3, tags: {string},
  --- Arm the teleporter. Applies on the host at the start of its next
  --- movement tick.
  arm: (self: TeleporterHandle) -> {ArmTeleporterStep},
  --- Disarm the teleporter. Applies on the host at the start of its next
  --- movement tick.
  disarm: (self: TeleporterHandle) -> {DisarmTeleporterStep},
  --- Fire `fire` once per pawn per authoritative teleport through this
  --- teleporter, and for no sibling sharing its tag. Return the entry from
  --- `setupLevel`'s `teleportEvents`.
  on: (self: TeleporterHandle, event: "teleport", fire: {Reaction<any> | string}) -> TeleportEventDescriptor,
}
--- A teleporter member binding: the reactions named by `fire` run on the
--- teleporter's `teleport` event.
export type TeleportEventDescriptor = { teleporter: EntityId, event: "teleport", fire: {string} }
--- What a teleporter member's `on("teleport", ...)` accepts: a sourceless or
--- teleport-scoped reaction, or a reaction's name.
export type TeleportEventReaction = Reaction<{}> | Reaction<TeleportEventParams> | string

--- Snapshot of a map-placed level seam: id, position and tags.
export type SeamEntity = { id: EntityId, position: Vec3, tags: {string} }
--- Level seam member returned by `getMapEntities("seam")`. Arming state is
--- host-only and never replicated; methods return closed command steps.
export type SeamHandle = {
  id: EntityId, position: Vec3, tags: {string},
  --- Arm the seam. Applies on the host at the start of its next tick; pawns
  --- latched in it stay latched.
  arm: (self: SeamHandle) -> {ArmSeamStep},
  --- Disarm the seam. Applies on the host at the start of its next tick.
  disarm: (self: SeamHandle) -> {DisarmSeamStep},
  --- Fire `fire` on one of this seam's events, host-only, and for no sibling
  --- sharing its tag. Return the entry from `setupLevel`'s `seamEvents`.
  ---
  --- - `"arrive"`: once per pawn arriving by this seam, inside the first fixed
  ---   tick after its spawn. After a crossing with no loading screen it comes
  ---   after this level's `levelLoad`.
  --- - `"waiting"`: a player is in this `seamless` seam and the next level
  ---   cannot be shown yet.
  --- - `"ready"`: that wait is over, and the players cross on the next frame.
  ---   Only what a reaction does at once is seen here.
  --- - `"cancelled"`: that wait was given up and this level plays on.
  ---
  --- A crossing that never waits fires neither `"waiting"` nor `"ready"`. One
  --- that falls back to a loading screen, and a level change or a suspend that
  --- ends a wait, fire no `"cancelled"`.
  on: (self: SeamHandle, event: "arrive" | "waiting" | "ready" | "cancelled", fire: {Reaction<any> | string}) -> SeamEventDescriptor,
}
--- A seam member binding: the reactions named by `fire` run on the seam's
--- event.
export type SeamEventDescriptor = { seam: EntityId, event: "arrive" | "waiting" | "ready" | "cancelled", fire: {string} }
--- What a seam member's `on` accepts: a sourceless or
--- seam-scoped reaction, or a reaction's name.
export type SeamEventReaction = Reaction<{}> | Reaction<SeamEventParams> | string

--- Snapshot of a map-placed item point: id, position and tags.
export type ItemSpawnEntity = { id: EntityId, position: Vec3, tags: {string} }
--- Item point member returned by `getMapEntities("itemSpawn")`: an
--- `item_spawn`, or an item placed by its own classname. Host-only.
export type ItemSpawnHandle = {
  id: EntityId, position: Vec3, tags: {string},
  --- Put a fresh item on this point, and on no sibling sharing its tag. Does
  --- nothing while its item is there. During a `respawn_ms` wait it fills the
  --- point at once. On a per-player point it returns the item to everyone who
  --- took it.
  fire: (self: ItemSpawnHandle) -> {FireItemSpawnStep},
  --- Fire `fire` once each time this point's item is taken, after the item
  --- gave. A refused item fires nothing. Return the entry from `setupLevel`'s
  --- `itemEvents`.
  on: (self: ItemSpawnHandle, event: "taken", fire: {Reaction<any> | string}) -> ItemEventDescriptor,
}
--- An item point member binding: the reactions named by `fire` run when the
--- point's item is taken.
export type ItemEventDescriptor = { itemSpawn: EntityId, event: "taken", fire: {string} }
--- What an item point member's `on` accepts: a sourceless or item-scoped
--- reaction, or a reaction's name.
export type ItemEventReaction = Reaction<{}> | Reaction<ItemTakenParams> | string

--- Snapshot of a map-placed ghost link: id, position and tags.
export type GhostLinkEntity = { id: EntityId, position: Vec3, tags: {string} }
--- Ghost-link member returned by `getMapEntities("ghostLink")`. Armed state,
--- member categories and colour filter are host-authoritative and replicated;
--- each method returns closed command steps that apply on the host at its next
--- tick, in call order, and do nothing on a connected client. An out-of-range
--- argument warns and drops that step when it runs; a non-finite argument (NaN
--- or Infinity) drops the whole reaction when the level loads.
export type GhostLinkHandle = {
  id: EntityId, position: Vec3, tags: {string},
  --- Arm the link: its members draw as ghosts at the mapped pose in the other
  --- copy.
  arm: (self: GhostLinkHandle) -> {ArmGhostLinkStep},
  --- Disarm the link.
  disarm: (self: GhostLinkHandle) -> {DisarmGhostLinkStep},
  --- Show or hide member categories; an omitted category keeps its value. A
  --- category only narrows: it never ghosts what a descriptor's `ghost` or the
  --- link's `ghost_tags` did not opt in.
  setMembers: (self: GhostLinkHandle, members: GhostLinkMembersArgs) -> {SetGhostLinkMembersStep},
  --- Override the link style's tint, opacity and saturation, field by field.
  --- Each named field ramps on its own over `periodMs` (default 0) in script
  --- time; an omitted field keeps its value and any ramp in flight.
  setColorFilter: (self: GhostLinkHandle, filter: GhostColorFilterArgs) -> {SetGhostLinkColorFilterStep},
}

--- Snapshot of a map-placed spawner: id, position, its own tags, and
--- `spawnedTags`, the tags each NPC it spawns carries. Its own tags never
--- pass to its spawns.
export type SpawnerEntity = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  spawnedTags: {string},
}

--- Spawner member returned by `getMapEntities("spawner")`.
export type SpawnerEntityHandle = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  spawnedTags: {string},
  --- Spawn one batch from this spawner, and from no sibling sharing its tag.
  fire: (self: SpawnerEntityHandle) -> {SpawnFromSpawnerStep},
}

--- Snapshot of a map-placed projectile trap: id, position (its muzzle) and
--- tags.
export type TrapEntity = { id: EntityId, position: Vec3, tags: {string} }
--- A trap run's options. Each field omitted takes the trap's authored
--- `interval_ms` or `phase_ms`. Interval rounds up to whole ticks (minimum
--- one); phase rounds up with no floor.
export type TrapStartOptions = { intervalMs: number?, phaseMs: number? }

--- Projectile trap member returned by `getMapEntities("trap")`. Every step is
--- host-only.
export type TrapEntityHandle = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  --- Run one execution of the trap's weapon. Dropped while an execution or
  --- its recovery runs.
  fire: (self: TrapEntityHandle) -> {FireTrapStep},
  --- Start repeating: the first execution `phaseMs` after the start tick,
  --- then one every `intervalMs`. A no-op on a running trap. Options apply to
  --- this run only.
  start: (self: TrapEntityHandle, options: TrapStartOptions?) -> {StartTrapStep},
  --- Cancel future repeats; an execution already running finishes.
  stop: (self: TrapEntityHandle) -> {StopTrapStep},
}

--- Snapshot of a map-placed `ai_attack_pool`: id, position and tags. Its
--- member tag and budget profile stay on the map entity.
export type AttackPoolEntity = { id: EntityId, position: Vec3, tags: {string} }

--- Attack pool member returned by `getMapEntities("attackPool")`. Every step
--- is host-only.
export type AttackPoolEntityHandle = {
  id: EntityId,
  position: Vec3,
  tags: {string},
  --- Start the pool: every enemy carrying its member tag takes turns in it,
  --- under its budget profile, and a spawn carrying the tag joins while it
  --- runs. On a running pool, re-assigns its current tag holders; turns,
  --- waits and refreshing counts stand.
  start: (self: AttackPoolEntityHandle) -> {StartAttackPoolStep},
  --- Stop the pool: its members return to the default pool and its
  --- refreshing counts drop. A no-op on a stopped pool.
  stop: (self: AttackPoolEntityHandle) -> {StopAttackPoolStep},
}

--- Map-placed kinds `getMapEntities` accepts. NPCs and players are groups
--- (`npcs`, `players`), not members.
export type MapEntityKind = "mover" | "trigger" | "teleporter" | "ghostLink" | "light" | "fog" | "emissive" | "emitter" | "spawner" | "trap" | "attackPool" | "seam" | "itemSpawn"

--- Narrows a member query to instances carrying `tag`.
export type MapEntityFilter = { tag: string? }

--- Return the map-placed members of `kind`, optionally only those carrying
--- `filter.tag`, in authored map order. Membership is fixed at install: an
--- instance a runtime spawn carries never appears. Returns an empty array on
--- no match. An unknown kind raises naming the call. Callable only inside a
--- level's data script (module evaluation or `setupLevel`); elsewhere it
--- raises. `"emitter"` yields the snapshot only, with no verbs.
declare getMapEntities: ((kind: "mover", filter: MapEntityFilter?) -> {MoverEntityHandle})
  & ((kind: "trigger", filter: MapEntityFilter?) -> {TriggerVolumeHandle})
  & ((kind: "teleporter", filter: MapEntityFilter?) -> {TeleporterHandle})
  & ((kind: "ghostLink", filter: MapEntityFilter?) -> {GhostLinkHandle})
  & ((kind: "light", filter: MapEntityFilter?) -> {LightEntityHandle})
  & ((kind: "fog", filter: MapEntityFilter?) -> {FogVolumeHandle})
  & ((kind: "emissive", filter: MapEntityFilter?) -> {EmissiveVolumeHandle})
  & ((kind: "emitter", filter: MapEntityFilter?) -> {EmitterEntity})
  & ((kind: "spawner", filter: MapEntityFilter?) -> {SpawnerEntityHandle})
  & ((kind: "trap", filter: MapEntityFilter?) -> {TrapEntityHandle})
  & ((kind: "attackPool", filter: MapEntityFilter?) -> {AttackPoolEntityHandle})
  & ((kind: "seam", filter: MapEntityFilter?) -> {SeamHandle})
  & ((kind: "itemSpawn", filter: MapEntityFilter?) -> {ItemSpawnHandle})

--- One map group: a group the author made in the map editor, returned by
--- `getMapGroups`. `group:getMapEntities(kind, filter)` is `getMapEntities`,
--- answering only for what stands inside the group, at any depth. Not the
--- entity groups `npcs()` and `players()`.
export type MapGroupHandle = {
  id: number,
  getMapEntities: ((self: MapGroupHandle, kind: "mover", filter: MapEntityFilter?) -> {MoverEntityHandle})
    & ((self: MapGroupHandle, kind: "trigger", filter: MapEntityFilter?) -> {TriggerVolumeHandle})
    & ((self: MapGroupHandle, kind: "teleporter", filter: MapEntityFilter?) -> {TeleporterHandle})
    & ((self: MapGroupHandle, kind: "ghostLink", filter: MapEntityFilter?) -> {GhostLinkHandle})
    & ((self: MapGroupHandle, kind: "light", filter: MapEntityFilter?) -> {LightEntityHandle})
    & ((self: MapGroupHandle, kind: "fog", filter: MapEntityFilter?) -> {FogVolumeHandle})
    & ((self: MapGroupHandle, kind: "emissive", filter: MapEntityFilter?) -> {EmissiveVolumeHandle})
    & ((self: MapGroupHandle, kind: "emitter", filter: MapEntityFilter?) -> {EmitterEntity})
    & ((self: MapGroupHandle, kind: "spawner", filter: MapEntityFilter?) -> {SpawnerEntityHandle})
    & ((self: MapGroupHandle, kind: "trap", filter: MapEntityFilter?) -> {TrapEntityHandle})
    & ((self: MapGroupHandle, kind: "attackPool", filter: MapEntityFilter?) -> {AttackPoolEntityHandle})
    & ((self: MapGroupHandle, kind: "seam", filter: MapEntityFilter?) -> {SeamHandle})
    & ((self: MapGroupHandle, kind: "itemSpawn", filter: MapEntityFilter?) -> {ItemSpawnHandle}),
}

--- Return every map group named `name`, in map order, groups inside other
--- groups included: one for each copy of a door or a trap, so one loop wires
--- them all. A placed prefab goes by the prefab's name. A group that holds
--- nothing `getMapEntities` can answer is left out. Returns an empty array when
--- no group has the name. Callable where `getMapEntities` is; elsewhere it
--- raises.
declare getMapGroups: (name: string) -> {MapGroupHandle}

--- Level default gravity in m/s² (negative = downward; positive = upward):
--- the gravity outside every gravity volume. Seeded from the worldspawn
--- `initialGravity` KVP at level load and persists until the next level load
--- or `setGravity` call. Inside a `gravity_volume` the volume's own value
--- holds; this still returns the level default.
declare function getGravity(): number

--- Set the level default gravity in m/s² (negative = downward; positive =
--- upward): the gravity outside every gravity volume. A `gravity_volume`'s
--- value holds inside it regardless. NaN and non-finite values are ignored
--- with a warning. Effect is immediate and persists until the next level load
--- or another `setGravity` call.
declare function setGravity(value: number): ()

--- Per-channel keyframe accepted by `timeline` / `sequence`.
export type Keyframe = {number}

--- Validate `{absolute_ms, ...value}` keyframes; pass-through on success.
declare function timeline(keyframes: {Keyframe}): {Keyframe}

--- Convert `{delta_ms, ...value}` keyframes to absolute-time form.
declare function sequence(keyframes: {Keyframe}): {Keyframe}

-- ---------------------------------------------------------------------------
-- Data script vocabulary — pure descriptor builders consumed by the engine
-- when `setupLevel` returns. See: context/lib/scripting.md §2.

--- Progress-subscription reaction body: fires `fire` when entities tagged
--- `tag` cross kill ratio `at` (0.0–1.0).
export type ProgressReactionDescriptor = {
  progress: { tag: string, at: number, fire: string },
}

--- Primitive reaction body: invokes the named Rust primitive. A group command
--- (`npcs(...)`, `players()`) carries `kind` and an optional `tag` filter; a
--- subject-token command (`on.activators`, `on.trigger`, `on.teleporter`,
--- `on.player`) carries `target = "@activators"`, `"@trigger"`,
--- `"@teleporter"` or `"@player"`. A raw descriptor with
--- only a non-empty `tag` resolves over every entity carrying it — the form for fog,
--- emitter and animation primitives (`setFogGlow`, `setEmitterRate`,
--- `setAnimationState`), which have no typed builder. `setAnimationState` on a
--- living enemy is a short flinch, as an impact's `playAnim` is; on a staggered
--- one it does nothing. True system reactions carry neither and enqueue typed
--- engine commands such as `playSound`, `rumble`, `flashScreen`, and the
--- UI-stack reactions. `args` carries the primitive's typed payload (e.g.
--- `{ scale = 0 }` for `setEmitterRate`, `{ sound = "alarm" }` for `playSound`).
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

--- Trigger primitive `armTrigger` takes no payload; its target is a trigger
--- member's id (a member handle's `:arm()`), a subject-token command
--- (`on.trigger:arm()` carries `target = "@trigger"`), or a raw descriptor's
--- `tag`.
export type ArmTriggerArgs = {}

--- Trigger primitive `disarmTrigger` takes no payload; its target is a
--- trigger member's id (a member handle's `:disarm()`), a subject-token command
--- (`on.trigger:disarm()` carries `target = "@trigger"`), or a raw
--- descriptor's `tag`.
export type DisarmTriggerArgs = {}

--- One step in a `sequence` reaction body: invokes the named sequenced
--- primitive against the given entity with `args`. Sequence steps target a
--- single `EntityId`; tag-targeted primitives belong on the `Primitive`
--- reaction path.
export type SetLightAnimationStep = {
  id: EntityId,
  primitive: "setLightAnimation",
  args: LightAnimation,
}

--- Sequence step targeting a single fog volume's `density`. Use directly
--- for a one-shot density change.
export type SetFogDensityStep = {
  id: EntityId,
  primitive: "setFogDensity",
  args: { density: number },
}

--- Sequence step targeting a single fog volume's `glow`.
export type SetFogGlowStep = {
  id: EntityId,
  primitive: "setFogGlow",
  args: { glow: number },
}

--- Sequence step targeting a single fog volume's `edgeSoftness`.
export type SetFogEdgeSoftnessStep = {
  id: EntityId,
  primitive: "setFogEdgeSoftness",
  args: { edgeSoftness: number },
}

--- Sequence step targeting a single fog volume's `falloff`.
export type SetFogFalloffStep = {
  id: EntityId,
  primitive: "setFogFalloff",
  args: { falloff: number },
}

--- Sequence step that updates any subset of
--- `{density, glow, edgeSoftness, falloff, tint, saturation, minBrightness, lightRange}` on a single
--- fog volume in one component write.
export type SetFogParamsStep = {
  id: EntityId,
  primitive: "setFogParams",
  args: { density: number?, glow: number?, edgeSoftness: number?, falloff: number?, tint: {number}?, saturation: number?, minBrightness: number?, lightRange: number? },
}

--- Sequence step that installs (or clears, when `args` is `nil`) a fog
--- animation carrying any combination of density, saturation, minBrightness,
--- and lightRange curves on a single fog volume. Current `FogVolumeHandle`
--- helper methods emit density and saturation steps.
export type SetFogAnimationStep = {
  id: EntityId,
  primitive: "setFogAnimation",
  args: FogAnimation?,
}

--- Sequence step that holds a brightness in [0, 1] on a single emissive
--- volume, clearing any running brightness animation. Out-of-range values
--- clamp.
export type SetEmissiveBrightnessStep = {
  id: EntityId,
  primitive: "setEmissiveBrightness",
  args: { brightness: number },
}

--- Sequence step that sets a single emissive volume's linear tint. Channels
--- clamp to [0, 1]. Brightness and any running animation are left alone.
export type SetEmissiveColorStep = {
  id: EntityId,
  primitive: "setEmissiveColor",
  args: { color: {number} },
}

--- Sequence step that installs (or clears, when `args` is `nil`) a
--- brightness animation on a single emissive volume. Clearing holds the
--- last sampled brightness. `EmissiveVolumeHandle`'s `pulse`, `fade` and
--- `flicker` emit it.
export type SetEmissiveAnimationStep = {
  id: EntityId,
  primitive: "setEmissiveAnimation",
  args: EmissiveAnimation?,
}

export type MoverStartStep = {
  id: EntityId,
  primitive: "moverStart",
  args: {},
}

export type MoverStopStep = {
  id: EntityId,
  primitive: "moverStop",
  args: {},
}

export type MoverReverseStep = {
  id: EntityId,
  primitive: "moverReverse",
  args: {},
}

export type MoverGoToPathNodeStep = {
  id: EntityId,
  primitive: "moverGoToPathNode",
  args: { node: string },
}

export type MoverSetSpinRateStep = {
  id: EntityId,
  primitive: "moverSetSpinRate",
  args: { rate: number },
}

--- Sequence step that sets a kinematic mover's host-authoritative block policy.
export type MoverSetBlockPolicyStep = {
  id: EntityId,
  primitive: "moverSetBlockPolicy",
  args: { policy: "displace" | "reverse" | "stop" | "crush" },
}

--- Sequence step that arms one teleporter (`t:arm()`). Applies on the host at
--- the start of its next movement tick.
export type ArmTeleporterStep = { id: EntityId, primitive: "armTeleporter", args: {} }
--- Sequence step that disarms one teleporter (`t:disarm()`). Applies on the
--- host at the start of its next movement tick.
export type DisarmTeleporterStep = { id: EntityId, primitive: "disarmTeleporter", args: {} }
--- Sequence step that arms one level seam (`s:arm()`). Applies on the host at
--- the start of its next tick.
export type ArmSeamStep = { id: EntityId, primitive: "armSeam", args: {} }
--- Sequence step that disarms one level seam (`s:disarm()`). Applies on the
--- host at the start of its next tick.
export type DisarmSeamStep = { id: EntityId, primitive: "disarmSeam", args: {} }
--- Member categories a ghost link shows; an omitted category keeps its value.
export type GhostLinkMembersArgs = { players: boolean?, entities: boolean?, projectiles: boolean?, movers: boolean? }
--- A ghost link's colour filter. Each named field ramps on its own over
--- `periodMs` (default 0); an omitted field keeps its value and any ramp in
--- flight. `tint` is `{ r, g, b }`; `tint` components, `opacity` and
--- `saturation` lie in 0..=1, and `periodMs` is finite and at least 0. Naming
--- none of `tint`, `opacity` and `saturation` warns and drops the step.
export type GhostColorFilterArgs = { tint: {number}?, opacity: number?, saturation: number?, periodMs: number? }
--- Sequence step that arms one ghost link (`l:arm()`). Applies on the host at
--- its next tick.
export type ArmGhostLinkStep = { id: EntityId, primitive: "armGhostLink", args: {} }
--- Sequence step that disarms one ghost link (`l:disarm()`). Applies on the
--- host at its next tick.
export type DisarmGhostLinkStep = { id: EntityId, primitive: "disarmGhostLink", args: {} }
--- Sequence step that changes one ghost link's member categories
--- (`l:setMembers(...)`). Applies on the host at its next tick.
export type SetGhostLinkMembersStep = { id: EntityId, primitive: "setGhostLinkMembers", args: GhostLinkMembersArgs }
--- Sequence step that sets one ghost link's colour filter
--- (`l:setColorFilter(...)`). Applies on the host at its next tick.
export type SetGhostLinkColorFilterStep = { id: EntityId, primitive: "setGhostLinkColorFilter", args: GhostColorFilterArgs }
--- Sequence step that arms one trigger volume.
export type ArmTriggerStep = {
  id: EntityId,
  primitive: "armTrigger",
  args: ArmTriggerArgs,
}

export type DisarmTriggerStep = {
  id: EntityId,
  primitive: "disarmTrigger",
  args: DisarmTriggerArgs,
}

--- Sequence step that spawns one batch from one spawner member (`s:fire()`).
export type SpawnFromSpawnerStep = {
  id: EntityId,
  primitive: "spawnFromSpawner",
}

--- Sequence step that puts a fresh item on one item point (`s:fire()`).
export type FireItemSpawnStep = {
  id: EntityId,
  primitive: "fireItemSpawn",
}

--- Sequence step that fires one projectile trap member (`t:fire()`).
export type FireTrapStep = {
  id: EntityId,
  primitive: "fireTrap",
}

--- Sequence step that starts one projectile trap member repeating
--- (`t:start(options)`).
export type StartTrapStep = {
  id: EntityId,
  primitive: "startTrap",
  args: TrapStartOptions?,
}

--- Sequence step that stops one projectile trap member's repeats (`t:stop()`).
export type StopTrapStep = {
  id: EntityId,
  primitive: "stopTrap",
}

--- Sequence step that starts one attack pool member, or re-assigns its tag
--- holders while it runs (`p:start()`).
export type StartAttackPoolStep = {
  id: EntityId,
  primitive: "startAttackPool",
}

--- Sequence step that stops one attack pool member (`p:stop()`).
export type StopAttackPoolStep = {
  id: EntityId,
  primitive: "stopAttackPool",
}

--- Control-step payload for `WaitStep`. `interruptible` defaults to `false`
--- when omitted by the author.
export type WaitArgs = { durationMs: number, interruptible: boolean }
--- Control-step payload for `FireStep`: the resolved reaction dispatch address.
export type FireArgs = { event: string } | { ask: Transaction | PlayerRequest }

--- Control step: enrolls the rest of the sequence body with the host
--- scheduler and stops; the remaining steps resume after `durationMs`
--- (rounded up to whole authoritative ticks).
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

--- Union of every supported sequence step shape. New sequenced primitives
--- extend this union.
export type SequenceStep = SetLightAnimationStep | SetFogDensityStep | SetFogGlowStep | SetFogEdgeSoftnessStep | SetFogFalloffStep | SetFogParamsStep | SetFogAnimationStep | SetEmissiveBrightnessStep | SetEmissiveColorStep | SetEmissiveAnimationStep | MoverStartStep | MoverStopStep | MoverReverseStep | MoverGoToPathNodeStep | MoverSetSpinRateStep | MoverSetBlockPolicyStep | ArmTeleporterStep | DisarmTeleporterStep | ArmSeamStep | DisarmSeamStep | ArmGhostLinkStep | DisarmGhostLinkStep | SetGhostLinkMembersStep | SetGhostLinkColorFilterStep | ArmTriggerStep | DisarmTriggerStep | SpawnFromSpawnerStep | FireItemSpawnStep | FireTrapStep | StartTrapStep | StopTrapStep | StartAttackPoolStep | StopAttackPoolStep | GroupCommand | SubjectTokenCommand | SystemReactionStep | WaitStep | FireStep

--- Steps in authored order. Nested tables of steps flatten at any depth, so the
--- tables member methods, `wait()` and `fire()` return need no `append`. A
--- reaction handle, a `progress` body, a nested `{ sequence }` and an
--- `onComplete` follow-up are bodies, not steps: `defineReaction` raises.
export type ReactionStepList = { SequenceStep | ReactionStepList }

--- An authored `{ sequence }` body: ordered member, group, subject-token,
--- system and control steps. The list may nest; `defineReaction` flattens it.
--- Steps begin in array order; `fire` queues a named dispatch, while `wait`
--- stops the current drain and resumes the remaining tail after its delay.
export type SequenceReactionDescriptor = {
  sequence: ReactionStepList,
}

--- Descriptor produced by `defineReaction`. The `name` field is merged
--- into the descriptor at the top level so the Rust deserializer reads
--- both fields from one flat table.
export type ProgressNamedReactionDescriptor = { name: string, levels: {string}?, progress: { tag: string, at: number, fire: string } }
export type PrimitiveNamedReactionDescriptor = { name: string, levels: {string}?, primitive: string, kind: GroupKind?, tag: string?, target: SubjectTokenTarget?, args: { [string]: any }?, onComplete: string? }
--- A `{ sequence }` as the manifest carries it: one flat list. Only
--- `defineReaction` flattens nested lists.
export type SequenceNamedReactionDescriptor = { name: string, levels: {string}?, sequence: {SequenceStep} }
export type NamedReactionDescriptor = ProgressNamedReactionDescriptor | PrimitiveNamedReactionDescriptor | SequenceNamedReactionDescriptor
export type CrossingParams = { rising: RuntimeRead }
export type TickParams = { dt: RuntimeRead }
--- The pawns that caused the current trigger edge (`on.activators`). Legal
--- only before any `wait`. Call its verbs with `:`.
export type ActivatorsTarget = {
  --- Damage this fire's activators by a finite, non-negative amount.
  damage: (self: ActivatorsTarget, amount: number, options: DamageOptions?) -> SubjectTokenCommand,
  --- Add health to this fire's activators.
  grantHealth: (self: ActivatorsTarget, amount: number) -> SubjectTokenCommand,
  --- Enter an authored life state.
  setLifeState: (self: ActivatorsTarget, name: string) -> SubjectTokenCommand,
  --- Respawn on the next authoritative tick, preserving inventory.
  respawn: (self: ActivatorsTarget, options: RespawnOptions?) -> SubjectTokenCommand,
  --- Add `amount` of `resource` to this fire's activators, clamped to each player's limit.
  grantResource: (self: ActivatorsTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  --- Take `amount` of `resource` from this fire's activators, clamped at zero without restarting refill.
  takeResource: (self: ActivatorsTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  --- Refill `layer` on this fire's activators: omit `amount` to fill to
  --- capacity, or add it, clamped to capacity.
  grantLayer: (self: ActivatorsTarget, layer: DefenseLayer, amount: number?) -> SubjectTokenCommand,
  --- Apply `status` as `script.applyStatus`; a subject without health warns
  --- and is skipped. Host and single player only; applied at the next fixed
  --- tick when it fires outside one.
  applyStatus: (self: ActivatorsTarget, status: Status) -> SubjectTokenCommand,
  --- Remove every applier's instance of `status`. Host and single
  --- player only.
  clearStatus: (self: ActivatorsTarget, status: Status) -> SubjectTokenCommand,
  --- Add `delta` to this fire's activators' value of a per-owner numeric slot.
  addSlot: (self: ActivatorsTarget, slot: StateRef<number>, delta: number) -> SubjectTokenCommand,
  --- Sell `transaction` to each of this fire's activators, one after the
  --- other: each pays and gets all of it, or is refused.
  transact: (self: ActivatorsTarget, transaction: Transaction) -> SubjectTokenCommand,
}
--- The trigger volume that fired the current edge (`on.trigger`). Legal only
--- before any `wait`. Call its verbs with `:`.
export type TriggerTarget = {
  --- Arm the volume that fired and clear its once/rearm state.
  arm: (self: TriggerTarget) -> SubjectTokenCommand,
  --- Disarm the volume that fired.
  disarm: (self: TriggerTarget) -> SubjectTokenCommand,
}
export type TeleporterTarget = {
  arm: (self: TeleporterTarget) -> SubjectTokenCommand,
  disarm: (self: TeleporterTarget) -> SubjectTokenCommand,
}
export type TeleportEventParams = { activators: ActivatorsTarget, teleporter: TeleporterTarget }
--- The level seam the event fired on (`on.seam`). Legal only before any `wait`.
--- Call its verbs with `:`.
export type SeamTarget = {
  arm: (self: SeamTarget) -> SubjectTokenCommand,
  disarm: (self: SeamTarget) -> SubjectTokenCommand,
}
--- Dispatch values published by a level seam's event: the seam it fired on, and
--- the players it fired for. `arrive` carries the arriving pawn. `waiting`,
--- `ready` and `cancelled` carry every player inside the seam, which is nobody
--- when a wait is given up because the seam emptied.
export type SeamEventParams = { activators: ActivatorsTarget, seam: SeamTarget }
--- The item point whose item was taken (`on.itemSpawn`). Legal only before any
--- `wait`. Call its verb with `:`.
export type ItemSpawnTarget = {
  --- Put a fresh item on the point. Does nothing while its item is there.
  fire: (self: ItemSpawnTarget) -> SubjectTokenCommand,
}
--- Dispatch values published when an item point's item is taken: the taker, and
--- the point it was taken from.
export type ItemTakenParams = { activators: ActivatorsTarget, itemSpawn: ItemSpawnTarget }
export type TriggerEventParams = { activators: ActivatorsTarget, trigger: TriggerTarget, occupancy: RuntimeRead }
--- Opaque anchor for where the current named gameplay event happened. Legal
--- only as the `at` of `playSound` and `spawnParticles`.
export type EmitterTarget = { __emitterTarget: true }
--- Dispatch values published by a named gameplay event: weapon, reload,
--- impact, enemy, movement and mover events.
export type EmitterParams = { emitter: EmitterTarget }
--- The player a player event fired for (`on.player`): a command target, and
--- the owner `byPlayer(on.player)` reads. Legal only before any `wait`, and
--- only in reactions a player event fires. Call its verbs with `:`.
export type PlayerTarget = {
  __playerTarget: true,
  --- Damage this event's player by a finite, non-negative amount.
  damage: (self: PlayerTarget, amount: number, options: DamageOptions?) -> SubjectTokenCommand,
  --- Add health to this event's player.
  grantHealth: (self: PlayerTarget, amount: number) -> SubjectTokenCommand,
  --- Enter an authored life state.
  setLifeState: (self: PlayerTarget, name: string) -> SubjectTokenCommand,
  --- Respawn on the next authoritative tick, preserving inventory.
  respawn: (self: PlayerTarget, options: RespawnOptions?) -> SubjectTokenCommand,
  --- Add `amount` of `resource` to this event's player, clamped to their limit.
  grantResource: (self: PlayerTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  --- Take `amount` of `resource` from this event's player, clamped at zero without restarting refill.
  takeResource: (self: PlayerTarget, resource: Resource, amount: number) -> SubjectTokenCommand,
  --- Refill `layer` on this event's player: omit `amount` to fill to
  --- capacity, or add it, clamped to capacity.
  grantLayer: (self: PlayerTarget, layer: DefenseLayer, amount: number?) -> SubjectTokenCommand,
  --- Apply `status` as `script.applyStatus`; a subject without health warns
  --- and is skipped. Host and single player only; applied at the next fixed
  --- tick when it fires outside one.
  applyStatus: (self: PlayerTarget, status: Status) -> SubjectTokenCommand,
  --- Remove every applier's instance of `status`. Host and single
  --- player only.
  clearStatus: (self: PlayerTarget, status: Status) -> SubjectTokenCommand,
  --- Add `delta` to this event's player's value of a per-owner numeric slot.
  addSlot: (self: PlayerTarget, slot: StateRef<number>, delta: number) -> SubjectTokenCommand,
  --- Sell `transaction` to this event's player, who pays and gets all of it
  --- or is refused.
  transact: (self: PlayerTarget, transaction: Transaction) -> SubjectTokenCommand,
}
--- Dispatch values published by a player event (`players():on`): the player
--- it fired for.
export type PlayerEventParams = { player: PlayerTarget }
--- `playSound` options: `bus` routes to a mixer bus (SFX when omitted); `at =
--- on.emitter` positions the sound where the named gameplay event happened,
--- on the SFX bus.
export type PresentationAudience = ActivatorsTarget | TriggerTarget | PlayerTarget | "everyone"
export type PresentationOptions = { audience: PresentationAudience? }
export type PlaySoundOptions = { bus: string?, at: EmitterTarget?, audience: PresentationAudience? }
export type Reaction<S> = NamedReactionDescriptor

--- Shared fluent-expression IR skin. These refs lower to the existing closed runtime IR;
--- boolean composition is represented exclusively through `select`.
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
  ["and"]: (self: BoolRef, other: BoolValue) -> BoolRef,
  ["or"]: (self: BoolRef, other: BoolValue) -> BoolRef,
  ["not"]: (self: BoolRef) -> BoolRef,
  select: (self: BoolRef, whenTrue: NumberValue, whenFalse: NumberValue) -> NumberRef,
}
export type RuntimeExpressionRefs = {
  number: (value: RuntimeValue) -> NumberRef,
  bool: (value: RuntimeValue) -> BoolRef,
}
--- Independent shot multipliers. Omitted axes use 1; expressions may read only `activation.charge`.
export type ActivationShotScale = {
  --- Direct or splash damage multiplier, applied once. Finite range: [0, 64].
  damage: NumberValue?,
  --- Hitscan distance or projectile travel cap multiplier. Finite range: (0, 64].
  range: NumberValue?,
  --- Projectile travel-speed multiplier. Finite range: (0, 64].
  projectileSpeed: NumberValue?,
  --- Projectile swept collision-radius multiplier. Finite range: (0, 64].
  projectileRadius: NumberValue?,
  --- Projectile visual-size multiplier; collision and splash radius are independent. Finite range: (0, 64].
  projectileSize: NumberValue?,
  --- Direct and splash knockback-speed multiplier. Finite range: [0, 64].
  knockbackSpeed: NumberValue?,
  --- Per-shot ammo, heat, or cell-cost multiplier. Finite range: (0, 64]; positive ammo costs round up.
  resourceCost: NumberValue?,
}

--- Shot options. Multipliers accept finite literals, fluent refs, or numeric `runtime.*` IR.
export type ActivationShotOptions = {
  --- Independent multipliers, defaulting to 1. Only the read-only `charge` input is allowed.
  scale: ActivationShotScale?,
}

--- Closed weapon-action data builders. Programs allow at most 64 steps and 16 shots.
export type Activation = {
  --- Normalized start-to-release charge in [0, 1]; uncharged actions read 1. No state-store reads or writes. Use `activation.charge:times(9):plus(1)`.
  charge: NumberRef,
  --- Build an ordinary shot. First and last steps must be shots, with a positive wait between shots.
  shot: (options: ActivationShotOptions?) -> ActivationStepDescriptor,
  --- Build a wait in milliseconds: finite (0, 60000], rounded up to whole ticks. Total quantized waits are at most 60 seconds.
  wait: (durationMs: number) -> ActivationStepDescriptor,
}

--- Pure weapon-action builders; no callbacks or gameplay execution.
declare activation: Activation

--- `glow.pulse` options. The engine rejects unknown keys.
export type PulseGlowOptions = {
  --- Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  min: number,
  --- Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  max: number,
  --- Milliseconds one full rise and fall takes. Finite, above 0.
  periodMs: number,
  --- Linear `{ r, g, b }` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged.
  color: {number}?,
}

--- `glow.flicker` options. The engine rejects unknown keys.
export type FlickerGlowOptions = {
  --- Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  min: number,
  --- Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0.
  max: number,
  --- Runs of the 8-step pattern per second. Finite, above 0. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`.
  rate: number,
  --- Linear `{ r, g, b }` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged.
  color: {number}?,
}

--- Builders for what a model's glowing materials do.
export type GlowBuilders = {
  --- Hold one strength. Strength 0 keeps the material dark; declaring no glow leaves it as authored. Legal wherever a glow is.
  steady: (options: GlowLevel) -> Glow,
  --- Swell smoothly between `min` and `max`, looping. Legal wherever a glow is.
  pulse: (options: PulseGlowOptions) -> Glow,
  --- Stutter irregularly between `min` and `max`, looping. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`. Legal wherever a glow is.
  flicker: (options: FlickerGlowOptions) -> Glow,
  --- Run through authored strengths, blending between neighbours. Legal wherever a glow is.
  curve: (options: CurveGlow) -> Glow,
  --- Follow the weapon's heat from `cold` to `hot`. Legal only on `weapon.glow`, and only with a `heat` resource, or with `visualHeat` on a weapon without one.
  byHeat: (options: HeatGlow) -> UnchargedGlow,
  --- Follow the held charge from `idle`, a level or any other weapon glow, to `full`. Legal only on `weapon.glow`, and only when a lane of the weapon or of one of its modes has `charge`.
  byCharge: (options: ChargeGlow) -> WeaponGlow,
  --- Follow the weapon's magazine, or its carried resource count when magazineless, from `empty` to `full`. Legal only on `weapon.glow`, and only with an `ammo` block.
  byAmmo: (options: AmmoGlow) -> UnchargedGlow,
}

--- Builders for what a model's glowing materials do. Each returns plain data; none runs per frame.
declare glow: GlowBuilders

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
  | { primitive: "applyStatus" | "clearStatus", target: "@impact.target", args: { status: Status } }
  | { primitive: "spawnParticles", target: "@impact.target", args: { effect: ParticlesHandle } }
  | { primitive: "setLifeState", target: "@impact.source", args: { state: string } }
  | { primitive: "adjustSentiment", target: "@impact.target" | "@impact.source", args: { toward: "@impact.target" | "@impact.source", delta: any } }
  | { primitive: "slot.set", args: { slot: string, value: any } }
  | { primitive: "slot.set", target: "@impact.source", args: { slot: string, value: any } }
type ImpactEffectCapability = { __impactEffectCapability: true }
--- Closed impact effect lowered only by SDK constructors.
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
  --- revival. Health grants leave named life states in place. Target layer and
  --- ammo grants do not exist.
  grantHealth: (self: TargetHandle, amount: NumberValue) -> Effect,
  --- Whether the target NPC already occupies this state when the impact is evaluated.
  inLifeState: (self: TargetHandle, name: string) -> BoolRef,
  --- Enter an authored NPC life state. Omit `afterMs` for an immediate change; a present zero defers it.
  setLifeState: (self: TargetHandle, name: string, opts: { afterMs: number? }?) -> Effect,
  --- Adjust this faction's sentiment toward another impact recipient. Negative
  --- values degrade the relationship; positive values strengthen its bond.
  adjustSentimentToward: (self: TargetHandle, toward: TargetHandle | SourceHandle, delta: NumberValue) -> Effect,
  state: (self: TargetHandle, name: string) -> NumberRef,
  --- The impact target's own layer, read before this fire's effects. A target
  --- without that layer reads 0; a bad reference drops the policy at install.
  defense: (self: TargetHandle, layer: DefenseLayer) -> { current: NumberRef, capacity: NumberRef },
  setState: (self: TargetHandle, name: string, value: NumberValue) -> Effect,
  --- Whether the target carries a live instance of `status` at this fire.
  hasStatus: (self: TargetHandle, status: Status) -> BoolRef,
  --- Apply `status` to the target. The applier is this impact's damager, or
  --- with none its source id; one applier's applications on one fixed tick
  --- count once. A target at health <= 0 accepts none.
  applyStatus: (self: TargetHandle, status: Status) -> Effect,
  --- Remove every applier's instance of `status` from the target.
  clearStatus: (self: TargetHandle, status: Status) -> Effect,
  --- Throw `effect` once where the hit landed, along its normal and direction,
  --- on every peer. A hit with no point, as from script damage, throws at the
  --- target's body centre, upward. Listed before or after `despawn`, it throws
  --- at the same place.
  spawnParticles: (self: TargetHandle, effect: ParticlesHandle) -> Effect,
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
  --- Add `amount` of `resource` to the impact damager, clamped to their limit.
  grantResource: (self: SourceHandle, resource: Resource, amount: NumberValue) -> Effect,
  --- Take `amount` of `resource` from the impact damager, clamped at zero without restarting refill.
  takeResource: (self: SourceHandle, resource: Resource, amount: NumberValue) -> Effect,
  --- Refill `layer` on the impact damager: omit `amount` to fill to
  --- capacity, or add it, clamped to capacity evaluated when the grant
  --- applies. A fire with no damager skips this effect.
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
--- One impact's facts. `amount` is points dealt; `raw` is the incoming amount
--- after hit zones, before the friendly-fire row, type and layers; `absorbed` is the layers'
--- share; `broke` is true when this hit emptied a layer; `damageScale` is the
--- friendly-fire row's damage scale on this hit, 1 with no row;
--- `type(damageType)` is true when the hit dealt that type; `status(h)` is true
--- when this impact is a tick of `h`.
export type Impact = { target: TargetHandle, source: SourceHandle, amount: NumberRef, raw: NumberRef, absorbed: NumberRef, broke: BoolRef, damageScale: NumberRef, type: (damageType: DamageType) -> BoolRef, status: (status: Status) -> BoolRef }
export type ImpactEvent = {
  kind: "impact",
  isOverride: boolean,
  levels: {string}?,
  override: (self: ImpactEvent, filter: ImpactEventOverrideFilter, build: (Impact) -> {EffectOrGroup}) -> ImpactEvent,
}

--- A cubic easing curve: how a passive presentation template rises, or how a glow follows visual heat.
export type PresentationEasing = "linear" | "easeIn" | "easeOut" | "easeInOut"
--- Passive renderer-owned template data returned through ModManifest only.
--- `motion.rise` and `spawnScatter.radius` are device pixels, not world metres.
export type PresentationTemplate = {
  id: string,
  root: { [string]: any },
  lifetimeMs: number,
  motion: { rise: number, easing: PresentationEasing },
  fade: { startMs: number },
  spawnScatter: { radius: number },
  worldAnchor: { socket: string?, offsetY: number }?,
}
--- `motion.rise` and `spawnScatter.radius` are device pixels, not world metres.
export type PresentationTemplateProps = {
  root: { [string]: any },
  lifetimeMs: number,
  motion: { rise: number, easing: PresentationEasing },
  fade: { startMs: number },
  spawnScatter: { radius: number },
  worldAnchor: { socket: string?, offsetY: number }?,
}
export type OverlayEntity = {
  state: (self: OverlayEntity, name: string) -> RuntimeValue,
  --- The sampled entity's own layer as `current` / `capacity`. An entity without
  --- the layer reads 0 / 0; a bad reference skips the shield pair.
  defense: (self: OverlayEntity, layer: DefenseLayer) -> { current: RuntimeValue, capacity: RuntimeValue },
}
export type DamagedEnemiesProps = {
  lingerMs: number,
  hideAtFull: boolean,
  shield: {
    value: (entity: OverlayEntity) -> RuntimeValue,
    max: (entity: OverlayEntity) -> RuntimeValue,
  }?,
}
export type DamagedEnemiesSource = {
  kind: "damagedEnemies",
  lingerMs: number,
  hideAtFull: boolean,
  shield: { value: RuntimeValue, max: RuntimeValue }?,
}
--- Marker source over every remote teammate who can be assisted. Each instance
--- carries one Bool fact, `inRange`: true only on the teammate a held `assist`
--- would revive right now. The anchor falls back to the pawn's origin plus
--- `worldAnchor.offsetY` when no socket is posed. At most `maxVisible` markers
--- show: the teammate a hold would revive always keeps its marker, and others
--- fill the rest in player order.
export type AssistableTeammatesSource = {
  kind: "assistableTeammates",
}
export type PresentationOverlaySource = DamagedEnemiesSource | AssistableTeammatesSource
export type PresentationOverlay = {
  over: PresentationOverlaySource,
  template: string,
  maxVisible: number,
}
--- `ModManifest.presentationOverlays`: one overlay, or an array with at most
--- one per source kind.
export type PresentationOverlays = PresentationOverlay | {PresentationOverlay}

--- Files for one style of a font family: one path, or a map from weight (a whole
--- number from 1 to 1000) to path. A plain path to a variable file supplies its
--- whole weight range; a plain path to a static file supplies the one weight that
--- file declares. A file under a weight key draws only at that weight. Paths are
--- relative to the mod root.
export type FontFiles = string | { [number]: string }

--- One font family: the files for its upright style alone, or
--- `{ normal, italic }`. `normal` is required, and style keys never mix with
--- weight keys.
export type FontFamily = FontFiles | { normal: FontFiles, italic: FontFiles? }

--- Crossing condition: fires when the watched slot crosses the threshold in
--- one direction. Exactly one of `below`/`above` is given. `max` is the
--- denominator the threshold is a fraction of; omit it for a raw-value
--- comparison (`max` defaults to `1.0`).
export type CrossingCondition =
  { below: number, above: nil?, max: number?, edge: "both"? }
  | { below: nil?, above: number, max: number?, edge: "both"? }
export type CrossingOptions = { edge: "both"? }

--- A threshold-form watcher. Its wire discriminator is the required `slot`;
--- exactly one threshold field is present.
export type ThresholdCrossingDescriptor = {
  slot: string,
  predicate: nil?,
  max: number?,
  edge: string?,
  fire: {string},
  levels: {string}?,
} & (
  { below: number, above: nil? }
  | { below: nil?, above: number }
)

--- A predicate-form watcher. Its wire discriminator is the required
--- `predicate`; it has no threshold slot.
export type PredicateCrossingDescriptor = {
  predicate: RuntimeValue,
  slot: nil?,
  below: nil?,
  above: nil?,
  max: nil?,
  edge: string?,
  fire: {string},
  levels: {string}?,
}

--- A state-crossing watcher entry as it appears in `setupLevel().crossings` or
--- `ModManifest.crossings`. Threshold and predicate forms are discriminated by
--- `slot` versus `predicate`.
export type CrossingDescriptor = ThresholdCrossingDescriptor | PredicateCrossingDescriptor

--- Bundle returned from `setupLevel`. The engine deserializes
--- this shape in one pass at level load.
export type LevelManifest = {
  reactions: {NamedReactionDescriptor},
  events: {ImpactEvent}?,
  crossings: {CrossingDescriptor}?,
  --- Level trigger events, keyed by volume: build each with a trigger
  --- member's `on`. A tag-keyed entry belongs in `ModManifest.triggerEvents`
  --- (`defineTriggerEvent`) and is rejected here.
  triggerEvents: {VolumeTriggerEventDescriptor}?,
  teleportEvents: {TeleportEventDescriptor}?,
  --- Level seam events, keyed by seam: build each with a seam member's `on`.
  seamEvents: {SeamEventDescriptor}?,
  --- Item point events, keyed by point: build each with an item point
  --- member's `on`.
  itemEvents: {ItemEventDescriptor}?,
  triggerPools: {TriggerPoolDescriptor}?,
  --- Per-player events, built with `players():on`. A level's entries belong
  --- to that level; an entry carrying `levels` is skipped with a warning (its
  --- siblings install).
  playerEvents: {PlayerEventDescriptor}?,
  --- NPC state-entry events for this level, built with `npcs():on`.
  npcEvents: {NpcEventDescriptor}?,
  --- Per-level UI trees (name + `AnchoredTree` + optional `alwaysOn` / `hideBelow`). Optional; same shape
  --- as `ModManifest.uiTrees` but level-scoped (cleared on unload). Malformed
  --- entries are logged and skipped.
  uiTrees: {ModUiTree}?,
}

--- Build a named reaction descriptor. Pure: returns a plain table, no FFI.
--- `descriptor` accepts one body shape: `progress`, `primitive`, `sequence`,
--- or a table of steps, which lowers to a `sequence`; nested tables flatten,
--- and an empty table `{}` is an inert reaction. A list entry that is not a
--- step raises. Any other body, a misspelled key included, passes through, and
--- the level load skips that one reaction with a warning. `name` is optional;
--- when omitted a deterministic, run-stable id is derived from the lowered
--- body. Unnamed reactions with the same body are one reaction, which runs once
--- each time it fires; name them to have each run. An explicit `name` wins over
--- a body's own. Use explicit names when TS and Luau scripts must agree. The
--- returned handle can be passed to button `onPress` or crossing `fire` entries.
declare defineReaction: (
  ((descriptor: ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList) -> NamedReactionDescriptor)
  & ((name: string, descriptor: ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList) -> NamedReactionDescriptor)
  & ((tracer: (CrossingParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<CrossingParams>)
  & ((name: string, tracer: (CrossingParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<CrossingParams>)
  & ((tracer: (TeleportEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<TeleportEventParams>)
  & ((name: string, tracer: (TeleportEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<TeleportEventParams>)
  & ((tracer: (SeamEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<SeamEventParams>)
  & ((name: string, tracer: (SeamEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<SeamEventParams>)
  & ((tracer: (ItemTakenParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<ItemTakenParams>)
  & ((name: string, tracer: (ItemTakenParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<ItemTakenParams>)
  & ((tracer: (TriggerEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<TriggerEventParams>)
  & ((name: string, tracer: (TriggerEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<TriggerEventParams>)
  & ((tracer: (EmitterParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<EmitterParams>)
  & ((name: string, tracer: (EmitterParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<EmitterParams>)
  & ((tracer: (PlayerEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<PlayerEventParams>)
  & ((name: string, tracer: (PlayerEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<PlayerEventParams>)
)

--- Define a pure impact-policy descriptor. Register it only by returning it
--- through a manifest's `events` child.
declare function defineImpactEvent(id: string, filter: ImpactEventFilter, build: (Impact) -> {EffectOrGroup}): ImpactEvent

--- Mod-global trigger event: a standing rule keyed by tag, accepted only in
--- `ModManifest.triggerEvents`. Build it with `defineTriggerEvent`.
export type TriggerEventDescriptor = { tag: string, event: "enter" | "exit", fire: {string}, levels: {string}? }
--- Level trigger event: one volume's edge, keyed by the member's id. Build it
--- with a trigger member's `on`; accepted only in `setupLevel`'s `triggerEvents`.
export type VolumeTriggerEventDescriptor = { trigger: EntityId, event: "enter" | "exit", fire: {string} }
--- A seeded trap-pool declaration; exactly one arming form is required.
export type TriggerPoolDescriptor = { tag: string, arm: number?, armPercentage: number?, levels: {string}? }
--- Authored form of `defineTriggerEvent`: `fire` takes reaction handles or names.
export type TriggerEventRule = { tag: string, event: "enter" | "exit", fire: {Reaction<any> | string}, levels: {string}? }
--- Declare a mod-global trigger event: every volume carrying `tag` fires
--- `fire` on `event`, in each level the `levels` selector matches (every level
--- when omitted). Return it from `ModManifest.triggerEvents`; a level binds its
--- own volumes with a trigger member's `on`.
declare function defineTriggerEvent(rule: TriggerEventRule): TriggerEventDescriptor

--- Kinds a group command addresses.
export type GroupKind = "npc" | "player"
--- One group command: a primitive descriptor carrying `kind` (and an optional
--- `tag` filter) instead of a target. Legal both as a reaction body and
--- directly as a sequence entry; the group resolves when the command takes
--- effect, so NPCs spawned or players joined before then are included.
export type GroupCommand = { primitive: string, kind: GroupKind, tag: string?, args: { [string]: any } }
--- The subject a token command addresses: this fire's activators, the volume
--- that fired, the teleporter that fired, the seam or item point it fired on, or
--- the event's player.
export type SubjectTokenTarget = "@activators" | "@trigger" | "@teleporter" | "@seam" | "@itemSpawn" | "@player"
--- One subject-token command (`on.activators`, `on.trigger`, `on.teleporter`,
--- `on.player`): a primitive
--- descriptor whose `target` names the fire's subject. Legal both as a reaction
--- body and directly as a sequence entry, but only before any `wait`.
export type SubjectTokenCommand = { primitive: string, target: SubjectTokenTarget, args: { [string]: any } }
--- Selects the NPCs a group command reaches. Omit `tag` for every NPC.
export type NpcGroupFilter = { tag: string? }
--- Typed, additive partial for NPC state updates.
export type NpcStateUpdateArgs = { aggro: boolean? }
--- Brain-driven characters that are not players, whatever their faction
--- sentiment. Opaque: no members, no length; `#group`, `group[1]` and any
--- name but a verb raise. Commands run on the host and in single player only.
export type NpcGroup = {
  --- Queue a declared set for the next authoritative tick; the matching NPCs are captured when the step runs.
  equip: (self: NpcGroup, set: Equipment) -> GroupCommand,
  --- Queue an explicit carried-weapon switch for the next authoritative tick; the matching NPCs are captured when the step runs.
  wield: (self: NpcGroup, weapon: WeaponEntityDescriptor) -> GroupCommand,
  --- Fire named reactions on the host for each matching NPC's entry into the source state. Return the event under `npcEvents`.
  on: (self: NpcGroup, source: NpcEventSource, fire: {NpcEventReaction}) -> NpcEventDescriptor,
  --- Apply a typed partial to each NPC's state.
  update: (self: NpcGroup, fields: NpcStateUpdateArgs) -> GroupCommand,
  --- Damage each NPC by a finite, non-negative amount.
  damage: (self: NpcGroup, amount: number, options: DamageOptions?) -> GroupCommand,
  --- Apply `status` to each NPC as `script.applyStatus`; one without health
  --- warns and is skipped. Host and single player only; applied at the next
  --- fixed tick when it fires outside one.
  applyStatus: (self: NpcGroup, status: Status) -> GroupCommand,
  --- Remove every applier's instance of `status` from each NPC. Host and
  --- single player only.
  clearStatus: (self: NpcGroup, status: Status) -> GroupCommand,
}
--- An NPC event source built with `entersLifeState`.
export type NpcEventSource = { __npcEventSource: true }
--- A reaction name or a handle that needs no event subject.
export type NpcEventReaction = Reaction<{}> | string
--- One `npcEvents` entry, built with `npcs():on`.
export type NpcEventDescriptor = { tag: string?, source: { kind: "entersLifeState", state: string }, fire: {string} }
--- Fire when an NPC enters `name` through an impact policy.
declare function entersLifeState(name: string): NpcEventSource
--- Leave `body` unset for a living NPC. Corpse shots pass by default and splash hits.
export type NpcLifeStateProfile =
  { body: "down"?, shots: nil, splash: nil }
  | { body: "corpse", shots: ("pass" | "stop")?, splash: ("hit" | "pass")? }
--- Options for relocating a player to its seat placement on the next tick.
--- `health` lies in (0, max] and defaults to the pawn's maximum; a value
--- outside that range, or a non-finite one, warns and restores the maximum.
--- `lifeState` names the state to enter at elapsed zero and defaults to the
--- descriptor's `initial`.
export type RespawnOptions = { health: number?, lifeState: string? }

--- Every player pawn bound to a seat; a seat in a disconnect hold is skipped,
--- and single player reaches the local pawn. Opaque: no members, no length;
--- `#group`, `group[1]` and any name but a verb raise. Commands run on the
--- host and in single player only.
export type PlayerGroup = {
  --- Damage each player by a finite, non-negative amount.
  damage: (self: PlayerGroup, amount: number, options: DamageOptions?) -> GroupCommand,
  --- Add health to each player.
  grantHealth: (self: PlayerGroup, amount: number) -> GroupCommand,
  --- Enter an authored life state.
  setLifeState: (self: PlayerGroup, name: string) -> GroupCommand,
  --- Respawn on the next authoritative tick, preserving inventory.
  respawn: (self: PlayerGroup, options: RespawnOptions?) -> GroupCommand,
  --- Add `amount` of `resource` to each player, clamped to their limit.
  grantResource: (self: PlayerGroup, resource: Resource, amount: number) -> GroupCommand,
  --- Take `amount` of `resource` from each player, clamped at zero without restarting refill.
  takeResource: (self: PlayerGroup, resource: Resource, amount: number) -> GroupCommand,
  --- Refill `layer` on each player: omit `amount` to fill to capacity, or
  --- add it, clamped to capacity.
  grantLayer: (self: PlayerGroup, layer: DefenseLayer, amount: number?) -> GroupCommand,
  --- Apply `status` as `script.applyStatus`; a subject without health warns
  --- and is skipped. Host and single player only; applied at the next fixed
  --- tick when it fires outside one.
  applyStatus: (self: PlayerGroup, status: Status) -> GroupCommand,
  --- Remove every applier's instance of `status`. Host and single
  --- player only.
  clearStatus: (self: PlayerGroup, status: Status) -> GroupCommand,
  --- Add `delta` to each player's value of a per-owner numeric slot.
  addSlot: (self: PlayerGroup, slot: StateRef<number>, delta: number) -> GroupCommand,
  --- Fire `fire` once per player whenever `edge`'s condition crosses for that
  --- player, or, for `assistReceived()` / `assistGiven()`, once per completed
  --- assist on its target or helper, or, for `pickedUp(item?)`, once per item
  --- taken, or, for `shotFired(weapon?)`, once per shot, or, for
  --- `transacted(transaction?)` / `refused(what?)`, once per try at buying,
  --- or, for `requested(request)`, once per ask. Evaluated on the host
  --- (and in single player) once per authoritative tick, after the tick settles; a connected
  --- client registers nothing. Effective only when returned under a
  --- manifest's `playerEvents`; `options.levels` scopes a `ModManifest` entry.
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
--- (`assistReceived` / `assistGiven` / `pickedUp` / `shotFired` /
--- `transacted` / `refused` / `requested`) carries no condition; `requested`
--- may carry a `when`.
export type PlayerEventDescriptor = { edge: "becomes" | "ceases" | "assistReceived" | "assistGiven" | "pickedUp" | "shotFired" | "transacted" | "refused" | "requested", condition: RuntimeValue?, item: string?, weapon: string?, transaction: string?, request: string?, when: RuntimeValue?, fire: {string}, levels: {string}? }
--- Test the evaluated player in player events, or the local player in crossings.
declare function inLifeState(name: string): BoolRef
--- Fire when `cond` turns true for a player. Inside `cond`, a plain read of a
--- per-player slot (an engine player slot or a mod per-owner slot) means the
--- player being evaluated. A player first observed while `cond` holds fires
--- too, so guard a milestone with a condition its fire makes false.
declare function becomes(cond: BoolRef): PlayerEventEdge
--- Fire when `cond` turns false for a player who was observed with it true.
--- Inside `cond`, a plain read of a per-player slot means the player being
--- evaluated.
declare function ceases(cond: BoolRef): PlayerEventEdge
--- Fire when an assist completes on a player: `on.player` is the target. The
--- completion applies in that tick's player-event pass before any condition
--- is evaluated, so that tick's conditions see the fire's writes; it changes
--- no life state or health itself. No condition.
declare function assistReceived(): PlayerEventEdge
--- Fire when a player completes an assist: `on.player` is the helper. Fires
--- right after the target's `assistReceived()` subscriptions. No condition.
declare function assistGiven(): PlayerEventEdge
--- Fire on a player who took an item, once per take and after the item gave:
--- `on.player` is the taker. A refused item, and an enemy picked up, fire
--- nothing. `item` hears that item alone; omit it to hear every one. No
--- condition.
declare function pickedUp(item: EntityTypeDescriptor?): PlayerEventEdge
--- Fire on a player once per shot, however many pellets, and once per melee
--- swing, hit or miss: `on.player` is the shooter. An empty gun's click is no
--- shot. `weapon` hears that weapon alone; omit it to hear every one. No
--- condition.
declare function shotFired(weapon: WeaponEntityDescriptor?): PlayerEventEdge
--- Fire on a player once per sale that went through, after everyone's counts
--- moved: `on.player` is who paid. `transaction` hears that one alone; omit it
--- to hear every sale, an item bought off its point among them, which fires
--- `pickedUp` too. A reaction that buys again is heard on the next tick. No
--- condition.
declare function transacted(transaction: Transaction?): PlayerEventEdge
--- Fire on a player who tried to buy and was sold nothing: short of the price,
--- no use for it, dead, or beaten to it. `what` hears one transaction or one
--- item for sale alone; omit it to hear every refusal. A free item left lying
--- fires nothing. No condition.
declare function refused(what: (Transaction | EntityTypeDescriptor)?): PlayerEventEdge
--- Fire on a player who asked for `request` from a button or a text entry:
--- `on.player` is the asker. `when` is a condition over them that must hold; of
--- two events that hear one press, both read theirs before either reaction
--- runs. A dead or downed player's request is heard too, so refuse it with
--- `when` where that is wrong.
declare function requested(request: PlayerRequest, options: { when: BoolRef? }?): PlayerEventEdge
--- Address NPCs, optionally narrowed to those carrying `tag`. Resolved when
--- each command takes effect, sequence steps included.
declare function npcs(filter: NpcGroupFilter?): NpcGroup
--- Address every seat-bound player pawn. Resolved when each command takes
--- effect, sequence steps included.
declare function players(): PlayerGroup
--- Enroll the rest of this sequence body with the host scheduler and stop;
--- the remaining steps resume after `durationMs` (rounded up to whole
--- authoritative ticks). `interruptible` (default `false`) lets the
--- reaction's paired trigger Exit edge cancel the remaining steps while
--- parked.
declare function wait(durationMs: number, opts: { interruptible: boolean? }?): {SequenceStep}
--- Dispatch a named reaction by handle or name from inside a sequence body,
--- resolved exactly as a trigger member's `on` resolves its `fire` entries. Luau
--- has no phantom-typed scope gate; a scoped reaction fired this way is
--- rejected at install (V4b), not at author time. Given a transaction or a
--- player request it asks the host for it, for the player who pressed, and the
--- body goes on without waiting for the answer; only what a button or a text
--- entry runs may ask.
declare function fire(reaction: Reaction<any> | Transaction | PlayerRequest | string): {SequenceStep}

--- Stamp a shared map-tag scope onto each reaction in a plain list. `tags` are
--- matched against `ModMapEntry.tags`; omit scoping for every level.
declare function scopeReactions<S>(tags: {string}, list: {Reaction<S>}): {Reaction<S>}

--- An entity descriptor returned by `defineEntity` that declares a weapon block and can be referenced from an inventory loadout or from `mesh.mounts[].item`.
export type WeaponEntityDescriptor = EntityTypeDescriptor & { components: EntityTypeComponents & { weapon: WeaponDescriptor } }
--- Lowers `components.inventory.loadout` weapon references and
--- `components.mesh.mounts[].item` weapon or gear references to their
--- canonical names after validating each reference by value. Validates
--- each behavior `action.wield` (closed keys, a weapon descriptor); the
--- engine lowers that handle and rejects a non-string `at`.
declare function defineEntity<T>(descriptor: T & EntityTypeDescriptor): T
--- Pure identity builder for the mod manifest consumed from the chunk return.
--- `config.name`, `config.id`, and `config.version` are required. Peers must
--- declare the same id to connect. `id` must match `[A-Za-z0-9_.-]{1,64}`;
--- `:` is not allowed, and the id may not consist entirely of dots.
--- `version` is displayed and never compared; neither field is a
--- security mechanism. Optional arrays include `entities`, `factions`, `sentiment`, `friendlyFire`, `fluids`, `ghostStyles`, `particles`, `surfaces`, `maps`, `uiTrees`,
--- `presentationTemplates`, `reactions`, `events`, `crossings`, `triggerEvents`,
--- `triggerPools`, `playerEvents`, `npcEvents`, and `stores`; `presentationOverlays` accepts one
--- descriptor or an array of them, at most one per source kind.
--- `factionSentimentDecay` is an optional non-negative return-to-baseline
--- rate and defaults to zero (hold). `friendlyFireDefaults` holds the
--- `sameFaction` and `crossFaction` rows a pair without its own
--- `friendlyFire` row takes.
declare function defineMod(config: ModManifestInput): ModManifest
--- Configure one engine command for `input.commands` in the returned mod
--- manifest: its default bindings on each device class, and its label,
--- category, order and visibility in the controls panel. Pure: returns one
--- entry and registers nothing, so a result that is never listed configures
--- nothing. List order is manifest order; a command listed again replaces its
--- earlier entry in that entry's place, so its conflicts and `order` ties rank
--- from there.
declare function configureCommand(command: CommandId, settings: ModInputCommandSettings?): ModInputCommand
--- Pure identity builder for a fluid declaration in `fluids` on the returned
--- mod manifest. A map's `fluid_volume` names it through its `fluid` key;
--- declaration order assigns its index. A field out of range, or a repeated
--- name, is rejected with a warning naming the field; the first stands.
--- `status`, a status handle, is the exception: one naming a status
--- `defineMod` does not register fails the load.
declare function defineFluid(desc: FluidDescriptor): FluidDescriptor
--- Pure identity builder for a ghost style in `ghostStyles` on the returned
--- mod manifest. A map's `ghost_link` names it through its `ghost_style` key.
--- Every field but `name` is optional and takes the floor style's value when
--- omitted. A malformed field drops the whole style with a warning naming it,
--- a repeated name is dropped and the first stands, and a link naming no
--- declared style uses the floor style.
declare function defineGhostStyle(desc: GhostStyleDescriptor): GhostStyleDescriptor
--- Pure identity builder for a mod map catalog. Entries require `id`, `path`,
--- and `name`; optional `tags` default to empty and drive filtering plus
--- `levels` selectors.
declare function defineMapCatalog(entries: {ModMapEntry}): {ModMapEntry}
--- Pure identity builder for reusable first-person weapon placement data. The
--- returned descriptor may be shared by weapon `placement` fields and
--- `defineMod({ defaultWeaponPlacement = ... })`; no engine registration occurs.
declare function defineWeaponPlacement(desc: WeaponPlacementDescriptor): WeaponPlacementDescriptor
--- Pure identity builder for a reusable first-person motion profile. The
--- returned descriptor may be shared by weapon `viewmodelMotion` fields and
--- `defineMod({ defaultViewmodelMotion = ... })`; no engine registration occurs.
declare function defineViewmodelMotion(desc: ViewmodelMotionDescriptor): ViewmodelMotionDescriptor
--- Pure identity builder for a trigger-pool declaration returned from a level
--- or mod manifest. Engine parsing owns arming validation.
declare function defineTriggerPool(pool: TriggerPoolDescriptor): TriggerPoolDescriptor

--- Build a state-crossing watcher. The threshold form watches a numeric slot;
--- the predicate form fires on a false-to-true edge of a Bool predicate, a
--- fluent value such as `read(player.swimming)` or a raw `runtime.*` node. A
--- predicate already true at registration only arms; it must return false,
--- then true, to fire. Each `fire` entry is a `defineReaction` handle or a
--- bare reaction name, reduced to its wire string.
declare onStateCrossing: (
  ((ref: ComputedRef<number>, condition: CrossingCondition, fire: {Reaction<any> | string}) -> CrossingDescriptor)
  & ((predicate: RuntimeValue | BoolRef, fire: {Reaction<any> | string}, options: CrossingOptions?) -> CrossingDescriptor)
)

--- Play `sound` through the audio module. Pure: returns a system reaction, no
--- FFI: a body on its own (`defineReaction("name", playSound(...))`) or a step
--- in a sequence or array body.
declare function playSound(sound: string, options: PlaySoundOptions?): SystemReactionStep

--- System reaction: drive gilrs gamepad force feedback. `strong` and the
--- optional `weak` (omitted when nil) are 0-1 motor intensities; `durationMs`
--- is the rumble length. Warn-once no-op without force-feedback hardware.
--- Pure: returns a `SystemReactionStep`, no FFI.
declare function rumble(strong: number, durationMs: number, weak: number?, options: PresentationOptions?): SystemReactionStep

--- System reaction: flash the screen by writing the engine-owned
--- `screen.flash` RGBA slot, which decays to transparent. `color` is
--- `{r, g, b, a}` (0-1); `durationMs` is the decay time. Pure: returns a
--- `SystemReactionStep`, no FFI.
declare function flashScreen(color: {number}, durationMs: number, options: PresentationOptions?): SystemReactionStep

--- System reaction: darken (or tint) the screen edges by writing the
--- engine-owned `screen.vignette` slot, which rises to peak then decays to rest.
--- `strength` is the peak edge-darken amount; `durationMs` is the total
--- rise-plus-decay time. Optional `color` is an `{r, g, b}` linear-RGB tint
--- (omitted when nil -> black, a pure strength-only edge-darken). Pure: returns
--- a `SystemReactionStep`, no FFI.
declare function vignette(strength: number, durationMs: number, color: {number}?, options: PresentationOptions?): SystemReactionStep

--- System reaction: shake the screen by writing the engine-owned
--- `screen.shake` offset slot, a decaying oscillation that fades to rest.
--- `amplitude` is the peak displacement in logical-reference px; `durationMs`
--- is the total decay time. Optional `frequency` is the oscillation rate in Hz
--- (omitted when nil -> the engine applies its default frequency). Pure: returns
--- a `SystemReactionStep`, no FFI.
declare function screenShake(amplitude: number, durationMs: number, frequency: number?, options: PresentationOptions?): SystemReactionStep

--- System reaction: push the dialog UI tree `tree` onto the modal stack,
--- with an optional `onCommit` reaction (omitted when nil). An unknown tree name
--- warns and no-ops at dispatch time. A commit is held to what a button's press
--- may run. A trigger or player event opens it for the players who set it off,
--- or for `options.audience`, once however often it runs. Pure: returns a
--- `SystemReactionStep`, no FFI.
declare function showDialog(tree: string, onCommit: (string | Transaction | PlayerRequest)?, options: PresentationOptions?): SystemReactionStep

--- The engine-shipped on-screen keyboard's registry name (M13 Text Entry).
--- `openTextEntry` opens this tree; the engine loads its descriptor from
--- `core/ui/keyboard.json` at boot. Edits the `ui.textEntry` slot.
declare KEYBOARD_TREE: "keyboard"

--- Reserved button `onPress` action that closes the active modal. The App
--- intercepts this exact wire value before named-reaction dispatch.
declare CLOSE_DIALOG_ACTION: "ui.closeDialog"

--- Reserved button `onPress` action that requests a clean app shutdown. The App
--- intercepts this exact wire value before named-reaction dispatch.
declare EXIT_TO_DESKTOP_ACTION: "ui.exitToDesktop"

--- Reserved button `onPress` action that opens the engine accessibility panel.
declare OPEN_ACCESSIBILITY_ACTION: "ui.openAccessibility"

--- Reserved button `onPress` action that opens the engine controls panel.
declare OPEN_CONTROLS_ACTION: "ui.openControls"

--- The reserved `onPress` action for one accessibility field. Toggles `cycle`;
--- numeric fields `increase` or `decrease`. `AccessibilityToggleField` and
--- `AccessibilityNumericField` are declared in virtual_module.luau — they type
--- `PostretroUiModule.accessibilityAction` too, and this bare declaration falls
--- inside the stripped UI range, while the two type aliases must survive it.
declare accessibilityAction: ((field: AccessibilityToggleField, op: "cycle") -> string) & ((field: AccessibilityNumericField, op: "increase" | "decrease") -> string)

--- Reserved button `onPress` action that quits to the frontend menu. The App
--- intercepts this exact wire value before named-reaction dispatch and resolves
--- it by role: in single-player it unloads gameplay, shows the declared frontend
--- menu and reloads its optional backdrop level; a host ends the session first;
--- a connected client leaves the session.
declare QUIT_TO_MENU_ACTION: "ui.quitToMenu"

--- System reaction (M13 Text Entry): open the engine-shipped on-screen
--- keyboard, a capturing modal that edits the `ui.textEntry` slot. Optional
--- `onCommit` (omitted when nil) names a reaction fired on commit, or is the
--- transaction or player request the commit asks the host for (the on-screen
--- `done` key or hardware Enter); `nav.cancel` closes without firing it. The same
--- `ui.textEntry` slot also receives the hardware-keyboard path's edits. Wraps
--- `showDialog("keyboard", onCommit)`. The optional `target` is a writable
--- String slot the entry is for: the keyboard opens with its text and commit
--- copies the entry into it. Pure: returns a `SystemReactionStep`.
declare function openTextEntry(onCommit: (string | Transaction | PlayerRequest)?, target: Ref<string>?): SystemReactionStep

--- System reaction: push the menu UI tree `tree` onto the modal stack. A
--- v1 alias of `showDialog` (identical push behavior and audience) without
--- `onCommit`.
--- An unknown tree name warns and no-ops at dispatch time. Pure: returns a
--- `SystemReactionStep`, no FFI.
declare function openMenu(tree: string, options: PresentationOptions?): SystemReactionStep

--- System reaction: pop the top UI tree off the modal stack. An empty stack
--- warns and no-ops at dispatch time. Pure: returns a `SystemReactionStep`,
--- no FFI.
declare function closeDialog(): SystemReactionStep

--- System reaction: load a map by catalog id. `id` must match a committed
--- `ModMapEntry.id`; unknown ids warn and no-op at dispatch time. The engine
--- queues the lifecycle load when the reaction fires. Pure: returns a
--- SystemReactionStep.
declare function loadLevel(id: string): SystemReactionStep

--- System reaction: reload the currently-active map source. Uses the
--- retained catalog id for catalog loads or the raw dev path for direct path
--- loads. Runtime no-ops when no level is active. Pure: returns a
--- SystemReactionStep.
declare function restartLevel(): SystemReactionStep

--- System reaction: return to the frontend menu, including its optional
--- declared backdrop level. Navigation outside a session: a host and a
--- connected client refuse it, so end a co-op run with `endSession()` then
--- `returnToFrontend()`. Use `QUIT_TO_MENU_ACTION` for a button that quits to
--- the menu in any role. Pure: returns a SystemReactionStep.
declare function returnToFrontend(): SystemReactionStep

--- System reaction: leave the co-op session. Membership only, never
--- navigates: a connected client closes its connection and lands at the
--- frontend as single-player; a host warns and stays; single-player ignores
--- it. Pure: returns a SystemReactionStep.
declare function leaveSession(): SystemReactionStep

--- System reaction: end the co-op session. Membership only, never navigates:
--- a host closes every client's connection and stays in its level as
--- single-player; a connected client refuses it (it leaves with
--- `leaveSession()`); single-player ignores it. Pure: returns a
--- SystemReactionStep.
declare function endSession(): SystemReactionStep

--- System reaction: host a co-op session from the frontend. A single-player
--- machine at its frontend starts a new hosted run, protected by
--- `session.hostPassword` when it is not empty; pressed while a left level unloads
--- or an ended host's connections close, it waits. Machine-local. Pure:
--- returns a SystemReactionStep.
declare function hostSession(): SystemReactionStep

--- System reaction: join the co-op host at `session.joinAddress` from the
--- frontend, answering its password from `session.joinPassword`. Saves the world
--- and character first, then connects. Machine-local. Pure: returns a
--- SystemReactionStep.
declare function joinSession(): SystemReactionStep

--- System reaction: continue the run in slot `index` (the 1-based `forEach`
--- row of `getGameState().saves.runs`). A save verb, frontend-only: refused
--- with a warning inside a played level and on a connected client.
--- Machine-local. Pure: returns a SystemReactionStep.
declare function continueRun(index: number): SystemReactionStep

--- System reaction: start a new run in slot `index` (1-based `forEach` row) at
--- catalog map `level`, with the selected character as it stands (New Game
--- Plus with an existing character). A save verb, frontend-only.
--- Machine-local. Pure: returns a SystemReactionStep.
declare function newRun(index: number, level: string): SystemReactionStep

--- System reaction: delete the run in slot `index` (1-based `forEach` row),
--- even an unreadable one. A save verb, frontend-only. Machine-local. Pure:
--- returns a SystemReactionStep.
declare function deleteRun(index: number): SystemReactionStep

--- System reaction: select the character in slot `index` (1-based `forEach`
--- row). A save verb, frontend-only. Machine-local. Pure: returns a
--- SystemReactionStep.
declare function selectCharacter(index: number): SystemReactionStep

--- System reaction: create a character in empty slot `index` (1-based
--- `forEach` row), named from `ui.textEntry` when this step fires. A save
--- verb, frontend-only.
--- Machine-local. Pure: returns a SystemReactionStep.
declare function createCharacter(index: number): SystemReactionStep

--- System reaction: delete the character in slot `index` (1-based `forEach`
--- row), even an unreadable one. A save verb, frontend-only. Machine-local.
--- Pure: returns a SystemReactionStep.
declare function deleteCharacter(index: number): SystemReactionStep

--- System reaction: reach checkpoint `name`. The host or single player saves
--- the run at it, then the character and the world file; outside an active run
--- it saves the character and the world file only. The `player_spawn`s with
--- `checkpoint=<name>` form its arrival set. Pure: returns a
--- SystemReactionStep.
declare function checkpoint(name: string): SystemReactionStep

--- System reaction: save the run as it stands, then the character and the
--- world file, without moving where the player returns. The host or single
--- player runs it; outside a played level and on a connected client it changes
--- nothing and warns once. Pure: returns a SystemReactionStep.
declare function saveRun(): SystemReactionStep

--- System reaction (M13 Text Entry): append `text` to the current string
--- value of the writable String slot `slot` at the game-logic stage. Readonly-
--- gated through the same writable-slot gate as `setState` -- a readonly slot
--- warns and stays unchanged; an engine-owned writable slot (e.g. `ui.textEntry`)
--- is valid. Pure: returns a `SystemReactionStep`, no FFI.
declare function appendText(ref: Ref<string>, text: string): SystemReactionStep

--- System reaction (M13 Text Entry): remove the last character -- one
--- Unicode scalar value (char-pop floor: never splits a UTF-8 sequence, but does
--- not segment grapheme clusters) -- from the writable String slot `slot` at the
--- game-logic stage. Empty is a no-op with no warning.
--- Readonly-gated like `setState`. Pure: returns a `SystemReactionStep`, no FFI.
declare function backspaceText(ref: Ref<string>): SystemReactionStep

--- System reaction (M13 Text Entry): empty the writable String slot `slot`
--- at the game-logic stage. Readonly-gated like `setState`. Pure: returns a
--- `SystemReactionStep`, no FFI.
declare function clearText(ref: Ref<string>): SystemReactionStep

-- ---------------------------------------------------------------------------
-- State-store declarations. `defineStore` is special-cased in the typedef
-- generator: per-slot value types live only in the
-- runtime `schema` argument, absent at typedef emission. Luau cannot map schema
-- keys through conditional types, so the returned `state` map preserves readable
-- vs writable capability as a union instead of treating every slot as writable.

export type ScalarStateValue = number | boolean | string
export type NumericArrayStateValue = {number}
export type StateRefKind = "number" | "boolean" | "string" | "enum" | "array"
--- The wire owner a `byPlayer` read or write addresses.
export type OwnerToken = "@impact.source" | "@player" | "@assist.helper" | "@assist.target"
export type OwnerAddressedComputedRef<T> = { slot: string, kind: StateRefKind, owner: OwnerToken, __stateRefValueBrand: T? }
export type OwnerAddressedRef<T> = OwnerAddressedComputedRef<T> & { __writableStateRefBrand: T }
export type ComputedRef<T> = { slot: string, kind: StateRefKind, __stateRefValueBrand: T? }
export type Ref<T> = ComputedRef<T> & { __writableStateRefBrand: T }
--- An engine catalog list: row tables 1..capacity, row `i` holding the refs of slot row `i - 1`. Each row's `present` says whether it holds anything. Render rows with `forEach` from `"postretro/ui"`.
export type StateList<Row> = { [number]: Row }
export type StateRef<T> = ComputedRef<T> | Ref<T>
--- Who `byPlayer` addresses: the impact damager (`impact.source`), a player
--- event's player (`on.player`), or a side of an assist pair expression
--- (`assist.helper`, `assist.target`).
export type PlayerOwner = SourceHandle | PlayerTarget | AssistSide
--- A per-player engine slot. A plain read means the local player (HUD binds,
--- crossings, impact policies), or the evaluated player inside a player-event
--- condition; `byPlayer(on.player)` in a player-event reaction, or
--- `byPlayer(impact.source)` in an impact policy, reads that player's value.
export type PlayerComputedRef<T> = ComputedRef<T> & { byPlayer: (self: PlayerComputedRef<T>, owner: PlayerOwner) -> OwnerAddressedComputedRef<T> }
--- Writable form of `PlayerComputedRef`.
export type PlayerRef<T> = Ref<T> & { byPlayer: (self: PlayerRef<T>, owner: PlayerOwner) -> OwnerAddressedRef<T> }
type StoreComputedRef<T> = ComputedRef<T> & { byPlayer: (self: StoreComputedRef<T>, owner: PlayerOwner) -> OwnerAddressedComputedRef<T> }
--- Something the engine counts for a player. `amount` makes an entry for
--- `gives`, `ifOwned` and a transaction's `cost`, which takes resources and
--- number slots alone: a literal or a Number expression over the player it is
--- read for. On a store slot it exists for `type = "number"` only.
export type Countable = { amount: (self: any, amount: NumberValue) -> AmountEntry }
type StoreRef<T> = Ref<T> & { byPlayer: (self: StoreRef<T>, owner: PlayerOwner) -> OwnerAddressedRef<T> } & Countable

--- One slot inside a `defineStore` schema. Every slot needs `default`.
--- `type = "number"` accepts a finite numeric default plus optional inclusive
--- `range = {min, max}`; `"boolean"` and `"string"` require matching defaults;
--- `"enum"` requires non-empty `values` and a default in that list; `"array"` is
--- a finite-number array. `persist = true` saves a global slot in
--- the world file and a per-owner slot in the character; `persist = "run"`
--- saves a global slot in the current run and is refused on a per-owner slot.
--- On connected clients, `perOwner = true, persist = true` saves the local
--- owner's value every ~60 seconds and on clean exit; it travels via that
--- player's join seed. `readonly` blocks script writes. `perOwner = true` gives each player seat an independent
--- host-side value and permits only omitted `network` or
--- `network = "ownerPrivate"`; `network = "shared"` is for global slots. A mod-owned
--- persisted writable or replicated slot requires a minted
--- `<mod-root>/identity.json` entry; run
--- `postretro mint-identity <mod>` and keep its durable key
--- across renames.
export type StoreSlotSchema = (
  { type: "number", readonly: boolean?, network: "shared"?, perOwner: false?, persist: (boolean | "run")?, accumulate: nil? }
  | { type: "number", readonly: boolean?, network: "ownerPrivate"?, perOwner: true, persist: boolean?, accumulate: nil? }
  | { type: "number", readonly: false?, network: "shared"?, perOwner: false?, persist: (boolean | "run")?, accumulate: (TickParams) -> RuntimeValue }
  | { type: "boolean" | "string" | "enum" | "array", readonly: boolean?, network: "shared"?, perOwner: false?, persist: (boolean | "run")?, accumulate: nil? }
  | { type: "boolean" | "string" | "enum" | "array", readonly: boolean?, network: "ownerPrivate"?, perOwner: true, persist: boolean?, accumulate: nil? }
) & { [string]: any }

--- Plain declaration data returned through `ModManifest.stores`.
export type StoreDeclaration = { namespace: string, schema: { [string]: StoreSlotSchema } }
export type StoreStateRef<T> = StoreComputedRef<T> | StoreRef<T>

--- Frozen store handle whose enumerable keys are its slot refs. Pass it to
--- `defineMod({ stores = { store } })` so the SDK can resolve declaration data.
export type StoreDefinition = {
  [string]: StoreStateRef<any>,
}
--- Luau has no mapped `Omit` type, so this mirrors `ModManifest` while
--- widening only `stores` to accept unresolved store handles.
export type ModManifestInput = {
  name: string,
  id: string,
  version: string,
  render: RenderProfile?,
  movers: MoverDefaults?,
  droppedWieldables: DroppedWieldables?,
  itemSpawns: ItemSpawns?,
  audio: AudioProfile?,
  input: ModInput?,
  switching: SwitchingDescriptor?,
  defaultWeaponPlacement: WeaponPlacementDescriptor?,
  defaultViewmodelMotion: ViewmodelMotionDescriptor?,
  defaultNpcLifeStates: NpcLifeStatesDescriptor?,
  corpses: CorpseBudget?,
  entities: {EntityTypeDescriptor}?,
  factions: {FactionDescriptor}?,
  sentiment: {FactionSentimentDescriptor}?,
  factionSentimentDecay: number?,
  friendlyFire: {FriendlyFireDescriptor}?,
  friendlyFireDefaults: FriendlyFireDefaults?,
  fluids: {FluidDescriptor}?,
  ghostStyles: {GhostStyleDescriptor}?,
  particles: {ParticlesHandle}?,
  surfaces: {SurfaceHandle}?,
  impact: ModImpactDefaults?,
  uiTrees: {ModUiTree}?,
  presentationTemplates: {PresentationTemplate}?,
  presentationOverlays: PresentationOverlays?,
  theme: ThemeTokens?,
  fonts: { [string]: FontFamily }?,
  uiImages: { [string]: string }?,
  loading: ModLoading?,
  maps: {ModMapEntry}?,
  frontend: Frontend?,
  saves: SavesManifest?,
  reactions: {NamedReactionDescriptor}?,
  events: {ImpactEvent}?,
  crossings: {CrossingDescriptor}?,
  triggerEvents: {TriggerEventDescriptor}?,
  triggerPools: {TriggerPoolDescriptor}?,
  playerEvents: {PlayerEventDescriptor}?,
  npcEvents: {NpcEventDescriptor}?,
  stores: {StoreDeclaration | StoreDefinition}?,
  defenseLayers: {DefenseLayer}?,
  damageTypes: {DamageType}?,
  defaultDamageType: DamageType?,
  statuses: {Status}?,
  attackTokens: {AttackToken}?,
  playerRequests: {PlayerRequest}?,
  attackBudgets: { [string]: {AttackToken | AttackTokenRef} }?,
  resources: {Resource}?,
  transactions: {Transaction}?,
}

--- Build a frozen state-store handle. Pure: calling it performs no FFI and
--- changes no engine state. `namespace` prefixes returned refs as
--- `namespace.slotName`; `schema` declares slot names and validation rules.
--- Pass the handle through `defineMod({ stores = { store } })`; `defineMod`
--- resolves declaration data before the manifest crosses the FFI.
declare function defineStore(namespace: string, schema: { [string]: StoreSlotSchema }): StoreDefinition

--- A registered defense layer kind. It crosses the manifest as `{ kind, name }`.
--- `current` and `capacity` read the local player's layer
--- (`player.defense.<name>` and `player.defense.<name>.capacity`); a pawn
--- without the layer reads absent.
export type DefenseLayer = Countable & {
  kind: "defenseLayer",
  name: string,
  current: PlayerComputedRef<number>,
  capacity: PlayerComputedRef<number>,
}
--- How much one raw point of a damage type takes from each pool kind, keyed by
--- layer name or `health`: a multiplier in [0, 64] or, on a layer only, `"bypass"`.
export type DamageTypeMatrix = { [string]: number | "bypass" }
--- A registered damage type. It crosses the manifest as `{ kind, name }`.
export type DamageType = { kind: "damageType", name: string }
--- `.damage` options: `type` is a registered damage-type handle; any other key
--- drops the reaction at install.
export type DamageOptions = { type: DamageType? }
--- Declare a defense layer kind. Luau passes the name explicitly. Register it
--- with `defineMod({ defenseLayers = { layer } })`. `options` is reserved.
declare function defineDefenseLayer(name: string, options: {}?): DefenseLayer
export type ResourceRefillOptions = {
  perSecond: NumberValue,
  delayMs: NumberValue?,
}
--- Options for `defineResource`: `max` defaults to 250 (1..=16,777,216);
--- `refill` is optional. An expression in either reads stores, the player's own
--- per-owner slots among them, but no engine `player.*` slot.
export type ResourceOptions = {
  max: NumberValue?,
  refill: ResourceRefillOptions?,
}
--- An engine grant, as `amount` builds it on `player.health`, a resource, a
--- defense layer or a number store slot. A slot must be writable, have a
--- `range`, and be `perOwner = true` or `network = "shared"`.
export type AmountEntry =
  { kind: "health", amount: NumberValue }
  | { kind: "resource", resource: Resource, amount: NumberValue }
  | { kind: "layer", layer: DefenseLayer, amount: NumberValue }
  | { kind: "slot", slot: string, amount: NumberValue }
--- One entry of a `gives` list: an `amount` grant, or a weapon's `defineEntity`
--- value by itself, which gives a fresh one into a free slot, or the weapon's
--- `ifOwned` list to a player who has one.
export type GiveEntry = AmountEntry | WeaponEntityDescriptor
export type Resource = Countable & {
  kind: "resource",
  name: string,
  current: PlayerComputedRef<number>,
  max: PlayerComputedRef<number>,
}
--- Declare a carried resource. Luau passes the name explicitly. Register it
--- with `defineMod({ resources = { resource } })`.
declare function defineResource(name: string, options: ResourceOptions?): Resource
--- What a `defineTransaction` sells and for how much.
export type TransactionOptions = {
  --- What the player pays: `amount` of resources and number slots, each once.
  --- Health and a defense layer have the same entry type, and fail load here.
  --- A literal is above zero, and whole for a resource; an expression's
  --- fraction rounds up there, zero is free, and one below zero refuses the
  --- sale. A slot pays only down to the bottom of its range. Optional; defaults
  --- to free.
  cost: {AmountEntry}?,
  --- What it gives, in list order, each up to its limit: the same entries as a
  --- touchable's `gives`, and at least one.
  gives: {GiveEntry},
  --- A Bool expression over the player who pays that must hold. Optional.
  when: BoolValue?,
  --- Who gets what `gives` lists. Optional; defaults to `taker`, who is the one
  --- who pays. With `everyone` one player pays and every player gets it, a
  --- weapon each.
  credits: Credits?,
}
--- A registered transaction. It crosses the manifest as `{ kind, name }`.
export type Transaction = { kind: "transaction", name: string }
--- Declare what a player pays and what they get, for a button, a vending
--- machine or a paid door to share. All of it happens or none: it is refused,
--- and costs nothing, when they are short of any part of `cost`, when nothing
--- in `gives` would change a credited player, or when `when` is false. Luau
--- passes the name explicitly. Register it with
--- `defineMod({ transactions = { transaction } })`.
declare function defineTransaction(name: string, options: TransactionOptions): Transaction
--- Declare a damage type by its matrix. Luau passes the name explicitly.
--- Register it with `defineMod({ damageTypes = { type } })`. `options` is reserved.
declare function defineDamageType(name: string, matrix: DamageTypeMatrix, options: {}?): DamageType
--- One value for every particle, or a `{ min, max }` pair each particle draws its own from, evenly.
export type ParticleRange = number | {number}
--- Red, green and blue, each from 0 to 1000. White is `{ 1, 1, 1 }`.
export type ParticleColor = {number}
--- One layer of an effect: the particles it throws, how they move and how they look. It needs a `burst`, a `rate` above 0, or both. An omitted number is 0 unless its field says otherwise. Each number has a generous limit; past it the effect is dropped with a warning that names the limit. An `...OverLifetime` curve is 1 to 256 values sampled evenly from birth to death, each multiplying the field it names.
export type ParticleLayer = {
  --- `"additive"` adds its light and never hides what is behind it: sparks, fire, dust. `"cutout"` covers, cut at half alpha: blood, chips, debris.
  blend: "additive" | "cutout",
  --- Sprite collection: a folder under `textures/`, at any depth, holding one frame or many. `"gore/blood_drop"` reads `textures/gore/blood_drop/blood_drop_00.png` and on.
  sprite: string,
  --- How long a particle lives, in milliseconds. Above 0, at most 600000.
  lifetimeMs: ParticleRange,
  --- How many particles leave at once when the delay ends: a whole number, or a `{ min, max }` pair drawn once for each throw or emitter.
  burst: ParticleRange?,
  --- How many particles leave each second from the end of the delay.
  rate: number?,
  --- Holds the whole layer back this many milliseconds. A `{ min, max }` pair is drawn once for each throw or emitter.
  delayMs: ParticleRange?,
  --- Ends `rate` this many milliseconds after the delay. Above 0. Omitted, an emitter's `rate` runs on, and a thrown effect's `rate` is skipped with a warning.
  durationMs: number?,
  --- Starts particles across a sphere or a box about the source, filled evenly, in metres. `radius` is the sphere's; `box` is full side lengths along x, y and z. Omitted: a point.
  spawnArea: ({ radius: number } | { box: {number} })?,
  --- The middle of the cone particles leave in. `"normal"`, the default, is the source's way out: a surface's normal, the top of an emitter's entity, the back of a projectile. `"up"` is the world's. `"shot"` carries on along the shot and `"reflect"` bounces off as it would; with no shot, both are `"normal"`. A non-zero `{ x, y, z }` vector follows the axes of the emitter's entity, or the world's for a throw or a trail.
  direction: ("normal" | "up" | "shot" | "reflect" | {number})?,
  --- Half-angle of that cone, in degrees, from 0 to 180. 180 is every way.
  spreadDegrees: number?,
  --- Starting speed, in metres per second. At least 0.
  speed: ParticleRange?,
  --- Share of the source's own velocity a particle leaves with: 1 is all of it.
  inheritVelocity: number?,
  --- Multiplies gravity: 1 falls normally, 0 floats, a negative value rises.
  gravityScale: ParticleRange?,
  --- How fast it slows, per second: 1 leaves about a third of its speed after a second. At least 0.
  drag: ParticleRange?,
  --- What a particle does where it meets the world: `"die"`, `"stick"` for the rest of its life, or `{ bounce = share }`, the share of its speed it keeps, from 0 to 1. Omitted, it passes through.
  collide: ("die" | "stick" | { bounce: number })?,
  --- Metres across. Above 0. Omitted, the art's own size.
  size: ParticleRange?,
  --- Multiplies `size`. Omitted: flat.
  sizeOverLifetime: {number}?,
  --- Starting turn, in degrees. A streak ignores it.
  rotationDegrees: ParticleRange?,
  --- Turn rate, in degrees per second. A negative value turns the other way; a streak ignores it.
  spinDegreesPerSecond: ParticleRange?,
  --- Draws a particle as a streak along its travel, as long as it goes in this many milliseconds. The top of the art leads and the rest trails behind.
  stretchMs: number?,
  --- Which of its sprite's frames a particle shows: all once over its life (`"overLifetime"`, the default), one drawn at spawn (`"random"`), or each in turn, looping, at `fps` a second, above 0 and at most 1000.
  frames: ("overLifetime" | "random" | { fps: number })?,
  --- Tints the art. Two colours give each particle one shade between them. Omitted: white.
  color: (ParticleColor | {ParticleColor})?,
  --- Multiplies `color`. Omitted: flat.
  colorOverLifetime: {ParticleColor}?,
  --- Share of the sprite drawn, from 0 to 1. Particles lose whole pixels as it falls. Omitted: all of it.
  opacityOverLifetime: {number}?,
  --- Light of its own, as a multiple of its colour. At least 0; 0 is lit by the level alone.
  emissive: ParticleRange?,
  --- Multiplies `emissive`. Omitted: flat.
  emissiveOverLifetime: {number}?,
  --- How far an additive layer brightens toward a light behind it, from 0 (evenly) to 100, on fog's scale. Omitted: the engine's tuned value.
  scatterBias: number?,
  --- Whether particles keep to the world's pixel grid, turn and grow in steps, and fade by whole pixels. Default: `true`.
  pixelLook: boolean?,
}
--- A particle effect from `defineParticles`, or one of `defaultParticles`.
--- Frozen, its `layers` included: `table.clone` a layer to change it.
export type ParticlesHandle = { kind: "particles", name: string, layers: {ParticleLayer} }
--- The engine's own effects, named `@postretro.sparks` and so on.
export type DefaultParticles = {
  sparks: ParticlesHandle,
  dust: ParticlesHandle,
  chips: ParticlesHandle,
  blood: ParticlesHandle,
}
--- One answer to a hit: the effect to throw, or `false` for none.
export type ImpactResponse = { particles: ParticlesHandle | false }
--- How a surface or a body answers a hit. `byDamageType` rows are keyed by
--- damage type name, as `resist` is, and answer that type alone; a type with no
--- row takes the block's own `particles`. A row naming an unregistered type is
--- dropped with a warning.
export type ImpactBlock = {
  particles: ParticlesHandle | false,
  byDamageType: { [string]: ImpactResponse }?,
}
--- What a weapon's shots do to the effect their target throws: `add` throws one
--- beside it, on every target; `replace` throws one instead of it, a
--- `byDamageType` row's included.
export type WeaponImpact = { particles: { add: ParticlesHandle } | { replace: ParticlesHandle } }
--- The mod's answers for targets that name none of their own: `surface` for a
--- texture no surface claims, `body` for a body without `health.impact`. An
--- omitted one keeps the engine's, dust and blood.
export type ModImpactDefaults = { surface: ImpactBlock?, body: ImpactBlock? }
--- What `defineSurface` takes. `textures`: how the names of the textures it
--- covers start, collection folder dropped and letter case ignored; at least
--- one. `impact`: how it answers a hit.
export type SurfaceDeclaration = { textures: {string}, impact: ImpactBlock }
--- A declared surface.
export type SurfaceHandle = { kind: "surface", name: string, textures: {string}, impact: ImpactBlock }
--- Declare a particle effect: 1 to 64 layers thrown together. List it in
--- `defineMod({ particles = { effect } })`, then name it in an `impact` block, an
--- `emitter` component, a projectile's `trail` or a status's `presentation`, or
--- by its name in a map emitter's `particles` key. A name starting `@postretro.`
--- is the engine's and is refused. A malformed layer drops the whole effect with
--- a warning naming its key path. Copy an effect's `layers` to build another.
declare function defineParticles(name: string, layers: {ParticleLayer}): ParticlesHandle
--- The engine's own effects, which every mod has and none lists. Refer to one,
--- or copy its `layers` into an effect of your own; the art is grey and takes
--- its hue from `color`.
declare defaultParticles: DefaultParticles
--- Declare a surface: the textures it covers and how it answers a hit. List it
--- in `defineMod({ surfaces = { surface } })`. A texture belongs to the surface
--- whose entry is the longest start of its name; a mod's beats the engine's at
--- equal length. A malformed surface is dropped with a warning naming its key
--- path.
declare function defineSurface(name: string, declaration: SurfaceDeclaration): SurfaceHandle
--- Options for `spawnParticles`. `at` is `on.emitter`, where the reaction's
--- event happened, and required; `audience` picks who sees the throw, as it does
--- for `playSound`.
export type SpawnParticlesOptions = { at: EmitterTarget, audience: PresentationAudience? }
--- Throw `effect` once where the reaction's event happened: `at = on.emitter`,
--- which is required. A shot's `impact` event throws at each contact. A system
--- reaction: a body on its own, or a step in a sequence or array body. Without
--- `audience` it reaches whoever `playSound` would. A source that publishes no
--- emitter skips it with a warning.
declare function spawnParticles(effect: ParticlesHandle, options: SpawnParticlesOptions): SystemReactionStep
--- How a repeat application by the same applier changes its instance:
--- `"refresh"` resets time left; `"stack"` adds one stack up to `maxStacks`.
export type StatusStacking = "refresh" | "stack"
--- What a status shows on each afflicted entity, on every machine: a `particles`
--- effect thrown from the middle of its body while the status is live (never on
--- the local player's own pawn), and a one-shot `tickSound` every `tickMs`. Its
--- `burst` leaves once, as the status starts.
export type StatusPresentation = { particles: ParticlesHandle?, tickSound: string? }
--- A status's literal parameters. `damage` in [0, 1e6] per tick per stack (0
--- is a marker); `type` a registered damage type; `tickMs` in [1, 60000];
--- `durationMs` in [`tickMs`, 600000], omitted to last until cleared;
--- `maxStacks` a whole number in [1, 64], default 1.
export type StatusOptions = {
  damage: number,
  type: DamageType?,
  tickMs: number,
  durationMs: number?,
  stacking: StatusStacking?,
  maxStacks: number?,
  presentation: StatusPresentation?,
}
--- A registered status kind. It crosses the manifest as `{ kind, name }`.
--- `active` reads whether the local player carries it; it has no `byPlayer`.
export type Status = { kind: "status", name: string, active: ComputedRef<boolean> }
--- Declare a status kind. Luau passes the name explicitly. Register it with
--- `defineMod({ statuses = { status } })`.
declare function defineStatus(name: string, options: StatusOptions): Status
--- Something a player may ask the host for. It crosses the manifest as
--- `{ kind, name }`.
export type PlayerRequest = { kind: "playerRequest", name: string }
--- Declare something a player may ask for from a button or a text entry: name
--- it in `onPress` or `onCommit`, or in `fire(request)` among the steps a press
--- runs. Nothing happens until an event hears it, as
--- `players():on(requested(request), { ... })`. Luau passes the name explicitly.
--- Register it with `defineMod({ playerRequests = { request } })`.
declare function definePlayerRequest(name: string): PlayerRequest
--- A token's default budget on one target. `limit`: how much of it may be
--- drawn on one target at once, an integer of at least 1 (default 3).
--- `refreshMs`: how long a spent draw stays counted after its turn ends, a
--- finite number of at least 0 (default 0).
export type AttackTokenBudget = { limit: number?, refreshMs: number? }
--- Fields a token reference carries: `cost` in an attack's `draws` (an integer
--- of at least 1, default 1); `limit` and `refreshMs` in an `attackBudgets`
--- profile. A field in the other place rejects load.
export type AttackTokenFields = { cost: number?, limit: number?, refreshMs: number? }
--- A registered attack token. It crosses the manifest as `{ kind, name }`; its
--- budget rides the declaration `defineMod` resolves. `token:with({ ... })`
--- builds a reference carrying fields.
export type AttackToken = {
  kind: "attackToken",
  name: string,
  with: (self: AttackToken, fields: AttackTokenFields) -> AttackTokenRef,
}
--- A token reference with fields, built by `token:with({ ... })`.
export type AttackTokenRef = { token: AttackToken, cost: number?, limit: number?, refreshMs: number? }
--- The SDK's attack token at the default budget: what an attack without
--- `draws` draws. Every mod has it and never lists it in `attackTokens`; a
--- profile may override it.
declare defaultToken: AttackToken
--- The engine's own fists: 15 damage at 2 m, one short punch. Every mod has it
--- and never lists it in `entities`. What `inventory.quickMelee` swings when
--- omitted.
declare fists: WeaponEntityDescriptor
--- Declare an attack token by its default budget. Luau passes the name
--- explicitly. Register it with `defineMod({ attackTokens = { token } })`.
declare function defineAttackToken(name: string, budget: AttackTokenBudget?): AttackToken

--- A stance's options: the pose an enemy rests in before the attacks that
--- begin in it. `animation` names one of the archetype's animation states;
--- `sound` is a sound key played once per pose entry; `stance` is reserved:
--- it rejects load until crouching enemies are supported; `holdMs` bounds how
--- long the pose holds before a strike releases, one value or `{ min, max }`;
--- `breakOn` leaves the pose for the sibling activity `to` once `damage` has
--- landed in it.
export type StanceOptions = {
  animation: string,
  sound: string?,
  stance: ("stand" | "crouch")?,
  holdMs: (number | {number})?,
  breakOn: { damage: number, to: string }?,
}
--- A stance handle from `defineStance`. It crosses as `{ kind, name, ...options }`,
--- nested in each attack that names it.
export type Stance = { kind: "stance", name: string } & StanceOptions
--- An attack's release: its own animation state, an optional `ms` that only
--- holds it longer, the clip event `at` it fires at, or a list of them, `hit`
--- when omitted (`false` fires on entry; an event with an `end` is a melee
--- swing's window; each event of a list, in the order the clip plays them,
--- starts the strike anew, so one body can be hit once at each, under one
--- turn), an optional `motion` and `speed` multiplier replacing the planted hold
--- (`"leap"` fixes a landing spot the attack's standoff short of the target on
--- entry (or on the first tick with a target) and arrives there by the clip
--- moment, `speed` capping its pace; the spot is ground the enemy's own
--- `slopes` climb, and with no route to it the enemy stands; it never re-aims,
--- so a target that moves off the spot is missed, and it needs a moment, so
--- not `at = false`, a list of more than one event or a `["repeat"]` above 1),
--- and `["repeat"]` (a Luau keyword, so the key is quoted): how many passes of
--- its clip it plays back to back, striking at `at` on each, a whole number from
--- 1 to 8 (default 1).
--- A repeating release plays a looping state, stands still, never fires on
--- entry, and needs a `recover` with its own animation; one turn and one
--- cooldown cover every pass.
export type AttackRelease = {
  animation: string,
  ms: number?,
  at: (string | {string} | false)?,
  motion: ("hold" | "chaseTarget" | "strafe" | "reposition" | "leap")?,
  speed: number?,
  ["repeat"]: number?,
}
--- An attack's recovery after its strike: an animation state and an optional duration.
export type AttackRecover = { animation: string, ms: number? }
--- What `defineAttack` declares: the engine's attack fields plus the stance it
--- begins in (`beginningStance`), the stance it rests in afterwards
--- (`endingStance`, defaulting to the beginning), and its `release` and `recover`.
export type AttackDeclaration = AttackParams & {
  beginningStance: Stance?,
  endingStance: Stance?,
  release: AttackRelease?,
  recover: AttackRecover?,
}
--- An attack handle from `defineAttack`. It crosses as `{ kind, name, ...declaration }`;
--- load-time lowering resolves it to the attack's name. Pass it wherever an
--- attack is meant: `action = { attack = slam }`, `attackTurn`, a behavior's
--- `attacks` list, `attackTurnFree`, `attackTurnHeld`.
export type Attack = { kind: "attack", name: string } & AttackDeclaration
--- Declare an attack. Luau passes the name explicitly. A behavior that
--- references the handle has the attack; no separate registration.
declare function defineAttack(name: string, declaration: AttackDeclaration): Attack
--- Declare a stance. Luau passes the name explicitly.
declare function defineStance(name: string, options: StanceOptions): Stance

--- What `defineAttackMode` declares: a configuration a weapon offers. Every
--- field is optional; an omitted one falls back to the listing weapon's own
--- value. Any other key rejects load. `label` is the HUD label (the mode's
--- name when omitted); `primary` replaces the weapon's primary action;
--- `secondary` replaces its whole secondary lane with an activation or an
--- alt-fire route from `attackMode.cycle()` or `attackMode.select(mode)`;
--- `rangeScale` (finite, > 0) multiplies the weapon's `range` beneath every
--- step's range scale; `damageType` is a handle
--- `defineMod({ damageTypes })` registers; `projectile` makes every shot a
--- projectile on a one-pellet weapon; `splash` needs projectile shots;
--- `clips` is the pose the weapon rests in while the mode is applied, its own
--- idle when omitted.
export type AttackModeDeclaration = {
  label: string?,
  primary: WeaponActivationDescriptor?,
  secondary: (WeaponActivationDescriptor | AttackModeRoute)?,
  rangeScale: number?,
  damageType: DamageType?,
  projectile: ProjectileDescriptor?,
  splash: SplashDescriptor?,
  clips: AttackModeClips?,
}
--- An attack mode's own idle pose, in the shapes a weapon's `clips` takes:
--- `view` is a clip of the weapon's own `viewmodel` and does nothing without
--- one; `body` is a state of the wielder's `mesh.animations`. Any other
--- action rejects load.
export type AttackModeClips = {
  view: { idle: ViewClipEntry? }?,
  body: { idle: BodyClipEntry? }?,
}
--- An attack-mode handle from `defineAttackMode`. Its name is its identity
--- game-wide: two declarations of one name are one mode when equal and fail
--- load when they differ. It crosses as `{ kind, name, ...declaration }`.
--- Pass it in a weapon's `modes`, as its `defaultMode`, to
--- `attackMode.select` and as an attack's `mode`.
export type AttackMode = { kind: "attackMode", name: string } & AttackModeDeclaration
--- An alt-fire route in place of a secondary activation, built by
--- `attackMode.cycle()` or `attackMode.select(mode)`. A `cycle()` route, or
--- a `select(mode)` naming a listed mode, installs inert on a weapon listing
--- fewer than two modes; a `select` naming an unlisted mode fails load.
export type AttackModeRoute =
  { kind: "attackModeRoute", route: "cycle" }
  | { kind: "attackModeRoute", route: "select", mode: AttackMode }
--- The alt-fire routes a weapon's or mode's `secondary` takes: `cycle()`
--- applies the next listed mode, wrapping; `select(mode)` applies `mode`,
--- which the weapon must list. `is(mode)` tests whether the player's active
--- weapon is in `mode`: the evaluated player in a player-event condition, this
--- machine's player in a local read. False with an empty hand or a weapon
--- listing no modes. A condition naming a mode no weapon lists does not
--- install, and the log names the mode.
export type AttackModeRoutes = {
  cycle: () -> AttackModeRoute,
  select: (mode: AttackMode) -> AttackModeRoute,
  is: (mode: AttackMode) -> BoolRef,
}
--- Alt-fire routes: `secondary = attackMode.cycle()` or
--- `secondary = attackMode.select(mode)`; `attackMode.is(mode)` in a condition.
declare attackMode: AttackModeRoutes
--- Declare an attack mode. Luau passes the name explicitly: nonempty ASCII of
--- at most 64 bytes in `[A-Za-z0-9_.:-]`. A weapon that lists the handle in
--- `modes` offers the mode; no separate registration.
declare function defineAttackMode(name: string, declaration: AttackModeDeclaration): AttackMode

--- A strike handle from `defineStrike`. It crosses as
--- `{ kind, name, ...options }`. List it in the `steps` of a melee weapon's
--- action; one handle may stand in many places, and two strikes may share a
--- name.
export type Strike = { kind: "strike", name: string } & StrikeOptions
--- Declare a strike, one swing of a melee weapon or of an enemy's `strike`
--- attack. Luau passes the name explicitly; it labels the strike in messages.
declare function defineStrike(name: string, options: StrikeOptions): Strike

--- Lift a number or boolean state ref into the fluent impact-expression algebra.
declare read: ((ref: StateRef<number>) -> NumberRef) & ((ref: StateRef<boolean>) -> BoolRef)
--- Lift raw `runtime.*` output into the fluent impact-expression algebra.
declare fromRuntime: RuntimeExpressionRefs
--- Build an absolute number-store write. An owner-addressed ref lowers to an
--- `@impact.source` command.
declare function set(ref: Ref<number> | OwnerAddressedRef<number>, value: NumberValue): Effect
--- Build a read-modify-write; `cur` is read during impact plan phase before
--- effects apply. Owner-addressed reads resolve the live per-seat map, not a
--- frozen snapshot.
declare function update(ref: Ref<number> | OwnerAddressedRef<number>, build: (cur: NumberRef) -> NumberValue): Effect
--- Build a deferred impact-effect group guarded by a Bool expression.
declare function when(cond: BoolRef, effects: {Effect}): GatedEffect
--- System reaction: write a literal, fluent or runtime value to a writable
--- state ref at the game-logic stage. Literals use the normal readonly-gated
--- coercion and range path. A fluent value (`read(...)` and its operators,
--- `byPlayer(on.player)` reads in a player-event reaction included) or a raw
--- runtime value binds once at level install. Known Number and Boolean
--- slots, including readonly slots, project as inputs. The output target must
--- be writable; unknown or nonprojectable inputs and readonly targets reject
--- the IR before the reaction can fire. A `byPlayer` ref errors: write a
--- per-owner slot with `on.player:addSlot`. Pure: returns a
--- `SystemReactionStep`, no FFI.
declare function updateState<T>(ref: Ref<T>, value: T | RuntimeValue | NumberRef | BoolRef): SystemReactionStep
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
--- The helper and target of an assist pair, for `assistable.radius` and
--- `assistable.holdMs` expressions.
declare assist: Assist

-- ---------------------------------------------------------------------------
-- UI theme helpers. `defineTheme` accepts nested singular token groups and
-- returns the manifest-compatible flat token maps consumed by Rust.

--- Linear RGBA color token value. Components are in display-linear 0-1 space;
--- alpha is the fourth element.
export type ThemeColorValue = {number}
export type ThemeTokenTree<Leaf> = { [string]: Leaf | ThemeTokenTree<Leaf> }
--- A theme's text shadow: a crisp outline, a blurred shadow, or both. Lengths are
--- logical px. `color` is linear RGBA and tints both parts. `outline` is the
--- outline's width, 0 to 8. `blur` is the blurred shadow's radius, 0 to 32, as in
--- CSS. `offset` moves the blurred shadow by `{x, y}`, each -32 to 32, and leaves
--- the outline. `strength` multiplies the blurred shadow's darkness, 0 to 4.
--- Omitted, `strength` means 1 and the others 0.
export type ThemeTextShadow = { color: ThemeColorValue, outline: number?, blur: number?, offset: {number}?, strength: number? }
--- Nested singular token groups accepted by `defineTheme`.
export type ThemeDefinition = {
  color: ThemeTokenTree<ThemeColorValue>?,
  font: ThemeTokenTree<string>?,
  --- Font weight tokens: whole numbers from 1 to 1000. `regular` (engine default
  --- 400) draws all text that names no weight; `strong` (700) is the shared name
  --- for emphasis.
  fontWeight: ThemeTokenTree<number>?,
  spacing: ThemeTokenTree<number>?,
  --- Text shadow tokens. `default` is the shadow of text with no filled container
  --- above it; a theme that omits it keeps the engine's (black at 0.9, `outline`
  --- 1, `blur` 4, `strength` 1.6). A table with a `color` is a shadow and one
  --- without is a group, so no token or group may be named `color`. No token may
  --- be named `none`.
  textShadow: ThemeTokenTree<ThemeTextShadow>?,
}
--- Runtime-authenticated SDK token records. These Luau aliases are structural
--- for type checking only; widget/layout factories accept only records produced
--- by `getDesignTokens(theme)`.
export type ColorToken = { __postretroToken: "color", token: string }
export type FontToken = { __postretroToken: "font", token: string }
export type FontWeightToken = { __postretroToken: "fontWeight", token: string }
export type SpacingToken = { __postretroToken: "spacing", token: string }
export type TextShadowToken = { __postretroToken: "textShadow", token: string }
--- Luau cannot express the exact nested token shape derived from a concrete
--- `defineTheme` argument. This open tree preserves token category safety while
--- runtime `getDesignTokens` remains authoritative for which paths exist.
export type DesignTokenTree<Token> = Token & { [string]: DesignTokenTree<Token> }
export type DesignTokens = {
  color: DesignTokenTree<ColorToken>,
  font: DesignTokenTree<FontToken>,
  fontWeight: DesignTokenTree<FontWeightToken>,
  spacing: DesignTokenTree<SpacingToken>,
  textShadow: DesignTokenTree<TextShadowToken>,
}
--- Manifest-compatible flat theme maps returned from `defineTheme`.
export type DefinedTheme = {
  colors: { [string]: ThemeColorValue },
  fonts: { [string]: string },
  --- Present only when the theme declares a `fontWeight` group.
  fontWeights: { [string]: number }?,
  spacing: { [string]: number },
  --- Present only when the theme declares a `textShadow` group.
  textShadows: { [string]: ThemeTextShadow }?,
}
declare function defineTheme(theme: ThemeDefinition): DefinedTheme
declare function getDesignTokens(theme: DefinedTheme): DesignTokens

-- ---------------------------------------------------------------------------
-- Interactive UI widget descriptors (M13 Goal F, Task 4). Authored as data in a
-- UI tree descriptor; the engine builds the retained tree from them. These
-- type-only aliases pin the wire shape (camelCase, internally tagged on `kind`).

--- The type of every user-facing text string a widget displays. A single alias
--- (`= string` today) so a future localization scheme -- message keys, ICU
--- handles -- is one edit, not a sweep across every text prop.
export type LocalizedText = string

--- A widget color slot: either an inline linear-RGBA tuple `{r, g, b, a}` or a
--- color token from `getDesignTokens(theme)`.
export type WidgetColor = {number} | ColorToken

--- A widget's own text shadow. The fields are those of `ThemeTextShadow`, and
--- `color` also takes a color token.
export type TextShadow = { color: WidgetColor, outline: number?, blur: number?, offset: {number}?, strength: number? }
--- The shadow of a widget's text: a `textShadow` token from
--- `getDesignTokens(theme)`, a shadow table, or `"none"`. Prefer a token: a theme
--- cannot restyle a table. Omitted, text with no filled container above it draws
--- the theme's `default` shadow, and text on a fill draws none.
export type TextShadowProp = TextShadowToken | TextShadow | "none"

--- A numeric state bind descriptor shared by low-level `slider`/`bar` wire
--- shapes: a dotted slot name plus an optional number tween. Most authors should
--- call `bindState(ref, options)` instead of constructing this manually.
export type SliderBind = { slot: string, tween: { durationMs: number, easing: string, from: number? }? }

--- Continuous value-to-style map. Text and panel widgets normalize their rendered
--- numeric value by `max`; bars evaluate their displayed fill fraction, so health
--- bands usually use `max = 1.0`. Entries are checked in order; the first `upTo`
--- threshold that contains the normalized value wins, and a trailing entry
--- without `upTo` is the default band.
export type WidgetStyleRanges = { max: number, entries: { upTo: number?, color: WidgetColor?, pulse: { periodMs: number }?, flash: { durationMs: number }? } }

-- ---------------------------------------------------------------------------
-- UI widget / layout / tree / state factories (M13 G1a). Pure builders are
-- available through `require("postretro/ui")`: each returns the camelCase wire
-- descriptor for the `postretro-ui` descriptor contract and errors with a
-- field-named message on invalid props. Source of truth: sdk/lib/ui/{widgets,
-- layout,tree,state}.luau plus scripting-core typedef templates. Containers and
-- `Tree` take `children`/`root` as a POSITIONAL second argument
-- (Compose/SwiftUI lineage), not a prop.

--- A spacing slot for gaps and padding: either an inline logical-pixel number or
--- a spacing token from `getDesignTokens(theme)`. Theme spacing affects styling/layout rhythm,
--- not anchored tree placement.
export type WidgetSpacing = number | SpacingToken
--- Cross-axis alignment inside a stack/grid. Valid values: `"start"`, `"center"`,
--- `"end"`, `"stretch"`.
export type WidgetAlign = "start" | "center" | "end" | "stretch"
--- Easing curve for a UI presentation tween. Valid values: `"linear"`,
--- `"easeIn"`, `"easeOut"`, `"easeInOut"`. Tweens change renderer-local display
--- state only.
export type WidgetEasing = "linear" | "easeIn" | "easeOut" | "easeInOut"
--- Number-shape value tween for text, slider, bar, and Ring scalar binds. `durationMs` is
--- milliseconds; optional `from` seeds the first displayed value before normal
--- retargeting takes over.
export type NumberTween = { durationMs: number, easing: WidgetEasing, from: number? }
--- Color-shape value tween for panel binds. `from` is an optional initial RGBA
--- tuple; later target changes retween from the current displayed color.
export type ColorTween = { durationMs: number, easing: WidgetEasing, from: {number}? }
--- A presentation-local bind reference produced by
--- `ui.createLocalState(...).cells.<name>:get()`. It resolves inside the nearest
--- declaring `localState` scope, not the engine state store.
export type LocalBindRef = { ["local"]: string }
--- A producer-stamped scalar available only during passive presentation layout.
export type FactBindRef = { fact: string }
--- A scalar comparand for UI visibility/selection predicates: number, boolean,
--- or string. Arrays are intentionally excluded from equality predicates.
export type PredicateValue = number | boolean | string
--- The ordered relation a numeric predicate tests: `"greaterThan"`, `"lessThan"`,
--- `"atLeast"` (>=), `"atMost"` (<=).
export type PredicateCompareOp = "greaterThan" | "lessThan" | "atLeast" | "atMost"
--- A numeric comparison against a Number source. Built by `stateCompare`.
export type PredicateCompare = { op: PredicateCompareOp, value: number }
--- A reactive condition used by `visibleWhen`, `selected`, and `checked`:
--- an `equals` comparand or a numeric `compare`, never both.
--- Stamped facts are accepted only inside `definePresentationTemplate`; ordinary
--- UI trees reject them during manifest validation.
export type Predicate = (ComputedRef<PredicateValue> | LocalBindRef | FactBindRef) & { equals: PredicateValue?, compare: PredicateCompare? }
--- A Bool expression, which stands wherever a `Predicate` does.
export type BoolExpression = BoolRef | RuntimeValue
--- A Number expression: a value a widget shows.
export type NumberExpression = NumberRef | RuntimeValue
--- What a widget condition takes: a `Predicate`, or a Bool expression such as
--- `read(shells.current):ge(read(shells.max))`. A per-player slot in an
--- expression reads this player's own value, and one that reads a value not
--- there yet is false. An expression that reads an unknown slot fails its
--- tree's load. Presentation templates take no expressions.
export type WidgetCondition = Predicate | BoolExpression
--- Accessibility role override. Valid values: `"tab"`, `"tablist"`,
--- `"checkbox"`, `"radio"`, `"listitem"`, `"button"`, `"slider"`,
--- `"progressbar"`, `"image"`, `"group"`, `"none"`. Omit to use the widget's
--- implicit role.
export type WidgetRole = "tab" | "tablist" | "checkbox" | "radio" | "listitem" | "button" | "slider" | "progressbar" | "image" | "group" | "none"
--- Live-region announcement urgency. Valid values: `"polite"` (default,
--- interrupt less) and `"assertive"` (interrupt sooner).
export type AnnouncePriority = "polite" | "assertive"
--- State binding for a `Text` widget. Stamped facts are accepted only inside
--- `definePresentationTemplate`; ordinary UI trees reject them during manifest
--- validation. `format` is a one-placeholder string such as `"HP {}"`. A Number
--- expression works too; copy a raw `runtime.*` node to add the options to it.
export type TextBindProp = NumberRef | (ComputedRef<ScalarStateValue> | LocalBindRef | FactBindRef | RuntimeValue) & { format: string?, decimalPlaces: number?, tween: NumberTween? }
--- State binding for a `Panel` fill color. The source resolves to a numeric RGBA
--- array; `tween` eases the displayed color and never writes back to state.
export type PanelBindProp = (ComputedRef<NumericArrayStateValue> | LocalBindRef) & { tween: ColorTween? }
--- State binding for a writable numeric `Slider`. Engine refs must be writable;
--- a local cell is display-only. The optional number tween controls displayed
--- thumb movement only.
export type SliderBindProp = (Ref<number> | LocalBindRef) & { tween: NumberTween? }
--- One band in a `styleRanges` map. `upTo` is an inclusive normalized threshold;
--- omit it on the final entry to make that entry the default band. `color`,
--- `pulse`, and `flash` affect the rendered style, not authoritative state.
export type StyleRangeEntry = { upTo: number?, color: WidgetColor?, pulse: { periodMs: number }?, flash: { durationMs: number }? }
--- Continuous value-to-style map for text, panel, and bar widgets. Values are
--- normalized by `max`; entries are evaluated in order, and bars commonly use
--- `max = 1.0` because they style their displayed fill fraction.
export type StyleRangesProp = { max: number, entries: {StyleRangeEntry} }
--- 9-slice border descriptor. `texture` names a UI image; `slice` is
--- `{left, top, right, bottom}` in texture pixels; `tint` multiplies every
--- texel. `scale` is layout pixels per texture pixel, default 1.
--- `drawCenter = false` skips the texture's middle region so `fill` shows.
export type BorderProp = { texture: string, slice: {number}, tint: WidgetColor, scale: number?, drawCenter: boolean? }
--- Per-direction focus-neighbor overrides. Each set direction names the widget id
--- focus should jump to, bypassing automatic spatial/linear focus search for
--- that direction.
export type FocusNeighborsProp = { up: string?, down: string?, left: string?, right: string? }
--- Hold-to-repeat timing in milliseconds. Used by repeatable buttons and
--- container nav-repeat policies: wait `initialDelayMs`, then fire every
--- `intervalMs` while held.
export type RepeatPolicyProp = { initialDelayMs: number, intervalMs: number }
--- A typed reaction handle returned by `defineReaction`; passing the handle lets
--- the SDK read `.name` and emit the same wire string without duplicating names
--- manually.
export type ReactionHandleRef = { name: string }
--- The flat `kind`-tagged descriptor produced by widget factories. It is retained
--- by Rust after setup; author scripts do not hold live widget instances.
export type WidgetDescriptor = { [string]: any }

--- Props for `Text`. `content` is `LocalizedText`. `fontSize` defaults to 12; `color` to opaque white.
--- `fontWeight` is a token from `getDesignTokens(theme)` or a whole number from 1 to 1000. Prefer a token: a
--- theme cannot restyle a number. Omitted, the text draws at the theme's `regular` weight. `fontStyle` defaults
--- to `"normal"`; a family with no italic file draws `"italic"` as its upright file slanted.
export type TextProps = { content: LocalizedText, fontSize: number?, color: WidgetColor?, font: FontToken?, fontWeight: (FontWeightToken | number)?, fontStyle: ("normal" | "italic")?, textShadow: TextShadowProp?, bind: TextBindProp?, styleRanges: StyleRangesProp?, id: string?, focusNeighbors: FocusNeighborsProp?, visibleWhen: WidgetCondition?, role: WidgetRole?, mask: boolean? }
--- A `text` leaf. An optional `bind` resolves the rendered string from a store slot; `styleRanges` recolors by value.
declare function Text(props: TextProps): WidgetDescriptor

--- Props for `Panel`. `bind` is a `PanelBindProp` (color slot).
export type PanelProps = { fill: WidgetColor, border: BorderProp?, bind: PanelBindProp?, styleRanges: StyleRangesProp?, id: string?, focusNeighbors: FocusNeighborsProp?, visibleWhen: WidgetCondition?, role: WidgetRole? }
--- A `panel` leaf: a solid `fill` with an optional 9-slice `border`.
declare function Panel(props: PanelProps): WidgetDescriptor

--- Props for `Image`. No bind. Name-XOR-decorative (M13 G2): exactly one of `label` or `decorative = true` (the union narrows it; neither/both errors).
export type ImageProps = { asset: string, width: number?, height: number?, id: string?, focusNeighbors: FocusNeighborsProp?, visibleWhen: WidgetCondition?, role: WidgetRole? } & ({ label: string } | { decorative: true })
--- An `image` leaf referencing a texture asset by key. Without `width` / `height` (logical-reference px) it takes the asset's natural size; one keeps the source aspect; both give an exact box. Exactly one of `label` / `decorative = true` is required.
declare function Image(props: ImageProps): WidgetDescriptor

--- Props for `Spacer`. `flexGrow` defaults to 1. No bind.
export type SpacerProps = { flexGrow: number?, id: string?, visibleWhen: WidgetCondition?, role: WidgetRole? }
--- A `spacer` leaf claiming a proportional share of leftover space.
declare function Spacer(props: SpacerProps?): WidgetDescriptor

--- Props for `Glyph`. `command` is a command ID. `textShadow` applies when the glyph draws as a text label, not as art.
export type GlyphProps = { command: CommandId, id: string?, visibleWhen: WidgetCondition?, textShadow: TextShadowProp? }

--- The glyph for a command on the player's current device: the mod's art for the input bound to it, else that input's label, else nothing when it is unbound there or irrelevant. Follows rebinding and the confirm/cancel swap.
declare function Glyph(props: GlyphProps): WidgetDescriptor

--- One `Button.valueText` case: `text` shows while every condition in `when` holds. An absent or empty `when` always holds.
export type ValueTextCase = { when: { WidgetCondition }?, text: LocalizedText }
--- Props for `Button`. `onPress` is a reaction handle or a bare name string, or the transaction or player request the press asks the host for. Name-XOR (M13 G2): exactly one of `label` / `labelledBy`. `selected`/`checked` are reactive conditions; `bind`+`styleRanges` drive the highlight; `disabled`, a boolean or a Bool expression, makes it non-interactive. `valueText` makes the visible text follow state: the first case whose conditions all hold, else `label`.
export type ButtonProps = { id: string, onPress: ReactionHandleRef | Transaction | PlayerRequest | string, repeatOnHold: RepeatPolicyProp?, focusNeighbors: FocusNeighborsProp?, selected: WidgetCondition?, checked: WidgetCondition?, bind: WidgetCondition?, styleRanges: StyleRangesProp?, disabled: (boolean | BoolExpression)?, visibleWhen: WidgetCondition?, role: WidgetRole?, valueText: { ValueTextCase }?, textShadow: TextShadowProp? } & ({ label: LocalizedText } | { labelledBy: string })
--- An interactive `button`. `id` is required. `onPress` accepts a `defineReaction` handle (its `.name` is read) or a bare reaction-name string. Given a transaction or a player request, the press asks the host for it. Exactly one of `label` / `labelledBy` is required. A press may not change the game or write a per-player slot; a debug engine refuses to load a button that would.
declare function Button(props: ButtonProps): WidgetDescriptor

export type SliderValueDisplay = { min: number, max: number, suffix: string?, decimalPlaces: number? }
--- Props for `Slider`. `bind` is a `SliderBindProp` (numeric slot); required. Name-XOR (M13 G2): exactly one of `label` / `labelledBy`. `disabled`, a boolean or a Bool expression, makes it non-interactive. `textShadow` covers the label and the value text.
export type SliderProps = { id: string, bind: SliderBindProp, min: number, max: number, step: number, valueDisplay: SliderValueDisplay?, capturesNav: {string}?, focusNeighbors: FocusNeighborsProp?, disabled: (boolean | BoolExpression)?, visibleWhen: WidgetCondition?, role: WidgetRole?, textShadow: TextShadowProp? } & ({ label: LocalizedText } | { labelledBy: string })
--- An interactive `slider`. Pressing or dragging the track with the left mouse button sets the value; list nav wires in `capturesNav` so keyboard and gamepad can step it too. Values land on `min` plus whole steps, or on `max`. A slider bound to a local cell displays it, but input cannot change it. Exactly one of `label` / `labelledBy` is required.
declare function Slider(props: SliderProps): WidgetDescriptor

--- State binding for a readonly numeric `Bar`, or a Number expression. Stamped facts are accepted only
--- inside `definePresentationTemplate`; ordinary UI trees reject them during
--- manifest validation.
export type BarBindProp = NumberRef | (ComputedRef<number> | LocalBindRef | FactBindRef | RuntimeValue) & { tween: NumberTween? }
--- Readonly numeric bind for `Ring` geometry. Presentation facts are unsupported.
export type RingBindProp = (ComputedRef<number> | LocalBindRef) & { tween: NumberTween? }
--- Bar denominator: a literal number, a readonly numeric state ref such as
--- `getGameState().player.maxHealth`, or a Number expression.
export type BarMaxProp = number | ComputedRef<number> | NumberExpression
--- Props for `Bar`. `bind` is a readonly numeric bind; `max` is a number or readonly numeric ref.
--- Linear retained-UI exit fade for a `Bar` with `visibleWhen`.
export type BarExitFade = { durationMs: number }
--- Props for `Bar`. `width`/`height` are positive logical-reference px; `exitFade` requires `visibleWhen` and fades the retained terminal image linearly.
export type BarProps = { bind: BarBindProp, max: BarMaxProp, fill: WidgetColor, background: WidgetColor, width: number?, height: number?, styleRanges: StyleRangesProp?, id: string?, visibleWhen: WidgetCondition?, exitFade: BarExitFade?, role: WidgetRole? }
--- A passive `bar`: fill fraction is `value/max` clamped to `[0, 1]`. `styleRanges` recolors the fill from that displayed fraction.
declare function Bar(props: BarProps): WidgetDescriptor

--- Props for `Ring`. Geometry is literal or a readonly 1:1 state/local bind;
--- angles are degrees with 0 at 12 o'clock and positive clockwise.
--- `radiusRange` maps a bound source range into visible pixels after tweening.
export type RingRadiusRange = { inputMax: number, min: number, max: number }
export type RingProps = { diameter: number, radius: number | RingBindProp, radiusRange: RingRadiusRange?, thickness: number | RingBindProp, startAngle: (number | RingBindProp)?, sweep: (number | RingBindProp)?, fill: WidgetColor, track: WidgetColor?, id: string?, visibleWhen: WidgetCondition?, role: WidgetRole? }

--- Build a passive annulus or angular arc descriptor.
declare function Ring(props: RingProps): WidgetDescriptor
--- Props for `Announce`. `text` is the POSITIONAL second argument; `priority` defaults to `"polite"` (round-trips to omission).
export type AnnounceProps = { priority: AnnouncePriority?, visibleWhen: WidgetCondition? }
--- A non-visual `announce` widget (M13 G2): a live-region message routed to the platform a11y layer at the declared `priority`. `text` is a POSITIONAL second argument.
declare function Announce(props: AnnounceProps, text: LocalizedText): WidgetDescriptor

--- Container focus traversal kind. `"linear"` follows child order; `"spatial"`
--- chooses by geometry in the requested nav direction.
export type FocusKind = "linear" | "spatial"
--- A container focus policy. Use a bare `"linear"`/`"spatial"` shorthand or a
--- table with `wrap` and `repeat` options; `repeat` controls held navigation
--- events inside the container.
export type FocusPolicyProp = FocusKind | { policy: FocusKind, wrap: boolean?, ["repeat"]: RepeatPolicyProp? }
--- A vertical scroll viewport for `VStack`/`Grid`: the container sizes to its
--- content up to `maxHeight` logical px, then clips and scrolls. Focus outside
--- the viewport scrolls into view by the minimum distance, and the pointer wheel
--- scrolls it. It creates no focus stop or group; on an `HStack` it is ignored
--- with a load-time diagnostic.
export type ScrollProp = { maxHeight: number }
--- Props for `VStack`/`HStack`. `gap` and `padding` default to 0; `align`
--- defaults to `"start"`; `width` fixes the stack width in logical-reference
--- pixels; optional `fill`/`border` draw a backdrop behind the
--- arranged children. Stack containers may declare `localState`; stack and grid
--- containers both accept `visibleWhen` and `role`.
export type StackProps = { gap: WidgetSpacing?, padding: WidgetSpacing?, align: WidgetAlign?, width: number?, scroll: ScrollProp?, id: string?, focusNeighbors: FocusNeighborsProp?, focus: FocusPolicyProp?, fill: WidgetColor?, border: BorderProp?, localState: { scope: string, cells: { [string]: number | boolean | string | {number} } }?, visibleWhen: WidgetCondition?, role: WidgetRole? }
--- Props for `Grid`. `cols` is required and must be an integer >= 1. Children
--- flow row-major across columns; grid currently has no backdrop fill/border
--- and no `localState`.
export type GridProps = { gap: WidgetSpacing?, padding: WidgetSpacing?, align: WidgetAlign?, id: string?, focusNeighbors: FocusNeighborsProp?, focus: FocusPolicyProp?, cols: number, scroll: ScrollProp?, visibleWhen: WidgetCondition?, role: WidgetRole? }

--- A vertical stack (`vstack`): `children` is a POSITIONAL second argument.
declare function VStack(props: StackProps?, children: {WidgetDescriptor}?): WidgetDescriptor
--- A horizontal stack (`hstack`): `children` is a POSITIONAL second argument.
declare function HStack(props: StackProps?, children: {WidgetDescriptor}?): WidgetDescriptor
--- A `grid` container: flows `children` across `cols` columns. `children` is a POSITIONAL second argument.
declare function Grid(props: GridProps, children: {WidgetDescriptor}?): WidgetDescriptor

--- Tree viewport anchor. Valid values: `"topLeft"`, `"top"`, `"topRight"`,
--- `"left"`, `"center"`, `"right"`, `"bottomLeft"`, `"bottom"`,
--- `"bottomRight"`.
export type WidgetAnchor = "topLeft" | "top" | "topRight" | "left" | "center" | "right" | "bottomLeft" | "bottom" | "bottomRight"
--- Tree input behavior. `"capture"` makes this tree consume UI input and freeze
--- lower modal layers; `"passthrough"` is the HUD/default mode and lets game
--- input continue.
export type WidgetCaptureMode = "capture" | "passthrough"
--- A tree's background. `image` is a UI image key (the same namespace as
--- `Image({ asset })`). It fills the whole window with cover fit (scaled to
--- fill, cropped to keep its aspect), beneath the tree's widgets, ignoring
--- `anchor` and `offset`. Decorative: no focus or accessibility node. A missing
--- image draws nothing.
export type TreeBackground = { image: string }
--- Placement envelope props for `Tree`. `anchor` + `offset` position the root
--- against the window's corners and edges, in logical UI px (1280x720 at 16:9,
--- scaled uniformly); `captureMode`, `initialFocus`, and
--- `textEntryTarget` control modal/input behavior. `restoreOnReturn` (on by
--- default) returns focus to the control it left when a tree pushed above
--- closes; `false` lands on `initialFocus`. `background` draws one UI image
--- across the whole window beneath the tree.
export type TreeProps = { anchor: WidgetAnchor, offset: {number}, captureMode: WidgetCaptureMode?, initialFocus: string?, textEntryTarget: Ref<string>?, accessibleName: string?, role: WidgetRole?, restoreOnReturn: boolean?, background: TreeBackground? }
--- The flat `AnchoredTree` envelope produced by `Tree(...)` and stored in UI
--- registries. `textEntryTarget` is serialized to its dotted state-slot name.
export type AnchoredTreeDescriptor = { anchor: WidgetAnchor, offset: {number}, root: WidgetDescriptor, captureMode: WidgetCaptureMode?, initialFocus: string?, textEntryTarget: string?, accessibleName: string?, role: WidgetRole?, restoreOnReturn: boolean?, background: TreeBackground? }
--- Wrap a root widget descriptor in the `AnchoredTree` placement envelope. `root` is a POSITIONAL second argument.
declare function Tree(props: TreeProps, root: WidgetDescriptor): AnchoredTreeDescriptor
--- Props accepted by `defineUiTree`. The returned object preserves the runtime
--- manifest entry shape `{ name, tree, alwaysOn?, hideBelow? }`.
export type UiTreeRegistrationProps = { name: string, tree: AnchoredTreeDescriptor, alwaysOn: boolean?, hideBelow: boolean? }
--- A typed UI-tree registration entry for `ModManifest.uiTrees` / `setupLevel().uiTrees`.
export type UiTreeRegistration = ModUiTree
--- Pure helper for defining a named UI-tree registration. Registration still
--- happens only when the returned object is included in a manifest `uiTrees`
--- array.
declare function defineUiTree(registration: UiTreeRegistrationProps): UiTreeRegistration

--- Bind-only options for number refs (text/bar/slider-compatible number shape).
export type NumberStateBindOptions = { format: string?, decimalPlaces: number?, tween: NumberTween? }
--- Bind-only options for numeric-array refs (panel color shape).
export type NumericArrayStateBindOptions = { tween: ColorTween? }
--- Bind-only options for string/boolean scalar refs (text format only).
export type ScalarStateBindOptions = { format: string? }
--- Compose bind-only options onto a state ref, emitting `{ slot, ...options }`.
declare bindState: ((ComputedRef<number>, NumberStateBindOptions?) -> ComputedRef<number> & NumberStateBindOptions)
  & ((ComputedRef<{number}>, NumericArrayStateBindOptions?) -> ComputedRef<{number}> & NumericArrayStateBindOptions)
  & ((ComputedRef<string>, ScalarStateBindOptions?) -> ComputedRef<string> & ScalarStateBindOptions)
  & ((ComputedRef<boolean>, ScalarStateBindOptions?) -> ComputedRef<boolean> & ScalarStateBindOptions)
--- Build `{ slot, equals }` for scalar state refs.
declare function stateEquals<T>(ref: ComputedRef<T>, value: T): Predicate
--- Build `{ slot, compare }` for a Number state ref; errors on a non-number ref, unknown op, or non-finite value.
declare function stateCompare(ref: ComputedRef<number>, op: PredicateCompareOp, value: number): Predicate

--- A presentation-cell handle (`ui.createLocalState`): `:get()` yields a `{ ["local"] }`
--- bind ref; `:set(v)` emits a `cellWrite` reaction (NEVER `setState`); `:is(v)` produces
--- an equality `Predicate` (comparand typed to the cell's `T`). Presentation-only.
export type LocalStateHandle<T> = {
  get: (self: LocalStateHandle<T>) -> LocalBindRef,
  set: (self: LocalStateHandle<T>, value: T) -> SystemReactionStep,
  is: (self: LocalStateHandle<T>, value: T) -> Predicate,
}
--- Declare a presentation-cell scope (M13 G1b). SDK-lib function, not a registered primitive. Pure: no engine side effect. Returns a `{ scope, cells }` bundle.
declare function createLocalState(init: { [string]: any }): { scope: any, cells: any }
--- `Switch(cell, map)` (M13 G2) — expand a string-valued cell's `map` of `value -> subtree` into an array, injecting `visibleWhen = cell:is(key)` onto each subtree in LEXICOGRAPHICALLY-SORTED key order (byte-identical TS/Luau). Splice the result into a container's `children`.
declare function Switch(cell: LocalStateHandle<string>, map: { [string]: WidgetDescriptor }): {WidgetDescriptor}
--- `forEach(list, function(row, i) ... end)` — unroll a widget once per row of an engine list up to its capacity; a row shows only while its `present` flag and any `visibleWhen` it declares hold; authored ids get the suffix `.<slot row>` and same-row references follow. `i` counts from 1.
declare function forEach<Row>(list: StateList<Row>, build: (row: Row, i: number) -> WidgetDescriptor): {WidgetDescriptor}
--- State-helper namespace (state helpers are namespaced; reactions stay bare).
declare ui: { createLocalState: (init: { [string]: any }) -> { scope: any, cells: any } }

-- ---------------------------------------------------------------------------
-- Runtime-value vocabulary — the typed command buffer (scripting.md §11). The
-- `runtime.*` builders assemble these node tables as plain data; constructing a
-- node has no FFI side effect. The `RuntimeValue` union is the *closure* of the
-- vocabulary: an author cannot name an op outside it. Field names match the
-- Rust `IrNode` wire format byte-for-byte (`a`/`b`, `x`/`lo`/`hi`, `cond`,
-- `name`, `value`) so builder output deserializes straight into `IrNode`.
-- (Author surface is `runtime`/`RuntimeValue`; the Rust substrate and wire op
-- tags keep the `ir` names — scripting.md §11, "Author-facing naming".)
-- Source of truth: crates/foundation/src/ir/ + sdk/lib/runtime.luau.
-- Static block (not registry-emitted): `register_tagged_union` /
-- `TypeShape::TaggedUnion` renders one payload type name per variant under a
-- fixed tag key — it cannot express per-variant inline struct fields (e.g.
-- `value`, `a`/`b`, `cond`) or the recursive `RuntimeValue` self-reference that
-- every non-leaf variant requires.

--- Literal scalar leaf: `{ op = "const", value }`. `value` is a number or boolean.
export type RuntimeConst = { op: "const", value: number | boolean }
--- Named-input leaf: `{ op = "input", name, owner? }`. `owner` selects a per-owner store value in an owner-aware scope.
export type RuntimeRead = { op: "input", name: string, owner: string? }
--- Addition: `a + b` (number).
export type RuntimeAdd = { op: "add", a: RuntimeValue, b: RuntimeValue }
--- Subtraction: `a - b` (number).
export type RuntimeSub = { op: "sub", a: RuntimeValue, b: RuntimeValue }
--- Multiplication: `a * b` (number).
export type RuntimeMul = { op: "mul", a: RuntimeValue, b: RuntimeValue }
--- Division: `a / b` (number).
export type RuntimeDiv = { op: "div", a: RuntimeValue, b: RuntimeValue }
--- Clamp `x` to `[lo, hi]` (number).
export type RuntimeClamp = { op: "clamp", x: RuntimeValue, lo: RuntimeValue, hi: RuntimeValue }
--- Linear interpolation between `a` and `b` by `t` (number).
export type RuntimeLerp = { op: "lerp", a: RuntimeValue, b: RuntimeValue, t: RuntimeValue }
--- Less-than comparison (boolean).
export type RuntimeLt = { op: "lt", a: RuntimeValue, b: RuntimeValue }
--- Less-than-or-equal comparison (boolean).
export type RuntimeLe = { op: "le", a: RuntimeValue, b: RuntimeValue }
--- Greater-than comparison (boolean).
export type RuntimeGt = { op: "gt", a: RuntimeValue, b: RuntimeValue }
--- Greater-than-or-equal comparison (boolean).
export type RuntimeGe = { op: "ge", a: RuntimeValue, b: RuntimeValue }
--- Equality comparison (boolean).
export type RuntimeEq = { op: "eq", a: RuntimeValue, b: RuntimeValue }
--- Inequality comparison (boolean).
export type RuntimeNe = { op: "ne", a: RuntimeValue, b: RuntimeValue }
--- Boolean conjunction.
export type RuntimeAnd = { op: "and", a: RuntimeValue, b: RuntimeValue }
--- Boolean disjunction.
export type RuntimeOr = { op: "or", a: RuntimeValue, b: RuntimeValue }
--- Boolean inversion.
export type RuntimeNot = { op: "not", x: RuntimeValue }
--- Branchless select: `cond ? a : b`. `a` and `b` share a type.
export type RuntimeSelect = { op: "select", cond: RuntimeValue, a: RuntimeValue, b: RuntimeValue }

--- A node in the authored runtime-value tree. Closed vocabulary: every node the
--- evaluator accepts is one of these variants. New opcodes extend this union
--- in lockstep with the Rust `IrNode` enum.
export type RuntimeValue = RuntimeConst | RuntimeRead | RuntimeAdd | RuntimeSub | RuntimeMul | RuntimeDiv | RuntimeClamp | RuntimeLerp | RuntimeLt | RuntimeLe | RuntimeGt | RuntimeGe | RuntimeEq | RuntimeNe | RuntimeAnd | RuntimeOr | RuntimeNot | RuntimeSelect

--- A builder operand: an already-built node, or a bare `number`/`boolean`
--- literal that the builder auto-wraps into a `const` node.
export type RuntimeOperand = RuntimeValue | ComputedRef<any> | number | boolean

--- A pre-wrapped behavior-guard node. Fluent methods build IR nodes and are
--- inherited rather than serialized, so a guard remains plain descriptor data.
export type RuntimeGuardNode = RuntimeValue & {
  le: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  ge: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  lt: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  gt: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  eq: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  ne: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  between: (self: RuntimeGuardNode, lo: RuntimeOperand, hi: RuntimeOperand) -> RuntimeGuardNode,
  ["and"]: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  ["or"]: (self: RuntimeGuardNode, other: RuntimeOperand) -> RuntimeGuardNode,
  ["not"]: (self: RuntimeGuardNode) -> RuntimeGuardNode,
}

--- Pure builder vocabulary for runtime values, installed as global `runtime`.
--- Every method returns a plain `RuntimeValue` table; constructing a node has
--- no FFI side effect. Bare `number`/`boolean` operands are auto-wrapped into
--- `const` nodes.
--- Builders are dot-called (`runtime.add(...)`), not method-called, so the
--- signatures take no `self` parameter.
export type Runtime = {
  --- Literal scalar leaf. `const` is reserved, so the builder is `constant`.
  constant: (value: number | boolean) -> RuntimeConst,
  --- Named-input leaf, bound to live state by name in the Rust evaluator.
  read: (name: string | ComputedRef<any>) -> RuntimeRead,
  --- `a + b` (number).
  add: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeAdd,
  --- `a - b` (number).
  sub: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeSub,
  --- `a * b` (number).
  mul: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeMul,
  --- `a / b` (number).
  div: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeDiv,
  --- Clamp `x` to `[lo, hi]` (number).
  clamp: (x: RuntimeOperand, lo: RuntimeOperand, hi: RuntimeOperand) -> RuntimeClamp,
  --- Linear interpolation between `a` and `b` by `t` (number).
  lerp: (a: RuntimeOperand, b: RuntimeOperand, t: RuntimeOperand) -> RuntimeLerp,
  --- `a < b` (boolean).
  lt: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeLt,
  --- `a <= b` (boolean).
  le: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeLe,
  --- `a > b` (boolean).
  gt: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeGt,
  --- `a >= b` (boolean).
  ge: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeGe,
  --- `a == b` (boolean).
  eq: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeEq,
  --- `a ~= b` (boolean).
  ne: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeNe,
  --- Boolean conjunction. Prefer this over native `and` on a node table.
  ["and"]: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeAnd,
  --- Boolean disjunction. Prefer this over native `or` on a node table.
  ["or"]: (a: RuntimeOperand, b: RuntimeOperand) -> RuntimeOr,
  --- Boolean inversion. Prefer this over native `not` on a node table.
  ["not"]: (x: RuntimeOperand) -> RuntimeNot,
  --- Branchless select: `cond ? a : b`. `a` and `b` share a type.
  select: (cond: RuntimeOperand, a: RuntimeOperand, b: RuntimeOperand) -> RuntimeSelect,
}

--- Runtime-value builder vocabulary global.
declare runtime: Runtime

-- Behavior-graph guard and candidate inputs (sdk/lib/brain.luau). Pre-wrapped
-- IR input leaves for the fixed brain and candidate namespaces plus the
-- `@state.<name>` leaf builder -- pure SDK sugar over the same data
-- `runtime.read` returns, not primitives. The key sets mirror `BRAIN_INPUTS` in
-- crates/foundation/src/brain.rs and `CANDIDATE_INPUTS` in
-- crates/foundation/src/candidate.rs.

--- The fixed brain-fact namespace a transition guard may read. Each field is an
--- IR input leaf, usable anywhere a `runtime` builder takes an operand.
export type BrainInputs = {
  --- `true` while the enemy has a selected target this tick. This is the only authoritative target-presence test (boolean).
  hasTarget: RuntimeGuardNode,
  --- Distance to the selected target in metres, or `1e9` with no target -- so a bare `le(targetDistance, r)` reads false untargeted (number).
  targetDistance: RuntimeGuardNode,
  --- Milliseconds since the currently evaluated activity was entered. Parent and nested activity rows read their own clocks. A commitment window is a guard over this, not an engine mechanism (number).
  timeInActivityMs: RuntimeGuardNode,
  --- Milliseconds remaining on the selected offense action's named attack timer; zero with no action or a missing attack-map entry. Guard reads are pre-transition (number).
  attackCooldownMs: RuntimeGuardNode,
  --- `true` on the enemy's decide ticks, where acquisition is checked: 15 times a second in view or engaged, every 2 s dormant (boolean).
  acquisitionDue: RuntimeGuardNode,
  --- The enemy's current hit points (number).
  health: RuntimeGuardNode,
  --- The enemy's maximum hit points (number).
  maxHealth: RuntimeGuardNode,
  --- The selected target's current hit points, or zero with no target or no health component (number).
  targetHealth: RuntimeGuardNode,
  --- The selected target's maximum hit points, or zero with no target or no health component (number).
  targetMaxHealth: RuntimeGuardNode,
  --- `true` once the selected target's death sweep has handled it; false with no target (boolean).
  targetDied: RuntimeGuardNode,
  --- XZ distance from this enemy's spawn-time home anchor; zero at home and meaningful without a selected target (number).
  distanceFromAnchor: RuntimeGuardNode,
  --- `true` when directional sentiment from this enemy's faction toward its selected target is negative; false with no target (boolean).
  targetHostile: RuntimeGuardNode,
  --- `true` when the nav pathfinder can route this enemy to its selected target by the enemy's own `slopes`; false with no target or no navmesh. It answers for walking there, not for a jump or a shot (boolean).
  targetReachable: RuntimeGuardNode,
  --- Successful attack fires since the currently-evaluated activity was entered. It is scope-relative and a fire becomes visible on the next tick's guard refresh (number).
  attacksFiredInActivity: RuntimeGuardNode,
  --- `true` when the selected target is clear on the enemy's shared, debounced sightline, which surfaces that stop sight block, on static geometry and on movers at their current pose (a closed opaque door hides the target, a cutout or glass one does not); false with no target. This is the eye's line-of-sight verdict, which perception and the engine fire gate share, before the gate's range, cooldown, and facing requirements. The fire gate also tests the gun's near path and whether the sightline passes shots, so `targetVisible` can read true through glass while every attack is held (see `attacksHeldInActivity`) (boolean).
  targetVisible: RuntimeGuardNode,
  --- Milliseconds since this enemy last took damage. A fresh never-hit brain reads `1e9`; a landed hit resets it to zero and later AI ticks monotonically age it back to that sentinel (number).
  timeSinceDamageMs: RuntimeGuardNode,
  --- Milliseconds since the selected target was last visible. A fresh never-seen brain reads `1e9`; a visible target resets it to zero and later AI ticks monotonically age it back to that sentinel (number).
  timeSinceTargetVisible: RuntimeGuardNode,
  --- XZ distance to the remembered last-known target position, or `1e9` with no memory. A bare `gt`/`ge` reads true without memory, so pair an investigate-distance guard with recent sight, or with both recent damage and `damageSourceKnown` (number).
  distanceToLastKnown: RuntimeGuardNode,
  --- Signed XZ yaw in radians from this enemy's visual `+Z` forward toward the attacker that landed its most recent damage. `0` is ahead and the two sides have opposite signs; gate it on recent damage and `damageSourceKnown` (number).
  damageBearing: RuntimeGuardNode,
  --- `true` when the most recent damaging hit supplied an attacker world
  --- position. Pair this with damage recency before treating shared memory or
  --- bearing as belonging to that hit (boolean).
  damageSourceKnown: RuntimeGuardNode,
  --- `true` while the enemy holds an attack turn, for any attack, as of the previous tick: it reads true from the tick after the grant (boolean).
  hasAttackTurn: RuntimeGuardNode,
  --- `true` from the tick after the selected non-looping animation's clip reaches its duration; false on a looping state; true for a non-looping state whose clip did not resolve. A flinch starts the clip over, so it is false until that plays through. Entity-wide: parent and nested rows read one value, unlike `timeInActivityMs` (boolean).
  animationDone: RuntimeGuardNode,
  --- A per-entry roll, uniform in [0, 1): drawn when the currently-evaluated activity was entered and fixed until it is left. Scope-relative like `timeInActivityMs`: each level, and its selectors, read their own roll, and every row at one level reads the same value (number).
  activityRoll: RuntimeGuardNode,
  --- Points drained from this enemy's defense layers and health since the currently-evaluated activity was entered, counting every damage producer, `applyDamage` included. Scope-relative like `timeInActivityMs`: each level, and its selectors, read their own sum, which resets to 0 when that level is entered (number).
  damageInActivity: RuntimeGuardNode,
  --- Highest awareness of any candidate, 0 to 1; 1 once it has a target. A guard on a decide reads the value that decide's acquisition check produced (number).
  awareness: RuntimeGuardNode,
  --- Attacks held since the currently-evaluated activity was entered, a gun's by a blocked near path, and a gun's or a swing's at any distance by a surface on the sightline that passes sight and stops shots, such as glass: a clip moment that whiffed on either, a burst shot skipped on a blocked near path, or an attack with no clip moment when it becomes held (counted once per hold, and again at each activity entry while still held). A launched shot or a swing that starts ends that attack's hold. Visible on the next tick's guard refresh. An eye-sight failure, a missing muzzle, a shot withheld while the enemy is not aiming, and an obstacle past the near distance that leaves the sightline clear count nothing. Host-only (number).
  attacksHeldInActivity: RuntimeGuardNode,
}

--- Pre-wrapped guard input leaves for the fixed `@brain.*` namespace.
declare brain: BrainInputs

--- Facts about one offered target, evaluated during acquisition.
export type CandidateInputs = {
  --- XZ distance from the evaluating enemy (number).
  distance: RuntimeGuardNode,
  --- Current hit points, or zero when absent (number).
  health: RuntimeGuardNode,
  --- Maximum hit points, or zero when absent (number).
  maxHealth: RuntimeGuardNode,
  --- `true` once the death sweep has handled this candidate (boolean).
  died: RuntimeGuardNode,
  --- Directional sentiment from the evaluating faction toward this candidate: negative hostile, zero neutral, positive allied (number).
  sentiment: RuntimeGuardNode,
  --- Accumulated positive damage this candidate has dealt to the evaluating enemy, or zero when it has not damaged that enemy since its latest respawn (number).
  damageDealtToMe: RuntimeGuardNode,
  --- Milliseconds since this candidate last damaged the evaluating enemy, or `1e9` when it has not damaged that enemy since its latest respawn (number).
  timeSinceDamageFromCandidate: RuntimeGuardNode,
  --- Retaliation tolerance resolved from this enemy's archetype override, then its directed faction pair toward this candidate, or `f32::MAX` when unauthored (number).
  tolerance: RuntimeGuardNode,
}

--- Pre-wrapped leaves for graph candidate eligibility.
declare candidate: CandidateInputs

--- Read a per-entity state field as a guard input: `state("poise")` is the `@state.poise` leaf. Unset fields read as `0`. Impact policies and reactions write these; guards only read them. To send an enemy into an activity from a hit or a level script, read a marker status instead: `hasStatus(broken)`.
declare function state(name: string): RuntimeGuardNode

--- Read the brain entity's own defense layer as guard inputs, as `state(name)` reads its own state: `defense(armor).current:le(0)`. An entity without the layer reads `0`; a bad reference fails load.
declare function defense(layer: DefenseLayer): { current: RuntimeGuardNode, capacity: RuntimeGuardNode }

--- `true` while the brain entity carries a live instance of `status`, from any applier. A status `defineMod` does not register fails load.
declare function hasStatus(status: Status): RuntimeGuardNode

--- `true` while the enemy holds a turn for `attack`, one of its archetype's attacks, as of the previous tick. Naming another attack fails load; anything but an attack handle raises at the call. Reading it registers no attack.
declare function attackTurnHeld(attack: Attack): RuntimeGuardNode

--- `true` when a request for `attack`, one of its archetype's attacks, would be granted now against the previous tick's counts and reservations, leaving out the enemy's own pending request. False with no target, and for an attack sharing a token with a turn the enemy holds. Naming another attack fails load; anything but an attack handle raises at the call. Reading it registers no attack.
declare function attackTurnFree(attack: Attack): RuntimeGuardNode

-- UI navigation intents — the closed gamepad-first nav vocabulary the input
-- stage produces (keyboard arrows/enter/escape, D-pad, stick edges) and that UI
-- authors reference in `capturesNav` and focus policy. Wire names mirror the
-- Rust `NavIntent` enum (input/ui_nav.rs). Luau has no template-literal types,
-- so this is a flat string union over the same closed set.
-- See: context/research/ui-layer.md §16.
export type NavIntent = "nav.up" | "nav.down" | "nav.left" | "nav.right" | "nav.next" | "nav.prev" | "nav.confirm" | "nav.cancel" | "nav.menu" | "nav.options" | "nav.tabNext" | "nav.tabPrev"

--- Rig-independent worn prop identity; each rig supplies its own mount.
export type Gear = { kind: "gear", name: string }
--- A capacity selection for a literal layer already declared by the archetype.
--- `layer` takes a `defineDefenseLayer` handle; the built set keeps only its
--- `kind` and `name`, so it reads no player layer.
export type EquipmentLayerOverride = { layer: { kind: "defenseLayer", name: string }, capacity: number }
--- The set definer's options. Every key is optional. `weapons`: carried weapons this set lists, each holstered until wielded; built-in weapons are always ready and never wielded. `wield`: the weapon raised at spawn, listed in `weapons`; omitted, the first listed weapon that is not built in. `gear`: worn gear, each needing a mount on the rig. `layers`: capacity selections for defense layers the archetype already declares, literal layers only.
export type EquipmentOptions = {
  weapons: {WeaponEntityDescriptor}?, wield: WeaponEntityDescriptor?,
  gear: {Gear}?, layers: {EquipmentLayerOverride}?,
}
--- Inlined authoring bundle, never retained as per-instance runtime state.
export type Equipment = { kind: "equipment", name: string } & EquipmentOptions
--- One weighted entry in an archetype's equipment list. `set`: the set this entry may draw. `weight`: relative draw weight, default 1; 0 is never drawn at random and is chosen only by an explicit `equip`.
export type EquipmentEntry = { set: Equipment, weight: number? }
--- Luau passes binding identities explicitly, as for defineDefenseLayer.
declare function defineGear(name: string): Gear
--- Declare an equipment set. Luau passes the binding identity explicitly, as for defineGear.
declare function defineEquipment(name: string, options: EquipmentOptions?): Equipment
--- `true` while the brain entity currently carries `weapon`, wielded or holstered. A weapon no set of the archetype lists fails load; without `equipment`, it reads true for every weapon an attack of the archetype names.
declare function carries(weapon: WeaponEntityDescriptor): RuntimeGuardNode
--- `true` once `weapon` is fully raised in hand, or while a built-in weapon is carried. A weapon no set of the archetype lists fails load; without `equipment`, it follows the same rule as `carries`.
declare function wields(weapon: WeaponEntityDescriptor): RuntimeGuardNode
