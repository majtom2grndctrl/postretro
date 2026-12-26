// How a built level's layers drift: along the wind, across a horizon layer's centre, without a jump.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Texels)

use postretro_level_format::coded_plane::BlockCodec;
use serde_json::json;

use super::super::images::PackedImages;
use super::super::test_fixtures::{self as fixtures, Authored};
use super::*;

/// A layer of `kind` showing 32 by 16 texels, under a wind toward `wind`.
fn blown(wind: f32, kind: serde_json::Value) -> Authored {
    let mut sky = fixtures::skyline();
    sky.sky["wind"] = json!(wind);
    let layer = sky.layer(0);
    *layer = kind;
    layer["image"] = json!("ring");
    sky
}

fn drifting(wind: f32, kind: serde_json::Value) -> LevelSky {
    PackedImages::read(&blown(wind, kind).level()).0
}

/// Texels right and down after `seconds`, unwrapped by staying under half an
/// image.
fn slid(level: &LevelSky, seconds: f64) -> DVec2 {
    let mut motion = SkyMotion::default();
    motion.advance_to(seconds, level, &[]);
    let size = DVec2::new(32.0, 16.0);
    let slide = motion.slides[0][0];
    slide - size * (slide / size).round()
}

#[test]
fn an_overhead_pattern_slides_toward_the_wind() {
    // Bearing 90 is -X, the image's left; bearing 180 is +Z, its down.
    for (wind, expected) in [(90.0, [-1.0, 0.0]), (180.0, [0.0, 1.0])] {
        let deck = json!({ "kind": "overhead", "height": 100, "texel": 4, "speed": 2 });
        let step = slid(&drifting(wind, deck), 2.0);
        assert!((step - DVec2::from(expected)).length() < 1.0e-6, "{step}");
    }
}

#[test]
fn a_horizon_layer_scrolls_with_the_wind_across_its_centre_all_round_the_compass() {
    for facing in (0..360).step_by(15).map(|facing| facing as f32) {
        let scroll = |wind: f32| {
            let bank = json!({
                "kind": "horizon", "arc": 180, "distance": 100, "facing": facing, "speed": 3,
            });
            slid(&drifting(wind, bank), 2.0)
        };
        for along in [0.0, 180.0, -180.0] {
            assert_eq!(scroll(facing + along), DVec2::ZERO, "wind along {facing}");
        }
        // 6 metres at 100, of 32 texels over half a turn.
        let whole = 0.06 * 32.0 / std::f64::consts::PI;
        let right = scroll(facing - 90.0);
        assert!((right.x - whole).abs() < 1.0e-6, "to the right: {right}");
        let left = scroll(facing + 90.0);
        assert!((left.x + whole).abs() < 1.0e-6, "to the left: {left}");
        let slant = scroll(facing - 30.0);
        assert!((slant.x - whole * 0.5).abs() < 1.0e-6, "aslant: {slant}");
    }
}

#[test]
fn a_horizon_layer_with_no_distance_drifts_as_if_a_kilometre_off() {
    let rate = |distance: Option<f32>| {
        let mut bank = json!({ "kind": "horizon", "arc": 90, "speed": 40 });
        if let Some(distance) = distance {
            bank["distance"] = json!(distance);
        }
        slid(&drifting(-90.0, bank), 1.0)
    };
    assert!(rate(None).x > 0.0);
    assert_eq!(rate(None), rate(Some(UNPLACED_DISTANCE)));
}

#[test]
fn a_horizon_layer_over_180_degrees_warns_at_the_build_and_stands_still() {
    let ring = json!({ "kind": "horizon", "arc": 181, "speed": 30 });
    let (section, warnings) = blown(90.0, ring).built_warning(BlockCodec::Zstd);
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:?}");
    };
    assert_eq!(warning.field.as_deref(), Some("arc"));
    let level = PackedImages::read(&section).0;
    assert_eq!(slid(&level, 100.0), DVec2::ZERO);
}

#[test]
fn a_changing_speed_never_moves_what_has_already_slid() {
    let storm = json!({
        "bind": "drivenNumber", "control": fixtures::control("storm", 0.0), "from": 2, "to": 40,
    });
    let level = drifting(
        180.0,
        json!({ "kind": "overhead", "height": 100, "texel": 4, "speed": storm }),
    );
    let mut motion = SkyMotion::default();
    motion.advance_to(7.0, &level, &[0.0]);
    let before = motion.slides[0][0];
    motion.advance_to(7.0, &level, &[1.0]);
    assert_eq!(
        before, motion.slides[0][0],
        "the control alone moves nothing"
    );
    motion.advance_to(7.1, &level, &[1.0]);
    let pace = (motion.slides[0][0] - before).y / 0.1;
    assert!(
        (pace - 10.0).abs() < 1.0e-6,
        "40 m/s over 4 m texels: {pace}"
    );
    let before = motion.slides[0][0];
    motion.advance_to(3.0, &level, &[1.0]);
    assert_eq!(before, motion.slides[0][0], "a clock that steps back");
}
