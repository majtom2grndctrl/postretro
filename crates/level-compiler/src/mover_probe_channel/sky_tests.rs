// A posed mover, a sun and a sky face: what the mover shadows, and what lights its own sides.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Mover probe channel)

use std::sync::Arc;

use glam::{DVec3, Vec3};

use super::bounce::{light_terms, posed_bounce_one};
use super::posed_solid::box_brush;
use super::tests::{geometry_of, soft_light, solid};
use super::{JointVisibility, PosedGather, PosedOccluder, PosedScene};
use crate::bake_control::BakeControl;
use crate::bvh_build::build_bvh;
use crate::geometry::GeometryResult;
use crate::map_data::{LightType, MapLight};
use crate::ray_traversal::set_sky_faces;
use crate::sh_bake::{RaytracingCtx, probe_direct_joint_visibility};
use crate::surface_radiance::{LayerPlan, PatchRadiance, PatchReachIndex, PatchSet, Side};
use crate::texel_footprint::{NO_EMBEDDED_EMITTERS, ProbeEarlyOut};

const CEILING: f32 = 4.0;
/// The floor of a room built above the ceiling.
const LID: f32 = 8.0;
const PROBE: Vec3 = Vec3::new(0.0, 0.5, 0.0);

/// What stands over the floor.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Over {
    /// A ceiling that shows a sky.
    Sky,
    /// The same ceiling, showing none.
    Brick,
    /// The sky, and a static brush 10 m square between it and the floor.
    SkyPastABrush,
}

/// A floor, a ceiling and a lid above it, each 20 m square, with `over`.
fn world(over: Over) -> GeometryResult {
    let mut sheets = vec![(0.0, 10.0), (CEILING, 10.0), (LID, 10.0)];
    if over == Over::SkyPastABrush {
        sheets.extend([(3.0, 5.0), (3.2, 5.0)]);
    }
    let triangles: Vec<[[f32; 3]; 3]> = sheets
        .iter()
        .flat_map(|&(y, r)| {
            [
                [[-r, y, -r], [-r, y, r], [r, y, r]],
                [[-r, y, -r], [r, y, r], [r, y, -r]],
            ]
        })
        .collect();
    let mut geometry = geometry_of(&triangles);
    if over != Over::Brick {
        let shows = sheets.iter().flat_map(|&(y, _)| [y == CEILING; 2]);
        set_sky_faces(&mut geometry, shows.collect());
    }
    geometry
}

/// A soft sun straight overhead.
fn sun() -> MapLight {
    let mut light = soft_light(DVec3::ZERO, 0.0);
    light.light_type = LightType::Directional;
    light.cone_direction = Some([0.0, -1.0, 0.0]);
    light.angular_diameter = 2.0;
    light
}

/// A hard point light in the room above, over the slab there.
fn point_above() -> MapLight {
    soft_light(DVec3::new(0.0, 7.5, 0.0), 0.0)
}

/// A 4 m square slab, 0.2 m thick, over the probe, its underside at `y`.
fn slab(y: f64) -> Vec<crate::map_data::BrushVolume> {
    vec![box_brush(
        DVec3::new(-2.0, y, -2.0),
        DVec3::new(2.0, y + 0.2, 2.0),
    )]
}

/// Under the sky and the brush, between those two, and over the sky in the
/// room above.
const UNDER: f64 = 2.0;
const BETWEEN: f64 = 3.5;
const OVER: f64 = 6.0;

/// A probe in the room above, under a slab at [`OVER`].
const PROBE_ABOVE: Vec3 = Vec3::new(0.0, 5.0, 0.0);

/// `light` over `probe`, straight up from it, with the slab at `slab_y`.
fn joint(over: Over, light: &MapLight, probe: Vec3, slab_y: f64) -> JointVisibility {
    let geometry = &world(over);
    let (bvh, primitives, _) = build_bvh(geometry).expect("bvh");
    let ctx = RaytracingCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry,
    };
    let occluder = PosedOccluder::new(Arc::new(solid(slab(slab_y))));
    assert!(
        occluder.may_meet(probe, light),
        "the slab is on the light's line"
    );
    let agreed = ProbeEarlyOut::Agreed;
    let joint = probe_direct_joint_visibility(&ctx, probe, Vec3::Y, light, 7, agreed, &occluder);
    assert!(joint.samples > 0);
    joint
}

/// A probe the light reaches none of, which no mover can darken further.
fn assert_dark(joint: JointVisibility, row: &str) {
    assert_eq!((joint.static_clear, joint.posed_clear), (0, 0), "{row}");
    assert!(!joint.meets_mover(), "{row}");
}

#[test]
fn a_mover_under_the_sky_shadows_a_probe_and_one_beyond_it_does_not() {
    let under = joint(Over::Sky, &sun(), PROBE, UNDER);
    assert_eq!(under.static_clear, under.samples);
    assert_eq!(under.posed_clear, 0, "the slab covers the whole sun");
    let over = joint(Over::Sky, &sun(), PROBE, OVER);
    assert_eq!(over.static_clear, over.samples);
    assert_eq!(over.posed_clear, over.samples, "beyond the sky");
}

#[test]
fn a_brick_ceiling_keeps_the_sun_off_a_movers_probe() {
    for slab_y in [UNDER, OVER] {
        let probe = joint(Over::Brick, &sun(), PROBE, slab_y);
        assert_dark(probe, &format!("slab at {slab_y}"));
    }
}

