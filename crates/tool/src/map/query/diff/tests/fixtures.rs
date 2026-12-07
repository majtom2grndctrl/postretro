//! Map builders for the `diff` pins, in the layout TrenchBroom writes.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use crate::map::test_maps::{self, plain};

pub(crate) use crate::map::test_maps::map;

pub(crate) fn ent(keys: &[(&str, &str)], brushes: &[String]) -> String {
    test_maps::entity(0, keys, brushes)
}

pub(crate) fn ws(brushes: &[String]) -> String {
    test_maps::worldspawn(brushes)
}

pub(crate) fn ws_keys(keys: &[(&str, &str)], brushes: &[String]) -> String {
    let mut all = vec![("classname", "worldspawn")];
    all.extend_from_slice(keys);
    ent(&all, brushes)
}

fn origin_text(at: [f64; 3]) -> String {
    format!("{} {} {}", at[0], at[1], at[2])
}

pub(crate) fn light(at: [f64; 3], keys: &[(&str, &str)]) -> String {
    let origin = origin_text(at);
    let mut all = vec![("classname", "light"), ("origin", origin.as_str())];
    all.extend_from_slice(keys);
    ent(&all, &[])
}

pub(crate) fn block(min: [f64; 3], max: [f64; 3]) -> String {
    plain(min, max)
}

/// A cube of `side` at `at`.
pub(crate) fn cube(at: [f64; 3], side: f64) -> String {
    plain(at, [at[0] + side, at[1] + side, at[2] + side])
}

pub(crate) fn group(id: &str, name: &str, extra: &[(&str, &str)], brushes: &[String]) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    ent(&keys, brushes)
}

pub(crate) fn layer(id: &str, name: &str, brushes: &[String]) -> String {
    ent(
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_layer"),
            ("_tb_name", name),
            ("_tb_id", id),
        ],
        brushes,
    )
}

/// Texture axes per face of a box, in face order -x, -y, -z, +z, +y, +x,
/// as TrenchBroom writes Valve 220 for axis-aligned faces.
const AXES: [[DVec3; 2]; 6] = [
    [DVec3::NEG_Y, DVec3::NEG_Z],
    [DVec3::X, DVec3::NEG_Z],
    [DVec3::NEG_X, DVec3::NEG_Y],
    [DVec3::X, DVec3::NEG_Y],
    [DVec3::NEG_X, DVec3::NEG_Z],
    [DVec3::Y, DVec3::NEG_Z],
];

fn point(value: DVec3) -> String {
    format!("( {} {} {} )", value.x, value.y, value.z)
}

fn axis(value: DVec3) -> String {
    format!("{} {} {}", value.x, value.y, value.z)
}

/// A box's face lines with the given offsets and u scale per face, in
/// Valve 220 or Standard. Standard leaves the axes to the face normal,
/// which for an axial box gives the same axes as [`AXES`] up to sign on the
/// side walls; offsets then shift along those.
pub(crate) fn textured_box(
    min: [f64; 3],
    max: [f64; 3],
    texture: &str,
    offsets: [[f64; 2]; 6],
    scale_u: f64,
    standard: bool,
) -> String {
    let (low, high) = (DVec3::from_array(min), DVec3::from_array(max));
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    let points = [
        [low, low + y, low + z],
        [low, low + z, low + x],
        [low, low + x, low + y],
        [high, high + y, high + x],
        [high, high + x, high + z],
        [high, high + z, high + y],
    ];
    let mut out = String::new();
    for (face, [a, b, c]) in points.iter().enumerate() {
        let [u, v] = AXES[face];
        let [offset_u, offset_v] = offsets[face];
        let surface = if standard {
            format!("{offset_u} {offset_v} 0 {scale_u} 1")
        } else {
            format!(
                "[ {} {offset_u} ] [ {} {offset_v} ] 0 {scale_u} 1",
                axis(u),
                axis(v)
            )
        };
        out.push_str(&format!(
            "{} {} {} {texture} {surface}\n",
            point(*a),
            point(*b),
            point(*c)
        ));
    }
    out
}

/// The offsets TrenchBroom writes on each face of a box moved by `moved`
/// with texture lock on: shifted by the move in texels, wrapped by the
/// texture size toward zero. Standard faces shift along the axes their
/// normals pick.
pub(crate) fn locked_offsets(
    moved: [f64; 3],
    size: [f64; 2],
    scale_u: f64,
    standard: bool,
) -> [[f64; 2]; 6] {
    let moved = DVec3::from_array(moved);
    let normals = [
        DVec3::NEG_X,
        DVec3::NEG_Y,
        DVec3::NEG_Z,
        DVec3::Z,
        DVec3::Y,
        DVec3::X,
    ];
    let mut offsets = [[0.0; 2]; 6];
    for face in 0..6 {
        let [u, v] = if standard {
            crate::map::query::diff::lock::paraxial_axes(normals[face], 0.0)
        } else {
            AXES[face]
        };
        offsets[face] = [
            (-moved.dot(u) / scale_u) % size[0],
            (-moved.dot(v)) % size[1],
        ];
    }
    offsets
}

pub(crate) const NO_OFFSETS: [[f64; 2]; 6] = [[0.0, 0.0]; 6];
