//! Point, spot and sun light translation: each key's accepted forms, its
//! defaults and warnings, and the errors that stop the build.

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::*;

fn props(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn assert_vec_close(got: [f32; 3], want: [f32; 3], eps: f32, ctx: &str) {
    for i in 0..3 {
        assert!(
            (got[i] - want[i]).abs() < eps,
            "{ctx}: component {i} got {} want {} (tolerance {eps})",
            got[i],
            want[i]
        );
    }
}

#[test]
fn translates_valid_point_light() {
    let p = props(&[
        ("light", "250"),
        ("_color", "255 128 64"),
        ("_falloff_range", "4096"),
        ("delay", "2"),
    ]);
    let light = translate_light(&p, DVec3::new(1.0, 2.0, 3.0), "light")
        .expect("point light should translate");

    assert_eq!(light.light_type, LightType::Point);
    // 250 / 300 (QUAKE_INTENSITY_REFERENCE)
    assert!((light.intensity - (250.0 / 300.0)).abs() < 1e-6); // 250 / QUAKE_INTENSITY_REFERENCE
    assert_vec_close(
        light.color,
        [1.0, 128.0 / 255.0, 64.0 / 255.0],
        1e-5,
        "color",
    );
    assert_eq!(light.falloff_model, FalloffModel::InverseSquared);
    assert!((light.falloff_range - 104.0384).abs() < 1e-3); // 4096 * 0.0254
    assert!(light.cone_angle_inner.is_none());
    assert!(light.cone_direction.is_none());
    assert!(light.animation.is_none());
}

#[test]
fn carrier_trims_dynamic_and_baked_light_values_and_defaults_blank_to_empty() {
    let dynamic = translate_light(
        &props(&[
            ("light", "300"),
            ("_falloff_range", "2048"),
            ("carrier", "  lift  "),
        ]),
        DVec3::ZERO,
        "light_dynamic",
    )
    .expect("dynamic light should translate");
    assert_eq!(dynamic.carrier, "lift");

    let baked = translate_light(
        &props(&[
            ("light", "300"),
            ("_falloff_range", "2048"),
            ("carrier", "   "),
        ]),
        DVec3::ZERO,
        "light",
    )
    .expect("baked light should translate");
    assert!(baked.carrier.is_empty());
}

#[test]
fn translates_valid_spot_light_via_angles() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "2048"),
        ("_cone", "20"),
        ("_cone2", "40"),
        ("angles", "-90 0 0"),
    ]);
    let light =
        translate_light(&p, DVec3::ZERO, "light_spot").expect("spot light should translate");

    assert_eq!(light.light_type, LightType::Spot);
    let inner = light.cone_angle_inner.expect("inner cone");
    let outer = light.cone_angle_outer.expect("outer cone");
    assert!((inner - 20.0f32.to_radians()).abs() < 1e-5);
    assert!((outer - 40.0f32.to_radians()).abs() < 1e-5);
    let dir = light.cone_direction.expect("cone direction");
    assert_vec_close(dir, [0.0, -1.0, 0.0], 1e-5, "spot direction");
}

#[test]
fn translates_valid_directional_light() {
    let p = props(&[
        ("light", "200"),
        ("_color", "180 200 255"),
        ("angles", "-45 0 0"),
    ]);
    let light =
        translate_light(&p, DVec3::ZERO, "light_sun").expect("directional light should translate");

    assert_eq!(light.light_type, LightType::Directional);
    // Directional ignores _falloff_range.
    assert_eq!(light.falloff_range, 0.0);
    // -45 pitch, yaw 0 → engine (-qf_y, qf_z, -qf_x) = (0, -0.707, -0.707).
    let dir = light.cone_direction.expect("directional dir");
    assert_vec_close(dir, [0.0, -0.70710677, -0.70710677], 1e-4, "directional");
}

