// The dev mod's map-placeable hierarchical behavior-statechart fixture.
//
// This is deliberately hand-authored beside `reference-enemy.luau`: the
// scripting-core twin parser test keeps their descriptors byte-for-byte equal
// after canonical conversion.
// See: context/lib/entity_model.md §7c (Stances and attacks)

import {
  brain,
  candidate,
  defense,
  defineAttack,
  defineEntity,
  defineStance,
  defineStrike,
  runtime,
} from "postretro";
import type { EntityTypeDescriptor } from "postretro";
import { heavy, melee } from "./attack-tokens";
import { corrosive } from "./damage-types";
import { armor } from "./defenses";

/** Classname used by dev maps to place this health + mesh + behavior archetype. */
export const REFERENCE_ENEMY_CLASSNAME = "reference_enemy";

const DETECTION_RANGE = 16;
const ALERT_MS = 4000;
const SEARCH_AFTER_MS = 800;
const ARRIVE = 1;
const HALF_PI = Math.PI / 2;
const STARTLE_MS = 200;
const JAB_RANGE = 2;
const LUNGE_RANGE = 3;
const SLAM_RANGE = 3.5;
// The charge's reach. It both opens the charge's queue and lands its blow, so
// the brute bellows only with its target this close; a target that backs off
// during the roar is chased down at twice the brute's pace.
const CHARGE_REACH = 2.5;
// Combat slots sit inside jab reach, so the brute fights close enough to jab.
const CLOSE_STANDOFF = 1.5;
// The leap's tell waits in line from this far out; its hit lands at slam range.
const LEAP_QUEUE_RANGE = 50;
// The leap's top pace, a multiple of `moveSpeed`. See the leap below.
const LEAP_MAX_SPEED = 14;
// The combo holds its drawn fist this long before the jabs, long enough to
// read as a wind-up and not a stutter.
const FLURRY_MS = 2000;
// The leap holds its crouch this long.
const CROUCH_MS = 666;
const LEASH_RANGE = 100;
const RETURN_ARRIVAL_EPSILON = 1;
// Patrol and investigation stroll on the walk: 0.4 of `moveSpeed` is 1.2 m/s,
// the walk clip's planted-foot speed.
const STROLL = 0.4;
// `approach` picks its tell from one roll per entry, its rows in order:
// - below 0.4 at slam range, the crouch (slam or lunge);
// - below 0.25 beyond it, out to the leap's queue range, the leaping crouch:
//   a quarter of approaches from afar leap, and the rest close in;
// - 0.85 and up at charge reach, the roar;
// - 0.65 to 0.85 at jab reach, the combo's drawn fist;
// - else, at jab reach, the cocked fist;
// - any other roll at slam range presses in (`press`, below).
const OVERHEAD_SHARE = 0.4;
const LEAP_SHARE = 0.25;
const BELLOW_FROM = 0.85;
const FLURRY_FROM = 0.65;
// `press` closes the last stretch from slam range on a fresh roll, about the
// shares `approach` gives the rolls it sends here: 0.75 and up the roar at
// charge reach, 0.4 to 0.75 the combo's drawn fist at jab reach, else the
// cocked fist there. Held short of jab reach this long (a crowd, a ledge) it
// takes the crouch, whose slam and lunge reach where the jab does not, so no
// roll leaves the brute running in place inside slam range. A target holding
// at 3.5 to 4.5 m, beyond slam range but short of `press`'s way back out,
// keeps the brute chasing in `press` on a roll below the roar's: the leaping
// crouch is rolled only from `approach`, which it returns to beyond 4.5 m.
const PRESS_BELLOW_FROM = 0.75;
const PRESS_FLURRY_FROM = 0.4;
const PRESS_STALL_MS = 3000;
// From the crouch, half the strikes slam and half lunge: one pose, two timings.
const SLAM_SHARE = 0.5;
// A tell waiting in line this long, or a target this far, sends the brute back
// to `approach`, which rolls a fresh tell.
const OVERHEAD_WAIT_MS = 3000;
const COCK_WAIT_MS = 2000;
const BELLOW_WAIT_MS = 2500;
const OVERHEAD_LEAVE_RANGE = SLAM_RANGE + 1;
const COCK_LEAVE_RANGE = JAB_RANGE + 1;
const CROUCH_WAIT_MS = 3000;
const CROUCH_LEAVE_RANGE = LEAP_QUEUE_RANGE;
// The slam lands coiled and catches its breath before the next tell.
const COIL_MS = 500;
const FLINCH_MS = 700;

