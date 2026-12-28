use glam::Quat;
use postretro_entities::ScriptCtx;
use postretro_sim::sim::ProjectileContactEvent;

use super::*;
use crate::scene_presentation::between_ticks::two_ticks_test_fixtures::{at, two_ticks};

const DT: f32 = 1.0 / 60.0;

fn place_at(
    kept: &EntityRegistry,
    live: &EntityRegistry,
    contacts: &[ProjectileContactEvent],
    fraction: f32,
) -> EntityRegistry {
    let mut moment = kept.clone();
    let next = NextTick {
        script_ctx: &ScriptCtx::new(),
        dt: DT,
        script_time: 0.0,
        anim_time: 0.0,
        contacts,
    };
    place(&mut moment, live, next, fraction);
    moment
}

fn x_of(registry: &EntityRegistry, id: EntityId) -> f32 {
    registry.get_component::<Transform>(id).unwrap().position.x
}

#[test]
fn moving_entity_stands_part_way_and_every_blend_draws_it_there() {
    let mut before = EntityRegistry::new();
    let mover = before.spawn(at(1.0));
    let (kept, mut live) = two_ticks(&before);
    let end = Transform {
        rotation: Quat::from_rotation_y(1.0),
        ..at(5.0)
    };
    live.set_component(mover, end).unwrap();

    let moment = place_at(&kept, &live, &[], 0.25);
    assert_eq!(x_of(&moment, mover), 2.0);
    for alpha in [0.0, 0.5, 1.0] {
        let drawn = moment.interpolated_transform(mover, alpha).unwrap();
        assert_eq!(drawn.position.x, 2.0);
        assert!(drawn.rotation.angle_between(Quat::from_rotation_y(0.25)) < 1e-3);
    }
}

// A teleport leaves the tick no pose to have come from but the new one.
#[test]
fn teleported_entity_waits_at_its_old_place() {
    let mut before = EntityRegistry::new();
    let pawn = before.spawn(at(1.0));
    let (kept, mut live) = two_ticks(&before);
    live.set_presentation_transform(pawn, at(50.0)).unwrap();
    live.set_component(pawn, at(50.5)).unwrap();

    assert_eq!(x_of(&place_at(&kept, &live, &[], 0.75), pawn), 1.0);
}

#[test]
fn moment_holds_what_the_tick_removes_and_not_what_it_spawns() {
    let mut before = EntityRegistry::new();
    let enemy = before.spawn(at(3.0));
    let (kept, mut live) = two_ticks(&before);
    live.despawn(enemy).unwrap();
    let spark = live.spawn(at(9.0));

    let moment = place_at(&kept, &live, &[], 0.5);
    assert_eq!(x_of(&moment, enemy), 3.0);
    assert!(!moment.exists(spark));
}

/// A projectile flying along +X at 60 m/s: a metre a tick.
pub(in super::super) fn projectile(owner: EntityId, remaining_range: f32) -> ProjectileComponent {
    ProjectileComponent {
        source_sounds: None,
        predicted_visible: true,
        source_action: None,
        source_shot: None,
        direction: [1.0, 0.0, 0.0],
        speed: 60.0,
        radius: 0.0,
        remaining_range,
        remaining_lifetime: 10.0,
        damage: 1.0,
        knockback_impulse: [0.0; 3],
        credit_source: String::new(),
        damage_type: None,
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
        splash: None,
        source_weapon: None,
        source_mode: None,
        activation: None,
    }
}

fn contact(projectile: EntityId, point: Vec3) -> ProjectileContactEvent {
    ProjectileContactEvent {
        projectile,
        point,
        normal: Vec3::NEG_X,
        target: None,
        body: None,
        direction: Vec3::X,
        radius: 0.0,
        damage_type: None,
        source_sounds: None,
        source_weapon: None,
        source_action: None,
        source_shot: None,
        activation: projectile,
        damaged_pawns: Vec::new(),
    }
}

#[test]
fn ending_projectile_flies_to_its_contact_or_to_the_end_of_its_range() {
    let mut before = EntityRegistry::new();
    let [hit, spent] = [0.6, 0.4].map(|range| {
        let id = before.spawn(at(2.0));
        before.set_component(id, projectile(id, range)).unwrap();
        id
    });
    let (kept, mut live) = two_ticks(&before);
    live.despawn(hit).unwrap();
    live.despawn(spent).unwrap();

    let contacts = [contact(hit, Vec3::new(2.2, 0.0, 0.0))];
    let moment = place_at(&kept, &live, &contacts, 0.5);
    assert!((x_of(&moment, hit) - 2.1).abs() < 1e-5);
    assert!((x_of(&moment, spent) - 2.2).abs() < 1e-5);
}
