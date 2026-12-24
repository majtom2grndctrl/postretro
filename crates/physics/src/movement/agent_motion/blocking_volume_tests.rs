// Blocking volumes hold an NPC's body as drawn walls do, however it is moved.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/movement.md §1

use glam::{Vec2, Vec3};
use postretro_collision::EnvironmentView;
use postretro_foundation::GroundRef;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};

use super::{AgentCapsule, AgentMotion, collide_and_slide_in_parts};
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_volumes::volume_box;
use crate::collision::{
    COS_WALKABLE, CollisionCapsule, CollisionWorld, MovingBody, OVERLAP_TOLERANCE, SKIN_DISTANCE,
};

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);
const CAPSULE: AgentCapsule = AgentCapsule {
    radius: 0.35,
    half_height: 0.55,
    step_height: 0.4,
    cos_footing: COS_WALKABLE,
};
const HALF: f32 = 5.0;
const THICK: f32 = 0.05;

fn open_floor() -> CollisionWorld {
    let span = 60.0;
    CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-span, 0.0, -span),
            Vec3::new(span, 0.0, -span),
            Vec3::new(span, 0.0, span),
            Vec3::new(-span, 0.0, span),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    )
}

fn boundary(blocks: BlockedBodies) -> Vec<BlockingVolumeRecord> {
    let (low, high, out) = (-1.0, 12.0, HALF + THICK);
    [
        (Vec3::new(HALF, low, -out), Vec3::new(out, high, 0.0)),
        (Vec3::new(HALF, low, 0.0), Vec3::new(out, high, out)),
        (Vec3::new(-out, low, -out), Vec3::new(-HALF, high, out)),
        (Vec3::new(-HALF, low, HALF), Vec3::new(HALF, high, out)),
        (Vec3::new(-HALF, low, -out), Vec3::new(HALF, high, -HALF)),
    ]
    .map(|(min, max)| volume_box(blocks, min, max))
    .to_vec()
}

#[derive(Debug, Clone, Copy)]
enum Moved {
    /// Walks at the boundary.
    Walking,
    /// Hit hard, over and over.
    Knocked,
    /// Launched up and out at once, as a leap or an updraft does.
    Leaping,
    /// Stepped four ticks at a time, as an idle NPC is.
    InParts,
}

/// Two seconds of `moved` along `heading` from the middle. Returns the furthest
/// the capsule reached from the origin along either axis.
fn drive(world: &CollisionWorld, moved: Moved, heading: Vec2) -> f32 {
    let collision = CombinedCollisionWorld::static_only(world, MovingBody::Npc);
    let shape = CollisionCapsule::new(CAPSULE.radius, CAPSULE.half_height);
    let heading = heading.normalize();
    let out = Vec3::new(heading.x, 0.0, heading.y);
    let rest = CAPSULE.half_height + CAPSULE.radius + SKIN_DISTANCE;
    let mut position = Vec3::new(0.0, rest, 0.0);
    let (mut ground, mut vertical, mut knockback) = (GroundRef::World, 0.0, Vec3::ZERO);
    let mut furthest = 0.0f32;
    for tick in 0..120 {
        let (desired, parts, dt) = match moved {
            Moved::InParts => (out * 6.0, 4, DT * 4.0),
            Moved::Walking => (out * 6.0, 1, DT),
            _ => (Vec3::ZERO, 1, DT),
        };
        // As steering does, a hit's velocity joins what the enemy asks for.
        if tick % 40 == 0 {
            match moved {
                Moved::Knocked => {
                    knockback = out * 30.0;
                    vertical = 2.0;
                }
                Moved::Leaping => {
                    knockback = out * 14.0;
                    vertical = 11.0;
                }
                _ => {}
            }
        }
        let motion = AgentMotion {
            steering: desired,
            thrown: knockback,
            ..AgentMotion::default()
        };
        let result = collide_and_slide_in_parts(
            &collision,
            &CAPSULE,
            position,
            ground,
            &motion,
            vertical,
            &mut knockback,
            ENV,
            dt,
            parts,
        );
        position = result.position;
        ground = result.ground;
        vertical = result.velocity.y;
        let depth = world
            .walls(MovingBody::Npc)
            .overlap_depth_for_test(position, shape);
        assert!(
            depth <= OVERLAP_TOLERANCE,
            "{moved:?} toward {heading}, tick {tick}: {depth} m deep at {position}"
        );
        furthest = furthest.max(position.x.abs().max(position.z.abs()) + CAPSULE.radius);
    }
    furthest
}

#[test]
fn a_boundary_holds_an_enemy_however_it_is_moved() {
    let ways = [
        Vec2::X,
        Vec2::NEG_X,
        Vec2::Y,
        Vec2::NEG_Y,
        Vec2::ONE,
        Vec2::new(-1.0, 1.0),
        Vec2::new(1.0, 0.3),
    ];
    for moved in [
        Moved::Walking,
        Moved::Knocked,
        Moved::Leaping,
        Moved::InParts,
    ] {
        for heading in ways {
            for blocks in [BlockedBodies::EVERYONE, BlockedBodies::NPCS] {
                let world = open_floor().with_blocking_volumes_for_test(&boundary(blocks));
                let furthest = drive(&world, moved, heading);
                assert!(
                    (HALF - 0.1..=HALF + OVERLAP_TOLERANCE).contains(&furthest),
                    "{moved:?} toward {heading}, {blocks:?}: reached {furthest}"
                );
            }
            let players = boundary(BlockedBodies::PLAYERS);
            for world in [
                open_floor(),
                open_floor().with_blocking_volumes_for_test(&players),
            ] {
                let furthest = drive(&world, moved, heading);
                assert!(
                    furthest > HALF + 1.0,
                    "{moved:?} toward {heading}: nothing here stops it, reached {furthest}"
                );
            }
        }
    }
}
