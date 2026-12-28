// Projectile bodies and display copies: what packs, at which pose and frame.

use super::*;

/// Frames in the animated sheet.
const FRAMES: u32 = 4;
/// The frame it shows at 0.18 s and at 11 ticks of flight.
const LATE_FRAME: u32 = 3;

/// Register an animated sheet, 50 ms a frame.
fn register_animated(collector: &mut ParticleRenderCollector, sprite: &str) {
    let collection = collector.register_sprite(sprite);
    collector.set_sprite_art(
        collection,
        SpriteArt {
            frame_count: FRAMES,
            body_loop: 0.05 * FRAMES as f32,
            ..SpriteArt::default()
        },
    );
}

fn frames(bytes: &[u8]) -> Vec<u32> {
    unpacked(bytes).iter().map(|sprite| sprite.frame).collect()
}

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
    assert!((px - 1.0).abs() < 1e-6);
    assert_eq!(
        frames(bytes),
        [0],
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
fn collect_advances_a_projectile_frame_only_when_flipbook_is_active() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    register_animated(&mut collector, "sprites/animated-plasma");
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
    assert_eq!(frames(bytes), [0]);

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
    assert_eq!(frames(bytes), [LATE_FRAME]);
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
        register_animated(&mut collector, sprite);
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
        assert_eq!(
            frames(bytes),
            [0],
            "{sprite} remains on frame zero until frameDurationMs is authored"
        );
    }
}

#[test]
fn collect_delayed_remote_projectile_uses_original_fixed_spawn_tick() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    register_animated(&mut collector, "sprites/animated-plasma");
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
    assert_eq!(frames(bytes), [0]);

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
    assert_eq!(
        frames(bytes),
        [LATE_FRAME],
        "delayed materialization catches up from the authoritative spawn tick"
    );
}

#[test]
fn collect_matches_flipbook_frame_across_local_predicted_and_presentation_bodies() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    const SPRITE: &str = "sprites/projectiles/animated-plasma";
    let elapsed = 11.0 * crate::frame_timing::TICK_DURATION.as_secs_f32();
    register_animated(&mut collector, SPRITE);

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
    assert_eq!(
        frames(bytes),
        [LATE_FRAME; 3],
        "all three vantage paths must show the same flipbook frame"
    );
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

#[test]
fn a_body_draws_its_collections_glow_and_its_arts_own_colours() {
    const SPRITE: &str = "sprites/plasma.png";
    let mut registry = EntityRegistry::new();
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite(SPRITE);
    collector.set_sprite_art(
        collection,
        SpriteArt {
            body_emissive: 2.5,
            ..SpriteArt::default()
        },
    );
    spawn_projectile_sprite(&mut registry, Vec3::ZERO, SPRITE);
    collector.collect(
        &registry,
        &ParticlePool::new(),
        None,
        &VisibleCells::DrawAll,
    );
    let (_, bytes) = collector.iter_collections().next().expect("the body draws");
    let [body] = unpacked(bytes)[..] else {
        panic!("one body");
    };
    assert_eq!((body.emissive, body.color), (2.5, [1.0; 3]));
    assert_eq!(body.size, 0.4);
}
