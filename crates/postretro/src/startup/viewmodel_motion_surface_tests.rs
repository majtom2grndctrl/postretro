// The viewmodel-motion scripting-surface example run as mod manifests: the
// TypeScript twin through the bundler and QuickJS, the Luau twin through Luau,
// as at boot. Both must give the same profiles.
// See: context/lib/scripting.md §1 (parser twins)

use postretro_foundation::{
    ViewmodelIdleDrift, ViewmodelKick, ViewmodelLookLag, ViewmodelMotionDescriptor,
    ViewmodelMotionGroup::On, ViewmodelMotionOffset, ViewmodelMotionPose, ViewmodelMotionRotation,
    ViewmodelQuickMelee, ViewmodelReloadDip, ViewmodelVaultShares,
};
use postretro_scripting_core::runtime::ModManifestResult;

use super::fluids_swim_surface_tests::run_manifest;

const TS_EXAMPLE: &str = r#"
import { defineEntity, defineMod, defineViewmodelMotion } from "postretro";

// Every group is optional: omit it to inherit, set it to false to turn it off.
// Each pose-like group is a delta from the weapon's placement at full
// strength, in camera axes.
const rifleMotion = defineViewmodelMotion({
  lowered: { positionFromCenter: { up: -0.45 }, rotation: { pitch: -20 } },
  vault: { easeIn: 0.1, easeOut: 0.1 },            // shares of the climb
  quickMelee: { rotation: { roll: 20 }, easeIn: 0.2 }, // beside a quick melee; shares of the swing
  lookLag: { yaw: 2, pitch: 1.5, settleRate: 14 }, // max trail in degrees; 1/sec
  fireKick: { positionFromCenter: { forward: -0.03 }, rotation: { pitch: 1.5 }, tension: 18 },
  landingKick: { positionFromCenter: { up: -0.04 }, rotation: { pitch: -2 }, tension: 12 },
  reloadDip: { positionFromCenter: { up: -0.12 }, rotation: { roll: 12 }, easeIn: 0.2, easeOut: 0.2 },
  idleDrift: { positionFromCenter: { right: 0.004, up: 0.006 }, frequency: 0.25 }, // cycles/sec
});

export const rifle = defineEntity({
  canonicalName: "rifle",
  components: { weapon: {
    damage: 12, range: 64, resolution: "hitscan",
    primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }] },
    lowerMs: 120, raiseMs: 160, viewmodelMotion: rifleMotion } },
});

export default defineMod({
  name: "Motion", id: "motion", version: "1", entities: [rifle],
  defaultViewmodelMotion: defineViewmodelMotion({ lookLag: { yaw: 1.5, pitch: 1, settleRate: 14 } }),
});
"#;

const LUAU_EXAMPLE: &str = r#"
local rifleMotion = defineViewmodelMotion({
  lowered = { positionFromCenter = { up = -0.45 }, rotation = { pitch = -20 } },
  vault = { easeIn = 0.1, easeOut = 0.1 },
  quickMelee = { rotation = { roll = 20 }, easeIn = 0.2 },
  lookLag = { yaw = 2, pitch = 1.5, settleRate = 14 },
  fireKick = { positionFromCenter = { forward = -0.03 }, rotation = { pitch = 1.5 }, tension = 18 },
  landingKick = { positionFromCenter = { up = -0.04 }, rotation = { pitch = -2 }, tension = 12 },
  reloadDip = { positionFromCenter = { up = -0.12 }, rotation = { roll = 12 }, easeIn = 0.2, easeOut = 0.2 },
  idleDrift = { positionFromCenter = { right = 0.004, up = 0.006 }, frequency = 0.25 },
})

local rifle = defineEntity({
  canonicalName = "rifle",
  components = { weapon = {
    damage = 12, range = 64, resolution = "hitscan",
    primary = { trigger = "press", recoveryMs = 180, steps = { { kind = "shot" } } },
    lowerMs = 120, raiseMs = 160, viewmodelMotion = rifleMotion } },
})

return defineMod({
  name = "Motion", id = "motion", version = "1", entities = { rifle },
  defaultViewmodelMotion = defineViewmodelMotion({ lookLag = { yaw = 1.5, pitch = 1, settleRate = 14 } }),
})
"#;

