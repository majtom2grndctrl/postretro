// The planar mirror's one-pass collection beside the main view's.

use super::*;

/// The x and y of every sprite one collection packed.
fn packed_positions(bytes: &[u8]) -> Vec<(f32, f32)> {
    bytes
        .as_chunks::<SPRITE_INSTANCE_SIZE>()
        .0
        .iter()
        .map(|sprite| {
            (
                f32::from_ne_bytes(sprite[0..4].try_into().unwrap()),
                f32::from_ne_bytes(sprite[4..8].try_into().unwrap()),
            )
        })
        .collect()
}

/// Each collection's name and bytes, owned, for comparing frames.
fn owned<'a>(collections: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<(String, Vec<u8>)> {
    collections
        .map(|(name, bytes)| (name.to_owned(), bytes.to_vec()))
        .collect()
}

// One pass collects both views, the mirror over its own cells and frustum
// into its own bytes: a particle over the top of the main view that the
// water reflects lands in the mirror's bytes alone, one both views keep
// lands in both, one under the water (past the mirror's clip plane) or in
// a cell the mirror does not reach stays the main view's, and the main
// view's bytes match a frame with no mirror. A warm frame reuses every
// buffer.
#[test]
fn collect_views_packs_each_particle_into_the_views_that_keep_it() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("smoke");
    let world = two_cell_world();
    let (main_vp, camera) = mirror_proof_views();
    let both = Vec3::new(0.5, 1.5, 5.0);
    let over_the_top = Vec3::new(0.5, 5.0, 7.0);
    let under_water = Vec3::new(0.5, -1.0, 5.0);
    let other_cell = Vec3::new(-0.5, 1.5, 5.0);
    for position in [both, over_the_top, under_water, other_cell] {
        spawn_particle(&mut particles, &mut collector, position, "smoke");
    }
    // Size 1 at age 0 from the size curve: a small quad.
    let main_frustum = postretro_visibility::extract_frustum_planes(main_vp);
    let main_cells = VisibleCells::Culled(vec![0, 1]);
    let mirror_cells = VisibleCells::Culled(vec![0]);
    collector.collect_at_tick(
        &registry,
        &particles,
        Some(&world),
        &main_cells,
        0.0,
        Some(&main_frustum),
    );
    let main_alone = owned(collector.iter_collections());
    assert_eq!(
        packed_positions(&main_alone[0].1),
        [(0.5, 1.5), (0.5, -1.0), (-0.5, 1.5)],
        "the main view's own cull; the over-the-top particle is not in it"
    );
    assert!(collector.iter_mirror_collections().next().is_none());

    let collect_both = |collector: &mut ParticleRenderCollector| {
        collector.collect_views_at_tick(
            &registry,
            &particles,
            Some(&world),
            &main_cells,
            0.0,
            Some(&main_frustum),
            Some((&mirror_cells, &camera)),
        );
    };
    collect_both(&mut collector);
    assert_eq!(
        owned(collector.iter_collections()),
        main_alone,
        "the mirror leaves the main bytes"
    );
    let mirror = owned(collector.iter_mirror_collections());
    assert_eq!(mirror.len(), 1);
    assert_eq!(mirror[0].0, "smoke");
    assert_eq!(
        packed_positions(&mirror[0].1),
        [(0.5, 1.5), (0.5, 5.0)],
        "the shared particle and the mirror-only one"
    );

    let capacities = |collector: &ParticleRenderCollector| {
        [
            collector.buffers[0].bytes.capacity(),
            collector.buffers[0].mirror_bytes.capacity(),
            collector.cells.main.words.capacity(),
            collector.cells.mirror.words.capacity(),
        ]
    };
    let warm = capacities(&collector);
    collect_both(&mut collector);
    assert_eq!(capacities(&collector), warm);
    assert_eq!(owned(collector.iter_mirror_collections()), mirror);

    collector.collect_at_tick(
        &registry,
        &particles,
        Some(&world),
        &main_cells,
        0.0,
        Some(&main_frustum),
    );
    assert!(collector.iter_mirror_collections().next().is_none());
    assert_eq!(owned(collector.iter_collections()), main_alone);
}

// Projectile bodies take the same one-pass rule by their cells alone: a
// body both views reach lands in both, one only the mirror reaches in the
// mirror's bytes alone, and a frame with no mirror clears the mirror's.
#[test]
fn collect_views_packs_projectile_bodies_by_each_views_cells() {
    let mut registry = EntityRegistry::new();
    let particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    collector.register_sprite("plasma");
    let world = two_cell_world();
    let (_, camera) = mirror_proof_views();
    spawn_projectile_sprite(&mut registry, Vec3::new(0.5, 1.0, 4.0), "plasma");
    spawn_projectile_sprite(&mut registry, Vec3::new(-0.5, 1.0, 4.0), "plasma");
    let main_cells = VisibleCells::Culled(vec![0]);

    collector.collect_views_at_tick(
        &registry,
        &particles,
        Some(&world),
        &main_cells,
        0.0,
        None,
        Some((&VisibleCells::Culled(vec![0, 1]), &camera)),
    );
    let main: Vec<_> = collector.iter_collections().collect();
    assert_eq!(packed_positions(main[0].1), [(0.5, 1.0)]);
    let mirror: Vec<_> = collector.iter_mirror_collections().collect();
    let mut reflected = packed_positions(mirror[0].1);
    reflected.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(reflected, [(-0.5, 1.0), (0.5, 1.0)]);

    collector.collect(&registry, &particles, Some(&world), &main_cells);
    assert!(collector.iter_mirror_collections().next().is_none());
    let main: Vec<_> = collector.iter_collections().collect();
    assert_eq!(packed_positions(main[0].1), [(0.5, 1.0)]);
}
