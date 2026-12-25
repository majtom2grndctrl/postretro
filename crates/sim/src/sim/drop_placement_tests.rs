// Where a drop lands, and what keeps it on the pawn's side or in hand.
// See: context/lib/entity_model.md §7

use glam::{Quat, Vec3};
use postretro_level_format::blocking_volumes::BlockedBodies;

use super::drop_placement::{DropCarrier, Dropped, resolve_drop_position};
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider};
use crate::collision::test_drawn::drawn_boxes;
use crate::collision::test_movers::{DoorPoses, door_slab};
use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence};
use crate::collision::test_volumes::volume_box;
use crate::collision::{
    CollisionCapsule, CollisionWorld, MovingBody, SKIN_DISTANCE, sphere_fits_world,
};

const GROUND: (Vec3, Vec3) = (Vec3::new(-9.0, -1.0, -9.0), Vec3::new(9.0, 0.0, 9.0));
/// Touch radii from a small trinket's to a shipped weapon's.
const RADII: [f32; 4] = [0.1, 0.2, 0.3, 1.0];
const ENEMY: CollisionCapsule = CollisionCapsule {
    radius: 0.35,
    half_height: 0.55,
};

/// The shipped player standing on y = 0 at the origin, facing -Z.
fn standing() -> DropCarrier {
    carrier(CollisionCapsule::new(0.2, 0.8))
}

fn carrier(capsule: CollisionCapsule) -> DropCarrier {
    DropCarrier {
        center: Vec3::Y * (capsule.half_height + capsule.radius + SKIN_DISTANCE),
        facing: Quat::IDENTITY,
        capsule,
        step_height: 0.5,
    }
}

struct Scene {
    world: CollisionWorld,
    movers: Vec<MoverCollider>,
    poses: DoorPoses,
}

impl Scene {
    fn still(world: CollisionWorld) -> Self {
        Self {
            world,
            movers: Vec::new(),
            poses: DoorPoses::default(),
        }
    }

    /// Level ground with these boxes drawn on it.
    fn drawn(boxes: &[(Vec3, Vec3)]) -> Self {
        let mut all = vec![GROUND];
        all.extend_from_slice(boxes);
        Self::still(drawn_boxes(&all))
    }

    /// Level ground with one volume on it.
    fn volume(blocks: BlockedBodies, min: Vec3, max: Vec3) -> Self {
        Self::still(
            drawn_boxes(&[GROUND]).with_blocking_volumes_for_test(&[volume_box(blocks, min, max)]),
        )
    }

    /// Level ground with a mover box `size` about `center` in X and Z, its
    /// bottom at `center.y`.
    fn mover(center: Vec3, size: Vec3) -> Self {
        Self {
            world: drawn_boxes(&[GROUND]),
            movers: vec![door_slab(3, size.x * 0.5, size.y, size.z * 0.5)],
            poses: DoorPoses::default().place(3, center, Quat::IDENTITY),
        }
    }

    fn resolve(&self, carrier: &DropCarrier, dropped: Dropped) -> Option<Vec3> {
        resolve_drop_position(
            &CombinedCollisionWorld::new(
                &self.world,
                &self.movers,
                &self.poses,
                MovingBody::Player,
            ),
            carrier,
            dropped,
        )
    }

    fn drop_item(&self, radius: f32) -> Option<Vec3> {
        self.resolve(&standing(), Dropped::Item { radius })
    }

    fn drop_enemy(&self) -> Option<Vec3> {
        self.resolve(&standing(), Dropped::Enemy(ENEMY))
    }
}

/// A thin upright box across the way, its near face `gap` ahead.
fn across(gap: f32, bottom: f32, top: f32) -> (Vec3, Vec3) {
    (
        Vec3::new(-9.0, bottom, -gap - 0.025),
        Vec3::new(9.0, top, -gap),
    )
}

fn volume_across(blocks: BlockedBodies, gap: f32) -> Scene {
    let (min, max) = across(gap, 0.0, 4.0);
    Scene::volume(blocks, min, max)
}

