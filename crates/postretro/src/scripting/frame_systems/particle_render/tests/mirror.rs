// The planar mirror's one-pass collection beside the main view's.

use super::*;
use crate::render::SpriteCollectionDraw;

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

/// Each draw's collection, blend and bytes, owned, for comparing frames.
fn owned<'a>(
    draws: impl Iterator<Item = SpriteCollectionDraw<'a>>,
) -> Vec<(String, ParticleBlend, Vec<u8>)> {
    draws
        .map(|draw| {
            (
                draw.collection.to_owned(),
                draw.blend,
                draw.instances.to_vec(),
            )
        })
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
    let main_alone = owned(collector.sprite_draws());
    assert_eq!(
        packed_positions(&main_alone[0].2),
        [(0.5, 1.5), (0.5, -1.0), (-0.5, 1.5)],
        "the main view's own cull; the over-the-top particle is not in it"
    );
    assert!(collector.mirror_sprite_draws().next().is_none());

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
        owned(collector.sprite_draws()),
        main_alone,
        "the mirror leaves the main bytes"
    );
    let mirror = owned(collector.mirror_sprite_draws());
    assert_eq!(mirror.len(), 1);
    assert_eq!(mirror[0].0, "smoke");
    assert_eq!(
        packed_positions(&mirror[0].2),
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
    assert_eq!(owned(collector.mirror_sprite_draws()), mirror);

    collector.collect_at_tick(
        &registry,
        &particles,
        Some(&world),
        &main_cells,
        0.0,
        Some(&main_frustum),
    );
    assert!(collector.mirror_sprite_draws().next().is_none());
    assert_eq!(owned(collector.sprite_draws()), main_alone);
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
    let mirror: Vec<_> = collector.mirror_sprite_draws().collect();
    let mut reflected = packed_positions(mirror[0].instances);
    reflected.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(reflected, [(-0.5, 1.0), (0.5, 1.0)]);

    collector.collect(&registry, &particles, Some(&world), &main_cells);
    assert!(collector.mirror_sprite_draws().next().is_none());
    let main: Vec<_> = collector.iter_collections().collect();
    assert_eq!(packed_positions(main[0].1), [(0.5, 1.0)]);
}

// Each view keeps a cutout apart from the additive sprites of its collection,
// and the mirror's cutouts leave the main view's bytes alone.
#[test]
fn collect_views_packs_each_blend_apart_in_each_view_that_keeps_it() {
    let registry = EntityRegistry::new();
    let mut particles = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite("chip");
    let (main_vp, camera) = mirror_proof_views();
    let (both, over_the_top) = (Vec3::new(0.5, 1.5, 5.0), Vec3::new(0.5, 5.0, 7.0));
    for (blend, position) in [
        (ParticleBlend::Additive, both),
        (ParticleBlend::Cutout, both + Vec3::X),
        (ParticleBlend::Cutout, over_the_top),
    ] {
        let layer = ParticleLayer {
            size: Some(DrawRange::fixed(0.2)),
            ..ParticleLayer::new(blend, "chip", DrawRange::fixed(1000.0))
        };
        throw_one(&mut particles, layer, collection, position);
    }
    let frustum = postretro_visibility::extract_frustum_planes(main_vp);
    let all = VisibleCells::DrawAll;
    let mut frame = |mirror| {
        collector.collect_views_at_tick(
            &registry,
            &particles,
            None,
            &all,
            0.0,
            Some(&frustum),
            mirror,
        );
        [
            owned(collector.sprite_draws()),
            owned(collector.mirror_sprite_draws()),
        ]
        .map(|draws| {
            draws
                .into_iter()
                .map(|(_, blend, bytes)| (blend, packed_positions(&bytes)))
                .collect::<Vec<_>>()
        })
    };
    let [main, mirror] = frame(Some((&all, &camera)));
    let additive = (ParticleBlend::Additive, vec![(0.5, 1.5)]);
    assert_eq!(
        main,
        [(ParticleBlend::Cutout, vec![(1.5, 1.5)]), additive.clone()]
    );
    assert_eq!(
        mirror,
        [
            (ParticleBlend::Cutout, vec![(1.5, 1.5), (0.5, 5.0)]),
            additive
        ]
    );
    assert_eq!(frame(None), [main, vec![]], "a frame with no mirror view");
}
