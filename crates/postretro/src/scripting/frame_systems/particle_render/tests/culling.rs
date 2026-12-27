// Per-billboard cell culling and frustum rejection in the main view.

use super::*;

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

#[test]
fn collect_draws_particle_that_drifted_into_view_from_a_hidden_emitter() {
    // The exact regression the per-emitter cull caused. The emitter sits in
    // the BACK half (cell 1, NOT visible), but the particle has drifted into
    // the FRONT half (cell 0, visible). The billboard must draw: it is in
    // view, even though its emitter's cell is culled.
    let mut registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    let emitter = spawn_emitter(&mut registry, Vec3::new(-5.0, 0.0, 0.0)); // cell 1
    spawn_particle_for(
        &mut particles,
        &mut collector,
        Vec3::new(5.0, 0.0, 0.0), // cell 0 - drifted into view
        "smoke",
        Some(emitter),
    );

    // Only cell 0 is visible (the emitter's cell 1 is hidden behind a wall).
    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
    );
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(
        pairs.len(),
        1,
        "particle that drifted into a visible cell must draw even when its emitter is hidden"
    );
    assert_eq!(pairs[0].1.len(), SPRITE_INSTANCE_SIZE);
}

#[test]
fn collect_culls_particle_that_drifted_out_of_view_from_a_visible_emitter() {
    // The mirror case. The emitter sits in the FRONT half (cell 0, visible),
    // but the particle has drifted into the BACK half (cell 1, NOT visible).
    // The billboard must be culled — it is out of view — even though its
    // emitter is on-screen.
    let mut registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    let emitter = spawn_emitter(&mut registry, Vec3::new(5.0, 0.0, 0.0)); // cell 0
    spawn_particle_for(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, 0.0, 0.0), // cell 1 - drifted out of view
        "smoke",
        Some(emitter),
    );

    // Only cell 0 (the emitter's own cell) is visible.
    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
    );
    assert!(
        collector.iter_collections().next().is_none(),
        "particle that drifted out of view must be culled even when its emitter is on-screen"
    );
}

#[test]
fn collect_culls_two_particles_of_one_emitter_independently_by_their_own_cells() {
    // Two particles share one emitter (in the visible front cell 0) but have
    // drifted apart: one stays in cell 0 (visible), one crossed into cell 1
    // (hidden). The cull is per-particle, so exactly one draws — the shared
    // emitter does NOT gate both alike.
    let mut registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    let emitter = spawn_emitter(&mut registry, Vec3::new(5.0, 0.0, 0.0)); // cell 0
    spawn_particle_for(
        &mut particles,
        &mut collector,
        Vec3::new(5.0, 0.0, 0.0), // cell 0 - visible
        "smoke",
        Some(emitter),
    );
    spawn_particle_for(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, 0.0, 0.0), // cell 1 - hidden
        "smoke",
        Some(emitter),
    );

    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
    );
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(
        pairs.len(),
        1,
        "the cell-0 particle draws, the cell-1 one does not"
    );
    assert_eq!(
        pairs[0].1.len(),
        SPRITE_INSTANCE_SIZE,
        "exactly one of the two sibling particles is packed"
    );
}

#[test]
fn collect_culls_or_draws_orphaned_particle_by_its_own_cell() {
    // An orphaned particle (emitter despawned) gets no special case: it is
    // culled or drawn purely by its own cell, like any other particle.
    let mut registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    let emitter = spawn_emitter(&mut registry, Vec3::new(5.0, 0.0, 0.0));
    // Particle in the hidden back cell 1.
    spawn_particle_for(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, 0.0, 0.0),
        "smoke",
        Some(emitter),
    );

    // Orphan it: its own cell (1) is not visible => culled, no special case.
    registry.despawn(emitter).unwrap();
    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
    );
    assert!(
        collector.iter_collections().next().is_none(),
        "orphaned particle in a hidden cell is culled by its own cell"
    );

    // Make the orphan's own cell visible => it draws.
    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![1]),
    );
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1, "orphaned particle in a visible cell draws");
    assert_eq!(pairs[0].1.len(), SPRITE_INSTANCE_SIZE);
}

#[test]
fn collect_culls_particle_with_no_emitter_backref_by_its_own_cell() {
    // A particle with `emitter == None` is culled by its own cell, same as
    // any other — there is no orphan/no-backref escape hatch anymore.
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    // Particle in cell 1, which is not visible => culled.
    particles.configure_impact_collection(collector.resolve_collection("smoke").unwrap());
    assert!(particles.spawn_impact(Vec3::new(-5.0, 0.0, 0.0), Vec3::ZERO, 0));
    assert!(particles.iter().next().unwrap().emitter.is_none());

    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![0]),
    );
    assert!(
        collector.iter_collections().next().is_none(),
        "no-backref particle in a hidden cell is culled by its own cell"
    );

    // Its own cell becomes visible => it draws.
    collector.collect(
        &registry,
        &particles,
        Some(&world),
        &VisibleCells::Culled(vec![1]),
    );
    let pairs: Vec<(&str, &[u8])> = collector.iter_collections().collect();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].1.len(), SPRITE_INSTANCE_SIZE);
}

#[test]
fn collect_draws_all_particles_when_visibility_is_draw_all() {
    // No portal culling this frame: every particle draws regardless of any
    // cell (no locator descent runs) — no regression. Both particles are
    // in the hidden back cell 1, yet `DrawAll` packs both. Mirrors the mesh
    // draw-all path.
    let mut registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    let emitter = spawn_emitter(&mut registry, Vec3::new(-5.0, 0.0, 0.0));
    spawn_particle_for(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, 0.0, 0.0),
        "smoke",
        Some(emitter),
    );
    spawn_particle_for(
        &mut particles,
        &mut collector,
        Vec3::new(-5.0, 1.0, 0.0),
        "smoke",
        Some(emitter),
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
    let parameters = postretro_sim::particle_pool::ParticleParameters {
        lifetime: 10.0,
        buoyancy: 0.0,
        drag: 0.0,
        size_curve: [2.0].into(),
        opacity_curve: [0.5].into(),
        collection,
        tint: [1.0; 3],
    };
    // The shader's size-2 square, rotated pi/4, reaches 1.414 from its
    // center. A half-side-only bound would incorrectly drop its left tip.
    assert!(particles.spawn_emitter(
        EntityId::from_raw(1),
        &parameters,
        Vec3::new(1.2, 0.0, 0.0),
        Vec3::ZERO,
        std::f32::consts::FRAC_PI_4
    ));
    assert!(particles.spawn_emitter(
        EntityId::from_raw(2),
        &parameters,
        Vec3::new(1.6, 0.0, 0.0),
        Vec3::ZERO,
        std::f32::consts::FRAC_PI_4
    ));
    particles.step(&registry, 1.0, |_| (0.0, Vec3::ZERO));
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
        assert_eq!(bytes.len(), SPRITE_INSTANCE_SIZE);
        let position_x = f32::from_ne_bytes(bytes[0..4].try_into().unwrap());
        let size = f32::from_ne_bytes(bytes[16..20].try_into().unwrap());
        let rotation = f32::from_ne_bytes(bytes[20..24].try_into().unwrap());
        assert!((position_x - 1.2).abs() < 1e-6);
        assert!((size - 2.0).abs() < 1e-6);
        assert!((rotation - std::f32::consts::FRAC_PI_4).abs() < 1e-6);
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
    assert!(collector.iter_mirror_collections().next().is_none());
}
