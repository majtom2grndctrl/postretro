// The weapon-clips scripting-surface example run as mod manifests: the
// TypeScript twin through the bundler and QuickJS, the Luau twin through Luau,
// as at boot. Both must give the same descriptors.
// See: context/lib/entity_model.md §Components (Weapon clips) · context/lib/scripting.md §1 (parser twins)

use std::collections::BTreeMap;

use postretro_foundation::{
    ArmsDescriptor, BodyClipEntry, BodyClipEvent, PlacementOffset, ViewClipEntry, ViewClipEvent,
    WeaponClipSet, WeaponClips, WeaponPlacementDescriptor,
};

use super::fluids_swim_surface_tests::run_manifest;

const TS_EXAMPLE: &str = r#"
import { defineEntity, defineMod, defineReaction, defineWeaponPlacement } from "postretro";
import { rumble } from "postretro/ui";

// Runs on the reloading player's machine alone.
export const magSeated = defineReaction("magSeated", rumble(0.3, 60));

// Body entries name states on the wielder, so every rifle can share them.
const rifleBody = {
  idle: { state: "rifle_hold" },
  fire: { state: "rifle_fire" },
  reload: { state: "rifle_reload", events: { swap: { sound: "weapons/rifle_mag_in" } } },
};

export const rifle = defineEntity({
  canonicalName: "rifle",
  components: {
    weapon: {
      damage: 12, range: 64, resolution: "hitscan",
      primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }] },
      viewmodel: "models/cyberpunk_weapons/rifle/view.gltf",
      clips: {
        view: {
          idle: { clip: "idle" },
          fire: { clip: "fire", crossfadeMs: 0 },
          reload: {
            clip: "reload",
            events: {
              mag_out: { sound: "weapons/rifle_mag_out" },
              mag_in: { sound: "weapons/rifle_mag_in", emits: "magSeated" },
            },
          },
          draw: { clip: "draw" },
          // No putAway: the motion layer's lower plays.
        },
        body: rifleBody,
      },
    },
  },
});

export const player = defineEntity({
  canonicalName: "player",
  components: {
    movement: {
      capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
      ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 10, stepHeight: 0.3, maxSlope: 45 },
      air: { forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0 },
      fall: { terminalVelocity: 40 },
    },
    inventory: { loadout: [rifle] },
    arms: {
      model: "models/exo_red/arms.gltf",
      placement: defineWeaponPlacement({ positionFromCenter: { up: -0.25 } }),
    },
    mesh: {
      model: "models/exo_red/model.gltf",
      animations: {
        idle: { clip: "idle", loop: true },
        rifle_hold: { clip: "idle_aiming" },
        rifle_fire: { clip: "firing_rifle", crossfadeMs: 40 },
        rifle_reload: { clip: "reloading" },
      },
      defaultState: "idle",
    },
  },
});

export default defineMod({
  name: "Clips", id: "clips", version: "1", reactions: [magSeated], entities: [rifle, player],
});
"#;

const LUAU_EXAMPLE: &str = r#"
local UI = require("postretro/ui")

-- Runs on the reloading player's machine alone.
local magSeated = defineReaction("magSeated", UI.rumble(0.3, 60))

-- Body entries name states on the wielder, so every rifle can share them.
local rifleBody = {
  idle = { state = "rifle_hold" },
  fire = { state = "rifle_fire" },
  reload = { state = "rifle_reload", events = { swap = { sound = "weapons/rifle_mag_in" } } },
}

local rifle = defineEntity({
  canonicalName = "rifle",
  components = {
    weapon = {
      damage = 12, range = 64, resolution = "hitscan",
      primary = { trigger = "press", recoveryMs = 180, steps = { { kind = "shot" } } },
      viewmodel = "models/cyberpunk_weapons/rifle/view.gltf",
      clips = {
        view = {
          idle = { clip = "idle" },
          fire = { clip = "fire", crossfadeMs = 0 },
          reload = {
            clip = "reload",
            events = {
              mag_out = { sound = "weapons/rifle_mag_out" },
              mag_in = { sound = "weapons/rifle_mag_in", emits = "magSeated" },
            },
          },
          draw = { clip = "draw" },
          -- No putAway: the motion layer's lower plays.
        },
        body = rifleBody,
      },
    },
  },
})

