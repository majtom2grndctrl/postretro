// Sunlight through a sky ceiling, read at points by every tracer behind a probe or a chunk list.
// The compile suite reads the baked sections (`tests/sky_sun_compile.rs`).
// See: context/lib/build_pipeline.md §Ray traversal

use glam::Vec3;

use crate::bake_control::BakeControl;
use crate::coloured_bounce_test_fixtures::box_brush_sides;
use crate::fixture_pipeline::{FixturePipeline, load_map};
use crate::map_data::{MapLight, ShadowType};
use crate::ray_traversal::flag_sky_faces;
use crate::sh_bake::{
    BounceVisibility, RaytracingCtx, bake_probe_direct_rgb, bake_probe_indirect_rgb,
    probe_gather_directions,
};
use crate::surface_radiance::{PatchGather, PatchLookup, PatchRadiance, PatchSet};
use crate::texel_footprint::{NO_EMBEDDED_EMITTERS, ProbeEarlyOut};

#[allow(dead_code)] // The compile suite uses the rest.
#[path = "sky_sun_test_fixtures.rs"]
mod room;

use room::{
    ABOVE, BESIDE, COVERED, LOW, OVER_OPEN, OVER_SHADED, POINT_ABOVE, ROOF, Rooms, SUN,
    UNDER_A_ROOM,
};

const UNIT: f32 = 0.0254;
const FAR: f32 = 1.0e3;

/// A map-space point in engine metres.
fn engine([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(-y, z, -x) * UNIT
}

/// `rooms` lit by one light of `classname`. `sky`: whether the ceiling's
/// texture shows a sky.
fn load(rooms: Rooms, classname: &str, sky: bool) -> FixturePipeline {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("room.map");
    std::fs::write(&path, room::map(rooms, "", &room::light(classname, ""))).expect("write map");
    let mut level = load_map(&path);
    assert_eq!(level.lights.len(), 1);
    if sky {
        flag_sky_faces(&mut level.geometry, |name| name == ROOF);
        assert!(!level.geometry.sky.is_empty(), "the ceiling is drawn");
    }
    level
}

fn ctx(level: &FixturePipeline) -> RaytracingCtx<'_> {
    RaytracingCtx {
        bounce_materials: None,
        bvh: &level.bvh,
        primitives: &level.primitives,
        geometry: &level.geometry,
    }
}

/// Whether `light` reaches each point straight, as every bake that asks sees
/// it: a probe's direct term (ids 35, 41, 45) and a chunk list's sample (id 23).
fn direct(level: &FixturePipeline, light: &MapLight, points: &[[f32; 3]]) -> Vec<bool> {
    let ctx = ctx(level);
    points
        .iter()
        .map(|&at| {
            let point = engine(at);
            let agreed = [ProbeEarlyOut::Agreed];
            let probe = bake_probe_direct_rgb(&ctx, point, &[light], &[0], &agreed, 0)[0] > 0.0;
            let chunk = crate::chunk_light_list_bake::segment_clear(
                &level.bvh,
                &level.primitives,
                &level.geometry,
                light,
                point,
            );
            assert_eq!(probe, chunk, "the chunk list and the probe agree at {at:?}");
            probe
        })
        .collect()
}

/// Whether light `light` leaves a surface reaches each point: through the
/// surface patches of the SH base (id 34) and the animated bounce (id 27).
fn bounced(level: &FixturePipeline, light: &MapLight, points: &[[f32; 3]]) -> Vec<bool> {
    let ctx = ctx(level);
    let patches = PatchSet::try_build(&level.geometry).expect("patches");
    let control = BakeControl::unrestricted();
    let radiance =
        PatchRadiance::single_bounce(&ctx, &patches, &[light], &NO_EMBEDDED_EMITTERS, &control);
    let gather = PatchGather::new(&patches, &radiance, PatchLookup::PRODUCTION);
    points
        .iter()
        .map(|&at| {
            let point = engine(at);
            let base = probe_gather_directions()
                .iter()
                .any(|&dir| gather.sample(&ctx, point, dir, FAR).0 != Vec3::ZERO);
            let one_sample = BounceVisibility::OneSample;
            let delta = bake_probe_indirect_rgb(&ctx, point, light, 0, 0, one_sample)[0] > 0.0;
            assert_eq!(base, delta, "the base and the delta agree at {at:?}");
            base
        })
        .collect()
}