/// Gaps from the pawn's axis to a barrier: from pressed against it to past
/// every spot a drop tries.
fn gaps() -> impl Iterator<Item = f32> {
    (0..37).map(|step| 0.22 + step as f32 * 0.05)
}

fn floor_spot(radius: f32, ahead: f32) -> Vec3 {
    Vec3::new(0.0, radius + SKIN_DISTANCE, -ahead)
}

#[track_caller]
fn assert_at(position: Option<Vec3>, expected: Vec3) {
    let position = position.expect("the drop lands");
    assert!(
        position.distance(expected) < 1.0e-4,
        "{position} instead of {expected}"
    );
}

#[test]
fn drop_over_a_grate_rests_on_the_grate_not_the_floor_beneath() {
    let layer = |top: f32| {
        (
            Vec3::new(-20.0, top - 0.1, -20.0),
            Vec3::new(20.0, top, 20.0),
        )
    };
    let (grate, floor) = (layer(0.0), layer(-1.0));
    let scene = Scene::still(
        SurfacedLevel::default()
            .with_box(grate.0, grate.1, fence())
            .with_box(floor.0, floor.1, TextureSurface::Opaque)
            .build(),
    );
    assert_at(scene.drop_item(0.1), floor_spot(0.1, 1.0));
}

#[test]
fn an_item_never_lands_past_what_stops_the_pawn() {
    type Barrier = fn(f32) -> Scene;
    let barriers: [(&str, Barrier); 6] = [
        ("a thin drawn wall", |gap| {
            Scene::drawn(&[across(gap, 0.0, 4.0)])
        }),
        ("a waist-high wall", |gap| {
            Scene::drawn(&[across(gap, 0.0, 1.0)])
        }),
        ("a window", |gap| {
            Scene::drawn(&[across(gap, 0.0, 1.0), across(gap, 1.6, 4.0)])
        }),
        ("a volume that stops players", |gap| {
            volume_across(BlockedBodies::PLAYERS, gap)
        }),
        ("a volume that stops everyone", |gap| {
            volume_across(BlockedBodies::EVERYONE, gap)
        }),
        ("a closed door", |gap| {
            Scene::mover(Vec3::new(0.0, 0.0, -gap - 0.05), Vec3::new(8.0, 3.0, 0.1))
        }),
    ];
    for (name, barrier) in barriers {
        for radius in RADII {
            let (mut near, mut in_hand) = (0, 0);
            for gap in gaps() {
                match barrier(gap).drop_item(radius) {
                    Some(at) => {
                        assert!(
                            at.z > -gap,
                            "{name} {gap} m ahead: a {radius} m item landed past it, at {at}"
                        );
                        near += 1;
                    }
                    None => in_hand += 1,
                }
            }
            assert!(in_hand > 0, "{name}: no room when it is close");
            assert!(near > 0, "{name}: a {radius} m item lands before it");
        }
    }
}

#[test]
fn an_item_dropped_in_mid_jump_never_lands_past_a_barrier_the_jump_does_not_clear() {
    for blocks in [BlockedBodies::PLAYERS, BlockedBodies::EVERYONE] {
        for top in [1.2, 1.3, 1.4, 1.5] {
            for (gap, feet) in
                gaps().flat_map(|gap| (1..=29).map(move |up| (gap, up as f32 * 0.04)))
            {
                let (min, max) = across(gap, 0.0, top);
                let mut jumping = standing();
                jumping.center.y += feet;
                if let Some(at) =
                    Scene::volume(blocks, min, max).resolve(&jumping, Dropped::Item { radius: 0.1 })
                {
                    assert!(
                        at.z > -gap,
                        "{top} m barrier, feet {feet} m up: landed at {at}"
                    );
                }
            }
        }
    }
    // Over open floor it lands as it does from the ground.
    let mut jumping = standing();
    jumping.center.y += 0.8;
    assert_at(
        Scene::drawn(&[]).resolve(&jumping, Dropped::Item { radius: 0.1 }),
        floor_spot(0.1, 1.0),
    );
}

