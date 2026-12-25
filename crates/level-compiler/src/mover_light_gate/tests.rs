// Mover light gate unit tests: posing, the point and segment tests, the
// inside flag, probe and texel gating, texel anchors, and side counts.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use glam::{DQuat, DVec3, Vec3};
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;

use super::lights::GateLight;
use super::pose::{
    MoverPoses, NO_BOUNDS_REASON, ONE_WAYPOINT_REASON, PosedBrush, SEE_THROUGH_REASON, SPIN_REASON,
    Terminus,
};
use super::probes::{ProbeScene, gate_probes};
use super::segment::{CONTACT_TOLERANCE_M, point_touches_brush, segment_touches_brush};
use super::side_count::{SideCount, side_counts};
use super::texels::{CandidateMover, TexelGate, for_each_lit_texel, light_candidates};
use crate::bake_control::BakeControl;
use crate::bvh_build::build_bvh;
use crate::geometry::{FaceIndexRange, GeometryResult};
use crate::light_namespaces::StaticBakedLights;
use crate::lightmap_bake::{BlockOrdering, prepare_atlas_within};
use crate::lightmap_layer::{
    LayerTexel, LightmapLayer, SharedAtlas, for_each_light_layer_chart_texel,
};
use crate::lightmap_reach::test_fixtures::point_light;
use crate::map_data::{
    BrushPlane, BrushVolume, CarriedLightLink, KinematicMoveMode, LightType, MapKinematicMover,
    MapKinematicWaypoint, MapLight,
};
use crate::partition::Aabb;
use crate::ray_traversal::RAY_EPSILON;
use crate::sh_bake::ProbeGridLayout;

pub(super) fn box_brush(min: DVec3, max: DVec3) -> BrushVolume {
    let planes = [
        (DVec3::X, max.x),
        (DVec3::NEG_X, -min.x),
        (DVec3::Y, max.y),
        (DVec3::NEG_Y, -min.y),
        (DVec3::Z, max.z),
        (DVec3::NEG_Z, -min.z),
    ];
    BrushVolume {
        planes: planes
            .into_iter()
            .map(|(normal, distance)| BrushPlane { normal, distance })
            .collect(),
        sides: Vec::new(),
        aabb: Aabb { min, max },
    }
}

fn posed(min: DVec3, max: DVec3) -> PosedBrush {
    PosedBrush::translated(&box_brush(min, max), DVec3::ZERO)
}

pub(super) fn mover(
    mover_id: u32,
    name: &str,
    path: &str,
    brushes: Vec<BrushVolume>,
) -> MapKinematicMover {
    MapKinematicMover {
        mover_id,
        name: name.to_string(),
        tags: Vec::new(),
        origin: DVec3::ZERO,
        authored_origin: None,
        path: path.to_string(),
        speed: 1.0,
        wait_ms: 0.0,
        spin_axis: [0.0; 3],
        spin_speed_deg_s: 0.0,
        spin_accel_deg_s2: 0.0,
        carry_yaw: false,
        block_policy: "displace".to_string(),
        crush_damage: 0.0,
        crush_interval_ms: 0.0,
        auto_close_ms: None,
        open_event: None,
        close_event: None,
        blocked_event: None,
        crush_event: None,
        open_sound: None,
        close_sound: None,
        blocked_sound: None,
        crush_sound: None,
        move_mode: KinematicMoveMode::Once,
        start_on_spawn: false,
        brush_volumes: brushes,
        crush_damage_type: None,
        light_ramp_start: 0.0,
        light_ramp_end: 1.0,
        light_bounces: None,
        light_poses: None,
    }
}

pub(super) fn waypoint(name: &str, next: &str, origin: DVec3) -> MapKinematicWaypoint {
    MapKinematicWaypoint {
        name: name.to_string(),
        next: next.to_string(),
        origin,
    }
}

/// A 1 m door slab at waypoint `a`, sliding 3 m along +x to `b`.
fn sliding_door() -> (Vec<MapKinematicMover>, Vec<MapKinematicWaypoint>) {
    (
        vec![mover(
            0,
            "door",
            "a",
            vec![box_brush(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(1.0, 2.0, 0.25),
            )],
        )],
        vec![
            waypoint("a", "b", DVec3::new(0.5, 1.0, 0.125)),
            waypoint("b", "", DVec3::new(3.5, 1.0, 0.125)),
        ],
    )
}

#[test]
fn last_terminus_poses_the_authored_brushes_moved_by_the_waypoint_offset() {
    let (movers, waypoints) = sliding_door();
    let poses = MoverPoses::resolve(&movers, &waypoints);
    assert!(poses.not_analysed.is_empty());
    let door = &poses.analysed[0];
    let first = door.pose(Terminus::First);
    let last = door.pose(Terminus::Last);
    assert_eq!((first.name.as_str(), last.name.as_str()), ("a", "b"));
    assert_eq!(last.bounds.min, DVec3::new(3.0, 0.0, 0.0));
    assert_eq!(last.bounds.max, DVec3::new(4.0, 2.0, 0.25));

    let authored_centre = DVec3::new(0.5, 1.0, 0.125);
    let moved_centre = authored_centre + DVec3::new(3.0, 0.0, 0.0);
    assert!(point_touches_brush(authored_centre, &first.brushes[0]));
    assert!(!point_touches_brush(authored_centre, &last.brushes[0]));
    assert!(point_touches_brush(moved_centre, &last.brushes[0]));
}

#[test]
fn termini_are_the_first_and_last_waypoints_of_a_three_waypoint_chain() {
    let movers = vec![mover(
        0,
        "lift",
        "bottom",
        vec![box_brush(DVec3::ZERO, DVec3::ONE)],
    )];
    // Listed out of chain order: the walk follows `next`, not the list.
    let waypoints = vec![
        waypoint("top", "", DVec3::new(0.0, 5.0, 0.0)),
        waypoint("bottom", "middle", DVec3::ZERO),
        waypoint("middle", "top", DVec3::new(9.0, 2.0, 0.0)),
    ];
    let poses = MoverPoses::resolve(&movers, &waypoints);
    let lift = &poses.analysed[0];
    assert_eq!(lift.pose(Terminus::First).name, "bottom");
    assert_eq!(lift.pose(Terminus::Last).name, "top");
    assert_eq!(
        lift.pose(Terminus::Last).bounds.min,
        DVec3::new(0.0, 5.0, 0.0)
    );

    // A light the middle waypoint alone would bury meets neither terminus.
    let at_middle = point_light(DVec3::new(9.5, 2.5, 0.5), 0.2);
    assert!(light_candidates(&at_middle, &poses).is_empty());
}

#[test]
fn segment_test_counts_touching_and_flush_contact() {
    let brush = posed(DVec3::ZERO, DVec3::ONE);
    // Crossing.
    assert!(segment_touches_brush(
        DVec3::new(-1.0, 0.5, 0.5),
        DVec3::new(2.0, 0.5, 0.5),
        &brush
    ));
    // Ending exactly on a face.
    assert!(segment_touches_brush(
        DVec3::new(-1.0, 0.5, 0.5),
        DVec3::new(0.0, 0.5, 0.5),
        &brush
    ));
    // Grazing an edge: it meets the box only along x = 0, y = 1.
    assert!(segment_touches_brush(
        DVec3::new(-1.0, 0.0, 0.5),
        DVec3::new(1.0, 2.0, 0.5),
        &brush
    ));
    // Flush: lying in a face's plane, across the face.
    assert!(segment_touches_brush(
        DVec3::new(-1.0, 1.0, 0.5),
        DVec3::new(2.0, 1.0, 0.5),
        &brush
    ));
    // Starting inside.
    assert!(segment_touches_brush(
        DVec3::splat(0.5),
        DVec3::new(0.5, 9.0, 0.5),
        &brush
    ));
    // Passing a millimetre clear, past the contact band.
    let clear = 1.0 + 10.0 * CONTACT_TOLERANCE_M;
    assert!(!segment_touches_brush(
        DVec3::new(-1.0, clear, 0.5),
        DVec3::new(2.0, clear, 0.5),
        &brush
    ));
    // Stopping short of the brush.
    assert!(!segment_touches_brush(
        DVec3::new(-2.0, 0.5, 0.5),
        DVec3::new(-0.01, 0.5, 0.5),
        &brush
    ));
}

