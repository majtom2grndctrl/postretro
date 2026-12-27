// Projectile bodies and display copies: what packs, at which pose and age.

use super::*;

#[test]
fn collect_packs_registry_projectile_sprite_body_without_pool_particles() {
    // Regression: the travelling body must still draw beside pooled particles.
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("sprites/plasma.png");
    spawn_projectile_sprite(
        &mut registry,
        Vec3::new(1.0, 2.0, 3.0),
        "sprites/plasma.png",
    );
    assert!(particles.is_empty());

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1);
    let (name, bytes) = pairs[0];
    assert_eq!(name, "sprites/plasma.png");
    assert_eq!(bytes.len(), SPRITE_INSTANCE_SIZE);
    let px = f32::from_ne_bytes(bytes[0..4].try_into().unwrap());
    let age = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
    assert!((px - 1.0).abs() < 1e-6);
    assert!(
        age.abs() <= f32::EPSILON,
        "persistent projectile bodies use frame zero"
    );
}

// AC 17d (coop--remote-presentation-timeline, research O55, O56): a sprite
// body packs at its raw pose plus the current emergence offset.
#[test]
fn collect_packs_a_sprite_body_at_its_raw_pose_plus_the_emergence_offset() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("sprites/plasma.png");
    let id = spawn_projectile_sprite(
        &mut registry,
        Vec3::new(1.0, 2.0, 3.0),
        "sprites/plasma.png",
    );
    registry
        .set_emergence_offset(
            id,
            Some(Vec3::new(9.0, 9.0, 9.0)),
            Vec3::new(-0.5, 0.25, 1.0),
        )
        .unwrap();
    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let (_, bytes) = collector.iter_collections().next().unwrap();
    let packed: Vec<f32> = (0..3)
        .map(|axis| f32::from_ne_bytes(bytes[axis * 4..axis * 4 + 4].try_into().unwrap()))
        .collect();
    assert_eq!(packed, [0.5, 2.25, 4.0], "raw pose plus the current offset");
}

#[test]
fn collect_packs_projectile_age_only_when_flipbook_is_active() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("sprites/animated-plasma");
    let projectile = spawn_projectile_sprite(
        &mut registry,
        Vec3::new(1.0, 2.0, 3.0),
        "sprites/animated-plasma",
    );
    let mut component = registry
        .get_component::<ProjectileComponent>(projectile)
        .expect("projectile component attaches")
        .clone();
    component.elapsed_flight_age = 0.18;
    registry
        .set_component(projectile, component)
        .expect("projectile component updates");

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let bytes = collector
        .iter_collections()
        .next()
        .expect("static projectile is collected")
        .1;
    let age = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
    assert_eq!(age.to_bits(), 0.0_f32.to_bits());

    let mut component = registry
        .get_component::<ProjectileComponent>(projectile)
        .expect("projectile component remains attached")
        .clone();
    component.flipbook_active = true;
    registry
        .set_component(projectile, component)
        .expect("projectile component enables cadence");
    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let bytes = collector
        .iter_collections()
        .next()
        .expect("animated projectile is collected")
        .1;
    let age = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
    assert!((age - 0.18).abs() < 1e-6);
}

#[test]
fn collect_keeps_single_and_multi_frame_bodies_static_without_cadence() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    let cases = [
        "sprites/projectiles/single-frame.png",
        "sprites/projectiles/multi-frame-collection",
    ];
    for (index, sprite) in cases.iter().enumerate() {
        collector.register_sprite(sprite);
        let projectile =
            spawn_projectile_sprite(&mut registry, Vec3::new(index as f32, 0.0, 0.0), sprite);
        let mut component = registry
            .get_component::<ProjectileComponent>(projectile)
            .unwrap()
            .clone();
        component.elapsed_flight_age = 0.18;
        // A collection name alone must not opt a body into flipbook playback.
        component.flipbook_active = false;
        registry.set_component(projectile, component).unwrap();
    }

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    for sprite in cases {
        let bytes = collector
            .iter_collections()
            .find(|(name, _)| *name == sprite)
            .expect("registered body is collected")
            .1;
        let age = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
        assert_eq!(
            age.to_bits(),
            0.0_f32.to_bits(),
            "{sprite} remains on frame zero until frameDurationMs is authored"
        );
    }
}

