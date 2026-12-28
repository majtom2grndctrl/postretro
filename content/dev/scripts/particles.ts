// The smoke the dev maps' `billboard_emitter` entities name in their
// `particles` key. An effect that one descriptor throws sits beside it instead.
// See: docs/scripting-reference.md (Particle effects)

import { defineParticles } from "postretro";

// A thin plume that fades in as it leaves and swells to five times its width.
const plume = {
  blend: "additive",
  sprite: "smoke_puff",
  size: 0.3,
  sizeOverLifetime: [1, 5],
  opacityOverLifetime: [0, 0.8, 0.6, 0],
} as const;

export const mapParticles = [
  // Lazy steam that spreads as wide as it climbs: maps/campaign-test.map.
  defineParticles("vent_smoke", [{
    ...plume, rate: 1, lifetimeMs: 7000,
    spreadDegrees: 58, speed: 2, gravityScale: 0.005, drag: 0.6, spinDegreesPerSecond: 57,
  }]),
  // maps/coop-presentation-test.map
  defineParticles("coop_smoke", [{
    ...plume, rate: 18, lifetimeMs: 4000,
    spreadDegrees: 17, speed: 0.8, gravityScale: -0.1, drag: 0.5, spinDegreesPerSecond: 29,
  }]),
  // maps/scripted-capture.map
  defineParticles("smoke_column", [{
    ...plume, rate: 24, lifetimeMs: 2000,
    spreadDegrees: 17, speed: 0.8, gravityScale: -0.2, drag: 0.8,
  }]),
  // maps/spawner-test.map shows the two smoke collections side by side.
  defineParticles("smoke_wisp", [{
    ...plume, rate: 2, lifetimeMs: 2000,
    spreadDegrees: 11.5, speed: 0.8, drag: 0.8,
  }]),
  defineParticles("smoke_wisp_isotropic", [{
    ...plume, sprite: "smoke_puff_isotropic", rate: 2, lifetimeMs: 2000,
    spreadDegrees: 11.5, speed: 0.8, drag: 0.8,
  }]),
  // The stress maps' two (tools/stress_environment.py): 250 particles alive for
  // each emitter, one kind climbing out of a pool, the other sinking into one.
  defineParticles("stress_smoke_rising", [{
    ...plume, rate: 50, lifetimeMs: 5000,
    spreadDegrees: 34, speed: 0.8, gravityScale: -0.15, drag: 0.8,
  }]),
  defineParticles("stress_smoke_sinking", [{
    ...plume, rate: 50, lifetimeMs: 5000,
    gravityScale: 0.15, drag: 0.8,
  }]),
];