/// Two 1 m pillars with a 1 m doorway between them, x 1..2, as one mover.
fn hollow_mover() -> (Vec<MapKinematicMover>, Vec<MapKinematicWaypoint>) {
    (
        vec![mover(
            0,
            "",
            "a",
            vec![
                box_brush(DVec3::ZERO, DVec3::new(1.0, 2.0, 1.0)),
                box_brush(DVec3::new(2.0, 0.0, 0.0), DVec3::new(3.0, 2.0, 1.0)),
            ],
        )],
        vec![
            waypoint("a", "b", DVec3::ZERO),
            waypoint("b", "", DVec3::new(0.0, 0.0, 10.0)),
        ],
    )
}

#[test]
fn a_segment_through_a_hollow_movers_doorway_touches_no_brush() {
    let (movers, waypoints) = hollow_mover();
    let poses = MoverPoses::resolve(&movers, &waypoints);
    let pose = poses.analysed[0].pose(Terminus::First);
    // Its hull would block this segment; its brushes do not.
    let (start, end) = (DVec3::new(1.5, 1.0, -2.0), DVec3::new(1.5, 1.0, 3.0));
    assert!(
        !pose
            .brushes
            .iter()
            .any(|brush| segment_touches_brush(start, end, brush))
    );
    // Through a pillar it counts.
    let (start, end) = (DVec3::new(0.5, 1.0, -2.0), DVec3::new(0.5, 1.0, 3.0));
    assert!(
        pose.brushes
            .iter()
            .any(|brush| segment_touches_brush(start, end, brush))
    );
}

#[test]
fn a_light_inside_a_posed_brush_is_flagged_and_one_in_a_doorway_is_not() {
    let (movers, waypoints) = hollow_mover();
    let poses = MoverPoses::resolve(&movers, &waypoints);

    let buried = point_light(DVec3::new(0.5, 1.0, 0.5), 2.0);
    assert_eq!(
        light_candidates(&buried, &poses),
        vec![CandidateMover {
            mover: 0,
            // Raised 10 m, the last pose lies past the light's reach.
            inside: [Some(true), None],
            light_inside: [true, false],
        }]
    );

    // On a face, every segment ends on the brush, so all lit texels count;
    // the flag marks only a light in a brush's interior.
    let on_face = light_candidates(&point_light(DVec3::new(1.0, 1.0, 0.5), 2.0), &poses);
    assert_eq!(
        on_face[0].inside[0],
        Some(true),
        "a light on a posed face touches it"
    );
    assert!(
        !on_face[0].light_inside[0],
        "a light on a posed face is not flagged inside"
    );

    let in_doorway = point_light(DVec3::new(1.5, 1.0, 0.5), 2.0);
    assert_eq!(
        light_candidates(&in_doorway, &poses)[0].inside[0],
        Some(false),
        "a light between a hollow mover's brushes is not inside"
    );
}

#[test]
fn a_point_past_a_thin_wedges_tip_does_not_touch_it() {
    // A 1° wedge along +x, its tip at the origin and its back at x −1. Its
    // faces grown by the contact band still overlap about 11 mm past the tip.
    let half = 0.5_f64.to_radians();
    let (sin, cos) = half.sin_cos();
    let wedge = PosedBrush {
        planes: vec![
            (DVec3::new(sin, cos, 0.0), 0.0),
            (DVec3::new(sin, -cos, 0.0), 0.0),
            (DVec3::NEG_X, 1.0),
            (DVec3::Z, 1.0),
            (DVec3::NEG_Z, 1.0),
        ],
        bounds: Aabb {
            min: DVec3::new(-1.0, -half.tan(), -1.0),
            max: DVec3::new(0.0, half.tan(), 1.0),
        },
    };
    let past_tip = DVec3::new(5.0e-3, 0.0, 0.0);
    assert!(
        wedge
            .planes
            .iter()
            .all(|&(normal, distance)| normal.dot(past_tip) - distance <= CONTACT_TOLERANCE_M),
        "the grown faces alone reach 5 mm past the tip"
    );
    assert!(!point_touches_brush(past_tip, &wedge));
    assert!(!segment_touches_brush(past_tip, past_tip, &wedge));
    assert!(point_touches_brush(DVec3::ZERO, &wedge), "the tip touches");
    assert!(point_touches_brush(DVec3::new(-0.5, 0.0, 0.0), &wedge));
}

#[test]
fn movers_sharing_a_name_are_labelled_with_their_ids() {
    let brush = || vec![box_brush(DVec3::ZERO, DVec3::ONE)];
    let movers = vec![
        mover(0, "door", "a", brush()),
        mover(1, "door", "c", brush()),
        mover(2, "gate", "e", brush()),
    ];
    let waypoints = vec![
        waypoint("a", "b", DVec3::ZERO),
        waypoint("b", "", DVec3::X),
        waypoint("c", "d", DVec3::ZERO),
        waypoint("d", "", DVec3::X),
        waypoint("e", "f", DVec3::ZERO),
        waypoint("f", "", DVec3::X),
    ];
    let poses = MoverPoses::resolve(&movers, &waypoints);
    let labels: Vec<&str> = poses
        .analysed
        .iter()
        .map(|mover| mover.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "kinematic_mover 'door' (id 0)",
            "kinematic_mover 'door' (id 1)",
            "kinematic_mover 'gate'",
        ]
    );
}

#[test]
fn unnamed_movers_sharing_a_centre_are_labelled_with_their_ids() {
    let brush = |min: DVec3| vec![box_brush(min, min + DVec3::ONE)];
    let movers = vec![
        mover(0, "", "a", brush(DVec3::ZERO)),
        mover(1, "", "c", brush(DVec3::ZERO)),
        mover(2, "", "e", brush(DVec3::splat(2.0))),
    ];
    let waypoints = vec![
        waypoint("a", "b", DVec3::ZERO),
        waypoint("b", "", DVec3::X),
        waypoint("c", "d", DVec3::ZERO),
        waypoint("d", "", DVec3::Y),
        waypoint("e", "f", DVec3::ZERO),
        waypoint("f", "", DVec3::X),
    ];
    let poses = MoverPoses::resolve(&movers, &waypoints);
    let labels: Vec<&str> = poses
        .analysed
        .iter()
        .map(|mover| mover.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "kinematic_mover at (0.500, 0.500, 0.500) m (id 0)",
            "kinematic_mover at (0.500, 0.500, 0.500) m (id 1)",
            "kinematic_mover at (2.500, 2.500, 2.500) m",
        ]
    );
}

#[test]
fn a_mover_with_a_spin_axis_is_not_analysed_and_a_zero_axis_is() {
    let (mut movers, mut waypoints) = sliding_door();
    // A spin axis with zero speed: scripts may still spin it.
    let mut idle_spinner = mover(
        1,
        "fan",
        "fan_hub",
        vec![box_brush(DVec3::ZERO, DVec3::ONE)],
    );
    idle_spinner.spin_axis = [0.0, 1.0, 0.0];
    waypoints.push(waypoint("fan_hub", "fan_end", DVec3::ZERO));
    waypoints.push(waypoint("fan_end", "", DVec3::X));
    // A one-waypoint spinner.
    let mut spinner = mover(2, "", "spin_hub", vec![box_brush(DVec3::ZERO, DVec3::ONE)]);
    spinner.spin_axis = [0.0, 0.0, 1.0];
    spinner.spin_speed_deg_s = 90.0;
    waypoints.push(waypoint("spin_hub", "", DVec3::new(5.0, 0.0, 0.0)));
    movers.extend([idle_spinner, spinner]);

    let poses = MoverPoses::resolve(&movers, &waypoints);
    assert_eq!(
        poses
            .analysed
            .iter()
            .map(|mover| mover.mover_id)
            .collect::<Vec<_>>(),
        vec![0]
    );
    let reasons: Vec<(u32, &str)> = poses
        .not_analysed
        .iter()
        .map(|mover| (mover.mover_id, mover.reason))
        .collect();
    assert_eq!(reasons, vec![(1, SPIN_REASON), (2, SPIN_REASON)]);
    assert_eq!(poses.not_analysed[0].label, "kinematic_mover 'fan'");
    assert_eq!(
        poses.not_analysed[1].label, "kinematic_mover at (0.500, 0.500, 0.500) m",
        "an unnamed mover is named by its brush-bounds centre"
    );
}