#[test]
fn directional_animation_is_normalized_to_static_equivalent() {
    let capture = LogCapture::start();
    let static_props = props(&[
        ("light", "200"),
        ("_color", "180 200 255"),
        ("angles", "-45 0 0"),
    ]);
    let mut animated_props = static_props.clone();
    animated_props.insert("style".to_string(), "2".to_string());
    animated_props.insert("_animated".to_string(), "1".to_string());
    animated_props.insert(
        "brightness_curve".to_string(),
        "this is deliberately ignored".to_string(),
    );

    let static_light = translate_light(&static_props, DVec3::ZERO, "light_sun").unwrap();
    let normalized = translate_light(&animated_props, DVec3::ZERO, "light_sun").unwrap();

    assert_eq!(normalized, static_light);
    assert!(normalized.animation.is_none());
    capture.assert_logged_once(Level::Warn, "[SH-DENSITY-DIRECTIONAL-STATIC]");
}

/// `_cast_entity_shadows` is only valid on dynamic-tier lights. Authored
/// `on` for a baked (non-`is_dynamic`) light is warn-cleared so the KVP
/// does not reach the runtime occluder gate.
#[test]
fn cast_entity_shadows_cleared_on_baked_light() {
    let p = props(&[
        ("light", "300"),
        ("_falloff_range", "2048"),
        ("_cast_entity_shadows", "1"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light")
        .expect("baked point light should still translate");
    assert!(!light.is_dynamic, "a `light` is baked-tier");
    assert!(
        !light.casts_entity_shadows,
        "_cast_entity_shadows must be warn-cleared on a baked-tier light"
    );
}

/// On a dynamic-tier light `_cast_entity_shadows` toggles entity-shadow
/// casting: it defaults ON, an explicit `0` turns it off, an explicit `1`
/// keeps it on.
#[test]
fn cast_entity_shadows_toggles_on_dynamic_light() {
    // Default (key absent) → on.
    let p = props(&[("light", "300"), ("_falloff_range", "2048")]);
    let default_light =
        translate_light(&p, DVec3::ZERO, "light_dynamic").expect("dynamic light should translate");
    assert!(default_light.is_dynamic);
    assert!(
        default_light.casts_entity_shadows,
        "dynamic lights default to casting entity shadows"
    );

    // Explicit off.
    let p_off = props(&[
        ("light", "300"),
        ("_falloff_range", "2048"),
        ("_cast_entity_shadows", "0"),
    ]);
    let off_light = translate_light(&p_off, DVec3::ZERO, "light_dynamic")
        .expect("dynamic light should translate");
    assert!(
        !off_light.casts_entity_shadows,
        "explicit _cast_entity_shadows 0 turns entity shadows off"
    );

    // Explicit on.
    let p_on = props(&[
        ("light", "300"),
        ("_falloff_range", "2048"),
        ("angles", "-90 0 0"),
        ("_cast_entity_shadows", "1"),
    ]);
    let on_light = translate_light(&p_on, DVec3::ZERO, "light_dynamic_spot")
        .expect("dynamic spot should translate");
    assert!(on_light.is_dynamic);
    assert!(on_light.casts_entity_shadows);
}

#[test]
fn point_missing_falloff_range_errors() {
    let p = props(&[("light", "300"), ("_color", "255 255 255")]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    assert!(matches!(
        err,
        TranslateError::MissingProperty("_falloff_range")
    ));
}

#[test]
fn spot_missing_falloff_range_errors() {
    let p = props(&[
        ("light", "300"),
        ("_cone", "30"),
        ("_cone2", "45"),
        ("angles", "0 0 0"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light_spot").expect_err("should error");
    assert!(matches!(
        err,
        TranslateError::MissingProperty("_falloff_range")
    ));
}

/// Rename guard: the old `_fade` key is no longer recognized. A map still
/// authoring `_fade` (and not `_falloff_range`) fails with the same
/// `MissingProperty` error as omitting the key — no silent alias.
#[test]
fn legacy_fade_key_is_not_aliased_to_falloff_range() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_fade", "1024"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    assert!(
        matches!(err, TranslateError::MissingProperty("_falloff_range")),
        "_fade must not be accepted as a falloff-range alias"
    );
}

#[test]
fn spot_missing_or_blank_angles_default_to_zero_rotation() {
    for classname in ["light_spot", "light_dynamic_spot"] {
        for angles in [None, Some("   ")] {
            let mut p = props(&[
                ("light", "300"),
                ("_falloff_range", "2048"),
                ("_cone", "30"),
                ("_cone2", "45"),
            ]);
            if let Some(angles) = angles {
                p.insert("angles".to_string(), angles.to_string());
            }

            let light = translate_light(&p, DVec3::ZERO, classname)
                .expect("missing or blank spot angles should use the default");
            let direction = light.cone_direction.expect("spot direction");
            assert_vec_close(direction, [0.0, 0.0, -1.0], 1e-5, "default spot direction");
        }
    }
}

#[test]
fn spot_with_target_errors_pointing_to_angles() {
    let p = props(&[
        ("light", "300"),
        ("_falloff_range", "2048"),
        ("angles", "-45 0 0"),
        ("target", "some_entity"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light_spot").expect_err("should error");
    assert!(matches!(err, TranslateError::TargetNotSupported));
}

#[test]
fn angles_non_numeric_errors() {
    let p = props(&[
        ("light", "300"),
        ("_falloff_range", "2048"),
        ("_cone", "30"),
        ("_cone2", "45"),
        ("angles", "down 0 banana"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light_spot").expect_err("should error");
    assert!(matches!(
        err,
        TranslateError::InvalidProperty { key: "angles", .. }
    ));
}

#[test]
fn angles_non_finite_components_error() {
    for angles in ["NaN 0 0", "0 NaN 0", "0 0 NaN", "Infinity 0 0"] {
        let p = props(&[
            ("light", "300"),
            ("_falloff_range", "2048"),
            ("angles", angles),
        ]);
        let err = translate_light(&p, DVec3::ZERO, "light_spot")
            .expect_err("non-finite spot angles must error");
        assert!(matches!(
            err,
            TranslateError::InvalidProperty { key: "angles", .. }
        ));
    }
}

#[test]
fn unknown_classname_errors() {
    let err = translate_light(&props(&[]), DVec3::ZERO, "light_banana").expect_err("should error");
    assert!(matches!(err, TranslateError::UnknownClassname(_)));
}

// --- _shadow_type parsing + tier dispatch (sdf-per-light-shadows Task 2) ---

fn point_light_props(extra: &[(&str, &str)]) -> HashMap<String, String> {
    let mut pairs = vec![("light", "300"), ("_falloff_range", "2048")];
    pairs.extend_from_slice(extra);
    props(&pairs)
}

#[test]
fn shadow_type_defaults_to_static_light_map_when_absent() {
    let light =
        translate_light(&point_light_props(&[]), DVec3::ZERO, "light").expect("should translate");
    // `static_light_map` maps to the (still legacy-named) `Baked` enum.
    assert_eq!(light.shadow_type, ShadowType::StaticLightMap);
    assert!(!light.is_dynamic);
}

#[test]
fn shadow_type_parses_sdf_without_setting_is_dynamic() {
    let light = translate_light(
        &point_light_props(&[("_shadow_type", "sdf")]),
        DVec3::ZERO,
        "light",
    )
    .expect("should translate");
    assert_eq!(light.shadow_type, ShadowType::Sdf);
    assert!(!light.is_dynamic);
}

#[test]
fn shadow_type_parses_static_light_map() {
    let light = translate_light(
        &point_light_props(&[("_shadow_type", "static_light_map")]),
        DVec3::ZERO,
        "light",
    )
    .expect("should translate");
    assert_eq!(light.shadow_type, ShadowType::StaticLightMap);
    assert!(!light.is_dynamic);
}

/// `dynamic` ceased to be a shadow-type value in Task 2 — the dynamic tier
/// is selected by classname. Authoring `_shadow_type dynamic` is now an
/// error, not a route to `is_dynamic`.
#[test]
fn shadow_type_dynamic_value_is_rejected() {
    let err = translate_light(
        &point_light_props(&[("_shadow_type", "dynamic")]),
        DVec3::ZERO,
        "light",
    )
    .expect_err("'dynamic' is no longer a shadow-type value");
    assert!(matches!(
        err,
        TranslateError::InvalidProperty {
            key: "_shadow_type",
            ..
        }
    ));
}

#[test]
fn shadow_type_unknown_value_errors() {
    let err = translate_light(
        &point_light_props(&[("_shadow_type", "raytraced")]),
        DVec3::ZERO,
        "light",
    )
    .expect_err("unknown _shadow_type should error at compile");
    assert!(matches!(
        err,
        TranslateError::InvalidProperty {
            key: "_shadow_type",
            ..
        }
    ));
}

/// The Task 2 contract: dynamic-tier CLASSNAMES set `is_dynamic == true`
/// from the classname (not from any shadow-type value), and baked-tier
/// classnames resolve to `is_dynamic == false`.
#[test]
fn dynamic_classnames_set_is_dynamic_baked_classnames_do_not() {
    // Baked tier → not dynamic.
    for classname in ["light", "light_spot", "light_sun"] {
        // Spot/sun need direction; give them angles so translation succeeds.
        let light = translate_light(
            &point_light_props(&[("angles", "-90 0 0")]),
            DVec3::ZERO,
            classname,
        )
        .unwrap_or_else(|e| panic!("{classname} should translate: {e}"));
        assert!(
            !light.is_dynamic,
            "baked-tier classname {classname} must resolve is_dynamic == false"
        );
    }

    // Dynamic tier → dynamic, set by classname with no shadow-type KVP.
    let dyn_point = translate_light(&point_light_props(&[]), DVec3::ZERO, "light_dynamic")
        .expect("light_dynamic should translate");
    assert!(
        dyn_point.is_dynamic,
        "light_dynamic must set is_dynamic == true from the classname"
    );
    assert_eq!(dyn_point.light_type, LightType::Point);

    let dyn_spot = translate_light(
        &point_light_props(&[("angles", "-90 0 0")]),
        DVec3::ZERO,
        "light_dynamic_spot",
    )
    .expect("light_dynamic_spot should translate");
    assert!(
        dyn_spot.is_dynamic,
        "light_dynamic_spot must set is_dynamic == true from the classname"
    );
    assert_eq!(dyn_spot.light_type, LightType::Spot);
}

/// `light_dynamic*` are registered light classnames so they reach the
/// translator (the `parse.rs` dispatch gates on `is_light_classname`).
#[test]
fn dynamic_classnames_are_recognized_as_lights() {
    assert!(is_light_classname("light_dynamic"));
    assert!(is_light_classname("light_dynamic_spot"));
}

#[test]
fn accepts_underscore_light_alias() {
    let p = props(&[
        ("_light", "200"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!((light.intensity - (200.0 / 300.0)).abs() < 1e-6);
}

#[test]
fn light_takes_precedence_over_underscore_light() {
    let p = props(&[
        ("light", "300"),
        ("_light", "999"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert_eq!(light.intensity, 1.0);
}

#[test]
fn style_one_produces_animation_with_brightness_curve() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("style", "1"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    let anim = light.animation.expect("style 1 should produce animation");
    let curve = anim.brightness.expect("brightness curve present");
    assert!(!curve.is_empty());
    assert!(
        (anim.period - curve.len() as f32 * 0.1).abs() < 1e-5,
        "period should match sample count at 10 Hz"
    );
    assert_eq!(anim.phase, 0.0);
    assert!(anim.color.is_none());
}

#[test]
fn style_zero_produces_no_animation() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("style", "0"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(light.animation.is_none());
}

#[test]
fn phase_half_with_style_one_sets_phase() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("style", "1"),
        ("_phase", "0.5"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    let anim = light.animation.expect("animation present");
    assert!((anim.phase - 0.5).abs() < 1e-6);
}

#[test]
fn phase_out_of_range_is_clamped() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("style", "1"),
        ("_phase", "1.5"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    let anim = light.animation.expect("animation present");
    assert!((anim.phase - 1.0).abs() < 1e-6);

    let p2 = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("style", "1"),
        ("_phase", "-0.3"),
    ]);
    let light2 = translate_light(&p2, DVec3::ZERO, "light").expect("should translate");
    let anim2 = light2.animation.expect("animation present");
    assert_eq!(anim2.phase, 0.0);
}

#[test]
fn phase_with_style_zero_is_ignored() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("style", "0"),
        ("_phase", "0.5"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(light.animation.is_none());
}

#[test]
fn directional_missing_angles_defaults_to_down() {
    let p = props(&[("light", "200"), ("_color", "255 255 255")]);
    let light =
        translate_light(&p, DVec3::ZERO, "light_sun").expect("should translate with default");
    let dir = light.cone_direction.expect("direction");
    assert_vec_close(dir, [0.0, -1.0, 0.0], 1e-5, "default directional");
}

#[test]
fn spot_with_cone_inner_larger_than_outer_warns_but_proceeds() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "2048"),
        ("_cone", "50"),
        ("_cone2", "30"),
        ("angles", "-45 0 0"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light_spot").expect("should translate");
    let inner = light.cone_angle_inner.unwrap();
    let outer = light.cone_angle_outer.unwrap();
    assert!(inner > outer, "inner should remain larger than outer");
}

#[test]
fn missing_color_defaults_to_white() {
    let p = props(&[("light", "300"), ("_falloff_range", "1024")]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert_eq!(light.color, [1.0, 1.0, 1.0]);
}

#[test]
fn blank_color_defaults_to_white() {
    let p = props(&[
        ("light", "300"),
        ("_color", "   "),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert_eq!(light.color, [1.0, 1.0, 1.0]);
}

#[test]
fn falloff_range_converts_quake_units_to_meters() {
    // 1000 units * 0.0254 m/unit = 25.4 m
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1000"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!((light.falloff_range - 25.4).abs() < 1e-4);
}

#[test]
fn bake_only_default_is_false() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(!light.bake_only);
}

#[test]
fn bake_only_zero_is_false() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_bake_only", "0"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(!light.bake_only);
}

#[test]
fn bake_only_one_is_true() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_bake_only", "1"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(light.bake_only);
}

#[test]
fn is_dynamic_default_is_false() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(!light.is_dynamic);
}

/// Task 1b: `_dynamic` is no longer an authoring key. Any value (even
/// "1") is silently ignored — the property is not parsed — and
/// `is_dynamic` stays `false`. Intensity-only animation is a static
/// light on the animated-baked path (Task 2c).
#[test]
fn dynamic_authoring_key_is_retired() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_dynamic", "1"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(
        !light.is_dynamic,
        "`_dynamic` is retired in v1 — every authored light parses as static"
    );
}

/// Geometry-vs-intensity axis split: a brightness-pulse-only light
/// (no position/aim animation) parses with `is_dynamic == false`.
#[test]
fn brightness_only_animation_parses_static() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("brightness_curve", "[0, 0.2] [500, 1.0]"),
        ("period_ms", "1000"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(
        !light.is_dynamic,
        "intensity-only animation is static; only position/aim motion sets is_dynamic"
    );
    assert!(light.animation.is_some(), "brightness curve still baked");
}

#[test]
fn cast_entity_shadows_default_is_false() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(!light.casts_entity_shadows);
}

#[test]
fn cast_entity_shadows_zero_is_false() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_cast_entity_shadows", "0"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(!light.casts_entity_shadows);
}

#[test]
fn cast_entity_shadows_one_is_true() {
    // `_cast_entity_shadows` is valid only on dynamic-tier lights; an
    // explicit `1` there keeps entity-shadow casting on.
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_cast_entity_shadows", "1"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light_dynamic").expect("should translate");
    assert!(light.casts_entity_shadows);
}

#[test]
fn cast_entity_shadows_invalid_errors() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_cast_entity_shadows", "2"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    assert!(matches!(
        err,
        TranslateError::InvalidProperty {
            key: "_cast_entity_shadows",
            ..
        }
    ));
}

#[test]
fn brightness_curve_produces_animation_samples_in_expected_range() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("brightness_curve", "[0, 0.1] [500, 1.0] [1000, 0.3]"),
        ("period_ms", "1000"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    let anim = light.animation.expect("animation present");
    let curve = anim.brightness.expect("brightness samples");
    assert_eq!(curve.len(), 32); // 1000 ms at 32 Hz
    assert!((anim.period - 1.0).abs() < 1e-6); // stored in seconds
    for v in &curve {
        assert!(
            *v >= 0.05 && *v <= 1.05,
            "brightness sample out of range: {v}"
        );
    }
}

#[test]
fn direction_curve_produces_normalized_samples() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_cone", "20"),
        ("_cone2", "40"),
        ("angles", "-90 0 0"),
        ("direction_curve", "[0, 1, 0, 0] [1000, 0, 0, 1]"),
        ("period_ms", "1000"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light_spot").expect("should translate");
    let anim = light.animation.expect("animation present");
    let dir = anim.direction.expect("direction samples");
    assert!(!dir.is_empty());
    for v in &dir {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!(
            (len - 1.0).abs() < 1e-4,
            "direction sample not unit length: {v:?} (len {len})"
        );
    }
}

#[test]
fn curve_wrong_arity_errors_with_key_named() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("brightness_curve", "[0, 0.5, 9] [500, 1.0]"), // 3 values instead of expected 2
        ("period_ms", "500"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    match err {
        TranslateError::InvalidKeyframeCurve { key, light_ref, .. } => {
            assert_eq!(key, "brightness_curve");
            assert!(light_ref.contains("light"));
        }
        other => panic!("expected InvalidKeyframeCurve, got {other:?}"),
    }
}

#[test]
fn curve_non_monotonic_timestamps_error_with_key_named() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("brightness_curve", "[500, 0.5] [200, 1.0]"),
        ("period_ms", "1000"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    match err {
        TranslateError::InvalidKeyframeCurve { key, .. } => {
            assert_eq!(key, "brightness_curve");
        }
        other => panic!("expected InvalidKeyframeCurve, got {other:?}"),
    }
}

#[test]
fn color_curve_on_baked_light_errors_naming_fgd_key() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("color_curve", "[0, 1, 0, 0] [500, 0, 1, 0]"),
        ("period_ms", "500"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    match err {
        TranslateError::ColorCurveOnBakedLight { light_ref } => {
            assert!(light_ref.contains("light"));
        }
        other => panic!("expected ColorCurveOnBakedLight, got {other:?}"),
    }
}

#[test]
fn color_curve_on_bake_only_light_is_accepted() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_bake_only", "1"),
        ("color_curve", "[0, 1, 0, 0] [500, 0, 1, 0]"),
        ("period_ms", "500"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    let anim = light.animation.expect("animation present");
    assert!(anim.color.is_some());
}

/// Task 1b: `_dynamic` is retired as an authoring key, so it no longer
/// admits `color_curve`. Only `_bake_only` survives as an admit
/// condition until Task 2c adds `_animated`.
#[test]
fn color_curve_with_dynamic_key_still_errors_now_that_dynamic_is_retired() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_dynamic", "1"),
        ("color_curve", "[0, 1, 0, 0] [500, 0, 1, 0]"),
        ("period_ms", "500"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    assert!(matches!(err, TranslateError::ColorCurveOnBakedLight { .. }));
}

#[test]
fn brightness_curve_wins_over_style() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("style", "1"),
        ("brightness_curve", "[0, 0.2] [1000, 0.8]"),
        ("period_ms", "1000"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    let anim = light.animation.expect("animation present");
    // Style 1 period is 2.3 s; curve period is 1.0 s — curve wins.
    assert!((anim.period - 1.0).abs() < 1e-5);
}

#[test]
fn curve_missing_period_ms_errors() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("brightness_curve", "[0, 0.5] [500, 1.0]"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    assert!(matches!(err, TranslateError::MissingProperty("period_ms")));
}

#[test]
fn curve_phase_parses_separately_from_legacy_phase() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("brightness_curve", "[0, 0.2] [1000, 0.8]"),
        ("period_ms", "1000"),
        ("_curve_phase", "0.25"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    let anim = light.animation.expect("animation present");
    assert!((anim.phase - 0.25).abs() < 1e-6);
}

#[test]
fn tags_single_round_trips_on_light() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_tags", "hallway_wave"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert_eq!(light.tags, vec!["hallway_wave"]);
}

#[test]
fn tags_multi_round_trips_on_light() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_tags", "ambientFill warm"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert_eq!(light.tags, vec!["ambientFill", "warm"]);
}

#[test]
fn tags_absent_yields_empty() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(light.tags.is_empty());
}

#[test]
fn tags_whitespace_only_yields_empty() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_tags", "   "),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(light.tags.is_empty());
}

/// Task 2c: `_animated 1` parses with `is_animated == true` and the
/// translator synthesizes a placeholder `LightAnimation` so the light
/// enters the animated-baked namespace (weight-map bake + SH descriptor
/// slot) even without authored curve keys.
#[test]
fn animated_one_parses_with_placeholder_animation() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_animated", "1"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(light.is_animated, "_animated 1 must set is_animated");
    assert!(
        !light.is_dynamic,
        "_animated lights are static (geometry doesn't move)"
    );
    let anim = light
        .animation
        .expect("_animated must synthesize a placeholder animation");
    assert!(anim.brightness.is_none());
    assert!(anim.color.is_none());
    assert!(anim.direction.is_none());
    assert!(anim.period > 0.0);
}