// Poses, each holding its attack's windup cut from the `mixamo_brute` library:
// the crouch's bottom, the lean back, the fist drawn back, the roar. Stance
// sounds have no assets yet; dev fixtures stand in.
const overhead = defineStance({
  animation: "smash_windup",
  sound: "fixtures/jump",
  holdMs: [500, 1100],
  breakOn: { damage: 30, to: "flinch" },
});
// The slam's and the leap's landing pose; no strike begins here.
const coil = defineStance({ animation: "swipe_windup", sound: "fixtures/land" });
const cock = defineStance({
  animation: "punch_windup",
  sound: "fixtures/bite",
  holdMs: [400, 800],
  breakOn: { damage: 20, to: "flinch" },
});
const bellow = defineStance({
  animation: "roar",
  sound: "fixtures/growl",
  holdMs: [800, 1400],
  breakOn: { damage: 40, to: "flinch" },
});
// The combo's tell: the cocked fist's pose, told apart by its sound.
const flurry = defineStance({
  animation: "punch_windup",
  sound: "fixtures/pellet_hit",
  holdMs: FLURRY_MS,
  breakOn: { damage: 20, to: "flinch" },
});
// The leap's tell: the slam's crouch, taken from afar.
const crouch = defineStance({
  animation: "smash_windup",
  sound: "fixtures/jump",
  holdMs: CROUCH_MS,
  breakOn: { damage: 30, to: "flinch" },
});

// Strikes. Each release plays the rest of its attack from its tell's cut and
// fires at the clip's `hit`, unasked: the slam and the leap 1,200 ms in, the
// lunge 400 ms, the jab and each of the combo's jabs 100 ms. `slam` and
// `leap` draw two `melee` and the `heavy`, so another brute's jab, lunge or
// combo keeps drawing the third `melee` while one slams. Each swings a strike,
// so it hits whoever stands in its arc, the target or not.
const jabStrike = defineStrike({ arc: 90, reach: JAB_RANGE, damage: 8 });
const jab = defineAttack({
  draws: [melee],
  strike: jabStrike,
  cooldownMs: 800,
  beginningStance: cock,
  endingStance: overhead, // the jab drops into the crouch: slam or lunge next
  release: { animation: "punch_strike" },
});
const slamStrike = defineStrike({ arc: 140, reach: SLAM_RANGE, damage: 14 });
const slam = defineAttack({
  draws: [melee.with({ cost: 2 }), heavy],
  strike: slamStrike,
  cooldownMs: 1800,
  beginningStance: overhead,
  endingStance: coil,
  release: { animation: "smash_strike" },
});
const lungeStrike = defineStrike({ arc: 100, reach: LUNGE_RANGE, damage: 10 });
const lunge = defineAttack({
  draws: [melee],
  strike: lungeStrike,
  cooldownMs: 1500,
  beginningStance: overhead,
  endingStance: cock, // the claw lands with the fist drawn for a jab
  release: { animation: "swipe_strike" },
});
// The roar releases into a run at twice the brute's pace, landing its blow on
// reach: at once if the target held its ground, else when it catches up. It
// runs for a combat slot at jab reach, well inside its own; without a standoff
// its slot would sit at its reach and it would pull up short of the blow.
const chargeStrike = defineStrike({ arc: 120, reach: CHARGE_REACH, damage: 16 });
const charge = defineAttack({
  draws: [heavy],
  strike: chargeStrike,
  standoffDistance: CLOSE_STANDOFF,
  cooldownMs: 5000,
  beginningStance: bellow,
  endingStance: cock,
  release: { animation: "run", motion: "chaseTarget", speed: 2, ms: 1200, at: false },
  recover: { animation: "idle", ms: 500 },
});
// Three quick jabs from the drawn fist, one per pass of `jab_combo` (the
// 800 ms `jab_quick` at 2.5x, so 320 ms apart). Each lands 5, 15 in all against
// the single jab's 8, and its one cooldown, three jabs' worth of the jab's
// 800 ms, runs from the last. The recover leans back: a held pose that opens
// the brute up after the flurry, and not the drawn fist, which would read as
// another tell. It lands coiled in the same lean to catch its breath.
const comboStrike = defineStrike({ arc: 90, reach: JAB_RANGE, damage: 5 });
const combo = defineAttack({
  draws: [melee],
  strike: comboStrike,
  cooldownMs: 2400,
  beginningStance: flurry,
  endingStance: coil,
  release: { animation: "jab_combo", repeat: 3 },
  recover: { animation: "swipe_windup", ms: 400 },
});
// From the crouch the brute leaps, Fiend-style: on takeoff it fixes a landing
// spot its 1.5 m standoff short of where the target stands, and flies there
// while the jump attack plays at 1x, paced to land at the clip's `hit` 1.2 s
// in, never faster than `speed` times `moveSpeed`. It slams only if the target
// is then in slam range; one that moved off the spot is missed. It waits in
// line from 50 m. At `speed: 14` its cap is 42 m/s, reached in an eighth of a
// second, which covers about 48 m by the hit. From the edge of the 50 m queue
// it lands about 0.4 m short of its spot, still within slam range, so a
// target holding still anywhere in the queue is slammed, once steering finds
// the leap a route on its takeoff tick (a leap takes the first replan slots). It stands up on `idle`, then lands coiled.
const leapStrike = defineStrike({ arc: 140, reach: SLAM_RANGE, damage: 18 });
const leap = defineAttack({
  draws: [melee.with({ cost: 2 }), heavy],
  strike: leapStrike,
  queueRange: LEAP_QUEUE_RANGE,
  standoffDistance: CLOSE_STANDOFF,
  cooldownMs: 6000,
  beginningStance: crouch,
  endingStance: coil,
  release: { animation: "leap_strike", motion: "leap", speed: LEAP_MAX_SPEED },
  recover: { animation: "idle", ms: 600 },
});
// `claw` is not wired into the graph; the explicit `attacks` list keeps it on
// the archetype.
const clawStrike = defineStrike({ arc: 90, reach: 2, damage: 15, damageType: corrosive });
const claw = defineAttack({ strike: clawStrike, cooldownMs: 800 });