fn bundled(source: &str) -> String {
    let root = tempfile::tempdir().expect("temp mod root");
    let entry = root.path().join("start-script.ts");
    std::fs::write(&entry, source).expect("example writes");
    postretro_script_compiler::bundle_entry(&entry).expect("example bundles")
}

/// The rifle's durations and profile, then the mod default.
fn motion(
    manifest: ModManifestResult,
) -> (
    [u32; 2],
    Option<ViewmodelMotionDescriptor>,
    Option<ViewmodelMotionDescriptor>,
) {
    let rifle = manifest
        .entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some("rifle"))
        .and_then(|entity| entity.weapon.as_ref())
        .expect("the rifle registers");
    (
        [rifle.lower_ms, rifle.raise_ms],
        rifle.viewmodel_motion,
        manifest.default_viewmodel_motion,
    )
}

fn offset(right: f32, up: f32, forward: f32) -> ViewmodelMotionOffset {
    ViewmodelMotionOffset { right, up, forward }
}

fn rotation(pitch: f32, roll: f32) -> ViewmodelMotionRotation {
    ViewmodelMotionRotation {
        yaw: 0.0,
        pitch,
        roll,
    }
}

#[test]
fn viewmodel_motion_example_loads_to_the_same_profiles_in_both_runtimes() {
    let ts = run_manifest("start-script.js", &bundled(TS_EXAMPLE)).expect("TS example loads");
    let luau = run_manifest("start-script.luau", LUAU_EXAMPLE).expect("Luau example loads");
    let ts = motion(ts);
    assert_eq!(ts, motion(luau), "the twins declare the same motion");

    let pose = |position_from_center, rotation| ViewmodelMotionPose {
        position_from_center,
        rotation,
    };
    let rifle = ViewmodelMotionDescriptor {
        lowered: Some(On(pose(offset(0.0, -0.45, 0.0), rotation(-20.0, 0.0)))),
        vault: Some(On(ViewmodelVaultShares {
            ease_in: Some(0.1),
            ease_out: Some(0.1),
        })),
        quick_melee: Some(On(ViewmodelQuickMelee {
            rotation: Some(rotation(0.0, 20.0)),
            ease_in: Some(0.2),
            ..Default::default()
        })),
        look_lag: Some(On(ViewmodelLookLag {
            yaw: 2.0,
            pitch: 1.5,
            settle_rate: 14.0,
        })),
        fire_kick: Some(On(ViewmodelKick {
            pose: pose(offset(0.0, 0.0, -0.03), rotation(1.5, 0.0)),
            tension: 18.0,
        })),
        landing_kick: Some(On(ViewmodelKick {
            pose: pose(offset(0.0, -0.04, 0.0), rotation(-2.0, 0.0)),
            tension: 12.0,
        })),
        reload_dip: Some(On(ViewmodelReloadDip {
            pose: pose(offset(0.0, -0.12, 0.0), rotation(0.0, 12.0)),
            ease_in: 0.2,
            ease_out: 0.2,
        })),
        idle_drift: Some(On(ViewmodelIdleDrift {
            pose: pose(offset(0.004, 0.006, 0.0), rotation(0.0, 0.0)),
            frequency: 0.25,
        })),
    };
    let mod_default = ViewmodelMotionDescriptor {
        look_lag: Some(On(ViewmodelLookLag {
            yaw: 1.5,
            pitch: 1.0,
            settle_rate: 14.0,
        })),
        ..Default::default()
    };
    assert_eq!(ts, ([120, 160], Some(rifle), Some(mod_default)));
}

#[test]
fn viewmodel_motion_typo_fails_mod_init_naming_its_path_in_both_runtimes() {
    for (from, to, path) in [
        (
            "pitch: -20",
            "pich: -20",
            "components.weapon.viewmodelMotion.lowered.rotation.pich",
        ),
        (
            "yaw: 1.5",
            "yawn: 1.5",
            "defaultViewmodelMotion.lookLag.yawn",
        ),
    ] {
        let luau = LUAU_EXAMPLE.replace(&from.replace(": ", " = "), &to.replace(": ", " = "));
        for (file, source) in [
            ("start-script.js", bundled(&TS_EXAMPLE.replace(from, to))),
            ("start-script.luau", luau),
        ] {
            let error = run_manifest(file, &source).expect_err("a typo must fail mod init");
            assert!(error.contains(&format!("`{path}` is not a")), "{error}");
        }
    }
}