#[test]
fn an_item_drops_past_what_does_not_stop_the_pawn() {
    for radius in RADII {
        assert_at(Scene::drawn(&[]).drop_item(radius), floor_spot(radius, 1.0));
        assert_at(
            volume_across(BlockedBodies::NPCS, 0.5).drop_item(radius),
            floor_spot(radius, 1.0),
        );
    }
    // A curb the pawn steps over; the item's own sphere must still clear it.
    for radius in [0.1, 0.2, 0.3] {
        assert_at(
            Scene::drawn(&[across(0.4, 0.0, 0.3)]).drop_item(radius),
            floor_spot(radius, 1.0),
        );
    }
}

#[test]
fn an_item_never_rests_on_a_volumes_top_or_inside_it() {
    // Low enough to step onto, under every spot a drop tries.
    let (min, max) = (Vec3::new(-9.0, 0.0, -2.0), Vec3::new(9.0, 0.3, -0.4));
    for radius in RADII {
        for blocks in [BlockedBodies::PLAYERS, BlockedBodies::EVERYONE] {
            assert_eq!(Scene::volume(blocks, min, max).drop_item(radius), None);
        }
        assert_at(
            Scene::volume(BlockedBodies::NPCS, min, max).drop_item(radius),
            floor_spot(radius, 1.0),
        );
    }
}

#[test]
fn an_item_never_lands_in_a_pit_a_volume_covers() {
    let pit = || {
        drawn_boxes(&[
            (Vec3::new(-9.0, -2.0, -0.4), Vec3::new(9.0, 0.0, 9.0)),
            (Vec3::new(-9.0, -2.0, -9.0), Vec3::new(9.0, -0.8, -0.4)),
        ])
    };
    let covered = |blocks| {
        Scene::still(pit().with_blocking_volumes_for_test(&[volume_box(
            blocks,
            Vec3::new(-9.0, -0.1, -9.0),
            Vec3::new(9.0, 0.0, -0.4),
        )]))
    };
    for radius in [0.1, 0.2, 0.3] {
        let bottom = floor_spot(radius, 1.0) - Vec3::Y * 0.8;
        assert_at(Scene::still(pit()).drop_item(radius), bottom);
        assert_at(covered(BlockedBodies::NPCS).drop_item(radius), bottom);
        assert_eq!(covered(BlockedBodies::PLAYERS).drop_item(radius), None);

        // Standing on the cover, over the pit.
        let mut on_the_cover = standing();
        on_the_cover.center.z = -3.0;
        assert_eq!(
            covered(BlockedBodies::PLAYERS).resolve(&on_the_cover, Dropped::Item { radius }),
            None
        );
    }
}

#[test]
fn a_drop_on_a_lift_goes_through_the_deck_to_a_floor_in_reach_or_stays_in_hand() {
    let on_deck = |top: f32| {
        let lift = Scene::mover(Vec3::Y * (top - 0.2), Vec3::new(8.0, 0.2, 8.0));
        let bare = Scene::drawn(&[]);
        let mut pawn = standing();
        pawn.center.y += top;
        RADII.map(|radius| {
            let dropped = Dropped::Item { radius };
            let through = lift.resolve(&pawn, dropped);
            assert_eq!(through, bare.resolve(&pawn, dropped), "the deck is no bar");
            through
        })
    };
    for top in [0.2, 0.5, 0.9] {
        for (position, radius) in on_deck(top).into_iter().zip(RADII) {
            assert_at(position, floor_spot(radius, 1.0));
        }
    }
    assert_eq!(on_deck(1.2), [None; 4], "the floor is out of reach");
}

