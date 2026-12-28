// What each packed sprite shows: its frame, colour, glow, size and streak, and how
// far past a view's edge it is kept for them.

use super::*;
use postretro_foundation::ParticleFrames;
use postretro_sim::particle_pool::ParticleView;

fn sheet(frame_count: u32, width: u32) -> SpriteArt {
    SpriteArt {
        frame_count,
        width,
        ..SpriteArt::default()
    }
}

fn throw(pool: &mut ParticlePool, layer: &ParticleLayer, collection: usize) {
    let before = pool.len();
    let effect = ParticleEffect {
        name: "look".to_owned(),
        layers: vec![layer.clone()].into(),
    };
    pool.throw(
        &EffectThrow {
            effect: &effect,
            point: Vec3::ZERO,
            normal: Vec3::Y,
            struck: false,
            shot: None,
            velocity: Vec3::ZERO,
            tick: 0,
            order: 0,
            age: 0.0,
        },
        |_| Some(collection),
    );
    assert!(pool.len() > before);
}

/// Every sprite the main view draws on `blend`.
fn drawn(
    collector: &mut ParticleRenderCollector,
    pool: &ParticlePool,
    blend: ParticleBlend,
) -> Vec<SpriteInstance> {
    collector.collect(&EntityRegistry::new(), pool, None, &VisibleCells::DrawAll);
    collector
        .sprite_draws()
        .filter(|draw| draw.blend == blend)
        .flat_map(|draw| unpacked(draw.instances))
        .collect()
}

/// A live particle, to pose at any age and lifetime.
fn particle(frames: ParticleFrames) -> ParticleView {
    let mut pool = ParticlePool::new();
    let layer = ParticleLayer {
        burst: [1, 1],
        frames,
        ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(1000.0))
    };
    throw(&mut pool, &layer, 0);
    pool.iter().next().expect("one particle")
}

#[test]
fn over_lifetime_frames_play_once_through_at_both_ends_of_a_lifetime_range() {
    let art = sheet(4, 1);
    let posed = particle(ParticleFrames::OverLifetime);
    for lifetime in [0.1, 3.0] {
        let shown = [0.0, 0.2, 0.3, 0.6, 0.8, 0.99, 1.0].map(|share| {
            art.particle_frame(&ParticleView {
                age: lifetime * share,
                lifetime,
                ..posed
            })
        });
        assert_eq!(shown, [0, 0, 1, 2, 3, 3, 3], "over {lifetime} s");
    }
}

#[test]
fn per_second_frames_step_at_their_rate_whatever_the_life() {
    let art = sheet(3, 1);
    let posed = particle(ParticleFrames::PerSecond(10.0));
    for lifetime in [0.5, 3.0] {
        let shown = [0.0, 0.05, 0.15, 0.25, 0.35].map(|age| {
            art.particle_frame(&ParticleView {
                age,
                lifetime,
                ..posed
            })
        });
        assert_eq!(shown, [0, 0, 1, 2, 0], "over {lifetime} s");
    }
}

#[test]
fn random_frames_differ_within_a_burst_and_hold_as_it_ages() {
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite("smoke");
    collector.set_sprite_art(collection, sheet(3, 1));
    let mut pool = ParticlePool::new();
    let layer = ParticleLayer {
        burst: [40, 40],
        frames: ParticleFrames::Random,
        ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(1000.0))
    };
    throw(&mut pool, &layer, collection);
    let frames = |collector: &mut ParticleRenderCollector, pool: &ParticlePool| -> Vec<u32> {
        drawn(collector, pool, ParticleBlend::Additive)
            .iter()
            .map(|sprite| sprite.frame)
            .collect()
    };
    let at_birth = frames(&mut collector, &pool);
    for frame in 0..3 {
        assert!(at_birth.contains(&frame), "{frame} in {at_birth:?}");
    }
    assert!(at_birth.iter().all(|&frame| frame < 3), "{at_birth:?}");
    pool.step(0.8, |_| (0.0, Vec3::ZERO));
    assert_eq!(frames(&mut collector, &pool), at_birth);
}

#[test]
fn a_burst_draws_shades_between_its_colours_that_age_along_their_curves_on_both_blends() {
    for blend in [ParticleBlend::Additive, ParticleBlend::Cutout] {
        let mut collector = ParticleRenderCollector::new();
        let collection = collector.register_sprite("smoke");
        let mut pool = ParticlePool::new();
        let layer = ParticleLayer {
            burst: [40, 40],
            color: [[2.0, 0.0, 1.0], [4.0, 0.0, 1.0]],
            color_over_lifetime: [[1.0, 1.0, 1.0], [0.0, 1.0, 1.0]].into(),
            emissive: DrawRange::fixed(6.0),
            emissive_over_lifetime: [1.0, 0.0].into(),
            ..ParticleLayer::new(blend, "smoke", DrawRange::fixed(1000.0))
        };
        throw(&mut pool, &layer, collection);

        let born = drawn(&mut collector, &pool, blend);
        assert_eq!(born.len(), 40, "{blend:?}");
        let reds = || born.iter().map(|sprite| sprite.color[0]);
        let (least, most) = (
            reds().fold(f32::INFINITY, f32::min),
            reds().fold(0.0, f32::max),
        );
        assert!(least >= 2.0 && most <= 4.0, "{least} to {most}");
        assert!(most - least > 1.0, "one burst, many shades");
        assert!(born.iter().all(|sprite| sprite.color[1..] == [0.0, 1.0]));
        assert!(born.iter().all(|sprite| sprite.emissive == 6.0));

        // Three quarters through, red and the glow keep a quarter.
        pool.step(0.75, |_| (0.0, Vec3::ZERO));
        let aged = drawn(&mut collector, &pool, blend);
        for (aged, born) in aged.iter().zip(&born) {
            assert!((aged.color[0] - born.color[0] * 0.25).abs() < 0.01);
            assert_eq!(aged.color[1..], born.color[1..]);
            assert!((aged.emissive - 1.5).abs() < 0.01, "{}", aged.emissive);
        }
    }
}

