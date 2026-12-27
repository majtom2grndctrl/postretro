// Collection registration, grouping, unloaded sprites and retained buffers.

use super::*;

#[test]
fn collect_packs_one_particle_into_registered_collection_buffer() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(1.0, 2.0, 3.0),
        "smoke",
    );

    particles.step(&registry, 0.4, |_| (0.0, Vec3::ZERO));

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1);
    let (name, bytes) = pairs[0];
    assert_eq!(name, "smoke");
    let sprites = unpacked(bytes);
    assert_eq!(sprites.len(), 1);
    assert_eq!(sprites[0].position, Vec3::new(1.0, 2.0, 3.0));
    assert!((sprites[0].opacity - 0.5).abs() < 1e-4);
}

#[test]
fn multiple_emitters_one_collection_share_one_record_draw_call() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "smoke");
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(0.0, 1.0, 0.0),
        "smoke",
    );
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(0.0, 2.0, 0.0),
        "smoke",
    );

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1, "single collection => single draw");
    assert_eq!(pairs[0].1.len(), 3 * SPRITE_INSTANCE_SIZE);
}

#[test]
fn different_collections_produce_separate_draws() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    collector.register_sprite("spark");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "smoke");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "spark");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "spark");

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let mut pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    pairs.sort_by_key(|(n, _)| *n);
    assert_eq!(pairs.len(), 2);
    let smoke_bytes = pairs.iter().find(|(n, _)| *n == "smoke").unwrap().1;
    let spark_bytes = pairs.iter().find(|(n, _)| *n == "spark").unwrap().1;
    assert_eq!(smoke_bytes.len(), SPRITE_INSTANCE_SIZE);
    assert_eq!(spark_bytes.len(), 2 * SPRITE_INSTANCE_SIZE);
}

#[test]
fn a_sprite_the_level_never_loaded_draws_nothing_and_warns_once() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    let smoke = collector.register_sprite("smoke");
    collector.note_missing("reported");
    let capture = LogCapture::start();
    for sprite in ["ghost-a", "ghost-b", "ghost-a"] {
        assert_eq!(collector.resolve_sprite(sprite), None);
        spawn_particle(&mut particles, &mut collector, Vec3::ZERO, sprite);
    }
    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);

    assert_eq!(
        collector.iter_collections().count(),
        0,
        "no other sprite stands in"
    );
    for sprite in ["ghost-a", "ghost-b"] {
        capture.assert_logged_once(
            Level::Warn,
            &format!("[ParticleRender] sprite '{sprite}' was not loaded with this level"),
        );
    }
    assert_eq!(collector.resolve_sprite("reported"), None);
    capture.assert_not_logged(Level::Warn, "'reported'");
    assert_eq!(collector.resolve_sprite("Smoke"), Some(smoke));

    // The next level loads it, and warns afresh of what it did not.
    collector.reset_for_level();
    let ghost = collector.register_sprite("ghost-a");
    assert_eq!(collector.resolve_sprite("ghost-a"), Some(ghost));
    assert_eq!(collector.resolve_sprite("ghost-b"), None);
    assert_eq!(
        capture
            .records()
            .iter()
            .filter(|record| record.message.contains("'ghost-b' was not loaded"))
            .count(),
        2
    );
}

#[test]
fn collect_clears_buffers_between_frames_without_dropping_capacity() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "smoke");
    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let cap_after_first = collector.buffers[collector.sprite_to_collection["smoke"]]
        .bytes
        .capacity();
    assert!(cap_after_first >= SPRITE_INSTANCE_SIZE);

    // Clear the pool: the next collect empties bytes but retains capacity.
    particles.clear();
    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    assert!(
        collector.buffers[collector.sprite_to_collection["smoke"]]
            .bytes
            .is_empty()
    );
    assert_eq!(
        collector.buffers[collector.sprite_to_collection["smoke"]]
            .bytes
            .capacity(),
        cap_after_first
    );
}

#[test]
fn collection_indices_keep_batching_and_reset_level_registration() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    let smoke = collector.register_sprite("smoke");
    let spark = collector.register_sprite("spark");
    assert_ne!(smoke, spark);
    assert_eq!(collector.register_sprite("smoke"), smoke);
    assert_eq!(collector.resolve_collection("spark"), Some(spark));
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "smoke");
    collector.collect(&registry, &particles, None, &VisibleCells::Culled(vec![0]));
    let capacity = collector.buffers[smoke].bytes.capacity();
    particles.clear();
    collector.reset_for_level();
    assert!(collector.iter_collections().next().is_none());
    assert_eq!(collector.resolve_collection("smoke"), None);
    assert_eq!(collector.register_sprite("smoke"), smoke);
    assert_eq!(collector.buffers[smoke].bytes.capacity(), capacity);
}