const HERE: [[f32; 3]; 3] = [OVER_OPEN, OVER_SHADED, BESIDE];
const EVERYWHERE: [[f32; 3]; 4] = [OVER_OPEN, OVER_SHADED, BESIDE, ABOVE];

#[test]
fn the_sun_comes_in_through_a_sky_ceiling_to_every_probe_tracer() {
    let lit = load(LOW, SUN, true);
    let sun = &lit.lights[0];
    // The blocker between floor and sky keeps its half dark, but for the light
    // off the other half.
    assert_eq!(direct(&lit, sun, &HERE), [true, false, false]);
    assert_eq!(bounced(&lit, sun, &HERE), [true, true, false]);

    let brick = load(LOW, SUN, false);
    assert_eq!(direct(&brick, sun, &HERE), [false; 3]);
    assert_eq!(bounced(&brick, sun, &HERE), [false; 3]);

    let covered = load(COVERED, SUN, true);
    assert_eq!(direct(&covered, sun, &HERE), [false; 3]);
    assert_eq!(bounced(&covered, sun, &HERE), [false; 3]);
}

#[test]
fn a_room_above_the_sky_neither_blocks_the_sun_nor_catches_any() {
    let level = load(UNDER_A_ROOM, SUN, true);
    let sun = &level.lights[0];
    assert_eq!(
        direct(&level, sun, &EVERYWHERE),
        [true, false, false, false]
    );
    assert_eq!(
        bounced(&level, sun, &EVERYWHERE),
        [true, true, false, false]
    );
}

/// A wall's top corners lie in the plane of the sky it meets, and may be the
/// only samples of it that the sun reaches.
#[test]
fn a_chunk_list_sample_in_the_skys_plane_keeps_the_sun() {
    let level = load(UNDER_A_ROOM, SUN, true);
    for x in [-127.0, -96.5, -64.0, 33.3, 127.0] {
        for y in [-100.0, -31.7, 0.0, 64.0] {
            let at = [x, y, 128.0];
            let clear = crate::chunk_light_list_bake::segment_clear(
                &level.bvh,
                &level.primitives,
                &level.geometry,
                &level.lights[0],
                engine(at),
            );
            assert!(clear, "{at:?}");
        }
    }
}

#[test]
fn a_point_light_beyond_the_sky_lights_nothing_through_it() {
    let level = load(UNDER_A_ROOM, POINT_ABOVE, true);
    let light = &level.lights[0];
    let above_alone = [false, false, false, true];
    assert_eq!(direct(&level, light, &EVERYWHERE), above_alone);
    assert_eq!(bounced(&level, light, &EVERYWHERE), above_alone);
}

#[test]
fn a_sun_whose_shadows_trace_in_play_stays_out() {
    let level = load(LOW, SUN, true);
    let mut sun = level.lights[0].clone();
    sun.shadow_type = ShadowType::Sdf;
    assert_eq!(direct(&level, &sun, &HERE), [false; 3]);
    assert_eq!(bounced(&level, &sun, &HERE), [false; 3]);
}

/// A light in the room, so the ceiling would shine if it were a wall.
#[test]
fn a_probe_reads_a_sky_face_as_black_at_its_own_distance() {
    let up = engine(OVER_OPEN);
    let height = (128.0 - OVER_OPEN[2]) * UNIT;
    for (sky, black) in [(true, true), (false, false)] {
        let level = load(LOW, POINT_ABOVE, sky);
        let mut light = level.lights[0].clone();
        light.origin = engine([-96.0, 64.0, 32.0]).as_dvec3();
        let ctx = ctx(&level);
        let patches = PatchSet::try_build(&level.geometry).expect("patches");
        let control = BakeControl::unrestricted();
        let lights = [&light];
        let radiance =
            PatchRadiance::single_bounce(&ctx, &patches, &lights, &NO_EMBEDDED_EMITTERS, &control);
        let gather = PatchGather::new(&patches, &radiance, PatchLookup::PRODUCTION);
        let (colour, distance) = gather.sample(&ctx, up, Vec3::Y, FAR);
        assert_eq!(colour == Vec3::ZERO, black, "sky {sky}: {colour}");
        assert!((distance - height).abs() < 2.0e-3, "sky {sky}: {distance}");
    }
}
