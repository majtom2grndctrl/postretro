// Collector budgets and scaling at high particle counts.

use super::*;

/// Retained release collector budget for 500 particles in an exact visible cell.
#[test]
#[ignore = "release-mode bench; run with `cargo test --release -- --ignored`"]
fn bench_500_particles_collect_under_half_a_millisecond() {
    let mut registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = single_cell_world();
    let emitter = spawn_emitter(&mut registry, Vec3::new(1.0, 2.0, 3.0));
    for i in 0..500 {
        spawn_particle_for(
            &mut particles,
            &mut collector,
            Vec3::new(i as f32 * 0.01, 1.0, 0.0),
            "smoke",
            Some(emitter),
        );
    }
    // Warm the buffers' capacity so the timed run reuses it (matches
    // steady-state production where buffers persist across frames).
    let visible = VisibleCells::Culled(vec![0]);
    collector.collect(&registry, &particles, Some(&world), &visible);

    let start = std::time::Instant::now();
    collector.collect(&registry, &particles, Some(&world), &visible);
    let elapsed = start.elapsed();

    // Sanity: all 500 packed into the one collection.
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].1.len(), 500 * SPRITE_INSTANCE_SIZE);
    assert!(
        elapsed.as_micros() < 500,
        "500-particle collect took {elapsed:?}; expected < 500µs"
    );
}

#[test]
fn collect_ten_thousand_particles_uses_resolved_indices_and_retained_scratch() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    collector.register_sprite("spark");
    let world = two_cell_world();
    let visible = VisibleCells::Culled(vec![0]);
    for index in 0..10_000 {
        let x = if index % 2 == 0 { 1.0 } else { -1.0 };
        let sprite = if index % 4 == 0 { "spark" } else { "smoke" };
        spawn_particle(
            &mut particles,
            &mut collector,
            Vec3::new(x, 0.0, 0.0),
            sprite,
        );
    }
    collector.collect(&registry, &particles, Some(&world), &visible);
    let capacities: Vec<_> = collector
        .buffers
        .iter()
        .map(|buffer| buffer.bytes.capacity())
        .collect();
    let visible_capacity = collector.cells.main.words.capacity();
    collector.collect(&registry, &particles, Some(&world), &visible);
    let bytes: usize = collector
        .iter_collections()
        .map(|(_, bytes)| bytes.len())
        .sum();
    assert_eq!(bytes, 5_000 * SPRITE_INSTANCE_SIZE);
    assert_eq!(collector.iter_collections().count(), 2);
    assert_eq!(
        collector
            .buffers
            .iter()
            .map(|buffer| buffer.bytes.capacity())
            .collect::<Vec<_>>(),
        capacities
    );
    assert_eq!(collector.cells.main.words.capacity(), visible_capacity);
    assert_eq!(registry.iter_with_kind(ComponentKind::Transform).count(), 0);
}

/// CPU-only scaling aid; the brief's Intel Mac stress run remains the budget gate.
#[test]
#[ignore = "release-mode particle collector scale profiling"]
fn profile_particle_collect_scale_with_exact_cell_culling() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    let visible = VisibleCells::Culled(vec![0]);
    for live in [0, 1_000, 5_000, 10_000, 20_000] {
        particles.clear();
        for index in 0..live {
            spawn_particle(
                &mut particles,
                &mut collector,
                Vec3::new(if index % 2 == 0 { 1.0 } else { -1.0 }, 0.0, 0.0),
                "smoke",
            );
        }
        collector.collect(&registry, &particles, Some(&world), &visible);
        let start = std::time::Instant::now();
        for _ in 0..120 {
            collector.collect(&registry, &particles, Some(&world), &visible);
            std::hint::black_box(
                collector
                    .iter_collections()
                    .map(|(_, bytes)| bytes.len())
                    .sum::<usize>(),
            );
        }
        eprintln!(
            "particle_collect live={live} average={:?}",
            start.elapsed() / 120
        );
        assert_eq!(
            collector
                .iter_collections()
                .map(|(_, bytes)| bytes.len())
                .sum::<usize>(),
            live / 2 * SPRITE_INSTANCE_SIZE
        );
    }
}
