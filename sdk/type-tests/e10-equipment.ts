import { carries, wields, defineDefenseLayer, defineAttack, defineEntity, defineEquipment, defineGear, defineStrike, npcs, type ActionVerb, type MountDescriptor } from "postretro";

const rifle = defineEntity({ canonicalName: "rifle", components: { weapon: {
  damage: 10, range: 30, resolution: "hitscan",
  primary: { trigger: "press", recoveryMs: 100, steps: [{ kind: "shot" }] },
} } });
const visor = defineGear("visor");
const armor = defineDefenseLayer("armor");
const kit = defineEquipment("kit", { weapons: [rifle], wield: rifle, gear: [visor], layers: [{ layer: armor, capacity: 30 }] });
const disarmed = defineEquipment("disarmed");
const draw: ActionVerb = { wield: rifle, at: "drawn" };
const mounts: MountDescriptor[] = [
  { item: rifle, attachments: { hand: "gun.gltf" }, holstered: { back: "gun.gltf" } },
  { item: rifle, holstered: { back: "gun.gltf" } },
  { item: rifle, muzzleSocket: "muzzle" },
  { item: visor, attachments: { head: "visor.gltf" } },
];
const equipped = npcs({ tag: "guards" }).equip(kit);
const wielded = npcs().wield(rifle);
const carrying = carries(rifle).and(wields(rifle));
defineEntity({ canonicalName: "guard", components: { equipment: [{ set: kit }, { set: disarmed, weight: 0 }], mesh: { model: "guard.gltf", mounts } } });

// @ts-expect-error Equipment references use handles.
npcs().equip("kit");
// @ts-expect-error Wield references use weapon descriptors.
npcs().wield("rifle");
// @ts-expect-error Gear cannot be wielded.
npcs().wield(visor);
// @ts-expect-error Guards reference weapon descriptors.
carries("rifle");
// @ts-expect-error Guards cannot reference gear.
wields(visor);
// @ts-expect-error Weapons are descriptor references.
defineEquipment("bad", { weapons: ["rifle"] });
// @ts-expect-error Gear is a gear handle.
defineEquipment("bad", { gear: [rifle] });
// @ts-expect-error Layer override references are defense layer handles.
defineEquipment("bad", { layers: [{ layer: "armor", capacity: 1 }] });
// @ts-expect-error Overrides contain only layer and capacity.
defineEquipment("bad", { layers: [{ layer: armor, capacity: 1, recharge: 1 }] });
// @ts-expect-error Gear is rig independent and accepts no model options.
defineGear("visor", { model: "visor.gltf" });
// @ts-expect-error Wield accepts a weapon descriptor.
const stringAction: ActionVerb = { wield: "rifle" };
const jab = defineAttack("jab", { strike: defineStrike("jab", { arc: 90, reach: 1, damage: 1 }), cooldownMs: 100 });
// @ts-expect-error Attack and Wield are mutually exclusive.
const mixedAction: ActionVerb = { wield: rifle, attack: jab };
// @ts-expect-error A mount requires attachments, holstered, or muzzleSocket.
const emptyMount: MountDescriptor = { item: rifle };
// @ts-expect-error A built-in muzzle cannot also be an attachment.
const mixedMount: MountDescriptor = { item: rifle, muzzleSocket: "muzzle", attachments: { hand: "gun.gltf" } };
// @ts-expect-error A built-in muzzle cannot also be holstered.
const mixedHolster: MountDescriptor = { item: rifle, muzzleSocket: "muzzle", holstered: { back: "gun.gltf" } };
void [draw, equipped, wielded, carrying, stringAction, mixedAction, emptyMount, mixedMount, mixedHolster];
