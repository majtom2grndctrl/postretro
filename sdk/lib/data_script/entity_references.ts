// Entity descriptor reference lowering, shared by the identity builder.
// See: context/lib/scripting.md §2 (Identity handles).
import { loweredValue } from "../util/expression_refs";

// Lists and entries these builders already lowered. A defined entity's
// `components`, `inventory` or `mesh` fed into another `defineEntity` passes
// them through; an authored string never lands here, so it still rejects.
const loweredLoadouts = new WeakSet<object>();
const loweredMountEntries = new WeakSet<object>();

/** Identity builder for entity type descriptors returned from `ModManifest.entities`. `descriptor` is the full archetype object: optional `canonicalName`, optional `components.inventory.loadout`, and optional component presets. Pure: no engine side effects. */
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
    const reference = weapon as import("postretro").EntityTypeDescriptor;
    const weaponBlock = reference.components?.weapon;
    if (weaponBlock === null || typeof weaponBlock !== "object" || Array.isArray(weaponBlock)) {
      throw new Error(`${weaponName} must reference a descriptor with a weapon block`);
    }
    if (typeof reference.canonicalName !== "string" || reference.canonicalName.length === 0) {
      throw new Error(`${weaponName} must reference a descriptor with a canonical name`);
    }
    const loweredEntry = { ...(entry as object), item: reference.canonicalName };
    loweredMountEntries.add(loweredEntry);
    return loweredEntry;
  });

  (descriptor as { components: unknown }).components = {
    ...components,
    mesh: { ...mesh, mounts: lowered },
  };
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
    | { layers?: unknown; resist?: unknown }
    | null
    | undefined;
  if (health === null || typeof health !== "object") return;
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