#[test]
fn collect_delayed_remote_projectile_uses_original_fixed_spawn_tick() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("sprites/animated-plasma");
    let id = registry.spawn(Transform {
        position: Vec3::new(1.0, 2.0, 3.0),
        ..Transform::default()
    });
    registry
        .set_component(
            id,
            postretro_entities::provenance::DescriptorProvenance {
                canonical_name: "reference_plasma_bolt".to_string(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::ProjectilePresentation,
            },
        )
        .expect("remote presentation provenance attaches");
    registry
        .set_component(
            id,
            SpriteVisual {
                collection: "sprites/animated-plasma".to_string(),
                size: 0.4,
                opacity: 0.9,
                rotation: 0.25,
                tint: [0.2, 0.8, 1.0],
            },
        )
        .expect("remote sprite visual attaches");
    registry
        .set_projectile_presentation_age(
            id,
            postretro_entities::components::projectile::ProjectilePresentationAge {
                spawn_tick: 60,
                flipbook_active: false,
            },
        )
        .expect("remote presentation timing attaches");

    collector.collect_at_tick(
        &registry,
        &particles,
        None,
        &VisibleCells::DrawAll,
        71.0,
        None,
    );
    let bytes = collector
        .iter_collections()
        .next()
        .expect("remote projectile is collected")
        .1;
    let age = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
    assert_eq!(age.to_bits(), 0.0_f32.to_bits());

    registry
        .set_projectile_presentation_age(
            id,
            postretro_entities::components::projectile::ProjectilePresentationAge {
                spawn_tick: 60,
                flipbook_active: true,
            },
        )
        .expect("remote presentation cadence enables");
    collector.collect_at_tick(
        &registry,
        &particles,
        None,
        &VisibleCells::DrawAll,
        71.0,
        None,
    );
    let bytes = collector
        .iter_collections()
        .next()
        .expect("animated remote projectile is collected")
        .1;
    let age = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
    let expected = 11.0 * crate::frame_timing::TICK_DURATION.as_secs_f32();
    assert!(
        (age - expected).abs() < 1e-6,
        "delayed materialization catches up from the authoritative spawn tick"
    );
}

