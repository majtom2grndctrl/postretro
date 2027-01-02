// Command targets: the `npcs` and `players` groups and the subject tokens
// (`on.activators`, `on.trigger`, `on.teleporter`, `on.seam`, `on.itemSpawn`, `on.player`). Each carries exactly the verbs
// its kind supports; a verb builds the closed wire descriptor.
// See: context/lib/scripting.md §12 (Entity addressing)

import { equipmentName, weaponName } from "./equipment";
import type { StateRef } from "../data_script";
import { npcEvent } from "./npc_events";
import type { NpcEventDescriptor, NpcEventReaction, NpcEventSource } from "./npc_events";
import { playerEvent } from "./player_events";
import type {
  PlayerEventDescriptor,
  PlayerEventEdge,
  PlayerEventOptions,
  PlayerEventReaction,
} from "./player_events";

/** Kinds a group command addresses. */
export type GroupKind = "npc" | "player";

/**
 * One group command: a primitive descriptor that carries `kind` (and an
 * optional `tag` filter) instead of a target. It is legal both as a reaction
 * body and directly as a sequence entry; the group resolves when the command
 * takes effect, so NPCs spawned or players joined before then are included.
 */
export type GroupCommand = {
  primitive: string;
  kind: GroupKind;
  tag?: string;
  args: Record<string, unknown>;
};

/** Selects the NPCs a group command reaches. Omit `tag` for every NPC. */
export type NpcGroupFilter = { tag?: string };

/** Typed, additive partial for NPC state updates. */
export type NpcStateUpdateArgs = { aggro?: boolean };

/**
 * Options for relocating a player to its seat placement on the next tick.
 * `health` lies in (0, max] and defaults to the pawn's maximum; a value
 * outside that range, or a non-finite one, warns and restores the maximum.
 * `lifeState` names the state to enter at elapsed zero and defaults to the
 * descriptor's `initial`.
 */
export type RespawnOptions = { health?: number; lifeState?: string };

/**
 * Brain-driven characters that are not players, whatever their faction
 * sentiment. Opaque: no members, no length. Commands run on the host and in
 * single player only.
 */
export interface NpcGroup {
  equip(set: import("postretro").Equipment): GroupCommand;
  wield(weapon: import("postretro").WeaponEntityDescriptor): GroupCommand;
  /** Fire named reactions on the host for each matching NPC's entry into the source state. Return the event under `npcEvents`. */
  on(source: NpcEventSource, fire: readonly NpcEventReaction[]): NpcEventDescriptor;
  /** Apply a typed partial to each NPC's state. */
  update(fields: NpcStateUpdateArgs): GroupCommand;
  /** Damage each NPC by a finite, non-negative amount. */
  damage(amount: number, options?: DamageOptions): GroupCommand;
  /** Apply `status` to each NPC as `script.applyStatus`; one without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
  applyStatus(status: import("postretro").Status): GroupCommand;
  /** Remove every applier's instance of `status` from each NPC. Host and single player only. */
  clearStatus(status: import("postretro").Status): GroupCommand;
}

/**
 * Every player pawn bound to a seat; a seat in a disconnect hold is skipped,
 * and single player reaches the local pawn. Opaque: no members, no length.
 * Commands run on the host and in single player only.
 */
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
  grantResource(resource: import("postretro").Resource, amount: number): GroupCommand;
  /** Take `amount` of `resource` from each player, clamped at zero without restarting refill. */
  takeResource(resource: import("postretro").Resource, amount: number): GroupCommand;
  /**
   * Refill each player's `layer`: omit `amount` to fill to capacity, or add
   * a finite, non-negative `amount`, clamped to capacity. A player without
   * that layer warns and is skipped.
   */
  grantLayer(layer: import("postretro").DefenseLayer, amount?: number): GroupCommand;
  /** Apply `status` as `script.applyStatus`; a subject without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
  applyStatus(status: import("postretro").Status): GroupCommand;
  /** Remove every applier's instance of `status`. Host and single player only. */
  clearStatus(status: import("postretro").Status): GroupCommand;
  /** Add `delta` to each player's value of a per-owner numeric slot. */
  addSlot(slot: StateRef<number>, delta: number): GroupCommand;
  /**
   * Fire `fire` once per player whenever `edge`'s condition crosses for that
   * player. Evaluated on the host (and in single player) once per
   * authoritative tick, after the tick settles; a connected client registers
   * nothing. Effective only when returned under a
   * manifest's `playerEvents`; `options.levels` scopes a `ModManifest` entry.
   */
  on(edge: PlayerEventEdge, fire: PlayerEventReaction[], options?: PlayerEventOptions): PlayerEventDescriptor;
}

