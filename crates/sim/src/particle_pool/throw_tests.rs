// Thrown effects: when their layers fall due, what outlives them, and draws
// that repeat.
// See: context/lib/entity_model.md §8.

use super::tests::{assert_same, by_lifetime, close, coast, effect, throw_of, warnings};
use super::*;
use postretro_foundation::{DrawRange, ParticleCollide, ParticleEffect};
use postretro_test_log_capture::LogCapture;

/// Ways to pass one second: 20 and 240 frames, and one stalled frame.
const SECONDS: [(f32, usize); 3] = [(1.0 / 20.0, 20), (1.0 / 240.0, 240), (1.0, 1)];

fn puff(lifetime_ms: DrawRange) -> ParticleLayer {
    ParticleLayer {
        speed: DrawRange::new(1.0, 3.0),
        spread_degrees: 40.0,
        ..ParticleLayer::new(ParticleBlend::Additive, "puff", lifetime_ms)
    }
}

/// A burst at once, and a layer that follows it for half a second.
fn blast() -> ParticleEffect {
    effect(
        "blast",
        vec![
            ParticleLayer {
                burst: [4, 9],
                ..puff(DrawRange::new(2000.0, 3000.0))
            },
            ParticleLayer {
                delay_ms: DrawRange::new(100.0, 140.0),
                burst: [3, 3],
                rate: 40.0,
                duration_ms: Some(500.0),
                ..puff(DrawRange::new(4000.0, 5000.0))
            },
        ],
    )
}

fn lasting(burst: u32) -> ParticleLayer {
    ParticleLayer {
        burst: [burst; 2],
        ..puff(DrawRange::new(4000.0, 5000.0))
    }
}

#[test]
fn a_delayed_and_a_timed_layer_throw_the_same_particles_at_every_frame_rate() {
    let blast = blast();
    let runs = SECONDS.map(|(delta, frames)| {
        let mut pool = ParticlePool::new();
        pool.throw(&throw_of(&blast), |_| Some(0));
        for _ in 0..frames {
            coast(&mut pool, delta);
        }
        assert_eq!(pool.unfinished_layers(), 0);
        by_lifetime(&pool)
    });
    for run in &runs {
        assert_same(run, &runs[0], "one second");
    }

    let late: Vec<_> = runs[2].iter().filter(|view| view.lifetime > 3.5).collect();
    // Its burst, and forty a second for half of one.
    assert_eq!(late.len(), 3 + 20);
    let oldest = late.iter().fold(0.0_f32, |age, view| age.max(view.age));
    let youngest = late.iter().fold(1.0_f32, |age, view| age.min(view.age));
    assert!((0.86..=0.9).contains(&oldest), "after its delay: {oldest}");
    close(oldest - youngest, 19.0 / 40.0);
}

#[test]
fn a_late_throw_enters_as_if_it_had_been_on_time() {
    let blast = blast();
    let run = |age: f32, frames: usize| {
        let mut pool = ParticlePool::new();
        let throw = EffectThrow {
            age,
            ..throw_of(&blast)
        };
        pool.throw(&throw, |_| Some(0));
        for _ in 0..frames {
            coast(&mut pool, 0.05);
        }
        by_lifetime(&pool)
    };
    let on_time = run(0.0, 20);
    // Inside the delay, inside the rate's half second and after it.
    for late in [1, 5, 15] {
        let late_run = run(late as f32 * 0.05, 20 - late);
        assert_same(&late_run, &on_time, "a throw presented late");
    }
}

#[test]
fn throws_at_one_point_on_one_tick_differ_and_repeat_exactly() {
    let blast = blast();
    let run = |orders: &[u32], (delta, frames): (f32, usize)| {
        let mut pool = ParticlePool::new();
        for &order in orders {
            let throw = EffectThrow {
                order,
                ..throw_of(&blast)
            };
            pool.throw(&throw, |_| Some(0));
        }
        for _ in 0..frames {
            coast(&mut pool, delta);
        }
        by_lifetime(&pool)
            .iter()
            .map(|view| (view.lifetime.to_bits(), view.velocity.to_array()))
            .collect::<Vec<_>>()
    };
    let (first, second) = (run(&[0], SECONDS[0]), run(&[1], SECONDS[0]));
    assert!(first.iter().all(|particle| !second.contains(particle)));
    let both = run(&[0, 1], SECONDS[0]);
    assert_eq!(both.len(), first.len() + second.len());
    for way in SECONDS {
        assert_eq!(run(&[0, 1], way), both);
    }
}

#[test]
fn a_layer_with_no_sprite_shifts_none_of_the_others_draws() {
    let blast = blast();
    let thrown = |first: Option<usize>| {
        let mut layers = blast.layers.to_vec();
        layers[0].sprite = "missing".to_owned();
        let edited = effect("blast", layers);
        let mut pool = ParticlePool::new();
        pool.throw(&throw_of(&edited), |sprite| match sprite {
            "missing" => first,
            _ => Some(1),
        });
        coast(&mut pool, 1.0);
        let mut particles = by_lifetime(&pool);
        particles.retain(|view| view.collection == 1);
        particles
    };
    let alone = thrown(None);
    assert_eq!(alone.len(), 23);
    assert_same(&alone, &thrown(Some(0)), "beside the first layer");
}

