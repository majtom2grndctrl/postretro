//! A client's hitscan casts against movers at its predicted poses; host
//! validation stays static (`networking.md` §World-LOS-only validation).

use super::*;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_movers::{DoorPoses, surfaced_door_slab};
use crate::collision::test_surfaces::{TextureSurface, fence, glass};
use glam::Quat;

const DOOR: u32 = 3;

/// The pawn's eye: the fixture pawn stands at the origin with eye height 0.5.
const EYE: Vec3 = Vec3::new(0.0, 0.5, 0.0);

fn closed_door() -> DoorPoses {
    DoorPoses::default().place(DOOR, Vec3::new(2.0, -1.0, 0.0), Quat::IDENTITY)
}

fn open_door() -> DoorPoses {
    DoorPoses::default().place(DOOR, Vec3::new(2.0, 4.0, 0.0), Quat::IDENTITY)
}

/// A fixture whose target (at x = 4) carries a hitbox the client's ray can hit.
fn fixture() -> HitIngestFixture {
    let fixture = HitIngestFixture::new(CollisionWorld::new());
    let mut health = fixture.target_health();
    health.hitbox = Some(Hitbox {
        half_extents: Vec3::splat(0.5),
        offset: Vec3::new(0.0, 0.5, 0.0),
    });
    let mut fixture = fixture;
    fixture
        .registry
        .set_component(fixture.target, health)
        .unwrap();
    fixture
}

/// Resolve the client's shot with an opaque door at its `predicted` pose and
/// declare it.
fn client_declaration(fixture: &HitIngestFixture, predicted: &DoorPoses) -> wire::HitDeclaration {
    client_declaration_past(fixture, predicted, TextureSurface::Opaque)
}

/// [`client_declaration`], the door wearing `surface`.
fn client_declaration_past(
    fixture: &HitIngestFixture,
    predicted: &DoorPoses,
    surface: TextureSurface,
) -> wire::HitDeclaration {
    let movers = [surfaced_door_slab(DOOR, 0.25, 3.0, 2.0, surface)];
    let static_world = CollisionWorld::new();
    let world = CombinedCollisionWorld::new(&static_world, &movers, predicted, MovingBody::Nobody);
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
        &world,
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
fn client_hitscan_declares_a_world_contact_at_a_door_closed_in_its_prediction() {
    let mut fixture = fixture();
    let health_before = fixture.target_health().current;
    let declaration = client_declaration(&fixture, &closed_door());
    let [record] = declaration.records.as_slice() else {
        panic!("one pellet, one record: {:?}", declaration.records);
    };
    assert_eq!(record.target, PRESENTATION_CONTACT_TARGET);
    assert!((Vec3::from_array(record.point) - Vec3::new(1.75, 0.5, 0.0)).length() < 1.0e-4);

    let result = fixture.ingest_result(7, &declaration);

    assert!(result.fire_accepted);
    assert!(!result.hit_accepted, "a world contact deals no damage");
    assert_eq!(
        result.contacts,
        vec![emission::ImpactContact::new(
            Vec3::from_array(record.point),
            Vec3::NEG_X,
            None
        )],
        "the host keeps the door contact for presentation",
    );
    assert_eq!(fixture.target_health().current, health_before);
}

#[test]
fn client_hitscan_through_an_open_door_is_accepted_even_where_the_host_has_it_closed() {
    let mut fixture = fixture();
    let health_before = fixture.target_health().current;
    let declaration = client_declaration(&fixture, &open_door());
    let [record] = declaration.records.as_slice() else {
        panic!("one pellet, one record: {:?}", declaration.records);
    };
    assert_eq!(record.target, fixture.target_net.0);

    // Host validation reads static geometry only, so a door the host has
    // already closed (and the client still predicts open) refuses nothing.
    let result = fixture.ingest_result(7, &declaration);

    assert!(result.hit_accepted);
    assert!(fixture.target_health().current < health_before);
}

#[test]
fn client_hitscan_declares_the_target_past_a_gate_and_a_world_contact_at_a_glass_door() {
    // Part-way up, the door still stands across the shot.
    let rising = DoorPoses::default().place(DOOR, Vec3::new(2.0, -0.5, 0.0), Quat::IDENTITY);
    for predicted in [closed_door(), rising] {
        let mut fixture = fixture();
        let gated = client_declaration_past(&fixture, &predicted, fence());
        let [record] = gated.records.as_slice() else {
            panic!("one pellet, one record: {:?}", gated.records);
        };
        assert_eq!(record.target, fixture.target_net.0);

        let glazed = client_declaration_past(&fixture, &predicted, glass());
        let [record] = glazed.records.as_slice() else {
            panic!("one pellet, one record: {:?}", glazed.records);
        };
        assert_eq!(record.target, PRESENTATION_CONTACT_TARGET);
        assert!((Vec3::from_array(record.point) - Vec3::new(1.75, 0.5, 0.0)).length() < 1.0e-4);

        assert!(fixture.ingest(7, &gated), "the hit past the gate lands");
    }
}

// Validation reads static geometry alone, so it refuses no hit for a door,
// whatever the door wears: a client that sees the glass door still open is
// believed.
#[test]
fn a_hit_declared_through_a_door_the_host_has_closed_is_accepted_whatever_it_wears() {
    for surface in [glass(), fence(), TextureSurface::Opaque] {
        let mut fixture = fixture();
        fixture.movers = vec![surfaced_door_slab(DOOR, 0.25, 3.0, 2.0, surface)];
        fixture.poses = closed_door();
        let before = fixture.target_health().current;
        let declaration = client_declaration_past(&fixture, &open_door(), surface);

        assert!(fixture.ingest(7, &declaration), "{surface:?}");
        assert!(fixture.target_health().current < before, "{surface:?}");
    }
}
