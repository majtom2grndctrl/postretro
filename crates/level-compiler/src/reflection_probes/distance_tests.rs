// Distance tile and capture-visibility tests: the stored inverse L1 hit distance per texel, the miss encoding (0 = nothing hit), and the hidden-water warning.
// See: context/lib/resource_management.md §5 · rendering_pipeline.md §7.3a

use crate::reflection_probes::reflection_probes_test_fixtures::TILE_INTERIOR;
use glam::Vec3;
use log::Level as LogLevel;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::f32_to_f16_bits;
use postretro_level_format::octahedral::{
    irradiance_interior_texel_direction, irradiance_tile_source_texel, irradiance_tile_texel_coord,
};
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_TILE_BORDER, REFLECTION_PROBE_TILE_DIMENSION, ReflectionProbeClass,
    ReflectionProbesSection,
};
use postretro_test_log_capture::LogCapture;

use super::capture::{
    F16_MIN_POSITIVE, SUPERSAMPLE_OFFSETS, distance_bits, encode_distance_tile,
    inverse_l1_distance, octahedral_direction,
};
use super::capture_visibility::{
    CAPTURE_SHADOW_MARGIN, CAPTURE_SHADOW_PLANE_DEPTH, DistanceTile, warn_hidden_reflectors,
};
use super::facing::Facing;
use super::placement::PlacedProbe;
use super::reflection_probes_test_fixtures::{
    GeometryBuilder, fluid_volume, rect, up_rect, volumes,
};
use super::tests::{
    CEILING, LitFloorRoom, bake, lit_floor_room, lit_floor_room_with, pool, probe_key_of,
    tile_texel, uniform_block, with_inputs,
};
use crate::bc6h::f16_bits_to_f32;
use crate::map_data::MapReflectionVolume;
use crate::ray_traversal::set_sky_faces;

/// The capture point of [`pool`]'s probe.
const CAPTURE: Vec3 = Vec3::new(0.0, 0.502, 0.0);

/// Decoded distance texel `(x, y)` of water tile `layer`, border included.
fn distance_texel(section: &ReflectionProbesSection, layer: usize, x: u32, y: u32) -> f32 {
    let at = ((y * section.water.tile_dimension + x) * 2) as usize;
    let tile = section.distance_tile(ReflectionProbeClass::Water, layer);
    f16_bits_to_f32(u16::from_le_bytes([tile[at], tile[at + 1]]))
}

/// `1 / |hit − CAPTURE|₁` along unit `direction` in [`lit_floor_room`]'s
/// 6 × 3 × 6 m box, or 0 when the ray leaves through the top: `open_top`
/// drops the ceiling, and the walls end at 3 m.
fn room_inverse_l1(direction: Vec3, open_top: bool) -> f32 {
    let (lo, hi) = (Vec3::new(-3.0, 0.0, -3.0), Vec3::new(3.0, 3.0, 3.0));
    let mut t = f32::INFINITY;
    for axis in 0..3 {
        let d = direction[axis];
        if d == 0.0 || (open_top && axis == 1 && d > 0.0) {
            continue;
        }
        let bound = if d > 0.0 { hi[axis] } else { lo[axis] };
        t = t.min((bound - CAPTURE[axis]) / d);
    }
    // With the top open, a wall hit above the walls' 3 m top is a miss.
    if !t.is_finite() || (open_top && (CAPTURE + direction * t).y > hi.y) {
        return 0.0;
    }
    1.0 / (t * direction.abs().element_sum())
}

/// Whether some supersample of interior texel `(x, y)` leaves through the
/// open top crossing a wall's plane within 2τ above the wall's 3 m top edge,
/// where the tracer's tolerance may count it a hit on the wall.
fn grazes_a_wall_top(x: u32, y: u32) -> bool {
    let interior = TILE_INTERIOR as f32;
    let reach = 2.0 * crate::ray_traversal::TRACER_TOLERANCE_METERS;
    SUPERSAMPLE_OFFSETS.iter().any(|[dx, dy]| {
        let d = octahedral_direction(
            (x as f32 + 0.5 + dx) / interior,
            (y as f32 + 0.5 + dy) / interior,
        );
        [0, 2].into_iter().any(|axis| {
            if d[axis] == 0.0 {
                return false;
            }
            let wall = 3.0f32.copysign(d[axis]);
            let crossing = CAPTURE + d * ((wall - CAPTURE[axis]) / d[axis]);
            crossing.y > 3.0 && crossing.y <= 3.0 + reach
        })
    })
}

