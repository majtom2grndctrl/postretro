//! A connected client's shots through the allegiance gate on the host: the
//! declared hit and the splash march read the stamp frozen on the shot at
//! FIRE, a hit its row reduces to nothing reports no accepted hit, a body the
//! live table passes draws no impact, and a leaving client's rocket in flight
//! still lands as theirs.
//! See: context/lib/entity_model.md §Components (Allegiance) ·
//! context/lib/networking.md §Combat authority

use super::*;
use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, FactionRegistry, FriendlyFireDefaultsDescriptor,
    FriendlyFireDescriptor, FriendlyFireRowDescriptor, FriendlyFireShots, PLAYER_FACTION_INDEX,
};
use postretro_foundation::FACTION_STATE_FIELD;

pub(super) fn set_faction(fixture: &mut HitIngestFixture, entity: EntityId, faction: f32) {
    fixture
        .registry
        .entity_state_mut(entity)
        .expect("fixture entity is live")
        .set(FACTION_STATE_FIELD, faction);
}

/// The fixture's shooter as a player whose shot froze the player faction.
pub(super) fn player_shooter(fixture: &mut HitIngestFixture) {
    let pawn = fixture.pawn;
    set_faction(fixture, pawn, PLAYER_FACTION_INDEX);
    fixture.shot_mut().pawn_faction = Some(PLAYER_FACTION_INDEX);
}

fn health(fixture: &HitIngestFixture, entity: EntityId) -> f32 {
    fixture
        .registry
        .get_component::<HealthComponent>(entity)
        .expect("entity keeps its health")
        .current
}

fn same_faction_row(damage: f32) -> FactionRegistry {
    same_faction(FriendlyFireRowDescriptor::damage(damage))
}

pub(super) fn same_faction(row: FriendlyFireRowDescriptor) -> FactionRegistry {
    FactionRegistry::default()
        .with_friendly_fire(
            Vec::<FriendlyFireDescriptor>::new(),
            &FriendlyFireDefaultsDescriptor {
                same_faction: Some(row),
                cross_faction: None,
            },
        )
        .expect("the row is valid")
}

/// A client splash rocket flying +X at a wall at x = 8, its march open.
fn splash_fixture() -> HitIngestFixture {
    splash_fixture_in(wall_at_x(8.0))
}

/// A client splash rocket flying +X through `world`, its march open.
fn splash_fixture_in(world: CollisionWorld) -> HitIngestFixture {
    let mut fixture = HitIngestFixture::new(world);
    fixture.configure_projectile_splash(0.0);
    fixture.shot_mut().range = 30.0;
    player_shooter(&mut fixture);
    fixture.arm_march();
    fixture
}

// A declared hit the shot's row reduces to nothing is refused before it
// lands, so it never reports an accepted hit; the same declaration onto a
// hostile lands.
#[test]
fn reduced_to_nothing_declared_hit_reports_no_accepted_hit() {
    for (faction, accepted) in [
        (PLAYER_FACTION_INDEX, false),
        (DEFAULT_ENEMY_FACTION_INDEX, true),
    ] {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        player_shooter(&mut fixture);
        let target = fixture.target;
        set_faction(&mut fixture, target, faction);
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

        let result = fixture.ingest_result(7, &declaration);

        assert_eq!(result.hit_accepted, accepted, "faction {faction}");
        assert_eq!(health(&fixture, target) < 100.0, accepted);
        assert_eq!(
            fixture.registry.take_impact_dispatches().len(),
            usize::from(accepted)
        );
    }
}