#[test]
fn a_one_waypoint_path_without_spin_is_not_analysed() {
    let movers = vec![mover(
        0,
        "stub",
        "only",
        vec![box_brush(DVec3::ZERO, DVec3::ONE)],
    )];
    let waypoints = vec![waypoint("only", "", DVec3::ZERO)];
    let poses = MoverPoses::resolve(&movers, &waypoints);
    assert!(poses.analysed.is_empty());
    assert_eq!(poses.not_analysed[0].reason, ONE_WAYPOINT_REASON);
}

fn dynamic_light(origin: DVec3, range: f32) -> MapLight {
    MapLight {
        is_dynamic: true,
        ..point_light(origin, range)
    }
}

fn carried_by(source_light_index: usize, mover_id: u32) -> CarriedLightLink {
    CarriedLightLink {
        source_light_index,
        mover_id,
        local_offset: [0.0; 3],
    }
}

#[test]
fn side_count_reaches_the_swept_bounds_at_every_waypoint_not_only_the_termini() {
    let movers = vec![mover(
        0,
        "lift",
        "bottom",
        vec![box_brush(DVec3::ZERO, DVec3::ONE)],
    )];
    let waypoints = vec![
        waypoint("bottom", "middle", DVec3::ZERO),
        waypoint("middle", "top", DVec3::new(9.0, 0.0, 0.0)),
        waypoint("top", "", DVec3::new(0.0, 5.0, 0.0)),
    ];
    let poses = MoverPoses::resolve(&movers, &waypoints);
    assert_eq!(poses.analysed[0].swept.max, DVec3::new(10.0, 6.0, 1.0));

    let lights = vec![
        // Beside the middle pose only.
        dynamic_light(DVec3::new(10.5, 0.5, 0.5), 1.0),
        // Too far from any pose.
        dynamic_light(DVec3::new(20.0, 20.0, 0.5), 1.0),
        // A baked light beside the middle pose is the gate's, not the side count's.
        point_light(DVec3::new(10.5, 0.5, 0.5), 1.0),
        // A dynamic bake-only light has no runtime shadow to price.
        MapLight {
            bake_only: true,
            ..dynamic_light(DVec3::new(0.5, 0.5, 0.5), 1.0)
        },
    ];
    assert_eq!(
        side_counts(&poses, &lights, &[]),
        vec![SideCount {
            mover_id: 0,
            carried: Vec::new(),
            others: vec![0],
        }]
    );
}

/// Whether `point` lies in `bounds`.
fn contains(bounds: &Aabb, point: DVec3) -> bool {
    bounds.min.cmple(point).all() && point.cmple(bounds.max).all()
}

#[test]
fn a_spinners_swept_bounds_hold_its_brushes_at_any_rotation_and_reach_its_side_count() {
    // An off-centre block on a spinner whose pivot, its first waypoint, is
    // the origin; it spins about y and travels 5 m along x.
    let (min, max) = (DVec3::new(1.0, 0.0, 0.0), DVec3::new(3.0, 1.0, 1.0));
    let mut spinner = mover(0, "fan", "hub", vec![box_brush(min, max)]);
    spinner.spin_axis = [0.0, 1.0, 0.0];
    let waypoints = vec![
        waypoint("hub", "end", DVec3::ZERO),
        waypoint("end", "", DVec3::new(5.0, 0.0, 0.0)),
    ];
    let poses = MoverPoses::resolve(&[spinner], &waypoints);
    assert!(poses.analysed.is_empty());
    assert_eq!(poses.not_analysed[0].reason, SPIN_REASON);
    let swept = &poses.not_analysed[0].swept;

    let corners: Vec<DVec3> = (0..8)
        .map(|corner: u32| {
            DVec3::new(
                if corner & 1 == 0 { min.x } else { max.x },
                if corner & 2 == 0 { min.y } else { max.y },
                if corner & 4 == 0 { min.z } else { max.z },
            )
        })
        .collect();
    for degrees in [45.0_f64, 90.0] {
        let rotation = DQuat::from_axis_angle(DVec3::Y, degrees.to_radians());
        for offset in [DVec3::ZERO, DVec3::new(5.0, 0.0, 0.0)] {
            for &corner in &corners {
                let posed = rotation * corner + offset;
                assert!(
                    contains(swept, posed),
                    "{posed} at {degrees}° outside {swept:?}"
                );
            }
        }
    }
    // Turned 90°, the block's far corner lies 3 m along −z, past its
    // unrotated bounds (z 0 to 1): only the rotation padding reaches it.
    let turned =
        DQuat::from_axis_angle(DVec3::Y, 90.0_f64.to_radians()) * DVec3::new(3.0, 0.0, 0.0);
    assert!(turned.z < -2.9 && contains(swept, turned));

    // A lamp the spinner carries there is in its side count.
    let lamp = dynamic_light(DVec3::new(0.0, 0.5, -3.2), 0.5);
    assert_eq!(
        side_counts(&poses, &[lamp], &[carried_by(0, 0)]),
        vec![SideCount {
            mover_id: 0,
            carried: vec![0],
            others: Vec::new(),
        }]
    );
}

#[test]
fn a_mover_without_brushes_is_not_analysed_and_gets_no_side_count() {
    let (mut movers, mut waypoints) = sliding_door();
    // A two-waypoint mover and a spinner, neither with a brush: the first is
    // not analysed for want of bounds, so the probe channel never poses it.
    movers.push(mover(1, "empty", "e_a", Vec::new()));
    waypoints.push(waypoint("e_a", "e_b", DVec3::ZERO));
    waypoints.push(waypoint("e_b", "", DVec3::X));
    let mut spinner = mover(2, "empty_fan", "f_a", Vec::new());
    spinner.spin_axis = [0.0, 1.0, 0.0];
    waypoints.push(waypoint("f_a", "f_b", DVec3::ZERO));
    waypoints.push(waypoint("f_b", "", DVec3::X));
    movers.push(spinner);
    let poses = MoverPoses::resolve(&movers, &waypoints);
    assert_eq!(poses.analysed.len(), 1);
    let reasons: Vec<(u32, &str)> = poses
        .not_analysed
        .iter()
        .map(|mover| (mover.mover_id, mover.reason))
        .collect();
    assert_eq!(reasons, vec![(1, NO_BOUNDS_REASON), (2, SPIN_REASON)]);

    // A dynamic sun reaches every mover with bounds, and only those.
    let mut sun = dynamic_light(DVec3::ZERO, 1.0);
    sun.light_type = LightType::Directional;
    assert_eq!(
        side_counts(&poses, &[sun], &[]),
        vec![SideCount {
            mover_id: 0,
            carried: Vec::new(),
            others: vec![0],
        }]
    );
}

