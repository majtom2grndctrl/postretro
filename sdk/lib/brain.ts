// Behavior-graph guard and candidate inputs: pre-wrapped IR input leaves for
// the fixed brain and candidate namespaces, plus the `@state.<name>` leaf
// builder.
//
// These are pure SDK sugar over `runtime.read(...)` — no primitive, no FFI. A
// leaf is plain data (`{ op: "input", name }`), so sharing one frozen node
// across every guard that reads it is safe: the `runtime` builders never mutate
// their operands.
//
// SYNC OBLIGATION: `brain` mirrors the `BRAIN_INPUTS` table in
// `crates/foundation/src/brain.rs`; `candidate` mirrors `CANDIDATE_INPUTS` in
// `crates/foundation/src/candidate.rs`. `brain.luau` carries both sets. Adding
// an input means editing both preludes and both typedef templates;
// `brain_input_typedefs_match_the_foundation_table` (in
// `crates/sim/src/scripting/typedef/tests/surface.rs`) fails until the
// templates agree with the table.
// See: context/lib/scripting.md §11 · context/lib/entity_model.md §4

import type { RuntimeGuardNode } from "postretro";
import { weaponName } from "./data_script/equipment";
import { runtime } from "./runtime";

function input(name: string): RuntimeGuardNode {
  return Object.freeze(runtime.read(name)) as RuntimeGuardNode;
}

/** The fixed brain-fact namespace a transition guard may read. Each property is
 * an IR input leaf, usable anywhere a `runtime` builder takes an operand. */