/// The capture's analytic value for interior texel `(x, y)`: the mean over
/// its supersamples.
fn analytic_texel(x: u32, y: u32, open_top: bool) -> f32 {
    let interior = TILE_INTERIOR as f32;
    SUPERSAMPLE_OFFSETS
        .iter()
        .map(|[dx, dy]| {
            let d = octahedral_direction(
                (x as f32 + 0.5 + dx) / interior,
                (y as f32 + 0.5 + dy) / interior,
            );
            room_inverse_l1(d, open_top)
        })
        .sum::<f32>()
        / SUPERSAMPLE_OFFSETS.len() as f32
}

// Acceptance A1: in a box room every texel reads the mean of
// 1/|wall − capture point|₁ over its supersamples within f16 rounding, and
// the texel toward each wall reads that wall's distance.
#[test]
fn distance_tile_reads_the_inverse_l1_distance_to_each_wall_of_a_box_room() {
    let section = bake(&lit_floor_room([255, 255, 255, 255]), &pool()).unwrap();
    for y in 0..TILE_INTERIOR {
        for x in 0..TILE_INTERIOR {
            let stored = distance_texel(&section, 0, x + 1, y + 1);
            let expected = analytic_texel(x, y, false);
            // f16 keeps 11 significant bits: half an ulp is 2⁻¹¹ relative.
            assert!(
                (stored - expected).abs() <= expected * 1.0e-3,
                "texel ({x}, {y}): stored {stored}, expected {expected}"
            );
        }
    }
    // Toward each wall, at the texel nearest its axis: the wall's distance
    // from (0, 0.502, 0), within the texel's angular width.
    for (axis, distance) in [
        (Vec3::X, 3.0),
        (Vec3::NEG_X, 3.0),
        (Vec3::Z, 3.0),
        (Vec3::NEG_Z, 3.0),
        (Vec3::Y, 3.0 - 0.502),
        (Vec3::NEG_Y, 0.502),
    ] {
        let [u, v] = irradiance_tile_texel_coord(
            (axis + Vec3::splat(1.0e-3)).normalize().to_array(),
            section.water.tile_dimension,
            section.tile_border,
        );
        let stored = distance_texel(&section, 0, u as u32, v as u32);
        let expected = 1.0 / distance;
        assert!(
            (stored - expected).abs() <= expected * 0.05,
            "toward {axis}: stored {stored}, expected about {expected}"
        );
    }
}

// Acceptance A1: a ray that hits nothing stores 0. The ceiling is wound away
// from the room, so the capture culls it as the world pass culls back faces
// and every ray leaving through the top hits nothing.
#[test]
fn distance_tile_stores_zero_where_the_capture_hits_nothing() {
    let mut room = lit_floor_room([255, 255, 255, 255]);
    let ceiling = CEILING * 6;
    for triangle in room.geometry.geometry.indices[ceiling..ceiling + 6].chunks_mut(3) {
        triangle.swap(1, 2);
    }
    let section = bake(&room, &pool()).unwrap();
    let mut misses = 0;
    for y in 0..TILE_INTERIOR {
        for x in 0..TILE_INTERIOR {
            if analytic_texel(x, y, true) == 0.0 && !grazes_a_wall_top(x, y) {
                assert_eq!(distance_texel(&section, 0, x + 1, y + 1), 0.0, "({x}, {y})");
                misses += 1;
            }
        }
    }
    assert!(misses > 100, "only {misses} texels see the open top");
    // Straight up is open sky; straight down still reads the floor.
    let [u, v] = irradiance_tile_texel_coord(
        [1.0e-3, 1.0, 1.0e-3],
        REFLECTION_PROBE_TILE_DIMENSION,
        REFLECTION_PROBE_TILE_BORDER,
    );
    assert_eq!(distance_texel(&section, 0, u as u32, v as u32), 0.0);
    let [u, v] = irradiance_tile_texel_coord(
        [1.0e-3, -1.0, 1.0e-3],
        REFLECTION_PROBE_TILE_DIMENSION,
        REFLECTION_PROBE_TILE_BORDER,
    );
    assert!(distance_texel(&section, 0, u as u32, v as u32) > 1.9);
}

