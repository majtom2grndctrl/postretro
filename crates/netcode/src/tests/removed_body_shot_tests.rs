//! What the host keeps of a client's hit on a body it has removed: the contact
//! and the body's name, never damage.
//! See: context/lib/networking.md §Combat authority

use super::*;
use postretro_entities::reactions::emitter::ImpactContact;

const EYE: Vec3 = Vec3::new(0.0, 0.5, 0.0);
const ON_TARGET: Vec3 = Vec3::new(4.0, 0.5, 0.0);

/// A fixture whose target a snapshot has named to clients as a grunt, and whose
/// shot froze its eye.
fn fixture(world: CollisionWorld) -> HitIngestFixture {
    let mut fixture = HitIngestFixture::new(world);
    fixture
        .registry
        .set_component(
            fixture.target,
            DescriptorProvenance {
                canonical_name: "grunt".to_string(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::MapPlacement,
            },
        )
        .unwrap();
    fixture
        .allocator
        .note_body(&fixture.registry, fixture.target);
    fixture.shot_mut().fire_origin = EYE;
    fixture
}

fn remove_target(fixture: &mut HitIngestFixture) {
    fixture.registry.despawn(fixture.target).unwrap();
    fixture.allocator.forget(fixture.target);
}

fn assert_struck_grunt(fixture: &HitIngestFixture, contact: &ImpactContact) {
    assert_eq!(contact.hit, ContactHit::AbsentBody(fixture.target_net.0));
    assert_eq!(contact.body.as_deref(), Some("grunt"));
    assert!(contact.direction.abs_diff_eq(Vec3::X, 1.0e-5));
}

#[test]
fn a_hitscan_on_a_removed_body_presents_it_and_deals_nothing() {
    let mut fixture = fixture(CollisionWorld::new());
    remove_target(&mut fixture);
    let declaration = fixture.declaration(vec![fixture.record(ON_TARGET, None)]);

    let result = fixture.ingest_result(7, &declaration);

    assert!(result.fire_accepted);
    assert!(!result.hit_accepted);
    assert!(result.damaged_pawns.is_empty());
    assert!(fixture.registry.take_impact_dispatches().is_empty());
    let [contact] = result.contacts.as_slice() else {
        panic!("one contact, got {:?}", result.contacts);
    };
    assert_struck_grunt(&fixture, contact);
    assert_eq!(result.origin, Some(EYE));
}

// Range and sight are a wall contact's own checks.
#[test]
fn a_hitscan_on_a_removed_body_out_of_sight_or_range_presents_nothing() {
    for (world, point) in [
        (wall_at_x(2.0), ON_TARGET),
        (CollisionWorld::new(), Vec3::new(400.0, 0.5, 0.0)),
    ] {
        let mut fixture = fixture(world);
        remove_target(&mut fixture);
        let declaration = fixture.declaration(vec![fixture.record(point, None)]);
        assert!(fixture.ingest_result(7, &declaration).contacts.is_empty());
    }
}

// A policy that removes the body on the first pellet's kill, at once, at the
// frame's end or after a while, leaves the pellets behind it their contact and
// their body's name.
#[test]
fn pellets_behind_the_one_that_removes_a_body_still_name_it() {
    type Removal = fn(&mut EntityRegistry, EntityId);
    let removals: [Removal; 3] = [
        |registry, target| registry.despawn(target).unwrap(),
        |registry, target| impact_effects::despawn(registry, target, None),
        |registry, target| impact_effects::despawn(registry, target, Some(1000.0)),
    ];
    for (case, remove) in removals.into_iter().enumerate() {
        let mut fixture = fixture(CollisionWorld::new());
        fixture.shot_mut().pellet_count = 3;
        let declaration = fixture.declaration(vec![
            fixture.record(ON_TARGET, None),
            fixture.record(ON_TARGET, None),
            fixture.record(ON_TARGET, None),
        ]);
        let target = fixture.target;

        let result = ingest_hit_declaration(
            HostHitIngestContext {
                registry: &mut fixture.registry,
                friendly_fire: LiveFriendlyFire::engine_defaults(),
                collision_world: &fixture.collision_world,
                allocator: &fixture.allocator,
                owners: &fixture.owners,
                open_shots: &mut fixture.open_shots,
            },
            7,
            &declaration,
            |registry| remove(registry, target),
        );

        assert!(result.hit_accepted, "removal {case}");
        assert_eq!(result.contacts.len(), 3, "removal {case}");
        for contact in &result.contacts {
            assert_eq!(contact.hit, ContactHit::Entity(target));
            assert_eq!(contact.body.as_deref(), Some("grunt"));
        }
    }
}

#[test]
fn a_projectile_on_a_body_the_host_removed_first_keeps_its_name_direct_or_splash() {
    let mut direct = fixture(CollisionWorld::new());
    remove_target(&mut direct);
    let shot = direct.shot_mut();
    shot.is_projectile = true;
    shot.projectile_direction = Some(Vec3::X);
    shot.projectile_radius = Some(0.2);
    let declaration = direct.declaration(vec![direct.record(ON_TARGET, None)]);
    let result = direct.ingest_result(7, &declaration);
    assert!(!result.hit_accepted);
    let [contact] = result.contacts.as_slice() else {
        panic!("one contact, got {:?}", result.contacts);
    };
    assert_struck_grunt(&direct, contact);
    assert_eq!(contact.radius, 0.2);
    assert_eq!(result.origin, Some(ON_TARGET - Vec3::X));

    let mut splash = fixture(CollisionWorld::new());
    splash.configure_projectile_splash(0.25);
    remove_target(&mut splash);
    let on_path = Vec3::new(4.0, 0.0, 0.0);
    let declaration = splash.declaration(vec![splash.record(on_path, None)]);
    let (_, result) = splash.march_result(7, &declaration);
    let [contact] = result.contacts.as_slice() else {
        panic!("one contact, got {:?}", result.contacts);
    };
    assert_struck_grunt(&splash, contact);
}

#[test]
fn a_removed_body_the_host_no_longer_remembers_is_still_a_body() {
    let mut fixture = fixture(CollisionWorld::new());
    remove_target(&mut fixture);
    for index in 0..removed_bodies::MAX_REMOVED_BODIES {
        let body = fixture.registry.spawn(Transform::default());
        fixture
            .registry
            .set_component(
                body,
                DescriptorProvenance {
                    canonical_name: format!("prop{}", index % 3),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::RuntimeSpawn,
                },
            )
            .unwrap();
        fixture.allocator.stamp(body);
        fixture.allocator.note_body(&fixture.registry, body);
        fixture.registry.despawn(body).unwrap();
        fixture
            .allocator
            .forget_dead(&fixture.registry, &mut ReplicableSet::new());
    }
    assert_eq!(
        fixture.allocator.removed_body_count(),
        removed_bodies::MAX_REMOVED_BODIES
    );
    let declaration = fixture.declaration(vec![fixture.record(ON_TARGET, None)]);

    let result = fixture.ingest_result(7, &declaration);

    assert_eq!(result.contacts.len(), 1);
    assert_eq!(
        result.contacts[0].hit,
        ContactHit::AbsentBody(fixture.target_net.0)
    );
    assert_eq!(result.contacts[0].body, None);
    fixture.allocator.reset_for_level_unload();
    assert_eq!(fixture.allocator.removed_body_count(), 0);
}