export interface BrainInputs {
  /** `true` while the enemy has a selected target this tick. This is the only
   * authoritative target-presence test (boolean). */
  readonly hasTarget: RuntimeGuardNode;
  /** Distance to the selected target in metres, or `1e9` with no target — so a
   * bare `le(targetDistance, r)` reads false untargeted (number). */
  readonly targetDistance: RuntimeGuardNode;
  /** Milliseconds since the currently evaluated activity was entered. This is
   * scope-relative: parent and nested activity rows read their own clocks. A
   * commitment window is a guard over this, not an engine mechanism (number). */
  readonly timeInActivityMs: RuntimeGuardNode;
  /** Milliseconds remaining on the selected offense action's named attack
   * timer; zero with no action or a missing attack-map entry. Guard reads are
   * pre-transition (number). */
  readonly attackCooldownMs: RuntimeGuardNode;
  /** `true` on the enemy's decide ticks, where acquisition is checked: 15
   * times a second in view or engaged, every 2 s dormant (boolean). */
  readonly acquisitionDue: RuntimeGuardNode;
  /** The enemy's current hit points (number). */
  readonly health: RuntimeGuardNode;
  /** The enemy's maximum hit points (number). */
  readonly maxHealth: RuntimeGuardNode;
  /** The selected target's current hit points, or zero with no target or no
   * health component (number). */
  readonly targetHealth: RuntimeGuardNode;
  /** The selected target's maximum hit points, or zero with no target or no
   * health component (number). */
  readonly targetMaxHealth: RuntimeGuardNode;
  /** `true` once the selected target's death sweep has handled it; false with
   * no target (boolean). */
  readonly targetDied: RuntimeGuardNode;
  /** XZ distance from this enemy's spawn-time home anchor; zero at home and
   * meaningful even without a selected target (number). */
  readonly distanceFromAnchor: RuntimeGuardNode;
  /** `true` when the selected target has negative directional sentiment from
   * this enemy's faction; false with no target (boolean). */
  readonly targetHostile: RuntimeGuardNode;
  /** `true` when the nav pathfinder can route this enemy to its selected
   * target by the enemy's own `slopes`; false with no target or no navmesh. It
   * answers for walking there, not for a jump or a shot (boolean). */
  readonly targetReachable: RuntimeGuardNode;
  /** Successful attack fires since the currently-evaluated activity was
   * entered. It is scope-relative and a fire becomes visible on the next tick's
   * guard refresh (number). */
  readonly attacksFiredInActivity: RuntimeGuardNode;
  /** `true` when the selected target is clear on the enemy's shared,
   * debounced sightline, which surfaces that stop sight block, on static
   * geometry and on movers at their current pose (a closed opaque door hides
   * the target, a cutout or glass one does not); false with no target. This is
   * the eye's line-of-sight verdict, which perception and the engine fire gate
   * share, before the gate's range, cooldown, and facing requirements. The fire
   * gate also tests the gun's near path and whether the sightline passes shots,
   * so `targetVisible` can read true through glass while every attack is held
   * (see `attacksHeldInActivity`) (boolean). */
  readonly targetVisible: RuntimeGuardNode;
  /** Milliseconds since this enemy last took damage. A fresh never-hit brain
   * reads `1e9`; a landed hit resets it to zero and later AI ticks monotonically
   * age it back to that sentinel (number). */
  readonly timeSinceDamageMs: RuntimeGuardNode;
  /** Milliseconds since the selected target was last visible. A fresh
   * never-seen brain reads `1e9`; a visible target resets it to zero and later
   * AI ticks monotonically age it back to that sentinel (number). */
  readonly timeSinceTargetVisible: RuntimeGuardNode;
  /** XZ distance to the remembered last-known target position, or `1e9` with
   * no memory. A bare `gt`/`ge` reads true without memory, so pair an
   * investigate-distance guard with recent sight, or with both recent damage
   * and `damageSourceKnown` (number). */
  readonly distanceToLastKnown: RuntimeGuardNode;
  /** Signed XZ yaw in radians from this enemy's visual `+Z` forward toward the
   * attacker that landed its most recent damage. `0` is ahead and the two
   * sides have opposite signs; gate it on recent damage and
   * `damageSourceKnown` (number). */
  readonly damageBearing: RuntimeGuardNode;
  /** `true` when the most recent damaging hit supplied an attacker world
   * position. Pair this with damage recency before treating shared memory or
   * bearing as belonging to that hit (boolean). */
  readonly damageSourceKnown: RuntimeGuardNode;
  /** `true` while the enemy holds an attack turn, for any attack, as of the
   * previous tick: it reads true from the tick after the grant (boolean). */
  readonly hasAttackTurn: RuntimeGuardNode;
  /** `true` from the tick after the selected non-looping animation's clip
   * reaches its duration; false on a looping state; true for a non-looping state whose
   * clip did not resolve. A flinch starts the clip over, so it is false until
   * that plays through. Entity-wide: parent and nested rows read one value,
   * unlike `timeInActivityMs` (boolean). */
  readonly animationDone: RuntimeGuardNode;
  /** A per-entry roll, uniform in [0, 1): drawn when the currently-evaluated
   * activity was entered and fixed until it is left. Scope-relative like
   * `timeInActivityMs`: each level, and its selectors, read their own roll,
   * and every row at one level reads the same value (number). */
  readonly activityRoll: RuntimeGuardNode;
  /** Points drained from this enemy's defense layers and health since the
   * currently-evaluated activity was entered, counting every damage producer,
   * `applyDamage` included. Scope-relative like `timeInActivityMs`: each
   * level, and its selectors, read their own sum, which resets to 0 when that
   * level is entered (number). */
  readonly damageInActivity: RuntimeGuardNode;
  /** Highest awareness of any candidate, 0 to 1; 1 once it has a target. A
   * guard on a decide reads the value that decide's acquisition check
   * produced (number). */
  readonly awareness: RuntimeGuardNode;
  /** Attacks held since the currently-evaluated activity was entered, a gun's
   * by a blocked near path, and a gun's, a swing's or a contact strike's at
   * any distance by a surface on the sightline that passes sight and stops
   * shots, such as glass: a clip moment that whiffed on either, a burst shot
   * skipped on a blocked near path, or an attack with no clip moment when it
   * becomes held (counted once per hold, and again at each activity entry
   * while still held). A launched shot, a swing that starts or a landed
   * contact strike ends that attack's hold. Visible on the next tick's guard
   * refresh. An eye-sight failure, a missing
   * muzzle, a shot withheld while the enemy is not aiming, and an obstacle
   * past the near distance that leaves the sightline clear count nothing.
   * Host-only (number). */
  readonly attacksHeldInActivity: RuntimeGuardNode;
}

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
  /** Directional sentiment from the evaluating faction toward this candidate:
   * negative hostile, zero neutral, positive allied (number). */
  readonly sentiment: RuntimeGuardNode;
  /** Accumulated positive damage this candidate has dealt to the evaluating
   * enemy, or zero when it has not damaged that enemy since its latest
   * respawn (number). */
  readonly damageDealtToMe: RuntimeGuardNode;
  /** Milliseconds since this candidate last damaged the evaluating enemy, or
   * `1e9` when it has not damaged that enemy since its latest respawn
   * (number). */
  readonly timeSinceDamageFromCandidate: RuntimeGuardNode;
  /** Retaliation tolerance resolved from this enemy's archetype override, then
   * its directed faction pair toward this candidate, or `f32::MAX` when
   * unauthored (number). */
  readonly tolerance: RuntimeGuardNode;
}