#[test]
fn a_brush_between_floor_and_sky_keeps_the_sun_off_a_movers_probe() {
    for slab_y in [UNDER, BETWEEN, OVER] {
        let probe = joint(Over::SkyPastABrush, &sun(), PROBE, slab_y);
        assert_dark(probe, &format!("slab at {slab_y}"));
    }
}

#[test]
fn a_point_light_beyond_the_sky_reaches_a_movers_probe_only_in_its_own_room() {
    for slab_y in [UNDER, OVER] {
        let probe = joint(Over::Sky, &point_above(), PROBE, slab_y);
        assert_dark(probe, &format!("slab at {slab_y}"));
    }
    let above = joint(Over::Sky, &point_above(), PROBE_ABOVE, OVER);
    assert_eq!(above.static_clear, above.samples);
    assert_eq!(above.posed_clear, 0, "the slab hides it");
}

/// Bounce one with the slab posed at `slab_y`: the brightest front of the
/// slab's own patches, and the light the floor's patches gain and lose
/// against the world with no slab.
struct Bounce {
    slab: f32,
    floor_lost: f32,
    floor_kept: f32,
}

fn bounce(over: Over, light: &MapLight, slab_y: f64) -> Bounce {
    let geometry = world(over);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("bvh");
    let ctx = RaytracingCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
    };
    let lights = [light];
    let control = BakeControl::unrestricted();
    let patches = PatchSet::try_build(&geometry).expect("static patches");
    let reach = PatchReachIndex::new(patches.patches());
    let plan = LayerPlan::new(
        &lights,
        &reach.counts_in_reach(&lights),
        &NO_EMBEDDED_EMITTERS,
    );
    let absent =
        PatchRadiance::single_bounce(&ctx, &patches, &lights, &NO_EMBEDDED_EMITTERS, &control);
    let scene = PosedScene::new(Arc::new(solid(slab(slab_y))), 0).expect("posed patches");
    let terms = light_terms(&lights, &plan);
    let posed = posed_bounce_one(&ctx, &patches, &reach, &absent, &terms, &scene, &control);

    // A gather ray that ends on the sky reads black, at the sky's own
    // distance, with a mover posed as without one.
    if over == Over::Sky && slab_y == OVER {
        let gather = PosedGather::new(&patches, &posed, &scene);
        let (radiance, distance) = gather.sample(&ctx, PROBE, Vec3::Y, 100.0);
        assert_eq!(radiance, Vec3::ZERO);
        assert!(
            (distance - (CEILING - PROBE.y)).abs() < 2.0e-3,
            "{distance}"
        );
    }

    let (mut floor_lost, mut floor_kept) = (0.0f32, 0.0f32);
    for (index, patch) in (0..).zip(patches.patches()) {
        if patch.centroid.y == 0.0 {
            let before = absent.get(index, Side::Front).x;
            let after = posed.world.get(index, Side::Front).x;
            floor_lost = floor_lost.max(before - after);
            floor_kept = floor_kept.max(after);
        }
    }
    let slab = (0..scene.patches.len() as u32)
        .map(|patch| posed.mover.get(patch, Side::Front).x)
        .fold(0.0, f32::max);
    Bounce {
        slab,
        floor_lost,
        floor_kept,
    }
}

#[test]
fn the_sun_lights_a_posed_movers_sides_through_the_sky_and_not_past_it() {
    let under = bounce(Over::Sky, &sun(), UNDER);
    assert!(under.slab > 0.0, "the slab's top is lit through the sky");
    assert!(under.floor_lost > 0.0, "the slab shades the floor under it");
    assert!(under.floor_kept > 0.0, "the floor beside it stays lit");

    let over = bounce(Over::Sky, &sun(), OVER);
    assert_eq!(over.slab, 0.0, "the lid keeps the sun off the room above");
    assert_eq!(over.floor_lost, 0.0, "a slab beyond the sky shades nothing");
    assert!(over.floor_kept > 0.0);
}

#[test]
fn a_brick_ceiling_leaves_the_sun_nothing_to_bounce_off_a_mover() {
    for slab_y in [UNDER, OVER] {
        let brick = bounce(Over::Brick, &sun(), slab_y);
        assert_eq!(
            (brick.slab, brick.floor_kept),
            (0.0, 0.0),
            "slab at {slab_y}"
        );
    }
}

#[test]
fn a_brush_between_floor_and_sky_shades_the_mover_under_it() {
    let under = bounce(Over::SkyPastABrush, &sun(), UNDER);
    assert_eq!(under.slab, 0.0, "the slab is in the brush's shade");
    assert_eq!(under.floor_lost, 0.0, "and so is the floor under it");
    assert!(under.floor_kept > 0.0, "the floor beside the brush is lit");

    let between = bounce(Over::SkyPastABrush, &sun(), BETWEEN);
    assert!(
        between.slab > 0.0,
        "over the brush the sun reaches the slab"
    );
    assert_eq!(between.floor_lost, 0.0, "whose shade falls on the brush");
}

#[test]
fn a_point_light_beyond_the_sky_lights_a_mover_only_in_its_own_room() {
    let under = bounce(Over::Sky, &point_above(), UNDER);
    assert_eq!((under.slab, under.floor_kept), (0.0, 0.0));
    let over = bounce(Over::Sky, &point_above(), OVER);
    assert!(over.slab > 0.0, "the slab's top faces the light");
    assert_eq!(over.floor_kept, 0.0);
}