#[test]
fn animated_default_is_false() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(!light.is_animated);
    assert!(light.animation.is_none());
}

/// Task 2c: `_animated` lights admit `color_curve`. Combined with the
/// `_bake_only`-admits rule (Task 1b), the gate now accepts either flag.
#[test]
fn color_curve_on_animated_light_is_accepted() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_animated", "1"),
        ("color_curve", "[0, 1, 0, 0] [500, 0, 1, 0]"),
        ("period_ms", "500"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light").expect("should translate");
    assert!(light.is_animated);
    let anim = light.animation.expect("animation present");
    assert!(anim.color.is_some());
}

#[test]
fn animated_invalid_errors() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_animated", "2"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    assert!(matches!(
        err,
        TranslateError::InvalidProperty {
            key: "_animated",
            ..
        }
    ));
}

#[test]
fn bake_only_invalid_errors() {
    let p = props(&[
        ("light", "300"),
        ("_color", "255 255 255"),
        ("_falloff_range", "1024"),
        ("_bake_only", "2"),
    ]);
    let err = translate_light(&p, DVec3::ZERO, "light").expect_err("should error");
    assert!(matches!(
        err,
        TranslateError::InvalidProperty {
            key: "_bake_only",
            ..
        }
    ));
}

// --- bake-only soft-shadow size inputs (baked-soft-lightmap-shadows Task 1) ---