/** Pre-wrapped guard input leaves for the fixed `@brain.*` namespace. */
export const brain: BrainInputs = Object.freeze({
  hasTarget: input("@brain.hasTarget"),
  targetDistance: input("@brain.targetDistance"),
  timeInActivityMs: input("@brain.timeInActivityMs"),
  attackCooldownMs: input("@brain.attackCooldownMs"),
  acquisitionDue: input("@brain.acquisitionDue"),
  health: input("@brain.health"),
  maxHealth: input("@brain.maxHealth"),
  targetHealth: input("@brain.targetHealth"),
  targetMaxHealth: input("@brain.targetMaxHealth"),
  targetDied: input("@brain.targetDied"),
  distanceFromAnchor: input("@brain.distanceFromAnchor"),
  targetHostile: input("@brain.targetHostile"),
  targetReachable: input("@brain.targetReachable"),
  attacksFiredInActivity: input("@brain.attacksFiredInActivity"),
  targetVisible: input("@brain.targetVisible"),
  timeSinceDamageMs: input("@brain.timeSinceDamageMs"),
  timeSinceTargetVisible: input("@brain.timeSinceTargetVisible"),
  distanceToLastKnown: input("@brain.distanceToLastKnown"),
  damageBearing: input("@brain.damageBearing"),
  damageSourceKnown: input("@brain.damageSourceKnown"),
  hasAttackTurn: input("@brain.hasAttackTurn"),
  animationDone: input("@brain.animationDone"),
  activityRoll: input("@brain.activityRoll"),
  damageInActivity: input("@brain.damageInActivity"),
  awareness: input("@brain.awareness"),
  attacksHeldInActivity: input("@brain.attacksHeldInActivity"),
});

/** Pre-wrapped leaves for graph candidate eligibility. */
export const candidate: CandidateInputs = Object.freeze({
  distance: input("@candidate.distance"),
  health: input("@candidate.health"),
  maxHealth: input("@candidate.maxHealth"),
  died: input("@candidate.died"),
  sentiment: input("@candidate.sentiment"),
  damageDealtToMe: input("@candidate.damageDealtToMe"),
  timeSinceDamageFromCandidate: input("@candidate.timeSinceDamageFromCandidate"),
  tolerance: input("@candidate.tolerance"),
});

/** Read a per-entity state field as a guard input: `state("poise")` is the
 * `@state.poise` leaf. Unset fields read as `0`. Impact policies and
 * reactions write these; guards only read them. To send an enemy into an
 * activity from a hit or a level script, read a marker status instead:
 * `hasStatus(broken)`. */