// A face that shows a sky ends a capture's ray as a miss does: distance 0 and
// black, however bright the wall it would otherwise be. Its key tells the two
// apart, so a warm build re-captures.
#[test]
fn a_ray_that_ends_on_a_sky_face_stores_a_misss_distance_and_black() {
    let mut room = lit_floor_room([255, 255, 255, 255]);
    room.lightmap.blocks[1] = uniform_block(8, 8, 1.0);
    let key = |room: &LitFloorRoom| with_inputs(room, &pool(), probe_key_of);
    let wall = bake(&room, &pool()).unwrap();
    let wall_key = key(&room);
    let up = Vec3::new(1.0e-3, 1.0, 1.0e-3);
    assert!(tile_texel(&wall, 0, up).x > 0.0, "a lit ceiling is seen");

    let shows: Vec<bool> = (0..6).map(|face| face == CEILING).collect();
    room.geometry.stamp_sky_ids(&shows);
    set_sky_faces(&mut room.geometry, shows);
    let sky = bake(&room, &pool()).unwrap();
    assert_eq!(tile_texel(&sky, 0, up), Vec3::ZERO);
    let (mut ends, mut walls) = (0, 0);
    for y in 0..TILE_INTERIOR {
        for x in 0..TILE_INTERIOR {
            let stored = distance_texel(&sky, 0, x + 1, y + 1);
            let expected = analytic_texel(x, y, true);
            if grazes_a_wall_top(x, y) {
                continue;
            }
            if expected == 0.0 {
                assert_eq!(stored, 0.0, "({x}, {y})");
                ends += 1;
            } else {
                assert!(stored > 0.0, "({x}, {y}) meets a wall or the floor");
                walls += 1;
            }
        }
    }
    assert!(
        ends > 100 && walls > 100,
        "{ends} at the sky, {walls} short of it"
    );
    assert_ne!(key(&room), wall_key);
}

// Acceptance A1, row 16: border texels follow the colour tile's rule, each a
// bit-exact copy of its wrapped interior source.
#[test]
fn distance_tile_borders_copy_their_wrapped_interior_sources() {
    let section = bake(&lit_floor_room([255, 255, 255, 255]), &pool()).unwrap();
    let dimension = section.water.tile_dimension;
    let tile = section.distance_tile(ReflectionProbeClass::Water, 0);
    let bits = |x: u32, y: u32| {
        let at = ((y * dimension + x) * 2) as usize;
        [tile[at], tile[at + 1]]
    };
    let mut borders = 0;
    for y in 0..dimension {
        for x in 0..dimension {
            if x != 0 && y != 0 && x != dimension - 1 && y != dimension - 1 {
                continue;
            }
            let [ix, iy] = irradiance_tile_source_texel(x, y, dimension, section.tile_border);
            assert_eq!(bits(x, y), bits(ix + 1, iy + 1), "border ({x}, {y})");
            borders += 1;
        }
    }
    assert_eq!(borders, 4 * dimension - 4);
}

// --- Capture-visibility warning ----------------------------------------------

/// An L-shaped pool at 0.5 m in [`lit_floor_room`]: a narrow west leg
/// (x −2.8..−2, z −2.8..0.6) turning into a wide north leg (z 0.6..2.8),
/// 2.72 m² and 12.32 m².
fn l_pool() -> EnvironmentVolumesSection {
    volumes(vec![fluid_volume(
        5,
        &[
            up_rect(-2.8, -2.8, -2.0, 0.6, 0.5),
            up_rect(-2.8, 0.6, 2.8, 2.8, 0.5),
        ],
    )])
}

