// Entity descriptor reference lowering, shared by the identity builder.
// See: context/lib/scripting.md §1 (Handles over strings).
import { weaponName, gearName } from "./equipment";
import { boolNode, loweredValue } from "../util/expression_refs";

// Lists and entries these builders already lowered. A defined entity's
// `components`, `inventory` or `mesh` fed into another `defineEntity` passes
// them through; an authored string never lands here, so it still rejects.
const loweredLoadouts = new WeakSet<object>();
const loweredMountEntries = new WeakSet<object>();

/**
 * Lowers authored weapon descriptor references to the canonical names carried
 * across the manifest boundary. This compares descriptor values only: module
 * identity is not stable across the separate script VMs.
 */
export function lowerLoadoutReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const loadout = descriptor.components?.inventory?.loadout;
  if (loadout === undefined) return;
  if (loweredLoadouts.has(loadout)) return;
  const loweredLoadout = loadout as unknown as string[];

  for (let index = 0; index < loadout.length; index += 1) {
    const entry = loadout[index];
    const entryName = `components.inventory.loadout[${index}]`;
    if (entry === null || typeof entry !== "object" || Array.isArray(entry)) {
      throw new Error(`${entryName} must reference an entity descriptor`);
    }
    const weapon = entry.components?.weapon;
    if (weapon === null || typeof weapon !== "object" || Array.isArray(weapon)) {
      throw new Error(`${entryName} must reference a descriptor with a weapon block`);
    }
    if (typeof entry.canonicalName !== "string" || entry.canonicalName.length === 0) {
      throw new Error(`${entryName} must reference a descriptor with a canonical name`);
    }
    loweredLoadout[index] = entry.canonicalName;
  }
  loweredLoadouts.add(loadout);
}

/**
 * Validates the `quickMelee` of `components.inventory` and of
 * `components.weapon`: a weapon `defineEntity` value or `false`. The handle
 * stays for native lowering, so a block spread into another entity's keeps it.
 */
export function validateQuickMeleeReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  for (const block of ["inventory", "weapon"] as const) {
    const choice: unknown = descriptor.components?.[block]?.quickMelee;
    if (choice === undefined || choice === null || choice === false) continue;
    weaponName(choice, `components.${block}.quickMelee`);
  }
}

/**
 * Lowers each `components.mesh.mounts` entry's `item` reference to its
 * canonical name, with the same by-value checks as the loadout. It lowers a
 * copy: the authored list, its entries, and a shared or spread `mesh` or
 * `components` object stay untouched, so one list serves several
 * `defineEntity` calls. The lowered copy lands on this descriptor only, and
 * its entries pass through a later `defineEntity` unchanged.
 */
export function lowerMountReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const components = descriptor.components;
  const mesh = components?.mesh;
  if (components === null || components === undefined || mesh === null || mesh === undefined) {
    return;
  }
  const mounts: unknown = mesh.mounts;
  if (!Array.isArray(mounts)) return;

  const lowered = mounts.map((entry: unknown, index: number) => {
    const entryName = `components.mesh.mounts[${index}]`;
    if (entry === null || typeof entry !== "object" || Array.isArray(entry)) {
      return entry;
    }
    if (loweredMountEntries.has(entry)) return entry;
    const weapon = (entry as { item?: unknown }).item;
    const weaponName = `${entryName}.item`;
    if (weapon === null || typeof weapon !== "object" || Array.isArray(weapon)) {
      throw new Error(`${weaponName} must reference an entity descriptor`);
    }
    if ((weapon as { kind?: unknown }).kind === "gear") {
      const fields = Object.getOwnPropertyDescriptors(entry);
      fields.item = { value: gearName(weapon, weaponName), enumerable: true };
      const copy = Object.defineProperties({}, fields);
      loweredMountEntries.add(copy);
      return copy;
    }
    const reference = weapon as import("postretro").EntityTypeDescriptor;
    const weaponBlock = reference.components?.weapon;
    if (weaponBlock === null || typeof weaponBlock !== "object" || Array.isArray(weaponBlock)) {
      throw new Error(`${weaponName} must reference a descriptor with a weapon block`);
    }
    if (typeof reference.canonicalName !== "string" || reference.canonicalName.length === 0) {
      throw new Error(`${weaponName} must reference a descriptor with a canonical name`);
    }
    const fields = Object.getOwnPropertyDescriptors(entry);
    fields.item = { value: reference.canonicalName, enumerable: true };
    const loweredEntry = Object.defineProperties({}, fields);
    loweredMountEntries.add(loweredEntry);
    return loweredEntry;
  });

  const meshFields = Object.getOwnPropertyDescriptors(mesh);
  meshFields.mounts = { value: lowered, enumerable: true };
  const componentFields = Object.getOwnPropertyDescriptors(components);
  componentFields.mesh = { value: Object.defineProperties({}, meshFields), enumerable: true };
  (descriptor as { components: unknown }).components = Object.defineProperties({}, componentFields);
}

