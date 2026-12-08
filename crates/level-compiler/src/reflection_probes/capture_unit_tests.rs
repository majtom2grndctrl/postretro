// Capture tile unit tests: octahedral mapping, bordering and encoding of the default tile.
// See: context/lib/resource_management.md §5.2

use super::*;
use crate::reflection_probes::reflection_probes_test_fixtures::TILE_INTERIOR;
use postretro_level_format::reflection_probes::REFLECTION_PROBE_TILE_DIMENSION;
use postretro_level_format::octahedral::{
    encode_unquantized_uv, irradiance_interior_texel_direction,
};

/// The capture's texel directions are the SH atlas's: at each texel centre
/// the inverse mapping returns `irradiance_interior_texel_direction`, and
/// every supersample stays inside its own texel.
#[test]
fn capture_directions_follow_the_sh_atlas_mapping() {
    let interior = TILE_INTERIOR as f32;
    for (x, y) in [(0, 0), (5, 77), (62, 63), (63, 62), (125, 125), (100, 3)] {
        let expected = Vec3::from(irradiance_interior_texel_direction(
            x,
            y,
            REFLECTION_PROBE_TILE_DIMENSION,
            REFLECTION_PROBE_TILE_BORDER,
        ));
        let centre =
            octahedral_direction((x as f32 + 0.5) / interior, (y as f32 + 0.5) / interior);
        assert!((centre - expected).length() < 1e-5, "({x}, {y})");
        for [dx, dy] in SUPERSAMPLE_OFFSETS {
            let d = octahedral_direction(
                (x as f32 + 0.5 + dx) / interior,
                (y as f32 + 0.5 + dy) / interior,
            );
            let uv = encode_unquantized_uv(d.x, d.y, d.z);
            assert_eq!((uv[0] * interior) as u32, x, "({x}, {y}) sample {dx},{dy}");
            assert_eq!((uv[1] * interior) as u32, y, "({x}, {y}) sample {dx},{dy}");
        }
    }
}

#[test]
fn tile_borders_copy_their_wrapped_interior_sources() {
    let rows: Vec<Vec<Vec3>> = (0..TILE_INTERIOR)
        .map(|y| {
            (0..TILE_INTERIOR)
                .map(|x| Vec3::new(x as f32, y as f32, 1.0))
                .collect()
        })
        .collect();
    let rows: Vec<&[Vec3]> = rows.iter().map(Vec::as_slice).collect();
    let rgba = bordered_rgba_at(&rows, REFLECTION_PROBE_TILE_DIMENSION);
    let dimension = REFLECTION_PROBE_TILE_DIMENSION;
    let at = |x: u32, y: u32| {
        let i = ((y * dimension + x) * 4) as usize;
        [rgba[i], rgba[i + 1]]
    };
    // Interior texel (ix, iy) sits at (ix + 1, iy + 1).
    assert_eq!(at(1, 1), [0.0, 0.0]);
    assert_eq!(at(126, 126), [125.0, 125.0]);
    // An edge border mirrors its own edge; a corner takes the diagonal.
    assert_eq!(at(0, 10), [0.0, 116.0]);
    assert_eq!(at(127, 10), [125.0, 116.0]);
    assert_eq!(at(10, 0), [116.0, 0.0]);
    assert_eq!(at(0, 0), [125.0, 125.0]);
    assert_eq!(rgba.len(), (dimension * dimension * 4) as usize);
    assert_eq!(
        encode_tile(&rows).len(),
        (dimension / 4 * dimension / 4 * 16) as usize
    );

    // The distance tile borders by the same rule, as little-endian f16.
    let distance_rows: Vec<Vec<f32>> = (0..TILE_INTERIOR)
        .map(|y| (0..TILE_INTERIOR).map(|x| (y * 200 + x) as f32).collect())
        .collect();
    let distance_rows: Vec<&[f32]> = distance_rows.iter().map(Vec::as_slice).collect();
    let bytes = encode_distance_tile(&distance_rows);
    assert_eq!(bytes.len(), (dimension * dimension * 2) as usize);
    let at = |x: u32, y: u32| {
        let i = ((y * dimension + x) * 2) as usize;
        u16::from_le_bytes([bytes[i], bytes[i + 1]])
    };
    let f16 = |value: f32| f32_to_f16_bits(value);
    assert_eq!(at(1, 1), f16(0.0));
    assert_eq!(at(0, 10), f16(116.0 * 200.0));
    assert_eq!(at(0, 3), f16(123.0 * 200.0));
    assert_eq!(at(10, 0), f16(116.0));
    assert_eq!(at(0, 0), at(126, 126));
}

#[test]
fn inverse_l1_distance_is_the_reciprocal_l1_length_of_the_hit_offset() {
    let direction = Vec3::new(0.6, -0.8, 0.0);
    // Hit 2 m along: offset (1.2, -1.6, 0), L1 2.8.
    let w = inverse_l1_distance(Some(2.0), direction);
    assert!((w - 1.0 / 2.8).abs() < 1e-6, "{w}");
    assert_eq!(inverse_l1_distance(None, direction), 0.0);
    // A hit on the capture point stays finite in f16.
    assert_eq!(inverse_l1_distance(Some(0.0), direction), 65504.0);
}
