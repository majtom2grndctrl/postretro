// Particle effect and surface declarations: `defineParticles`, `defineSurface`
// and the engine's own effects, `defaultParticles`; and a reaction's throw,
// `spawnParticles`. A handle carries its whole declaration; whatever throws an
// effect refers to it by the handle's name.
// See: context/lib/entity_model.md §8 · context/lib/scripting.md §2

type ParticleLayer = import("postretro").ParticleLayer;
type ParticlesHandle = import("postretro").ParticlesHandle;
type SurfaceDeclaration = import("postretro").SurfaceDeclaration;
type SurfaceHandle = import("postretro").SurfaceHandle;
type DefaultParticles = import("postretro").DefaultParticles;
type SpawnParticlesOptions = import("postretro").SpawnParticlesOptions;
type SpawnParticlesBody<O extends SpawnParticlesOptions> = import("postretro").SpawnParticlesBody<O>;

const PARTICLES_DIAGNOSTIC = "defineParticles takes a name and an array of layers, as defineParticles(\"name\", [{ ... }])";
const SURFACE_DIAGNOSTIC = "defineSurface takes a name and a declaration, as defineSurface(\"name\", { textures: [...], impact: { ... } })";
const SPAWN_DIAGNOSTIC = "spawnParticles takes an effect and options, as spawnParticles(effect, { at: on.emitter })";

/** A frozen copy of plain data, so no later write reaches a declared effect or an engine default. */
function frozenCopy<T>(value: T): T {
  if (Array.isArray(value)) return Object.freeze(value.map(frozenCopy)) as unknown as T;
  if (value === null || typeof value !== "object") return value;
  const fields = Object.entries(value).map(([key, field]) => [key, frozenCopy(field)]);
  return Object.freeze(Object.fromEntries(fields)) as T;
}

/** Declare a particle effect: 1 to 64 layers thrown together. List the handle in `defineMod({ particles: [...] })`; name it in an `impact` block. A malformed layer drops the whole effect with a warning naming its key path. Copy an effect's `layers` to build another. */
export function defineParticles(name: string, layers: readonly ParticleLayer[]): ParticlesHandle {
  if (typeof name !== "string" || !Array.isArray(layers)) throw new TypeError(PARTICLES_DIAGNOSTIC);
  return Object.freeze({ kind: "particles", name, layers: frozenCopy(layers) });
}

/** Declare a surface: the textures it covers and how it answers a hit. List the handle in `defineMod({ surfaces: [...] })`. A texture belongs to the surface whose entry is the longest start of its name; a mod's beats the engine's at equal length. */
export function defineSurface(name: string, declaration: SurfaceDeclaration): SurfaceHandle {
  if (typeof name !== "string" || declaration === null || typeof declaration !== "object") {
    throw new TypeError(SURFACE_DIAGNOSTIC);
  }
  return Object.freeze({ ...declaration, kind: "surface", name });
}

/** Throw `effect` once where the reaction's event happened: `at: on.emitter`, which is required. A shot's `impact` event throws at each contact. A system reaction: a body on its own, or a step in a sequence or array body. Without `audience` it reaches whoever `playSound` would. A source that publishes no emitter skips it with a warning. */
export function spawnParticles<O extends SpawnParticlesOptions>(effect: ParticlesHandle, options: O): SpawnParticlesBody<O> {
  if (options != null && (typeof options !== "object" || Array.isArray(options))) throw new TypeError(SPAWN_DIAGNOSTIC);
  const args: Record<string, unknown> = { effect };
  // A token carries its wire spelling. The engine refuses anything else, and a
  // missing `at`, with a warning naming the reaction.
  if (options?.at != null) {
    const wire = (options.at as unknown as { __wire?: unknown }).__wire;
    args.at = wire === "@emitter" ? wire : "@invalid";
  }
  if (options?.audience !== undefined) {
    const audience = options.audience as unknown;
    const wire = typeof audience === "object" && audience !== null ? (audience as { __wire?: unknown }).__wire : audience;
    args.audience = wire === "@activators" || wire === "@trigger" || wire === "@player" || wire === "everyone" ? wire : "@invalid";
  }
  return { primitive: "spawnParticles", args };
}

/** The engine's own effects, which every mod has and none lists. Refer to one, or copy its `layers` into an effect of your own; the art is grey and takes its hue from `color`. */
export const defaultParticles: DefaultParticles = (() => {
  // The engine registers these same layers from
  // crates/foundation/src/data_descriptors/types/particles/defaults.rs; a test
  // holds the two equal. They stay inside a function because the prelude's top
  // level shares one scope with every script, where a mod may declare `sparks`.
  const sparks: ParticleLayer = {
    blend: "additive", sprite: "impact/spark",
    burst: [8, 14], lifetimeMs: [140, 320],
    direction: "reflect", spreadDegrees: 55, speed: [5, 11], gravityScale: 1,
    stretchMs: 30,
    colorOverLifetime: [[1, 0.9, 0.5], [1, 0.3, 0.05]], emissive: 3,
  };

  const puff: ParticleLayer = {
    blend: "additive", sprite: "impact/dust",
    burst: [3, 5], lifetimeMs: [500, 900],
    spreadDegrees: 50, speed: [0.3, 1.2], gravityScale: -0.05, drag: 2,
    size: [0.25, 0.4], sizeOverLifetime: [0.5, 1, 1.4], rotationDegrees: [0, 360],
    color: [[0.6, 0.57, 0.52], [0.8, 0.77, 0.72]], opacityOverLifetime: [0.7, 0.4, 0],
  };

  const chips: ParticleLayer = {
    blend: "cutout", sprite: "impact/chip",
    burst: [4, 7], lifetimeMs: [900, 1600],
    direction: "reflect", spreadDegrees: 45, speed: [2, 5], gravityScale: 1, drag: 0.2,
    collide: { bounce: 0.3 },
    rotationDegrees: [0, 360], spinDegreesPerSecond: [-540, 540], frames: "random",
    color: [[0.45, 0.43, 0.4], [0.75, 0.73, 0.7]],
  };

  const drops: ParticleLayer = {
    blend: "cutout", sprite: "impact/blood",
    burst: [6, 10], lifetimeMs: [900, 1500],
    spreadDegrees: 45, speed: [1.5, 4], gravityScale: 1, drag: 0.3,
    collide: "stick",
    rotationDegrees: [0, 360], frames: "random",
    color: [[0.32, 0.01, 0.01], [0.6, 0.04, 0.03]],
  };

  const spray: ParticleLayer = {
    blend: "cutout", sprite: "impact/blood",
    burst: [5, 9], lifetimeMs: [250, 450],
    direction: "shot", spreadDegrees: 25, speed: [3, 7], gravityScale: 1, drag: 1,
    size: [0.04, 0.08], stretchMs: 25, frames: "random",
    color: [[0.32, 0.01, 0.01], [0.6, 0.04, 0.03]],
  };

  return Object.freeze({
    sparks: defineParticles("@postretro.sparks", [sparks]),
    dust: defineParticles("@postretro.dust", [puff]),
    chips: defineParticles("@postretro.chips", [chips, puff]),
    blood: defineParticles("@postretro.blood", [drops, spray]),
  });
})();
