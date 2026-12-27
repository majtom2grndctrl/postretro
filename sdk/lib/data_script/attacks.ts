// Attack, stance, attack-mode and strike declarations: `defineAttack`,
// `defineStance`, `defineAttackMode`, `defineStrike` and the `attackMode`
// alt-fire routes. A handle carries its whole declaration, so a behavior or
// weapon that references it needs no separate registration; load-time lowering
// in the engine resolves handles to the names the runtime descriptor uses.
// See: context/lib/scripting.md §2 (Attack and stance declarations)

type Attack = import("postretro").Attack;
type AttackDeclaration = import("postretro").AttackDeclaration;
type Stance = import("postretro").Stance;
type StanceOptions = import("postretro").StanceOptions;
type AttackMode = import("postretro").AttackMode;
type AttackModeDeclaration = import("postretro").AttackModeDeclaration;
type AttackModeRoutes = import("postretro").AttackModeRoutes;
type Strike = import("postretro").Strike;
type StrikeOptions = import("postretro").StrikeOptions;
import { boolRef, loweredValue } from "../util/expression_refs";

const ATTACK_NAME_DIAGNOSTIC = "defineAttack without an explicit name is binding-name sugar: it needs a direct top-level `const` binding and an object-literal argument, or pass the name explicitly as defineAttack(\"name\", { ... })";
const ATTACK_MODE_NAME_DIAGNOSTIC = "defineAttackMode without an explicit name is binding-name sugar: it needs a direct top-level `const` binding and an object-literal argument, or pass the name explicitly as defineAttackMode(\"name\", { ... })";
const STANCE_NAME_DIAGNOSTIC = "defineStance without an explicit name is binding-name sugar: it needs a direct top-level `const` binding and an object-literal argument, or pass the name explicitly as defineStance(\"name\", { ... })";
const STRIKE_NAME_DIAGNOSTIC = "defineStrike without an explicit name is binding-name sugar: it needs a direct top-level `const` binding and an object-literal argument, or pass the name explicitly as defineStrike(\"name\", { ... })";

/** Declare an attack: its engine fields (`strike`, `cooldownMs`, `queueRange`, `draws`, ... or `weapon`, or a contact attack's `damage` and `maxRange`) plus the stance it begins and ends in and its `release` and `recover`. Omit `name` only in a TypeScript direct top-level binding declaration compiled by scripts-build, which names it by its binding. Reference the handle wherever an attack is meant: `action: { attack }`, `attackTurn`, a behavior's `attacks` list, `attackTurnFree`, `attackTurnHeld`. */
export function defineAttack(declaration: AttackDeclaration): Attack;
export function defineAttack(name: string, declaration: AttackDeclaration): Attack;
export function defineAttack(
  nameOrDeclaration: string | AttackDeclaration,
  declaration?: AttackDeclaration,
): Attack {
  if (typeof nameOrDeclaration !== "string") throw new TypeError(ATTACK_NAME_DIAGNOSTIC);
  return Object.freeze({ ...(declaration ?? {}), kind: "attack", name: nameOrDeclaration }) as unknown as Attack;
}

/** Declare a stance: a pose an enemy rests in before an attack that names it as its `beginningStance`. Omit `name` only in a TypeScript direct top-level binding declaration compiled by scripts-build, which names it by its binding. */
export function defineStance(options: StanceOptions): Stance;
export function defineStance(name: string, options: StanceOptions): Stance;
export function defineStance(
  nameOrOptions: string | StanceOptions,
  options?: StanceOptions,
): Stance {
  if (typeof nameOrOptions !== "string") throw new TypeError(STANCE_NAME_DIAGNOSTIC);
  return Object.freeze({ ...(options ?? {}), kind: "stance", name: nameOrOptions }) as unknown as Stance;
}

/** Declare an attack mode: a configuration a weapon offers, overriding its `primary`, `secondary`, reach (`rangeScale`), `damageType`, `projectile`, `splash` or idle pose (`clips`). Omit `name` only in a TypeScript direct top-level binding declaration compiled by scripts-build, which names it by its binding. List the handle in a weapon's `modes`; reference it as a weapon's `defaultMode`, in `attackMode.select(mode)` and as an attack's `mode`. */
export function defineAttackMode(declaration: AttackModeDeclaration): AttackMode;
export function defineAttackMode(name: string, declaration: AttackModeDeclaration): AttackMode;
export function defineAttackMode(
  nameOrDeclaration: string | AttackModeDeclaration,
  declaration?: AttackModeDeclaration,
): AttackMode {
  if (typeof nameOrDeclaration !== "string") throw new TypeError(ATTACK_MODE_NAME_DIAGNOSTIC);
  return Object.freeze({ ...(declaration ?? {}), kind: "attackMode", name: nameOrDeclaration }) as unknown as AttackMode;
}

/** Declare a strike: one swing of a melee weapon or of an enemy's body, with its `arc` in degrees and, optionally, its `reach`, `damage`, `damageType`, `swingMs`, hit `window`, combo `chain`, `knockback` and `scale`. Omit `name` only in a TypeScript direct top-level binding declaration compiled by scripts-build, which names it by its binding. List the handle in the `steps` of a weapon whose `resolution` is `"melee"`; several strikes are a combo, and one handle may stand in many places. Or name it as an attack's `strike`, with its `reach` and `damage` set. The name labels the strike in messages, so two strikes may share one. */
export function defineStrike(options: StrikeOptions): Strike;
export function defineStrike(name: string, options: StrikeOptions): Strike;
export function defineStrike(
  nameOrOptions: string | StrikeOptions,
  options?: StrikeOptions,
): Strike {
  if (typeof nameOrOptions !== "string") throw new TypeError(STRIKE_NAME_DIAGNOSTIC);
  const fields: Record<string, unknown> = { ...(options ?? {}) };
  const scale = fields.scale;
  // A fluent ref keeps its node outside the object, so it would not survive
  // serialization. Anything else crosses as authored, for the engine to judge.
  if (scale !== null && typeof scale === "object" && !Array.isArray(scale)) {
    fields.scale = Object.freeze(
      Object.fromEntries(Object.entries(scale).map(([axis, value]) => [axis, loweredValue(value)])),
    );
  }
  return Object.freeze({ ...fields, kind: "strike", name: nameOrOptions }) as unknown as Strike;
}

const ATTACK_MODE_IS_DIAGNOSTIC = "attackMode.is takes an attack-mode handle from defineAttackMode";

/** Alt-fire routes: a weapon's or mode's `secondary` may take one in place of an activation. A route acts only on a weapon listing two or more modes. `is(mode)` tests the player's applied mode. */
export const attackMode: AttackModeRoutes = Object.freeze({
  cycle: () => Object.freeze({ kind: "attackModeRoute", route: "cycle" }),
  select: (mode: AttackMode) => Object.freeze({ kind: "attackModeRoute", route: "select", mode }),
  is: (mode: AttackMode) => {
    if (mode === null || typeof mode !== "object" || (mode as { kind?: unknown }).kind !== "attackMode") {
      throw new TypeError(ATTACK_MODE_IS_DIAGNOSTIC);
    }
    return boolRef({ op: "input", name: `player.inAttackMode:${mode.name}` });
  },
}) as unknown as AttackModeRoutes;
