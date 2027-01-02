// Public root SDK entry for `postretro`.
//
// The QuickJS prelude no longer bundles this file directly. It bundles
// `prelude.ts`, which deliberately re-exports additional UI symbols as
// implementation-only globals while imports are still stripped without alias
// rewriting. Keep root public exports here non-UI; a later alias-rewrite plan
// can remove the extra prelude globals without changing this module surface.
// See: context/lib/scripting.md §7
//
// When adding public root exports here, also update TS_SDK_LIB_BLOCK and
// LUAU_SDK_LIB_BLOCK in crates/scripting-core/src/typedef/.

export type { MapEntityFilter, MapEntityForKind, MapEntityKind, MapGroupHandle } from "./map_entities";
export { getMapEntities, getMapGroups } from "./map_entities";
export { getGravity, setGravity } from "./gravity";

export { runtime } from "./runtime";

export type { Activation, ActivationShotOptions, ActivationShotScale } from "./activation";
export { activation } from "./activation";

export type { FlickerGlowOptions, GlowBuilders, PulseGlowOptions } from "./glow";
export { glow } from "./glow";

export type { BrainInputs, CandidateInputs } from "./brain";
export { carries, wields, attackTurnFree, attackTurnHeld, brain, candidate, defense, hasStatus, state } from "./brain";

export type { AnimatableScalar, AnimatableVec3 } from "./animation";

export { getGameState } from "./game_state";

export type { LightEntityHandle } from "./entities/lights";

export type { FogVolumeHandle } from "./entities/fog_volumes";

export type { EmissiveVolumeHandle } from "./entities/emissive_volumes";

export type { MoverEntityHandle } from "./entities/movers";

export type { TriggerVolumeHandle } from "./entities/triggers";
export type { TeleporterEntity, TeleporterHandle, TeleportEventDescriptor, TeleportEventReaction } from "./entities/teleporters";
export type { SeamEntity, SeamHandle, SeamEventDescriptor, SeamEventReaction } from "./entities/seams";
export type { ItemSpawnEntity, ItemSpawnHandle, ItemEventDescriptor, ItemEventReaction } from "./entities/item_spawns";
export type { GhostLinkEntity, GhostLinkHandle } from "./entities/ghost_links";

export type { SpawnerEntityHandle } from "./entities/spawners";

export type { TrapEntityHandle } from "./entities/traps";

export type { AttackPoolEntityHandle } from "./entities/attack_pools";

export type { Keyframe } from "./util/keyframes";
export { timeline, sequence } from "./util/keyframes";

export type {
  LevelManifest,
  NamedReactionDescriptor,
  ProgressReactionDescriptor,
  PrimitiveReactionDescriptor,
  SequenceReactionDescriptor,
  ManifestSequenceDescriptor,
  SequenceStep,
  SystemReactionStep,
  ReactionStepEntry,
  ReactionStepList,
  ReactionBody,
  ManifestReactionBody,
  SetFogAnimationStep,
  SetFogDensityStep,
  SetFogEdgeSoftnessStep,
  SetFogFalloffStep,
  SetFogParamsStep,
  SetFogGlowStep,
  SetEmissiveAnimationStep,
  SetEmissiveBrightnessStep,
  SetEmissiveColorStep,
  SetLightAnimationStep,
  MoverStartStep,
  MoverStopStep,
  MoverReverseStep,
  MoverGoToPathNodeStep,
  MoverSetSpinRateStep,
  ArmTriggerStep,
  DisarmTriggerStep,
  SpawnFromSpawnerStep,
  WaitStep,
  FireStep,
  CrossingParams,
  TickParams,
  TriggerEventParams,
  TeleportEventParams,
  TeleporterTarget,
  ArmTeleporterStep,
  DisarmTeleporterStep,
  SeamEventParams,
  SeamTarget,
  ArmSeamStep,
  DisarmSeamStep,
  ItemTakenParams,
  ItemSpawnTarget,
  FireItemSpawnStep,
  ArmGhostLinkStep,
  DisarmGhostLinkStep,
  SetGhostLinkMembersStep,
  SetGhostLinkColorFilterStep,
  GhostLinkMembersArgs,
  GhostColorFilterArgs,
  EmitterParams,
  EmitterTarget,
  PlayerEventParams,
  PlayerEventDescriptor,
  PlayerEventEdge,
  PlayerEventEdgeWord,
  PlayerEventDiscreteWord,
  PlayerEventOptions,
  PlayerEventReaction,
  NpcEventDescriptor,
  NpcEventReaction,
  NpcEventSource,
  PlayerTarget,
  PlayerOwner,
  OwnerToken,
  Assist,
  AssistSide,
  TriggerEventDescriptor,
  TriggerEventReaction,
  TriggerEventRule,
  TriggerPoolDescriptor,
  VolumeTriggerEventDescriptor,
  ActivatorsTarget,
  TriggerTarget,
  GroupCommand,
  GroupKind,
  NpcGroup,
  NpcGroupFilter,
  NpcStateUpdateArgs,
  PlayerGroup,
  RespawnOptions,
  SubjectTokenCommand,
  SubjectTokenTarget,
  Reaction,
  NumberValue,
  BoolValue,
  NumberRef,
  BoolRef,
  RuntimeExpressionRefs,
  Effect,
  GatedEffect,
  EffectOrGroup,
  TargetHandle,
  SourceHandle,
  Impact,
  ImpactEvent,
  ImpactEventFilter,
  StateRef,
  StoreDeclaration,
  StoreDefinition,
  StoreSlotSchema,
} from "./data_script";
export type { ComputedRef, Ref } from "./ui/widgets";
export {
  defineGear,
  defineEquipment,
  defineReaction,
  defineImpactEvent,
  scopeReactions,
  defineEntity,
  defineMod,
  configureCommand,
  defineFluid,
  defineGhostStyle,
  defineParticles,
  defineSurface,
  defaultParticles,
  spawnParticles,
  defineMapCatalog,
  defineWeaponPlacement,
  defineViewmodelMotion,
  defineTriggerPool,
  defineStore,
  defineDefenseLayer,
  defineResource,
  defineDamageType,
  defineStatus,
  defineTransaction,
  definePlayerRequest,
  defineAttackToken,
  defaultToken,
  fists,
  defineAttack,
  defineStance,
  defineAttackMode,
  defineStrike,
  attackMode,
  read,
  fromRuntime,
  set,
  update,
  when,
  updateState,
  npcs,
  players,
  wait,
  fire,
  defineTriggerEvent,
  inLifeState,
  becomes,
  ceases,
  assistReceived,
  assistGiven,
  pickedUp,
  shotFired,
  transacted,
  refused,
  requested,
  entersLifeState,
  assist,
} from "./data_script";
