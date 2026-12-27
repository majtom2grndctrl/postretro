// Collection registration, grouping, fallback warnings and retained buffers.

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
    assert_eq!(bytes.len(), SPRITE_INSTANCE_SIZE);
    // Byte sanity: position.x at offset 0 and age at offset 12.
    let px = f32::from_ne_bytes(bytes[0..4].try_into().unwrap());
    let age = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
    assert!((px - 1.0).abs() < 1e-6);
    assert!((age - 0.4).abs() < 1e-6);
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
fn unregistered_collection_falls_back_to_default_and_warns_once() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke"); // first registered = default
    collector.register_sprite("spark");
    let capture = LogCapture::start();
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "ghost");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "ghost");

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    // Both ghost particles bucket into the default ("smoke") collection.
    let smoke_bytes = pairs.iter().find(|(n, _)| *n == "smoke").unwrap().1;
    assert_eq!(smoke_bytes.len(), 2 * SPRITE_INSTANCE_SIZE);
    capture.assert_logged_once(
        Level::Warn,
        "[ParticleRender] collection id 'ghost' was not registered at level load",
    );
    // A second collect tick must not add a duplicate warning.
    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    capture.assert_logged_once(
        Level::Warn,
        "[ParticleRender] collection id 'ghost' was not registered at level load",
    );
}

#[test]
fn distinct_unregistered_collections_each_warn_once() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let capture = LogCapture::start();
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "ghost-a");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "ghost-a");
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "ghost-b");

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);

    capture.assert_logged_once(
        Level::Warn,
        "[ParticleRender] collection id 'ghost-a' was not registered at level load",
    );
    capture.assert_logged_once(
        Level::Warn,
        "[ParticleRender] collection id 'ghost-b' was not registered at level load",
    );
    assert_eq!(
        capture
            .records()
            .iter()
            .filter(|record| {
                record.level == Level::Warn
                    && record.message.contains("was not registered at level load")
            })
            .count(),
        2,
        "warning granularity is one record per unregistered collection id"
    );
}

#[test]
fn map_only_collection_renders_to_its_own_bucket_when_registered() {
    // Regression for the AC: a `billboard_emitter` map entity with
    // `sprite = "dust"` and no script preset referencing "dust" must still
    // render into the "dust" collection rather than the default fallback.
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke"); // default, from a script preset
    collector.register_sprite("dust"); // from a map-only sweep
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(5.0, 0.0, 0.0),
        "dust",
    );

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].0, "dust");
    // No warning emitted: the collection id was registered at level load.
    assert!(collector.warned_unregistered.is_empty());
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
fn collect_with_no_registrations_drops_particles_silently() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    // If level load harvested zero sprites (no emitters anywhere), the
    // collector has no fallback target. Particles existing in that state
    // are anomalous; collect must not panic and must produce no draws.
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    spawn_particle(&mut particles, &mut collector, Vec3::ZERO, "smoke");
    let capture = LogCapture::start();

    collector.collect(&registry, &particles, None, &VisibleCells::DrawAll);
    assert!(collector.iter_collections().next().is_none());
    capture.assert_not_logged(Level::Warn, "was not registered at level load");
}

#[test]
fn collection_indices_keep_batching_and_reset_level_registration() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;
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
    let capture = LogCapture::start();
    assert_eq!(collector.resolve_collection("unknown"), Some(smoke));
    assert_eq!(collector.resolve_collection("unknown"), Some(smoke));
    capture.assert_logged_once(Level::Warn, "collection id 'unknown' was not registered");
    particles.clear();
    collector.reset_for_level();
    assert!(collector.iter_collections().next().is_none());
    assert_eq!(collector.resolve_collection("smoke"), None);
    assert_eq!(collector.register_sprite("smoke"), smoke);
    assert_eq!(collector.buffers[smoke].bytes.capacity(), capacity);
    assert_eq!(collector.resolve_collection("unknown"), Some(smoke));
    assert_eq!(
        capture
            .records()
            .iter()
            .filter(|record| record.level == Level::Warn)
            .count(),
        2
    );
}
