//! A mover across the fixture's doorway: what it seals by the texture it wears,
//! and what a shot and a sightline through it meet, shut and mid-travel.

use glam::{Quat, Vec3};
use postretro_level_loader::{LevelWorld, LoadedKinematicMover, load_prl};
use postretro_physics::collision::moving::{
    CombinedCollisionWorld, MoverCollider, MoverPose, MoverPoseSource,
};
use postretro_physics::collision::shot_queries::{
    cast_sphere_exact_combined, line_of_sight_combined,
};
use postretro_physics::collision::{CollisionWorld, MovingBody, StopRule};

use super::*;

const STONE: &str = "test/concrete_grimey";

/// A brush across the doorway from `foot` to `top`, wearing `texture`.
fn leaf([foot, top]: [i32; 2], texture: &str) -> String {
    format!(
        "{{
( 96 0 0 ) ( 96 1 0 ) ( 96 0 1 ) {texture} 0 0 0 1 1
( 160 0 0 ) ( 160 0 1 ) ( 160 1 0 ) {texture} 0 0 0 1 1
( 0 260 0 ) ( 0 260 1 ) ( 1 260 0 ) {texture} 0 0 0 1 1
( 0 268 0 ) ( 1 268 0 ) ( 0 268 1 ) {texture} 0 0 0 1 1
( 0 0 {foot} ) ( 1 0 {foot} ) ( 0 1 {foot} ) {texture} 0 0 0 1 1
( 0 0 {top} ) ( 0 1 {top} ) ( 1 0 {top} ) {texture} 0 0 0 1 1
}}
"
    )
}

/// The fixture with a gate of `leaves`, which rises out of the doorway, in the
/// fence's place.
fn gated(leaves: &[String]) -> String {
    let map = fixture();
    let start = map.find("// fence: ").expect("the fence is marked");
    let end = start + map[start..].find("\n}\n").expect("the brush closes") + 3;
    format!(
        "{}{}{{
\"classname\" \"kinematic_mover\"
\"name\" \"gate\"
\"path\" \"gate_shut\"
\"speed\" \"1\"
\"move_mode\" \"once\"
\"start_on_spawn\" \"0\"
{}}}
{{
\"classname\" \"kinematic_waypoint\"
\"name\" \"gate_shut\"
\"next\" \"gate_open\"
\"origin\" \"128 264 48\"
}}
{{
\"classname\" \"kinematic_waypoint\"
\"name\" \"gate_open\"
\"origin\" \"128 264 144\"
}}
",
        &map[..start],
        &map[end..],
        leaves.concat()
    )
}

/// The compiled level and its gate.
fn load(leaves: &[String], materials: &str) -> LevelWorld {
    let (_dir, prl) = build(&gated(leaves), materials);
    let world = load_prl(prl.to_str().unwrap()).expect("the level loads");
    assert_eq!(world.kinematic_geometry.movers.len(), 1);
    world
}

fn gate(world: &LevelWorld) -> &LoadedKinematicMover {
    &world.kinematic_geometry.movers[0]
}

/// The corners, in whole map units, of each portal the gate seals. Two levels
/// number their portals apart, so an opening is known by its corners.
fn sealed_openings(world: &LevelWorld) -> Vec<Vec<[i32; 3]>> {
    let sealed = gate(world).sealed_portal_ids.iter();
    let mut openings: Vec<Vec<[i32; 3]>> = sealed
        .map(|&portal| {
            let polygon = &world.portals[portal as usize].polygon;
            let corner = |at: &Vec3| at.to_array().map(|v| (v / UNIT).round() as i32);
            let mut corners: Vec<_> = polygon.iter().map(corner).collect();
            corners.sort_unstable();
            corners
        })
        .collect();
    openings.sort_unstable();
    openings
}

/// The gate standing still at one place.
struct StandingAt(Vec3);