// A teammate's rocket whose blast holds only protected bodies runs
// no impact dispatch and reports no accepted hit; one that also holds a
// hostile lands on the hostile alone and reports it.
#[test]
fn protected_only_blast_reports_no_accepted_hit() {
    for with_hostile in [false, true] {
        let mut fixture = splash_fixture();
        let teammate = fixture.spawn_splash_target(Vec3::new(7.0, 0.0, 0.0));
        set_faction(&mut fixture, teammate, PLAYER_FACTION_INDEX);
        let hostile = with_hostile.then(|| {
            let hostile = fixture.spawn_splash_target(Vec3::new(7.0, 0.0, 1.0));
            set_faction(&mut fixture, hostile, DEFAULT_ENEMY_FACTION_INDEX);
            hostile
        });
        let declaration =
            fixture.declaration(vec![world_contact(Vec3::new(8.0, 0.0, 0.0), Vec3::NEG_X)]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert_eq!(result.hit_accepted, with_hostile);
        assert!(result.projectile_contact.is_some(), "the blast still lands");
        assert_eq!(health(&fixture, teammate), 100.0);
        let dispatches = fixture.registry.take_impact_dispatches();
        assert_eq!(
            dispatches.iter().map(|hit| hit.target).collect::<Vec<_>>(),
            hostile.into_iter().collect::<Vec<_>>(),
            "only a hostile's hit dispatches"
        );
        if let Some(hostile) = hostile {
            assert!(health(&fixture, hostile) < 100.0);
        }
    }
}

/// Client 7 leaves through the host's disconnect path, its pawn going with
/// it. `pending` holds whatever declarations of its arrived and still wait.
pub(super) fn client_leaves(fixture: &mut HitIngestFixture, pending: &mut PendingHitDeclarations) {
    let pawn = fixture.pawn;
    let _ = host_handle_transport_disconnect(
        &mut fixture.registry,
        &mut fixture.allocator,
        &mut ReplicableSet::new(),
        &mut ServerReplication::new(),
        &mut state_slots::HostStateReplication::new(),
        &mut SlotPawns::new(),
        &mut HostCommandQueues::new(),
        &mut fixture.owners,
        &mut WeaponOwners::new(),
        &mut fixture.open_shots,
        pending,
        &mut std::collections::HashSet::new(),
        &mut SentTuning::default(),
        None,
        7,
        Some(pawn),
        &[],
    );
    assert!(!fixture.registry.exists(pawn), "the client's pawn leaves");
}

/// March the orphaned rocket from `from` until it releases.
pub(super) fn orphan_release(
    fixture: &mut HitIngestFixture,
    from: u32,
) -> crate::splash_march::Released {
    (from..from + 40)
        .find_map(|tick| fixture.march_tick(tick).pop())
        .expect("the orphaned march lands")
}

fn names(result: &HitDeclarationResult, body: EntityId) -> bool {
    result
        .contacts
        .iter()
        .any(|contact| contact.hit == postretro_entities::ContactHit::Entity(body))
}

// A client leaves with its rocket in flight, before declaring it.
// The march flies on and lands at its own contact as that client's shot:
// nothing on a former teammate, full on a hostile as far from the blast, and
// no verdict to send. A row changed while it flies applies when it lands.
#[test]
fn orphaned_rocket_keeps_its_launch_stamp() {
    for (row, teammate_scale) in [(None, 0.0), (Some(0.5), 0.5)] {
        let mut fixture = splash_fixture();
        let teammate = fixture.spawn_splash_target(Vec3::new(7.0, 0.0, 0.5));
        set_faction(&mut fixture, teammate, PLAYER_FACTION_INDEX);
        let hostile = fixture.spawn_splash_target(Vec3::new(7.0, 0.0, -0.5));
        set_faction(&mut fixture, hostile, DEFAULT_ENEMY_FACTION_INDEX);
        let fire_tick = fixture.shot_mut().fire_tick;

        fixture.march_tick(fire_tick + 1);
        client_leaves(&mut fixture, &mut PendingHitDeclarations::new());
        if let Some(damage) = row {
            fixture.factions = same_faction_row(damage);
        }
        let released = orphan_release(&mut fixture, fire_tick + 2);

        assert_eq!(released.client_id, None, "no client to send a verdict to");
        assert!(released.result.hit_accepted);
        let full = 100.0 - health(&fixture, hostile);
        assert!(full > 0.0, "the hostile takes the blast in full");
        assert!((100.0 - health(&fixture, teammate) - full * teammate_scale).abs() < 1.0e-4);
    }
}

// A client splash rocket declared onto a body its shot passes still
// bursts at the declared point, but the body is no impact target: it draws no
// impact and takes no direct push. A body the shot stops on stays the target.
#[test]
fn declared_splash_contact_drops_a_body_the_shot_passes() {
    for (row, named) in [(None, false), (Some(1.0), true)] {
        let mut fixture = splash_fixture();
        let teammate = fixture.target;
        set_faction(&mut fixture, teammate, PLAYER_FACTION_INDEX);
        if let Some(damage) = row {
            fixture.factions = same_faction_row(damage);
        }
        let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.0, 0.0), None)]);

        let (_, result) = fixture.march_result(7, &declaration);

        let [contact] = result.contacts.as_slice() else {
            panic!("one blast contact, got {:?}", result.contacts);
        };
        assert_eq!(
            contact.hit == postretro_entities::ContactHit::Entity(teammate),
            named,
            "row {row:?}"
        );
    }
}