/**
 * Replaces each fluent ref in a life state's `assistable` with its IR: a ref
 * keeps its node outside the object, so it would not survive serialization.
 */
export function lowerAssistableReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const states = descriptor.components?.lifeStates?.states;
  if (states === null || typeof states !== "object") return;
  for (const profile of Object.values(states)) {
    const assistable = (profile as { assistable?: unknown } | null)?.assistable;
    if (assistable === null || typeof assistable !== "object") continue;
    const fields = assistable as Record<string, unknown>;
    for (const field of ["radius", "holdMs"]) {
      if (fields[field] !== undefined) fields[field] = loweredValue(fields[field]);
    }
  }
}

/**
 * Replaces each fluent ref in a health layer's parameters and in each
 * `resist` (a layer's and health's own) with its IR, as `assistable` does.
 */
export function lowerDefenseLayerReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const health = descriptor.components?.health as
    | { max?: unknown; layers?: unknown; resist?: unknown }
    | null
    | undefined;
  if (health === null || typeof health !== "object") return;
  if (health.max !== undefined) {
    health.max = loweredValue(health.max);
  }
  const lowerResist = (resist: unknown) => {
    if (resist === null || typeof resist !== "object") return;
    const map = resist as Record<string, unknown>;
    for (const key of Object.keys(map)) map[key] = loweredValue(map[key]);
  };
  if (Array.isArray(health.layers)) {
    for (const entry of health.layers) {
      if (entry === null || typeof entry !== "object") continue;
      const fields = entry as Record<string, unknown>;
      for (const field of ["capacity", "rechargeDelayMs", "rechargeRate"]) {
        if (fields[field] !== undefined) fields[field] = loweredValue(fields[field]);
      }
      lowerResist(fields.resist);
    }
  }
  lowerResist(health.resist);
}

/**
 * Replaces each fluent ref in a `weaponSpeed` entry with its IR, as
 * `assistable` does.
 */
export function lowerWeaponSpeedReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const speed: unknown = descriptor.components?.weaponSpeed;
  if (speed === null || typeof speed !== "object") return;
  const fields = speed as Record<string, unknown>;
  for (const field of ["switch", "reload", "attack"]) {
    if (fields[field] !== undefined) fields[field] = loweredValue(fields[field]);
  }
}

/**
 * Replaces a fluent ref in `inventory.slots` with its IR, as `assistable` does.
 */
export function lowerInventoryReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const inventory: unknown = descriptor.components?.inventory;
  if (inventory === null || typeof inventory !== "object") return;
  const fields = inventory as Record<string, unknown>;
  if (fields.slots !== undefined) fields.slots = loweredValue(fields.slots);
}

// Weapon entries this builder made, which a later `defineEntity` passes
// through; an authored one names its weapon by string, so it rejects.
const loweredWeaponGives = new WeakSet<object>();

/**
 * Lowers a copy of a `gives` list: a weapon's `defineEntity` value becomes an
 * entry naming it, and each fluent `amount` its IR. `path` is the list's
 * authored key path.
 */
