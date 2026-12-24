//! The host accepts a client's shot through a blocking volume its level holds,
//! and refuses the same shot through a drawn box. Both machines hold one world.
//! See: context/lib/entity_model.md §7 (Blocking Volumes) ·
//!      context/lib/networking.md §Combat authority, §World-LOS-only validation

use super::*;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_drawn::{BoxSpan, drawn_boxes};
use crate::collision::test_volumes::volume_worlds;

/// The pawn's eye: the fixture pawn stands at the origin with eye height 0.5.
const EYE: Vec3 = Vec3::new(0.0, 0.5, 0.0);
/// Across the client's +X line, ahead of the fixture target at x = 4.
const ACROSS: BoxSpan = (Vec3::new(2.0, -1.0, -2.0), Vec3::new(2.5, 3.0, 2.0));
/// Drawn, and past everything else on the line.
const BACKSTOP: BoxSpan = (Vec3::new(8.0, -1.0, -2.0), Vec3::new(8.5, 3.0, 2.0));

/// A fixture in `world` whose target carries a hitbox the client's ray can hit.
fn fixture(world: CollisionWorld) -> HitIngestFixture {
    let mut fixture = HitIngestFixture::new(world);
    let mut health = fixture.target_health();
    health.hitbox = Some(Hitbox {
        half_extents: Vec3::splat(0.5),
        offset: Vec3::new(0.0, 0.5, 0.0),
    });
    fixture
        .registry
        .set_component(fixture.target, health)
        .unwrap();
    fixture
}

/// Resolve the client's +X shot in the fixture's own world and declare it.
fn client_declaration(fixture: &HitIngestFixture) -> wire::HitDeclaration {
    let mut weapon = fixture
        .registry
        .get_component::<WeaponComponent>(fixture.weapon)
        .unwrap()
        .clone();
    let resolution = crate::weapon::resolve_test_client_shot(
        Some(fixture.pawn),
        &mut weapon,
        "weapon.test.net",
        0,
        crate::weapon::FireButtonState {
            pressed: true,
            active: true,
        },
        EYE,
        Vec3::X,
        &Default::default(),
        None,
        11,
        &[],
        &[],
        &CombinedCollisionWorld::static_only(&fixture.collision_world, MovingBody::Nobody),
        &fixture.registry,
        &fixture.hit_zone_store,
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        0.0,
        1.0 / 60.0,
    )
    .expect("client fires");
    fixture.declaration(local_hits_to_wire_records(
        &resolution.hits,
        &resolution.world_contacts,
        |id| fixture.allocator.network_id_for_entity(id),
    ))
}

#[test]
fn a_clients_hit_through_every_kind_of_volume_is_declared_and_accepted() {
    for (blocks, world) in volume_worlds(ACROSS, &[]) {
        let mut fixture = fixture(world);
        let declaration = client_declaration(&fixture);
        let [record] = declaration.records.as_slice() else {
            panic!("{blocks:?}: one pellet: {:?}", declaration.records);
        };
        assert_eq!(record.target, fixture.target_net.0, "{blocks:?}");

        let result = fixture.ingest_result(7, &declaration);

        assert!(result.hit_accepted, "{blocks:?}");
        assert_eq!(fixture.target_health().current, 90.0, "{blocks:?}");
    }
}

#[test]
fn a_drawn_box_takes_the_clients_shot_and_the_host_refuses_a_hit_declared_past_it() {
    let mut honest = fixture(drawn_boxes(&[ACROSS]));
    let declaration = client_declaration(&honest);
    let [record] = declaration.records.as_slice() else {
        panic!("one pellet: {:?}", declaration.records);
    };
    assert_eq!(record.target, PRESENTATION_CONTACT_TARGET);
    assert!(!honest.ingest_result(7, &declaration).hit_accepted);

    let mut forged = fixture(drawn_boxes(&[ACROSS]));
    let past = forged.record(Vec3::new(3.5, 0.5, 0.0), None);
    let declaration = forged.declaration(vec![past]);
    assert!(!forged.ingest_result(7, &declaration).hit_accepted);
    assert_eq!(forged.target_health().current, 100.0);
}

#[test]
fn the_host_keeps_a_clients_wall_contact_behind_every_kind_of_volume() {
    let on_the_backstop = Vec3::new(BACKSTOP.0.x, 0.5, 0.0);
    let kept = |world: CollisionWorld| {
        let mut fixture = HitIngestFixture::new(world);
        let declaration = fixture.declaration(vec![world_contact(on_the_backstop, Vec3::NEG_X)]);
        fixture.ingest_result(7, &declaration).contacts
    };
    for (blocks, world) in volume_worlds(ACROSS, &[BACKSTOP]) {
        assert_eq!(
            kept(world),
            vec![emission::ImpactContact::new(
                on_the_backstop,
                Vec3::NEG_X,
                None
            )],
            "{blocks:?}"
        );
    }
    assert!(kept(drawn_boxes(&[BACKSTOP, ACROSS])).is_empty());
}

#[test]
fn the_hosts_splash_march_passes_every_kind_of_volume_and_bursts_on_a_drawn_box() {
    /// The rocket's centre when it touches the backstop.
    const AT_THE_BACKSTOP: f32 = BACKSTOP.0.x - RADIUS;
    const RADIUS: f32 = 0.1;

    /// Where the blast of a rocket declared at the backstop lands, and the
    /// health left to a target beside that point.
    fn blast(world: CollisionWorld) -> (Vec3, f32) {
        let mut fixture = HitIngestFixture::new(world);
        let beside = fixture.spawn_splash_target(Vec3::new(7.5, 0.0, 0.75));
        fixture.configure_projectile_splash(RADIUS);
        let declaration = fixture.declaration(vec![world_contact(
            Vec3::new(AT_THE_BACKSTOP, 0.0, 0.0),
            Vec3::NEG_X,
        )]);
        let (_, result) = fixture.march_result(7, &declaration);
        let health = fixture
            .registry
            .get_component::<HealthComponent>(beside)
            .unwrap()
            .current;
        (result.projectile_contact.expect("a blast"), health)
    }

    for (blocks, world) in volume_worlds(ACROSS, &[BACKSTOP]) {
        let (point, health) = blast(world);
        assert!(
            (point.x - AT_THE_BACKSTOP).abs() < 1.0e-3,
            "{blocks:?}: {point:?}"
        );
        assert!(health < 100.0, "{blocks:?}");
    }
    let (point, health) = blast(drawn_boxes(&[BACKSTOP, ACROSS]));
    assert!(
        (point.x - (ACROSS.0.x - RADIUS)).abs() < 1.0e-3,
        "on its near face: {point:?}"
    );
    assert_eq!(health, 100.0);
}