#[test]
fn a_mover_whose_brushes_all_lack_bounds_is_not_analysed() {
    let (mut movers, mut waypoints) = sliding_door();
    // A two-waypoint mover with brushes, every one's bounds invalid: one
    // inverted (empty), one non-finite. It has brushes but no bounds, so it
    // is not analysed, as a mover with no brush is not.
    let mut inverted = box_brush(DVec3::ZERO, DVec3::ONE);
    inverted.aabb = Aabb {
        min: DVec3::ONE,
        max: DVec3::ZERO,
    };
    let mut non_finite = box_brush(DVec3::ZERO, DVec3::ONE);
    non_finite.aabb.max.y = f64::NAN;
    assert!(!inverted.aabb.is_valid() && !non_finite.aabb.is_valid());
    movers.push(mover(1, "boundless", "b_a", vec![inverted, non_finite]));
    waypoints.push(waypoint("b_a", "b_b", DVec3::ZERO));
    waypoints.push(waypoint("b_b", "", DVec3::X));
    let poses = MoverPoses::resolve(&movers, &waypoints);
    let analysed: Vec<u32> = poses.analysed.iter().map(|mover| mover.mover_id).collect();
    assert_eq!(analysed, [0], "only the door is analysed");
    let reasons: Vec<(u32, &str)> = poses
        .not_analysed
        .iter()
        .map(|mover| (mover.mover_id, mover.reason))
        .collect();
    assert_eq!(reasons, vec![(1, NO_BOUNDS_REASON)]);
}

#[test]
fn a_mover_that_loses_its_see_through_brushes_keeps_its_label_and_says_why() {
    let slab = |x: f64| box_brush(DVec3::X * x, DVec3::X * x + DVec3::ONE);
    let mut fan = mover(3, "", "a", vec![slab(9.0)]);
    fan.spin_axis = [0.0, 1.0, 0.0];
    let authored = [
        // One name for three movers, so each label carries its id.
        mover(0, "door", "a", vec![slab(0.0), slab(4.0)]),
        mover(1, "door", "a", vec![slab(0.0)]),
        mover(2, "door", "a", Vec::new()),
        fan,
        mover(4, "", "a", vec![slab(0.0), slab(4.0)]),
        mover(5, "", "a", vec![slab(20.0)]),
    ];
    let waypoints = [
        waypoint("a", "b", DVec3::ZERO),
        waypoint("b", "", DVec3::Y * 3.0),
    ];
    // The door's first brush, both glass doors and the fan are see-through,
    // and so is the last brush of mover 4.
    let mut blocking = authored.clone();
    blocking[0].brush_volumes.remove(0);
    blocking[4].brush_volumes.pop();
    for glass in [1, 3, 5] {
        blocking[glass].brush_volumes.clear();
    }

    let poses = MoverPoses::resolve_blocking(&authored, &blocking, &waypoints);
    let analysed: Vec<u32> = poses.analysed.iter().map(|mover| mover.mover_id).collect();
    assert_eq!(analysed, [0, 4]);
    for mover in &poses.analysed {
        assert_eq!(mover.poses[0].brushes.len(), 1, "only what blocks is posed");
    }
    assert_eq!(poses.analysed[0].swept.min.x, 4.0);
    assert_eq!(poses.analysed[1].swept.max.x, 1.0);
    let reasons: Vec<(u32, &str)> = poses
        .not_analysed
        .iter()
        .map(|mover| (mover.mover_id, mover.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            (1, SEE_THROUGH_REASON),
            (2, NO_BOUNDS_REASON),
            (3, SPIN_REASON),
            (5, SEE_THROUGH_REASON)
        ]
    );
    let swept: Vec<u32> = poses.swept().iter().map(|&(mover, _)| mover).collect();
    assert_eq!(swept, [0, 4], "a mover that blocks no light covers nothing");

    let opaque = MoverPoses::resolve(&authored, &waypoints);
    for mover in &authored {
        assert_eq!(poses.label(mover.mover_id), opaque.label(mover.mover_id));
    }
    assert_eq!(
        poses.label(5),
        Some("kinematic_mover at (20.500, 0.500, 0.500) m")
    );
}

#[test]
fn side_count_splits_lights_this_mover_carries_from_the_rest() {
    let (mut movers, mut waypoints) = sliding_door();
    movers.push(mover(
        1,
        "cage",
        "cage_a",
        vec![box_brush(
            DVec3::new(0.0, 3.0, 0.0),
            DVec3::new(1.0, 4.0, 1.0),
        )],
    ));
    waypoints.push(waypoint("cage_a", "cage_b", DVec3::new(0.5, 3.5, 0.5)));
    waypoints.push(waypoint("cage_b", "", DVec3::new(0.5, 3.5, 4.5)));
    let poses = MoverPoses::resolve(&movers, &waypoints);

    // Light 0 rides the door, light 1 the cage; both reach both movers.
    let lights = vec![
        dynamic_light(DVec3::new(0.5, 1.0, 0.5), 5.0),
        dynamic_light(DVec3::new(0.5, 3.5, 0.5), 5.0),
    ];
    let links = [carried_by(0, 0), carried_by(1, 1)];
    assert_eq!(
        side_counts(&poses, &lights, &links),
        vec![
            SideCount {
                mover_id: 0,
                carried: vec![0],
                others: vec![1],
            },
            SideCount {
                mover_id: 1,
                carried: vec![1],
                others: vec![0],
            },
        ]
    );
}

/// A 9 m plate 1 m above a line of probes at x −4 to 4, y 0, under a light
/// 3 m above the middle probe. The plate covers every probe at its first
/// waypoint and leaves for 100 m up at its last.
fn plate_over_probes() -> MoverPoses {
    let movers = vec![mover(
        0,
        "plate",
        "low",
        vec![box_brush(
            DVec3::new(-4.5, 1.0, -0.5),
            DVec3::new(4.5, 1.1, 0.5),
        )],
    )];
    let waypoints = vec![
        waypoint("low", "high", DVec3::new(0.0, 1.05, 0.0)),
        waypoint("high", "", DVec3::new(0.0, 101.05, 0.0)),
    ];
    MoverPoses::resolve(&movers, &waypoints)
}

const PROBE_LIGHT: DVec3 = DVec3::new(0.0, 3.0, 0.0);

/// Nine valid probes 1 m apart along x, at x −4 to 4.
fn probe_line() -> ProbeGridLayout {
    let world_min = DVec3::new(-4.0, 0.0, 0.0);
    ProbeGridLayout {
        origin: world_min,
        lattice_min: [0; 3],
        dims: [9, 1, 1],
        cell_size: [1.0; 3],
        far_sentinel: 1.0,
        probe_positions: (0..9)
            .map(|x| world_min + DVec3::X * f64::from(x))
            .collect(),
        validity: vec![1; 9],
    }
}