export function state(name: string): RuntimeGuardNode {
  return runtime.read("@state." + name) as RuntimeGuardNode;
}

/** The `@defense.` input a layer handle reads; a bad reference (a bare string,
 * a damage-type handle) names no layer, so the read fails load. */
function defenseInput(layer: unknown, capacity: boolean): string {
  const handle = layer as { kind?: unknown; name?: unknown } | null;
  const name =
    handle !== null && typeof handle === "object" && handle.kind === "defenseLayer" && typeof handle.name === "string"
      ? handle.name
      : "@invalid";
  return `@defense.${name}${capacity ? ".capacity" : ""}`;
}

/** Read the brain entity's own defense layer as guard inputs, as `state(name)`
 * reads its own state: `defense(armor).current.le(0)`. An entity without the
 * layer reads `0`. */
export function defense(
  layer: import("postretro").DefenseLayer,
): Readonly<{ current: RuntimeGuardNode; capacity: RuntimeGuardNode }> {
  return Object.freeze({
    current: runtime.read(defenseInput(layer, false)) as RuntimeGuardNode,
    capacity: runtime.read(defenseInput(layer, true)) as RuntimeGuardNode,
  });
}

/** `true` while the brain entity carries a live instance of `status`, from
 * any applier: `{ to: "flee", when: hasStatus(burning) }`. A status
 * `defineMod` does not register fails load. */
export function hasStatus(status: import("postretro").Status): RuntimeGuardNode {
  const handle = status as { kind?: unknown; name?: unknown } | null;
  const name =
    handle !== null && typeof handle === "object" && handle.kind === "status" && typeof handle.name === "string"
      ? handle.name
      : "@invalid";
  return runtime.read(`@status.${name}`) as RuntimeGuardNode;
}

/** The attack name a turn fact reads. Anything but an attack handle (a bare
 * string, `undefined`, a stance) throws at the call, naming the fact. */
function attackHandleName(fact: string, attack: unknown): string {
  const handle = attack as { kind?: unknown; name?: unknown } | null;
  if (handle !== null && typeof handle === "object" && handle.kind === "attack" && typeof handle.name === "string") {
    return handle.name;
  }
  let found: string;
  if (typeof attack === "string") found = `the bare string "${attack}"`;
  else if (attack === null || attack === undefined) found = String(attack);
  else if (typeof attack === "object") found = `a "${String(handle?.kind)}" handle`;
  else found = `a ${typeof attack}`;
  throw new TypeError(`${fact}(attack): expected an attack handle from defineAttack, got ${found}`);
}

/** `true` while the enemy holds a turn for `attack`, one of its archetype's
 * attacks, as of the previous tick. Naming another attack fails load. Reading
 * it registers no attack. */
export function attackTurnHeld(attack: import("postretro").Attack): RuntimeGuardNode {
  return runtime.read("@attackTurnHeld." + attackHandleName("attackTurnHeld", attack)) as RuntimeGuardNode;
}

/** `true` when a request for `attack`, one of its archetype's attacks, would be
 * granted now against the previous tick's counts and reservations, leaving out
 * the enemy's own pending request. False with no target, and for an attack
 * sharing a token with a turn the enemy holds. Naming another attack fails
 * load. Reading it registers no attack. */
export function attackTurnFree(attack: import("postretro").Attack): RuntimeGuardNode {
  return runtime.read("@attackTurnFree." + attackHandleName("attackTurnFree", attack)) as RuntimeGuardNode;
}

/** Read current carried identity, including a holstered weapon. */
export function carries(weapon: import("postretro").WeaponEntityDescriptor): RuntimeGuardNode {
  return runtime.read("@carries." + weaponName(weapon, "carries")) as RuntimeGuardNode;
}
/** Read fully raised hand identity, or a carried built-in weapon. */
export function wields(weapon: import("postretro").WeaponEntityDescriptor): RuntimeGuardNode {
  return runtime.read("@wields." + weaponName(weapon, "wields")) as RuntimeGuardNode;
}
