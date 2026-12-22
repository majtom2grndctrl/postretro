// Which player pawns a projectile shot's contact or blast damaged, through the host tick.
// See: context/lib/networking.md §Presentation events vs. replicated state

use glam::Vec3;
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::{EntityId, Transform};
use postretro_foundation::{ActivationLane, ShotId, SplashDescriptor};

use super::ShotDamagedPawn;
use super::member_tick_test_fixtures::{DT, Rig};
use crate::collision::CollisionWorld;

/// A projectile this fast crosses a metre each tick.
const SPEED: f32 = 1.0 / DT;

fn give_health(rig: &Rig, entity: EntityId) {
    rig.ctx
        .registry
        .borrow_mut()
        .set_component(
            entity,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(0.25),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: Default::default(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
}

fn player(rig: &Rig, at: Vec3) -> EntityId {
    let pawn = rig.pawn(at);
    give_health(rig, pawn);
    pawn
}

fn npc(rig: &Rig, at: Vec3) -> EntityId {
    let npc = rig.ctx.registry.borrow_mut().spawn(Transform {
        position: at,
        ..Transform::default()
    });
    give_health(rig, npc);
    npc
}

/// An enemy's in-flight gameplay projectile, past its spawn tick.
fn fire(
    rig: &Rig,
    origin: Vec3,
    direction: Vec3,
    splash: Option<SplashDescriptor>,
) -> (EntityId, ShotId) {
    let mut registry = rig.ctx.registry.borrow_mut();
    let owner = registry.spawn(Transform::default());
    let shot = ShotId::from_parts(owner.to_raw(), 3, ActivationLane::Primary, 0);
    let projectile = registry.spawn(Transform {
        position: origin,
        ..Transform::default()
    });
    registry
        .set_component(
            projectile,
            ProjectileComponent {
                source_sounds: None,
                predicted_visible: true,
                source_action: None,
                source_shot: Some(shot),
                knockback_impulse: [0.0; 3],
                direction: direction.to_array(),
                speed: SPEED,
                radius: 0.0,
                remaining_range: 50.0,
                remaining_lifetime: 10.0,
                damage: 20.0,
                credit_source: "enemy.test".to_string(),
                owner_pawn: owner,
                owner_life: 0,
                owner_faction: None,
                owner_weapon: owner,
                attackerless: false,
                spawned: false,
                predicted_shot_id: None,
                elapsed_flight_age: 0.0,
                flipbook_active: false,
                impact_light: None,
                splash,
                source_weapon: None,
                source_mode: None,
                activation: None,
                damage_type: None,
            },
        )
        .unwrap();
    (projectile, shot)
}

fn floor() -> CollisionWorld {
    CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-5.0, 0.0, -5.0),
            Vec3::new(5.0, 0.0, -5.0),
            Vec3::new(5.0, 0.0, 5.0),
            Vec3::new(-5.0, 0.0, 5.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    )
}

#[test]
fn projectile_direct_hit_names_the_damaged_player_pawn_under_its_impact_shot() {
    let mut rig = Rig::new();
    let pawn = player(&rig, Vec3::new(0.5, 1.0, 0.0));
    let (_, shot) = fire(&rig, Vec3::new(0.0, 1.0, 0.0), Vec3::X, None);

    let events = rig.tick();

    let [contact] = events.local_projectile_contacts.as_slice() else {
        panic!("the shot strikes the pawn this tick");
    };
    assert_eq!(contact.damaged_pawns, [pawn]);
    assert_eq!(
        events.shot_damaged_pawns,
        [ShotDamagedPawn { shot, pawn }],
        "keyed by the shot id its impact emission carries"
    );
    assert!(
        events
            .weapon
            .iter()
            .any(|emission| emission.address == "impact" && emission.shot_id == Some(shot))
    );
}

#[test]
fn projectile_hit_on_an_npc_or_a_wall_names_no_player_pawn() {
    let mut rig = Rig::new();
    let _npc = npc(&rig, Vec3::new(0.5, 1.0, 0.0));
    fire(&rig, Vec3::new(0.0, 1.0, 0.0), Vec3::X, None);
    rig.world = floor();
    fire(&rig, Vec3::new(3.0, 0.5, 3.0), Vec3::NEG_Y, None);

    let events = rig.tick();

    assert_eq!(events.local_projectile_contacts.len(), 2);
    assert!(
        events
            .local_projectile_contacts
            .iter()
            .all(|contact| contact.damaged_pawns.is_empty())
    );
    assert!(events.shot_damaged_pawns.is_empty());
}

// O43: an enemy splash striking the floor beside a player damages it through
// the blast alone; the shot names that pawn and no NPC the blast also hurt.
#[test]
fn splash_on_the_floor_beside_a_player_names_the_pawn_its_blast_damaged() {
    let mut rig = Rig::new();
    rig.world = floor();
    let pawn = player(&rig, Vec3::new(1.0, 0.5, 0.0));
    let bystander = npc(&rig, Vec3::new(-1.0, 0.5, 0.0));
    let (_, shot) = fire(
        &rig,
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::NEG_Y,
        Some(SplashDescriptor {
            knockback: None,
            radius: 3.0,
            min_fraction: 0.5,
            self_damage: false,
        }),
    );

    let events = rig.tick();

    let [contact] = events.local_projectile_contacts.as_slice() else {
        panic!("the shot strikes the floor this tick");
    };
    assert_eq!(contact.target, None, "the contact is the floor");
    let registry = rig.ctx.registry.borrow();
    for damaged in [pawn, bystander] {
        assert!(
            registry
                .get_component::<HealthComponent>(damaged)
                .unwrap()
                .current
                < 100.0
        );
    }
    assert_eq!(contact.damaged_pawns, [pawn]);
    assert_eq!(events.shot_damaged_pawns, [ShotDamagedPawn { shot, pawn }]);
}
