import { defineEntity, defineWeaponPlacement, read, runtime } from "postretro";
import { progression } from "./combat-lifecycle";
import { shield } from "./defenses";
import { referencePistolEntity } from "./reference-pistol";
import { referenceRifleEntity } from "./reference-rifle";
import { referenceShotgunEntity } from "./reference-shotgun";
import { positionalSoundMovementSounds } from "./positional-sound";
import { incendiaryRifleEntity } from "./status-hazards";
import { devBladeEntity } from "./dev-blade";
import { devFistsEntity, devPunchEntity } from "./dev-fists";
import { devHammerEntity } from "./dev-hammer";
import { selectorRifleEntity } from "./selector-rifle";
import {
  referencePlasmaBoltEntity,
  referenceRocketEntity,
} from "./reference-projectiles";
import {
  wieldableFixtureAutoEntity,
  wieldableFixturePressEntity,
} from "./wieldable-fixture-weapons";
import {
  coopHealthWeaponEntity,
  coopHeatTestEntity,
} from "./coop-presentation-entities";
import { mendPistolEntity } from "./mend-weapon";

// exo_red's third-person mounts: each bake is fitted to exo_red's `hand_r`
// with `postretro solve-weapon-mount`, kept beside its weapon's viewmodel
// and named for the rig (docs/weapon-mounts.md).
const exoRedMount = (weaponFolder: string) => ({
  hand_r: `models/cyberpunk_weapons/${weaponFolder}/exo_red.gltf`,
});

