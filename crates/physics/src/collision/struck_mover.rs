//! Which mover a contact landed on, for presentation alone.
// See: context/lib/entity_model.md §7, §8

use glam::Vec3;
use postretro_foundation::MoverContact;

use super::StopRule;
use super::moving::{CollisionSource, CombinedCollisionWorld, cast_ray_combined};
use super::particle_queries::ContactLine;

/// The mover a contact at `point` struck, with the contact in that mover's own
/// space. `world` poses each mover where it stood at the contact. `radius` is
/// the shot's own, since a projectile's contact is its centre. `None` where the
/// contact lies on level geometry, on nothing, or has no normal.
pub fn struck_mover(
    world: &CombinedCollisionWorld<'_>,
    point: Vec3,
    radius: f32,
    normal: Vec3,
) -> Option<MoverContact> {
    if world.movers.is_empty() {
        return None;
    }
    let line = ContactLine::onto(point, radius, normal)?;
    let hit = cast_ray_combined(
        world.static_world,
        world.movers,
        world.poses,
        line.origin,
        line.direction,
        line.reach,
        StopRule::Shots,
    )?;
    let CollisionSource::Mover(mover_id) = hit.source() else {
        return None;
    };
    let transform = world.poses.pose(mover_id)?.transform;
    let to_local = transform.rotation.inverse();
    Some(MoverContact {
        mover_id,
        point: to_local * (point - transform.position),
        normal: to_local * -line.direction,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::moving::{MoverPose, MoverPoseSource};
    use crate::collision::test_movers::door_slab;
    use crate::collision::{CollisionWorld, MovingBody};
    use glam::Quat;
    use postretro_entities::Transform;

    struct Turned(Transform);

    impl MoverPoseSource for Turned {
        fn pose(&self, mover_id: u32) -> Option<MoverPose> {
            (mover_id == 7).then_some(MoverPose {
                transform: self.0,
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::ZERO,
                tick_rotation_delta: Quat::IDENTITY,
                carry_yaw: false,
                tick_dt: 1.0 / 60.0,
            })
        }
    }

    // The door's +X face, turned a quarter about Y, faces -Z in the world.
    #[test]
    fn a_contact_on_a_turned_mover_names_it_in_its_own_space() {
        let level = CollisionWorld::default();
        let movers = [door_slab(7, 0.25, 2.0, 1.0)];
        let poses = Turned(Transform {
            position: Vec3::new(5.0, 0.0, 3.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            ..Transform::default()
        });
        let world = CombinedCollisionWorld::new(&level, &movers, &poses, MovingBody::Nobody);
        let point = Vec3::new(5.0, 1.0, 2.75);

        let struck = struck_mover(&world, point, 0.0, Vec3::NEG_Z).expect("the door is struck");
        assert_eq!(struck.mover_id, 7);
        assert!(struck.point.abs_diff_eq(Vec3::new(0.25, 1.0, 0.0), 1.0e-4));
        assert!(struck.normal.abs_diff_eq(Vec3::X, 1.0e-4));

        // A projectile's contact is its centre, one radius off the face.
        let centre = point + Vec3::NEG_Z * 0.3;
        assert!(struck_mover(&world, centre, 0.3, Vec3::NEG_Z).is_some());
        assert_eq!(struck_mover(&world, centre, 0.0, Vec3::NEG_Z), None);
        assert_eq!(struck_mover(&world, point, 0.0, Vec3::ZERO), None);
    }
}
