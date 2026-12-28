// Particle effects, surfaces and the `impact` blocks that throw them.
// See: context/lib/entity_model.md §8
import {
  activation,
  defaultParticles,
  defineDamageType,
  defineEntity,
  defineImpactEvent,
  defineMod,
  defineParticles,
  defineReaction,
  defineStatus,
  defineSurface,
  fire,
  spawnParticles,
  type EmitterParams,
  type EntityTypeDescriptor,
  type ParticleLayer,
  type ParticlesHandle,
  type ProjectileVisual,
  type WeaponImpact,
} from "postretro";

const robotHit = defineParticles("robotHit", [
  {
    blend: "cutout", sprite: "bolt_scrap",
    burst: [4, 7], lifetimeMs: [900, 1600],
    speed: [3, 7], direction: "reflect", spreadDegrees: 35,
    gravityScale: 1, drag: 0.2,
    collide: { bounce: 0.4 },
    rotationDegrees: [0, 360], spinDegreesPerSecond: [-540, 540], frames: "random",
  },
  {
    blend: "additive", sprite: "spark",
    burst: 12, lifetimeMs: [120, 260],
    speed: [6, 12], spreadDegrees: 60, gravityScale: 1,
    stretchMs: 30,
    colorOverLifetime: [[1, 0.9, 0.5], [1, 0.3, 0.05]], emissive: 3,
  },
]);
const ventSmoke = defineParticles("ventSmoke", [
  {
    blend: "additive", sprite: "smoke_puff",
    rate: 6, lifetimeMs: 3000, delayMs: [0, 200], durationMs: 500,
    spawnArea: { box: [1.2, 0, 0.4] }, direction: [0, 1, 0.5],
    size: 1, sizeOverLifetime: [0.3, 1.5], opacityOverLifetime: [0, 0.8, 0.6, 0],
    frames: { fps: 12 }, inheritVelocity: 0.5, scatterBias: 70, pixelLook: false,
  },
  {
    blend: "additive", sprite: "fire_puff", burst: 14, rate: 40, lifetimeMs: [180, 320],
    spawnArea: { radius: 0.6 }, collide: "stick",
    color: [[0.5, 0.5, 0.5], [0.9, 0.85, 0.8]],
    emissive: 4, emissiveOverLifetime: [1, 0.4, 0],
  },
]);

// Anyone's layers can be copied and changed.
const alienBlood = defineParticles("alienBlood",
  defaultParticles.blood.layers.map((layer) => ({ ...layer, color: [0.3, 1, 0.2] as const })));

const plasma = defineDamageType("plasma", { health: 1.5 });
const metal = defineSurface("metal", {
  textures: ["metal", "Metal-Panel"],
  impact: {
    particles: defaultParticles.sparks,
    byDamageType: { plasma: { particles: robotHit }, acid: { particles: false } },
  },
});
const glass = defineSurface("glass", { textures: ["glass"], impact: { particles: false } });

const robot = defineEntity({
  canonicalName: "robot",
  components: { health: { max: 60, impact: { particles: robotHit } } },
});
const rifle = defineEntity({
  canonicalName: "plasma_rifle",
  components: {
    weapon: {
      resolution: "hitscan", damage: 36, damageType: plasma, range: 128,
      primary: { trigger: "press", recoveryMs: 750, steps: [activation.shot()] },
      impact: { particles: { add: ventSmoke } },
    },
  },
});

// The other three that throw one: an entity, a status and a projectile.
const vent = defineEntity({
  canonicalName: "vent",
  components: { emitter: { particles: ventSmoke, rateScale: 0.5 } },
});
const smoldering = defineStatus("smoldering", {
  damage: 1, tickMs: 500, durationMs: 2000, presentation: { particles: ventSmoke },
});
const rocket: ProjectileVisual = {
  body: { kind: "sprite", sprite: "rocket", size: 0.3 },
  trail: ventSmoke,
};

const manifest = defineMod({
  id: "example", name: "Example", version: "1.0.0",
  entities: [robot, rifle, vent],
  statuses: [smoldering],
  damageTypes: [plasma],
  particles: [robotHit, ventSmoke, alienBlood],
  surfaces: [metal, glass],
  impact: {
    surface: { particles: defaultParticles.dust },
    body: { particles: defaultParticles.blood },
  },
  render: { particles: { pixelsPerMeter: 32 } },
});

// A policy throws at the hit, a reaction where its event happened.
const wreck = defineImpactEvent("wreck", { tag: "robot" }, ({ target }) =>
  [target.spawnParticles(robotHit), target.despawn()]);
const pounce = defineReaction("ai.pounce", (on: EmitterParams) =>
  spawnParticles(defaultParticles.dust, { at: on.emitter, audience: "everyone" }));

const replaced: WeaponImpact = { particles: { replace: robotHit } };
const base = { blend: "cutout", sprite: "chip", burst: 1, lifetimeMs: 100 } as const;

// @ts-expect-error a layer throws nothing without `burst` or `rate`
const still: ParticleLayer = { blend: "cutout", sprite: "chip", lifetimeMs: 100 };
// @ts-expect-error `lifetimeMs` is required
const ageless: ParticleLayer = { blend: "cutout", sprite: "chip", burst: 1 };
// @ts-expect-error `spreadDegrees` takes one value, never a pair
const spread: ParticleLayer = { ...base, spreadDegrees: [0, 45] };
// @ts-expect-error `rate` takes one value, never a pair
const rates: ParticleLayer = { ...base, rate: [1, 2] };
// @ts-expect-error `down` is no direction word
const down: ParticleLayer = { ...base, direction: "down" };
// @ts-expect-error a spawn area is a sphere or a box
const area: ParticleLayer = { ...base, spawnArea: { radius: 1, box: [1, 1, 1] } };
// @ts-expect-error a misspelled field is an excess property
const misspelled: ParticleLayer = { ...base, gravity: 1 };
// @ts-expect-error a declared effect is read-only
defaultParticles.sparks.layers[0].emissive = 9;
// @ts-expect-error an effect is thrown by handle, never by name
const named = defineSurface("tin", { textures: ["tin"], impact: { particles: "robotHit" } });
// @ts-expect-error a surface says how it answers a hit
const silent = defineSurface("tin", { textures: ["tin"] });
// @ts-expect-error a weapon adds or replaces, never both
const both: WeaponImpact = { particles: { add: robotHit, replace: robotHit } };
// @ts-expect-error a reaction throws somewhere
spawnParticles(robotHit, { audience: "everyone" });
// @ts-expect-error `fire()` has no emitter to throw at
fire(pounce);
// @ts-expect-error a policy throws by handle, never by name
defineImpactEvent("typo", {}, ({ target }) => [target.spawnParticles("robotHit")]);
// @ts-expect-error a surface is not an effect
const effect: ParticlesHandle = metal;
// @ts-expect-error an emitter's look is its effect's
const styled: EntityTypeDescriptor = { canonicalName: "styled", components: { emitter: { particles: ventSmoke, lifetime: 2 } } };
// @ts-expect-error a trail is an effect, not a look of its own
const trail: ProjectileVisual["trail"] = { sprite: "smoke_puff", rate: 30 };

void [rocket, styled, trail, manifest, wreck, replaced, still, ageless, spread, rates, down, area, misspelled, named, silent, both, effect];