export function lowerGives(gives: unknown, path: string): unknown {
  if (!Array.isArray(gives)) return gives;
  return gives.map((entry: unknown, index: number) => {
    if (entry === null || typeof entry !== "object" || Array.isArray(entry)) return entry;
    if (loweredWeaponGives.has(entry)) return entry;
    const fields = { ...(entry as Record<string, unknown>) };
    if (fields.kind === undefined || fields.kind === "weapon") {
      const lowered = Object.freeze({ kind: "weapon", weapon: weaponName(entry, `${path}[${index}]`) });
      loweredWeaponGives.add(lowered);
      return lowered;
    }
    if (fields.amount !== undefined) fields.amount = loweredValue(fields.amount);
    return fields;
  });
}

/**
 * Lowers what `components.touchable` gives and its `takeWhen`, on a copy: the
 * authored lists and a shared or spread `touchable` stay untouched.
 */
export function lowerTouchableReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const components = descriptor.components;
  const touchable = components?.touchable as Record<string, unknown> | null | undefined;
  if (components === null || components === undefined || touchable === null || typeof touchable !== "object") {
    return;
  }
  const fields = Object.getOwnPropertyDescriptors(touchable);
  for (const key of ["gives", "ifOwned"]) {
    if (touchable[key] === undefined) continue;
    fields[key] = { value: lowerGives(touchable[key], `components.touchable.${key}`), enumerable: true };
  }
  const takeWhen = touchable.takeWhen;
  if (takeWhen !== undefined) {
    const value = typeof takeWhen === "boolean" ? boolNode(takeWhen) : loweredValue(takeWhen);
    fields.takeWhen = { value, enumerable: true };
  }
  const componentFields = Object.getOwnPropertyDescriptors(components);
  componentFields.touchable = { value: Object.defineProperties({}, fields), enumerable: true };
  (descriptor as { components: unknown }).components = Object.defineProperties({}, componentFields);
}

/**
 * Validates each wield action before the bridge: closed keys, a weapon
 * `defineEntity` value and a string `at`. The handle stays for native
 * lowering, as in the Luau twin. A checked action is copied with its own
 * fields enumerable, so a hidden `at` still crosses the JSON bridge; the
 * authored graph stays untouched.
 */
export function validateWieldReferences(descriptor: import("postretro").EntityTypeDescriptor): void {
  const seen = new WeakSet<object>();
  const visit = (value: unknown, path: string, depth: number): unknown => {
    if (value === null || typeof value !== "object" || depth >= 64 || seen.has(value)) return value;
    seen.add(value);
    const fields = Object.getOwnPropertyDescriptors(value);
    let changed = false;
    for (const key of Object.getOwnPropertyNames(value)) {
      const raw = (value as Record<string, unknown>)[key];
      let copied = raw;
      if (key === "action" && raw !== null && typeof raw === "object"
          && Object.prototype.hasOwnProperty.call(raw, "wield")) {
        for (const field of Reflect.ownKeys(raw)) {
          if (field !== "wield" && field !== "at") throw new TypeError(`${path}.action: unknown key ${String(field)}`);
        }
        const action = raw as { wield: unknown; at?: unknown };
        weaponName(action.wield, `${path}.action.wield`);
        if (action.at !== undefined && action.at !== null && typeof action.at !== "string") {
          throw new TypeError(`${path}.action.at must be a clip event name string`);
        }
        const actionFields = Object.getOwnPropertyDescriptors(raw);
        actionFields.wield = { value: action.wield, enumerable: true };
        if (Object.prototype.hasOwnProperty.call(raw, "at")) actionFields.at = { value: action.at, enumerable: true };
        copied = Object.defineProperties({}, actionFields);
      } else {
        copied = visit(raw, `${path}.${key}`, depth + 1);
      }
      if (copied !== raw) {
        fields[key] = { value: copied, enumerable: true };
        changed = true;
      }
    }
    return changed ? Object.defineProperties(Array.isArray(value) ? [] : {}, fields) : value;
  };
  const components = descriptor.components;
  if (components === null || components === undefined) return;
  const behavior = visit(components.behavior, "components.behavior", 0);
  if (behavior !== components.behavior) {
    const fields = Object.getOwnPropertyDescriptors(components);
    fields.behavior = { value: behavior, enumerable: true };
    (descriptor as { components: unknown }).components = Object.defineProperties({}, fields);
  }
}
