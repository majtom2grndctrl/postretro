// The dev mod's statuses: damage over time, or with `damage: 0` a marker
// other rules read. Each is named by its binding; register each in
// `defineMod({ statuses })`. Presentation reuses dev assets: the plasma-bolt
// sprite tinted orange for embers, fixture sounds for the ticks.
// Luau twin of the first four: statuses-demo.luau.
// See: docs/scripting-reference.md (Statuses)

import { defineParticles, defineStatus } from "postretro";
import { acid, fireDamage } from "./damage-types";

export const burningEmbers = defineParticles("burning_embers", [{
  blend: "additive", sprite: "plasma_bolt",
  rate: 24, lifetimeMs: 600,
  spreadDegrees: 23, speed: 1.5, gravityScale: -0.5, drag: 0.5,
  size: 0.35, sizeOverLifetime: [1, 0.3],
  color: [1, 0.45, 0.1], opacityOverLifetime: [1, 0],
}]);

// Stacks to three per applier; each stack burns 4 fire every half second for
// three seconds from its last application.
export const burning = defineStatus({
  damage: 4,
  type: fireDamage,
  tickMs: 500,
  durationMs: 3000,
  stacking: "stack",
  maxStacks: 3,
  presentation: {
    particles: burningEmbers,
    tickSound: "fixtures/pellet_hit",
  },
});

// What lava applies (scripts/status-hazards.ts) every tick a body is in it:
// one tick lands a quarter second after leaving, then it is gone.
export const scalding = defineStatus({
  damage: 10,
  type: fireDamage,
  tickMs: 250,
  durationMs: 250,
  presentation: { tickSound: "fixtures/bite" },
});

// Until cleared: the `cure` reaction, or a respawn.
export const corroding = defineStatus({ damage: 2, type: acid, tickMs: 1000 });

// A marker: never deals damage. `ignite` will not light a wet target.
export const wet = defineStatus({ damage: 0, tickMs: 500, durationMs: 5000 });

// The champion's knockdown marker (scripts/cannon-champion.ts). It must outlast
// the 0.8 s fall clip: the rest is the time it sits open to free hits.
export const broken = defineStatus({ damage: 0, tickMs: 100, durationMs: 2000 });

// The champion's reveal marker: with no duration, it holds the pose until a
// level script clears it (scripts/closet-reveal.ts).
export const posed = defineStatus({ damage: 0, tickMs: 100 });