fn geometry_of(triangles: &[[[f32; 3]; 3]]) -> GeometryResult {
    let vertex = |position| {
        Vertex::new(
            position,
            [0.0; 2],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            true,
            [0.0; 2],
            0,
        )
    };
    GeometryResult {
        geometry: GeometrySection {
            vertices: triangles.iter().flatten().map(|&p| vertex(p)).collect(),
            indices: (0..triangles.len() as u32 * 3).collect(),
            faces: triangles
                .iter()
                .map(|_| FaceMeta {
                    leaf_index: 0,
                    texture_index: 0,
                })
                .collect(),
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: (0..triangles.len() as u32)
            .map(|face| FaceIndexRange {
                index_offset: face * 3,
                index_count: 3,
            })
            .collect(),
        face_ids: Vec::new(),
        see_through: Vec::new(),
    }
}

/// Per terminus, the probes `light` gates on `layout` against `triangles`.
fn gated_probes(
    light: MapLight,
    layout: &ProbeGridLayout,
    triangles: &[[[f32; 3]; 3]],
) -> [u64; 2] {
    let poses = plate_over_probes();
    let geometry = geometry_of(triangles);
    let (bvh, primitives, _) = build_bvh(&geometry).expect("bvh");
    let lights = [GateLight {
        source_index: 0,
        light: &light,
    }];
    let probes = gate_probes(
        &poses,
        &lights,
        &ProbeScene {
            layout,
            bvh: &bvh,
            primitives: &primitives,
            geometry: &geometry,
        },
        &BakeControl::unrestricted(),
    );
    match probes.as_slice() {
        [] => [0, 0],
        [light] => {
            assert_eq!(light.movers.len(), 1);
            light.movers[0].gated
        }
        _ => panic!("one light gated: {probes:?}"),
    }
}

#[test]
fn a_probe_behind_a_posed_brush_counts_when_the_light_reaches_it() {
    let gated = gated_probes(point_light(PROBE_LIGHT, 100.0), &probe_line(), &[]);
    assert_eq!(
        gated,
        [9, 0],
        "every probe under the plate, none once it leaves"
    );
}

#[test]
fn an_invalid_probe_behind_a_posed_brush_is_never_counted() {
    let mut layout = probe_line();
    layout.validity[0] = 0;
    layout.validity[4] = 0;
    let gated = gated_probes(point_light(PROBE_LIGHT, 100.0), &layout, &[]);
    assert_eq!(gated, [7, 0]);
}

#[test]
fn a_probe_behind_a_posed_brush_past_the_falloff_range_is_not_counted() {
    // In range when √(x² + 9) ≤ 4, so |x| ≤ 2.
    let gated = gated_probes(point_light(PROBE_LIGHT, 4.0), &probe_line(), &[]);
    assert_eq!(gated, [5, 0]);
}

#[test]
fn a_probe_behind_a_posed_brush_outside_a_spots_outer_cone_is_not_counted() {
    // Aimed straight down: probe x sits atan(|x| / 3) off the axis, 18° at
    // |x| = 1 and 34° at |x| = 2, so a 25° outer cone holds |x| ≤ 1.
    let mut spot = point_light(PROBE_LIGHT, 100.0);
    spot.light_type = LightType::Spot;
    spot.cone_direction = Some([0.0, -1.0, 0.0]);
    spot.cone_angle_inner = Some(20f32.to_radians());
    spot.cone_angle_outer = Some(25f32.to_radians());
    let gated = gated_probes(spot, &probe_line(), &[]);
    assert_eq!(gated, [3, 0]);
}

#[test]
fn a_probe_behind_a_posed_brush_and_static_geometry_is_not_counted() {
    // Probe x's segment crosses y 2 at x / 3, so a static slab there over
    // x 0.2 to 5 shades the probes at x 1 to 4.
    let slab = [
        [[0.2, 2.0, -1.0], [5.0, 2.0, -1.0], [5.0, 2.0, 1.0]],
        [[0.2, 2.0, -1.0], [5.0, 2.0, 1.0], [0.2, 2.0, 1.0]],
    ];
    let gated = gated_probes(point_light(PROBE_LIGHT, 100.0), &probe_line(), &slab);
    assert_eq!(gated, [5, 0]);
}

/// A sun shining straight down, with no soft angle.
fn overhead_sun() -> MapLight {
    let mut sun = point_light(DVec3::ZERO, 0.0);
    sun.light_type = LightType::Directional;
    sun.cone_direction = Some([0.0, -1.0, 0.0]);
    sun
}

#[test]
fn a_directional_light_gates_the_probes_a_mover_covers_toward_it() {
    // A sun's segment runs 10 km toward it, so the plate parked 100 m up
    // still covers every probe.
    let gated = gated_probes(overhead_sun(), &probe_line(), &[]);
    assert_eq!(gated, [9, 9]);
}

#[test]
fn a_directional_light_gates_the_texels_a_mover_covers_toward_it() {
    // Floor texels at y 0: one under the plate, one 10 m along x past its
    // edge. The plate covers the first at both termini, 100 m up included.
    let poses = plate_over_probes();
    let sun = overhead_sun();
    let candidates = light_candidates(&sun, &poses);
    let mut gate = TexelGate::new(&poses, &sun, &candidates);
    let bounds = (Vec3::new(-0.5, -0.1, -0.5), Vec3::new(10.5, 0.1, 0.5));
    assert!(gate.begin_chart(bounds), "the plate lies over the chart");
    let lift = Vec3::Y * RAY_EPSILON;
    for centre in [Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)] {
        gate.add_texel(centre, centre + lift, 3);
    }
    let movers = gate.finish();
    assert_eq!(movers.len(), 1);
    assert_eq!(movers[0].gated, [1, 1]);
    assert_eq!(movers[0].both, 1);
    assert_eq!(movers[0].blocks[0], [3]);
}

/// `count` floor triangles with legs `leg` m, 1 m apart along x from
/// `x`, each one face facing +y.
fn floor_triangles(count: usize, leg: f32, x: f32) -> Vec<[[f32; 3]; 3]> {
    (0..count)
        .map(|at| {
            let x = x + at as f32 * (leg + 1.0);
            [[x, 0.0, 0.0], [x, 0.0, leg], [x + leg, 0.0, 0.0]]
        })
        .collect()
}

#[test]
fn the_gate_anchors_and_lifts_each_texel_where_the_bake_walk_does() {
    // At 0.25 m/texel under a 64-texel layer edge, each 12 m triangle needs
    // a layer of its own and the 2 m ones share: several layers, several
    // charts on one.
    let mut triangles = floor_triangles(3, 12.0, 0.0);
    triangles.extend(floor_triangles(4, 2.0, 40.0));
    let mut geometry = geometry_of(&triangles);
    let lights = [point_light(DVec3::new(20.0, 3.0, 6.0), 100.0)];
    let prepared = prepare_atlas_within(
        &mut geometry,
        &StaticBakedLights::from_lights(&lights),
        0.25,
        &[],
        BlockOrdering::by_cell_id(2),
        64,
        &BakeControl::unrestricted(),
    )
    .expect("the atlas packs");
    assert!(
        prepared.layer_count > 1,
        "{} layer(s)",
        prepared.layer_count
    );
    let mut charts_per_layer = vec![0usize; prepared.layer_count as usize];
    for placement in &prepared.placements {
        charts_per_layer[placement.layer as usize] += 1;
    }
    assert!(
        charts_per_layer.iter().any(|&charts| charts > 1),
        "{charts_per_layer:?}"
    );
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };

    for layer in 0..prepared.layer_count {
        let charts: Vec<usize> = (0..prepared.charts.len())
            .filter(|&chart| prepared.placements[chart].layer == layer)
            .collect();
        // The bake walk's sites: index, anchored centre, lifted ray origin.
        let walked: Vec<Vec<(u32, Vec3, Vec3)>> = charts
            .iter()
            .map(|&chart| {
                let mut sites = Vec::new();
                for_each_light_layer_chart_texel(&shared, chart, |sample| {
                    sites.push((
                        sample.idx,
                        sample.world_p,
                        sample.world_p + sample.surface_normal * RAY_EPSILON,
                    ));
                });
                sites
            })
            .collect();
        // Every walked texel lit, as one partition of this layer.
        let mut texels: Vec<LayerTexel> = walked
            .iter()
            .flatten()
            .map(|&(idx, _, _)| LayerTexel {
                idx,
                raw_visibility: 1.0,
            })
            .collect();
        texels.sort_by_key(|texel| texel.idx);
        let partition = LightmapLayer {
            atlas_width: prepared.atlas_width,
            atlas_height: prepared.atlas_height,
            layer_count: prepared.layer_count,
            target_layer: layer,
            texels,
        };
        for (&chart, sites) in charts.iter().zip(&walked) {
            let mut gated = Vec::new();
            for_each_lit_texel(&shared, &partition, chart, |centre, lifted| {
                gated.push((centre, lifted));
            });
            let expected: Vec<(Vec3, Vec3)> = sites
                .iter()
                .map(|&(_, centre, lifted)| (centre, lifted))
                .collect();
            assert!(!expected.is_empty(), "chart {chart} walks texels");
            assert_eq!(gated, expected, "chart {chart} on layer {layer}");
        }
    }
}

// ---- Mid-travel pose placement (mover probe channel) ----

use std::sync::Arc;

