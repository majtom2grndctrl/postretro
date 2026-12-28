// Per-billboard cell culling and frustum rejection in the main view.

use super::*;
use postretro_foundation::ParticleDirection;

#[test]
fn collect_packs_particle_in_a_visible_cell() {
    // Particle lands in cell 0; the visible set includes cell 0 => packed.
    // Mirrors `mesh_render::collect_emits_one_visible_*`.
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = single_cell_world();
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(1.0, 2.0, 3.0),
        "smoke",
    );

    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
    );
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].1.len(), SPRITE_INSTANCE_SIZE);
}

#[test]
fn collect_excludes_particle_in_a_nonvisible_cell() {
    // Particle lands in cell 0, but only cell 1 is visible => culled out.
    // Mirrors `mesh_render::collect_excludes_mesh_in_nonvisible_cell`.
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = single_cell_world();
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(1.0, 2.0, 3.0),
        "smoke",
    );

    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![1]),
    );
    assert!(
        collector.iter_collections().next().is_none(),
        "particle whose own cell is not visible must not be packed"
    );
}

// Regression: culling by the emitter's cell hid particles that had drifted into
// view, and drew those that had drifted out of it.
#[test]
fn collect_culls_each_particle_by_its_own_cell_wherever_it_was_thrown() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite("smoke");
    let world = two_cell_world();
    // From one point in cell 0, one stays and one crosses into cell 1.
    for speed in [0.0, 10.0] {
        let layer = ParticleLayer {
            direction: ParticleDirection::Along([-1.0, 0.0, 0.0]),
            speed: DrawRange::fixed(speed),
            ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(10_000.0))
        };
        throw_one(&mut particles, layer, collection, Vec3::new(5.0, 0.0, 0.0));
    }
    particles.step(1.0, |_| (0.0, Vec3::ZERO));

    for (cell, x) in [(0, 5.0), (1, -5.0)] {
        collector.collect(
            &registry,
            &particles,
            Some(&world),
            &VisibleCells::Culled(vec![cell]),
        );
        let drawn: Vec<f32> = collector
            .iter_collections()
            .flat_map(|(_, bytes)| unpacked(bytes))
            .map(|sprite| sprite.position.x)
            .collect();
        assert_eq!(drawn.len(), 1, "cell {cell}");
        assert!((drawn[0] - x).abs() < 1e-4, "cell {cell}: {}", drawn[0]);
    }
}

#[test]
fn collect_draws_all_particles_when_visibility_is_draw_all() {
    // No portal culling this frame: every particle draws regardless of any
    // cell (no locator descent runs) — no regression. Both particles are
    // in the hidden back cell 1, yet `DrawAll` packs both. Mirrors the mesh
    // draw-all path.
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, 0.0, 0.0),
        "smoke",
    );
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, 1.0, 0.0),
        "smoke",
    );

    collector.collect(&registry, &particles, Some(&world), &VisibleCells::DrawAll);
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].1.len(), 2 * SPRITE_INSTANCE_SIZE);
}

#[test]
fn collect_keeps_rotated_quad_overlapping_frustum_with_center_outside() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite("smoke");
    // The shader's size-2 square, rotated pi/4, reaches 1.414 from its
    // center. A half-side-only bound would incorrectly drop its left tip.
    for x in [1.2, 1.6] {
        let layer = ParticleLayer {
            size: Some(DrawRange::fixed(2.0)),
            rotation_degrees: DrawRange::fixed(45.0),
            ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(10_000.0))
        };
        throw_one(&mut particles, layer, collection, Vec3::new(x, 0.0, 0.0));
    }
    particles.step(1.0, |_| (0.0, Vec3::ZERO));
    let frustum = Frustum {
        planes: vec![postretro_visibility::FrustumPlane {
            normal: -Vec3::X,
            dist: 0.0,
        }],
    };
    let world = single_cell_world();
    for visible in [VisibleCells::Culled(vec![0]), VisibleCells::DrawAll] {
        collector.collect_at_tick(
            &registry,
            &particles,
            Some(&world),
            &visible,
            0.0,
            Some(&frustum),
        );
        let bytes = collector
            .iter_collections()
            .next()
            .expect("overlapping quad draws")
            .1;
        let sprites = unpacked(bytes);
        assert_eq!(sprites.len(), 1);
        assert!((sprites[0].position.x - 1.2).abs() < 1e-6);
        assert!((sprites[0].size - 2.0).abs() < 1e-6);
        assert!((sprites[0].rotation - std::f32::consts::FRAC_PI_4).abs() < 1e-4);
    }
}

// With the mirror too, a quad both views' frusta reject (left of the main
// view, under the water) never descends the locator.
#[test]
fn collect_rejects_offscreen_quad_before_cell_locator_descent() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    spawn_particle(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, -3.0, 0.0),
        "smoke",
    );
    let frustum = Frustum {
        planes: vec![postretro_visibility::FrustumPlane {
            normal: Vec3::X,
            dist: 0.0,
        }],
    };
    let mut world = single_cell_world();
    // A deliberately invalid locator makes any accidental descent fail.
    world.cell_locator_root = postretro_level_loader::CellLocatorChild::Node(usize::MAX);
    collector.collect_at_tick(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
        0.0,
        Some(&frustum),
    );
    assert!(collector.iter_collections().next().is_none());

    let (_, camera) = mirror_proof_views();
    collector.collect_views_at_tick(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
        0.0,
        Some(&frustum),
        Some((&VisibleCells::Culled(vec![0]), &camera)),
    );
    assert!(collector.iter_collections().next().is_none());
    assert!(collector.mirror_sprite_draws().next().is_none());
}