#[test]
fn a_thrown_rate_with_no_duration_emits_nothing_and_warns_once() {
    let capture = LogCapture::start();
    let endless = effect(
        "endless",
        vec![
            ParticleLayer {
                rate: 30.0,
                ..lasting(3)
            },
            lasting(2),
            ParticleLayer {
                rate: 30.0,
                delay_ms: DrawRange::fixed(50.0),
                ..lasting(1)
            },
        ],
    );
    let mut pool = ParticlePool::new();
    for order in 0..2 {
        let throw = EffectThrow {
            order,
            ..throw_of(&endless)
        };
        pool.throw(&throw, |_| Some(0));
    }
    coast(&mut pool, 1.0);
    assert_eq!(pool.len(), 2 * (3 + 2 + 1), "every burst and no more");
    assert_eq!(pool.unfinished_layers(), 0);
    assert_eq!(warnings(&capture, "`endless`"), 1);
}

#[test]
fn a_waiting_layer_outlives_its_effect_and_an_unload_drops_it() {
    let delayed = |sprite: &str| {
        effect(
            "delayed",
            vec![ParticleLayer {
                sprite: sprite.to_owned(),
                delay_ms: DrawRange::fixed(100.0),
                speed: DrawRange::ZERO,
                ..lasting(2)
            }],
        )
    };
    let collection_of = |sprite: &str| Some(if sprite == "old" { 1 } else { 2 });
    let mut pool = ParticlePool::new();
    let throw_at = |pool: &mut ParticlePool, sprite: &str, point: Vec3| {
        // The effect itself is gone as soon as it is thrown.
        let effect = delayed(sprite);
        let throw = EffectThrow {
            point,
            ..throw_of(&effect)
        };
        pool.throw(&throw, collection_of);
    };
    throw_at(&mut pool, "old", Vec3::X);
    coast(&mut pool, 0.05);
    assert!(pool.is_empty());
    throw_at(&mut pool, "new", Vec3::Z);
    coast(&mut pool, 0.06);
    let first: Vec<_> = pool.iter().collect();
    assert_eq!(first.len(), 2);
    assert!(
        first
            .iter()
            .all(|view| view.collection == 1 && view.position == Vec3::X)
    );
    coast(&mut pool, 0.05);
    assert_eq!(pool.iter().filter(|view| view.collection == 2).count(), 2);

    throw_at(&mut pool, "old", Vec3::X);
    assert_eq!(pool.unfinished_layers(), 1);
    pool.clear();
    assert_eq!(pool.unfinished_layers(), 0);
    coast(&mut pool, 1.0);
    assert!(pool.is_empty());
}

#[test]
fn unfinished_layers_past_the_limit_drop_and_those_waiting_all_throw() {
    let capture = LogCapture::start();
    let delayed = effect(
        "delayed",
        vec![ParticleLayer {
            delay_ms: DrawRange::fixed(100.0),
            ..lasting(1)
        }],
    );
    let plain = effect("plain", vec![lasting(1)]);
    let mut pool = ParticlePool::new();
    for order in 0..MAX_UNFINISHED_LAYERS as u32 + 5 {
        let throw = EffectThrow {
            order,
            ..throw_of(&delayed)
        };
        pool.throw(&throw, |_| Some(0));
    }
    assert_eq!(pool.unfinished_layers(), MAX_UNFINISHED_LAYERS);
    assert_eq!(warnings(&capture, "thrown layers"), 1);
    // A plain burst takes no place, so it needs none.
    pool.throw(&throw_of(&plain), |_| Some(1));
    assert_eq!(pool.len(), 1);

    coast(&mut pool, 0.2);
    assert_eq!(pool.len(), 1 + MAX_UNFINISHED_LAYERS);
    assert_eq!(pool.unfinished_layers(), 0);
}

#[test]
fn sustained_fire_stays_within_the_limit() {
    let capture = LogCapture::start();
    let blast = blast();
    let mut pool = ParticlePool::new();
    let mut most = 0;
    // Three hits a frame, 180 a second, each leaving a layer that takes at
    // most 640 ms.
    for tick in 0..300 {
        for order in 0..3 {
            let throw = EffectThrow {
                tick,
                order,
                ..throw_of(&blast)
            };
            pool.throw(&throw, |_| Some(0));
        }
        coast(&mut pool, 1.0 / 60.0);
        most = most.max(pool.unfinished_layers());
    }
    assert!((100..=120).contains(&most), "{most} at once");
    assert_eq!(warnings(&capture, "[Particles]"), 0);
}

#[test]
fn a_particles_age_counts_from_its_throw_and_not_from_its_frame() {
    // Half a second stalls; the sparks live a tenth of one.
    const FRAME: f32 = 0.5;
    for collide in [None, Some(ParticleCollide::Stick)] {
        let sparks = effect(
            "sparks",
            vec![ParticleLayer {
                burst: [1, 1],
                speed: DrawRange::fixed(10.0),
                collide,
                ..ParticleLayer::new(ParticleBlend::Additive, "spark", DrawRange::fixed(100.0))
            }],
        );
        let after = |age: f32| {
            let mut pool = ParticlePool::new();
            let throw = EffectThrow {
                struck: true,
                age,
                ..throw_of(&sparks)
            };
            pool.throw(&throw, |_| Some(0));
            coast(&mut pool, FRAME);
            pool.iter().next()
        };
        for since in [0.01, 0.06] {
            let spark = after(since - FRAME).expect("a hit late in the frame shows");
            assert!((spark.age - since).abs() < 1e-5);
            assert!((spark.position - Vec3::Y * since * 10.0).length() < 1e-4);
        }
        assert!(after(0.0).is_none(), "one from the first tick has ended");
    }
}