/**
 * The reference enemy exercises the full recursive statechart path, stances
 * and the attack budget:
 *
 * - `engage` runs a selector movement layer and a nested offense graph.
 * - `approach` closes on the target and takes a tell: `overhead`, `crouch`,
 *   `bellow`, `flurry` or `cock`. Each tell waits in line for its strike's
 *   turn, holds a time, and releases. A roll that names no tell at slam range
 *   hands the last stretch to `press`, which rolls again and, held short of
 *   jab reach, takes the crouch.
 * - `overhead` leads to two strikes, the slam and the lunge, so the crouch
 *   names the threat and not its timing. `crouch`, the same pose taken from
 *   up to 50 m out, leads to the leap.
 * - `flurry` holds the drawn fist for 2,000 ms, then throws three jabs.
 * - the strikes chain through their ending stances: jab → crouch, lunge →
 *   cocked fist, charge → cocked fist, slam, leap and combo → coiled, then
 *   `approach`.
 */
export const referenceEnemyEntity: EntityTypeDescriptor = defineEntity({
  canonicalName: REFERENCE_ENEMY_CLASSNAME,
  components: {
    health: {
      max: 70,
      hitbox: {
        halfExtents: [0.4, 0.9, 0.4],
        offset: [0, 0.9, 0],
      },
      zoneMultipliers: {
        head: 2.5,
        leg: 0.5,
      },
      // Armored, and its flesh shock-resistant (health only).
      layers: [{ layer: armor, capacity: 120 }],
      resist: { shock: 0.5 },
    },
    // A single normal hit is enough to redirect this playtest fixture.
    tolerance: 4,
    // The Mixamo Mutant, on the `mixamo_brute` clip library. Each state plays
    // its namesake clip; travel speeds are the clips' planted-foot speeds.
    mesh: {
      model: "models/mutant/model.gltf",
      animations: {
        idle: { clip: "idle", loop: true },
        walk: { clip: "walk", loop: true, crossfadeMs: 200, travelSpeed: 1.2 },
        // Dev-content exception: the charge runs `run` at 6 m/s, about 2.7x
        // its 2.2 m/s stride, so its cap is raised to keep the feet planted.
        // Shipped content keeps the 1.5x default.
        run: { clip: "run", loop: true, crossfadeMs: 200, travelSpeed: 2.2, maxPlaybackRate: 3 },
        smash_windup: { clip: "smash_windup", loop: false, crossfadeMs: 80 },
        swipe_windup: { clip: "swipe_windup", loop: false, crossfadeMs: 80 },
        punch_windup: { clip: "punch_windup", loop: false, crossfadeMs: 80 },
        roar: { clip: "roar", loop: false, crossfadeMs: 120 },
        smash_strike: { clip: "smash_strike", loop: false, crossfadeMs: 80, interrupt: "snap" },
        swipe_strike: { clip: "swipe_strike", loop: false, crossfadeMs: 80, interrupt: "snap" },
        punch_strike: { clip: "punch_strike", loop: false, crossfadeMs: 80, interrupt: "snap" },
        // The combo's jabs: a loop a client replays per pass, at a fixed 2.5x.
        jab_combo: {
          clip: "jab_quick",
          loop: true,
          crossfadeMs: 80,
          interrupt: "snap",
          playbackRate: 2.5,
        },
        // The leap's jump attack, at 1x however fast it steers, so its `hit`
        // stays 1.2 s in. The planted slam keeps `smash_strike`.
        leap_strike: {
          clip: "smash_strike",
          loop: false,
          crossfadeMs: 80,
          interrupt: "snap",
          scaleWithSpeed: false,
        },
        flinch: {
          clip: "hit_reaction",
          loop: false,
          crossfadeMs: 80,
          interrupt: "snap",
        },
        death: {
          clip: "death",
          loop: false,
          crossfadeMs: 120,
          interrupt: "snap",
        },
      },
      defaultState: "idle",
      locomotion: { speedScale: true },
    },
    // It hunches: about how far its face runs ahead of its centre. Kept clear so
    // a player pressing into it never puts the camera in its face.
    movement: { spacingRadius: 0.8 },
    behavior: {
      initial: "idle",
      moveSpeed: 3,
      attacks: [jab, slam, lunge, charge, combo, leap, claw],
      engagementRadius: CLOSE_STANDOFF,
      // The engine leaves a dead target to the graph: this and the
      // `targetDied` row turn it from a corpse to the next living target.
      candidateFilter: candidate.died.not(),
      patrol: {
        mode: "pingPong",
        points: [[0, 0], [6, 0], [6, 6]],
      },
      activities: {
        idle: { animation: "idle", motion: "hold" },
        patrol: { animation: "walk", motion: "patrol", speed: STROLL },
        engage: {
          animation: "run",
          layers: {
            // In jab reach, release movement but retain the selected target
            // for offense; outside it, the fallback chases the target. Every
            // pose and strike stands its ground.
            move: [
              {
                when: brain.targetDistance.le(JAB_RANGE),
                motion: "hold",
              },
              "chaseTarget",
            ],
            offense: {
              initial: "approach",
              activities: {
                approach: { animation: "run" },
                press: { animation: "run" },
                flinch: { animation: "flinch", motion: "hold" },
              },
              transitions: {
                approach: [
                  {
                    to: overhead,
                    when: brain.targetDistance
                      .le(SLAM_RANGE)
                      .and(brain.activityRoll.lt(OVERHEAD_SHARE)),
                  },
                  // Beyond slam range only: the row above takes a low roll
                  // inside it.
                  {
                    to: crouch,
                    when: brain.targetDistance
                      .le(LEAP_QUEUE_RANGE)
                      .and(brain.activityRoll.lt(LEAP_SHARE)),
                  },
                  {
                    to: bellow,
                    when: brain.targetDistance
                      .le(CHARGE_REACH)
                      .and(brain.activityRoll.ge(BELLOW_FROM)),
                  },
                  // Below the roar's band only: the row above takes the rest.
                  {
                    to: flurry,
                    when: brain.targetDistance
                      .le(JAB_RANGE)
                      .and(brain.activityRoll.ge(FLURRY_FROM)),
                  },
                  { to: cock, when: brain.targetDistance.le(JAB_RANGE) },
                  { to: "press", when: brain.targetDistance.le(SLAM_RANGE) },
                ],
                press: [
                  { to: "approach", when: brain.targetDistance.gt(OVERHEAD_LEAVE_RANGE) },
                  {
                    to: bellow,
                    when: brain.targetDistance
                      .le(CHARGE_REACH)
                      .and(brain.activityRoll.ge(PRESS_BELLOW_FROM)),
                  },
                  {
                    to: flurry,
                    when: brain.targetDistance
                      .le(JAB_RANGE)
                      .and(brain.activityRoll.ge(PRESS_FLURRY_FROM)),
                  },
                  { to: cock, when: brain.targetDistance.le(JAB_RANGE) },
                  {
                    to: overhead,
                    when: brain.targetDistance
                      .le(SLAM_RANGE)
                      .and(brain.timeInActivityMs.ge(PRESS_STALL_MS)),
                  },
                ],
                // Rows out of each rest. A row to an attack also waits for its
                // turn, its range and its cooldown.
                overhead: [
                  { to: slam, when: brain.activityRoll.lt(SLAM_SHARE) },
                  { to: lunge },
                  { to: "approach", when: brain.targetDistance.gt(OVERHEAD_LEAVE_RANGE) },
                  { to: "approach", when: brain.timeInActivityMs.ge(OVERHEAD_WAIT_MS) },
                ],
                cock: [
                  { to: jab },
                  { to: "approach", when: brain.targetDistance.gt(COCK_LEAVE_RANGE) },
                  { to: "approach", when: brain.timeInActivityMs.ge(COCK_WAIT_MS) },
                ],
                bellow: [
                  { to: charge },
                  { to: "approach", when: brain.timeInActivityMs.ge(BELLOW_WAIT_MS) },
                ],
                flurry: [
                  { to: combo },
                  { to: "approach", when: brain.targetDistance.gt(COCK_LEAVE_RANGE) },
                  { to: "approach", when: brain.timeInActivityMs.ge(COCK_WAIT_MS) },
                ],
                // Can show while the leap cools, then waits out CROUCH_WAIT_MS.
                crouch: [
                  { to: leap },
                  { to: "approach", when: brain.targetDistance.gt(CROUCH_LEAVE_RANGE) },
                  { to: "approach", when: brain.timeInActivityMs.ge(CROUCH_WAIT_MS) },
                ],
                coil: [{ to: "approach", when: brain.timeInActivityMs.ge(COIL_MS) }],
                flinch: [{ to: "approach", when: brain.timeInActivityMs.ge(FLINCH_MS) }],
              },
            },
          },
        },
        investigate: { animation: "walk", motion: "moveToLastKnown", speed: STROLL },
        startle: { animation: "flinch", motion: "hold" },
        retreat: { animation: "run", motion: "moveToAnchor" },
      },
      transitions: {
        "*": [
          { to: "patrol", when: brain.targetDied },
          // A missing target is not enough to stand down: recent damage can
          // still point at an unreached memory.
          {
            to: "patrol",
            when: brain.hasTarget
              .not()
              .and(brain.timeSinceDamageMs.gt(ALERT_MS))
              .and(brain.distanceToLastKnown.le(ARRIVE)),
          },
          // A selected neutral target is an engine-admitted over-tolerance
          // retaliator, so it remains engageable like an ordinary hostile.
          {
            to: "startle",
            when: brain.damageSourceKnown
              .and(brain.timeSinceDamageMs.le(STARTLE_MS))
              .and(
                brain.damageBearing
                  .gt(HALF_PI)
                  .or(brain.damageBearing.lt(-HALF_PI)),
              ),
          },
        ],
        idle: [{ to: "patrol", when: runtime.constant(true) }],
        patrol: [
          {
            to: "engage",
            when: brain.acquisitionDue.and(
              brain.targetDistance.le(DETECTION_RANGE),
            ),
          },
          {
            to: "investigate",
            // Generic damage recency also resets for contextless reactions;
            // provenance proves this hit supplied the remembered position.
            when: brain.damageSourceKnown
              .and(brain.timeSinceDamageMs.le(ALERT_MS))
              .and(brain.distanceToLastKnown.gt(ARRIVE)),
          },
        ],
        engage: [
          { to: "retreat", when: brain.distanceFromAnchor.gt(LEASH_RANGE) },
          // Its own layer, as `state(name)` reads its own state.
          { to: "retreat", when: defense(armor).current.le(0) },
          {
            to: "investigate",
            when: brain.timeSinceTargetVisible.ge(SEARCH_AFTER_MS),
          },
        ],
        investigate: [
          { to: "engage", when: brain.targetVisible },
          { to: "patrol", when: brain.distanceToLastKnown.le(ARRIVE) },
        ],
        startle: [
          { to: "patrol", when: brain.timeInActivityMs.ge(STARTLE_MS) },
        ],
        retreat: [
          { to: "patrol", when: brain.distanceFromAnchor.le(RETURN_ARRIVAL_EPSILON) },
        ],
      },
    },
  },
});