#[test]
fn light_size_absent_yields_nonzero_default() {
    // Existing maps (no `_light_size`) must soften on recompile — the
    // absent case yields the documented nonzero default, never 0.
    let light =
        translate_light(&point_light_props(&[]), DVec3::ZERO, "light").expect("should translate");
    assert_eq!(light.light_size, DEFAULT_LIGHT_SIZE);
    assert!(light.light_size > 0.0);
}

#[test]
fn light_size_authored_zero_is_preserved() {
    // An explicit 0 opts into a point emitter (the crispest edge the
    // lattice shows); it must NOT be replaced by the absent-case default.
    let light = translate_light(
        &point_light_props(&[("_light_size", "0")]),
        DVec3::ZERO,
        "light",
    )
    .expect("should translate");
    assert_eq!(light.light_size, 0.0);
}

#[test]
fn light_size_authored_value_is_scaled_to_meters() {
    // F2: `_light_size` is a distance authored in map units (inches), so it is
    // multiplied by the units→meters scale (0.0254) like `_falloff_range` —
    // NOT consumed as raw meters. Authoring 10 inches resolves to 0.254 m.
    let scale = MapFormat::IdTech2.units_to_meters() as f32;
    let light = translate_light(
        &point_light_props(&[("_light_size", "10")]),
        DVec3::ZERO,
        "light",
    )
    .expect("should translate");
    assert!(
        (light.light_size - 10.0 * scale).abs() < 1e-6,
        "expected 10 units → {} m, got {}",
        10.0 * scale,
        light.light_size,
    );
}