use super::placement::{AUTO_POSE_CAP, MAX_POSES, even_knots, knot, pose_count};
use crate::mover_probe_channel::{
    NearFieldDomain, PosedMovers, PosedScene, PosedSolid, pose_held_bytes, sided_box_brush,
};
use postretro_physics::kinematic_mover::MoverPathArcLengths;
use postretro_test_log_capture::LogCapture;

/// Texture names no mover side matches: the pose costs read none.
const NO_TEXTURES: TextureNamesSection = TextureNamesSection { names: Vec::new() };

/// A 1 m cube on a path of `points`, waypoints `w0`, `w1`, ….
fn cube_on_path(points: &[DVec3], light_poses: Option<u32>) -> MoverPoses {
    let (mut poses, cube) = unplaced_cube_on_path(points, light_poses);
    poses
        .place_poses(
            std::slice::from_ref(&cube),
            1.0,
            &ProbeGridLayout::no_probes(),
        )
        .expect("a cube with no probes places");
    poses
}

/// [`cube_on_path`] resolved to its termini, before placement.
fn unplaced_cube_on_path(
    points: &[DVec3],
    light_poses: Option<u32>,
) -> (MoverPoses, MapKinematicMover) {
    let mut cube = mover(0, "lift", "w0", vec![box_brush(DVec3::ZERO, DVec3::ONE)]);
    cube.light_poses = light_poses;
    let waypoints: Vec<MapKinematicWaypoint> = points
        .iter()
        .enumerate()
        .map(|(index, &origin)| {
            let next = if index + 1 < points.len() {
                format!("w{}", index + 1)
            } else {
                String::new()
            };
            waypoint(&format!("w{index}"), &next, origin)
        })
        .collect();
    let poses = MoverPoses::resolve(std::slice::from_ref(&cube), &waypoints);
    (poses, cube)
}

#[test]
fn automatic_pose_count_is_one_per_probe_spacing_plus_one_capped_at_sixteen() {
    for (length, count, capped_from) in [
        (0.0, 2, None),
        (0.4, 2, None),
        (1.0, 2, None),
        (4.4704, 6, None),
        (6.5024, 8, None),
        (15.0, 16, None),
        (15.5, AUTO_POSE_CAP, Some(17)),
        (50.0, AUTO_POSE_CAP, Some(51)),
    ] {
        let placed = pose_count(length, 1.0, None);
        assert_eq!(placed.count, count, "path {length} m");
        assert_eq!(placed.capped_from, capped_from, "path {length} m");
    }
    let authored = pose_count(50.0, 1.0, Some(20));
    assert_eq!((authored.count, authored.capped_from), (20, None));
    assert_eq!(
        pose_count(50.0, 1.0, Some(2)).count,
        2,
        "2 bakes the termini only"
    );
    assert_eq!(even_knots(5), vec![0.0, 0.25, 0.5, 0.75, 1.0]);
}

