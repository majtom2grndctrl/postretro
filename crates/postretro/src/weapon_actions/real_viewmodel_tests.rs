// The swings of the shipped melee viewmodels, from the model files themselves.
// See: context/lib/testing_guide.md

use std::path::Path;

use serde_json::json;

use super::machine_test_fixtures::Press;
use super::melee_test_fixtures::*;
use crate::scripting_systems::hit_zones::ModelLoadWarningOwner;

/// Each swing of the dev mod's melee viewmodels, whatever its clip's own length, is
/// fitted to the swing of the strike that names it and ends on its last frame.
#[test]
fn every_dev_swing_clip_plays_whole_over_the_strike_that_names_it() {
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    for (weapon, idle, swings) in [
        (
            "blade",
            "high_idle",
            &["slash", "backslash", "overhead", "thrust", "rising"][..],
        ),
        ("fists", "idle", &["jab", "cross", "haymaker", "punch"]),
        ("hammer", "idle", &["sweep", "slam", "crush"]),
    ] {
        let path = format!("models/{weapon}/view.gltf");
        for swing in swings {
            let held = with(blade(), |blade| {
                blade["viewmodel"] = json!(path);
                blade["clips"]["view"]["idle"] = json!({ "clip": idle, "crossfadeMs": 0 });
                without(blade, "modes");
                blade["primary"]["steps"][0]["view"] = json!({ "clip": swing, "crossfadeMs": 0 });
            });
            let mut rig = MeleeRig::new(&[(weapon, held)], None);
            let store = &mut rig.rig.store;
            store.insert_from_load(&path, &dev, ModelLoadWarningOwner::GameSide);
            let model = store.get_by_name(&path).expect("it loads");
            let clips = model.clips.clone();
            let shown = |rig: &MeleeRig| {
                let (weapon, _) = rig.drawn_weapons()[0].expect("it is drawn");
                let layer = rig.rig.actions.view_layer(weapon);
                let shown = layer
                    .blend()
                    .and_then(|blend| blend.to())
                    .expect("a clip shows");
                let clip = &clips[shown.clip_index];
                (clip.name.clone(), shown.time / clip.duration)
            };
            for tick in 0..SLASH {
                rig.tick(if tick == 0 {
                    Press::Fire
                } else {
                    Press::Nothing
                });
                rig.rig.present_at(1.0);
                let (name, through) = shown(&rig);
                assert_eq!(name, *swing, "{weapon}");
                let expected = (tick + 1) as f32 / SLASH as f32;
                assert!(
                    (through - expected).abs() < 1.0e-4,
                    "{weapon} {swing}: {through}"
                );
            }
            rig.tick(Press::Nothing);
            rig.rig.present_at(1.0);
            assert_eq!(shown(&rig).0, idle, "{weapon} {swing}");
        }
    }
}