// A client splash rocket declared onto a body whose row stops the shot but
// reduces it to nothing (`{damage: 0, shots: "stop"}`) bursts at the declared
// point with no impact target, as a direct projectile's declaration does: the
// body draws no impact.
#[test]
fn declared_splash_contact_drops_a_body_the_shot_reduces_to_nothing() {
    let mut fixture = splash_fixture();
    let teammate = fixture.target;
    set_faction(&mut fixture, teammate, PLAYER_FACTION_INDEX);
    fixture.factions = same_faction(FriendlyFireRowDescriptor {
        shots: Some(FriendlyFireShots::Stop),
        ..FriendlyFireRowDescriptor::damage(0.0)
    });
    let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.0, 0.0), None)]);

    let (_, result) = fixture.march_result(7, &declaration);

    let [contact] = result.contacts.as_slice() else {
        panic!("one blast contact, got {:?}", result.contacts);
    };
    assert_eq!(contact.point, Vec3::new(4.0, 0.0, 0.0), "the point stands");
    assert!(
        !names(&result, teammate),
        "the reduced-to-nothing body is no impact target"
    );
}

// An undeclared orphaned rocket strikes the first body its row stops on, as a
// host rocket does: a hostile in open space, with no wall within splash reach,
// takes the blast in full after the shooter leaves, and is the impact target.
#[test]
fn orphaned_rocket_strikes_a_hostile_in_open_space() {
    let mut fixture = splash_fixture_in(CollisionWorld::new());
    let hostile = fixture.spawn_splash_target(Vec3::new(6.0, 0.0, 0.0));
    set_faction(&mut fixture, hostile, DEFAULT_ENEMY_FACTION_INDEX);
    let fire_tick = fixture.shot_mut().fire_tick;

    fixture.march_tick(fire_tick + 1);
    client_leaves(&mut fixture, &mut PendingHitDeclarations::new());
    let released = orphan_release(&mut fixture, fire_tick + 2);

    assert_eq!(released.client_id, None, "no client to send a verdict to");
    assert!(
        released.result.hit_accepted,
        "the blast lands on the hostile"
    );
    assert!(
        names(&released.result, hostile),
        "the hostile is the impact"
    );
    assert!(
        100.0 - health(&fixture, hostile) > 99.0,
        "the hostile takes the blast in full"
    );
}

// An undeclared orphaned rocket passes a former teammate its row passes and
// strikes the hostile behind: the teammate draws no impact and takes nothing.
#[test]
fn orphaned_rocket_passes_a_teammate_to_strike_the_hostile_behind() {
    let mut fixture = splash_fixture_in(CollisionWorld::new());
    let teammate = fixture.spawn_splash_target(Vec3::new(3.0, 0.0, 0.0));
    set_faction(&mut fixture, teammate, PLAYER_FACTION_INDEX);
    let hostile = fixture.spawn_splash_target(Vec3::new(6.0, 0.0, 0.0));
    set_faction(&mut fixture, hostile, DEFAULT_ENEMY_FACTION_INDEX);
    let fire_tick = fixture.shot_mut().fire_tick;

    fixture.march_tick(fire_tick + 1);
    client_leaves(&mut fixture, &mut PendingHitDeclarations::new());
    let released = orphan_release(&mut fixture, fire_tick + 2);

    assert!(released.result.hit_accepted);
    assert!(
        names(&released.result, hostile),
        "the hostile is the impact"
    );
    assert!(
        !names(&released.result, teammate),
        "the teammate draws none"
    );
    assert_eq!(health(&fixture, teammate), 100.0);
    assert!(
        100.0 - health(&fixture, hostile) > 99.0,
        "the hostile takes the blast in full"
    );
}

// A march that found the wall world-only and waits there for its declaration
// when its client leaves sweeps the last segment, from its cursor to the
// wall, for bodies: a hostile standing there is struck in front of the wall
// and is the impact target.
#[test]
fn orphaned_rocket_waiting_at_a_wall_strikes_a_hostile_in_front_of_it() {
    let mut fixture = splash_fixture();
    let fire_tick = fixture.shot_mut().fire_tick;
    let shot_id = fixture.shot_id;
    let mut tick = fire_tick + 1;
    while fixture.open_shots.march(shot_id).unwrap().contact.is_none() {
        assert!(fixture.march_tick(tick).is_empty(), "it waits undeclared");
        tick += 1;
        assert!(tick < fire_tick + 20, "the march reaches the wall");
    }
    let march = fixture.open_shots.march(shot_id).unwrap();
    let (cursor, wall) = (march.travelled, march.contact.as_ref().unwrap().distance);
    assert!(
        wall - cursor > 0.5,
        "a segment lies between cursor and wall"
    );
    let hostile = fixture.spawn_splash_target(Vec3::new((cursor + wall) * 0.5, 0.0, 0.0));
    set_faction(&mut fixture, hostile, DEFAULT_ENEMY_FACTION_INDEX);

    client_leaves(&mut fixture, &mut PendingHitDeclarations::new());
    let released = orphan_release(&mut fixture, tick);

    assert_eq!(released.client_id, None);
    assert!(
        names(&released.result, hostile),
        "the hostile is the impact"
    );
    let blast = released.result.projectile_contact.expect("the blast lands");
    assert!(blast.x < wall, "in front of the wall, at {blast}");
    assert!(released.result.hit_accepted);
}