#[test]
fn a_layer_without_a_size_draws_and_culls_at_its_arts_own_size_grown() {
    let mut pool = ParticlePool::new();
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite("smoke");
    let layer = ParticleLayer {
        burst: [1, 1],
        size_over_lifetime: [2.0].into(),
        ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(1000.0))
    };
    throw(&mut pool, &layer, collection);
    // The particle sits this far outside the frustum's one plane.
    let frustum = Frustum {
        planes: vec![postretro_visibility::FrustumPlane {
            normal: Vec3::X,
            dist: -0.25,
        }],
    };
    for (width, size, kept) in [(8, 0.5, true), (4, 0.25, false)] {
        collector.set_sprite_art(collection, sheet(1, width));
        let sprites = drawn(&mut collector, &pool, ParticleBlend::Additive);
        assert_eq!(sprites.len(), 1);
        assert_eq!(sprites[0].size, size, "art {width} pixels across");
        collector.collect_at_tick(
            &EntityRegistry::new(),
            &pool,
            None,
            &VisibleCells::DrawAll,
            0.0,
            Some(&frustum),
        );
        assert_eq!(collector.iter_collections().count(), usize::from(kept));
    }

    // A finer grid makes the same art smaller.
    collector.set_sprite_art(collection, sheet(1, 8));
    collector.set_pixels_per_meter(64.0);
    let sprites = drawn(&mut collector, &pool, ParticleBlend::Additive);
    assert_eq!(sprites[0].size, 0.25);
}

/// A particle a quarter of a metre wide, flying up at ten metres a second.
fn flying(stretch_ms: f32, pixel_look: bool) -> (ParticleRenderCollector, ParticlePool) {
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite("smoke");
    let mut pool = ParticlePool::new();
    let layer = ParticleLayer {
        burst: [1, 1],
        speed: DrawRange::fixed(10.0),
        size: Some(DrawRange::fixed(0.25)),
        rotation_degrees: DrawRange::fixed(90.0),
        stretch_ms,
        pixel_look,
        ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(1000.0))
    };
    throw(&mut pool, &layer, collection);
    (collector, pool)
}

#[test]
fn a_streak_packs_its_travel_and_no_turn_of_its_own() {
    for (stretch_ms, stretch, rotation) in [
        (50.0, Vec3::Y * 0.5, 0.0),
        (0.0, Vec3::ZERO, std::f32::consts::FRAC_PI_2),
    ] {
        let (mut collector, pool) = flying(stretch_ms, true);
        let sprites = drawn(&mut collector, &pool, ParticleBlend::Additive);
        assert!(
            sprites[0].stretch.distance(stretch) < 1e-3,
            "{}",
            sprites[0].stretch
        );
        assert!((sprites[0].rotation - rotation).abs() < 1e-3);
        assert!(sprites[0].pixel_look);
    }
}

#[test]
fn a_sprite_is_kept_as_far_past_the_frustum_as_its_streak_and_grid_reach() {
    // The bare quad reaches 0.177 m from the particle at any turn.
    for (stretch_ms, pixel_look, past, kept) in [
        (0.0, false, 0.17, true),
        (0.0, false, 0.2, false),
        (0.0, true, 0.2, true),
        (0.0, true, 0.3, false),
        (50.0, false, 0.6, true),
        (50.0, true, 0.7, true),
        (50.0, true, 0.8, false),
    ] {
        let (mut collector, pool) = flying(stretch_ms, pixel_look);
        let frustum = Frustum {
            planes: vec![postretro_visibility::FrustumPlane {
                normal: Vec3::NEG_Y,
                dist: -past,
            }],
        };
        collector.collect_at_tick(
            &EntityRegistry::new(),
            &pool,
            None,
            &VisibleCells::DrawAll,
            0.0,
            Some(&frustum),
        );
        assert_eq!(
            collector.iter_collections().count(),
            usize::from(kept),
            "{stretch_ms} ms, grid {pixel_look}, {past} m past"
        );
    }
}

#[test]
fn particles_on_one_random_frame_still_fade_in_orders_of_their_own() {
    let mut collector = ParticleRenderCollector::new();
    let collection = collector.register_sprite("smoke");
    collector.set_sprite_art(collection, sheet(3, 1));
    let mut pool = ParticlePool::new();
    let layer = ParticleLayer {
        burst: [40, 40],
        frames: ParticleFrames::Random,
        ..ParticleLayer::new(ParticleBlend::Cutout, "smoke", DrawRange::fixed(1000.0))
    };
    throw(&mut pool, &layer, collection);
    let sprites = drawn(&mut collector, &pool, ParticleBlend::Cutout);
    let seeds: Vec<f32> = sprites
        .iter()
        .filter(|sprite| sprite.frame == 0)
        .map(|sprite| sprite.noise_seed)
        .collect();
    let least = seeds.iter().copied().fold(1.0, f32::min);
    let most = seeds.iter().copied().fold(0.0, f32::max);
    // One frame's draws lie within a third.
    assert!(most - least > 0.4, "{seeds:?}");
}
