// Quake-family .map adapter root: re-exports the angle, origin, light and
// area-light translation children, and holds the editor-vocabulary helpers
// (player-start, group, container, map-marker and editor-key classification,
// the entity diagnostic label), and the map-unit conversions to and from
// engine space.
// See: context/lib/build_pipeline.md §Supported Map Formats

use glam::DVec3;

// Angle conversion lives in its own child module so the compiler's library
// target can expose it to cross-crate placement tests without the rest of
// this adapter.
pub mod angles;
pub use angles::{quake_to_engine_angles, try_quake_to_engine_angles};
// Point-entity origin translation, a child module for the same reason.
pub mod entity_origin;
pub use entity_origin::canonical_entity_origin;
// Point, spot and sun light translation, a child module the library also
// compiles: the map tool runs each light it writes through it.
pub mod light;
pub use light::{LIGHT_CLASSNAMES, TranslateError, is_light_classname, translate_light};
pub(crate) use light::{
    QUAKE_INTENSITY_REFERENCE, authored_light_start_active, parse_color255,
    parse_keyframe_animation, parse_optional_int,
};
// The `light_area` brush entity's key translation.
mod area_light;

// The authoring grid's translation into the cell-grid pitch.
mod cell_grid;
pub(crate) use area_light::{
    area_light_source_label, is_area_light_classname, translate_area_light,
};
pub(crate) use cell_grid::cell_grid_pitch_m;
#[cfg(test)]
pub(crate) use cell_grid::largest_doubling_step_at_or_under;

/// Quake's player-start classnames. The engine starts players only at a
/// `player_spawn`, so the compiler warns on each of these: Quake-trained
/// authors write them out of habit, and without a `player_spawn` the map
/// starts in the free-fly camera.
pub const QUAKE_PLAYER_START_CLASSNAMES: &[&str] = &[
    "info_player_start",
    "info_player_start2",
    "info_player_deathmatch",
    "info_player_coop",
];

pub fn is_quake_player_start_classname(classname: &str) -> bool {
    QUAKE_PLAYER_START_CLASSNAMES.contains(&classname)
}

/// Matches every `func_group` classname: TrenchBroom groups, layers and
/// authored `func_group` brush entities alike. In the Quake-family adapter none
/// is a runtime entity: their brushes participate in the static world exactly
/// as if they had remained under `worldspawn`.
pub fn is_editor_group_classname(classname: &str) -> bool {
    classname == "func_group"
}

/// Whether a `func_group` is a TrenchBroom group or layer rather than an
/// authored brush entity, from its `_tb_type` value. TrenchBroom keeps only
/// its own keys on such a container when it saves.
pub fn is_trenchbroom_container(tb_type: Option<&str>) -> bool {
    tb_type.is_some_and(|value| !value.trim().is_empty())
}

/// Map-tooling markers: a `map_region` brush entity names a region and a
/// `map_note` point entity carries a note. Both are source vocabulary for
/// tools that read the `.map`; the compiler drops them here, so no shared
/// stage, PRL section or runtime entity sees one.
const MAP_MARKER_CLASSNAMES: &[&str] = &["map_region", "map_note"];

pub fn is_map_marker_classname(classname: &str) -> bool {
    MAP_MARKER_CLASSNAMES.contains(&classname)
}

/// Diagnostic name for a point entity, in the `.map` vocabulary a mapper
/// searches for in the editor: entity index in file order, classname, and
/// the origin string exactly as authored. Shared stages print it verbatim.
pub(crate) fn entity_source_label(
    entity_index: usize,
    classname: &str,
    authored_origin: &str,
) -> String {
    format!("entity {entity_index} '{classname}' at origin \"{authored_origin}\"")
}

/// An engine position (metres, Y-up) in map units (Quake units, Z-up): the
/// inverse of the parse's swizzle and scale. The leak report leaves the
/// compiler in the author's units through it.
pub(crate) fn engine_to_map_units(engine: DVec3, format: crate::map_format::MapFormat) -> DVec3 {
    DVec3::new(-engine.z, -engine.x, engine.y) / format.units_to_meters()
}

/// A position in map units as the parse places one: swizzled to Y-up and
/// scaled to metres.
pub(crate) fn map_units_to_engine(units: DVec3, format: crate::map_format::MapFormat) -> DVec3 {
    crate::parse::quake_to_engine(units) * format.units_to_meters()
}

/// Reserved KVP keys stripped from the generic map-entity property bag at
/// compile time. `classname`, `origin`, and `_tags` are handled as dedicated
/// `MapEntityRecord` fields. Quake angle keys (`angle`, `angles`, `mangle`)
/// are converted to engine-convention Euler radians and stored in the
/// `angles` field — scripts see only engine convention, never raw Quake KVPs.
pub const RESERVED_MAP_ENTITY_KEYS: &[&str] =
    &["classname", "origin", "_tags", "angle", "angles", "mangle"];