/// One authored box over the whole L, its capture point moved into the
/// south end of the west leg, (−2.4, −2.4): the faces' area centroid
/// (−0.434, 1.194) plus the offset.
fn l_pool_box() -> MapReflectionVolume {
    MapReflectionVolume {
        source_entity: 6,
        source_label: "entity 6 'reflection_volume'".to_string(),
        min: [-2.9, 0.4, -2.9],
        max: [2.9, 2.9, 2.9],
        capture_offset: Some([-1.966, -3.594]),
    }
}

/// A full-height wall from the east wall to x −2, between the legs.
fn dividing_wall(builder: &mut GeometryBuilder) {
    let (lo, hi) = (Vec3::new(-2.0, 0.0, -0.25), Vec3::new(3.0, 3.0, 0.25));
    for (normal, axis, value) in [
        (Vec3::NEG_X, 0, lo.x),
        (Vec3::NEG_Z, 2, lo.z),
        (Vec3::Z, 2, hi.z),
    ] {
        builder.push_face(normal, &rect(lo, hi, axis, value), 1, lo, 0, [[0.0; 2]; 4]);
    }
}

// Acceptance A2: the dividing wall hides most of the north leg from a
// capture point in the west leg (about a third of the water seen), so the
// probe warns, naming itself and its source entity, and the remedy its
// source can take: an authored box moves its point or splits; a derived
// probe's fluid entity has no `_capture_offset`, so its hidden water needs a
// box of its own. The same L without the wall, and the plain pool, warn
// nothing.
#[test]
fn a_capture_point_that_sees_under_half_its_water_warns() {
    let warning = "probe 0 of entity 6: its capture point";
    let mut room = lit_floor_room_with([255, 255, 255, 255], dividing_wall);
    room.extras.authored = vec![l_pool_box()];
    let logs = LogCapture::start();
    let section = bake(&room, &l_pool()).unwrap();
    assert_eq!(section.probes.len(), 1);
    let point = Vec3::from(section.probes[0].capture_point);
    assert!(
        (point - Vec3::new(-2.4, 0.502, -2.4)).length() < 1e-3,
        "{point}"
    );
    logs.assert_logged_once(LogLevel::Warn, warning);
    let message = logs
        .records()
        .into_iter()
        .find(|r| r.message.contains(warning))
        .unwrap()
        .message;
    let percent: f64 = message
        .split(" sees ")
        .nth(1)
        .and_then(|rest| rest.split('%').next())
        .and_then(|n| n.parse().ok())
        .expect("the warning names the fraction seen");
    assert!((20.0..45.0).contains(&percent), "{message}");
    assert!(
        message.contains("move the point with `_capture_offset`, or split the box"),
        "{message}"
    );
    logs.assert_not_logged(LogLevel::Warn, "bound the hidden water");

    // The same capture as a derived probe of the fluid entity.
    logs.clear();
    let record = &section.probes[0];
    let derived = PlacedProbe {
        source_entity: 5,
        authored: false,
        box_min: record.box_min,
        box_max: record.box_max,
        capture_point: record.capture_point,
        facing: Facing::Up,
        bound_area: 0.0,
        world_faces: Vec::new(),
        fluid_faces: section
            .fluid_bindings
            .iter()
            .map(|b| (b.volume, b.face))
            .collect(),
    };
    warn_hidden_reflectors(&section, &[derived], &l_pool(), &[]);
    logs.assert_logged_once(LogLevel::Warn, "probe 0 of entity 5: its capture point");
    logs.assert_logged_once(
        LogLevel::Warn,
        "bound the hidden water with its own reflection_volume",
    );
    logs.assert_not_logged(LogLevel::Warn, "_capture_offset");

    logs.clear();
    let mut open = lit_floor_room([255, 255, 255, 255]);
    open.extras.authored = vec![l_pool_box()];
    assert!(bake(&open, &l_pool()).is_some());
    assert!(bake(&lit_floor_room([255, 255, 255, 255]), &pool()).is_some());
    logs.assert_not_logged(LogLevel::Warn, "of the water it binds");
}

// --- Miss encoding (0 = nothing hit) ----------------------------------------------------------