#[test]
fn light_size_negative_clamps_to_zero() {
    let light = translate_light(
        &point_light_props(&[("_light_size", "-2.0")]),
        DVec3::ZERO,
        "light",
    )
    .expect("should translate");
    assert_eq!(light.light_size, 0.0);
}

#[test]
fn angular_diameter_is_an_angle_not_scaled_by_map_units() {
    // F2 confirmation: `_angular_diameter` is an ANGLE (degrees), not a
    // distance, so it must be taken verbatim — never multiplied by the
    // units→meters scale the way `_light_size`/`_falloff_range` are.
    let p = props(&[
        ("light", "200"),
        ("_color", "255 255 255"),
        ("_angular_diameter", "3"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light_sun").expect("should translate");
    assert!(
        (light.angular_diameter - 3.0).abs() < 1e-6,
        "angular_diameter must stay 3 degrees, got {}",
        light.angular_diameter,
    );
}

#[test]
fn directional_angular_diameter_absent_yields_nonzero_default() {
    let p = props(&[("light", "200"), ("_color", "255 255 255")]);
    let light = translate_light(&p, DVec3::ZERO, "light_sun").expect("should translate");
    assert_eq!(light.angular_diameter, DEFAULT_ANGULAR_DIAMETER_DEG);
    assert!(light.angular_diameter > 0.0);
    // Directional sources do not use `light_size`.
    assert_eq!(light.light_size, 0.0);
}

#[test]
fn directional_angular_diameter_authored_zero_is_preserved() {
    let p = props(&[
        ("light", "200"),
        ("_color", "255 255 255"),
        ("_angular_diameter", "0"),
    ]);
    let light = translate_light(&p, DVec3::ZERO, "light_sun").expect("should translate");
    assert_eq!(light.angular_diameter, 0.0);
}

#[test]
fn point_light_ignores_angular_diameter_field() {
    // Point/Spot carry size in `light_size`; `angular_diameter` stays 0.
    let light =
        translate_light(&point_light_props(&[]), DVec3::ZERO, "light").expect("should translate");
    assert_eq!(light.angular_diameter, 0.0);
}

#[test]
fn light_size_non_numeric_errors() {
    let err = translate_light(
        &point_light_props(&[("_light_size", "wide")]),
        DVec3::ZERO,
        "light",
    )
    .expect_err("should error");
    assert!(matches!(
        err,
        TranslateError::InvalidProperty {
            key: "_light_size",
            ..
        }
    ));
}
