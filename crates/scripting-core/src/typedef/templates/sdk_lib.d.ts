
  // -------------------------------------------------------------------------
  // SDK library — globals installed by the runtime prelude. Import by bare specifier; the bundler strips the import at compile time.

  /** Capability for entities with a scalar animation channel (brightness, density, etc.). `Channel` is type-level documentation — the handle's implementation closure knows which descriptor channel to drive. */
  export interface AnimatableScalar<Channel extends string> {
    /** Sine pulse oscillating between `min` and `max` over `periodMs`. Loops forever. */
    pulse(opts: { min: number; max: number; periodMs: number }): SequenceStep[];
    /** One-shot linear ramp from `from` to `to` over `periodMs`. Plays exactly once. */
    fade(opts: { from: number; to: number; periodMs: number }): SequenceStep[];
    /** Irregular flicker between `min` and `max` at `rate` Hz. Loops forever. */
    flicker(opts: { min: number; max: number; rate: number }): SequenceStep[];
    readonly __channel?: Channel;
  }

  /** Capability for entities with a vec3 animation channel. */
  export interface AnimatableVec3<Channel extends string> {
    /** Uniform cycle through the given vectors over `periodMs`. */
    cycle(opts: { values: Vec3[]; periodMs: number }): SequenceStep[];
    readonly __channel?: Channel;
  }

  /** Light member returned by `getMapEntities("light")`. Composes the brightness scalar capability with vec3 channels declared directly (TypeScript collapses duplicate method names, so secondary vec3 channels are not pulled in via `AnimatableVec3` extension). */
  export interface LightEntityHandle extends LightEntity, AnimatableScalar<"brightness"> {
    /** Cycle through RGB colors over `periodMs`. Works on dynamic and authored static lights. */
    colorShift(opts: { values: Vec3[]; periodMs: number }): SequenceStep[];
    /** Sweep the `direction` channel through unit vectors over `periodMs`. Refused with InvalidArgument on an area light (`lightType` `"Area"`), which has no direction. */
    sweep(opts: { values: Vec3[]; periodMs: number }): SequenceStep[];
  }

  /** Emissive member returned by `getMapEntities("emissive")`. Composes the brightness scalar capability: `pulse`, `fade` and `flicker` take brightness in [0, 1] across the volume's authored `emissive_min`..`emissive_max`, unlike lights and fog, whose methods take absolute values. Out-of-range values clamp. */
  export interface EmissiveVolumeHandle extends EmissiveVolumeEntity, AnimatableScalar<"brightness"> {}

  /** Fog member returned by `getMapEntities("fog")`. Composes the density scalar capability with secondary saturation methods declared directly. */
  export interface FogVolumeHandle extends FogVolumeEntity, AnimatableScalar<"density"> {
    /** Looping sine pulse on the `saturation` channel. */
    pulseSaturation(opts: { min: number; max: number; periodMs: number }): SequenceStep[];
    /** One-shot linear ramp on the `saturation` channel. */
    fadeSaturation(opts: { from: number; to: number; periodMs: number }): SequenceStep[];
  }

  /** Mover member returned by `getMapEntities("mover")`. Raw mover phase is engine-managed; methods build closed command steps. */
  export interface MoverEntityHandle extends MoverEntity {
    start(): SequenceStep[];
    stop(): SequenceStep[];
    reverse(): SequenceStep[];
    goToPathNode(node: string): SequenceStep[];
    /**
     * Set the target spin rate in degrees per second.
     * A nonzero rate requires the mover to author a nonzero `spin_axis` in its map entity.
     */
    setSpinRate(rate: number): SequenceStep[];
    /**
     * Set the host-authoritative response when the mover contacts an entity.
     * Under every policy but `"crush"`, a player the mover would press into geometry or another mover holds it until the player is clear; `"reverse"` backs off instead when its way back is clear.
     */
    setBlockPolicy(policy: "displace" | "reverse" | "stop" | "crush"): SequenceStep[];
  }

  /** Trigger member returned by `getMapEntities("trigger")`. Arming state remains engine-owned; methods build closed command steps. Switch entities also emit a trigger volume and are indistinguishable from authored trigger volumes here; separate them with a tag convention. */
  export interface TriggerVolumeHandle extends TriggerVolumeEntity {
    /** Arm the trigger and clear its once/rearm state. */
    arm(): SequenceStep[];
    /** Disarm the trigger. */
    disarm(): SequenceStep[];
    /** Fire `fire` on this volume's `event` edge, and on no sibling volume sharing its tag. Return the entry from `setupLevel`'s `triggerEvents`. */
    on(event: "enter" | "exit", fire: TriggerEventReaction[]): VolumeTriggerEventDescriptor;
  }

  /** Snapshot of a map-placed teleporter: id, position and tags. */
  export type TeleporterEntity = { id: EntityId; position: Vec3; tags: ReadonlyArray<string> };
  /** Teleporter member returned by `getMapEntities("teleporter")`. Arming state is host-authoritative and replicated; methods build closed command steps. */
  export interface TeleporterHandle extends TeleporterEntity {
    /** Arm the teleporter. Applies on the host at the start of its next movement tick. */
    arm(): SequenceStep[];
    /** Disarm the teleporter. Applies on the host at the start of its next movement tick. */
    disarm(): SequenceStep[];
    /** Fire `fire` once per pawn per authoritative teleport through this teleporter, and for no sibling sharing its tag. Return the entry from `setupLevel`'s `teleportEvents`. */
    on(event: "teleport", fire: TeleportEventReaction[]): TeleportEventDescriptor;
  }
  /** A teleporter member binding: the reactions named by `fire` run on the teleporter's `teleport` event. */
  export type TeleportEventDescriptor = { teleporter: EntityId; event: "teleport"; fire: string[] };
  /** What a teleporter member's `on("teleport", …)` accepts: a sourceless or teleport-scoped reaction, or a reaction's name. */
  export type TeleportEventReaction = Reaction<{}> | Reaction<TeleportEventParams> | string;

  /** Snapshot of a map-placed level seam: id, position and tags. */
  export type SeamEntity = { id: EntityId; position: Vec3; tags: ReadonlyArray<string> };
  /** Level seam member returned by `getMapEntities("seam")`. Arming state is host-only and never replicated; methods build closed command steps. */
  export interface SeamHandle extends SeamEntity {
    /** Arm the seam. Applies on the host at the start of its next tick; pawns latched in it stay latched. */
    arm(): SequenceStep[];
    /** Disarm the seam. Applies on the host at the start of its next tick. */
    disarm(): SequenceStep[];
    /**
     * Fire `fire` on one of this seam's events, host-only, and for no sibling sharing its tag. Return the entry from `setupLevel`'s `seamEvents`.
     *
     * - `"arrive"`: once per pawn arriving by this seam, inside the first fixed tick after its spawn. After a crossing with no loading screen it comes after this level's `levelLoad`.
     * - `"waiting"`: a player is in this `seamless` seam and the next level cannot be shown yet.
     * - `"ready"`: that wait is over, and the players cross on the next frame. Only what a reaction does at once is seen here.
     * - `"cancelled"`: that wait was given up and this level plays on.
     *
     * A crossing that never waits fires neither `"waiting"` nor `"ready"`. One that falls back to a loading screen, and a level change or a suspend that ends a wait, fire no `"cancelled"`.
     */
    on(event: "arrive" | "waiting" | "ready" | "cancelled", fire: SeamEventReaction[]): SeamEventDescriptor;
  }
  /** A seam member binding: the reactions named by `fire` run on the seam's event. */
  export type SeamEventDescriptor = { seam: EntityId; event: "arrive" | "waiting" | "ready" | "cancelled"; fire: string[] };
  /** What a seam member's `on` accepts: a sourceless or seam-scoped reaction, or a reaction's name. */
  export type SeamEventReaction = Reaction<{}> | Reaction<SeamEventParams> | string;

  /** Snapshot of a map-placed item point: id, position and tags. */
  export type ItemSpawnEntity = { id: EntityId; position: Vec3; tags: ReadonlyArray<string> };
  /** Item point member returned by `getMapEntities("itemSpawn")`: an `item_spawn`, or an item placed by its own classname. Host-only. */
  export interface ItemSpawnHandle extends ItemSpawnEntity {
    /** Put a fresh item on this point, and on no sibling sharing its tag. Does nothing while its item is there. During a `respawn_ms` wait it fills the point at once. On a per-player point it returns the item to everyone who took it. */
    fire(): SequenceStep[];
    /** Fire `fire` once each time this point's item is taken, after the item gave. A refused item fires nothing. Return the entry from `setupLevel`'s `itemEvents`. */
    on(event: "taken", fire: ItemEventReaction[]): ItemEventDescriptor;
  }
  /** An item point member binding: the reactions named by `fire` run when the point's item is taken. */
  export type ItemEventDescriptor = { itemSpawn: EntityId; event: "taken"; fire: string[] };
  /** What an item point member's `on` accepts: a sourceless or item-scoped reaction, or a reaction's name. */
  export type ItemEventReaction = Reaction<{}> | Reaction<ItemTakenParams> | string;

  /** Snapshot of a map-placed ghost link: id, position and tags. */
  export type GhostLinkEntity = { id: EntityId; position: Vec3; tags: ReadonlyArray<string> };
  /** Ghost-link member returned by `getMapEntities("ghostLink")`. Armed state, member categories and colour filter are host-authoritative and replicated; each method builds closed command steps that apply on the host at its next tick, in call order, and do nothing on a connected client. An out-of-range argument warns and drops that step when it runs; a non-finite argument (NaN or Infinity) drops the whole reaction when the level loads. */
  export interface GhostLinkHandle extends GhostLinkEntity {
    /** Arm the link: its members draw as ghosts at the mapped pose in the other copy. */
    arm(): SequenceStep[];
    /** Disarm the link. */
    disarm(): SequenceStep[];
    /** Show or hide member categories; an omitted category keeps its value. A category only narrows: it never ghosts what a descriptor's `ghost` or the link's `ghost_tags` did not opt in. */
    setMembers(members: GhostLinkMembersArgs): SequenceStep[];
    /** Override the link style's tint, opacity and saturation, field by field. Each named field ramps on its own over `periodMs` (default 0) in script time; an omitted field keeps its value and any ramp in flight. */
    setColorFilter(filter: GhostColorFilterArgs): SequenceStep[];
  }

  /** Snapshot of a map-placed spawner: id, position, its own tags, and `spawnedTags`, the tags each NPC it spawns carries. Its own tags never pass to its spawns. */
  export type SpawnerEntity = {
    id: EntityId;
    position: Vec3;
    tags: ReadonlyArray<string>;
    spawnedTags: ReadonlyArray<string>;
  };

  /** Spawner member returned by `getMapEntities("spawner")`. */
  export interface SpawnerEntityHandle extends SpawnerEntity {
    /** Spawn one batch from this spawner, and from no sibling sharing its tag. */
    fire(): SequenceStep[];
  }

  /** Snapshot of a map-placed projectile trap: id, position (its muzzle) and tags. */
  export type TrapEntity = { id: EntityId; position: Vec3; tags: ReadonlyArray<string> };
  /** A trap run's options. Each field omitted takes the trap's authored `interval_ms` or `phase_ms`. Interval rounds up to whole ticks (minimum one); phase rounds up with no floor. */
  export type TrapStartOptions = { intervalMs?: number; phaseMs?: number };

  /** Projectile trap member returned by `getMapEntities("trap")`. Every step is host-only. */
  export interface TrapEntityHandle extends TrapEntity {
    /** Run one execution of the trap's weapon. Dropped while an execution or its recovery runs. */
    fire(): SequenceStep[];
    /** Start repeating: the first execution `phaseMs` after the start tick, then one every `intervalMs`. A no-op on a running trap. Options apply to this run only. */
    start(options?: TrapStartOptions): SequenceStep[];
    /** Cancel future repeats; an execution already running finishes. */
    stop(): SequenceStep[];
  }

  /** Snapshot of a map-placed `ai_attack_pool`: id, position and tags. Its member tag and budget profile stay on the map entity. */
  export type AttackPoolEntity = { id: EntityId; position: Vec3; tags: ReadonlyArray<string> };

  /** Attack pool member returned by `getMapEntities("attackPool")`. Every step is host-only. */
  export interface AttackPoolEntityHandle extends AttackPoolEntity {
    /** Start the pool: every enemy carrying its member tag takes turns in it, under its budget profile, and a spawn carrying the tag joins while it runs. On a running pool, re-assigns its current tag holders; turns, waits and refreshing counts stand. */
    start(): SequenceStep[];
    /** Stop the pool: its members return to the default pool and its refreshing counts drop. A no-op on a stopped pool. */
    stop(): SequenceStep[];
  }

  /** Map-placed kinds `getMapEntities` accepts. NPCs and players are groups (`npcs`, `players`), not members. */
  export type MapEntityKind = "mover" | "trigger" | "teleporter" | "ghostLink" | "light" | "fog" | "emissive" | "emitter" | "spawner" | "trap" | "attackPool" | "seam" | "itemSpawn";

  /** The member handle each map kind yields. `"emitter"` yields the snapshot only (id, position, tags, and the `BillboardEmitterComponent` under `component`); it has no verbs. */
  export type MapEntityForKind<K extends MapEntityKind> =
    K extends "mover" ? MoverEntityHandle :
    K extends "trigger" ? TriggerVolumeHandle :
    K extends "teleporter" ? TeleporterHandle :
    K extends "ghostLink" ? GhostLinkHandle :
    K extends "light" ? LightEntityHandle :
    K extends "fog" ? FogVolumeHandle :
    K extends "emissive" ? EmissiveVolumeHandle :
    K extends "emitter" ? EmitterEntity :
    K extends "spawner" ? SpawnerEntityHandle :
    K extends "trap" ? TrapEntityHandle :
    K extends "attackPool" ? AttackPoolEntityHandle :
    K extends "seam" ? SeamHandle :
    K extends "itemSpawn" ? ItemSpawnHandle :
    never;

  /** Narrows a member query to instances carrying `tag`. */
  export type MapEntityFilter = { tag?: string };

  /** Return the map-placed members of `kind`, optionally only those carrying `tag`, in authored map order. Membership is fixed at install: an instance a runtime spawn carries never appears. Returns `[]` on no match. Callable only inside a level's data script (module evaluation or `setupLevel`); elsewhere it raises. */
  export function getMapEntities<K extends MapEntityKind>(kind: K, filter?: MapEntityFilter): MapEntityForKind<K>[];

  /** One map group: a group the author made in the map editor, returned by `getMapGroups`. Not the entity groups `npcs()` and `players()`. */
  export type MapGroupHandle = {
    readonly id: number;
    /** `getMapEntities`, answering only for what stands inside this group, at any depth. Never reaches outside it. */
    getMapEntities<K extends MapEntityKind>(kind: K, filter?: MapEntityFilter): MapEntityForKind<K>[];
  };

  /** Return every map group named `name`, in map order, groups inside other groups included: one for each copy of a door or a trap, so one loop wires them all. A placed prefab goes by the prefab's name. A group that holds nothing `getMapEntities` can answer is left out. Returns `[]` when no group has the name. Callable where `getMapEntities` is; elsewhere it raises. */
  export function getMapGroups(name: string): MapGroupHandle[];

  /** Level default gravity in m/s² (negative = downward; positive = upward): the gravity outside every gravity volume. Seeded from the worldspawn `initialGravity` KVP at level load and persists until the next level load or `setGravity` call. Inside a `gravity_volume` the volume's own value holds; this still returns the level default. */
  export function getGravity(): number;
  /** Set the level default gravity in m/s² (negative = downward; positive = upward): the gravity outside every gravity volume. A `gravity_volume`'s value holds inside it regardless. NaN and non-finite values are ignored with a warning. Effect is immediate and persists until the next level load or another `setGravity` call. */
  export function setGravity(value: number): void;

  /** Per-channel keyframe accepted by `timeline` / `sequence`. */
  export type Keyframe<T extends number[]> = [number, ...T];

  /** Validate `[absolute_ms, ...value]` keyframes; pass-through on success. */
  export function timeline<T extends number[]>(
    keyframes: [number, ...T][],
  ): [number, ...T][];

  /** Convert `[delta_ms, ...value]` keyframes to absolute-time form. */
  export function sequence<T extends number[]>(
    keyframes: [number, ...T][],
  ): [number, ...T][];

  // -------------------------------------------------------------------------
  // Data script vocabulary — pure descriptor builders consumed by the engine
  // when `setupLevel` returns. See: context/lib/scripting.md §2.

  /** Progress-subscription reaction body: fires `fire` when entities tagged `tag` cross kill ratio `at` (0.0–1.0). */
  export type ProgressReactionDescriptor = {
    progress: { tag: string; at: number; fire: string };
  };

  const reactionBodyScopeBrand: unique symbol;
  export type ReactionBodyScope<S> = { readonly [reactionBodyScopeBrand]?: (scope: S) => void };
  /** Primitive reaction body: invokes the named Rust primitive. A group command (`npcs(...)`, `players()`) carries `kind` and an optional `tag` filter; a subject-token command (`on.activators`, `on.trigger`, `on.teleporter`, `on.player`) carries `target: "@activators"`, `"@trigger"`, `"@teleporter"` or `"@player"`. A raw descriptor with only a non-empty `tag` resolves over every entity carrying it — the form for fog, emitter and animation primitives (`setFogGlow`, `setEmitterRate`, `setAnimationState`), which have no typed builder. `setAnimationState` on a living enemy is a short flinch, as an impact's `playAnim` is; on a staggered one it does nothing. True system reactions carry neither and enqueue typed engine commands such as `playSound`, `rumble`, `flashScreen`, and the UI-stack reactions. `args` carries the primitive's typed payload (e.g. `{ scale: 0 }` for `setEmitterRate`, `{ sound: "alarm" }` for `playSound`). */
  export type PrimitiveReactionDescriptor<S = {}> = ReactionBodyScope<S> & {
    primitive: string;
    kind?: GroupKind;
    tag?: string;
    target?: SubjectTokenTarget;
    args?: Record<string, unknown> | null;
    onComplete?: string;
  };
  /** A system reaction (`playSound`, `updateState`, the Ghost bus setter, …): a body on its own, and a sequence step unspread, doing what the same reaction does as a body. It names no target. */
  export type SystemReactionStep<S = {}> = ReactionBodyScope<S> & {
    primitive: string;
    args?: Record<string, unknown> | null;
    id?: never;
    kind?: never;
    tag?: never;
    target?: never;
    onComplete?: never;
  };

  /** Trigger primitive `armTrigger` takes no payload; its target is a trigger member's id (a member handle's `arm()`), a subject-token command (`on.trigger.arm()` carries `target: "@trigger"`), or a raw descriptor's `tag`. */
  export interface ArmTriggerArgs {
    readonly [key: string]: never;
  }

  /** Trigger primitive `disarmTrigger` takes no payload; its target is a trigger member's id (a member handle's `disarm()`), a subject-token command (`on.trigger.disarm()` carries `target: "@trigger"`), or a raw descriptor's `tag`. */
  export interface DisarmTriggerArgs {
    readonly [key: string]: never;
  }

  /** One step in a `sequence` reaction body: invokes the named sequenced primitive against the given entity with `args`. A member step targets a single `EntityId`; a group command (`GroupCommand`) resolves its group when it runs; a subject-token command (`SubjectTokenCommand`) addresses the fire's subject and is legal only before any `wait`. */
  export type SetLightAnimationStep = {
    id: EntityId;
    primitive: "setLightAnimation";
    args: LightAnimation;
  };

  /** Sequence step targeting a single fog volume's `density`. Use directly for a one-shot density change. */
  export type SetFogDensityStep = {
    id: EntityId;
    primitive: "setFogDensity";
    args: { density: number };
  };

  /** Sequence step targeting a single fog volume's `glow`. */
  export type SetFogGlowStep = {
    id: EntityId;
    primitive: "setFogGlow";
    args: { glow: number };
  };

  /** Sequence step targeting a single fog volume's `edgeSoftness`. */
  export type SetFogEdgeSoftnessStep = {
    id: EntityId;
    primitive: "setFogEdgeSoftness";
    args: { edgeSoftness: number };
  };

  /** Sequence step targeting a single fog volume's `falloff`. */
  export type SetFogFalloffStep = {
    id: EntityId;
    primitive: "setFogFalloff";
    args: { falloff: number };
  };

  /** Sequence step that updates any subset of `{density, glow, edgeSoftness, falloff, tint, saturation, minBrightness, lightRange}` on a single fog volume in one component write. */
  export type SetFogParamsStep = {
    id: EntityId;
    primitive: "setFogParams";
    args: {
      density?: number;
      glow?: number;
      edgeSoftness?: number;
      falloff?: number;
      tint?: readonly [number, number, number];
      saturation?: number;
      minBrightness?: number;
      lightRange?: number;
    };
  };

  /** Sequence step that installs (or clears, when `args` is `null`) a fog animation carrying any combination of density, saturation, minBrightness, and lightRange curves on a single fog volume. Current `FogVolumeHandle` helper methods emit density and saturation steps. */
  export type SetFogAnimationStep = {
    id: EntityId;
    primitive: "setFogAnimation";
    args: FogAnimation | null;
  };

  /** Sequence step that holds a brightness in [0, 1] on a single emissive volume, clearing any running brightness animation. Out-of-range values clamp. */
  export type SetEmissiveBrightnessStep = {
    id: EntityId;
    primitive: "setEmissiveBrightness";
    args: { brightness: number };
  };

  /** Sequence step that sets a single emissive volume's linear tint. Channels clamp to [0, 1]. Brightness and any running animation are left alone. */
  export type SetEmissiveColorStep = {
    id: EntityId;
    primitive: "setEmissiveColor";
    args: { color: readonly [number, number, number] };
  };

  /** Sequence step that installs (or clears, when `args` is `null`) a brightness animation on a single emissive volume. Clearing holds the last sampled brightness. `EmissiveVolumeHandle`'s `pulse`, `fade` and `flicker` emit it. */
  export type SetEmissiveAnimationStep = {
    id: EntityId;
    primitive: "setEmissiveAnimation";
    args: EmissiveAnimation | null;
  };

  /** Sequence step that resumes a kinematic mover. */
  export type MoverStartStep = { id: EntityId; primitive: "moverStart"; args: Record<string, never> };
  /** Sequence step that stops a kinematic mover. */
  export type MoverStopStep = { id: EntityId; primitive: "moverStop"; args: Record<string, never> };
  /** Sequence step that reverses a kinematic mover. */
  export type MoverReverseStep = { id: EntityId; primitive: "moverReverse"; args: Record<string, never> };
  /** Sequence step that moves a kinematic mover to a named path node. */
  export type MoverGoToPathNodeStep = { id: EntityId; primitive: "moverGoToPathNode"; args: { node: string } };
  /** Sequence step that sets a kinematic mover target spin rate in degrees per second. */
  export type MoverSetSpinRateStep = { id: EntityId; primitive: "moverSetSpinRate"; args: { rate: number } };
  /** Sequence step that sets a kinematic mover's host-authoritative block policy. */
  export type MoverSetBlockPolicyStep = { id: EntityId; primitive: "moverSetBlockPolicy"; args: { policy: "displace" | "reverse" | "stop" | "crush" } };

  /** Sequence step that arms one teleporter (`t.arm()`). Applies on the host at the start of its next movement tick. */
  export type ArmTeleporterStep = { id: EntityId; primitive: "armTeleporter"; args: Record<string, never> };
  /** Sequence step that disarms one teleporter (`t.disarm()`). Applies on the host at the start of its next movement tick. */
  export type DisarmTeleporterStep = { id: EntityId; primitive: "disarmTeleporter"; args: Record<string, never> };
  /** Sequence step that arms one level seam (`s.arm()`). Applies on the host at the start of its next tick. */
  export type ArmSeamStep = { id: EntityId; primitive: "armSeam"; args: Record<string, never> };
  /** Sequence step that disarms one level seam (`s.disarm()`). Applies on the host at the start of its next tick. */
  export type DisarmSeamStep = { id: EntityId; primitive: "disarmSeam"; args: Record<string, never> };
  /** Member categories a ghost link shows; an omitted category keeps its value. */
  export type GhostLinkMembersArgs = { players?: boolean; entities?: boolean; projectiles?: boolean; movers?: boolean };
  /** A ghost link's colour filter. Each named field ramps on its own over `periodMs` (default 0); an omitted field keeps its value and any ramp in flight. `tint` is `[r, g, b]`; `tint` components, `opacity` and `saturation` lie in 0..=1, and `periodMs` is finite and at least 0. Naming none of `tint`, `opacity` and `saturation` warns and drops the step. */
  export type GhostColorFilterArgs = { tint?: readonly [number, number, number]; opacity?: number; saturation?: number; periodMs?: number };
  /** Sequence step that arms one ghost link (`l.arm()`). Applies on the host at its next tick. */
  export type ArmGhostLinkStep = { id: EntityId; primitive: "armGhostLink"; args: Record<string, never> };
  /** Sequence step that disarms one ghost link (`l.disarm()`). Applies on the host at its next tick. */
  export type DisarmGhostLinkStep = { id: EntityId; primitive: "disarmGhostLink"; args: Record<string, never> };
  /** Sequence step that changes one ghost link's member categories (`l.setMembers(...)`). Applies on the host at its next tick. */
  export type SetGhostLinkMembersStep = { id: EntityId; primitive: "setGhostLinkMembers"; args: GhostLinkMembersArgs };
  /** Sequence step that sets one ghost link's colour filter (`l.setColorFilter(...)`). Applies on the host at its next tick. */
  export type SetGhostLinkColorFilterStep = { id: EntityId; primitive: "setGhostLinkColorFilter"; args: GhostColorFilterArgs };
  /** Sequence step that arms one trigger volume. */
  export type ArmTriggerStep = { id: EntityId; primitive: "armTrigger"; args: ArmTriggerArgs };
  /** Sequence step that disarms one trigger volume. */
  export type DisarmTriggerStep = { id: EntityId; primitive: "disarmTrigger"; args: DisarmTriggerArgs };
  /** Sequence step that spawns one batch from one spawner member (`s.fire()`). */
  export type SpawnFromSpawnerStep = { id: EntityId; primitive: "spawnFromSpawner"; args?: never };
  /** Sequence step that puts a fresh item on one item point (`s.fire()`). */
  export type FireItemSpawnStep = { id: EntityId; primitive: "fireItemSpawn"; args?: never };
  /** Sequence step that fires one projectile trap member (`t.fire()`). */
  export type FireTrapStep = { id: EntityId; primitive: "fireTrap"; args?: never };
  /** Sequence step that starts one projectile trap member repeating (`t.start(options)`). */
  export type StartTrapStep = { id: EntityId; primitive: "startTrap"; args?: TrapStartOptions };
  /** Sequence step that stops one projectile trap member's repeats (`t.stop()`). */
  export type StopTrapStep = { id: EntityId; primitive: "stopTrap"; args?: never };
  /** Sequence step that starts one attack pool member, or re-assigns its tag holders while it runs (`p.start()`). */
  export type StartAttackPoolStep = { id: EntityId; primitive: "startAttackPool"; args?: never };
  /** Sequence step that stops one attack pool member (`p.stop()`). */
  export type StopAttackPoolStep = { id: EntityId; primitive: "stopAttackPool"; args?: never };

  /** Control-step payload for `WaitStep`. `interruptible` defaults to `false` when omitted by the author. */
  export interface WaitArgs { readonly durationMs: number; readonly interruptible: boolean; }
  /** Control-step payload for `FireStep`: the resolved reaction dispatch address. */
  export type FireArgs = { readonly event: string } | { readonly ask: Transaction | PlayerRequest };

  /** Control step: enrolls the rest of the sequence body with the host scheduler and stops; the remaining steps resume after `durationMs` (rounded up to whole authoritative ticks). */
  export type WaitStep = { id: "@wait"; primitive: "wait"; args: WaitArgs };
  /** Control step: dispatches a named reaction from inside a sequence body. */
  export type FireStep = { id: "@fire"; primitive: "fire"; args: FireArgs };

  /** Union of every supported sequence step shape. New sequenced primitives extend this union. */
  export type SequenceStep =
    | SetLightAnimationStep
    | SetFogDensityStep
    | SetFogGlowStep
    | SetFogEdgeSoftnessStep
    | SetFogFalloffStep
    | SetFogParamsStep
    | SetFogAnimationStep
    | SetEmissiveBrightnessStep
    | SetEmissiveColorStep
    | SetEmissiveAnimationStep
    | MoverStartStep
    | MoverStopStep
    | MoverReverseStep
    | MoverGoToPathNodeStep
    | MoverSetSpinRateStep
    | MoverSetBlockPolicyStep
    | ArmTeleporterStep
    | DisarmTeleporterStep
    | ArmSeamStep
    | DisarmSeamStep
    | ArmGhostLinkStep
    | DisarmGhostLinkStep
    | SetGhostLinkMembersStep
    | SetGhostLinkColorFilterStep
    | ArmTriggerStep
    | DisarmTriggerStep
    | SpawnFromSpawnerStep
    | FireItemSpawnStep
    | FireTrapStep
    | StartTrapStep
    | StopTrapStep
    | StartAttackPoolStep
    | StopAttackPoolStep
    | GroupCommand
    | SubjectTokenCommand
    | SystemReactionStep<any>
    | WaitStep
    | FireStep;

  /** A step as an array or `sequence` entry. A reaction handle, a `progress` body, a nested `{ sequence }` and an `onComplete` follow-up are bodies, not steps: fire a handle with `fire(r)`. */
  export type ReactionStepEntry = SequenceStep & { name?: never; progress?: never; sequence?: never; onComplete?: never };
  /** Steps in authored order. Nested arrays flatten at any depth, so the arrays member methods, `wait()` and `fire()` return need no spread. */
  export type ReactionStepList = readonly (ReactionStepEntry | ReactionStepList)[];

  /** An authored `{ sequence }` body: ordered member, group, subject-token, system and control steps. The list may nest; `defineReaction` flattens it. Steps begin in array order; `fire` queues a named dispatch, while `wait` stops the current drain and resumes the remaining tail after its delay. */
  export type SequenceReactionDescriptor = {
    sequence: ReactionStepList;
  };
  /** A `{ sequence }` as the manifest and every `Reaction` carry it: one flat list of steps. Only `defineReaction` flattens, so a raw manifest literal spreads the arrays builders return. */
  export type ManifestSequenceDescriptor = {
    sequence: readonly ReactionStepEntry[];
  };

  /** A body as the manifest carries it: one primitive, a flat `{ sequence }` or a `{ progress }`. */
  export type ManifestReactionBody<S = {}> = ReactionBodyScope<S> & (ProgressReactionDescriptor | PrimitiveReactionDescriptor<S> | ManifestSequenceDescriptor);
  /** A reaction body as authored: a `{ progress }`, a primitive, a `{ sequence }` whose list may nest, or an array of steps, which `defineReaction` lowers to a flat `{ sequence }`. An empty array is an inert reaction. */
  export type ReactionBody<S = {}> = (ReactionBodyScope<S> & (ProgressReactionDescriptor | PrimitiveReactionDescriptor<S> | SequenceReactionDescriptor)) | ReactionStepList;
  /** Descriptor produced by `defineReaction`. The `name` field is merged into the descriptor at the top level so the Rust deserializer reads both fields from one flat object. */
  export type NamedReactionDescriptor<S = any> = { name: string; levels?: string[] } & ManifestReactionBody<S>;

  /** Dispatch values published by a state-crossing fire. */
  export type CrossingParams = Readonly<{ rising: RuntimeRead }>;
  /** Dispatch values published while a Number store slot accumulates. */
  export type TickParams = Readonly<{ dt: RuntimeRead }>;
  const activatorsTargetBrand: unique symbol;
  const triggerTargetBrand: unique symbol;
  /** The pawns that caused the current trigger edge (`on.activators`). Legal only before any `wait`. */
  export interface ActivatorsTarget {
    readonly [activatorsTargetBrand]: true;
    /** Damage this fire's activators by a finite, non-negative amount. */
    damage(amount: number, options?: DamageOptions): SubjectTokenCommand;
    /** Add health to this fire's activators. */
    grantHealth(amount: number): SubjectTokenCommand;
    /** Enter an authored life state. */
    setLifeState(name: string): SubjectTokenCommand;
    /** Respawn on the next authoritative tick, preserving inventory. */
    respawn(options?: RespawnOptions): SubjectTokenCommand;
    /** Add `amount` of `resource` to this fire's activators, clamped to each player's limit. */
    grantResource(resource: Resource, amount: number): SubjectTokenCommand;
    /** Take `amount` of `resource` from this fire's activators, clamped at zero without restarting refill. */
    takeResource(resource: Resource, amount: number): SubjectTokenCommand;
    /** Refill `layer` on this fire's activators: omit `amount` to fill to capacity, or add a finite, non-negative `amount`, clamped to capacity. A pawn without that layer warns and is skipped. */
    grantLayer(layer: DefenseLayer, amount?: number): SubjectTokenCommand;
    /** Apply `status` as `script.applyStatus`; a subject without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
    applyStatus(status: Status): SubjectTokenCommand;
    /** Remove every applier's instance of `status`. Host and single player only. */
    clearStatus(status: Status): SubjectTokenCommand;
    /** Add `delta` to this fire's activators' value of a per-owner numeric slot. */
    addSlot(slot: StateRef<number>, delta: number): SubjectTokenCommand;
    /** Sell `transaction` to each of this fire's activators, one after the other: each pays and gets all of it, or is refused. */
    transact(transaction: Transaction): SubjectTokenCommand;
  }
  /** The trigger volume that fired the current edge (`on.trigger`). Legal only before any `wait`. */
  export interface TriggerTarget {
    readonly [triggerTargetBrand]: true;
    /** Arm the volume that fired and clear its once/rearm state. */
    arm(): SubjectTokenCommand;
    /** Disarm the volume that fired. */
    disarm(): SubjectTokenCommand;
  }
  const teleporterTargetBrand: unique symbol;
  export interface TeleporterTarget { readonly [teleporterTargetBrand]: true; arm(): SubjectTokenCommand; disarm(): SubjectTokenCommand; }
  export type TeleportEventParams = Readonly<{ activators: ActivatorsTarget; teleporter: TeleporterTarget }>;
  const seamTargetBrand: unique symbol;
  /** The level seam the event fired on (`on.seam`). Legal only before any `wait`. */
  export interface SeamTarget { readonly [seamTargetBrand]: true; arm(): SubjectTokenCommand; disarm(): SubjectTokenCommand; }
  /** Dispatch values published by a level seam's event: the seam it fired on, and the players it fired for. `arrive` carries the arriving pawn. `waiting`, `ready` and `cancelled` carry every player inside the seam, which is nobody when a wait is given up because the seam emptied. */
  export type SeamEventParams = Readonly<{ activators: ActivatorsTarget; seam: SeamTarget }>;
  const itemSpawnTargetBrand: unique symbol;
  /** The item point whose item was taken (`on.itemSpawn`). Legal only before any `wait`. */
  export interface ItemSpawnTarget {
    readonly [itemSpawnTargetBrand]: true;
    /** Put a fresh item on the point. Does nothing while its item is there. */
    fire(): SubjectTokenCommand;
  }
  /** Dispatch values published when an item point's item is taken: the taker, and the point it was taken from. */
  export type ItemTakenParams = Readonly<{ activators: ActivatorsTarget; itemSpawn: ItemSpawnTarget }>;
  export type TriggerEventParams = Readonly<{ activators: ActivatorsTarget; trigger: TriggerTarget; occupancy: RuntimeRead }>;
  const emitterTargetBrand: unique symbol;
  /** Opaque anchor for where the current named gameplay event happened. Legal only as the `at` of `playSound` and `spawnParticles`. */
  export type EmitterTarget = Readonly<{ readonly [emitterTargetBrand]: true }>;
  /** Dispatch values published by a named gameplay event: weapon, reload, impact, enemy, movement and mover events. */
  export type EmitterParams = Readonly<{ emitter: EmitterTarget }>;
  const playerTargetBrand: unique symbol;
  /** The player a player event fired for (`on.player`): a command target, and the owner `byPlayer(on.player)` reads. Legal only before any `wait`, and only in reactions a player event fires. */
  export interface PlayerTarget {
    readonly [playerTargetBrand]: true;
    /** Damage this event's player by a finite, non-negative amount. */
    damage(amount: number, options?: DamageOptions): SubjectTokenCommand;
    /** Add health to this event's player. */
    grantHealth(amount: number): SubjectTokenCommand;
    /** Enter an authored life state. */
    setLifeState(name: string): SubjectTokenCommand;
    /** Respawn on the next authoritative tick, preserving inventory. */
    respawn(options?: RespawnOptions): SubjectTokenCommand;
    /** Add `amount` of `resource` to this event's player, clamped to their limit. */
    grantResource(resource: Resource, amount: number): SubjectTokenCommand;
    /** Take `amount` of `resource` from this event's player, clamped at zero without restarting refill. */
    takeResource(resource: Resource, amount: number): SubjectTokenCommand;
    /** Refill `layer` on this event's player: omit `amount` to fill to capacity, or add a finite, non-negative `amount`, clamped to capacity. A pawn without that layer warns and is skipped. */
    grantLayer(layer: DefenseLayer, amount?: number): SubjectTokenCommand;
    /** Apply `status` as `script.applyStatus`; a subject without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
    applyStatus(status: Status): SubjectTokenCommand;
    /** Remove every applier's instance of `status`. Host and single player only. */
    clearStatus(status: Status): SubjectTokenCommand;
    /** Add `delta` to this event's player's value of a per-owner numeric slot. */
    addSlot(slot: StateRef<number>, delta: number): SubjectTokenCommand;
    /** Sell `transaction` to this event's player, who pays and gets all of it or is refused. */
    transact(transaction: Transaction): SubjectTokenCommand;
  }
  /** Dispatch values published by a player event (`players().on`): the player it fired for. */
  export type PlayerEventParams = Readonly<{ player: PlayerTarget }>;
  const reactionScopeBrand: unique symbol;
  /** Named reaction with a type-only, contravariant dispatch-scope marker. */
  export type Reaction<S = {}> = NamedReactionDescriptor<S> & { readonly [reactionScopeBrand]?: (scope: S) => void };

  // Shared fluent-expression IR skin. This vocabulary lowers to the existing closed
  // RuntimeValue op set; boolean composition is represented exclusively with
  // `select` nodes.
  const numBrand: unique symbol;
  const boolBrand: unique symbol;
  const sourceBrand: unique symbol;
  const impactEventBrand: unique symbol;
  const effectBrand: unique symbol;
  export type NumberValue = number | NumberRef | RuntimeValue;
  export type BoolValue = boolean | BoolRef | RuntimeValue;
  export interface NumberRef {
    readonly [numBrand]: true;
    plus(n: NumberValue): NumberRef;
    minus(n: NumberValue): NumberRef;
    times(n: NumberValue): NumberRef;
    dividedBy(n: NumberValue): NumberRef;
    clamp(lo: NumberValue, hi: NumberValue): NumberRef;
    lerp(to: NumberValue, t: NumberValue): NumberRef;
    lt(n: NumberValue): BoolRef;
    le(n: NumberValue): BoolRef;
    gt(n: NumberValue): BoolRef;
    ge(n: NumberValue): BoolRef;
    eq(n: NumberValue): BoolRef;
    ne(n: NumberValue): BoolRef;
  }
  export interface BoolRef {
    readonly [boolBrand]: true;
    and(other: BoolValue): BoolRef;
    or(other: BoolValue): BoolRef;
    not(): BoolRef;
    select(whenTrue: NumberValue, whenFalse: NumberValue): NumberRef;
  }
  export type RuntimeExpressionRefs = Readonly<{
    number(value: RuntimeValue): NumberRef;
    bool(value: RuntimeValue): BoolRef;
  }>;
  /** Independent shot multipliers. Omitted axes use 1; expressions may read only `activation.charge`. */
  export type ActivationShotScale = Readonly<{
    /** Direct or splash damage multiplier, applied once. Finite range: [0, 64]. */
    damage?: NumberValue;
    /** Hitscan distance or projectile travel cap multiplier. Finite range: (0, 64]. */
    range?: NumberValue;
    /** Projectile travel-speed multiplier. Finite range: (0, 64]. */
    projectileSpeed?: NumberValue;
    /** Projectile swept collision-radius multiplier. Finite range: (0, 64]. */
    projectileRadius?: NumberValue;
    /** Projectile visual-size multiplier; collision and splash radius are independent. Finite range: (0, 64]. */
    projectileSize?: NumberValue;
    /** Direct and splash knockback-speed multiplier. Finite range: [0, 64]. */
    knockbackSpeed?: NumberValue;
    /** Per-shot ammo, heat, or cell-cost multiplier. Finite range: (0, 64]; positive ammo costs round up. */
    resourceCost?: NumberValue;
  }>;

  /** Shot options. Multipliers accept finite literals, fluent refs, or numeric `runtime.*` IR. */
  export type ActivationShotOptions = Readonly<{
    /** Independent multipliers, defaulting to 1. Only the read-only `charge` input is allowed. */
    scale?: ActivationShotScale;
  }>;

  /** Closed weapon-action data builders. Programs allow at most 64 steps and 16 shots. */
  export type Activation = Readonly<{
    /** Normalized start-to-release charge in [0, 1]; uncharged actions read 1. No state-store reads or writes. */
    charge: NumberRef;
    /** Build an ordinary shot. First and last steps must be shots, with a positive wait between shots. */
    shot(options?: ActivationShotOptions): ActivationStepDescriptor;
    /** Build a wait in milliseconds: finite (0, 60000], rounded up to whole ticks. Total quantized waits are at most 60 seconds. */
    wait(durationMs: number): ActivationStepDescriptor;
  }>;

  /** Pure weapon-action builders; no callbacks or gameplay execution. */
  export const activation: Activation;

  /** `glow.pulse` options. The engine rejects unknown keys. */
  export type PulseGlowOptions = Readonly<{
    /** Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
    min: number;
    /** Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
    max: number;
    /** Milliseconds one full rise and fall takes. Finite, above 0. */
    periodMs: number;
    /** Linear `[r, g, b]` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged. */
    color?: readonly [number, number, number];
  }>;

  /** `glow.flicker` options. The engine rejects unknown keys. */
  export type FlickerGlowOptions = Readonly<{
    /** Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
    min: number;
    /** Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
    max: number;
    /** Runs of the 8-step pattern per second. Finite, above 0. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`. */
    rate: number;
    /** Linear `[r, g, b]` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged. */
    color?: readonly [number, number, number];
  }>;

  /** Builders for what a model's glowing materials do. */
  export type GlowBuilders = Readonly<{
    /** Hold one strength. Strength 0 keeps the material dark; declaring no glow leaves it as authored. Legal wherever a glow is. */
    steady(options: GlowLevel): Glow;
    /** Swell smoothly between `min` and `max`, looping. Legal wherever a glow is. */
    pulse(options: PulseGlowOptions): Glow;
    /** Stutter irregularly between `min` and `max`, looping. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`. Legal wherever a glow is. */
    flicker(options: FlickerGlowOptions): Glow;
    /** Run through authored strengths, blending between neighbours. Legal wherever a glow is. */
    curve(options: CurveGlow): Glow;
    /** Follow the weapon's heat from `cold` to `hot`. Legal only on `weapon.glow`, and only with a `heat` resource, or with `visualHeat` on a weapon without one. */
    byHeat(options: HeatGlow): UnchargedGlow;
    /** Follow the held charge from `idle`, a level or any other weapon glow, to `full`. Legal only on `weapon.glow`, and only when a lane of the weapon or of one of its modes has `charge`. */
    byCharge(options: ChargeGlow): WeaponGlow;
    /** Follow the weapon's magazine, or its carried resource count when magazineless, from `empty` to `full`. Legal only on `weapon.glow`, and only with an `ammo` block. */
    byAmmo(options: AmmoGlow): UnchargedGlow;
  }>;

  /** Builders for what a model's glowing materials do. Each returns plain data; none runs per frame. */
  export const glow: GlowBuilders;

  /** Opaque closed impact effect. Construct through TargetHandle, SourceHandle, `set`, or `update`. */
  export interface Effect { readonly [effectBrand]: true; }
  export type GatedEffect = { when?: BoolRef; do: readonly Effect[] };
  export type EffectOrGroup = Effect | GatedEffect;
  export type ImpactEventFilter = { tag?: string; levels?: readonly string[] };
  export type ImpactEventOverrideFilter = { tag: string; levels?: readonly string[] };
  export interface TargetHandle {
    readonly healthBefore: NumberRef;
    readonly healthAfter: NumberRef;
    readonly maxHealth: NumberRef;
    despawn(opts?: { afterMs?: number }): Effect;
    /** Draw the mesh animation state `clip`. On a living enemy it is a short flinch: the enemy stands still and attacks nothing until the clip has played through or 600 ms have passed, whichever is sooner, then draws its own animation again. On a staggered enemy it does nothing. A dead one keeps it. */
    playAnim(clip: string): Effect;
    /** Clamp to the health range. A positive stored result re-arms HP death detection; zero preserves its latch. A settled stateless NPC refuses revival. Health writes preserve named life states. Literals must be finite, and non-finite IR arithmetic resolves to zero. */
    setHealth(value: NumberValue, opts?: { afterMs?: number }): Effect;
    /** Add health to the hit entity through the grant chokepoint pickups use, so a mend weapon heals what it hits: `impact.target.grantHealth(impact.raw)`. A target without health warns and skips; a settled stateless NPC refuses revival. Health grants leave named life states in place. Target layer and ammo grants do not exist. */
    grantHealth(amount: NumberValue): Effect;
    /** Whether the target NPC already occupies this state when the impact is evaluated. */
    inLifeState(name: string): BoolRef;
    /** Enter an authored NPC life state. Omit `afterMs` for an immediate change; a present zero defers it. */
    setLifeState(name: string, opts?: { afterMs?: number }): Effect;
    /** Adjust this faction's sentiment toward another impact recipient. Negative values degrade the relationship; positive values strengthen its bond. */
    adjustSentimentToward(toward: TargetHandle | SourceHandle, delta: NumberValue): Effect;
    state(name: string): NumberRef;
    /** The impact target's own layer, read before this fire's effects: `current` and `capacity`. A target without that layer reads 0; a bad reference drops the policy at install. */
    defense(layer: DefenseLayer): Readonly<{ current: NumberRef; capacity: NumberRef }>;
    setState(name: string, value: NumberValue): Effect;
    /** Whether the target carries a live instance of `status`, from any applier, at this fire. A bad reference drops the policy at install. */
    hasStatus(status: Status): BoolRef;
    /** Apply `status` to the target. The applier is this impact's damager, or with none its source id (`fluid.<name>`, `script.applyDamage`); one applier's applications on one fixed tick count once. A target at health ≤ 0 accepts none. */
    applyStatus(status: Status): Effect;
    /** Remove every applier's instance of `status` from the target. */
    clearStatus(status: Status): Effect;
    /** Throw `effect` once where the hit landed, along its normal and direction, on every peer. A hit with no point, as from script damage, throws at the target's body centre, upward. Listed before or after `despawn`, it throws at the same place. */
    spawnParticles(effect: ParticlesHandle): Effect;
  }
  export interface SourceHandle {
    readonly [sourceBrand]: true;
    /** Add health to the impact damager. A fire with no damager skips this effect. Every impact runs its policies whatever produced it. Script `applyDamage` evaluates on the host where it lands (in-tick right after its damage, otherwise at the next tick start or frame end) and has no damager, so a grant on it reaches no one. A status tick's damager is its applier, so a grant there reaches the applier. */
    grantHealth(amount: NumberValue): Effect;
    /** Add `amount` of `resource` to the impact damager, clamped to their limit. A fire with no damager skips this effect. */
    grantResource(resource: Resource, amount: NumberValue): Effect;
    /** Take `amount` of `resource` from the impact damager, clamped at zero without restarting refill. A fire with no damager skips this effect. */
    takeResource(resource: Resource, amount: NumberValue): Effect;
    /** Refill `layer` on the impact damager: omit `amount` to fill to capacity, or add `amount`, clamped to capacity. The capacity is evaluated when the grant applies. A damager without that layer warns and skips; a fire with no damager skips this effect. */
    grantLayer(layer: DefenseLayer, amount?: NumberValue): Effect;
    /** Whether the damager is a player pawn in life state `name` at this fire. False for a damager that is not a player. An unknown name skips the policy. */
    inLifeState(name: string): BoolRef;
    /** Put the damager player pawn into life state `name` in-tick, as `setLifeState`: a change restarts its elapsed time, the current state is a no-op. A fire with no damager skips it; a damager lacking the state warns and skips. */
    setLifeState(name: string): Effect;
    /** Adjust this faction's sentiment toward another impact recipient. Negative values degrade the relationship; positive values strengthen its bond. */
    adjustSentimentToward(toward: TargetHandle | SourceHandle, delta: NumberValue): Effect;
  }
  /** One impact's facts. `amount` is points dealt: the total drained from layers and health after type multipliers and resistances. `raw` is the incoming amount after hit zones, before the friendly-fire row, type and layers; `absorbed` is the layers' share of `amount`; `broke` is true when this hit took some layer from above zero to zero; `damageScale` is the friendly-fire row's damage scale on this hit, 1 with no row; `type(damageType)` is true when the hit dealt that type, the mod's default included; `status(h)` is true when this impact is a tick of `h`, the guard that keeps an igniting policy from reapplying a burn from its own ticks. */
  export type Impact = Readonly<{ target: TargetHandle; source: SourceHandle; amount: NumberRef; raw: NumberRef; absorbed: NumberRef; broke: BoolRef; damageScale: NumberRef; type(damageType: DamageType): BoolRef; status(status: Status): BoolRef }>;
  export interface ImpactEvent {
    readonly kind: "impact";
    readonly isOverride: boolean;
    readonly levels?: readonly string[];
    readonly [impactEventBrand]: true;
    override(filter: ImpactEventOverrideFilter, build: (impact: Impact) => readonly EffectOrGroup[]): ImpactEvent;
  }

  /** Crossing condition: fires when the watched slot crosses the threshold in one direction. Exactly one of `below`/`above` is given. `max` is the denominator the threshold is a fraction of; omit it for a raw-value comparison (`max` defaults to `1.0`). */
  export type CrossingCondition =
    | { below: number; above?: never; max?: number; edge?: "both" }
    | { above: number; below?: never; max?: number; edge?: "both" };
  export type CrossingOptions = { edge?: "both" };

  /** A threshold-form watcher. Its wire discriminator is the required `slot`; exactly one threshold field is present. */
  export type ThresholdCrossingDescriptor = {
    slot: string;
    predicate?: never;
    max?: number;
    edge?: string;
    fire: string[];
    levels?: string[];
  } & (
    | { below: number; above?: never }
    | { above: number; below?: never }
  );

  /** A predicate-form watcher. Its wire discriminator is the required `predicate`; it has no threshold slot. */
  export type PredicateCrossingDescriptor = {
    predicate: RuntimeValue;
    slot?: never;
    below?: never;
    above?: never;
    max?: never;
    edge?: string;
    fire: string[];
    levels?: string[];
  };

  /** A state-crossing watcher entry as it appears in `setupLevel().crossings` or `ModManifest.crossings`. Threshold and predicate forms are discriminated by `slot` versus `predicate`. */
  export type CrossingDescriptor = ThresholdCrossingDescriptor | PredicateCrossingDescriptor;

  /** Bundle returned from `setupLevel`. The engine deserializes this shape in one pass at level load. */
  export type LevelManifest = {
    reactions: NamedReactionDescriptor[];
    events?: readonly ImpactEvent[];
    crossings?: CrossingDescriptor[];
    /** Level trigger events, keyed by volume: build each with a trigger member's `on`. A tag-keyed entry belongs in `ModManifest.triggerEvents` (`defineTriggerEvent`) and is rejected here. */
    triggerEvents?: VolumeTriggerEventDescriptor[];
    teleportEvents?: TeleportEventDescriptor[];
    /** Level seam events, keyed by seam: build each with a seam member's `on`. */
    seamEvents?: SeamEventDescriptor[];
    /** Item point events, keyed by point: build each with an item point member's `on`. */
    itemEvents?: ItemEventDescriptor[];
    triggerPools?: TriggerPoolDescriptor[];
    /** Per-player events, built with `players().on`. A level's entries belong to that level; an entry carrying `levels` is skipped with a warning (its siblings install). */
    playerEvents?: PlayerEventDescriptor[];
    /** NPC state-entry events for this level, built with `npcs().on`. */
    npcEvents?: readonly NpcEventDescriptor[];
    /** Per-level UI trees (name + `AnchoredTree` + optional `alwaysOn` / `hideBelow`). Optional; same shape as `ModManifest.uiTrees` but level-scoped (cleared on unload). Malformed entries are logged and skipped. */
    uiTrees?: ReadonlyArray<ModUiTree>;
  };

  /** Build a named reaction descriptor. Pure: returns a plain object, no FFI.
   * `descriptor` accepts one body shape: `progress`, `primitive`, `sequence`, or
   * an array of steps, which lowers to a `sequence`; nested arrays flatten, and
   * an empty array is an inert reaction. A list entry that is not a step
   * throws. Any other body, a misspelled key or an empty object `{}` included,
   * passes through, and the level load skips that one reaction with a warning.
   * `name` is optional; when omitted a deterministic, run-stable id is derived
   * from the lowered body. Unnamed reactions with the same body are one
   * reaction, which runs once each time it fires; name them to have each run.
   * An explicit `name` wins over a body's own. Use explicit names when TS and
   * Luau scripts must agree. The returned handle can be passed to
   * `Button.onPress` or crossing `fire` entries.
   * @param name Stable event/reaction name consumed by dispatch. Optional.
   * @param descriptor Reaction body data consumed later by Rust. */
  export function defineReaction<S = {}>(descriptor: ReactionBody<S>): Reaction<S>;
  export function defineReaction(tracer: (params: CrossingParams) => ReactionBody<CrossingParams>): Reaction<CrossingParams>;
  export function defineReaction(tracer: (params: TriggerEventParams) => ReactionBody<TriggerEventParams>): Reaction<TriggerEventParams>;
  export function defineReaction(tracer: (params: TeleportEventParams) => ReactionBody<TeleportEventParams>): Reaction<TeleportEventParams>;
  export function defineReaction(tracer: (params: SeamEventParams) => ReactionBody<SeamEventParams>): Reaction<SeamEventParams>;
  export function defineReaction(tracer: (params: ItemTakenParams) => ReactionBody<ItemTakenParams>): Reaction<ItemTakenParams>;
  export function defineReaction(tracer: (params: EmitterParams) => ReactionBody<EmitterParams>): Reaction<EmitterParams>;
  export function defineReaction(tracer: (params: PlayerEventParams) => ReactionBody<PlayerEventParams>): Reaction<PlayerEventParams>;
  /** Define a pure impact-policy descriptor. Omit `id` only in a TypeScript direct top-level binding declaration; scripts-build supplies that binding's name. Register it only by returning it through `events`. */
  export function defineImpactEvent(
    filter: ImpactEventFilter,
    build: (impact: Impact) => readonly EffectOrGroup[],
  ): ImpactEvent;
  export function defineImpactEvent(
    id: string,
    filter: ImpactEventFilter,
    build: (impact: Impact) => readonly EffectOrGroup[],
  ): ImpactEvent;
  export function defineReaction<S = {}>(name: string, descriptor: ReactionBody<S>): Reaction<S>;
  export function defineReaction(name: string, tracer: (params: CrossingParams) => ReactionBody<CrossingParams>): Reaction<CrossingParams>;
  export function defineReaction(name: string, tracer: (params: TriggerEventParams) => ReactionBody<TriggerEventParams>): Reaction<TriggerEventParams>;
  export function defineReaction(name: string, tracer: (params: TeleportEventParams) => ReactionBody<TeleportEventParams>): Reaction<TeleportEventParams>;
  export function defineReaction(name: string, tracer: (params: SeamEventParams) => ReactionBody<SeamEventParams>): Reaction<SeamEventParams>;
  export function defineReaction(name: string, tracer: (params: ItemTakenParams) => ReactionBody<ItemTakenParams>): Reaction<ItemTakenParams>;
  export function defineReaction(name: string, tracer: (params: EmitterParams) => ReactionBody<EmitterParams>): Reaction<EmitterParams>;
  export function defineReaction(name: string, tracer: (params: PlayerEventParams) => ReactionBody<PlayerEventParams>): Reaction<PlayerEventParams>;

  /** Mod-global trigger event: a standing rule keyed by tag, accepted only in `ModManifest.triggerEvents`. Build it with `defineTriggerEvent`. */
  export type TriggerEventDescriptor = { tag: string; event: "enter" | "exit"; fire: string[]; levels?: string[] };
  /** Level trigger event: one volume's edge, keyed by the member's id. Build it with a trigger member's `on`; accepted only in `setupLevel`'s `triggerEvents`. */
  export type VolumeTriggerEventDescriptor = { trigger: EntityId; event: "enter" | "exit"; fire: string[] };
  /** A reaction a trigger edge fires: a sourceless or trigger-scoped handle, or a bare name. */
  export type TriggerEventReaction = Reaction<{}> | Reaction<TriggerEventParams> | string;
  /** Authored form of `defineTriggerEvent`. */
  export type TriggerEventRule = { tag: string; event: "enter" | "exit"; fire: TriggerEventReaction[]; levels?: string[] };
  /** A seeded trap-pool declaration; exactly one arming form is required. */
  export type TriggerPoolDescriptor = { tag: string; arm?: number; armPercentage?: number; levels?: string[] };
  /** Declare a mod-global trigger event: every volume carrying `tag` fires `fire` on `event`, in each level the `levels` selector matches (every level when omitted). Return it from `ModManifest.triggerEvents`; a level binds its own volumes with a trigger member's `on`. */
  export function defineTriggerEvent(rule: TriggerEventRule): TriggerEventDescriptor;

  /** Kinds a group command addresses. */
  export type GroupKind = "npc" | "player";
  /** One group command: a primitive descriptor carrying `kind` (and an optional `tag` filter) instead of a target. Legal both as a reaction body and directly as a sequence entry; the group resolves when the command takes effect, so NPCs spawned or players joined before then are included. */
  export type GroupCommand = { primitive: string; kind: GroupKind; tag?: string; args: Record<string, unknown> };
  /** The subject a token command addresses: this fire's activators, the volume that fired, the teleporter that fired, the seam or item point it fired on, or the event's player. */
  export type SubjectTokenTarget = "@activators" | "@trigger" | "@teleporter" | "@seam" | "@itemSpawn" | "@player";
  /** One subject-token command (`on.activators`, `on.trigger`, `on.teleporter`, `on.seam`, `on.itemSpawn`, `on.player`): a primitive descriptor whose `target` names the fire's subject. Legal both as a reaction body and directly as a sequence entry, but only before any `wait`, because the fire context does not survive one. */
  export type SubjectTokenCommand = { primitive: string; target: SubjectTokenTarget; args: Record<string, unknown> };
  /** Selects the NPCs a group command reaches. Omit `tag` for every NPC. */
  export type NpcGroupFilter = { tag?: string };
  /** Typed, additive partial for NPC state updates. */
  export type NpcStateUpdateArgs = { aggro?: boolean };
  /** Brain-driven characters that are not players, whatever their faction sentiment. Opaque: no members, no length. Commands run on the host and in single player only. */
  export interface NpcGroup {
    /** Queue a declared set for the next authoritative tick; the matching NPCs are captured when the step runs. */
    equip(set: Equipment): GroupCommand;
    /** Queue an explicit carried-weapon switch for the next authoritative tick; the matching NPCs are captured when the step runs. */
    wield(weapon: WeaponEntityDescriptor): GroupCommand;
    /** Fire named reactions on the host for each matching NPC's entry into the source state. Return the event under `npcEvents`. */
    on(source: NpcEventSource, fire: readonly NpcEventReaction[]): NpcEventDescriptor;
    /** Apply a typed partial to each NPC's state. */
    update(fields: NpcStateUpdateArgs): GroupCommand;
    /** Damage each NPC by a finite, non-negative amount. */
    damage(amount: number, options?: DamageOptions): GroupCommand;
    /** Apply `status` to each NPC as `script.applyStatus`; one without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
    applyStatus(status: Status): GroupCommand;
    /** Remove every applier's instance of `status` from each NPC. Host and single player only. */
    clearStatus(status: Status): GroupCommand;
  }
  const npcEventSourceBrand: unique symbol;
  /** An NPC event source built with `entersLifeState`. */
  export type NpcEventSource = Readonly<{ readonly [npcEventSourceBrand]: true }>;
  /** A reaction name or a handle that needs no event subject. */
  export type NpcEventReaction = Reaction<{}> | string;
  /** One `npcEvents` entry, built with `npcs().on`. */
  export type NpcEventDescriptor = { tag?: string; source: { kind: "entersLifeState"; state: string }; fire: string[] };
  /** Fire when an NPC enters `name` through an impact policy. */
  export function entersLifeState(name: string): NpcEventSource;
  /** Leave `body` unset for a living NPC. Corpse shots pass by default and splash hits. */
  export type NpcLifeStateProfile =
    | { body?: "down"; shots?: never; splash?: never }
    | { body: "corpse"; shots?: "pass" | "stop"; splash?: "hit" | "pass" };
  /** Options for relocating a player to its seat placement on the next tick. `health` lies in (0, max] and defaults to the pawn's maximum; a value outside that range, or a non-finite one, warns and restores the maximum. `lifeState` names the state to enter at elapsed zero and defaults to the descriptor's `initial`. */
  export type RespawnOptions = { health?: number; lifeState?: string };
  /** Every player pawn bound to a seat; a seat in a disconnect hold is skipped, and single player reaches the local pawn. Opaque: no members, no length. Commands run on the host and in single player only. */
  export interface PlayerGroup {
    /** Damage each player by a finite, non-negative amount. */
    damage(amount: number, options?: DamageOptions): GroupCommand;
    /** Add health to each player. */
    grantHealth(amount: number): GroupCommand;
    /** Enter an authored life state. */
    setLifeState(name: string): GroupCommand;
    /** Respawn on the next authoritative tick, preserving inventory. */
    respawn(options?: RespawnOptions): GroupCommand;
    /** Add `amount` of `resource` to each player, clamped to their limit. */
    grantResource(resource: Resource, amount: number): GroupCommand;
    /** Take `amount` of `resource` from each player, clamped at zero without restarting refill. */
    takeResource(resource: Resource, amount: number): GroupCommand;
    /** Refill `layer` on each player: omit `amount` to fill to capacity, or add a finite, non-negative `amount`, clamped to capacity. A player without that layer warns and is skipped. */
    grantLayer(layer: DefenseLayer, amount?: number): GroupCommand;
    /** Apply `status` as `script.applyStatus`; a subject without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
    applyStatus(status: Status): GroupCommand;
    /** Remove every applier's instance of `status`. Host and single player only. */
    clearStatus(status: Status): GroupCommand;
    /** Add `delta` to each player's value of a per-owner numeric slot. */
    addSlot(slot: StateRef<number>, delta: number): GroupCommand;
    /** Fire `fire` once per player whenever `edge`'s condition crosses for that player, or, for `assistReceived()` / `assistGiven()`, once per completed assist on its target or helper, or, for `pickedUp(item?)`, once per item taken, or, for `shotFired(weapon?)`, once per shot, or, for `transacted(transaction?)` / `refused(what?)`, once per try at buying, or, for `requested(request)`, once per ask. Evaluated on the host (and in single player) once per authoritative tick, after the tick settles; a connected client registers nothing. Effective only when returned under a manifest's `playerEvents`; `options.levels` scopes a `ModManifest` entry. */
    on(edge: PlayerEventEdge, fire: PlayerEventReaction[], options?: PlayerEventOptions): PlayerEventDescriptor;
  }
  /** The edge a player event fires on: `becomes` (false → true) or `ceases` (true → false). */
  export type PlayerEventEdgeWord = "becomes" | "ceases";
  /** A discrete player-event source: an assist completed on this player (`assistReceived`) or by this player (`assistGiven`), an item this player took (`pickedUp`), a shot or melee swing this player made (`shotFired`), something they bought (`transacted`) or could not buy (`refused`), or something they asked for (`requested`). */
  export type PlayerEventDiscreteWord = "assistReceived" | "assistGiven" | "pickedUp" | "shotFired" | "transacted" | "refused" | "requested";
  const playerEventEdgeBrand: unique symbol;
  /** What a player event fires on. Build it with `becomes(cond)`, `ceases(cond)`, `assistReceived()`, `assistGiven()`, `pickedUp(item?)`, `shotFired(weapon?)`, `transacted(transaction?)`, `refused(what?)` or `requested(request)`. */
  export type PlayerEventEdge = Readonly<{ readonly [playerEventEdgeBrand]: true }>;
  /** A reaction a player event fires: a sourceless or player-event-scoped handle, or a bare name. */
  export type PlayerEventReaction = Reaction<{}> | Reaction<PlayerEventParams> | string;
  /** `levels` scopes a `ModManifest` entry to matching map tags; a level script's entry must omit it. */
  export type PlayerEventOptions = { levels?: string[] };
  /** One `playerEvents` entry, as `players().on` builds it. A discrete source carries no condition; `pickedUp`, `shotFired`, `transacted` and `refused` may name the one item, weapon or transaction they hear, and `requested` names its request and may carry a `when`. */
  export type PlayerEventDescriptor =
    | { edge: PlayerEventEdgeWord; condition: RuntimeValue; fire: string[]; levels?: string[] }
    | { edge: PlayerEventDiscreteWord; item?: string; weapon?: string; transaction?: string; request?: string; when?: RuntimeValue; fire: string[]; levels?: string[] };
  /** Test the evaluated player in player events, or the local player in crossings. */
  export function inLifeState(name: string): BoolRef;
  /** Fire when `cond` turns true for a player. Inside `cond`, a plain read of a per-player slot (an engine player slot or a mod per-owner slot) means the player being evaluated. A player first observed while `cond` holds fires too, so guard a milestone with a condition its fire makes false. */
  export function becomes(cond: BoolRef): PlayerEventEdge;
  /** Fire when `cond` turns false for a player who was observed with it true. Inside `cond`, a plain read of a per-player slot means the player being evaluated. */
  export function ceases(cond: BoolRef): PlayerEventEdge;
  /** Fire when an assist completes on a player: `on.player` is the target. The completion applies in that tick's player-event pass before any condition is evaluated, so that tick's conditions see the fire's writes; it changes no life state or health itself. No condition. */
  export function assistReceived(): PlayerEventEdge;
  /** Fire when a player completes an assist: `on.player` is the helper. Fires right after the target's `assistReceived()` subscriptions. No condition. */
  export function assistGiven(): PlayerEventEdge;
  /** Fire on a player who took an item, once per take and after the item gave: `on.player` is the taker. A refused item, and an enemy picked up, fire nothing. `item` hears that item alone; omit it to hear every one. No condition. */
  export function pickedUp(item?: EntityTypeDescriptor): PlayerEventEdge;
  /** Fire on a player once per shot, however many pellets, and once per melee swing, hit or miss: `on.player` is the shooter. An empty gun's click is no shot. `weapon` hears that weapon alone; omit it to hear every one. No condition. */
  export function shotFired(weapon?: WeaponEntityDescriptor): PlayerEventEdge;
  /** Fire on a player once per sale that went through, after everyone's counts moved: `on.player` is who paid. `transaction` hears that one alone; omit it to hear every sale, an item bought off its point among them, which fires `pickedUp` too. A reaction that buys again is heard on the next tick. No condition. */
  export function transacted(transaction?: Transaction): PlayerEventEdge;
  /** Fire on a player who tried to buy and was sold nothing: short of the price, no use for it, dead, or beaten to it. `what` hears one transaction or one item for sale alone; omit it to hear every refusal. A free item left lying fires nothing. No condition. */
  export function refused(what?: Transaction | EntityTypeDescriptor): PlayerEventEdge;
  /** Fire on a player who asked for `request` from a button or a text entry: `on.player` is the asker. `when` is a condition over them that must hold; of two events that hear one press, both read theirs before either reaction runs. A dead or downed player's request is heard too, so refuse it with `when` where that is wrong. */
  export function requested(request: PlayerRequest, options?: { when?: BoolRef }): PlayerEventEdge;
  /** Address NPCs, optionally narrowed to those carrying `tag`. Resolved when each command takes effect, sequence steps included. */
  export function npcs(filter?: NpcGroupFilter): NpcGroup;
  /** Address every seat-bound player pawn. Resolved when each command takes effect, sequence steps included. */
  export function players(): PlayerGroup;
  /** Enroll the rest of this sequence body with the host scheduler and stop; the remaining steps resume after `durationMs` (rounded up to whole authoritative ticks). `interruptible` (default `false`) lets the reaction's paired trigger Exit edge cancel the remaining steps while parked. */
  export function wait(durationMs: number, opts?: { interruptible?: boolean }): SequenceStep[];
  /** Dispatch a named reaction by handle or name from inside a sequence body, resolved exactly as a trigger member's `on` resolves its `fire` entries. `Reaction<{}>` (not `Reaction<S>`) makes firing a scoped reaction a compile-time error. Given a transaction or a player request it asks the host for it, for the player who pressed, and the body goes on without waiting for the answer; only what a button or a text entry runs may ask. */
  export function fire(reaction: Reaction<{}> | Transaction | PlayerRequest | string): SequenceStep[];

  /** Stamp a shared map-tag scope onto each reaction in a plain list. `tags` are matched against `ModMapEntry.tags`; omit scoping for every level. */
  export function scopeReactions<S>(
    tags: string[],
    list: Reaction<S>[],
  ): Reaction<S>[];

  // -------------------------------------------------------------------------
  // State-store declarations. `defineStore` is special-cased in the typedef
  // generator: per-slot value types live only in the
  // runtime `schema` argument, absent at typedef emission, so the typed state
  // reference map is supplied by this hand-written generic instead of registry
  // emission.

  const stateRefValueBrand: unique symbol;
  const writableStateRefBrand: unique symbol;
  export type ScalarStateValue = number | boolean | string;
  export type NumericArrayStateValue = ReadonlyArray<number>;
  export type StateRefKind = "number" | "boolean" | "string" | "enum" | "array";
  /** The wire owner a `byPlayer` read or write addresses. */
  export type OwnerToken = "@impact.source" | "@player" | "@assist.helper" | "@assist.target";
  export type OwnerAddressedComputedRef<T> = { readonly slot: string; readonly kind: StateRefKind; readonly owner: OwnerToken; readonly [stateRefValueBrand]: T };
  export type OwnerAddressedRef<T> = OwnerAddressedComputedRef<T> & { readonly [writableStateRefBrand]: T };
  export type ComputedRef<T> = { readonly slot: string; readonly kind: StateRefKind; readonly [stateRefValueBrand]: T };
  export type Ref<T> = ComputedRef<T> & { readonly [writableStateRefBrand]: T };
  export type StateRef<T> = ComputedRef<T> | Ref<T>;
  /** An engine catalog list: one row of state refs per index, up to its capacity. Each row's `present` says whether the row holds anything. Render rows with `forEach` from `"postretro/ui"`. */
  export interface StateList<Row> extends ReadonlyArray<Row> { readonly __list: string }
  /** Who `byPlayer` addresses: the impact damager (`impact.source`), a player event's player (`on.player`), or a side of an assist pair expression (`assist.helper`, `assist.target`). */
  export type PlayerOwner = SourceHandle | PlayerTarget | AssistSide;
  /** A per-player engine slot. A plain read means the local player (HUD binds, crossings, impact policies), or the evaluated player inside a player-event condition; `byPlayer(on.player)` in a player-event reaction, or `byPlayer(impact.source)` in an impact policy, reads that player's value. */
  export type PlayerComputedRef<T> = ComputedRef<T> & { byPlayer(owner: PlayerOwner): OwnerAddressedComputedRef<T> };
  /** Writable form of `PlayerComputedRef`. */
  export type PlayerRef<T> = Ref<T> & { byPlayer(owner: PlayerOwner): OwnerAddressedRef<T> };
  type StoreComputedRef<T> = ComputedRef<T> & { byPlayer(owner: PlayerOwner): OwnerAddressedComputedRef<T> };
  /** Something the engine counts for a player. `amount(n)` makes an entry for `gives`, `ifOwned` and a transaction's `cost`, which takes resources and number slots alone: `n` is a literal or a Number expression over the player it is read for. */
  export type Countable = { amount(amount: NumberValue): AmountEntry };
  type StoreRef<T> = Ref<T> & { byPlayer(owner: PlayerOwner): OwnerAddressedRef<T> } & ([T] extends [number] ? Countable : {});

  /** One slot inside a `defineStore` schema. Every slot needs `default`. `type: "number"` accepts a finite numeric default plus optional inclusive `range: [min, max]`; `"boolean"` and `"string"` require matching defaults; `"enum"` requires non-empty `values` and a default in that list; `"array"` is a finite-number array. `persist: true` saves a global slot in the world file and a per-owner slot in the character; `persist: "run"` saves a global slot in the current run and is refused on a per-owner slot. On connected clients, `perOwner: true, persist: true` saves the local owner's value every ~60 seconds and on clean exit; it travels via that player's join seed. `readonly` blocks script writes. `perOwner: true` gives each player seat an independent host-side value and permits only omitted `network` or `network: "ownerPrivate"`; `network: "shared"` is for global slots. A mod-owned persisted writable or replicated slot requires a minted `<mod-root>/identity.json` entry; run `postretro mint-identity <mod>` and keep its durable key across renames. */
  export type StoreSlotSchema = (
    | { type: "number"; readonly?: boolean; network?: "shared"; perOwner?: false; persist?: boolean | "run"; accumulate?: never }
    | { type: "number"; readonly?: boolean; network?: "ownerPrivate"; perOwner: true; persist?: boolean; accumulate?: never }
    | { type: "number"; readonly?: false; network?: "shared"; perOwner?: false; persist?: boolean | "run"; accumulate: (t: TickParams) => RuntimeValue }
    | { type: "boolean" | "string" | "enum" | "array"; readonly?: boolean; network?: "shared"; perOwner?: false; persist?: boolean | "run"; accumulate?: never }
    | { type: "boolean" | "string" | "enum" | "array"; readonly?: boolean; network?: "ownerPrivate"; perOwner: true; persist?: boolean; accumulate?: never }
  ) & Record<string, unknown>;

  /** Plain declaration data returned through `ModManifest.stores`. */
  export type StoreDeclaration = { namespace: string; schema: Record<string, StoreSlotSchema> };

  /** Maps one schema slot's `type` discriminant to its handle value type:
   * `{type:"number"}` → number ref, `{type:"boolean"}` →
   * boolean ref, `array` → numeric-array ref, and `string`/`enum` →
   * string ref. Slots with `readonly: true` produce `ComputedRef<T>`;
   * all other slots produce `Ref<T>`. */
  export type StoreStateRefForSlot<Slot, T> =
    Slot extends { readonly: true } ? StoreComputedRef<T> : StoreRef<T>;

  export type StateValueForSlot<Slot> =
    Slot extends { type: "number" } ? StoreStateRefForSlot<Slot, number> :
    Slot extends { type: "boolean" } ? StoreStateRefForSlot<Slot, boolean> :
    Slot extends { type: "array" } ? StoreStateRefForSlot<Slot, ReadonlyArray<number>> :
    StoreStateRefForSlot<Slot, string>;

  const storeDefinitionBrand: unique symbol;
  /** Frozen store handle whose enumerable keys are its schema's slot refs. Pass it to `defineMod({ stores: [store] })`. */
  export type StoreDefinition<S extends Record<string, StoreSlotSchema>> = {
    readonly [K in keyof S]: StateValueForSlot<S[K]>;
  } & {
    readonly [storeDefinitionBrand]: S;
  };
  type StoreDefinitionHandle = { readonly [storeDefinitionBrand]: unknown };
  export type ModManifestInput = Omit<ModManifest, "stores"> & {
    readonly stores?: readonly (StoreDeclaration | StoreDefinitionHandle)[];
  };

  /** Build a frozen state-store handle. Omit `namespace` only in a TypeScript direct top-level binding declaration; scripts-build supplies that binding's name. Pure: calling it performs no FFI and changes no engine state. `namespace` prefixes returned refs as `namespace.slotName`; `schema` declares slot names and validation rules. Pass the handle through `defineMod({ stores: [store] })`; `defineMod` resolves declaration data before the manifest crosses the FFI. */
  export function defineStore<const S extends Record<string, StoreSlotSchema>>(
    schema: S,
  ): StoreDefinition<S>;
  export function defineStore<const S extends Record<string, StoreSlotSchema>>(
    namespace: string,
    schema: S,
  ): StoreDefinition<S>;

  /** Reserved options for `defineDefenseLayer`; empty today, and any key rejects load. */
  export type DefenseLayerOptions = { readonly [key: string]: never };
  /** A registered defense layer kind. It crosses the manifest as `{ kind, name }`. `current` and `capacity` read the local player's layer (`player.defense.<name>` and `player.defense.<name>.capacity`); a pawn without the layer reads absent. */
  export type DefenseLayer = Countable & {
    readonly kind: "defenseLayer";
    readonly name: string;
    readonly current: PlayerComputedRef<number>;
    readonly capacity: PlayerComputedRef<number>;
  };
  /** Reserved options for `defineDamageType`; empty today, and any key rejects load. */
  export type DamageTypeOptions = { readonly [key: string]: never };
  /** How much one raw point of a damage type takes from each pool kind, keyed by layer name or `health`. Each value is a multiplier in [0, 64] or, on a layer only, `"bypass"`; a missing pool is ×1. */
  export type DamageTypeMatrix = { readonly [pool: string]: number | "bypass" };
  /** A registered damage type. It crosses the manifest as `{ kind, name }`. */
  export type DamageType = { readonly kind: "damageType"; readonly name: string };
  /** `.damage` options: `type` is a registered damage-type handle; a hit that names none deals the mod's `defaultDamageType`. Any other key drops the reaction at install. */
  export type DamageOptions = { readonly type?: DamageType };

  /** Declare a defense layer kind. Omit `name` only in a TypeScript direct top-level binding declaration; scripts-build names it by its binding. Register it with `defineMod({ defenseLayers: [layer] })` and attach it in `components.health.layers`. */
  export function defineDefenseLayer(options?: DefenseLayerOptions): DefenseLayer;
  export function defineDefenseLayer(name: string, options?: DefenseLayerOptions): DefenseLayer;
  /** Self-refill rule on a carried resource (`defineResource({ refill })`). */
  export type ResourceRefillOptions = {
    readonly perSecond: NumberValue;
    readonly delayMs?: NumberValue;
  };
  /** Options for `defineResource`: `max` defaults to 250 (1..=16,777,216); `refill` is optional. An expression in either reads stores, the player's own per-owner slots among them, but no engine `player.*` slot. */
  export type ResourceOptions = {
    readonly max?: NumberValue;
    readonly refill?: ResourceRefillOptions;
  };
  /** An engine grant, as `.amount(n)` builds it on `player.health`, a resource, a defense layer or a number store slot. A slot must be writable, have a `range`, and be `perOwner: true` or `network: "shared"`. */
  export type AmountEntry =
    | { readonly kind: "health"; readonly amount: NumberValue }
    | { readonly kind: "resource"; readonly resource: Resource; readonly amount: NumberValue }
    | { readonly kind: "layer"; readonly layer: DefenseLayer; readonly amount: NumberValue }
    | { readonly kind: "slot"; readonly slot: string; readonly amount: NumberValue };
  /** One entry of a `gives` list: an `.amount(n)` grant, or a weapon's `defineEntity` value by itself, which gives a fresh one into a free slot, or the weapon's `ifOwned` list to a player who has one. */
  export type GiveEntry = AmountEntry | WeaponEntityDescriptor;
  /** A registered carried resource. `current` and `max` read the local player's count and limit. */
  export type Resource = Countable & {
    readonly kind: "resource";
    readonly name: string;
    readonly current: PlayerComputedRef<number>;
    readonly max: PlayerComputedRef<number>;
  };
  /** Declare a carried resource. Omit `name` only in a TypeScript direct top-level binding declaration; scripts-build names it by its binding. Register it with `defineMod({ resources: [resource] })`. */
  export function defineResource(options?: ResourceOptions): Resource;
  export function defineResource(name: string, options?: ResourceOptions): Resource;
  /** What a `defineTransaction` sells and for how much. */
  export type TransactionOptions = {
    /** What the player pays: `.amount(n)` of resources and number slots, each once. Health and a defense layer have the same entry type, and fail load here. A literal is above zero, and whole for a resource; an expression's fraction rounds up there, zero is free, and one below zero refuses the sale. A slot pays only down to the bottom of its range. Optional; defaults to free. */
    readonly cost?: ReadonlyArray<AmountEntry>;
    /** What it gives, in list order, each up to its limit: the same entries as a touchable's `gives`, and at least one. */
    readonly gives: ReadonlyArray<GiveEntry>;
    /** A Bool expression over the player who pays that must hold. Optional. */
    readonly when?: BoolValue;
    /** Who gets what `gives` lists. Optional; defaults to `taker`, who is the one who pays. With `everyone` one player pays and every player gets it, a weapon each. */
    readonly credits?: Credits;
  };
  /** A registered transaction. It crosses the manifest as `{ kind, name }`. */
  export type Transaction = { readonly kind: "transaction"; readonly name: string };
  /** Declare what a player pays and what they get, for a button, a vending machine or a paid door to share. All of it happens or none: it is refused, and costs nothing, when they are short of any part of `cost`, when nothing in `gives` would change a credited player, or when `when` is false. Omit `name` only in a TypeScript direct top-level binding declaration whose only argument is an object literal; scripts-build names it by its binding. Register it with `defineMod({ transactions: [transaction] })`. */
  export function defineTransaction(options: TransactionOptions): Transaction;
  export function defineTransaction(name: string, options: TransactionOptions): Transaction;
  /** Declare a damage type by its matrix. Omit `name` only in a TypeScript direct top-level binding declaration whose first argument is an object literal; scripts-build names it by its binding. Register it with `defineMod({ damageTypes: [type] })`. */
  export function defineDamageType(matrix: DamageTypeMatrix, options?: DamageTypeOptions): DamageType;
  export function defineDamageType(name: string, matrix: DamageTypeMatrix, options?: DamageTypeOptions): DamageType;

  /** One value for every particle, or a `[min, max]` pair each particle draws its own from, evenly. */
  export type ParticleRange = number | readonly [min: number, max: number];
  /** Red, green and blue, each from 0 to 1000. White is `[1, 1, 1]`. */
  export type ParticleColor = readonly [red: number, green: number, blue: number];
  /** Every field of a layer but `burst` and `rate`. An omitted number is 0 unless its field says otherwise. Each number has a generous limit; past it the effect is dropped with a warning that names the limit. An `...OverLifetime` curve is 1 to 256 values sampled evenly from birth to death, each multiplying the field it names. */
  export type ParticleLayerFields = {
    /** `"additive"` adds its light and never hides what is behind it: sparks, fire, dust. `"cutout"` covers, cut at half alpha: blood, chips, debris. */
    readonly blend: "additive" | "cutout";
    /** Sprite collection: a folder under `textures/`, at any depth, holding one frame or many. `"gore/blood_drop"` reads `textures/gore/blood_drop/blood_drop_00.png` and on. */
    readonly sprite: string;
    /** How long a particle lives, in milliseconds. Above 0, at most 600000. */
    readonly lifetimeMs: ParticleRange;
    /** Holds the whole layer back this many milliseconds. A `[min, max]` pair is drawn once for each throw or emitter. */
    readonly delayMs?: ParticleRange;
    /** Ends `rate` this many milliseconds after the delay. Above 0. Omitted, an emitter's `rate` runs on, and a thrown effect's `rate` is skipped with a warning. */
    readonly durationMs?: number;
    /** Starts particles across a sphere or a box about the source, filled evenly, in metres. `radius` is the sphere's; `box` is full side lengths along x, y and z. Omitted: a point. */
    readonly spawnArea?:
      | { readonly radius: number; readonly box?: never }
      | { readonly box: readonly [x: number, y: number, z: number]; readonly radius?: never };
    /** The middle of the cone particles leave in. `"normal"`, the default, is the source's way out: a surface's normal, the top of an emitter's entity, the back of a projectile. `"up"` is the world's. `"shot"` carries on along the shot and `"reflect"` bounces off as it would; with no shot, both are `"normal"`. A non-zero vector follows the axes of the emitter's entity, or the world's for a throw or a trail. */
    readonly direction?: "normal" | "up" | "shot" | "reflect" | readonly [x: number, y: number, z: number];
    /** Half-angle of that cone, in degrees, from 0 to 180. 180 is every way. */
    readonly spreadDegrees?: number;
    /** Starting speed, in metres per second. At least 0. */
    readonly speed?: ParticleRange;
    /** Share of the source's own velocity a particle leaves with: 1 is all of it. */
    readonly inheritVelocity?: number;
    /** Multiplies gravity: 1 falls normally, 0 floats, a negative value rises. */
    readonly gravityScale?: ParticleRange;
    /** How fast it slows, per second: 1 leaves about a third of its speed after a second. At least 0. */
    readonly drag?: ParticleRange;
    /** What a particle does where it meets the world: `"die"`, `"stick"` for the rest of its life, or `{ bounce }`, the share of its speed it keeps, from 0 to 1. Omitted, it passes through. */
    readonly collide?: "die" | "stick" | { readonly bounce: number };
    /** Metres across. Above 0. Omitted, the art's own size. */
    readonly size?: ParticleRange;
    /** Multiplies `size`. Omitted: flat. */
    readonly sizeOverLifetime?: readonly number[];
    /** Starting turn, in degrees. A streak ignores it. */
    readonly rotationDegrees?: ParticleRange;
    /** Turn rate, in degrees per second. A negative value turns the other way; a streak ignores it. */
    readonly spinDegreesPerSecond?: ParticleRange;
    /** Draws a particle as a streak along its travel, as long as it goes in this many milliseconds. The top of the art leads and the rest trails behind. */
    readonly stretchMs?: number;
    /** Which of its sprite's frames a particle shows: all once over its life (`"overLifetime"`, the default), one drawn at spawn (`"random"`), or each in turn, looping, at `fps` a second, above 0 and at most 1000. */
    readonly frames?: "overLifetime" | "random" | { readonly fps: number };
    /** Tints the art. Two colours give each particle one shade between them. Omitted: white. */
    readonly color?: ParticleColor | readonly [from: ParticleColor, to: ParticleColor];
    /** Multiplies `color`. Omitted: flat. */
    readonly colorOverLifetime?: readonly ParticleColor[];
    /** Share of the sprite drawn, from 0 to 1. Particles lose whole pixels as it falls. Omitted: all of it. */
    readonly opacityOverLifetime?: readonly number[];
    /** Light of its own, as a multiple of its colour. At least 0; 0 is lit by the level alone. */
    readonly emissive?: ParticleRange;
    /** Multiplies `emissive`. Omitted: flat. */
    readonly emissiveOverLifetime?: readonly number[];
    /** How far an additive layer brightens toward a light behind it, from 0 (evenly) to 100, on fog's scale. Omitted: the engine's tuned value. */
    readonly scatterBias?: number;
    /** Whether particles keep to the world's pixel grid, turn and grow in steps, and fade by whole pixels. Default: `true`. */
    readonly pixelLook?: boolean;
  };
  /** One layer of an effect: the particles it throws, how they move and how they look. It needs a `burst`, a `rate` above 0, or both. `burst` is how many leave at once when the delay ends, a whole number or a `[min, max]` pair drawn once for each throw or emitter; `rate` is how many leave each second from then on. */
  export type ParticleLayer = ParticleLayerFields & (
    | { readonly burst: ParticleRange; readonly rate?: number }
    | { readonly burst?: ParticleRange; readonly rate: number }
  );
  /** A particle effect from `defineParticles`, or one of `defaultParticles`. Frozen, its `layers` included: copy a layer to change it. */
  export type ParticlesHandle = {
    readonly kind: "particles";
    readonly name: string;
    readonly layers: readonly ParticleLayer[];
  };
  /** The engine's own effects, named `@postretro.sparks` and so on. */
  export type DefaultParticles = {
    readonly sparks: ParticlesHandle;
    readonly dust: ParticlesHandle;
    readonly chips: ParticlesHandle;
    readonly blood: ParticlesHandle;
  };
  /** One answer to a hit: the effect to throw, or `false` for none. */
  export type ImpactResponse = { readonly particles: ParticlesHandle | false };
  /** How a surface or a body answers a hit. `byDamageType` rows are keyed by damage type name, as `resist` is, and answer that type alone; a type with no row takes the block's own `particles`. A row naming an unregistered type is dropped with a warning. */
  export type ImpactBlock = ImpactResponse & {
    readonly byDamageType?: { readonly [damageType: string]: ImpactResponse };
  };
  /** What a weapon's shots do to the effect their target throws: `add` throws one beside it, on every target; `replace` throws one instead of it, a `byDamageType` row's included. */
  export type WeaponImpact = {
    readonly particles:
      | { readonly add: ParticlesHandle; readonly replace?: never }
      | { readonly replace: ParticlesHandle; readonly add?: never };
  };
  /** The mod's answers for targets that name none of their own: `surface` for a texture no surface claims, `body` for a body without `health.impact`. An omitted one keeps the engine's, dust and blood. */
  export type ModImpactDefaults = { readonly surface?: ImpactBlock; readonly body?: ImpactBlock };
  /** What `defineSurface` takes. `textures`: how the names of the textures it covers start, collection folder dropped and letter case ignored; at least one. `impact`: how it answers a hit. */
  export type SurfaceDeclaration = { readonly textures: readonly string[]; readonly impact: ImpactBlock };
  /** A declared surface. */
  export type SurfaceHandle = { readonly kind: "surface"; readonly name: string } & SurfaceDeclaration;

  /** Declare a particle effect: 1 to 64 layers thrown together. List it in `defineMod({ particles: [effect] })`, then name it in an `impact` block, an `emitter` component, a projectile's `trail` or a status's `presentation`, or by its name in a map emitter's `particles` key. A name starting `@postretro.` is the engine's and is refused. A malformed layer drops the whole effect with a warning naming its key path. Copy an effect's `layers` to build another. */
  export function defineParticles(name: string, layers: readonly ParticleLayer[]): ParticlesHandle;
  /** The engine's own effects, which every mod has and none lists. Refer to one, or copy its `layers` into an effect of your own; the art is grey and takes its hue from `color`. */
  export const defaultParticles: DefaultParticles;
  /** Declare a surface: the textures it covers and how it answers a hit. List it in `defineMod({ surfaces: [surface] })`. A texture belongs to the surface whose entry is the longest start of its name; a mod's beats the engine's at equal length. A malformed surface is dropped with a warning naming its key path. */
  export function defineSurface(name: string, declaration: SurfaceDeclaration): SurfaceHandle;
  /** Options for `spawnParticles`. `at` is `on.emitter`, where the reaction's event happened, and required; `audience` picks who sees the throw, as it does for `playSound`. */
  export type SpawnParticlesOptions = { at: EmitterTarget; audience?: import("postretro/ui").PresentationAudience };
  /** What `spawnParticles` returns: a system reaction that needs an event with an emitter, and the event its `audience` names. */
  export type SpawnParticlesBody<O extends SpawnParticlesOptions> = SystemReactionStep<import("postretro/ui").AudienceScope<O["audience"]> & EmitterParams>;
  /** Throw `effect` once where the reaction's event happened: `at: on.emitter`, which is required. A shot's `impact` event throws at each contact. A system reaction: a body on its own, or a step in a sequence or array body. Without `audience` it reaches whoever `playSound` would. A source that publishes no emitter skips it with a warning. */
  export function spawnParticles<O extends SpawnParticlesOptions>(effect: ParticlesHandle, options: O): SpawnParticlesBody<O>;

  /** How a repeat application by the same applier changes its instance: `"refresh"` resets time left; `"stack"` adds one stack up to `maxStacks`, resets time left, and each tick deals `damage × stacks`. */
  export type StatusStacking = "refresh" | "stack";
  /** What a status shows on each afflicted entity, on every machine: a `particles` effect thrown from the middle of its body while the status is live (never on the local player's own pawn), and a one-shot `tickSound` every `tickMs`. Its `burst` leaves once, as the status starts. */
  export type StatusPresentation = {
    readonly particles?: ParticlesHandle;
    readonly tickSound?: string;
  };
  /** A status's literal parameters. `damage`: per tick per stack, in [0, 1e6]; `0` makes a marker that never enters the damage chokepoint. `type`: a registered damage type; omitted, ticks deal the mod's `defaultDamageType`. `tickMs` in [1, 60000] and `durationMs` in [`tickMs`, 600000], each rounded up to whole fixed ticks; omit `durationMs` to last until cleared. `maxStacks` a whole number in [1, 64], default 1. Any other key rejects load. */
  export type StatusOptions = {
    readonly damage: number;
    readonly type?: DamageType;
    readonly tickMs: number;
    readonly durationMs?: number;
    readonly stacking?: StatusStacking;
    readonly maxStacks?: number;
    readonly presentation?: StatusPresentation;
  };
  /** A registered status kind. It crosses the manifest as `{ kind, name }`. `active` reads whether the local player carries it (`player.status.<name>`): a local-only read with no `byPlayer`, which a player event rejects. */
  export type Status = {
    readonly kind: "status";
    readonly name: string;
    readonly active: ComputedRef<boolean>;
  };
  /** Declare a status kind. Omit `name` only in a TypeScript direct top-level binding declaration whose only argument is an object literal; scripts-build names it by its binding. Register it with `defineMod({ statuses: [status] })`. */
  export function defineStatus(options: StatusOptions): Status;
  export function defineStatus(name: string, options: StatusOptions): Status;
  /** Something a player may ask the host for. It crosses the manifest as `{ kind, name }`. */
  export type PlayerRequest = { readonly kind: "playerRequest"; readonly name: string };
  /** Declare something a player may ask for from a button or a text entry: name it in `onPress` or `onCommit`, or in `fire(request)` among the steps a press runs. Nothing happens until an event hears it, as `players().on(requested(request), [...])`. Omit `name` only in a TypeScript direct top-level binding declaration; scripts-build names it by its binding. Register it with `defineMod({ playerRequests: [request] })`. */
  export function definePlayerRequest(): PlayerRequest;
  export function definePlayerRequest(name: string): PlayerRequest;

  /** A token's default budget on one target. `limit`: how much of it may be drawn on one target at once, an integer of at least 1 (default 3). `refreshMs`: how long a spent draw stays counted after its turn ends, a finite number of at least 0 (default 0). */
  export type AttackTokenBudget = { readonly limit?: number; readonly refreshMs?: number };
  /** Fields a token reference carries. In an attack's `draws`: `cost`, an integer of at least 1 (default 1). In an `attackBudgets` profile: `limit` and `refreshMs`, overriding the declared budget. A field in the other place rejects load. */
  export type AttackTokenFields = { readonly cost?: number; readonly limit?: number; readonly refreshMs?: number };
  /** A registered attack token. It crosses the manifest as `{ kind, name }`; its budget rides the declaration `defineMod` resolves. `with` builds a reference carrying fields. */
  export type AttackToken = {
    readonly kind: "attackToken";
    readonly name: string;
    with(fields: AttackTokenFields): AttackTokenRef;
  };
  /** A token reference with fields, built by `token.with({ ... })`. It crosses as `{ token, ...fields }`. */
  export type AttackTokenRef = { readonly token: AttackToken } & AttackTokenFields;
  /** The SDK's attack token at the default budget: what an attack without `draws` draws. Every mod has it and never lists it in `attackTokens`; a profile may override it. */
  export const defaultToken: AttackToken;
  /** The engine's own fists: 15 damage at 2 m, one short punch. Every mod has it and never lists it in `entities`. What `inventory.quickMelee` swings when omitted. */
  export const fists: WeaponEntityDescriptor;
  /** Declare an attack token by its default budget. Omit `name` only in a TypeScript direct top-level binding declaration; scripts-build names it by its binding. Register it with `defineMod({ attackTokens: [token] })`, then draw it from attacks' `draws`. */
  export function defineAttackToken(budget?: AttackTokenBudget): AttackToken;
  export function defineAttackToken(name: string, budget?: AttackTokenBudget): AttackToken;

  /** A stance's options: the pose an enemy rests in before the attacks that begin in it. `animation` names one of the archetype's animation states; `sound` is a sound key played once per pose entry; `stance` is reserved: it rejects load until crouching enemies are supported; `holdMs` bounds how long the pose holds before a strike releases, one value or `[min, max]`; `breakOn` leaves the pose for the sibling activity `to` once `damage` has landed in it. */
  export type StanceOptions = {
    readonly animation: string;
    readonly sound?: string;
    readonly stance?: "stand" | "crouch";
    readonly holdMs?: number | readonly [number, number];
    readonly breakOn?: { readonly damage: number; readonly to: string };
  };
  /** A stance handle from `defineStance`. It crosses as `{ kind, name, ...options }`, nested in each attack that names it. */
  export type Stance = { readonly kind: "stance"; readonly name: string } & StanceOptions;
  /** An attack's release: its own animation state, an optional `ms` that only holds it longer, the clip event `at` it fires at, or a list of them, `hit` when omitted (`false` fires on entry; an event with an `end` is a melee swing's window; each event of a list, in the order the clip plays them, starts the strike anew, so one body can be hit once at each, under one turn), an optional `motion` and `speed` multiplier replacing the planted hold (`"leap"` fixes a landing spot the attack's standoff short of the target on entry (or on the first tick with a target) and arrives there by the clip moment, `speed` capping its pace; the spot is ground the enemy's own `slopes` climb, and with no route to it the enemy stands; it never re-aims, so a target that moves off the spot is missed, and it needs a moment, so not `at: false`, a list of more than one event or a `repeat` above 1), and `repeat`: how many passes of its clip it plays back to back, striking at `at` on each, a whole number from 1 to 8 (default 1). A repeating release plays a looping state, stands still, never fires on entry, and needs a `recover` with its own animation; one turn and one cooldown cover every pass. */
  export type AttackRelease = {
    readonly animation: string;
    readonly ms?: number;
    readonly at?: string | readonly string[] | false;
    readonly motion?: "hold" | "chaseTarget" | "strafe" | "reposition" | "leap";
    readonly speed?: number;
    readonly repeat?: number;
  };
  /** An attack's recovery after its strike: an animation state and an optional duration. */
  export type AttackRecover = { readonly animation: string; readonly ms?: number };
  /** What `defineAttack` declares: the engine's attack fields plus the stance it begins in (`beginningStance`), the stance it rests in afterwards (`endingStance`, defaulting to the beginning), and its `release` and `recover`. */
  export type AttackDeclaration = AttackParams & {
    readonly beginningStance?: Stance;
    readonly endingStance?: Stance;
    readonly release?: AttackRelease;
    readonly recover?: AttackRecover;
  };
  /** An attack handle from `defineAttack`. It crosses as `{ kind, name, ...declaration }`; load-time lowering resolves it to the attack's name. Pass it wherever an attack is meant: `action: { attack }`, `attackTurn`, a behavior's `attacks` list, `attackTurnFree`, `attackTurnHeld`. */
  export type Attack = { readonly kind: "attack"; readonly name: string } & AttackDeclaration;
  /** Declare an attack. Omit `name` only in a TypeScript direct top-level binding declaration whose argument is an object literal; scripts-build names it by its binding. A behavior that references the handle has the attack; no separate registration. */
  export function defineAttack(declaration: AttackDeclaration): Attack;
  export function defineAttack(name: string, declaration: AttackDeclaration): Attack;
  /** Declare a stance. Omit `name` only in a TypeScript direct top-level binding declaration whose argument is an object literal; scripts-build names it by its binding. */
  export function defineStance(options: StanceOptions): Stance;
  export function defineStance(name: string, options: StanceOptions): Stance;

  /** What `defineAttackMode` declares: a configuration a weapon offers. Every field is optional; an omitted one falls back to the listing weapon's own value. Any other key rejects load. */
  export type AttackModeDeclaration = {
    /** Display label for the HUD; the mode's name when omitted. */
    readonly label?: string;
    /** Replaces the weapon's primary action while the mode is applied. */
    readonly primary?: WeaponActivationDescriptor;
    /** Replaces the weapon's whole secondary lane: an activation, or an alt-fire route from `attackMode.cycle()` or `attackMode.select(mode)`. A `select` route names a mode the weapon lists. */
    readonly secondary?: WeaponActivationDescriptor | AttackModeRoute;
    /** Multiplies the weapon's `range`, beneath every step's range scale. Finite and > 0. */
    readonly rangeScale?: number;
    /** The damage type every hit of the mode's shots deals, a handle `defineMod({ damageTypes })` registers; the weapon's when omitted. */
    readonly damageType?: DamageType;
    /** Makes every shot of the mode a projectile, a value shaped as a weapon's `projectile`. The weapon must fire one pellet. */
    readonly projectile?: ProjectileDescriptor;
    /** Splash for the mode's projectile shots, a value shaped as a weapon's `splash`. Needs projectile shots: the mode's `projectile`, or a projectile weapon. */
    readonly splash?: SplashDescriptor;
    /** The pose the weapon rests in while the mode is applied: `idle` alone, in the shapes a weapon's `clips` takes. An omitted one plays the weapon's own idle. On a weapon with no `viewmodel`, `view` does nothing. */
    readonly clips?: AttackModeClips;
  };
  /** An attack mode's own idle pose, by view. Any other action rejects load. */
  export type AttackModeClips = {
    /** A clip of the weapon's own `viewmodel`, for the local first-person view. */
    readonly view?: { readonly idle?: ViewClipEntry };
    /** A state of the wielder's `mesh.animations`, for its third-person body. */
    readonly body?: { readonly idle?: BodyClipEntry };
  };
  /** An attack-mode handle from `defineAttackMode`. Its name is its identity game-wide: two declarations of one name are one mode when equal and fail load when they differ. It crosses as `{ kind, name, ...declaration }`. Pass it in a weapon's `modes`, as its `defaultMode`, to `attackMode.select` and as an attack's `mode`. */
  export type AttackMode = { readonly kind: "attackMode"; readonly name: string } & AttackModeDeclaration;
  /** An alt-fire route in place of a secondary activation, built by `attackMode.cycle()` or `attackMode.select(mode)`. A `cycle()` route, or a `select(mode)` naming a listed mode, installs inert on a weapon listing fewer than two modes; a `select` naming an unlisted mode fails load. */
  export type AttackModeRoute =
    | { readonly kind: "attackModeRoute"; readonly route: "cycle" }
    | { readonly kind: "attackModeRoute"; readonly route: "select"; readonly mode: AttackMode };
  /** The alt-fire routes a weapon's or mode's `secondary` takes, and the applied-mode test. */
  export type AttackModeRoutes = Readonly<{
    /** Apply the weapon's next listed mode, wrapping. */
    cycle(): AttackModeRoute;
    /** Apply `mode`, which the weapon must list. Selecting the current mode does nothing. */
    select(mode: AttackMode): AttackModeRoute;
    /** Whether the player's active weapon is in `mode`: the evaluated player in a player-event condition, this machine's player in a local read such as a crossing or HUD binding. False with an empty hand or a weapon listing no modes. A condition naming a mode no weapon lists does not install, and the log names the mode. */
    is(mode: AttackMode): BoolRef;
  }>;
  /** Alt-fire routes: `secondary: attackMode.cycle()` or `secondary: attackMode.select(mode)`; `attackMode.is(mode)` in a condition. */
  export const attackMode: AttackModeRoutes;
  /** Declare an attack mode. Omit `name` only in a TypeScript direct top-level binding declaration whose argument is an object literal; scripts-build names it by its binding. A weapon that lists the handle in `modes` offers the mode; no separate registration. Every mode name is nonempty ASCII of at most 64 bytes in `[A-Za-z0-9_.:-]`; a binding name becomes the mode name, so `$burst` fails load at `.name`. */
  export function defineAttackMode(declaration: AttackModeDeclaration): AttackMode;
  export function defineAttackMode(name: string, declaration: AttackModeDeclaration): AttackMode;

  /** A strike handle from `defineStrike`. It crosses as `{ kind, name, ...options }`. List it in the `steps` of a melee weapon's action; one handle may stand in many places, and two strikes may share a name. */
  export type Strike = { readonly kind: "strike"; readonly name: string } & Readonly<StrikeOptions>;
  /** Declare a strike, one swing of a melee weapon or of an enemy's `strike` attack. Omit `name` only in a TypeScript direct top-level binding declaration whose argument is an object literal; scripts-build names it by its binding. The name labels the strike in messages. */
  export function defineStrike(options: StrikeOptions): Strike;
  export function defineStrike(name: string, options: StrikeOptions): Strike;

  /** Lift a number or boolean state ref into the fluent impact-expression algebra. */
  export function read(ref: StateRef<number>): NumberRef;
  export function read(ref: StateRef<boolean>): BoolRef;
  /** Lift raw `runtime.*` output into the fluent impact-expression algebra. */
  export const fromRuntime: RuntimeExpressionRefs;
  /** Build an absolute number-store write. An owner-addressed ref lowers to an `@impact.source` command. */
  export function set(ref: Ref<number> | OwnerAddressedRef<number>, value: NumberValue): Effect;
  /** Build a read-modify-write; `cur` is read during impact plan phase before effects apply. Owner-addressed reads resolve the live per-seat map, not a frozen snapshot. */
  export function update(ref: Ref<number> | OwnerAddressedRef<number>, build: (cur: NumberRef) => NumberValue): Effect;
  /** Build a deferred impact-effect group guarded by a Bool expression. */
  export function when(cond: BoolRef, effects: readonly Effect[]): GatedEffect;
  /** Write a literal, fluent or runtime value to a writable state ref at game-logic time; returns a `setState` system reaction. Literals use the normal readonly-gated coercion and range path. A fluent value (`read(…)` and its operators, `byPlayer(on.player)` reads in a player-event reaction included) or a raw runtime value binds once at level install: known Number and Boolean slots, including readonly slots, project as inputs; only a writable Number/Boolean output target is accepted. Unknown/nonprojectable inputs and readonly targets reject. A `byPlayer` ref throws: write a per-owner slot with `on.player.addSlot`. */
  export function updateState<T>(ref: Ref<T>, value: T | RuntimeValue | NumberRef | BoolRef): SystemReactionStep;
  const assistSideBrand: unique symbol;
  /** One side of an assist pair expression, evaluated on the host for each helper and target. */
  export interface AssistSide {
    readonly [assistSideBrand]: true;
    /** Whether this side's pawn is in life state `name`. An unknown name rejects the mod at load. */
    inLifeState(name: string): BoolRef;
  }
  /** The two sides an `assistable` `radius` or `holdMs` expression reads: `byPlayer(assist.helper)`, `assist.target.inLifeState(name)`. */
  export type Assist = Readonly<{ helper: AssistSide; target: AssistSide }>;
  /** The helper and target of an assist pair, for `assistable.radius` and `assistable.holdMs` expressions. */
  export const assist: Assist;

  // -------------------------------------------------------------------------
  // UI theme helpers. `defineTheme` accepts nested singular token groups and
  // returns the runtime wire shape (flat colors/fonts/fontWeights/spacing/
  // textShadows maps).
  // `getDesignTokens` exposes a nested token-name tree for authoring sites
  // without changing descriptor wire data.

  /** Linear RGBA color token value. Components are in display-linear 0-1 space; alpha is the fourth element. */
  export type ThemeColorValue = readonly [number, number, number, number];
  const themeTokenBrand: unique symbol;
  /** Runtime-authenticated SDK token record. Widget factories unwrap only records produced by `getDesignTokens(theme)`, not hand-built lookalikes. */
  export type ThemeToken<Category extends "color" | "font" | "fontWeight" | "spacing" | "textShadow"> = Readonly<{
    __postretroToken: Category;
    token: string;
    readonly [themeTokenBrand]: Category;
  }>;
  export type ColorToken = ThemeToken<"color">;
  export type FontToken = ThemeToken<"font">;
  export type FontWeightToken = ThemeToken<"fontWeight">;
  export type SpacingToken = ThemeToken<"spacing">;
  export type TextShadowToken = ThemeToken<"textShadow">;
  /** Nested authored token tree for one theme category. Leaf values are category-specific token definitions; object keys become dot-joined token names. */
  export type ThemeTokenTree<Leaf> = { readonly [key: string]: Leaf | ThemeTokenTree<Leaf> };
  /** A theme's text shadow: a crisp outline, a blurred shadow, or both. Lengths are logical px. */
  export type ThemeTextShadow = {
    /** Tints the outline and the blurred shadow. Linear RGBA. */
    readonly color: ThemeColorValue;
    /** Width of the crisp outline, 0 to 8. Omitted means 0. */
    readonly outline?: number;
    /** Radius of the blurred shadow, 0 to 32, as in CSS. Omitted means 0. */
    readonly blur?: number;
    /** Moves the blurred shadow by `[x, y]`, each -32 to 32. The outline stays put. */
    readonly offset?: readonly [number, number];
    /** Multiplies the blurred shadow's darkness, 0 to 4. Omitted means 1. */
    readonly strength?: number;
  };
  /** Nested text shadows. An object with a `color` is a shadow and one without is a group, so no token or group may be named `color`. A shadow's field names are checked when `defineTheme` builds the theme, not by this type. */
  export type ThemeTextShadowTree = { readonly [key: string]: ThemeTextShadow | ThemeTextShadowTree } & { readonly color?: never };
  /** Nested theme authoring input. Use singular `color`, `font`, `fontWeight`, `spacing`, and `textShadow`; plural `colors` / `fonts` / `fontWeights` / `textShadows` input is unsupported. */
  export type ThemeDefinition = {
    readonly color?: ThemeTokenTree<ThemeColorValue>;
    readonly font?: ThemeTokenTree<string>;
    /** Font weight tokens: whole numbers from 1 to 1000. `regular` (engine default 400) draws all text that names no weight; `strong` (700) is the shared name for emphasis. */
    readonly fontWeight?: ThemeTokenTree<number>;
    readonly spacing?: ThemeTokenTree<number>;
    /** Text shadow tokens. `default` is the shadow of text with no filled container above it; a theme that omits it keeps the engine's (black at 0.9, `outline` 1, `blur` 4, `strength` 1.6). No token may be named `none`. */
    readonly textShadow?: ThemeTextShadowTree & { readonly none?: ThemeTextShadowTree };
    readonly colors?: never;
    readonly fonts?: never;
    readonly fontWeights?: never;
    readonly textShadows?: never;
    readonly tokens?: never;
  };
  type ThemeJoinPath<Prefix extends string, Key extends string> = Prefix extends "" ? Key : `${Prefix}.${Key}`;
  type ThemeFlattenTokenKeys<Tree, Leaf, Prefix extends string = ""> =
    Tree extends Leaf ? Prefix :
    Tree extends Readonly<Record<string, unknown>> ? {
      [K in Extract<keyof Tree, string>]: ThemeFlattenTokenKeys<Tree[K], Leaf, ThemeJoinPath<Prefix, K>>
    }[Extract<keyof Tree, string>] : never;
  type ThemeFlatTokenMap<Tree, Leaf, Value> = Record<ThemeFlattenTokenKeys<NonNullable<Tree>, Leaf>, Value>;
  type ThemeDesignTokenTree<Tree, Leaf, Token, Prefix extends string = ""> =
    Tree extends Leaf ? Token :
    Tree extends Readonly<Record<string, unknown>> ? {
      readonly [K in Extract<keyof Tree, string>]: ThemeDesignTokenTree<Tree[K], Leaf, Token, ThemeJoinPath<Prefix, K>>
    } : never;
  type ThemeDesignTokenGroup<Tree, Leaf, Token> = [Tree] extends [undefined] ? {} : ThemeDesignTokenTree<NonNullable<Tree>, Leaf, Token>;
  /** Nested token tree returned by `getDesignTokens`. Leaves are branded objects that widget factories unwrap to the flat token path consumed by descriptors. */
  export type DesignTokens<T extends ThemeDefinition> = {
    readonly color: ThemeDesignTokenGroup<T["color"], ThemeColorValue, ColorToken>;
    readonly font: ThemeDesignTokenGroup<T["font"], string, FontToken>;
    readonly fontWeight: ThemeDesignTokenGroup<T["fontWeight"], number, FontWeightToken>;
    readonly spacing: ThemeDesignTokenGroup<T["spacing"], number, SpacingToken>;
    readonly textShadow: ThemeDesignTokenGroup<T["textShadow"], ThemeTextShadow, TextShadowToken>;
  };
  const definedThemeBrand: unique symbol;
  /** A theme returned by `defineTheme`: enumerable flat manifest maps plus SDK metadata for `getDesignTokens`. Pass this object directly as `ModManifest.theme`. */
  export type DefinedTheme<T extends ThemeDefinition> = {
    readonly colors: ThemeFlatTokenMap<T["color"], ThemeColorValue, ThemeColorValue>;
    readonly fonts: ThemeFlatTokenMap<T["font"], string, string>;
    /** Present only when the theme declares a `fontWeight` group. */
    readonly fontWeights?: ThemeFlatTokenMap<T["fontWeight"], number, number>;
    readonly spacing: ThemeFlatTokenMap<T["spacing"], number, number>;
    /** Present only when the theme declares a `textShadow` group. */
    readonly textShadows?: ThemeFlatTokenMap<T["textShadow"], ThemeTextShadow, ThemeTextShadow>;
    readonly [definedThemeBrand]: T;
  };
  /** Define a custom theme from nested singular groups while preserving the runtime theme shape. */
  export function defineTheme<const T extends ThemeDefinition>(theme: T): DefinedTheme<T>;
  /** Return the nested token-name tree for the exact object returned by `defineTheme`; plain manifest themes and clones throw. */
  export function getDesignTokens<const T extends ThemeDefinition>(theme: DefinedTheme<T>): DesignTokens<T>;

  // -------------------------------------------------------------------------
  // Shared UI widget value slots (M13 Goal F). Type-only aliases for the slot
  // and value types the widget factory props compose (camelCase wire shape).

  /** The type of every user-facing text string a widget displays. A single alias (`= string` today) so a future localization scheme — message keys, ICU handles — is one edit, not a sweep across every text prop. */
  export type LocalizedText = string;

  /** A widget color slot: either an inline linear-RGBA tuple `[r, g, b, a]` or a branded color token from `getDesignTokens(theme)`. */
  export type WidgetColor = [number, number, number, number] | ColorToken;

  /** A widget's own text shadow. The fields are those of `ThemeTextShadow`, and `color` also takes a color token, so a `ThemeTextShadow` fits here too. */
  export type TextShadow = { readonly color: ThemeColorValue | ColorToken; readonly outline?: number; readonly blur?: number; readonly offset?: readonly [number, number]; readonly strength?: number };
  /** The shadow of a widget's text: a `textShadow` token from `getDesignTokens(theme)`, a shadow object, or `"none"`. Prefer a token: a theme cannot restyle an object. Omitted, text with no filled container above it draws the theme's `default` shadow, and text on a fill draws none. */
  export type TextShadowProp = TextShadowToken | TextShadow | "none";

  /** A numeric state bind descriptor shared by low-level `slider`/`bar` wire shapes: a dotted slot name plus an optional number tween. Most authors should call `bindState(ref, options)` instead of constructing this manually. */
  export type SliderBind = { slot: string; tween?: { durationMs: number; easing: "linear" | "easeIn" | "easeOut" | "easeInOut"; from?: number } };

  /** Continuous value-to-style map. Text and panel widgets normalize their rendered numeric value by `max`; bars evaluate their displayed fill fraction, so health bands usually use `max: 1.0`. Entries are checked in order; the first `upTo` threshold that contains the normalized value wins, and a trailing entry without `upTo` is the default band. */
  export type WidgetStyleRanges = { max: number; entries: { upTo?: number; color?: WidgetColor; pulse?: { periodMs: number }; flash?: { durationMs: number } }[] };

  // -------------------------------------------------------------------------
  // UI widget / layout / tree / state factories (M13 G1a). Pure builders
  // installed as prelude globals: each returns the camelCase wire descriptor for
  // the `postretro-ui` descriptor contract and throws a field-named `Error` on
  // invalid props. Source of truth: sdk/lib/ui/{widgets,layout,tree,state}.ts
  // plus scripting-core typedef templates. Containers and `Tree` take
  // `children`/`root` as a POSITIONAL second argument (Compose/SwiftUI lineage),
  // not a prop.

  /** A spacing slot for gaps and padding: either an inline logical-pixel number or a branded spacing token from `getDesignTokens(theme)`. Theme spacing affects styling/layout rhythm, not anchored tree placement. */
  export type WidgetSpacing = number | SpacingToken;
  /** Cross-axis alignment inside a stack/grid. Valid values: `"start"`, `"center"`, `"end"`, `"stretch"`. */
  export type WidgetAlign = "start" | "center" | "end" | "stretch";
  /** Easing curve for a UI presentation tween. Valid values: `"linear"`, `"easeIn"`, `"easeOut"`, `"easeInOut"`. Tweens change renderer-local display state only. */
  export type WidgetEasing = "linear" | "easeIn" | "easeOut" | "easeInOut";
  /** Number-shape value tween for text, slider, bar, and Ring scalar binds. `durationMs` is milliseconds; optional `from` seeds the first displayed value before normal retargeting takes over. */
  export type NumberTween = { durationMs: number; easing: WidgetEasing; from?: number };
  /** Color-shape value tween for panel binds. `from` is an optional initial RGBA tuple; later target changes retween from the current displayed color. */
  export type ColorTween = { durationMs: number; easing: WidgetEasing; from?: [number, number, number, number] };
  /** A presentation-local bind reference produced by `ui.createLocalState(...).cells.<name>.get()`. It resolves inside the nearest declaring `localState` scope, not the engine state store. */
  export type LocalBindRef = { local: string };
  const presentationFactValueBrand: unique symbol;
  /** Producer-stamped scalar available only while laying out a passive presentation instance. */
  export type FactBindRef<T> = { readonly fact: string; readonly [presentationFactValueBrand]: T };
  /** A scalar comparand for UI visibility/selection predicates: number, boolean, or string. Arrays are intentionally excluded from equality predicates. */
  export type PredicateValue = number | boolean | string;
  /** The ordered relation a numeric predicate tests: `"greaterThan"`, `"lessThan"`, `"atLeast"` (>=), `"atMost"` (<=). */
  export type PredicateCompareOp = "greaterThan" | "lessThan" | "atLeast" | "atMost";
  /** A numeric comparison against a Number source. Built by `stateCompare`. */
  export type PredicateCompare = { op: PredicateCompareOp; value: number };
  /** Fact sources are accepted only inside `definePresentationTemplate`; ordinary UI trees reject them during manifest validation. */
  export type Predicate = ((ComputedRef<PredicateValue> & { local?: never }) | LocalBindRef | FactBindRef<PredicateValue>) & ({ equals?: PredicateValue; compare?: never } | { compare: PredicateCompare; equals?: never });
  /** Accessibility role override. Valid values: `"tab"`, `"tablist"`, `"checkbox"`, `"radio"`, `"listitem"`, `"button"`, `"slider"`, `"progressbar"`, `"image"`, `"group"`, `"none"`. Omit to use the widget's implicit role. */
  export type WidgetRole = "tab" | "tablist" | "checkbox" | "radio" | "listitem" | "button" | "slider" | "progressbar" | "image" | "group" | "none";
  /** Live-region announcement urgency. Valid values: `"polite"` (default, interrupt less) and `"assertive"` (interrupt sooner). */
  export type AnnouncePriority = "polite" | "assertive";
  /** Fact sources are accepted only inside `definePresentationTemplate`; ordinary UI trees reject them during manifest validation. */
  export type TextBindProp = ((ComputedRef<ScalarStateValue> & { local?: never }) | LocalBindRef | FactBindRef<ScalarStateValue>) & { format?: string; decimalPlaces?: number; tween?: NumberTween };
  /** State binding for a `Panel` fill color. The source resolves to a numeric RGBA array; `tween` eases the displayed color and never writes back to state. */
  export type PanelBindProp = ((ComputedRef<NumericArrayStateValue> & { local?: never; format?: never }) | LocalBindRef) & { tween?: ColorTween };
  /** State binding for a writable numeric `Slider`. Engine refs must be writable; a local cell is display-only. The optional number tween controls displayed thumb movement only. */
  export type SliderBindProp = ((Ref<number> & { local?: never; format?: never }) | LocalBindRef) & { tween?: NumberTween };
  /** Fact sources are accepted only inside `definePresentationTemplate`; ordinary UI trees reject them during manifest validation. */
  export type BarBindProp = ((ComputedRef<number> & { local?: never; format?: never }) | LocalBindRef | FactBindRef<number>) & { tween?: NumberTween };
  /** Readonly numeric bind for `Ring` geometry. Presentation facts are unsupported. */
  export type RingBindProp = ((ComputedRef<number> & { local?: never; format?: never }) | LocalBindRef) & { tween?: NumberTween };
  /** Bar denominator: either a literal number or a readonly numeric state ref such as `getGameState().player.maxHealth`. */
  export type BarMaxProp = number | ComputedRef<number>;
  /** One band in a `styleRanges` map. `upTo` is an inclusive normalized threshold; omit it on the final entry to make that entry the default band. `color`, `pulse`, and `flash` affect the rendered style, not authoritative state. */
  export type StyleRangeEntry = { upTo?: number; color?: WidgetColor; pulse?: { periodMs: number }; flash?: { durationMs: number } };
  /** Continuous value-to-style map for text, panel, and bar widgets. Values are normalized by `max`; entries are evaluated in order, and bars commonly use `max: 1.0` because they style their displayed fill fraction. */
  export type StyleRangesProp = { max: number; entries: StyleRangeEntry[] };
  /** 9-slice border descriptor. `texture` names a UI image; `slice` is `[left, top, right, bottom]` in texture pixels; `tint` multiplies every texel. `scale` is layout pixels per texture pixel, default 1. `drawCenter: false` skips the texture's middle region so `fill` shows. */
  export type BorderProp = { texture: string; slice: [number, number, number, number]; tint: WidgetColor; scale?: number; drawCenter?: boolean };
  /** Per-direction focus-neighbor overrides. Each set direction names the widget id focus should jump to, bypassing automatic spatial/linear focus search for that direction. */
  export type FocusNeighborsProp = { up?: string; down?: string; left?: string; right?: string };
  /** Hold-to-repeat timing in milliseconds. Used by repeatable buttons and container nav-repeat policies: wait `initialDelayMs`, then fire every `intervalMs` while held. */
  export type RepeatPolicyProp = { initialDelayMs: number; intervalMs: number };
  /** A typed reaction handle returned by `defineReaction`; passing the handle lets the SDK read `.name` and emit the same wire string without duplicating names manually. */
  export type ReactionHandleRef = { name: string };
  /** The flat `kind`-tagged descriptor produced by widget factories. It is retained by Rust after setup; author scripts do not hold live widget instances. */
  export type WidgetDescriptor = { kind: string; [field: string]: unknown };

  /** Props for `Text`. `content` is `LocalizedText`. `fontSize` defaults to 12; `color` to opaque white. */
  export type TextProps = {
    content: LocalizedText;
    fontSize?: number;
    color?: WidgetColor;
    font?: FontToken;
    /** How heavy the text draws: a `fontWeight` token from `getDesignTokens(theme)`, or a whole number from 1 to 1000. Prefer a token: a theme cannot restyle a number. Omitted, the text draws at the theme's `regular` weight. */
    fontWeight?: FontWeightToken | number;
    /** Upright (`"normal"`, the default) or italic. A family with no italic file draws its upright file slanted. */
    fontStyle?: "normal" | "italic";
    textShadow?: TextShadowProp;
    bind?: TextBindProp;
    styleRanges?: StyleRangesProp;
    id?: string;
    focusNeighbors?: FocusNeighborsProp;
    visibleWhen?: Predicate;
    role?: WidgetRole;
    mask?: boolean;
  };
  /** A `text` leaf. An optional `bind` resolves the rendered string from a store slot; `styleRanges` recolors by value. */
  export function Text(props: TextProps): WidgetDescriptor;

  /** Props for `Panel`. `bind` is a `PanelBindProp` (color slot). */
  export type PanelProps = { fill: WidgetColor; border?: BorderProp; bind?: PanelBindProp; styleRanges?: StyleRangesProp; id?: string; focusNeighbors?: FocusNeighborsProp; visibleWhen?: Predicate; role?: WidgetRole };
  /** A `panel` leaf: a solid `fill` with an optional 9-slice `border`. */
  export function Panel(props: PanelProps): WidgetDescriptor;

  /** Props for `Image`. No bind. Name-XOR-decorative (M13 G2): exactly one of `label` or `decorative: true` (the union narrows it; neither/both throws). */
  export type ImageProps = { asset: string; width?: number; height?: number; id?: string; focusNeighbors?: FocusNeighborsProp; visibleWhen?: Predicate; role?: WidgetRole } & ({ label: string; decorative?: never } | { decorative: true; label?: never });
  /** An `image` leaf referencing a texture asset by key. Without `width` / `height` (logical-reference px) it takes the asset's natural size; one keeps the source aspect; both give an exact box. Exactly one of `label` / `decorative: true` is required. */
  export function Image(props: ImageProps): WidgetDescriptor;

  /** Props for `Spacer`. `flexGrow` defaults to 1. No bind. */
  export type SpacerProps = { flexGrow?: number; id?: string; visibleWhen?: Predicate; role?: WidgetRole };
  /** A `spacer` leaf claiming a proportional share of leftover space. */
  export function Spacer(props?: SpacerProps): WidgetDescriptor;
  /** Props for `Glyph`. `command` is a command ID. `textShadow` applies when the glyph draws as a text label, not as art. */
  export type GlyphProps = { command: CommandId; id?: string; visibleWhen?: Predicate; textShadow?: TextShadowProp };
  /** The glyph for a command on the player's current device: the mod's art for the input bound to it, else that input's label, else nothing when it is unbound there or irrelevant. Follows rebinding and the confirm/cancel swap. */
  export function Glyph(props: GlyphProps): WidgetDescriptor;

  /** One `Button.valueText` case: `text` shows while every predicate in `when` holds. An absent or empty `when` always holds. */
  export type ValueTextCase = { when?: Predicate[]; text: LocalizedText };
  /** Props for `Button`. `onPress` is a reaction handle or a bare name string, or the transaction or player request the press asks the host for. Name-XOR (M13 G2): exactly one of `label` / `labelledBy`. `selected`/`checked` are reactive predicates; `bind`+`styleRanges` drive the highlight; `disabled` makes it non-interactive. `valueText` makes the visible text follow state: the first case whose predicates all hold, else `label`. */
  export type ButtonProps = { id: string; onPress: ReactionHandleRef | Transaction | PlayerRequest | string; repeatOnHold?: RepeatPolicyProp; focusNeighbors?: FocusNeighborsProp; selected?: Predicate; checked?: Predicate; bind?: Predicate; styleRanges?: StyleRangesProp; disabled?: boolean; visibleWhen?: Predicate; role?: WidgetRole; valueText?: ValueTextCase[]; textShadow?: TextShadowProp } & ({ label: LocalizedText; labelledBy?: never } | { labelledBy: string; label?: never });
  /** An interactive `button`. `id` is required. `onPress` accepts a `defineReaction` handle (its `.name` is read) or a bare reaction-name string. Given a transaction or a player request, the press asks the host for it. Exactly one of `label` / `labelledBy` is required. */
  export function Button(props: ButtonProps): WidgetDescriptor;

  export type SliderValueDisplay = { min: number; max: number; suffix?: string; decimalPlaces?: number };
  /** Props for `Slider`. `bind` is a `SliderBindProp` (numeric slot); required. Name-XOR (M13 G2): exactly one of `label` / `labelledBy`. `disabled` makes it non-interactive. `textShadow` covers the label and the value text. */
  export type SliderProps = { id: string; bind: SliderBindProp; min: number; max: number; step: number; valueDisplay?: SliderValueDisplay; capturesNav?: string[]; focusNeighbors?: FocusNeighborsProp; disabled?: boolean; visibleWhen?: Predicate; role?: WidgetRole; textShadow?: TextShadowProp } & ({ label: LocalizedText; labelledBy?: never } | { labelledBy: string; label?: never });
  /** An interactive `slider`. Pressing or dragging the track with the left mouse button sets the value; list nav wires in `capturesNav` so keyboard and gamepad can step it too. Values land on `min` plus whole steps, or on `max`. A slider bound to a local cell displays it, but input cannot change it. Exactly one of `label` / `labelledBy` is required. */
  export function Slider(props: SliderProps): WidgetDescriptor;

  /** Linear retained-UI exit fade for a `Bar` with `visibleWhen`. */
  export type BarExitFade = { durationMs: number };
  /** Props for `Bar`. `width`/`height` are positive logical-reference px; `exitFade` requires `visibleWhen` and fades the retained terminal image linearly. */
  export type BarProps = { bind: BarBindProp; max: BarMaxProp; fill: WidgetColor; background: WidgetColor; width?: number; height?: number; styleRanges?: StyleRangesProp; id?: string; visibleWhen?: Predicate; exitFade?: BarExitFade; role?: WidgetRole };
  /** A passive `bar`: fill fraction is `value/max` clamped to `[0, 1]`. `styleRanges` recolors the fill from that displayed fraction. */
  export function Bar(props: BarProps): WidgetDescriptor;

  /** Props for `Announce`. `text` is the POSITIONAL second argument; `priority` defaults to `"polite"` (round-trips to omission). */
  export type AnnounceProps = { priority?: AnnouncePriority; visibleWhen?: Predicate };
  /** A non-visual `announce` widget (M13 G2): a live-region message routed to the platform a11y layer at the declared `priority`. `text` is a POSITIONAL second argument. */
  export function Announce(props: AnnounceProps, text: LocalizedText): WidgetDescriptor;

  /** Container focus traversal kind. `"linear"` follows child order; `"spatial"` chooses by geometry in the requested nav direction. */
  export type FocusKind = "linear" | "spatial";
  /** A container focus policy. Use a bare `"linear"`/`"spatial"` shorthand or an object with `wrap` and `repeat` options; `repeat` controls held navigation events inside the container. */
  export type FocusPolicyProp = FocusKind | { policy: FocusKind; wrap?: boolean; repeat?: RepeatPolicyProp };
  /** A vertical scroll viewport for `VStack`/`Grid`: the container sizes to its content up to `maxHeight` logical px, then clips and scrolls. Focus outside the viewport scrolls into view by the minimum distance, and the pointer wheel scrolls it. It creates no focus stop or group; on an `HStack` it is ignored with a load-time diagnostic. */
  export type ScrollProp = { maxHeight: number };
  /** Props for `VStack`/`HStack`. `gap` and `padding` default to 0; `align` defaults to `"start"`; `width` fixes the stack width in logical-reference pixels; optional `fill`/`border` draw a backdrop behind the arranged children. Stack containers may declare `localState`; stack and grid containers both accept `visibleWhen` and `role`. */
  export type StackProps = { gap?: WidgetSpacing; padding?: WidgetSpacing; align?: WidgetAlign; width?: number; scroll?: ScrollProp; id?: string; focusNeighbors?: FocusNeighborsProp; focus?: FocusPolicyProp; fill?: WidgetColor; border?: BorderProp; localState?: { scope: string; cells: Record<string, CellInit> }; visibleWhen?: Predicate; role?: WidgetRole };
  /** Props for `Grid`. `cols` is required and must be an integer >= 1. Children flow row-major across columns; grid currently has no backdrop fill/border and no `localState`. */
  export type GridProps = { gap?: WidgetSpacing; padding?: WidgetSpacing; align?: WidgetAlign; id?: string; focusNeighbors?: FocusNeighborsProp; focus?: FocusPolicyProp; cols: number; scroll?: ScrollProp; visibleWhen?: Predicate; role?: WidgetRole };

  /** A vertical stack (`vstack`): `children` is a POSITIONAL second argument. */
  export function VStack(props?: StackProps, children?: WidgetDescriptor[]): WidgetDescriptor;
  /** A horizontal stack (`hstack`): `children` is a POSITIONAL second argument. */
  export function HStack(props?: StackProps, children?: WidgetDescriptor[]): WidgetDescriptor;
  /** A `grid` container: flows `children` across `cols` columns. `children` is a POSITIONAL second argument. */
  export function Grid(props: GridProps, children?: WidgetDescriptor[]): WidgetDescriptor;

  /** Tree viewport anchor. Valid values: `"topLeft"`, `"top"`, `"topRight"`, `"left"`, `"center"`, `"right"`, `"bottomLeft"`, `"bottom"`, `"bottomRight"`. */
  export type WidgetAnchor = "topLeft" | "top" | "topRight" | "left" | "center" | "right" | "bottomLeft" | "bottom" | "bottomRight";
  /** Tree input behavior. `"capture"` makes this tree consume UI input and freeze lower modal layers; `"passthrough"` is the HUD/default mode and lets game input continue. */
  export type WidgetCaptureMode = "capture" | "passthrough";
  /** A tree's background. `image` is a UI image key (the same namespace as `Image({ asset })`). It fills the whole window with cover fit (scaled to fill, cropped to keep its aspect), beneath the tree's widgets, ignoring `anchor` and `offset`. Decorative: no focus or accessibility node. A missing image draws nothing. */
  export type TreeBackground = { image: string };
  /** Placement envelope props for `Tree`. `anchor` + `offset` position the root against the window's corners and edges, in logical UI px (1280x720 at 16:9, scaled uniformly); `captureMode`, `initialFocus`, and `textEntryTarget` control modal/input behavior. `restoreOnReturn` (on by default) returns focus to the control it left when a tree pushed above closes; `false` lands on `initialFocus`. `background` draws one UI image across the whole window beneath the tree. */
  export type TreeProps = { anchor: WidgetAnchor; offset: [number, number]; captureMode?: WidgetCaptureMode; initialFocus?: string; textEntryTarget?: Ref<string>; accessibleName?: string; role?: WidgetRole; restoreOnReturn?: boolean; background?: TreeBackground };
  /** The flat `AnchoredTree` envelope produced by `Tree(...)` and stored in UI registries. `textEntryTarget` is serialized to its dotted state-slot name. */
  export type AnchoredTreeDescriptor = { anchor: WidgetAnchor; offset: [number, number]; root: WidgetDescriptor; captureMode?: WidgetCaptureMode; initialFocus?: string; textEntryTarget?: string; accessibleName?: string; role?: WidgetRole; restoreOnReturn?: boolean; background?: TreeBackground };
  /** Wrap a root widget descriptor in the `AnchoredTree` placement envelope. `root` is a POSITIONAL second argument. */
  export function Tree(props: TreeProps, root: WidgetDescriptor): AnchoredTreeDescriptor;
  /** Props accepted by `defineUiTree`. The returned object preserves the runtime manifest entry shape `{ name, tree, alwaysOn?, hideBelow? }`. */
  export type UiTreeRegistrationProps<Name extends string = string> = { name: Name; tree: AnchoredTreeDescriptor; alwaysOn?: boolean; hideBelow?: boolean };
  /** A typed UI-tree registration entry for `ModManifest.uiTrees` / `setupLevel().uiTrees`. */
  export type UiTreeRegistration<Name extends string = string> = ModUiTree & { readonly name: Name };
  /** Pure helper for defining a named UI-tree registration. Registration still happens only when the returned object is included in a manifest `uiTrees` array. */
  export function defineUiTree<const Name extends string>(registration: UiTreeRegistrationProps<Name>): UiTreeRegistration<Name>;

  /** Options accepted by `bindState` for each state value type. Numbers may format and tween, numeric arrays may color-tween, and scalar strings/booleans may format. */
  export type StateBindOptionsFor<T> =
    T extends number ? { format?: string; decimalPlaces?: number; tween?: NumberTween; slot?: never; local?: never; kind?: never } :
    T extends NumericArrayStateValue ? { tween?: ColorTween; slot?: never; local?: never; kind?: never } :
    T extends ScalarStateValue ? { format?: string; slot?: never; local?: never; kind?: never } :
    never;
  /** Compose bind-only options onto a state ref, emitting `{ slot, ...options }`. */
  export function bindState<T>(ref: ComputedRef<T>): ComputedRef<T>;
  export function bindState<T, Options extends StateBindOptionsFor<T>>(ref: ComputedRef<T>, options: Options): ComputedRef<T> & Omit<Options, "slot" | "local">;
  /** Build `{ slot, equals }` for scalar state refs. */
  export function stateEquals<T extends PredicateValue>(ref: ComputedRef<T>, value: T): Predicate;
  /** Build a numeric comparison predicate on a Number state ref, e.g. `stateCompare(player.assistProgress, "greaterThan", 0)`. Throws on a non-number ref, an unknown op, or a non-finite `value`. */
  export function stateCompare(ref: ComputedRef<number>, op: PredicateCompareOp, value: number): Predicate;

  /** A presentation-cell initial value (`CellInit` wire shapes). */
  type CellInit = number | boolean | string | [number, number, number, number];
  /** A presentation-cell handle (`ui.createLocalState`): `.get()` yields a `{ local }` bind ref; `.set(v)` emits a `cellWrite` reaction (NEVER `setState`); `.is(v)` produces an equality `Predicate` (comparand typed to the cell's `T`). Presentation-only. */
  export type LocalStateHandle<T extends CellInit> = { get(): LocalBindRef; set(value: T): SystemReactionStep; is(value: T): Predicate };
  /** The `{ scope, cells }` bundle `ui.createLocalState` returns: splice `scope` onto the declaring container's `localState`; bind widgets to `cells.<name>.get()`. */
  export type LocalStateBundle<I extends Record<string, CellInit>> = { scope: { scope: string; cells: I }; cells: { [K in keyof I]: LocalStateHandle<I[K]> } };
  /** Declare a presentation-cell scope (M13 G1b). SDK-lib function, not a registered primitive. Pure: no engine side effect. `.set()` emits `cellWrite`, never writing the authoritative store. */
  export function createLocalState<I extends Record<string, CellInit>>(init: I): LocalStateBundle<I>;
  /** `Switch(cell, map)` (M13 G2) — expand a string-valued cell's `map` of `value → subtree` into an array, injecting `visibleWhen: cell.is(key)` onto each subtree in LEXICOGRAPHICALLY-SORTED key order (byte-identical TS/Luau). Splice the result into a container's `children`. */
  export function Switch(cell: LocalStateHandle<string>, map: Record<string, WidgetDescriptor>): WidgetDescriptor[];
  /** `forEach(list, (row, i) => widget)` — unroll a widget once per row of an engine list up to its capacity; a row shows only while its `present` flag and any `visibleWhen` it declares hold; authored ids get the suffix `.<row>` and same-row references follow. */
  export function forEach<Row extends { readonly present: ComputedRef<boolean> }>(list: StateList<Row>, build: (row: Row, i: number) => WidgetDescriptor): WidgetDescriptor[];
  /** State-helper namespace (state helpers are namespaced; reactions stay bare). */
  export const ui: { createLocalState: typeof createLocalState };

  /** An entity descriptor returned by `defineEntity` that declares a weapon block and can be referenced from an inventory loadout or from `mesh.mounts[].item`. */
  export type WeaponEntityDescriptor = EntityTypeDescriptor & { components: EntityTypeComponents & { weapon: WeaponDescriptor } };
  /** Lowers `components.inventory.loadout` weapon references and `components.mesh.mounts[].item` weapon or gear references to their canonical names after validating each reference by value. Validates each behavior `action.wield` (closed keys, a weapon descriptor, a string `at`); the engine lowers that handle. */
  export function defineEntity<T>(descriptor: T & EntityTypeDescriptor): T;
  /** Pure identity builder for the mod manifest consumed from the default export. `config.name`, `config.id`, and `config.version` are required. Peers must declare the same id to connect. `id` must match `[A-Za-z0-9_.-]{1,64}`; `:` is not allowed, and the id may not consist entirely of dots. `version` is displayed and never compared; neither field is a security mechanism. Optional arrays include `entities`, `factions`, `sentiment`, `friendlyFire`, `fluids`, `ghostStyles`, `particles`, `surfaces`, `maps`, `uiTrees`, `presentationTemplates`, `reactions`, `events`, `crossings`, `triggerEvents`, `triggerPools`, `playerEvents`, `npcEvents`, and `stores`; `presentationOverlays` accepts one descriptor or an array of them, at most one per source kind. `factionSentimentDecay` is an optional non-negative return-to-baseline rate and defaults to zero (hold). `friendlyFireDefaults` holds the `sameFaction` and `crossFaction` rows a pair without its own `friendlyFire` row takes. */
  export function defineMod(config: ModManifestInput): ModManifest;
  /** Configure one engine command for `ModInput.commands`: its default bindings on each device class, and its label, category, order and visibility in the controls panel. Pure: returns one entry and registers nothing, so a result that is never listed configures nothing. List order is manifest order; a command listed again replaces its earlier entry in that entry's place, so its conflicts and `order` ties rank from there. */
  export function configureCommand(command: CommandId, settings?: ModInputCommandSettings & { command?: never }): ModInputCommand;
  /** Pure identity builder for a fluid declaration in `ModManifest.fluids`. A map's `fluid_volume` names it through its `fluid` key; declaration order assigns its index. A field out of range, or a repeated name, is rejected with a warning naming the field, and the first declaration stands. `status`, a status handle, is the exception: one naming a status `defineMod` does not register fails the load. */
  export function defineFluid(desc: FluidDescriptor): FluidDescriptor;
  /** Pure identity builder for a ghost style in `ModManifest.ghostStyles`. A map's `ghost_link` names it through its `ghost_style` key. Every field but `name` is optional and takes the floor style's value when omitted. A malformed field drops the whole style with a warning naming it, a repeated name is dropped and the first declaration stands, and a link naming no declared style uses the floor style. */
  export function defineGhostStyle(desc: GhostStyleDescriptor): GhostStyleDescriptor;
  /** Pure identity builder for a mod map catalog. Entries require `id`, `path`, and `name`; optional `tags` default to empty and drive filtering plus `levels` selectors. */
  export function defineMapCatalog(entries: ModMapEntry[]): ModMapEntry[];
  /** Pure identity builder for reusable first-person weapon placement data. The returned descriptor may be shared by weapon `placement` fields and `defineMod({ defaultWeaponPlacement })`; it performs no FFI or registration. */
  export function defineWeaponPlacement(desc: WeaponPlacementDescriptor): WeaponPlacementDescriptor;
  /** Pure identity builder for a reusable first-person motion profile. The returned descriptor may be shared by weapon `viewmodelMotion` fields and `defineMod({ defaultViewmodelMotion })`; it performs no FFI or registration. */
  export function defineViewmodelMotion(desc: ViewmodelMotionDescriptor): ViewmodelMotionDescriptor;
  /** Pure identity builder for a trigger-pool declaration returned from a level or mod manifest. Engine parsing owns arming validation. */
  export function defineTriggerPool(pool: TriggerPoolDescriptor): TriggerPoolDescriptor;

  // -------------------------------------------------------------------------
  // Runtime-value vocabulary — the typed command buffer (scripting.md §11). The
  // `runtime.*` builders assemble these node objects as plain data; constructing
  // a node has no FFI side effect. The union below is the *closure* of the
  // vocabulary: an author cannot name an op outside it. Field names match the
  // Rust `IrNode` wire format byte-for-byte (`a`/`b`, `x`/`lo`/`hi`, `cond`,
  // `name`, `value`) so builder output deserializes straight into `IrNode`.
  // (Author surface is `runtime`/`RuntimeValue`; the Rust substrate and wire
  // op tags keep the `ir` names — scripting.md §11, "Author-facing naming".)
  // Source of truth: crates/foundation/src/ir/ + sdk/lib/runtime.ts.
  // Static block (not registry-emitted): `register_tagged_union` /
  // `TypeShape::TaggedUnion` renders one payload *type name* per variant under
  // a fixed tag key — it cannot express per-variant inline struct fields (e.g.
  // `value`, `a`/`b`, `cond`) or the recursive `RuntimeValue` self-reference
  // that every non-leaf variant requires.

  /** Literal scalar leaf: `{ op: "const", value }`. `value` is a number or boolean. */
  export type RuntimeConst = { op: "const"; value: number | boolean };
  /** Named-input leaf: `{ op: "input", name, owner? }`. `owner` selects a per-owner store value in an owner-aware scope. */
  export type RuntimeRead = { op: "input"; name: string; owner?: string };
  /** Addition: `a + b` (number). */
  export type RuntimeAdd = { op: "add"; a: RuntimeValue; b: RuntimeValue };
  /** Subtraction: `a - b` (number). */
  export type RuntimeSub = { op: "sub"; a: RuntimeValue; b: RuntimeValue };
  /** Multiplication: `a * b` (number). */
  export type RuntimeMul = { op: "mul"; a: RuntimeValue; b: RuntimeValue };
  /** Division: `a / b` (number). */
  export type RuntimeDiv = { op: "div"; a: RuntimeValue; b: RuntimeValue };
  /** Clamp `x` to `[lo, hi]` (number). */
  export type RuntimeClamp = { op: "clamp"; x: RuntimeValue; lo: RuntimeValue; hi: RuntimeValue };
  /** Linear interpolation between `a` and `b` by `t` (number). */
  export type RuntimeLerp = { op: "lerp"; a: RuntimeValue; b: RuntimeValue; t: RuntimeValue };
  /** Less-than comparison (boolean). */
  export type RuntimeLt = { op: "lt"; a: RuntimeValue; b: RuntimeValue };
  /** Less-than-or-equal comparison (boolean). */
  export type RuntimeLe = { op: "le"; a: RuntimeValue; b: RuntimeValue };
  /** Greater-than comparison (boolean). */
  export type RuntimeGt = { op: "gt"; a: RuntimeValue; b: RuntimeValue };
  /** Greater-than-or-equal comparison (boolean). */
  export type RuntimeGe = { op: "ge"; a: RuntimeValue; b: RuntimeValue };
  /** Equality comparison (boolean). */
  export type RuntimeEq = { op: "eq"; a: RuntimeValue; b: RuntimeValue };
  /** Inequality comparison (boolean). */
  export type RuntimeNe = { op: "ne"; a: RuntimeValue; b: RuntimeValue };
  /** Boolean conjunction. */
  export type RuntimeAnd = { op: "and"; a: RuntimeValue; b: RuntimeValue };
  /** Boolean disjunction. */
  export type RuntimeOr = { op: "or"; a: RuntimeValue; b: RuntimeValue };
  /** Boolean inversion. */
  export type RuntimeNot = { op: "not"; x: RuntimeValue };
  /** Branchless select: `cond ? a : b`. `a` and `b` share a type. */
  export type RuntimeSelect = { op: "select"; cond: RuntimeValue; a: RuntimeValue; b: RuntimeValue };

  /** A node in the authored runtime-value tree. Closed vocabulary: every node
   * the evaluator accepts is one of these variants. New opcodes extend this
   * union in lockstep with the Rust `IrNode` enum. */
  export type RuntimeValue =
    | RuntimeConst
    | RuntimeRead
    | RuntimeAdd
    | RuntimeSub
    | RuntimeMul
    | RuntimeDiv
    | RuntimeClamp
    | RuntimeLerp
    | RuntimeLt
    | RuntimeLe
    | RuntimeGt
    | RuntimeGe
    | RuntimeEq
    | RuntimeNe
    | RuntimeAnd
    | RuntimeOr
    | RuntimeNot
    | RuntimeSelect;

  /** A builder operand: an already-built node, or a bare `number`/`boolean`
   * literal that the builder auto-wraps into a `const` node. */
  type RuntimeOperand = RuntimeValue | ComputedRef<unknown> | number | boolean;

  /** A pre-wrapped behavior-guard node. Fluent methods build IR nodes and are
   * inherited rather than serialized, so a guard remains plain descriptor data. */
  export type RuntimeGuardNode = RuntimeValue & {
    le(other: RuntimeOperand): RuntimeGuardNode;
    ge(other: RuntimeOperand): RuntimeGuardNode;
    lt(other: RuntimeOperand): RuntimeGuardNode;
    gt(other: RuntimeOperand): RuntimeGuardNode;
    eq(other: RuntimeOperand): RuntimeGuardNode;
    ne(other: RuntimeOperand): RuntimeGuardNode;
    between(lo: RuntimeOperand, hi: RuntimeOperand): RuntimeGuardNode;
    and(other: RuntimeOperand): RuntimeGuardNode;
    or(other: RuntimeOperand): RuntimeGuardNode;
    not(): RuntimeGuardNode;
  };

  /** Pure builder vocabulary for runtime values, installed as
   * `globalThis.runtime`. Every method returns a plain `RuntimeValue` object;
   * constructing a node has no FFI side effect. Bare `number`/`boolean`
   * operands are auto-wrapped into `const` nodes. Import via
   * `import { runtime } from "postretro"`. */
  export interface Runtime {
    /** Literal scalar leaf. `const` is reserved, so the builder is `constant`. */
    constant(value: number | boolean): RuntimeConst;
    /** Named-input leaf, bound to live state by name in the Rust evaluator. */
    read(name: string | ComputedRef<unknown>): RuntimeRead;
    /** `a + b` (number). */
    add(a: RuntimeOperand, b: RuntimeOperand): RuntimeAdd;
    /** `a - b` (number). */
    sub(a: RuntimeOperand, b: RuntimeOperand): RuntimeSub;
    /** `a * b` (number). */
    mul(a: RuntimeOperand, b: RuntimeOperand): RuntimeMul;
    /** `a / b` (number). */
    div(a: RuntimeOperand, b: RuntimeOperand): RuntimeDiv;
    /** Clamp `x` to `[lo, hi]` (number). */
    clamp(x: RuntimeOperand, lo: RuntimeOperand, hi: RuntimeOperand): RuntimeClamp;
    /** Linear interpolation between `a` and `b` by `t` (number). */
    lerp(a: RuntimeOperand, b: RuntimeOperand, t: RuntimeOperand): RuntimeLerp;
    /** `a < b` (boolean). */
    lt(a: RuntimeOperand, b: RuntimeOperand): RuntimeLt;
    /** `a <= b` (boolean). */
    le(a: RuntimeOperand, b: RuntimeOperand): RuntimeLe;
    /** `a > b` (boolean). */
    gt(a: RuntimeOperand, b: RuntimeOperand): RuntimeGt;
    /** `a >= b` (boolean). */
    ge(a: RuntimeOperand, b: RuntimeOperand): RuntimeGe;
    /** `a == b` (boolean). */
    eq(a: RuntimeOperand, b: RuntimeOperand): RuntimeEq;
    /** `a != b` (boolean). */
    ne(a: RuntimeOperand, b: RuntimeOperand): RuntimeNe;
    /** Boolean conjunction. Prefer this over native `&&` on a node. */
    and(a: RuntimeOperand, b: RuntimeOperand): RuntimeAnd;
    /** Boolean disjunction. Prefer this over native `||` on a node. */
    or(a: RuntimeOperand, b: RuntimeOperand): RuntimeOr;
    /** Boolean inversion. Prefer this over native `!` on a node. */
    not(x: RuntimeOperand): RuntimeNot;
    /** Branchless select: `cond ? a : b`. `a` and `b` share a type. */
    select(cond: RuntimeOperand, a: RuntimeOperand, b: RuntimeOperand): RuntimeSelect;
  }

  /** Runtime-value builder vocabulary global. */
  export const runtime: Runtime;

  // -------------------------------------------------------------------------
  // Behavior-graph guard and candidate inputs (sdk/lib/brain.ts). Pre-wrapped
  // IR input leaves for the fixed brain and candidate namespaces plus the
  // `@state.<name>` leaf builder — pure SDK sugar over `runtime.read`, not
  // primitives. The property sets mirror `BRAIN_INPUTS` in
  // crates/foundation/src/brain.rs and `CANDIDATE_INPUTS` in
  // crates/foundation/src/candidate.rs.

  /** The fixed brain-fact namespace a transition guard may read. Each property
   * is an IR input leaf, usable anywhere a `runtime` builder takes an operand. */
  export interface BrainInputs {
    /** `true` while the enemy has a selected target this tick. This is the only authoritative target-presence test (boolean). */
    readonly hasTarget: RuntimeGuardNode;
    /** Distance to the selected target in metres, or `1e9` with no target — so a bare `le(targetDistance, r)` reads false untargeted (number). */
    readonly targetDistance: RuntimeGuardNode;
    /** Milliseconds since the currently evaluated activity was entered. Parent and nested activity rows read their own clocks. A commitment window is a guard over this, not an engine mechanism (number). */
    readonly timeInActivityMs: RuntimeGuardNode;
    /** Milliseconds remaining on the selected offense action's named attack timer; zero with no action or a missing attack-map entry. Guard reads are pre-transition (number). */
    readonly attackCooldownMs: RuntimeGuardNode;
    /** `true` on the enemy's decide ticks, where acquisition is checked: 15 times a second in view or engaged, every 2 s dormant (boolean). */
    readonly acquisitionDue: RuntimeGuardNode;
    /** The enemy's current hit points (number). */
    readonly health: RuntimeGuardNode;
    /** The enemy's maximum hit points (number). */
    readonly maxHealth: RuntimeGuardNode;
    /** The selected target's current hit points, or zero with no target or no health component (number). */
    readonly targetHealth: RuntimeGuardNode;
    /** The selected target's maximum hit points, or zero with no target or no health component (number). */
    readonly targetMaxHealth: RuntimeGuardNode;
    /** `true` once the selected target's death sweep has handled it; false with no target (boolean). */
    readonly targetDied: RuntimeGuardNode;
    /** XZ distance from this enemy's spawn-time home anchor; zero at home and meaningful without a selected target (number). */
    readonly distanceFromAnchor: RuntimeGuardNode;
    /** `true` when directional sentiment from this enemy's faction toward its selected target is negative; false with no target (boolean). */
    readonly targetHostile: RuntimeGuardNode;
    /** `true` when the nav pathfinder can route this enemy to its selected target by the enemy's own `slopes`; false with no target or no navmesh. It answers for walking there, not for a jump or a shot (boolean). */
    readonly targetReachable: RuntimeGuardNode;
    /** Successful attack fires since the currently-evaluated activity was entered. It is scope-relative and a fire becomes visible on the next tick's guard refresh (number). */
    readonly attacksFiredInActivity: RuntimeGuardNode;
    /** `true` when the selected target is clear on the enemy's shared, debounced sightline, which surfaces that stop sight block, on static geometry and on movers at their current pose (a closed opaque door hides the target, a cutout or glass one does not); false with no target. This is the eye's line-of-sight verdict, which perception and the engine fire gate share, before the gate's range, cooldown, and facing requirements. The fire gate also tests the gun's near path and whether the sightline passes shots, so `targetVisible` can read true through glass while every attack is held (see `attacksHeldInActivity`) (boolean). */
    readonly targetVisible: RuntimeGuardNode;
    /** Milliseconds since this enemy last took damage. A fresh never-hit brain reads `1e9`; a landed hit resets it to zero and later AI ticks monotonically age it back to that sentinel (number). */
    readonly timeSinceDamageMs: RuntimeGuardNode;
    /** Milliseconds since the selected target was last visible. A fresh never-seen brain reads `1e9`; a visible target resets it to zero and later AI ticks monotonically age it back to that sentinel (number). */
    readonly timeSinceTargetVisible: RuntimeGuardNode;
    /** XZ distance to the remembered last-known target position, or `1e9` with no memory. A bare `gt`/`ge` reads true without memory, so pair an investigate-distance guard with recent sight, or with both recent damage and `damageSourceKnown` (number). */
    readonly distanceToLastKnown: RuntimeGuardNode;
    /** Signed XZ yaw in radians from this enemy's visual `+Z` forward toward the attacker that landed its most recent damage. `0` is ahead and the two sides have opposite signs; gate it on recent damage and `damageSourceKnown` (number). */
    readonly damageBearing: RuntimeGuardNode;
    /** `true` when the most recent damaging hit supplied an attacker world
     * position. Pair this with damage recency before treating shared memory or
     * bearing as belonging to that hit (boolean). */
    readonly damageSourceKnown: RuntimeGuardNode;
    /** `true` while the enemy holds an attack turn, for any attack, as of the previous tick: it reads true from the tick after the grant (boolean). */
    readonly hasAttackTurn: RuntimeGuardNode;
    /** `true` from the tick after the selected non-looping animation's clip reaches its duration; false on a looping state; true for a non-looping state whose clip did not resolve. A flinch starts the clip over, so it is false until that plays through. Entity-wide: parent and nested rows read one value, unlike `timeInActivityMs` (boolean). */
    readonly animationDone: RuntimeGuardNode;
    /** A per-entry roll, uniform in [0, 1): drawn when the currently-evaluated activity was entered and fixed until it is left. Scope-relative like `timeInActivityMs`: each level, and its selectors, read their own roll, and every row at one level reads the same value (number). */
    readonly activityRoll: RuntimeGuardNode;
    /** Points drained from this enemy's defense layers and health since the currently-evaluated activity was entered, counting every damage producer, `applyDamage` included. Scope-relative like `timeInActivityMs`: each level, and its selectors, read their own sum, which resets to 0 when that level is entered (number). */
    readonly damageInActivity: RuntimeGuardNode;
    /** Highest awareness of any candidate, 0 to 1; 1 once it has a target. A guard on a decide reads the value that decide's acquisition check produced (number). */
    readonly awareness: RuntimeGuardNode;
    /** Attacks held since the currently-evaluated activity was entered, a gun's by a blocked near path, and a gun's or a swing's at any distance by a surface on the sightline that passes sight and stops shots, such as glass: a clip moment that whiffed on either, a burst shot skipped on a blocked near path, or an attack with no clip moment when it becomes held (counted once per hold, and again at each activity entry while still held). A launched shot or a swing that starts ends that attack's hold. Visible on the next tick's guard refresh. An eye-sight failure, a missing muzzle, a shot withheld while the enemy is not aiming, and an obstacle past the near distance that leaves the sightline clear count nothing. Host-only (number). */
    readonly attacksHeldInActivity: RuntimeGuardNode;
  }

  /** Pre-wrapped guard input leaves for the fixed `@brain.*` namespace. */
  export const brain: BrainInputs;

  /** Facts about one offered target, evaluated during acquisition. */
  export interface CandidateInputs {
    /** XZ distance from the evaluating enemy (number). */
    readonly distance: RuntimeGuardNode;
    /** Current hit points, or zero when absent (number). */
    readonly health: RuntimeGuardNode;
    /** Maximum hit points, or zero when absent (number). */
    readonly maxHealth: RuntimeGuardNode;
    /** `true` once the death sweep has handled this candidate (boolean). */
    readonly died: RuntimeGuardNode;
    /** Directional sentiment from the evaluating faction toward this candidate: negative hostile, zero neutral, positive allied (number). */
    readonly sentiment: RuntimeGuardNode;
    /** Accumulated positive damage this candidate has dealt to the evaluating enemy, or zero when it has not damaged that enemy since its latest respawn (number). */
    readonly damageDealtToMe: RuntimeGuardNode;
    /** Milliseconds since this candidate last damaged the evaluating enemy, or `1e9` when it has not damaged that enemy since its latest respawn (number). */
    readonly timeSinceDamageFromCandidate: RuntimeGuardNode;
    /** Retaliation tolerance resolved from this enemy's archetype override, then its directed faction pair toward this candidate, or `f32::MAX` when unauthored (number). */
    readonly tolerance: RuntimeGuardNode;
  }

  /** Pre-wrapped leaves for graph candidate eligibility. */
  export const candidate: CandidateInputs;

  /** Read a per-entity state field as a guard input: `state("poise")` is the `@state.poise` leaf. Unset fields read as `0`. Impact policies and reactions write these; guards only read them. To send an enemy into an activity from a hit or a level script, read a marker status instead: `hasStatus(broken)`. */
  export function state(name: string): RuntimeGuardNode;

  /** Read the brain entity's own defense layer as guard inputs, as `state(name)` reads its own state: `defense(armor).current.le(0)`. An entity without the layer reads `0`; a bad reference fails load. */
  export function defense(layer: DefenseLayer): Readonly<{ current: RuntimeGuardNode; capacity: RuntimeGuardNode }>;

  /** `true` while the brain entity carries a live instance of `status`, from any applier: `{ to: "flee", when: hasStatus(burning) }`. A status `defineMod` does not register fails load. */
  export function hasStatus(status: Status): RuntimeGuardNode;

  /** `true` while the enemy holds a turn for `attack`, one of its archetype's attacks, as of the previous tick. Naming another attack fails load; anything but an attack handle throws at the call. Reading it registers no attack. */
  export function attackTurnHeld(attack: Attack): RuntimeGuardNode;

  /** `true` when a request for `attack`, one of its archetype's attacks, would be granted now against the previous tick's counts and reservations, leaving out the enemy's own pending request. False with no target, and for an attack sharing a token with a turn the enemy holds. Naming another attack fails load; anything but an attack handle throws at the call. Reading it registers no attack. */
  export function attackTurnFree(attack: Attack): RuntimeGuardNode;

  // -------------------------------------------------------------------------
  // UI navigation intents — the closed gamepad-first nav vocabulary the input
  // stage produces (keyboard arrows/enter/escape, D-pad, stick edges) and that
  // UI authors reference in `capturesNav` and focus policy. Wire names mirror
  // the Rust `NavIntent` enum (input/ui_nav.rs). Template-literal-typed so a
  // typo in a `"nav.*"` string is a compile error.
  // See: context/research/ui-layer.md §16.

  /** The bare nav-intent names without the `nav.` prefix. */
  export type NavIntentName =
    | "up" | "down" | "left" | "right"
    | "next" | "prev"
    | "confirm" | "cancel"
    | "menu" | "options"
    | "tabNext" | "tabPrev";

  /** A UI navigation intent wire name. Template-literal type over the closed
   * `NavIntentName` set, so only `"nav.up"` … `"nav.tabPrev"` type-check. */
  export type NavIntent = `nav.${NavIntentName}`;

  /** Rig-independent worn prop identity; each rig supplies its own mount. */
  export type Gear = { readonly kind: "gear"; readonly name: string };
  /** A capacity selection for a literal layer already declared by the archetype. `layer` takes a `defineDefenseLayer` handle; the built set keeps only its `kind` and `name`, so it reads no player layer. */
  export type EquipmentLayerOverride = { readonly layer: { readonly kind: "defenseLayer"; readonly name: string }; readonly capacity: number };
  /** The set definer's options. Every key is optional. */
  export type EquipmentOptions = {
    /** Carried weapons this set lists; each is carried holstered until wielded. Built-in weapons are always ready and never wielded. */
    readonly weapons?: readonly WeaponEntityDescriptor[];
    /** The weapon raised at spawn; it must be listed in `weapons`. Omitted, the first listed weapon that is not built in is wielded. */
    readonly wield?: WeaponEntityDescriptor;
    /** Worn gear this set puts on; each needs a mount on the rig. */
    readonly gear?: readonly Gear[];
    /** Capacity selections for defense layers the archetype already declares. Literal layers only. */
    readonly layers?: readonly EquipmentLayerOverride[];
  };
  /** Inlined authoring bundle, never retained as per-instance runtime state. */
  export type Equipment = { readonly kind: "equipment"; readonly name: string } & EquipmentOptions;
  /** One weighted entry in an archetype's equipment list. */
  export type EquipmentEntry = {
    /** The set this entry may draw. */
    readonly set: Equipment;
    /** Relative draw weight. Defaults to 1; 0 is never drawn at random and is chosen only by an explicit `equip`. */
    readonly weight?: number;
  };
  /** Direct TypeScript bindings derive names. Omit `name` only in a TypeScript direct top-level binding declaration whose first argument is an object literal; otherwise pass an explicit name, which works in both VMs. Applies to every overload. */
  export function defineGear(): Gear;
  export function defineGear(name: string): Gear;
  export function defineEquipment(options?: EquipmentOptions): Equipment;
  export function defineEquipment(name: string, options?: EquipmentOptions): Equipment;
  /** `true` while the brain entity currently carries `weapon`, wielded or holstered. A weapon no set of the archetype lists fails load; without `equipment`, it reads true for every weapon an attack of the archetype names. */
  export function carries(weapon: WeaponEntityDescriptor): RuntimeGuardNode;
  /** `true` once `weapon` is fully raised in hand, or while a built-in weapon is carried. A weapon no set of the archetype lists fails load; without `equipment`, it follows the same rule as `carries`. */
  export function wields(weapon: WeaponEntityDescriptor): RuntimeGuardNode;
