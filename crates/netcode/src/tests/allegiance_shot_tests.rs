//! A connected client's shots through the allegiance gate on the host: the
//! declared hit and the splash march read the stamp frozen on the shot at
//! FIRE, a hit its row reduces to nothing reports no accepted hit, and a
//! leaving client's rocket in flight still lands as theirs.
//! See: context/lib/entity_model.md §Components (Allegiance) ·
//! context/lib/networking.md §Combat authority

use super::*;
use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, FactionRegistry, FriendlyFireDefaultsDescriptor,
    FriendlyFireDescriptor, FriendlyFireRowDescriptor, PLAYER_FACTION_INDEX,
};
use postretro_foundation::FACTION_STATE_FIELD;

fn set_faction(fixture: &mut HitIngestFixture, entity: EntityId, faction: f32) {
    fixture
        .registry
        .entity_state_mut(entity)
        .expect("fixture entity is live")
        .set(FACTION_STATE_FIELD, faction);
}

/// The fixture's shooter as a player whose shot froze the player faction.
fn player_shooter(fixture: &mut HitIngestFixture) {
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
    FactionRegistry::default()
        .with_friendly_fire(
            Vec::<FriendlyFireDescriptor>::new(),
            &FriendlyFireDefaultsDescriptor {
                same_faction: Some(FriendlyFireRowDescriptor::damage(damage)),
                cross_faction: None,
            },
        )
        .expect("the row is valid")
}

/// A client splash rocket flying +X at a wall at x = 8, its march open.
fn splash_fixture() -> HitIngestFixture {
    let mut fixture = HitIngestFixture::new(wall_at_x(8.0));
    fixture.configure_projectile_splash(0.0);
    fixture.shot_mut().range = 30.0;
    player_shooter(&mut fixture);
    fixture.arm_march();
    fixture
}

// P6: a declared hit the shot's row reduces to nothing is refused before it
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

// G5 (P6): a teammate's rocket whose blast holds only protected bodies runs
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

// G7 (P3): a client leaves with its rocket in flight, before declaring it.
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
        let (pawn, fire_tick) = (fixture.pawn, fixture.shot_mut().fire_tick);

        fixture.march_tick(fire_tick + 1);
        fixture.open_shots.remove_client(7);
        fixture.open_shots.remove_pawn(pawn);
        fixture
            .registry
            .despawn(pawn)
            .expect("the client's pawn leaves");
        if let Some(damage) = row {
            fixture.factions = same_faction_row(damage);
        }
        let released = (fire_tick + 2..fire_tick + 30)
            .find_map(|tick| fixture.march_tick(tick).pop())
            .expect("the orphaned march lands");

        assert_eq!(released.client_id, None, "no client to send a verdict to");
        assert!(released.result.hit_accepted);
        let full = 100.0 - health(&fixture, hostile);
        assert!(full > 0.0, "the hostile takes the blast in full");
        assert!((100.0 - health(&fixture, teammate) - full * teammate_scale).abs() < 1.0e-4);
    }
}

// S1, S3: a client splash rocket declared onto a body its shot passes still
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
