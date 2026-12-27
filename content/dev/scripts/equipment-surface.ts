// E10 equipment surface, hand-authored beside equipment-surface.luau.
// Every prop is fitted to the limitator rig. The plasma rifle reuses the rifle's
// hand bake, so both fire from its muzzle socket; `limitator_back` is the same
// gun solved flat against `spine_upper`.
import {
  activation, brain, candidate, carries, defineAttack, defineAttackMode, defineEntity,
  defineEquipment, defineGear, defineReaction, defineStrike, npcs, wields,
} from "postretro";
import type { EntityTypeDescriptor } from "postretro";
import { ballistic } from "./damage-types";
import { armor } from "./defenses";

export const equipmentBurst = defineAttackMode({
  label: "BURST",
  rangeScale: 0.6,
  primary: {
    trigger: "press", recoveryMs: 1000,
    steps: [activation.shot(), activation.wait(120), activation.shot(), activation.wait(120), activation.shot()],
  },
});
export const equipmentLong = defineAttackMode({ label: "LONG" });

export const equipmentSurfaceRifle = defineEntity({
  canonicalName: "equipment_surface_rifle",
  components: {
    weapon: {
      damage: 10, damageType: ballistic, range: 20, resolution: "projectile", lowerMs: 350, raiseMs: 180,
      primary: { trigger: "press", recoveryMs: 750, steps: [activation.shot()] },
      projectile: {
        speed: 20, radius: 0.15, lifetimeMs: 2000,
        visual: { body: { kind: "sprite", sprite: "projectiles/plasma_blue_diamond.png", size: 0.55, emissive: 2.5 } },
      },
      modes: [equipmentBurst, equipmentLong], defaultMode: equipmentBurst,
    },
  },
});
export const equipmentSurfacePlasma = defineEntity({
  canonicalName: "equipment_surface_plasma",
  components: {
    weapon: {
      damage: 14, damageType: ballistic, range: 30, resolution: "projectile", lowerMs: 350, raiseMs: 180,
      primary: { trigger: "press", recoveryMs: 500, steps: [activation.shot()] },
      projectile: {
        speed: 25, radius: 0.15, lifetimeMs: 2000,
        visual: { body: { kind: "sprite", sprite: "projectiles/plasma_blue_diamond.png", size: 0.75, emissive: 3 } },
      },
    },
  },
});

export const visor = defineGear();
export const rifleKit = defineEquipment({ weapons: [equipmentSurfaceRifle] });
export const plasmaKit = defineEquipment({
  weapons: [equipmentSurfacePlasma, equipmentSurfaceRifle],
  wield: equipmentSurfacePlasma,
  gear: [visor],
  layers: [{ layer: armor, capacity: 40 }],
});
// Zero draw weight keeps the explicit map/script-only disarmed variant available.
export const disarmedKit = defineEquipment({ weapons: [] });

const equipmentShoot = defineAttack({
  weapon: equipmentSurfaceRifle, mode: equipmentBurst,
});
const equipmentSnipe = defineAttack({
  weapon: equipmentSurfaceRifle, mode: equipmentLong,
});
const equipmentBolt = defineAttack({
  weapon: equipmentSurfacePlasma,
});
// A strike swings the body, not a carried weapon, so disarmedKit can still attack.
const equipmentJabStrike = defineStrike({ arc: 90, reach: 2, damage: 5 });
const equipmentJab = defineAttack({
  strike: equipmentJabStrike, standoffDistance: 1.5, cooldownMs: 700,
});