export const playerEntity = defineEntity({
  canonicalName: "player",
  // Players can ghost: a partner in the other room copy draws as a ghost while
  // inside an armed ghost link (maps/ghost-links.map).
  ghost: true,
  components: {
    lifeStates: {
      initial: "alive",
      states: {
        alive: {},
        down: {
          movement: { speedScale: 0.3, abilities: false, posture: "crouch" },
          use: false,
          touch: false,
          occupancy: false,
          // A teammate can revive a downed player: the engine defaults (1.5 m,
          // 3000 ms) with no pair expression.
          assistable: {},
        },
      },
    },
    // The body-spanning hitbox makes the player a normal targetable presence.
    // A movement pawn's transform is its capsule's centre, not its feet, so the
    // box centres there and spans the whole standing capsule (0.2 m radius,
    // 0.8 m half-height): 1.0 m below the centre to the floor, 1.0 m above to
    // the head. The 0.5 m camera eye lies inside its Y range. Player weapon
    // queries exclude their firing pawn, preventing that interior eye ray from
    // reporting a range-0 self-hit.
    health: {
      max: 100,
      hitbox: {
        halfExtents: [0.2, 1.0, 0.2],
        offset: [0, 0, 0],
      },
      // Capacity and recharge read per-owner progression; the shield's own
      // shock ward is gear: ward 4 reaches 0, immune, and higher clamps there.
      layers: [
        {
          layer: shield,
          capacity: read(progression.shieldCapacity).plus(50),
          rechargeDelayMs: 2500,
          rechargeRate: read(progression.shieldTech).times(4).plus(20),
          resist: { shock: read(progression.shockWard).times(-0.25).plus(1) },
        },
      ],
    },
    inventory: {
      // Projectile references live in the standard dev loadout, so any dev
      // map can fire both the sprite-bolt and model-plus-trail variants.
      loadout: [
        referenceShotgunEntity,
        referencePistolEntity,
        referenceRifleEntity,
        referencePlasmaBoltEntity,
        referenceRocketEntity,
        // Ignites enemies (scripts/status-hazards.ts).
        incendiaryRifleEntity,
        // Cycles four attack modes on alt-fire (scripts/selector-rifle.ts).
        selectorRifleEntity,
        // A three-strike combo in each of two stances, alt-fire to change (scripts/dev-blade.ts).
        devBladeEntity,
        // Slams and sweeps, and winds up a crush on alt-fire (scripts/dev-hammer.ts).
        devHammerEntity,
        // On 0: punches, and winds up a haymaker on alt-fire (scripts/dev-fists.ts).
        devFistsEntity,
      ],
      // V punches with the left hand, past any weapon in hand that names no quick
      // melee of its own (scripts/dev-fists.ts). The rifles name their butt.
      quickMelee: devPunchEntity,
    },
    // First-person arms, for every weapon with a grip to hold. Lowered so the
    // left arm always reaches the rifle's: at the eye it falls short of the draw.
    arms: {
      model: "models/exo_red/arms.gltf",
      placement: defineWeaponPlacement({ positionFromCenter: { up: -0.25 } }),
    },
    mesh: {
      model: "models/exo_red/model.gltf",
      shadowOnly: true,
      // One entry per weapon this character may wield; a weapon without one
      // mounts nothing and warns.
      mounts: [
        { item: referenceShotgunEntity, attachments: exoRedMount("shotgun") },
        { item: referencePistolEntity, attachments: exoRedMount("pistol") },
        { item: referenceRifleEntity, attachments: exoRedMount("rifle") },
        { item: referencePlasmaBoltEntity, attachments: exoRedMount("rpg") },
        { item: referenceRocketEntity, attachments: exoRedMount("sci_fi_weapon") },
        // These two spread the reference rifle, so they share the rifle's bake.
        { item: incendiaryRifleEntity, attachments: exoRedMount("rifle") },
        { item: selectorRifleEntity, attachments: exoRedMount("rifle") },
        { item: devBladeEntity, attachments: { hand_r: "models/blade/exo_red.gltf" } },
        { item: devHammerEntity, attachments: { hand_r: "models/hammer/exo_red.gltf" } },
        // Nothing to hold: the body's own hands.
        { item: devFistsEntity, muzzleSocket: "hand_r" },
        { item: wieldableFixtureAutoEntity, attachments: exoRedMount("smg") },
        { item: wieldableFixturePressEntity, attachments: exoRedMount("shotgun") },
        { item: coopHealthWeaponEntity, attachments: exoRedMount("smg") },
        { item: coopHeatTestEntity, attachments: exoRedMount("rifle") },
        // A copy of the reference pistol, so it shares the pistol's bake.
        { item: mendPistolEntity, attachments: exoRedMount("pistol") },
      ],
      animations: {
        idle: { clip: "idle", loop: true, crossfadeMs: 50 },
        walk_forward: {
          clip: "walk_forward",
          loop: true,
          crossfadeMs: 50,
          travelSpeed: 7.0,
        },
        walk_backward: {
          clip: "walk_backward",
          loop: true,
          crossfadeMs: 50,
          travelSpeed: 7.0,
        },
        run_forward: {
          clip: "run_forward",
          loop: true,
          crossfadeMs: 50,
          travelSpeed: 11.0,
        },
        run_backward: {
          clip: "run_backward",
          loop: true,
          crossfadeMs: 50,
          travelSpeed: 11.0,
        },
        crouch_idle: { clip: "idle_crouching", loop: true, crossfadeMs: 50 },
        crouch_forward: {
          clip: "walk_crouching_forward",
          loop: true,
          crossfadeMs: 50,
          travelSpeed: 3.0,
        },
        crouch_backward: {
          clip: "walk_crouching_backward",
          loop: true,
          crossfadeMs: 50,
          travelSpeed: 3.0,
        },
        jump_up: { clip: "jump_up", loop: false, crossfadeMs: 60 },
        jump_loop: { clip: "jump_loop", loop: true, crossfadeMs: 60 },
        jump_down: { clip: "jump_down", loop: false, crossfadeMs: 60 },
        // What a weapon's `clips.body` entries name.
        rifle_hold: { clip: "idle_aiming" },
        rifle_fire: { clip: "firing_rifle", crossfadeMs: 40 },
        rifle_reload: { clip: "reloading" },
        // Stand-ins until the library has a draw and a holster clip.
        rifle_draw: { clip: "reloading" },
        rifle_put_away: { clip: "reloading" },
      },
      defaultState: "idle",
      locomotion: { speedScale: true },
    },
    movement: {
      capsule: { radius: 0.2, halfHeight: 0.8, eyeHeight: 0.5 },
      // The model's face leads the slim capsule, most of all in a crouched
      // walk; a teammate's camera stays out of it.
      spacingRadius: 0.6,
      ground: {
        speed: { walk: 7.0, run: 11.0, crouch: 3.0 },
        // Accel sets how fast the player reaches speed and turns onto a new
        // heading; below friction the speeds above are never reached.
        accel: 15.0,
        // Friction runs every grounded tick: it sets how fast the player stops
        // and how fast dash/slide speed above the cap bleeds away. With no input,
        // below stopSpeed it brakes at a constant rate, so a stop ends at zero.
        friction: 8.0,
        stopSpeed: 2.5,
        stepHeight: 0.5,
      },
      air: {
        forwardSteer: 0.5,
        accel: 10,
        maxControlSpeed: 2,
        bunnyHop: true,
        jumps: 0,
        // Quake's 270 u/s: under the default -20.32 m/s² gravity a jump on flat
        // ground peaks at 1.16 m and lands in 0.675 s. One taken running uphill
        // goes higher: `climbJumpCap`, left at this same speed, caps the extra.
        jumpVelocity: 6.86,
        jumpCeiling: 0.0,
      },
      fall: { terminalVelocity: 40.0 },
      dash: {
        boostSpeed: 42.0,
        // Runtime expression (entry-moment): keep less ground momentum than air
        // momentum. Grounded dashes feel snappier/more committed; airborne dashes
        // preserve more of the incoming arc. `grounded` is a boolean input, so
        // `select` branches on it directly.
        momentumRetention: runtime.select(runtime.read("grounded"), 0.4, 0.7),
        // Runtime expression (per-tick): steering authority ramps from 0 up to
        // full across the first 150 ms of the dash, so the burst starts committed
        // and becomes steerable as it settles. 150 ms sits inside the engine's
        // 200 ms `DASH_MAX_MS` hard bound, so the whole ramp is observable before
        // the dash exits. `clamp` holds the ratio in [0, 1] once `elapsedMs`
        // passes the ramp window.
        steerControl: runtime.clamp(
          runtime.div(runtime.read("elapsedMs"), 150.0),
          0.0,
          1.0,
        ),
        dashDrag: 0.1,
        cooldownMs: 600,
        airDashes: 1,
        preserveVertical: true,
      },
      crouch: {
        halfHeight: 0.4,
        eyeHeight: 0.3,
        transitionRate: 8.0,
      },
      // Slide is opt-in and requires crouch. The entry gate (minSpeed 8.0) sits
      // above the 7.0 walk speed and below the 11.0 run speed, so a crouch input
      // while running slides but while walking only crouches.
      slide: {
        minSpeed: 8.0,
        slideDrag: 6.0,
        slopeAssist: 12.0,
        steerRate: 240.0,
        entryBoost: 3.0,
        minDurationMs: 400.0,
      },
      // Swimming in fluid volumes. Absent = this player cannot swim and walks
      // fluid floors.
      // Enter at half immersion, leave below 35%; the gap keeps a swimmer
      // treading at the surface from toggling state.
      swim: {
        speed: 4.5, // m/s target swim speed
        accel: 6.0, // m/s² toward wish velocity
        sinkSpeed: 0.8, // m/s drift along gravity with no vertical input, at default gravity
        enterDepth: 0.5, // immersion fraction that enters swim
        exitDepth: 0.35, // immersion fraction that leaves swim; < enterDepth
        fluidJumpVelocity: 9.35, // m/s upward on a jump from the surface; optional
      },
      // Mantling onto ledges. Absent = this player never vaults. Ledges up to
      // the step-up height still step up; taller ones up to maxHeight vault.
      vault: {
        maxHeight: 1.6, // m above the feet; above stepHeight
        swimMaxHeight: 0.9, // m above the fluid surface
        durationMs: 800, // rise-and-over time
        from: {
          // place → "auto" | "jump"; a missing place cannot vault
          air: "auto",
          swim: "auto", // omit for Quake-style fluid exits only
          // ground: "jump", // opt in: jump onto a ledge from standing
        },
        allowFire: false, // hands on the ledge
      },
      // Landing and jumping sounds, played at the local pawn (`audio.md` §4).
      sounds: positionalSoundMovementSounds,
      viewFeel: {
        bob: {
          verticalFrequency: 0.25,
          lateralFrequency: 0.125,
          verticalAmplitude: 0.05,
          lateralAmplitude: 0.075,
          speedThreshold: 10.0,
        },
        tilt: {
          speedReference: 10,
          maxAngle: 4,
          tension: 15,
        },
        // Transition impulses are critically damped: each value gives a direct,
        // non-bouncy contribution that returns monotonically to neutral. State
        // overrides keep the fast dash sharp while letting the slide linger.
        impulse: {
          tension: 12,
          max: { fov: 20, pitch: 8, roll: 6 },
          states: {
            dash: {
              tension: 16,
              enter: { fov: 12, pitch: -1, roll: 0 },
            },
            normal: {
              enter: { fov: 0, pitch: 1, roll: 0 },
            },
            slide: {
              tension: 9,
              enter: { fov: 0, pitch: -2.5, roll: 1.5 },
              exit: { fov: 0, pitch: 1.5, roll: 0 },
            },
          },
        },
        // Camera poses held while a movement state lasts. Rows add, each on
        // its own timing.
        pose: {
          // A dip and a wider view for the whole slide, eased by rates.
          slide: {
            eyeDrop: 0.15,
            fov: 5,
            enterRate: 18, // 1/sec
            exitRate: 12,
          },
          // Weighted by the climb: eases in over the first half, holds, and
          // levels out over the last 30% as the pawn steps onto the top.
          vault: {
            // Pull the view toward the landing spot: 95% of the way from the
            // aim at entry down to the ledge line. The cap sits at the 89°
            // limit, so it never clips the pull; a cap much below it would
            // hold every ledge at the same angle.
            ledgeFocus: { strength: 0.95, maxPitch: 89 },
            roll: 10, // degrees
            fov: -30, // horizontal degrees added to the base FOV
            easeIn: 0.5, // share of the climb spent easing in
            easeOut: 0.3, // share spent easing back at the end
          },
        },
      },
    },
  },
});
