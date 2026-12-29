// The melee brief's scripting example. Tests fill in the movement and health it elides,
// and the leap adds the `recover` a release that moves must have.
import { attackMode, brain, configureCommand, defineAttack, defineAttackMode, defineEntity, defineMod, defineStance, defineStore, defineStrike, fists, read } from "postretro";

const slash = defineStrike({
  arc: 100, swingMs: 400,
  window: { startMs: 120, endMs: 200 },
  chain: { startMs: 260, endMs: 650 },
});
const overhead = defineStrike({
  arc: 50, reach: 2.6, damage: 55, swingMs: 600,
  window: { startMs: 250, endMs: 330 },
  knockback: { speed: 9, direction: { forward: 1, up: 0.6 } },
});
const rising = defineStrike({ arc: 60, swingMs: 350, window: { startMs: 90, endMs: 170 } });

export const highStance = defineAttackMode({ label: "High" });
export const lowStance = defineAttackMode({
  label: "Low",
  primary: { trigger: "press", recoveryMs: 500, steps: [rising] },
});

export const blade = defineEntity({
  canonicalName: "blade",
  components: {
    weapon: {
      resolution: "melee", damage: 30, range: 2.2,
      knockback: { speed: 3 },
      primary: { trigger: "press", recoveryMs: 700, steps: [slash, slash, overhead] },
      secondary: attackMode.cycle(),
      modes: [highStance, lowStance],
      viewmodel: "models/blade/view.gltf",
      clips: {
        view: { idle: { clip: "high_idle" } },
        body: { idle: { state: "blade_high" } },
      },
    },
  },
});

export const skills = defineStore({
  fury: { type: "number", default: 0, range: [0, 1], perOwner: true, network: "ownerPrivate" },
});

export const player = defineEntity({
  canonicalName: "player",
  components: {
    movement: MOVEMENT,
    health: HEALTH,
    inventory: { loadout: [blade], quickMelee: fists },
    weaponSpeed: { attack: read(skills.fury).plus(1) },
  },
});

const jab = defineStrike({ arc: 90, reach: 2, damage: 8 });
const slam = defineStrike({ arc: 140, reach: 3, damage: 14 });

const cock = defineStance({ animation: "punch_windup", holdMs: [400, 800] });
const crouch = defineStance({ animation: "leap_windup", holdMs: 666 });

const jabAttack = defineAttack({
  strike: jab, cooldownMs: 800,
  beginningStance: cock, release: { animation: "punch_strike" },
});
const leap = defineAttack({
  strike: slam, cooldownMs: 6000, queueRange: 50, standoffDistance: 1.5,
  beginningStance: crouch, release: { animation: "leap_strike", motion: "leap", speed: 14 },
  recover: { animation: "idle", ms: 600 },
});

export const brute = defineEntity({
  canonicalName: "brute",
  components: {
    health: HEALTH,
    behavior: {
      initial: "chase",
      moveSpeed: 3,
      activities: { chase: { animation: "walk", motion: "chaseTarget" } },
      transitions: {
        chase: [
          { to: cock, when: brain.targetDistance.le(2) },
          { to: crouch, when: brain.targetDistance.le(50) },
        ],
        cock: [{ to: jabAttack }, { to: "chase", when: brain.targetDistance.gt(2) }],
        crouch: [{ to: leap }, { to: "chase", when: brain.targetDistance.le(2) }],
      },
    },
  },
});

export default defineMod({
  name: "Melee", id: "melee", version: "1", stores: [skills], entities: [blade, player, brute],
  input: {
    commands: [
      configureCommand("quick_melee", {
        label: "Melee", category: "COMBAT",
        keyboardMouse: [{ input: "KeyV", activator: "press" }],
        gamepad: [{ input: "right_shoulder", activator: "press" }],
      }),
      configureCommand("cycle_attack_mode_next", { gamepad: [] }),
    ],
  },
});
