// A projectile's trail: out by the back of its flight, on every machine and from
// its first particle.

use super::*;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_foundation::ParticleDirection;

const FRAME: f32 = 1.0 / 60.0;

/// A shot this machine simulates, flying along `direction` at 40 m/s.
fn shot(direction: Vec3) -> ProjectileComponent {
    ProjectileComponent {
        source_sounds: None,
        predicted_visible: true,
        source_action: None,
        source_shot: None,
        knockback_impulse: [0.0; 3],
        direction: direction.to_array(),
        speed: 40.0,
        radius: 0.2,
        remaining_range: 64.0,
        remaining_lifetime: 2.0,
        damage: 25.0,
        credit_source: "bolt.primary".to_owned(),
        owner_pawn: EntityId::from_raw(1),
        owner_life: 0,
        owner_faction: None,
        owner_weapon: EntityId::from_raw(2),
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
        damage_type: None,
    }
}

/// This machine's copy of a shot another simulates.
fn copy_of_a_shot() -> DescriptorProvenance {
    DescriptorProvenance {
        canonical_name: "bolt".to_owned(),
        owned_components: Default::default(),
        map_overrides: Default::default(),
        spawn_path: DescriptorSpawnPath::ProjectilePresentation,
    }
}

/// One particle at 3 m/s in `direction`.
fn puff(direction: ParticleDirection) -> ParticleLayer {
    ParticleLayer {
        direction,
        speed: DrawRange::fixed(3.0),
        ..burst(1)
    }
}

// A sprite body does not turn, so its pose never tells the way it flies.
#[test]
fn a_simulated_shots_first_particles_leave_by_the_back_of_its_flight() {
    let along = ParticleDirection::Along([0.0, 0.0, 1.0]);
    let mut harness = Harness::new(vec![
        puff(ParticleDirection::Normal),
        puff(along),
        ParticleLayer {
            inherit_velocity: 0.5,
            ..puff(ParticleDirection::Up)
        },
    ]);
    let id = harness.spawn_at(Transform {
        rotation: Quat::from_rotation_y(1.0),
        ..Transform::default()
    });
    harness.registry.set_component(id, shot(Vec3::X)).unwrap();
    harness.emit(FRAME);
    let [back, world, carried] = harness.velocities()[..] else {
        panic!("one of each layer");
    };
    assert_close(back, Vec3::NEG_X * 3.0);
    assert_close(world, Vec3::Z * 3.0);
    assert_close(carried, Vec3::new(20.0, 3.0, 0.0));
}

#[test]
fn a_model_copys_first_particles_leave_against_the_way_it_was_launched() {
    let mut harness = Harness::new(vec![puff(ParticleDirection::Normal)]);
    let id = harness.spawn_at(Transform {
        rotation: Quat::from_rotation_arc(Vec3::Z, Vec3::X),
        ..Transform::default()
    });
    harness
        .registry
        .set_component(id, copy_of_a_shot())
        .unwrap();
    harness
        .registry
        .set_component(id, MeshComponent::stateless("bolt".to_owned()))
        .unwrap();
    harness.emit(FRAME);
    assert_close(harness.velocities()[0], Vec3::NEG_X * 3.0);
}

// Regression: a sprite copy's first particles left upward, before its first move
// told the way it flew.
#[test]
fn a_sprite_copys_first_particles_wait_for_its_first_move_and_leave_against_it() {
    let mut harness = Harness::new(vec![puff(ParticleDirection::Normal), rate(60.0)]);
    let id = harness.spawn();
    harness
        .registry
        .set_component(id, copy_of_a_shot())
        .unwrap();
    harness.emit(FRAME);
    assert!(harness.pool.is_empty(), "nothing tells its way yet");

    harness.place(id, Vec3::new(0.0, 0.0, -0.5));
    harness.emit(FRAME);
    let first = harness.pool.iter().next().expect("the burst");
    assert_close(first.position, Vec3::ZERO);
    assert_close(first.velocity, Vec3::Z * 3.0);

    // Stopped where it struck, it still knows the way it flew.
    let mut struck = Harness::new(vec![ParticleLayer {
        delay_ms: DrawRange::fixed(30.0),
        ..puff(ParticleDirection::Normal)
    }]);
    let id = struck.spawn();
    struck.registry.set_component(id, copy_of_a_shot()).unwrap();
    struck.emit(FRAME);
    struck.place(id, Vec3::new(0.0, 0.0, -0.5));
    for _ in 0..3 {
        struck.emit(FRAME);
    }
    assert_close(struck.velocities()[0], Vec3::Z * 3.0);
}

// A host's view of a client's shot moves by ticks, and most frames hold none.
#[test]
fn a_shot_moved_by_ticks_passes_on_its_speed_at_every_frame_rate() {
    let mut harness = Harness::new(vec![ParticleLayer {
        rate: 480.0,
        inherit_velocity: 0.5,
        ..layer()
    }]);
    let id = harness.spawn();
    harness
        .registry
        .set_component(id, copy_of_a_shot())
        .unwrap();
    let step = Vec3::X * 0.5;
    for tick in 1..=8 {
        harness.registry.snapshot_transforms();
        harness.place(id, step * tick as f32);
        for _ in 0..4 {
            harness.emit(FRAME / 4.0);
        }
    }
    let velocities = harness.velocities();
    assert!(velocities.len() > 40, "{} thrown", velocities.len());
    for velocity in velocities {
        assert!(velocity.distance(Vec3::X * 15.0) < 1.0e-2, "{velocity}");
    }
}

#[test]
fn a_hidden_shots_trail_starts_where_the_shot_is_first_shown() {
    let mut harness = Harness::new(vec![burst(1), rate(60.0)]);
    let id = harness.spawn();
    harness.registry.set_component(id, shot(Vec3::X)).unwrap();
    harness.registry.set_drawn(id, false).unwrap();
    for frame in 1..=5 {
        harness.place(id, Vec3::X * frame as f32);
        harness.emit(FRAME);
    }
    assert!(harness.pool.is_empty());
    harness.registry.set_drawn(id, true).unwrap();
    harness.emit(FRAME);
    assert!(!harness.pool.is_empty());
    for particle in harness.pool.iter() {
        assert_close(particle.position, Vec3::X * 5.0);
    }
}