#[test]
fn collect_matches_flipbook_age_across_local_predicted_and_presentation_bodies() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    const SPRITE: &str = "sprites/projectiles/animated-plasma";
    let elapsed = 11.0 * crate::frame_timing::TICK_DURATION.as_secs_f32();
    collector.register_sprite(SPRITE);

    let local = spawn_projectile_sprite(&mut registry, Vec3::ZERO, SPRITE);
    let predicted = spawn_projectile_sprite(&mut registry, Vec3::X, SPRITE);
    let shot_id = postretro_foundation::ShotId::from_parts(
        4,
        9,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    for (id, predicted_shot_id) in [(local, None), (predicted, Some(shot_id))] {
        let mut component = registry
            .get_component::<ProjectileComponent>(id)
            .unwrap()
            .clone();
        component.elapsed_flight_age = elapsed;
        component.flipbook_active = true;
        component.predicted_shot_id = predicted_shot_id;
        registry.set_component(id, component).unwrap();
    }

    let presentation = registry.spawn(Transform {
        position: Vec3::new(2.0, 0.0, 0.0),
        ..Transform::default()
    });
    registry
        .set_component(
            presentation,
            postretro_entities::provenance::DescriptorProvenance {
                canonical_name: "reference_plasma_bolt".to_string(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::ProjectilePresentation,
            },
        )
        .unwrap();
    registry
        .set_component(
            presentation,
            SpriteVisual {
                collection: SPRITE.to_string(),
                size: 0.4,
                opacity: 1.0,
                rotation: 0.0,
                tint: [1.0; 3],
            },
        )
        .unwrap();
    registry
        .set_projectile_presentation_age(
            presentation,
            postretro_entities::components::projectile::ProjectilePresentationAge {
                spawn_tick: 60,
                flipbook_active: true,
            },
        )
        .unwrap();

    collector.collect_at_tick(
        &registry,
        &particles,
        None,
        &VisibleCells::DrawAll,
        71.0,
        None,
    );
    let bytes = collector
        .iter_collections()
        .find(|(name, _)| *name == SPRITE)
        .expect("all three bodies share the animated collection")
        .1;
    assert_eq!(bytes.len(), 3 * SPRITE_INSTANCE_SIZE);
    for instance in bytes.as_chunks::<SPRITE_INSTANCE_SIZE>().0 {
        let age = f32::from_ne_bytes(instance[12..16].try_into().unwrap());
        assert!(
            (age - elapsed).abs() < 1e-6,
            "all three vantage paths must produce the same flipbook frame clock"
        );
    }
}

/// A replicated projectile display copy (presentation provenance, no
/// gameplay state) at `position`.
fn spawn_display_copy(registry: &mut EntityRegistry, position: Vec3, sprite: &str) -> EntityId {
    let id = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry
        .set_component(
            id,
            postretro_entities::provenance::DescriptorProvenance {
                canonical_name: "reference_plasma_bolt".to_string(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::ProjectilePresentation,
            },
        )
        .unwrap();
    registry
        .set_component(
            id,
            SpriteVisual {
                collection: sprite.to_string(),
                size: 0.4,
                opacity: 1.0,
                rotation: 0.0,
                tint: [1.0; 3],
            },
        )
        .unwrap();
    id
}

// AC 16 (coop--remote-presentation-timeline): an undrawn gameplay
// projectile or display copy packs no billboard; a drawn one packs at its
// raw current transform, never the blend (previous differs from current).
#[test]
fn projectile_bodies_skip_undrawn_and_draw_drawn_at_unblended_pose() {
    const SPRITE: &str = "sprites/plasma.png";
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite(SPRITE);
    let gameplay = spawn_projectile_sprite(&mut registry, Vec3::ZERO, SPRITE);
    let copy = spawn_display_copy(&mut registry, Vec3::ZERO, SPRITE);
    registry.snapshot_transforms();
    for (id, x) in [(gameplay, 4.0), (copy, 8.0)] {
        registry
            .set_component(
                id,
                Transform {
                    position: Vec3::new(x, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();
    }
    let packed_xs = |collector: &ParticleRenderCollector| -> Vec<f32> {
        collector
            .iter_collections()
            .flat_map(|(_, bytes)| bytes.as_chunks::<SPRITE_INSTANCE_SIZE>().0.to_vec())
            .map(|instance| f32::from_ne_bytes(instance[0..4].try_into().unwrap()))
            .collect()
    };

    registry.set_drawn(gameplay, false).unwrap();
    registry.set_drawn(copy, false).unwrap();
    collector.collect_at_tick(
        &registry,
        &particles,
        None,
        &VisibleCells::DrawAll,
        0.0,
        None,
    );
    assert!(
        packed_xs(&collector).is_empty(),
        "undrawn bodies pack no billboard"
    );

    registry.set_drawn(gameplay, true).unwrap();
    registry.set_drawn(copy, true).unwrap();
    collector.collect_at_tick(
        &registry,
        &particles,
        None,
        &VisibleCells::DrawAll,
        0.0,
        None,
    );
    assert_eq!(
        packed_xs(&collector),
        [4.0, 8.0],
        "drawn bodies pack at their raw current transform, not the blend from 0"
    );
}

#[test]
fn collect_does_not_broaden_bare_sprite_visual_into_projectile_rendering() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let id = registry.spawn(Transform::default());
    registry
        .set_component(
            id,
            SpriteVisual {
                collection: "sprites/decorative.png".to_string(),
                size: 1.0,
                opacity: 1.0,
                rotation: 0.0,
                tint: [1.0; 3],
            },
        )
        .unwrap();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("sprites/decorative.png");

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);

    assert_eq!(collector.iter_collections().count(), 0);
}