#[test]
fn mid_poses_sit_at_even_arc_length_by_the_runtimes_rule_and_termini_are_unchanged() {
    // Unequal segments with a degenerate one between: 1 m along +x, a
    // repeated waypoint, then 3 m along +y. Four metres want five poses.
    let points = [
        DVec3::new(2.0, 0.0, 0.0),
        DVec3::new(3.0, 0.0, 0.0),
        DVec3::new(3.0, 0.0, 0.0),
        DVec3::new(3.0, 3.0, 0.0),
    ];
    let placed = cube_on_path(&points, None);
    let termini_only = cube_on_path(&points, Some(2));
    let lift = &placed.analysed[0];
    assert_eq!(lift.knots, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_eq!(lift.poses.len(), 5);
    let reference = &termini_only.analysed[0];
    assert_eq!(reference.poses.len(), 2);
    for terminus in Terminus::BOTH {
        let (placed_bounds, reference_bounds) = (
            &lift.pose(terminus).bounds,
            &reference.pose(terminus).bounds,
        );
        assert_eq!(
            (placed_bounds.min, placed_bounds.max),
            (reference_bounds.min, reference_bounds.max),
            "{} terminus keeps its exact pose",
            terminus.label()
        );
        assert_eq!(lift.pose(terminus).name, reference.pose(terminus).name);
    }
    let runtime_path: Vec<Vec3> = points.iter().map(|p| p.as_vec3()).collect();
    let arc = MoverPathArcLengths::from_waypoints(&runtime_path);
    for (index, &t) in lift.knots.iter().enumerate().skip(1).take(3) {
        let at = arc
            .point_at(t)
            .expect("a mid fraction on a path with length")
            .position;
        let offset = (at - runtime_path[0]).as_dvec3();
        assert_eq!(
            lift.poses[index].bounds.min, offset,
            "pose {index} at t {t}"
        );
        assert_eq!(lift.poses[index].name, format!("t {t:.2}"));
    }
    // t 0.25 is the end of the 1 m leg, past the degenerate segment; t 0.5
    // is 1 m up the 3 m leg.
    assert_eq!(lift.poses[1].bounds.min, DVec3::new(1.0, 0.0, 0.0));
    assert!((lift.poses[2].bounds.min - DVec3::new(1.0, 1.0, 0.0)).length() < 1.0e-6);

    // A zero-length path bakes its two coincident termini, as before.
    let still = cube_on_path(&[DVec3::ONE, DVec3::ONE], None);
    assert_eq!(still.analysed[0].poses.len(), 2);
    assert_eq!(still.analysed[0].knots, vec![0.0, 1.0]);
}

#[test]
fn a_path_past_the_cap_spreads_sixteen_poses_and_warns_once_naming_the_mover() {
    let capture = LogCapture::start();
    let exactly = cube_on_path(&[DVec3::ZERO, DVec3::new(15.0, 0.0, 0.0)], None);
    assert_eq!(exactly.analysed[0].poses.len(), 16);
    capture.assert_not_logged(log::Level::Warn, "light_poses");

    let long = cube_on_path(&[DVec3::ZERO, DVec3::new(15.5, 0.0, 0.0)], None);
    assert_eq!(long.analysed[0].poses.len(), 16);
    assert_eq!(
        *long.analysed[0].knots.last().unwrap(),
        1.0,
        "spread over the full path"
    );
    capture.assert_logged_once(log::Level::Warn, "kinematic_mover 'lift'");
    capture.assert_logged_once(log::Level::Warn, "1.03 m apart");
    capture.assert_logged_once(log::Level::Warn, "`light_poses`");
    capture.clear();

    let authored = cube_on_path(&[DVec3::ZERO, DVec3::new(15.5, 0.0, 0.0)], Some(20));
    assert_eq!(authored.analysed[0].poses.len(), 20);
    capture.assert_not_logged(log::Level::Warn, "light_poses");
}

#[test]
fn near_field_domain_is_the_swept_brushes_widened_by_lift_and_one_spacing() {
    // The cube sweeps x 0..4 (1 m cube over a 3 m leg), y and z 0..1.
    let poses = cube_on_path(&[DVec3::ZERO, DVec3::new(3.0, 0.0, 0.0)], None);
    let domain = NearFieldDomain::new(&poses.analysed[0], 1.0);
    for inside in [
        Vec3::new(2.0, 0.5, 0.5),
        Vec3::new(-0.9, 0.5, 0.5),
        Vec3::new(4.9, 1.9, 1.9),
        Vec3::new(2.0, -1.0, 0.5),
    ] {
        assert!(domain.contains(inside), "{inside} is near the sweep");
    }
    for outside in [
        Vec3::new(5.1, 0.5, 0.5),
        Vec3::new(2.0, 2.1, 0.5),
        Vec3::new(2.0, 0.5, -1.1),
    ] {
        assert!(
            !domain.contains(outside),
            "{outside} is past the near field"
        );
    }
    // A bent path sweeps its legs, not their joint bounds: the corner's far
    // side stays outside.
    let bent = cube_on_path(
        &[
            DVec3::ZERO,
            DVec3::new(4.0, 0.0, 0.0),
            DVec3::new(4.0, 4.0, 0.0),
        ],
        None,
    );
    let domain = NearFieldDomain::new(&bent.analysed[0], 1.0);
    assert!(domain.contains(Vec3::new(4.5, 4.5, 0.5)));
    assert!(
        !domain.contains(Vec3::new(0.5, 4.5, 0.5)),
        "inside the hull, far from both legs"
    );
}

#[test]
fn knots_stay_strictly_ascending_up_to_the_most_poses_and_one_more_collapses_the_last_two() {
    // Knots crowd closest below 1, where the f32 spacing is widest.
    let last = MAX_POSES - 1;
    assert_eq!(last, 1 << 24);
    assert!(knot(last - 1, last) < knot(last, last));
    assert_eq!(knot(last, last), 1.0);
    let past = MAX_POSES;
    assert_eq!(
        knot(past - 1, past),
        knot(past, past),
        "one more pose rounds its last two knots onto 1"
    );
}

#[test]
fn a_light_poses_past_the_most_poses_fails_by_name_before_placement() {
    let path = [DVec3::ZERO, DVec3::new(3.0, 0.0, 0.0)];
    for count in [MAX_POSES + 1, u32::MAX] {
        let (poses, cube) = unplaced_cube_on_path(&path, Some(count));
        // The check reads the count alone, so it refuses at once whatever
        // the budget, and nothing is placed.
        let error = poses
            .admit_pose_counts(std::slice::from_ref(&cube), &NO_TEXTURES, u64::MAX)
            .expect_err("past the most poses")
            .to_string();
        let wanted: [&str; 4] = [
            "kinematic_mover 'lift'",
            &format!("`light_poses` {count}"),
            &MAX_POSES.to_string(),
            "Lower `light_poses`",
        ];
        for named in wanted {
            assert!(error.contains(named), "{named:?} in {error}");
        }
        assert_eq!(poses.analysed[0].poses.len(), 2);
    }
    // The most poses itself is not this check's to refuse.
    let (poses, cube) = unplaced_cube_on_path(&path, Some(MAX_POSES));
    poses
        .admit_pose_counts(std::slice::from_ref(&cube), &NO_TEXTURES, u64::MAX)
        .expect("the most poses keeps its knots apart");
}

#[test]
fn an_authored_count_whose_poses_alone_pass_the_budget_fails_by_name_before_the_sh_base_gate() {
    let path = [DVec3::ZERO, DVec3::new(3.0, 0.0, 0.0)];
    let (poses, cube) = unplaced_cube_on_path(&path, Some(100));
    let error = poses
        .admit_pose_counts(std::slice::from_ref(&cube), &NO_TEXTURES, 1024)
        .expect_err("100 posed cubes hold more than 1 KiB")
        .to_string();
    for named in [
        "mover poses' working set refused before the SH base gate",
        "past the `--working-set-max-size` budget of 1024 bytes",
        "kinematic_mover 'lift'",
        "`light_poses`",
    ] {
        assert!(error.contains(named), "{named:?} in {error}");
    }
    poses
        .admit_pose_counts(std::slice::from_ref(&cube), &NO_TEXTURES, 16 << 30)
        .expect("a default budget holds 100 poses");
    // An automatic count is the SH base gate's to price, after placement.
    let (automatic, cube) = unplaced_cube_on_path(&path, None);
    automatic
        .admit_pose_counts(std::slice::from_ref(&cube), &NO_TEXTURES, 0)
        .expect("an automatic count is not refused here");
}

/// A sided 1 m cube, `light_poses` `count`, on a 3 m path, resolved to its
/// termini.
fn unplaced_sided_cube(count: u32) -> (MoverPoses, MapKinematicMover) {
    let mut cube = mover(
        0,
        "lift",
        "w0",
        vec![sided_box_brush(DVec3::ZERO, DVec3::ONE)],
    );
    cube.light_poses = Some(count);
    let waypoints = [
        waypoint("w0", "w1", DVec3::ZERO),
        waypoint("w1", "", DVec3::new(3.0, 0.0, 0.0)),
    ];
    let poses = MoverPoses::resolve(std::slice::from_ref(&cube), &waypoints);
    (poses, cube)
}

#[test]
fn a_pose_costs_its_knot_placed_pose_posed_solid_and_patches() {
    let (poses, cube) = unplaced_sided_cube(2);
    let terminus = poses.analysed[0].pose(Terminus::First);
    // The terminus's solid as the compile resolves it.
    let resolved = PosedMovers::resolve(&poses, std::slice::from_ref(&cube), &NO_TEXTURES)
        .expect("the cube is a map mover");
    let solid = &resolved.movers()[0].solids[0];
    let patches = PosedScene::new(Arc::clone(solid), 0)
        .expect("a cube's sides fit the patch cap")
        .patches
        .heap_bytes();
    assert!(
        solid.heap_bytes() > 0 && patches > 0,
        "the cube's sides carry geometry and patches"
    );
    let knot = size_of::<f32>() as u64;
    let placed = size_of::<super::pose::Pose>() as u64 + terminus.brush_heap_bytes();
    let held_solid =
        (size_of::<Arc<PosedSolid>>() + 2 * size_of::<usize>() + size_of::<PosedSolid>()) as u64
            + solid.pose().brush_heap_bytes()
            + solid.heap_bytes();
    let scene = size_of::<PosedScene>() as u64 + patches;
    assert_eq!(
        pose_held_bytes(&cube, terminus, &NO_TEXTURES),
        knot + placed + held_solid + scene,
    );
}

#[test]
fn a_unit_box_at_the_most_poses_is_refused_at_the_default_budget() {
    let (poses, cube) = unplaced_sided_cube(MAX_POSES);
    let per_pose = pose_held_bytes(&cube, poses.analysed[0].pose(Terminus::First), &NO_TEXTURES);
    let default_budget: u64 = 16 << 30;
    // A sided unit box holds 4,784 bytes a pose on a 64-bit build, its
    // patches and posed geometry most of it, so 2^24 + 1 poses hold about
    // 80.3 GB: past 16 GiB, whose break-even is just under 1,024 bytes a
    // pose.
    assert!(
        per_pose * u64::from(MAX_POSES) > default_budget,
        "{per_pose} bytes a pose"
    );
    let error = poses
        .admit_pose_counts(std::slice::from_ref(&cube), &NO_TEXTURES, default_budget)
        .expect_err("the most poses of a unit box pass 16 GiB")
        .to_string();
    for named in [
        "mover poses' working set refused before the SH base gate",
        "kinematic_mover 'lift'",
        &format!(
            "({MAX_POSES} poses, {} bytes)",
            per_pose * u64::from(MAX_POSES)
        ),
        "--working-set-max-size",
    ] {
        assert!(error.contains(named), "{named:?} in {error}");
    }
    assert_eq!(poses.analysed[0].poses.len(), 2, "nothing is placed");
}

// Regression: each mover's authored count was checked alone against the
// whole budget, so several large counts together passed and then ran out of
// memory before any named error.
#[test]
fn authored_counts_that_each_fit_alone_but_not_together_fail_naming_every_mover() {
    let count = 100;
    let names = ["lift_a", "lift_b", "lift_c"];
    let movers: Vec<MapKinematicMover> = names
        .iter()
        .enumerate()
        .map(|(id, name)| {
            let mut cube = mover(
                id as u32,
                name,
                "w0",
                vec![box_brush(DVec3::ZERO, DVec3::ONE)],
            );
            cube.light_poses = Some(count);
            cube
        })
        .collect();
    let waypoints = [
        waypoint("w0", "w1", DVec3::ZERO),
        waypoint("w1", "", DVec3::new(3.0, 0.0, 0.0)),
    ];
    let poses = MoverPoses::resolve(&movers, &waypoints);
    assert_eq!(poses.analysed.len(), 3);
    let each = pose_held_bytes(
        &movers[0],
        poses.analysed[0].pose(Terminus::First),
        &NO_TEXTURES,
    ) * u64::from(count);
    // Room for two movers' poses and a half, so any one alone fits.
    let budget = each * 5 / 2;
    for single in &movers {
        poses
            .admit_pose_counts(std::slice::from_ref(single), &NO_TEXTURES, budget)
            .expect("one mover's poses fit the budget alone");
    }
    poses
        .admit_pose_counts(&movers[..2], &NO_TEXTURES, budget)
        .expect("two movers' poses fit together");
    let error = poses
        .admit_pose_counts(&movers, &NO_TEXTURES, budget)
        .expect_err("three movers' poses together pass the budget")
        .to_string();
    let total = (each * 3).to_string();
    let budget_named = format!("budget of {budget} bytes");
    let mut wanted = vec![
        "mover poses' working set refused before the SH base gate",
        total.as_str(),
        budget_named.as_str(),
        "`light_poses`",
        "--working-set-max-size",
    ];
    let labels: Vec<String> = names
        .iter()
        .map(|name| format!("kinematic_mover '{name}' ({count} poses"))
        .collect();
    wanted.extend(labels.iter().map(String::as_str));
    for named in wanted {
        assert!(error.contains(named), "{named:?} in {error}");
    }
    // Equal costs keep mover-id order.
    let first = error.find("lift_a").expect("lift_a named");
    let last = error.find("lift_c").expect("lift_c named");
    assert!(first < last, "{error}");
}

#[test]
fn the_largest_authored_pose_cost_is_named_first() {
    let waypoints = [
        waypoint("w0", "w1", DVec3::ZERO),
        waypoint("w1", "", DVec3::new(3.0, 0.0, 0.0)),
    ];
    let mut small = mover(0, "small", "w0", vec![box_brush(DVec3::ZERO, DVec3::ONE)]);
    small.light_poses = Some(10);
    let mut large = mover(1, "large", "w0", vec![box_brush(DVec3::ZERO, DVec3::ONE)]);
    large.light_poses = Some(1000);
    // An automatic mover contributes nothing and is not named.
    let automatic = mover(2, "auto", "w0", vec![box_brush(DVec3::ZERO, DVec3::ONE)]);
    let movers = [small, large, automatic];
    let poses = MoverPoses::resolve(&movers, &waypoints);
    let error = poses
        .admit_pose_counts(&movers, &NO_TEXTURES, 0)
        .expect_err("any authored count passes a zero budget")
        .to_string();
    let large_at = error.find("'large'").expect("large named");
    let small_at = error.find("'small'").expect("small named");
    assert!(large_at < small_at, "{error}");
    assert!(!error.contains("'auto'"), "{error}");
}

// --- area lights ------------------------------------------------------------

/// The twelve outward triangles of an axis-aligned box.
fn box_triangles(min: [f32; 3], max: [f32; 3]) -> Vec<[[f32; 3]; 3]> {
    let corner = |i: usize| {
        [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ]
    };
    let quads = [
        [0, 4, 6, 2],
        [1, 3, 7, 5],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 2, 3, 1],
        [4, 5, 7, 6],
    ];
    quads
        .iter()
        .flat_map(|q| {
            [
                [corner(q[0]), corner(q[1]), corner(q[2])],
                [corner(q[0]), corner(q[2]), corner(q[3])],
            ]
        })
        .collect()
}

