// Rig-independent equipment declarations and strict identity references.
// See: context/lib/scripting.md §2 (Equipment set and gear declarations).
export function weaponName(value: unknown, path: string): string {
  const entity = value as import("postretro").WeaponEntityDescriptor | null;
  if (entity === null || typeof entity !== "object" || Array.isArray(entity)
      || "kind" in entity || entity.components?.weapon === null
      || typeof entity.components?.weapon !== "object" || Array.isArray(entity.components.weapon)
      || typeof entity.canonicalName !== "string" || entity.canonicalName.length === 0) {
    throw new TypeError(`${path}: pass the weapon's defineEntity value, never a string`);
  }
  return entity.canonicalName;
}
/** The name of an item: a weapon, or an entity with a `touchable` block. */
export function itemName(value: unknown, path: string): string {
  const entity = value as import("postretro").EntityTypeDescriptor | null;
  const isBlock = (block: unknown) => block !== null && typeof block === "object" && !Array.isArray(block);
  if (entity === null || typeof entity !== "object" || Array.isArray(entity) || "kind" in entity
      || !(isBlock(entity.components?.weapon) || isBlock(entity.components?.touchable))
      || typeof entity.canonicalName !== "string" || entity.canonicalName.length === 0) {
    throw new TypeError(`${path}: pass the defineEntity value of a weapon or a touchable, never a string`);
  }
  return entity.canonicalName;
}
function identity(value: unknown, kind: string, path: string): string {
  const wanted = `${kind === "equipment" ? "an" : "a"} ${kind} handle`;
  if (value === null || typeof value !== "object" || Array.isArray(value)) throw new TypeError(`${path}: pass ${wanted}`);
  const handle = value as { kind?: unknown; name?: unknown };
  if (handle.kind !== kind || typeof handle.name !== "string" || handle.name.length === 0) throw new TypeError(`${path}: pass ${wanted}`);
  if (kind === "gear" && Reflect.ownKeys(handle).some(key => key !== "kind" && key !== "name")) throw new TypeError(`${path}: gear handle has unknown keys`);
  return handle.name;
}
export function gearName(value: unknown, path: string): string { return identity(value, "gear", path); }
export function equipmentName(value: unknown, path: string): string { return identity(value, "equipment", path); }

// Defense-layer accessors are SDK conveniences, not equipment payload data.
function lowerLayerOverrides(value: unknown, path: string): unknown {
  if (!Array.isArray(value)) return value;
  const fields = Object.getOwnPropertyDescriptors(value);
  value.forEach((entry: unknown, index: number) => {
    if (entry === null || typeof entry !== "object" || Array.isArray(entry)) return;
    const override = entry as { layer?: unknown };
    const layer = override.layer;
    const name = identity(layer, "defenseLayer", `${path}[${index}].layer`);
    for (const key of Reflect.ownKeys(layer as object)) {
      if (key === "kind" || key === "name") continue;
      const descriptor = Object.getOwnPropertyDescriptor(layer, key);
      if ((key === "current" || key === "capacity" || key === "amount") && !descriptor?.enumerable) continue;
      throw new TypeError(`${path}[${index}].layer: unknown key ${String(key)}`);
    }
    const entryFields = Object.getOwnPropertyDescriptors(entry);
    entryFields.layer = { value: { kind: "defenseLayer", name }, enumerable: true };
    fields[String(index)] = { value: Object.defineProperties({}, entryFields), enumerable: true };
  });
  return Object.defineProperties([], fields);
}

export function defineGear(): import("postretro").Gear;
export function defineGear(name: string): import("postretro").Gear;
export function defineGear(name?: string): import("postretro").Gear {
  if (arguments.length > 1 || typeof name !== "string" || name.length === 0) throw new TypeError("defineGear needs a nonempty name: use a direct binding or defineGear(name)");
  return Object.freeze({ kind: "gear", name }) as unknown as import("postretro").Gear;
}
export function defineEquipment(options?: import("postretro").EquipmentOptions): import("postretro").Equipment;
export function defineEquipment(name: string, options?: import("postretro").EquipmentOptions): import("postretro").Equipment;
export function defineEquipment(name: string | import("postretro").EquipmentOptions = {}, options: import("postretro").EquipmentOptions = {}): import("postretro").Equipment {
  if (typeof name !== "string" || name.length === 0) throw new TypeError("defineEquipment needs a nonempty name: use a direct binding with literal options or defineEquipment(name, options)");
  if (options === null || typeof options !== "object" || Array.isArray(options)) throw new TypeError(`equipment ${name}: options must be an object`);
  for (const key of Reflect.ownKeys(options)) {
    if (typeof key !== "string" || !["weapons", "wield", "gear", "layers"].includes(key)) throw new TypeError(`equipment ${name}: unknown key ${String(key)}`);
  }
  if (Array.isArray(options.weapons)) options.weapons.forEach((weapon, index) => weaponName(weapon, `equipment ${name}.weapons[${index}]`));
  if (options.wield !== undefined && options.wield !== null) weaponName(options.wield, `equipment ${name}.wield`);
  if (Array.isArray(options.gear)) options.gear.forEach((gear, index) => gearName(gear, `equipment ${name}.gear[${index}]`));
  // Preserve raw supplied fields, including non-enumerable known keys and bad
  // VM values, for the strict native adapter; no spread or JSON bridge here.
  const fields = Object.getOwnPropertyDescriptors(options);
  if (Object.prototype.hasOwnProperty.call(options, "layers")) {
    fields.layers = { value: lowerLayerOverrides(options.layers, `equipment ${name}.layers`), enumerable: true };
  }
  fields.kind = { value: "equipment", enumerable: true };
  fields.name = { value: name, enumerable: true };
  return Object.freeze(Object.defineProperties({}, fields)) as import("postretro").Equipment;
}