// Acceptance A7: a finite hit at any in-level distance stores a non-zero
// distance, a texel only one supersample of which hit at 40 km included; a
// miss stores 0, so a later sky term can fill exactly what the capture missed.
#[test]
fn a_finite_hit_at_any_distance_stores_non_zero_and_a_miss_stores_zero() {
    assert_eq!(distance_bits(0.0), 0);
    let one_far_hit = inverse_l1_distance(Some(40_000.0), Vec3::ONE.normalize())
        / SUPERSAMPLE_OFFSETS.len() as f32;
    for w in [1.0e-12, 1.0e-9, F16_MIN_POSITIVE, one_far_hit, 3.0e-5, 0.5] {
        let bits = distance_bits(w);
        assert_ne!(bits, 0, "{w}");
        assert!(f16_bits_to_f32(bits) > 0.0, "{w}");
    }
    // Through the tile encoder: a texel holding a vanishing mean keeps it,
    // and its missed neighbour stays 0.
    let mut rows = vec![vec![0.0f32; TILE_INTERIOR as usize]; TILE_INTERIOR as usize];
    rows[10][20] = 1.0e-10;
    let rows: Vec<&[f32]> = rows.iter().map(Vec::as_slice).collect();
    let bytes = encode_distance_tile(&rows);
    let texel = |x: u32, y: u32| {
        let at = ((y * REFLECTION_PROBE_TILE_DIMENSION + x) * 2) as usize;
        f16_bits_to_f32(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
    };
    let border = REFLECTION_PROBE_TILE_BORDER;
    assert!(texel(20 + border, 10 + border) > 0.0);
    assert_eq!(texel(21 + border, 10 + border), 0.0);
}

// --- Sight in the shader's units ---------------------------------------------

/// A distance tile storing `w(direction)` at every texel, border included.
fn tile_of(w: impl Fn(Vec3) -> f32) -> DistanceTile {
    DistanceTile::from_bytes(
        REFLECTION_PROBE_TILE_DIMENSION,
        REFLECTION_PROBE_TILE_BORDER,
        &tile_bytes_of(w),
    )
}

/// [`tile_of`]'s payload: little-endian f16 per texel, as id 54 stores it.
fn tile_bytes_of(w: impl Fn(Vec3) -> f32) -> Vec<u8> {
    let dimension = REFLECTION_PROBE_TILE_DIMENSION;
    let border = REFLECTION_PROBE_TILE_BORDER;
    let mut bytes = Vec::new();
    for y in 0..dimension {
        for x in 0..dimension {
            let [ix, iy] = irradiance_tile_source_texel(x, y, dimension, border);
            let d = Vec3::from(irradiance_interior_texel_direction(
                ix, iy, dimension, border,
            ));
            bytes.extend_from_slice(&f32_to_f16_bits(w(d)).to_le_bytes());
        }
    }
    bytes
}

/// A point at L1 distance `l1` from the origin, `degrees` above +X.
fn at(l1: f32, degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let d = Vec3::new(cos, sin, 0.0);
    d * (l1 / d.abs().element_sum())
}

// The capture-visibility warning's depth margin is the fluid shader's
// capture-shadow κ, so its seen water is the water that draws a probe term.
#[test]
fn capture_shadow_margin_matches_the_fluid_shaders() {
    use postretro_render_cpu::fluid_surface::reflection_search::FLUID_REFLECTION_SHADOW_MARGIN;
    assert_eq!(CAPTURE_SHADOW_MARGIN, FLUID_REFLECTION_SHADOW_MARGIN);
}

// A glossy fragment deeper than δ behind the capture point's plane tests its
// capture shadow from its true position too, as the overlay's search does,
// so the warning's δ is the overlay's.
#[test]
fn capture_shadow_plane_depth_matches_the_overlays() {
    use postretro_render_cpu::fluid_surface::reflection_search_about::FLUID_REFLECTION_SHADOW_PLANE_DEPTH;
    assert_eq!(
        CAPTURE_SHADOW_PLANE_DEPTH,
        FLUID_REFLECTION_SHADOW_PLANE_DEPTH
    );
}

// Sight means "the shader draws a probe term": h < κ, not h < 0. Water a
// little behind the stored surface, inside the margin, draws a faded term
// and is seen; water past the margin draws none.
#[test]
fn sight_holds_inside_the_capture_shadow_margin_and_fails_past_it() {
    // A surface at L1 2 in every direction: h = l1 / 2 − 1.
    let shell = tile_of(|_| 0.5);
    let seen = |l1: f32| shell.sees(Vec3::ZERO, at(l1, 20.0), &Facing::Up);
    assert!(seen(1.9), "in front of the surface");
    assert!(seen(2.0 * (1.0 + 0.5 * CAPTURE_SHADOW_MARGIN)), "h = κ/2");
    assert!(!seen(2.0 * (1.0 + 2.0 * CAPTURE_SHADOW_MARGIN)), "h = 2κ");
    // A capture that stored no surface sees everything.
    let sky = tile_of(|_| 0.0);
    assert!(sky.sees(Vec3::ZERO, at(40.0, 10.0), &Facing::Up));
}

// --- Two floor heights under one probe -----------------------------------------

/// The two-height room's capture point: 2 mm over the platform's centre.
const PLATFORM_CAPTURE: Vec3 = Vec3::new(-2.0, 0.502, 0.0);

/// `1 / |hit − PLATFORM_CAPTURE|₁` along unit `direction` in a 6 × 3 × 6 m
/// room whose west third is a platform 0.5 m high and the rest a floor at 0,
/// both bound to one probe and so absent from its capture, as a probe's
/// bound planes are. A low wall 0.4 m high crosses the lower floor just east
/// of the platform, below the capture point's height: seen over the capture
/// point's plane it hides nothing, seen from the capture point it hides the
/// lower floor behind it. 0 where the ray hits nothing.
fn two_height_room_inverse_l1(direction: Vec3) -> f32 {
    let boxes: [(Vec3, Vec3); 6] = [
        (Vec3::new(-3.5, -0.5, -3.5), Vec3::new(-3.0, 3.5, 3.5)),
        (Vec3::new(3.0, -0.5, -3.5), Vec3::new(3.5, 3.5, 3.5)),
        (Vec3::new(-3.5, -0.5, -3.5), Vec3::new(3.5, 3.5, -3.0)),
        (Vec3::new(-3.5, -0.5, 3.0), Vec3::new(3.5, 3.5, 3.5)),
        (Vec3::new(-3.5, 3.0, -3.5), Vec3::new(3.5, 3.5, 3.5)),
        (Vec3::new(-0.8, 0.0, -3.0), Vec3::new(-0.6, 0.4, 3.0)),
    ];
    let origin = PLATFORM_CAPTURE;
    let mut nearest = f32::INFINITY;
    for (lo, hi) in boxes {
        let (mut t_near, mut t_far) = (f32::NEG_INFINITY, f32::INFINITY);
        let mut missed = false;
        for axis in 0..3 {
            let (o, d) = (origin[axis], direction[axis]);
            if d == 0.0 {
                missed |= o < lo[axis] || o > hi[axis];
                continue;
            }
            let (a, b) = ((lo[axis] - o) / d, (hi[axis] - o) / d);
            t_near = t_near.max(a.min(b));
            t_far = t_far.min(a.max(b));
        }
        if !missed && t_near <= t_far && t_near > 0.0 {
            nearest = nearest.min(t_near);
        }
    }
    if nearest.is_finite() {
        1.0 / (nearest * direction.abs().element_sum())
    } else {
        0.0
    }
}

/// A horizontal quad at height `y`, wound to face up.
fn up_quad(x0: f64, z0: f64, x1: f64, z1: f64, y: f64) -> Vec<glam::DVec3> {
    use glam::DVec3;
    vec![
        DVec3::new(x0, y, z0),
        DVec3::new(x0, y, z1),
        DVec3::new(x1, y, z1),
        DVec3::new(x1, y, z0),
    ]
}

// One probe binding glossy floors at two heights, captured over the higher:
// the overlay tests a lower-floor fragment's capture shadow from its true
// position, so the low wall the capture point sees between them withholds
// the term behind it, and the warning counts that floor as unseen: about a
// third of the bound area is seen, and the probe warns. Water over the same
// two planes keeps the fluid shader's test, read over the capture point's
// plane, which looks over the wall: it sees nearly all and warns nothing.
#[test]
fn a_glossy_probe_over_two_heights_counts_the_lower_floor_a_blocker_hides() {
    use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
    use postretro_level_format::reflection_probes::{
        REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        ReflectionProbeClassTiles, ReflectionProbeLightShare, ReflectionProbeRecord,
        ReflectionProbeRelation,
    };

    use super::placement::{FaceGeometry, ReflectorFace, ReflectorSource};

    let (box_min, box_max) = ([-3.0, 0.0, -3.0], [3.0, 3.0, 3.0]);
    // One distance tile at the authored edge in each class: the warning reads
    // the water tile for water and the world-face tile for glossy faces, at
    // whatever edge the class carries.
    let class = || ReflectionProbeClassTiles {
        tile_dimension: REFLECTION_PROBE_TILE_DIMENSION,
        colour_mip_count: 1,
        colour: Vec::new(),
        distances: tile_bytes_of(two_height_room_inverse_l1),
    };
    let section = ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_RGBA16F,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: class(),
        world: class(),
        water_pool_bound: 0,
        world_pool_bound: 0,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: vec![ReflectionProbeRecord {
            source_entity: 7,
            box_min,
            box_max,
            capture_point: PLATFORM_CAPTURE.to_array(),
            water_tile: 0,
            world_tile: 0,
            lights: [ReflectionProbeLightShare::UNUSED; 4],
        }],
        fluid_bindings: Vec::new(),
        world_bindings: Vec::new(),
        relation: ReflectionProbeRelation::default(),
    };
    let probe = |fluid_faces: Vec<(u32, u32)>, world_faces: Vec<u32>| PlacedProbe {
        source_entity: 7,
        authored: true,
        box_min,
        box_max,
        capture_point: PLATFORM_CAPTURE.to_array(),
        facing: Facing::Up,
        bound_area: 36.0,
        fluid_faces,
        world_faces,
    };
    let platform = up_quad(-3.0, -3.0, -1.0, 3.0, 0.5);
    let lower = up_quad(-1.0, -3.0, 3.0, 3.0, 0.0);
    let world_faces: Vec<ReflectorFace> = [&platform, &lower]
        .into_iter()
        .enumerate()
        .map(|(face, points)| {
            ReflectorFace::new(
                ReflectorSource::World { face: face as u32 },
                FaceGeometry::from_polygon(points).expect("a quad has area"),
                Facing::Up,
                points,
            )
        })
        .collect();

    let warning = "probe 0 of entity 7: its capture point";
    let logs = LogCapture::start();
    warn_hidden_reflectors(
        &section,
        &[probe(Vec::new(), vec![0, 1])],
        &volumes(Vec::new()),
        &world_faces,
    );
    logs.assert_logged_once(LogLevel::Warn, warning);
    let message = logs
        .records()
        .into_iter()
        .find(|r| r.message.contains(warning))
        .unwrap()
        .message;
    assert!(
        message.contains("of the glossy floor it binds"),
        "{message}"
    );
    let percent: f64 = message
        .split(" sees ")
        .nth(1)
        .and_then(|rest| rest.split('%').next())
        .and_then(|n| n.parse().ok())
        .expect("the warning names the fraction seen");
    assert!((25.0..50.0).contains(&percent), "{message}");

    logs.clear();
    let to_array = |points: &[glam::DVec3]| -> Vec<[f32; 3]> {
        points.iter().map(|p| p.as_vec3().to_array()).collect()
    };
    let pools = volumes(vec![fluid_volume(
        5,
        &[to_array(&platform[..]), to_array(&lower[..])],
    )]);
    warn_hidden_reflectors(
        &section,
        &[probe(vec![(0, 0), (0, 1)], Vec::new())],
        &pools,
        &[],
    );
    logs.assert_not_logged(LogLevel::Warn, warning);
}
