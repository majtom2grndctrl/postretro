// DEMO CONTENT — `shadow_hunter` descriptor.
//
// A fast melee skirmisher, the brute's opposite: the low-poly Decraniated body
// on the Mixamo Mutant creature-pack clips (`mixamo_mutant`). It snarls when it
// spots a target, sprints in, claws quickly and often, and dies fast. A first
// pass for tuning: every number below is meant to be played with.
//
// The body is re-rested onto the library's T-pose and carries no hit zones, so
// hits land on the authored hitbox (see the model's license.txt).
//
// Map-placeable via `"classname" "shadow_hunter"`.

import { attackTurnHeld, brain, candidate, defineAttack, defineEntity, defineStrike } from "postretro";
import { melee } from "./attack-tokens";

const DETECTION_RANGE = 30;
// The snarl before the sprint: the start of the roar, cut short.
const ALERT_MS = 500;
const CLAW_RANGE = 1.8;
// How near it comes before it asks for a turn, and waits when there is none.
const PROWL_RANGE = 4;
// Past this it runs the target down again.
const BREAK_RANGE = 5;
// A turn that is free arrives within a tick or two.
const TURN_WAIT_MS = 100;
// Where it stands to claw: inside its reach, so it never rests just out of it.
const CLOSE_STANDOFF = 1.4;
// A claw plays the punch, planted for this long before it can claw or chase
// again. This sets the pace: a claw about every 600 ms.
const CLAW_MS = 580;

// One `melee` draw. The token's limit, in scripts/attack-tokens.ts or a map's
// attack pool, says how many claw one target at once.
const clawStrike = defineStrike({ arc: 90, reach: CLAW_RANGE, damage: 2 });
const claw = defineAttack({
  draws: [melee],
  strike: clawStrike,
  standoffDistance: CLOSE_STANDOFF,
  // It runs from the claw's first hit, so it must end before the next claw's.
  cooldownMs: 500,
});
const LEASH_RANGE = 80;
const RETURN_ARRIVAL_EPSILON = 1;
const strayed = brain.distanceFromAnchor.gt(LEASH_RANGE);
// Out of range, or up on a ledge it has no way to. Distance is over the ground alone, so
// without the second a hunter underneath would keep a turn that another could use.
const lostTarget = brain.targetDistance.gt(BREAK_RANGE).or(brain.targetReachable.not());

export const SHADOW_HUNTER_CLASSNAME = "shadow_hunter";

export const shadowHunterEntity = defineEntity({
  canonicalName: SHADOW_HUNTER_CLASSNAME,
  components: {
    health: {
      // Fragile: it survives on speed, not armor.
      max: 45,
      // About 1.95 m tall and narrow.
      hitbox: {
        halfExtents: [0.35, 0.97, 0.35],
        offset: [0, 0.97, 0],
      },
    },
    tolerance: 4,
    mesh: {
      model: "models/decraniated_low_poly_retro_pixel/model.gltf",
      animations: {
        idle: { clip: "idle_c", loop: true },
        // Its legs are about 1.2x the Mutant's, so the run's planted foot
        // covers about 2.6 m/s; at `moveSpeed` 5 the clip plays near 1.9x,
        // which is the hunter's scramble.
        run: { clip: "run", loop: true, crossfadeMs: 120, travelSpeed: 2.6 },
        snarl: { clip: "roar_b", loop: false, crossfadeMs: 100, interrupt: "snap" },
        attack_claw: {
          clip: "punch",
          loop: false,
          crossfadeMs: 60,
          interrupt: "snap",
        },
        flinch: {
          clip: "hit_reaction",
          loop: false,
          crossfadeMs: 60,
          interrupt: "snap",
        },
        death: {
          clip: "death_b",
          loop: false,
          crossfadeMs: 100,
          interrupt: "snap",
        },
      },
      defaultState: "idle",
      locomotion: { speedScale: true },
    },
    // It hunches: about how far its face runs ahead of its centre. Kept clear so
    // a player pressing into it never puts the camera in its face.
    movement: { spacingRadius: 0.65 },
    behavior: {
      initial: "idle",
      moveSpeed: 5,
      engagementRadius: CLOSE_STANDOFF,
      // The engine leaves a dead target to the graph: this and the
      // `targetDied` row turn it from a corpse to the next living target.
      candidateFilter: candidate.died.not(),
      activities: {
        idle: { animation: "idle", motion: "hold" },
        alert: { animation: "snarl", motion: "hold" },
        chase: { animation: "run", motion: "chaseTarget" },
        // The last few metres, and the beat between two claws. The mark asks for
        // the claw's turn, and keeps it from claw to claw.
        pounce: { animation: "run", motion: "chaseTarget", attackTurn: claw },
        // No turn yet: it stays back, still in line for the next one.
        prowl: { animation: "idle", motion: "hold", facing: "target", attackTurn: claw },
        // The arm crosses the body from about 215 to 340 ms and strikes three
        // times on the way, each over the whole arc ahead: 6 in all to whoever
        // stands through it.
        claw: {
          animation: "attack_claw",
          motion: "hold",
          action: { attack: claw, at: ["hit_right", "hit_front", "hit_left"] },
        },
        retreat: { animation: "run", motion: "moveToAnchor" },
      },
      transitions: {
        "*": [
          { to: "idle", when: brain.hasTarget.not() },
          { to: "idle", when: brain.targetDied },
        ],
        idle: [
          {
            to: "alert",
            when: brain.acquisitionDue.and(
              brain.targetDistance.le(DETECTION_RANGE),
            ),
          },
        ],
        alert: [{ to: "chase", when: brain.timeInActivityMs.ge(ALERT_MS) }],
        chase: [
          { to: "retreat", when: strayed },
          { to: "pounce", when: brain.targetDistance.le(PROWL_RANGE).and(brain.targetReachable) },
        ],
        pounce: [
          { to: "retreat", when: strayed },
          { to: "chase", when: lostTarget },
          {
            to: "claw",
            when: attackTurnHeld(claw).and(brain.targetDistance.le(CLAW_RANGE)),
          },
          {
            to: "prowl",
            when: brain.timeInActivityMs.ge(TURN_WAIT_MS).and(attackTurnHeld(claw).not()),
          },
        ],
        prowl: [
          { to: "retreat", when: strayed },
          { to: "chase", when: lostTarget },
          { to: "pounce", when: attackTurnHeld(claw) },
        ],
        claw: [{ to: "pounce", when: brain.timeInActivityMs.ge(CLAW_MS) }],
        retreat: [
          { to: "idle", when: brain.distanceFromAnchor.le(RETURN_ARRIVAL_EPSILON) },
        ],
      },
    },
  },
});