/// Editor vocabulary on any entity: TrenchBroom's `_tb_*` bookkeeping, and
/// `label`, the name map tooling gives an entity (the FGD's `MapLabel` base;
/// never the scripting `name`). Every site that drops editor keys asks this,
/// so none reaches a PRL section or a build-cache identity.
pub fn is_editor_key(key: &str) -> bool {
    key.starts_with("_tb_") || key == "label"
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use glam::DVec3;

    use super::*;

    fn props(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn quake_to_engine_angles_absent_returns_zeros() {
        let p = props(&[]);
        assert_eq!(quake_to_engine_angles(&p, "ent"), [0.0; 3]);
    }

    #[test]
    fn quake_to_engine_angles_three_axis_keeps_yaw_sign() {
        let p = props(&[("angles", "10 90 0")]);
        let got = quake_to_engine_angles(&p, "ent");
        assert!((got[0] - 10.0_f32.to_radians()).abs() < 1e-6);
        assert!((got[1] - 90.0_f32.to_radians()).abs() < 1e-6);
        assert_eq!(got[2], 0.0);
    }

    #[test]
    fn quake_to_engine_angles_legacy_yaw_only() {
        let p = props(&[("angle", "180")]);
        let got = quake_to_engine_angles(&p, "ent");
        assert_eq!(got[0], 0.0);
        assert!((got[1] - 180.0_f32.to_radians()).abs() < 1e-6);
        assert_eq!(got[2], 0.0);
    }

    /// Pins entity yaw to Quake's `AngleVectors` (forward = (cos yaw, sin yaw, 0)
    /// at zero pitch) carried through the compiler's axis swizzle, for every
    /// angle key: yaw 90 must face Quake +Y, the direction TrenchBroom draws.
    #[test]
    fn quake_to_engine_angles_yaw_faces_quake_angle_vectors_forward() {
        use glam::{EulerRot, Quat, Vec3};
        for key in ["angle", "angles", "mangle"] {
            for yaw_deg in [0.0f32, 30.0, 90.0, 135.0, 180.0, 270.0, 315.0] {
                let raw = if key == "angle" {
                    format!("{yaw_deg}")
                } else {
                    format!("0 {yaw_deg} 0")
                };
                let got = try_quake_to_engine_angles(&props(&[(key, &raw)])).unwrap();
                let engine_forward =
                    Quat::from_euler(EulerRot::YXZ, got[1], got[0], got[2]) * Vec3::NEG_Z;
                let yaw = f64::from(yaw_deg).to_radians();
                let quake_forward = DVec3::new(yaw.cos(), yaw.sin(), 0.0);
                let expected = crate::parse::quake_to_engine_for_test(quake_forward).as_vec3();
                assert!(
                    engine_forward.abs_diff_eq(expected, 1e-5),
                    "{key} {raw}: engine forward {engine_forward} != swizzled Quake forward {expected}"
                );
            }
        }
        let east = try_quake_to_engine_angles(&props(&[("angle", "90")])).unwrap();
        let forward = Quat::from_euler(EulerRot::YXZ, east[1], east[0], east[2]) * Vec3::NEG_Z;
        // Quake +Y (left of +X forward) is engine -X.
        assert!(forward.abs_diff_eq(Vec3::NEG_X, 1e-6), "{forward}");
    }

    #[test]
    fn try_quake_to_engine_angles_names_the_malformed_key() {
        for (key, raw, needle) in [
            ("angles", "1 2", "'angles' has 2 components"),
            ("mangle", "0 x 0", "'mangle' contains non-numeric"),
            ("angle", "east", "'angle' is not numeric"),
            ("angles", "0 inf 0", "'angles' has non-finite"),
            ("angle", "1e39", "'angle' has non-finite"),
        ] {
            let error = try_quake_to_engine_angles(&props(&[(key, raw)])).unwrap_err();
            assert!(error.contains(needle), "{key} {raw}: {error}");
            assert_eq!(
                quake_to_engine_angles(&props(&[(key, raw)]), "ent"),
                [0.0; 3]
            );
        }
    }

    #[test]
    fn quake_to_engine_angles_legacy_up_sentinel() {
        let p = props(&[("angle", "-1")]);
        let got = quake_to_engine_angles(&p, "ent");
        assert!((got[0] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(got[1], 0.0);
    }

    #[test]
    fn quake_to_engine_angles_legacy_down_sentinel() {
        let p = props(&[("angle", "-2")]);
        let got = quake_to_engine_angles(&p, "ent");
        assert!((got[0] - -std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(got[1], 0.0);
    }

    #[test]
    fn quake_to_engine_angles_malformed_falls_back_to_zero() {
        let p = props(&[("angles", "down by the river")]);
        let got = quake_to_engine_angles(&p, "ent");
        assert_eq!(got, [0.0; 3]);
    }

    #[test]
    fn quake_to_engine_angles_three_axis_takes_precedence_over_angle() {
        let p = props(&[("angle", "180"), ("angles", "0 45 0")]);
        let got = quake_to_engine_angles(&p, "ent");
        // `angles` wins.
        assert!((got[1] - 45.0_f32.to_radians()).abs() < 1e-6);
    }
}