// A declaration that arrived before its client left but had not bound yet
// still binds: the orphaned rocket lands where the client declared it, on the
// hostile it named, not at the host's own contact at the wall.
#[test]
fn orphaned_rocket_lands_a_declaration_that_had_not_bound() {
    let mut fixture = splash_fixture();
    // The declared point is on the path; the body stands beside it, off the
    // rocket's sweep, and out of splash reach of the wall at x = 8.
    let hostile = fixture.spawn_splash_target(Vec3::new(5.0, 0.0, 0.3));
    set_faction(&mut fixture, hostile, DEFAULT_ENEMY_FACTION_INDEX);
    let hostile_net = fixture.allocator.stamp(hostile);
    let fire_tick = fixture.shot_mut().fire_tick;
    let declaration = fixture.declaration(vec![wire::HitRecord {
        normal: [-1.0, 0.0, 0.0],
        target: hostile_net.0,
        point: [5.0, 0.0, 0.0],
        zone: None,
    }]);
    let mut pending = PendingHitDeclarations::new();
    assert!(pending.push_at(7, declaration, fire_tick));

    client_leaves(&mut fixture, &mut pending);
    assert_eq!(pending.len(), 0, "the client's declarations go with it");
    let released = orphan_release(&mut fixture, fire_tick + 1);

    assert_eq!(released.client_id, None);
    assert_eq!(
        released.result.projectile_contact,
        Some(Vec3::new(5.0, 0.0, 0.0)),
        "the blast lands at the declared point"
    );
    assert!(names(&released.result, hostile), "the declared hostile");
    assert!(released.result.hit_accepted);
    assert!(health(&fixture, hostile) < 100.0);
}

// A client declares a direct rocket on a drone under the table it holds; the
// host's live table passes the drone. The declaration lands nothing, and its
// impact keeps the contact point but names no drone, so no peer's impact cue
// draws on it. A hostile declared the same way stays the impact.
#[test]
fn direct_projectile_declaration_on_a_passed_body_draws_no_impact_on_it() {
    for (faction, named) in [
        (PLAYER_FACTION_INDEX, false),
        (DEFAULT_ENEMY_FACTION_INDEX, true),
    ] {
        let mut fixture = HitIngestFixture::new(CollisionWorld::new());
        fixture.mint_shot_from_live_weapon();
        fixture.shot_mut().is_projectile = true;
        player_shooter(&mut fixture);
        let drone = fixture.target;
        set_faction(&mut fixture, drone, faction);
        let mut hit = fixture.record(Vec3::new(4.0, 0.5, 0.0), None);
        hit.normal = [-1.0, 0.0, 0.0];
        let mut pending = PendingHitDeclarations::new();
        assert!(pending.push_at(7, fixture.declaration(vec![hit]), 100));

        let intake = host_intake_at(&mut fixture, &mut pending, 110);

        assert_eq!(intake.hit_accepted, named, "faction {faction}");
        assert_eq!(health(&fixture, drone) < 100.0, named);
        let [impact] = intake.impacts.as_slice() else {
            panic!("one impact, got {}", intake.impacts.len());
        };
        let emission::Emitter::Contacts(contacts) = &impact.emitter else {
            panic!("a contact impact");
        };
        assert_eq!(
            contacts
                .iter()
                .map(|contact| contact.point)
                .collect::<Vec<_>>(),
            vec![Vec3::new(4.0, 0.5, 0.0)],
            "the contact point stands"
        );
        assert_eq!(
            contacts
                .iter()
                .any(|contact| contact.hit == postretro_entities::ContactHit::Entity(drone)),
            named,
            "faction {faction}"
        );
        assert_eq!(
            observer_cue_contacts(&fixture, &intake)
                .iter()
                .any(|contact| contact.target == Some(fixture.target_net)),
            named,
            "faction {faction}"
        );
    }
}