/** The subject a token command addresses: this fire's activators, the volume that fired, the teleporter that fired, the seam or item point it fired on, or the event's player. */
export type SubjectTokenTarget = "@activators" | "@trigger" | "@teleporter" | "@seam" | "@itemSpawn" | "@player";

/**
 * One subject-token command: a primitive descriptor whose `target` names the
 * fire's subject. Like a group command, it is legal both as a reaction body
 * and directly as a sequence entry — but only before any `wait`, because the
 * fire context does not survive one.
 */
export type SubjectTokenCommand = {
  primitive: string;
  target: SubjectTokenTarget;
  args: Record<string, unknown>;
};

declare const activatorsTargetBrand: unique symbol;
declare const triggerTargetBrand: unique symbol;
declare const teleporterTargetBrand: unique symbol;
declare const seamTargetBrand: unique symbol;
declare const itemSpawnTargetBrand: unique symbol;
declare const playerTargetBrand: unique symbol;

/** The pawns that caused the current trigger edge. Legal only before any `wait`. */
export interface ActivatorsTarget {
  readonly [activatorsTargetBrand]: true;
  /** Damage this fire's activators. */
  damage(amount: number, options?: DamageOptions): SubjectTokenCommand;
  /** Add health to this fire's activators. */
  grantHealth(amount: number): SubjectTokenCommand;
  /** Enter an authored life state. */
  setLifeState(name: string): SubjectTokenCommand;
  /** Respawn on the next authoritative tick, preserving inventory. */
  respawn(options?: RespawnOptions): SubjectTokenCommand;
  /** Add `amount` of `resource` to this fire's activators, clamped to each player's limit. */
  grantResource(resource: import("postretro").Resource, amount: number): SubjectTokenCommand;
  /** Take `amount` of `resource` from this fire's activators, clamped at zero without restarting refill. */
  takeResource(resource: import("postretro").Resource, amount: number): SubjectTokenCommand;
  /** Refill this fire's activators' `layer`: omit `amount` to fill, or add it, clamped to capacity. */
  grantLayer(layer: import("postretro").DefenseLayer, amount?: number): SubjectTokenCommand;
  /** Apply `status` as `script.applyStatus`; a subject without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
  applyStatus(status: import("postretro").Status): SubjectTokenCommand;
  /** Remove every applier's instance of `status`. Host and single player only. */
  clearStatus(status: import("postretro").Status): SubjectTokenCommand;
  /** Add `delta` to this fire's activators' value of a per-owner numeric slot. */
  addSlot(slot: StateRef<number>, delta: number): SubjectTokenCommand;
  /** Sell `transaction` to each of this fire's activators, one after the other: each pays and gets all of it, or is refused. */
  transact(transaction: import("postretro").Transaction): SubjectTokenCommand;
}

/**
 * The player a player event fired for (`on.player`): a command target, and
 * the owner `byPlayer(on.player)` reads. Legal only before any `wait`, and
 * only in reactions a player event fires.
 */