impl MoverPoseSource for StandingAt {
    fn pose(&self, _mover_id: u32) -> Option<MoverPose> {
        let mut pose = MoverPose {
            transform: Default::default(),
            linear_velocity: Vec3::ZERO,
            tick_delta: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            tick_rotation_delta: Quat::IDENTITY,
            carry_yaw: false,
            tick_dt: 1.0 / 60.0,
        };
        pose.transform.position = self.0;
        Some(pose)
    }
}

/// Whether a shot, then a sightline, at map height `height` crosses the gate
/// raised by `lift` map units.
fn crosses(world: &LevelWorld, height: f32, lift: f32) -> [bool; 2] {
    let mover = gate(world);
    let vertices: Vec<Vec3> = mover
        .vertices
        .iter()
        .map(|vertex| Vec3::from(vertex.position))
        .collect();
    let collider = MoverCollider::from_local_triangles(
        mover.mover_id,
        &vertices,
        mover.indices.as_chunks::<3>().0,
    )
    .expect("the gate has a collider")
    .with_face_surfaces(&mover.face_meta, |texture| {
        world.surface_classes.texture(texture as usize)
    });
    let movers = [collider];
    let poses = StandingAt(mover.origin + Vec3::Y * lift * UNIT);

    let rooms = CollisionWorld::from_level(world).expect("the rooms have a collision mesh");
    let world = CombinedCollisionWorld::new(&rooms, &movers, &poses, MovingBody::Nobody);
    let eye = Vec3::from(engine([128.0, 200.0, height]));
    let aim = Vec3::from(engine([128.0, 330.0, height]));
    let (along, distance) = (aim - eye).normalize_and_length();
    let shot =
        cast_sphere_exact_combined(&world, eye, 0.05, along, distance, StopRule::Shots).is_none();
    [
        shot,
        line_of_sight_combined(eye, aim, &world, StopRule::Sight),
    ]
}

#[test]
fn a_cutout_gate_seals_no_portal_and_passes_a_shot_shut_and_mid_travel() {
    let world = load(&[leaf([0, 96], FENCE)], "");
    assert_eq!(gate(&world).sealed_portal_ids, [0u32; 0]);
    // Raised 40 units, the gate still stands across the line.
    for lift in [0.0, 40.0] {
        assert_eq!(crosses(&world, 48.0, lift), [true, true], "raised {lift}");
    }
}

#[test]
fn the_same_gate_retextured_opaque_seals_the_doorway_and_stops_a_shot() {
    let world = load(&[leaf([0, 96], OPAQUE)], "");
    let sealed = &gate(&world).sealed_portal_ids;
    assert!(!sealed.is_empty(), "an opaque gate seals its doorway");
    for lift in [0.0, 40.0] {
        assert_eq!(crosses(&world, 48.0, lift), [false, false], "raised {lift}");
    }
    assert_eq!(
        crosses(&world, 48.0, 90.0),
        [true, true],
        "under the open gate"
    );
}

#[test]
fn a_gate_with_a_glass_panel_seals_the_doorway_only_behind_its_opaque_frame() {
    const SILL: i32 = 32;
    let framed = [leaf([0, SILL], STONE), leaf([SILL, 96], OPAQUE)];
    let world = load(&framed, POLISHED_GLASS);
    let mover = gate(&world);
    let brushes: Vec<u32> = mover
        .face_meta
        .iter()
        .map(|face| face.source_brush)
        .collect();
    assert_eq!(brushes, [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1]);
    for lift in [0.0, 10.0] {
        assert_eq!(crosses(&world, 16.0, lift), [false, false], "the frame");
        assert_eq!(crosses(&world, 64.0, lift), [false, true], "the pane");
    }

    // The frame's own planes cut the doorway's portals at the sill, and the
    // panel cuts none: the doorway above the sill stays open.
    let solid = load(&framed, "");
    let (below, above): (Vec<_>, Vec<_>) = sealed_openings(&solid)
        .into_iter()
        .partition(|opening| opening.iter().all(|&[_, height, _]| height <= SILL));
    assert!(!below.is_empty() && !above.is_empty());
    assert_eq!(sealed_openings(&world), below);
}