/// Per terminus, the floor texels at `centres` the light's gate counts.
fn gated_texels(poses: &MoverPoses, light: &MapLight, centres: &[Vec3]) -> [u64; 2] {
    let candidates = light_candidates(light, poses);
    assert_eq!(candidates.len(), 1, "the door is a candidate");
    let mut gate = TexelGate::new(poses, light, &candidates);
    let lo = centres.iter().copied().fold(Vec3::INFINITY, Vec3::min) - Vec3::splat(0.1);
    let hi = centres.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max) + Vec3::splat(0.1);
    assert!(gate.begin_chart((lo, hi)), "the door lies between");
    for &centre in centres {
        gate.add_texel(centre, centre + Vec3::Y * RAY_EPSILON, 0);
    }
    match gate.finish().as_slice() {
        [] => [0, 0],
        [mover] => mover.gated,
        movers => panic!("one mover gated: {movers:?}"),
    }
}

// AC 20: a door between a light wrapping all four sides of a pillar and the
// floor it lights, and a plate under a flush ceiling panel, are gated
// against that light: the gate counts the texels and probes each shades at
// the terminus where it stands between, and none where it has moved away.
// Every segment ends on a lifted polygon sample, so the static trace from a
// probe stays clear though the pillar light's centroid lies in solid.
#[test]
fn a_mover_between_an_area_light_and_what_it_lights_is_gated() {
    use crate::area_light::test_lights::{area_light, ceiling_panel, pillar_sides};

    // A pillar wrapped 0.5 to 1.5 m up, a door slab north of it sliding 5 m
    // along +x, and floor texels and probes north of the door.
    let pillar = area_light(pillar_sides(0.0, 0.0, 0.25, [0.5, 1.5]), 1.0, None);
    let movers = vec![mover(
        0,
        "door",
        "shut",
        vec![box_brush(
            DVec3::new(-1.0, 0.0, 0.6),
            DVec3::new(1.0, 2.0, 0.7),
        )],
    )];
    let waypoints = vec![
        waypoint("shut", "open", DVec3::new(0.0, 1.0, 0.65)),
        waypoint("open", "", DVec3::new(5.0, 1.0, 0.65)),
    ];
    let door = MoverPoses::resolve(&movers, &waypoints);
    let floor: Vec<Vec3> = [-0.2, 0.0, 0.2].map(|x| Vec3::new(x, 0.0, 1.5)).to_vec();
    assert_eq!(gated_texels(&door, &pillar, &floor), [3, 0]);
    let world_min = DVec3::new(-0.4, 1.0, 1.5);
    let layout = ProbeGridLayout {
        origin: world_min,
        lattice_min: [0; 3],
        dims: [5, 1, 1],
        cell_size: [0.2; 3],
        far_sentinel: 1.0,
        probe_positions: (0..5)
            .map(|x| world_min + DVec3::X * 0.2 * f64::from(x))
            .collect(),
        validity: vec![1; 5],
    };
    let geometry = geometry_of(&box_triangles([-0.25, 0.0, -0.25], [0.25, 2.0, 0.25]));
    let (bvh, primitives, _) = build_bvh(&geometry).expect("bvh");
    let lights = [GateLight {
        source_index: 0,
        light: &pillar,
    }];
    let probes = gate_probes(
        &door,
        &lights,
        &ProbeScene {
            layout: &layout,
            bvh: &bvh,
            primitives: &primitives,
            geometry: &geometry,
        },
        &BakeControl::unrestricted(),
    );
    assert_eq!(probes.len(), 1, "the pillar light gates probes");
    assert_eq!(probes[0].movers[0].gated, [5, 0]);

    // A 2 × 2 m panel flush in a ceiling 3 m up over the probe line, the
    // plate between at its first waypoint and 100 m up at its last.
    let panel = area_light(
        vec![ceiling_panel([-1.0, 1.0], [-1.0, 1.0], 3.0)],
        1.0,
        None,
    );
    let ceiling = [
        [[-6.0, 3.0, -6.0], [6.0, 3.0, -6.0], [6.0, 3.0, 6.0]],
        [[-6.0, 3.0, -6.0], [6.0, 3.0, 6.0], [-6.0, 3.0, 6.0]],
    ];
    assert_eq!(gated_probes(panel.clone(), &probe_line(), &ceiling), [9, 0]);
    let floor: Vec<Vec3> = [-1.0, 0.0, 1.0].map(|x| Vec3::new(x, 0.0, 0.0)).to_vec();
    assert_eq!(gated_texels(&plate_over_probes(), &panel, &floor), [3, 0]);
}