#[test]
fn a_pawn_against_a_wall_still_drops_along_it_and_away_from_it() {
    let world = Scene::drawn(&[across(0.22, 0.0, 4.0)]);
    let item = Dropped::Item { radius: 0.1 };
    let facing = |yaw: f32| DropCarrier {
        facing: Quat::from_rotation_y(yaw),
        ..standing()
    };
    assert_eq!(world.resolve(&facing(0.0), item), None);
    let rest = 0.1 + SKIN_DISTANCE;
    for (yaw, ahead) in [
        (std::f32::consts::PI, Vec3::Z),
        (std::f32::consts::FRAC_PI_2, Vec3::NEG_X),
        (-std::f32::consts::FRAC_PI_2, Vec3::X),
    ] {
        assert_at(world.resolve(&facing(yaw), item), ahead + Vec3::Y * rest);
    }
}

#[test]
fn a_crouched_pawn_drops_past_a_curb_and_not_past_a_waist_high_wall() {
    let crouched = carrier(CollisionCapsule::new(0.2, 0.4));
    let item = Dropped::Item { radius: 0.1 };
    assert_at(
        Scene::drawn(&[across(0.4, 0.0, 0.3)]).resolve(&crouched, item),
        floor_spot(0.1, 1.0),
    );
    assert_eq!(
        Scene::drawn(&[across(0.4, 0.0, 1.0)]).resolve(&crouched, item),
        None
    );
    // A vent just over its crown is no bar to it.
    let vent = (Vec3::new(-9.0, 1.25, -9.0), Vec3::new(9.0, 3.0, 9.0));
    assert_at(
        Scene::drawn(&[vent]).resolve(&crouched, item),
        floor_spot(0.1, 1.0),
    );
}

#[test]
fn a_pawn_inside_a_movers_hull_drops_within_it_and_not_through_its_side() {
    let hull = |length: f32| Scene::mover(Vec3::Y * -0.5, Vec3::new(6.0, 4.0, length));
    assert_at(hull(6.0).drop_item(0.1), floor_spot(0.1, 1.0));
    assert_eq!(hull(1.2).drop_item(0.1), None);
}

#[test]
fn an_item_dropped_uphill_lands_on_the_slope() {
    // 40°, rising ahead of the pawn; it stands with its lower cap touching.
    let slope = 40.0_f32.to_radians();
    let rise = slope.tan();
    let world = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-9.0, -9.0 * rise, 9.0),
            Vec3::new(9.0, -9.0 * rise, 9.0),
            Vec3::new(9.0, 9.0 * rise, -9.0),
            Vec3::new(-9.0, 9.0 * rise, -9.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    );
    let mut pawn = standing();
    pawn.center.y = pawn.capsule.half_height + (pawn.capsule.radius + SKIN_DISTANCE) / slope.cos();
    let normal = Vec3::new(0.0, slope.cos(), slope.sin());
    let ahead = Vec3::new(0.0, rise, -1.0);
    assert_at(
        Scene::still(world).resolve(&pawn, Dropped::Item { radius: 0.2 }),
        ahead + normal * (0.2 + SKIN_DISTANCE),
    );
}

#[test]
fn drop_lands_on_walkable_floor_one_metre_ahead() {
    assert_at(Scene::drawn(&[]).drop_item(0.1), floor_spot(0.1, 1.0));
}

// Regression: vertical lift left dropped spheres intersecting inclined floors.
#[test]
fn drop_on_inclined_walkable_floor_offsets_along_normal_with_clearance() {
    let slope = 0.3_f32;
    let surface_y = |x: f32| slope * x;
    let scene = Scene::still(CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-100.0, surface_y(-100.0), -100.0),
            Vec3::new(100.0, surface_y(100.0), -100.0),
            Vec3::new(100.0, surface_y(100.0), 100.0),
            Vec3::new(-100.0, surface_y(-100.0), 100.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    ));
    let radius = 0.5;

    let position = scene.drop_item(radius);

    let normal = Vec3::new(-slope, 1.0, 0.0).normalize();
    assert_at(position, Vec3::NEG_Z + normal * (radius + SKIN_DISTANCE));
    assert!(sphere_fits_world(&scene.world, position.unwrap(), radius));
}

