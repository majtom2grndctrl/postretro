// A client's own shot ignores a blocking volume in its world as it is resolved.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/networking.md §Combat authority
use super::tests::{
    assert_vec3_approx, projectile_weapon_component, spawn_hitbox_entity, weapon_component,
};
use super::*;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_drawn::{BoxSpan, drawn_boxes};
use crate::collision::test_volumes::volume_worlds;
use crate::collision::{CollisionWorld, MovingBody};
use postretro_foundation::ActivationTrigger;

/// The client pulls `weapon`'s trigger once at the origin, aiming down -Z.
fn client_shot(
    world: &CollisionWorld,
    registry: &EntityRegistry,
    mut weapon: WeaponComponent,
) -> ClientFireResolution {
    let muzzle = weapon.muzzle_offset;
    resolve_test_client_shot(
        None,
        &mut weapon,
        "weapon.test.volume",
        0,
        FireButtonState {
            pressed: true,
            active: true,
        },
        Vec3::ZERO,
        Vec3::NEG_Z,
        &WeaponPlacementDescriptor::default(),
        muzzle,
        1,
        &[],
        &[],
        &CombinedCollisionWorld::static_only(world, MovingBody::Nobody),
        registry,
        &HitZoneStore::new(),
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        0.0,
        1.0 / 60.0,
    )
    .expect("client fires")
}

#[test]
fn a_clients_hitscan_strikes_its_target_through_every_kind_of_volume_and_stops_at_a_drawn_box() {
    let across: BoxSpan = (Vec3::new(-2.0, -1.0, -3.0), Vec3::new(2.0, 3.0, -2.0));
    let mut registry = EntityRegistry::new();
    let target = spawn_hitbox_entity(
        &mut registry,
        Vec3::new(0.0, 0.0, -5.0),
        Vec3::splat(0.5),
        Vec3::ZERO,
    );
    let shoot = |world: &CollisionWorld| {
        client_shot(
            world,
            &registry,
            weapon_component(ActivationTrigger::Press, 0.0),
        )
    };
    for (blocks, world) in volume_worlds(across, &[]) {
        let shot = shoot(&world);
        let struck: Vec<_> = shot.hits.iter().map(|hit| hit.target).collect();
        assert_eq!(struck, [target], "{blocks:?}");
        assert!(shot.world_contacts.is_empty(), "{blocks:?}");
    }
    let shot = shoot(&drawn_boxes(&[across]));
    assert!(shot.hits.is_empty(), "the drawn box takes it");
    let [contact] = shot.world_contacts.as_slice() else {
        panic!("one pellet, one contact");
    };
    assert_vec3_approx(contact.point, Vec3::new(0.0, 0.0, -2.0));
}

// The box stands between the eye and the muzzle, so a drawn one sends the
// launch back to the eye.
#[test]
fn a_clients_projectile_leaves_its_muzzle_through_every_kind_of_volume() {
    const MUZZLE: Vec3 = Vec3::new(0.5, 0.0, -0.8);
    let before_the_muzzle: BoxSpan = (Vec3::new(-2.0, -1.0, -0.5), Vec3::new(2.0, 3.0, -0.4));
    let launch = |world: &CollisionWorld| {
        client_shot(
            world,
            &EntityRegistry::new(),
            projectile_weapon_component(Some(MUZZLE)),
        )
        .projectile_launch
        .expect("a projectile weapon launches")
    };
    for (blocks, world) in volume_worlds(before_the_muzzle, &[]) {
        let launch = launch(&world);
        assert!(
            launch.origin.distance(MUZZLE) < 1.0e-4,
            "{blocks:?}: {:?}",
            launch.origin
        );
        // Converging at the weapon's 10 m range, not on the volume.
        let toward = (Vec3::NEG_Z * 10.0 - MUZZLE).normalize();
        assert!(
            launch.direction.distance(toward) < 1.0e-4,
            "{blocks:?}: {:?}",
            launch.direction
        );
    }
    let blocked = launch(&drawn_boxes(&[before_the_muzzle]));
    assert_vec3_approx(blocked.origin, Vec3::ZERO);
}