export const equipmentSurfaceGrunt = defineEntity<EntityTypeDescriptor>({
  canonicalName: "equipment_surface_grunt",
  components: {
    faction: "rifle.troopers",
    health: {
      max: 100, layers: [{ layer: armor, capacity: 0 }],
      hitbox: { halfExtents: [0.27, 0.91, 0.27], offset: [0, 0.91, 0] },
    },
    mesh: {
      model: "models/limitator/model.gltf",
      mounts: [
        {
          item: equipmentSurfaceRifle,
          attachments: { hand_r: "models/ar_4/limitator.gltf" },
          holstered: { spine_upper: "models/ar_4/limitator_back.gltf" },
        },
        { item: equipmentSurfacePlasma, attachments: { hand_r: "models/ar_4/limitator.gltf" } },
        { item: visor, attachments: { head: "models/visor/limitator.gltf" } },
      ],
      animations: {
        idle: { clip: "idle", loop: true },
        walk: { clip: "walk_forward", loop: true, travelSpeed: 1.5 },
        shoot: { clip: "firing_rifle", loop: true, crossfadeMs: 80 },
        draw_rifle: { clip: "reloading", loop: false, crossfadeMs: 150 },
      },
      defaultState: "idle",
    },
    equipment: [{ set: rifleKit, weight: 3 }, { set: plasmaKit }, { set: disarmedKit, weight: 0 }],
    behavior: {
      initial: "idle", moveSpeed: 3, engagementRadius: 1.5,
      candidateFilter: candidate.died.not(),
      activities: {
        idle: { animation: "idle", motion: "hold" },
        kite: { animation: "walk", motion: "strafe" },
        shoot: { animation: "shoot", motion: "chaseTarget", action: { attack: equipmentShoot } },
        snipe: { animation: "shoot", motion: "hold", action: { attack: equipmentSnipe } },
        bolt: { animation: "shoot", motion: "hold", action: { attack: equipmentBolt } },
        drawRifle: { animation: "draw_rifle", motion: "hold", action: { wield: equipmentSurfaceRifle, at: "swap" } },
        unarmed: { animation: "walk", motion: "chaseTarget" },
        jab: { animation: "shoot", motion: "hold", action: { attack: equipmentJab } },
      },
      transitions: {
        "*": [{ to: "idle", when: brain.hasTarget.not() }, { to: "idle", when: brain.targetDied }],
        idle: [
          { to: "kite", when: carries(equipmentSurfacePlasma).and(brain.hasTarget).and(brain.targetDistance.lt(6)) },
          { to: "drawRifle", when: brain.hasTarget.and(carries(equipmentSurfaceRifle)).and(wields(equipmentSurfaceRifle).not()).and(brain.targetDistance.gt(12)) },
          { to: "snipe", when: brain.hasTarget.and(brain.targetDistance.gt(12)) },
          { to: "shoot", when: brain.hasTarget },
          { to: "bolt", when: brain.hasTarget },
          { to: "unarmed", when: brain.hasTarget },
        ],
        kite: [
          { to: "idle", when: carries(equipmentSurfacePlasma).not() },
          { to: "bolt", when: brain.timeInActivityMs.gt(1500) },
          // A rifle-wielding plasma carrier cannot fire bolt: keep an escape.
          { to: "idle", when: brain.timeInActivityMs.gt(1500) },
        ],
        drawRifle: [{ to: "snipe", when: wields(equipmentSurfaceRifle) }],
        shoot: [{ to: "idle", when: brain.timeInActivityMs.ge(1200) }],
        snipe: [{ to: "idle", when: brain.timeInActivityMs.ge(900) }],
        bolt: [{ to: "idle", when: brain.timeInActivityMs.ge(500) }],
        unarmed: [
          { to: "jab", when: brain.targetDistance.le(2) },
          { to: "idle", when: brain.timeInActivityMs.ge(1000) },
        ],
        jab: [{ to: "idle", when: brain.timeInActivityMs.ge(700) }],
      },
    },
  },
});

// The same grunt with quicker hands: `switch` speeds the draw clip and its `swap`
// mark together, so the rifle is in hand in half the time.
export const equipmentSurfaceQuickdraw = defineEntity({
  ...equipmentSurfaceGrunt,
  canonicalName: "equipment_surface_quickdraw",
  components: { ...equipmentSurfaceGrunt.components, weaponSpeed: { switch: 2 } },
});

// Every NPC that spawns with the plasma kit.
export const equipmentSurfaceReactions = [
  defineReaction("equipment.disarm", npcs({ tag: "plasma_squad" }).equip(disarmedKit)),
  defineReaction("equipment.rearm", npcs({ tag: "plasma_squad" }).equip(plasmaKit)),
  // `wield` skips an NPC that does not carry the weapon, so equip the kit first:
  // the switch then draws the rifle for a disarmed squad too. An armed one keeps
  // the gun in hand through the equip.
  defineReaction("equipment.sling", [
    npcs({ tag: "plasma_squad" }).equip(plasmaKit),
    npcs({ tag: "plasma_squad" }).wield(equipmentSurfaceRifle),
  ]),
];
export const equipmentSurfaceEntities = [
  equipmentSurfaceRifle, equipmentSurfacePlasma, equipmentSurfaceGrunt, equipmentSurfaceQuickdraw,
];