#[test]
fn drop_uses_three_quarter_metre_fallback_when_one_metre_position_is_blocked() {
    // The pawn's own body, not the small item, is what lacks room at one metre.
    assert_at(
        Scene::drawn(&[across(1.1, 0.0, 2.0)]).drop_item(0.1),
        floor_spot(0.1, 0.75),
    );
}

#[test]
fn a_dropped_enemy_stands_at_its_own_rest_height() {
    let standing_on = |floor: f32| ENEMY.half_height + ENEMY.radius + SKIN_DISTANCE + floor;
    assert_at(
        Scene::drawn(&[]).drop_enemy(),
        Vec3::new(0.0, standing_on(0.0), -1.0),
    );
    // On a slope across the way its lower cap clears the plane by a skin.
    let slope = 0.3_f32;
    let world = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-9.0, -9.0 * slope, -9.0),
            Vec3::new(9.0, 9.0 * slope, -9.0),
            Vec3::new(9.0, 9.0 * slope, 9.0),
            Vec3::new(-9.0, -9.0 * slope, 9.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    );
    let scene = Scene::still(world);
    let position = scene.drop_enemy().expect("the drop lands");
    let normal = Vec3::new(-slope, 1.0, 0.0).normalize();
    let cap = position - Vec3::Y * ENEMY.half_height;
    assert!((cap.dot(normal) - ENEMY.radius - SKIN_DISTANCE).abs() < 1.0e-4);
}

#[test]
fn a_dropped_enemy_keeps_clear_of_what_stops_npcs() {
    type Barrier = fn(f32) -> Scene;
    let barriers: [(&str, Barrier); 4] = [
        ("a drawn wall", |gap| Scene::drawn(&[across(gap, 0.0, 4.0)])),
        ("a volume that stops NPCs", |gap| {
            volume_across(BlockedBodies::NPCS, gap)
        }),
        ("a volume that stops everyone", |gap| {
            volume_across(BlockedBodies::EVERYONE, gap)
        }),
        ("a closed door", |gap| {
            Scene::mover(Vec3::new(0.0, 0.0, -gap - 0.05), Vec3::new(8.0, 3.0, 0.1))
        }),
    ];
    let near = Vec3::new(0.0, ENEMY.half_height + ENEMY.radius + SKIN_DISTANCE, -0.75);
    for (name, barrier) in barriers {
        // The pawn's own body fits a metre ahead; the wider enemy does not.
        assert_at(barrier(1.3).drop_enemy(), near);
        for gap in gaps() {
            let Some(at) = barrier(gap).drop_enemy() else {
                continue;
            };
            let distance = (at.z + gap + 0.0125).abs();
            assert!(
                distance > ENEMY.radius,
                "{name} {gap} m ahead: the enemy at {at} overlaps it"
            );
        }
    }
    // A metre ahead of a volume that stops only players there is room for it.
    assert_at(
        volume_across(BlockedBodies::PLAYERS, 1.3).drop_enemy(),
        near.with_z(-1.0),
    );
}

#[test]
fn an_enemy_with_no_clear_spot_ahead_stays_in_hand() {
    // A volume filling every spot, and one the pawn cannot carry it through.
    let (min, max) = (Vec3::new(-9.0, 0.0, -3.0), Vec3::new(9.0, 4.0, -0.3));
    assert_eq!(
        Scene::volume(BlockedBodies::NPCS, min, max).drop_enemy(),
        None
    );
    assert_eq!(
        volume_across(BlockedBodies::PLAYERS, 0.3).drop_enemy(),
        None
    );
    assert!(
        volume_across(BlockedBodies::NPCS, 0.3)
            .drop_enemy()
            .is_some_and(|at| at.z == -1.0),
        "the pawn walks an NPC past a volume that does not stop the pawn"
    );
}