export interface PlayerTarget {
  readonly [playerTargetBrand]: true;
  /** Damage this event's player. */
  damage(amount: number, options?: DamageOptions): SubjectTokenCommand;
  /** Add health to this event's player. */
  grantHealth(amount: number): SubjectTokenCommand;
  /** Enter an authored life state. */
  setLifeState(name: string): SubjectTokenCommand;
  /** Respawn on the next authoritative tick, preserving inventory. */
  respawn(options?: RespawnOptions): SubjectTokenCommand;
  /** Add `amount` of `resource` to this event's player, clamped to their limit. */
  grantResource(resource: import("postretro").Resource, amount: number): SubjectTokenCommand;
  /** Take `amount` of `resource` from this event's player, clamped at zero without restarting refill. */
  takeResource(resource: import("postretro").Resource, amount: number): SubjectTokenCommand;
  /** Refill this event's player's `layer`: omit `amount` to fill, or add it, clamped to capacity. */
  grantLayer(layer: import("postretro").DefenseLayer, amount?: number): SubjectTokenCommand;
  /** Apply `status` as `script.applyStatus`; a subject without health warns and is skipped. Host and single player only; applied at the next fixed tick when it fires outside one. */
  applyStatus(status: import("postretro").Status): SubjectTokenCommand;
  /** Remove every applier's instance of `status`. Host and single player only. */
  clearStatus(status: import("postretro").Status): SubjectTokenCommand;
  /** Add `delta` to this event's player's value of a per-owner numeric slot. */
  addSlot(slot: StateRef<number>, delta: number): SubjectTokenCommand;
  /** Sell `transaction` to this event's player, who pays and gets all of it or is refused. */
  transact(transaction: import("postretro").Transaction): SubjectTokenCommand;
}

export interface TeleporterTarget {
  readonly [teleporterTargetBrand]: true;
  arm(): SubjectTokenCommand;
  disarm(): SubjectTokenCommand;
}

/** The level seam the event fired on (`on.seam`). Legal only before any `wait`. */
export interface SeamTarget {
  readonly [seamTargetBrand]: true;
  /** Arm the seam. Applies on the host at the start of its next tick; latched pawns stay latched. */
  arm(): SubjectTokenCommand;
  /** Disarm the seam. Applies on the host at the start of its next tick. */
  disarm(): SubjectTokenCommand;
}

/** The item point whose item was taken (`on.itemSpawn`). Legal only before any `wait`. */
export interface ItemSpawnTarget {
  readonly [itemSpawnTargetBrand]: true;
  /** Put a fresh item on the point. Does nothing while its item is there. */
  fire(): SubjectTokenCommand;
}

/** The trigger volume that fired the current edge. Legal only before any `wait`. */
export interface TriggerTarget {
  readonly [triggerTargetBrand]: true;
  /** Arm the volume that fired and clear its once/rearm state. */
  arm(): SubjectTokenCommand;
  /** Disarm the volume that fired. */
  disarm(): SubjectTokenCommand;
}

type CommandBuilder<R> = (primitive: string, args: Record<string, unknown>) => R;

/** `.damage` options: `type` is a registered damage-type handle. Every key
 * crosses as authored, so the engine rejects an unknown one at install. */
type DamageOptions = { readonly type?: import("postretro").DamageType } & Record<string, unknown>;

function damageArgs(amount: number, options?: DamageOptions): Record<string, unknown> {
  return options === undefined ? { amount } : { ...options, amount };
}

// The player-facing verbs, shared by `players()`, `on.activators` and
// `on.player`; only the addressing each stamps differs.
function playerVerbs<R>(make: CommandBuilder<R>) {
  return {
    damage: (amount: number, options?: DamageOptions): R =>
      make("applyDamage", damageArgs(amount, options)),
    grantHealth: (amount: number): R => make("grantHealth", { amount }),
    setLifeState: (state: string): R => make("setLifeState", { state }),
    respawn: (options: RespawnOptions = {}): R => {
      const args: Record<string, unknown> = {};
      if (options.health !== undefined) args.health = options.health;
      if (options.lifeState !== undefined) args.state = options.lifeState;
      return make("respawn", args);
    },
    grantResource: (resource: import("postretro").Resource, amount: number): R =>
      make("grantResource", { resource, amount }),
    takeResource: (resource: import("postretro").Resource, amount: number): R =>
      make("takeResource", { resource, amount }),
    grantLayer: (layer: import("postretro").DefenseLayer, amount?: number): R =>
      make("grantLayer", amount === undefined ? { layer } : { layer, amount }),
    applyStatus: (status: import("postretro").Status): R => make("applyStatus", { status }),
    clearStatus: (status: import("postretro").Status): R => make("clearStatus", { status }),
    addSlot: (slot: StateRef<number>, delta: number): R =>
      make("addSlot", { slot: slot.slot, delta }),
  };
}

function groupCommand(kind: GroupKind, tag?: string): CommandBuilder<GroupCommand> {
  return (primitive, args) =>
    tag === undefined ? { primitive, kind, args } : { primitive, kind, tag, args };
}