local player = defineEntity({
  canonicalName = "player",
  components = {
    movement = {
      capsule = { radius = 0.4, halfHeight = 0.8, eyeHeight = 0.5 },
      ground = { speed = { walk = 7, run = 11, crouch = 3 }, accel = 10, stepHeight = 0.3, maxSlope = 45 },
      air = { forwardSteer = 0, accel = 0.7, maxControlSpeed = 0.5, bunnyHop = false, jumps = 0, jumpVelocity = 5.5, jumpCeiling = 0 },
      fall = { terminalVelocity = 40 },
    },
    inventory = { loadout = { rifle } },
    arms = {
      model = "models/exo_red/arms.gltf",
      placement = defineWeaponPlacement({ positionFromCenter = { up = -0.25 } }),
    },
    mesh = {
      model = "models/exo_red/model.gltf",
      animations = {
        idle = { clip = "idle", loop = true },
        rifle_hold = { clip = "idle_aiming" },
        rifle_fire = { clip = "firing_rifle", crossfadeMs = 40 },
        rifle_reload = { clip = "reloading" },
      },
      defaultState = "idle",
    },
  },
})

return defineMod({
  name = "Clips", id = "clips", version = "1", reactions = { magSeated }, entities = { rifle, player },
})
"#;

fn bundled(source: &str) -> String {
    let root = tempfile::tempdir().expect("temp mod root");
    let entry = root.path().join("start-script.ts");
    std::fs::write(&entry, source).expect("example writes");
    postretro_script_compiler::bundle_entry(&entry).expect("example bundles")
}

fn view(clip: &str) -> ViewClipEntry {
    ViewClipEntry {
        clip: clip.to_string(),
        crossfade_ms: None,
        events: BTreeMap::new(),
    }
}

fn body(state: &str) -> BodyClipEntry {
    BodyClipEntry {
        state: state.to_string(),
        events: BTreeMap::new(),
    }
}

#[test]
fn weapon_clips_example_loads_to_the_same_descriptors_in_ts_and_luau() {
    let ts = run_manifest("start-script.js", &bundled(TS_EXAMPLE)).expect("TS example loads");
    let luau = run_manifest("start-script.luau", LUAU_EXAMPLE).expect("Luau example loads");
    assert_eq!(
        ts.entities, luau.entities,
        "the twins declare the same entities"
    );
    assert_eq!(
        ts.reactions, luau.reactions,
        "the twins declare the same reactions"
    );
    assert_eq!(ts.reactions.len(), 1, "the emitted reaction registers");

    let named = |name: &str| {
        ts.entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("`{name}` registers"))
    };
    let sound = |key: &str, emits: Option<&str>| ViewClipEvent {
        sound: Some(key.to_string()),
        emits: emits.map(str::to_string),
    };
    let expected = WeaponClips {
        view: WeaponClipSet {
            idle: Some(view("idle")),
            fire: Some(ViewClipEntry {
                crossfade_ms: Some(0.0),
                ..view("fire")
            }),
            reload: Some(ViewClipEntry {
                events: BTreeMap::from([
                    ("mag_out".to_string(), sound("weapons/rifle_mag_out", None)),
                    (
                        "mag_in".to_string(),
                        sound("weapons/rifle_mag_in", Some("magSeated")),
                    ),
                ]),
                ..view("reload")
            }),
            draw: Some(view("draw")),
            put_away: None,
        },
        body: WeaponClipSet {
            idle: Some(body("rifle_hold")),
            fire: Some(body("rifle_fire")),
            reload: Some(BodyClipEntry {
                events: BTreeMap::from([(
                    "swap".to_string(),
                    BodyClipEvent {
                        sound: "weapons/rifle_mag_in".to_string(),
                    },
                )]),
                ..body("rifle_reload")
            }),
            ..Default::default()
        },
    };
    assert_eq!(
        named("rifle").weapon.as_ref().unwrap().clips,
        Some(expected)
    );
    assert_eq!(
        named("player").arms,
        Some(ArmsDescriptor {
            model: "models/exo_red/arms.gltf".to_string(),
            placement: WeaponPlacementDescriptor {
                offset: PlacementOffset {
                    up: -0.25,
                    ..Default::default()
                },
                ..Default::default()
            },
        })
    );
}
