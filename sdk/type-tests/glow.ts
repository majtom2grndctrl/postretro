import { defineEntity, glow } from "postretro";
import type {
  AnimationStateDescriptor,
  Glow,
  MeshDescriptor,
  ProjectileLight,
  ProjectileVisual,
  WeaponDescriptor,
  WeaponGlow,
} from "postretro";

// Every plain form, with and without its optional fields.
const steady: Glow = glow.steady({ strength: 0 });
const tinted: Glow = glow.steady({ strength: 1.5, color: [1, 0.4, 0.1] });
const pulse: Glow = glow.pulse({ min: 0.2, max: 1, periodMs: 1200 });
const flicker: Glow = glow.flicker({ min: 0.3, max: 1, rate: 0.5, color: [1, 1, 1] });
const curve: Glow = glow.curve({ periodMs: 800, strength: [0, 2, 0], playCount: 1 });

// A plain glow is legal everywhere; one that follows weapon state, on a weapon.
const byHeat: WeaponGlow = glow.byHeat({ cold: { strength: 0.1 }, hot: { strength: 2 }, overheated: flicker });
const byVisualHeat: WeaponGlow = glow.byHeat({
  cold: { strength: 0.1 },
  hot: { strength: 1, color: [1, 0.5, 0.2] },
  visualHeat: { heatPerShot: 10, hotAt: 100, coolPerSecond: 50, coolDelayMs: 250 },
});
const noDelay: WeaponGlow = glow.byHeat({
  cold: { strength: 0 },
  hot: { strength: 1 },
  visualHeat: { heatPerShot: 10, hotAt: 100, coolPerSecond: 50 },
});
const eased: WeaponGlow[] = (["linear", "easeIn", "easeOut", "easeInOut"] as const).map((easing) =>
  glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 }, visualHeat: { heatPerShot: 1, hotAt: 8, coolPerSecond: 1, easing } }));
const byCharge: WeaponGlow = glow.byCharge({ idle: { strength: 0.5 }, full: { strength: 3, color: [0, 1, 1] } });
const byCell: WeaponGlow = glow.byCell({ empty: { strength: 0 }, full: { strength: 1 } });
// A charge builds on a level, or on any weapon glow but another charge.
const full = { strength: 3 };
const charges: WeaponGlow[] = [
  glow.byCharge({ idle: { strength: 0.5, color: [1, 0, 0] }, full }),
  ...[steady, pulse, flicker, curve].map((idle) => glow.byCharge({ idle, full })),
  glow.byCharge({ idle: glow.byHeat({ cold: full, hot: full, overheated: flicker }), full }),
  glow.byCharge({ idle: glow.byHeat({ cold: full, hot: full, visualHeat: { heatPerShot: 10, hotAt: 100, coolPerSecond: 50 } }), full }),
  glow.byCharge({ idle: glow.byCell({ empty: full, full }), full }),
];
const mesh: Pick<MeshDescriptor, "glow"> = { glow: pulse };
const state: AnimationStateDescriptor = { clip: "attack", glow: curve };
const weapons: Pick<WeaponDescriptor, "glow">[] = [{ glow: tinted }, { glow: byHeat }, { glow: byVisualHeat }, { glow: noDelay }, { glow: byCharge }, { glow: byCell }];
const visual: ProjectileVisual = {
  body: { kind: "model", model: "models/rocket.gltf", glow: steady },
  light: { color: [1, 0.5, 0.2], intensity: 2, falloffRange: 6, followGlow: true },
};
const entity = defineEntity({
  canonicalName: "drone",
  components: { mesh: { model: "models/drone.gltf", glow: pulse } },
});

// @ts-expect-error `byHeat` follows a weapon, so a mesh cannot hold it.
const heatOnMesh: Pick<MeshDescriptor, "glow"> = { glow: glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 } }) };
// @ts-expect-error Nor can an animation state hold a weapon-state glow.
const chargeOnState: AnimationStateDescriptor = { clip: "attack", glow: byCharge };
// @ts-expect-error Nor can a projectile body.
const cellOnBody: ProjectileVisual = { body: { kind: "model", model: "rocket.gltf", glow: byCell } };
// @ts-expect-error A sprite body has no glowing material.
const glowOnSprite: ProjectileVisual = { body: { kind: "sprite", sprite: "bolt.png", glow: steady } };
// @ts-expect-error `overheated` is a plain glow.
glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 }, overheated: byCell });
// @ts-expect-error Visual heat never overheats, so `overheated` cannot sit beside it.
glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 }, overheated: steady, visualHeat: { heatPerShot: 1, hotAt: 8, coolPerSecond: 1 } });
// @ts-expect-error Visual heat needs its cooling rate.
glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 }, visualHeat: { heatPerShot: 1, hotAt: 8 } });
// @ts-expect-error Visual heat spells its ceiling `hotAt`; `overheatAt` is the resource's.
glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 }, visualHeat: { heatPerShot: 1, hotAt: 8, coolPerSecond: 1, overheatAt: 8 } });
// @ts-expect-error Visual heat takes one of the engine's named curves.
glow.byHeat({ cold: { strength: 0 }, hot: { strength: 1 }, visualHeat: { heatPerShot: 1, hotAt: 8, coolPerSecond: 1, easing: "cubic" } });
// @ts-expect-error A mesh follows no weapon, so it holds no visual heat either.
const visualHeatOnMesh: Pick<MeshDescriptor, "glow"> = { glow: byVisualHeat };
// @ts-expect-error A state-driven level is only a strength and a colour.
glow.byCell({ empty: { strength: 0, rate: 1 }, full: { strength: 1 } });
// @ts-expect-error `idle` cannot follow the charge a second time.
glow.byCharge({ idle: glow.byCharge({ idle: full, full }), full });
// @ts-expect-error `full` is one level, whatever `idle` is.
glow.byCharge({ idle: full, full: steady });
// @ts-expect-error A pulse needs its period.
glow.pulse({ min: 0, max: 1 });
// @ts-expect-error A flicker takes a rate, not a period.
glow.flicker({ min: 0, max: 1, periodMs: 100 });
// @ts-expect-error A curve's strength is a list.
glow.curve({ periodMs: 100, strength: 1 });
// @ts-expect-error Colour has three channels.
glow.steady({ strength: 1, color: [1, 1] });
// @ts-expect-error A pulse is built with `glow.pulse`, which samples it.
const unsampled: Glow = { kind: "pulse", min: 0, max: 1, periodMs: 100 };
// @ts-expect-error `followGlow` replaced `flicker`.
const oldFlicker: ProjectileLight = { color: [1, 1, 1], intensity: 1, falloffRange: 1, flicker: true };
void [mesh, state, weapons, eased, charges, visual, entity, heatOnMesh, visualHeatOnMesh, chargeOnState, cellOnBody, glowOnSprite, unsampled, oldFlicker];