/** Address NPCs, optionally narrowed to those carrying `tag`. Resolved when each command takes effect. */
export function npcs(filter?: NpcGroupFilter): NpcGroup {
  const tag = filter?.tag;
  const make = groupCommand("npc", tag);
  return Object.freeze({
    equip: (set: import("postretro").Equipment) => make("equipNpc", { set: equipmentName(set, "npcs.equip") }),
    wield: (weapon: import("postretro").WeaponEntityDescriptor) => make("wieldNpc", { weapon: weaponName(weapon, "npcs.wield") }),
    on: (source: NpcEventSource, fire: readonly NpcEventReaction[]) => npcEvent(tag, source, fire),
    update: (fields: NpcStateUpdateArgs) => make("updateNpcState", fields),
    damage: (amount: number, options?: DamageOptions) =>
      make("applyDamage", damageArgs(amount, options)),
    applyStatus: (status: import("postretro").Status) => make("applyStatus", { status }),
    clearStatus: (status: import("postretro").Status) => make("clearStatus", { status }),
  });
}

/** Address every seat-bound player pawn. Resolved when each command takes effect. */
export function players(): PlayerGroup {
  return Object.freeze({ ...playerVerbs(groupCommand("player")), on: playerEvent });
}

// Subject tokens lower to one descriptor, `{ primitive, target, args }`, used
// unchanged as a reaction body or a sequence entry.
function tokenCommand(target: SubjectTokenTarget): CommandBuilder<SubjectTokenCommand> {
  return (primitive, args) => ({ primitive, target, args });
}

// What one player in particular does, so `players()` has none of it.
function onePlayerVerbs(target: SubjectTokenTarget) {
  const make = tokenCommand(target);
  return {
    ...playerVerbs(make),
    transact: (transaction: import("postretro").Transaction) => make("transact", { transaction }),
  };
}

const activatorsTarget = onePlayerVerbs("@activators");
Object.defineProperty(activatorsTarget, "__wire", { value: "@activators", enumerable: false });
export const ACTIVATORS_TARGET = Object.freeze(activatorsTarget) as unknown as ActivatorsTarget;

// `__wire` (non-enumerable) lets an engine state ref's `byPlayer`, built
// before this module loads, recognize the token without seeing it.
const playerTarget = onePlayerVerbs("@player");
Object.defineProperty(playerTarget, "__wire", { value: "@player", enumerable: false });
export const PLAYER_TARGET = Object.freeze(playerTarget) as unknown as PlayerTarget;

const triggerCommand = tokenCommand("@trigger");
const triggerTarget = {
  arm: () => triggerCommand("armTrigger", {}),
  disarm: () => triggerCommand("disarmTrigger", {}),
};
Object.defineProperty(triggerTarget, "__wire", { value: "@trigger", enumerable: false });
export const TRIGGER_TARGET = Object.freeze(triggerTarget) as unknown as TriggerTarget;

const teleporterCommand = tokenCommand("@teleporter");
const teleporterTarget = {
  arm: () => teleporterCommand("armTeleporter", {}),
  disarm: () => teleporterCommand("disarmTeleporter", {}),
};
Object.defineProperty(teleporterTarget, "__wire", { value: "@teleporter", enumerable: false });
export const TELEPORTER_TARGET = Object.freeze(teleporterTarget) as unknown as TeleporterTarget;

const seamCommand = tokenCommand("@seam");
const seamTarget = {
  arm: () => seamCommand("armSeam", {}),
  disarm: () => seamCommand("disarmSeam", {}),
};
Object.defineProperty(seamTarget, "__wire", { value: "@seam", enumerable: false });
export const SEAM_TARGET = Object.freeze(seamTarget) as unknown as SeamTarget;

const itemSpawnCommand = tokenCommand("@itemSpawn");
const itemSpawnTarget = {
  fire: () => itemSpawnCommand("fireItemSpawn", {}),
};
Object.defineProperty(itemSpawnTarget, "__wire", { value: "@itemSpawn", enumerable: false });
export const ITEM_SPAWN_TARGET = Object.freeze(itemSpawnTarget) as unknown as ItemSpawnTarget;
