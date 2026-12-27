// Budgets by blend: who leaves, who is turned away, and that neither allocates.
// See: context/lib/entity_model.md §8.

use super::budget::SettledOrder;
use super::tests::{coast, effect, throw_of, warnings};
use super::*;
use crate::alloc_probe::AllocSnapshot;
use crate::trigger_pools::SplitMix64;
use postretro_foundation::{DrawRange, ParticleCollide, ParticleEffect, SurfaceId};
use postretro_physics::collision::particle_queries::ParticleHit;
use postretro_test_log_capture::LogCapture;

/// A world with no pull, and a floor half a metre along any longer stretch.
struct Floor;

impl ParticleWorld for Floor {
    fn accelerations(&mut self, _positions: &[Vec3], accelerations: &mut [(f32, Vec3)]) {
        accelerations.fill((0.0, Vec3::ZERO));
    }

    fn cast(&mut self, from: Vec3, to: Vec3) -> Option<ParticleHit> {
        (from.distance(to) > 0.5).then(|| ParticleHit {
            distance: 0.5,
            normal: (from - to).normalize(),
            texture: None,
            mover: None,
            holds: true,
        })
    }

    fn surface_of(&self, _texture: u16) -> Option<SurfaceId> {
        None
    }
}

/// `count` pieces that settle half a second after they are thrown.
fn gore(count: usize) -> ParticleEffect {
    effect(
        "gore",
        vec![ParticleLayer {
            burst: [count as u32; 2],
            speed: DrawRange::fixed(1.0),
            spread_degrees: 180.0,
            size: Some(DrawRange::fixed(0.04)),
            collide: Some(ParticleCollide::Stick),
            ..ParticleLayer::new(ParticleBlend::Cutout, "gore", DrawRange::fixed(8000.0))
        }],
    )
}

fn of(pool: &ParticlePool, collection: usize) -> usize {
    pool.iter()
        .filter(|view| view.collection == collection)
        .count()
}

#[test]
fn a_new_burst_lands_whole_as_the_longest_settled_pieces_leave() {
    let mut pool = ParticlePool::new();
    let (first, second) = (384, MAX_CUTOUT_PARTICLES - 384);
    pool.throw(&throw_of(&gore(first)), |_| Some(1));
    pool.step_in(1.0, &CollisionBudget::UNLIMITED, &mut Floor);
    pool.throw(&throw_of(&gore(second)), |_| Some(2));
    pool.step_in(1.0, &CollisionBudget::UNLIMITED, &mut Floor);
    assert_eq!(pool.len(), MAX_CUTOUT_PARTICLES);
    assert!(pool.iter().all(|view| view.velocity == Vec3::ZERO));

    pool.throw(&throw_of(&gore(500)), |_| Some(3));
    let sparks = effect(
        "sparks",
        vec![ParticleLayer {
            burst: [300, 300],
            ..ParticleLayer::new(ParticleBlend::Additive, "spark", DrawRange::fixed(900.0))
        }],
    );
    pool.throw(&throw_of(&sparks), |_| Some(4));
    pool.step_in(0.01, &CollisionBudget::UNLIMITED, &mut Floor);
    assert_eq!(of(&pool, 3), 500, "the new burst");
    assert_eq!(of(&pool, 4), 300, "sparks have a budget of their own");
    assert_eq!(of(&pool, 1), 0, "the longest settled leave first");
    assert_eq!(of(&pool, 2), second - (500 - first));
}

#[test]
fn a_cutout_budget_full_in_flight_turns_new_pieces_away_and_loses_none() {
    let capture = LogCapture::start();
    let mut pool = ParticlePool::new();
    pool.throw(&throw_of(&gore(MAX_CUTOUT_PARTICLES)), |_| Some(1));
    for _ in 0..3 {
        pool.throw(&throw_of(&gore(20)), |_| Some(2));
    }
    assert_eq!(of(&pool, 1), MAX_CUTOUT_PARTICLES);
    assert_eq!(of(&pool, 2), 0);
    assert_eq!(warnings(&capture, "cutout particles reached"), 1);
    assert!(pool.admit(ParticleBlend::Additive));
}

#[test]
fn settled_order_names_the_longest_settled_through_any_mix_of_removals() {
    let mut draws = SplitMix64::new(5);
    let mut order = SettledOrder::with_capacity(64);
    // When each particle settled, beside the list under test.
    let mut settled: Vec<Option<u32>> = Vec::new();
    let mut emptied = 0;
    for moment in 0..20_000 {
        let held = order.oldest().is_some();
        let pick = draws.next_u64() as usize;
        match draws.next_u64() % 3 {
            0 if settled.len() < 64 => {
                order.push();
                settled.push(None);
            }
            1 if !settled.is_empty() => {
                let index = pick % settled.len();
                if settled[index].is_none() {
                    order.settle(index);
                    settled[index] = Some(moment);
                }
            }
            2 if !settled.is_empty() => {
                let index = pick % settled.len();
                order.swap_remove(index);
                settled.swap_remove(index);
            }
            _ => {}
        }
        let oldest = settled
            .iter()
            .enumerate()
            .filter_map(|(index, moment)| moment.map(|moment| (moment, index)))
            .min()
            .map(|(_, index)| index);
        assert_eq!(order.oldest(), oldest);
        emptied += usize::from(held && oldest.is_none());
    }
    assert!(emptied > 1, "the list also emptied and filled again");
}

/// Allocations of a whole life of throws and an emitter, `scale` particles at
/// a time, once a first one has warmed the pool. Also what the busiest step
/// cast, and how many pieces landed.
fn allocations(
    scale: u32,
    collide: ParticleCollide,
    budget: &CollisionBudget,
) -> (usize, usize, usize) {
    let mut pool = ParticlePool::new();
    let layer = |blend| ParticleLayer {
        burst: [scale; 2],
        ..ParticleLayer::new(blend, "bit", DrawRange::fixed(600.0))
    };
    let blast = effect(
        "blast",
        vec![
            layer(ParticleBlend::Additive),
            ParticleLayer {
                delay_ms: DrawRange::fixed(30.0),
                rate: scale as f32 * 10.0,
                duration_ms: Some(100.0),
                ..layer(ParticleBlend::Additive)
            },
            ParticleLayer {
                speed: DrawRange::fixed(8.0),
                collide: Some(collide),
                ..layer(ParticleBlend::Cutout)
            },
        ],
    );
    let mut vents = [1, 2].map(|emitter| EffectRun::new(&blast, emitter, |_| Some(1)));
    let life = |pool: &mut ParticlePool, vent: &mut EffectRun| {
        let (mut busiest, mut landed) = (0, 0);
        let source = EffectSource {
            point: Vec3::ZERO,
            normal: Vec3::Y,
            struck: false,
            shot: None,
            axes: glam::Quat::IDENTITY,
            velocity: Vec3::ZERO,
        };
        pool.throw(&throw_of(&blast), |_| Some(0));
        for _ in 0..40 {
            let step = RunStep {
                from: source,
                to: source,
                delta: 0.02,
                rate_scale: 1.0,
            };
            vent.advance(pool, &step);
            pool.step_in(0.02, budget, &mut Floor);
            busiest = busiest.max(pool.casts());
            landed += pool.landings().len();
        }
        (busiest, landed)
    };
    let [warming, measured] = &mut vents;
    life(&mut pool, warming);
    let probe = AllocSnapshot::arm();
    let (busiest, landed) = life(&mut pool, measured);
    let allocations = probe.allocs_since();
    assert!(pool.is_empty());
    (allocations, busiest, landed)
}

#[test]
fn throwing_stepping_landing_and_expiry_allocate_nothing_once_warm() {
    let crowded = CollisionBudget {
        casts: 100,
        viewpoint: Some(Viewpoint {
            position: Vec3::ZERO,
            view_projection: glam::Mat4::IDENTITY,
        }),
    };
    // One bounces on, the other comes to rest where it hits.
    let bounces = [0.5, 0.05].map(ParticleCollide::Bounce);
    for collide in bounces.into_iter().chain([ParticleCollide::Stick]) {
        // The most an emitter's own cap lets all four batches have.
        for scale in [10, MAX_EMITTER_PARTICLES as u32 / 4] {
            let (allocated, _, landed) = allocations(scale, collide, &CollisionBudget::UNLIMITED);
            assert_eq!(allocated, 0, "{collide:?}, {scale} at a time");
            assert_eq!(landed > 0, collide != bounces[0]);
        }
        let (allocated, busiest, _) = allocations(1_000, collide, &crowded);
        assert_eq!((allocated, busiest), (0, 100), "a ranked step");
    }

    let control = AllocSnapshot::arm();
    drop(std::hint::black_box(Vec::<Vec3>::with_capacity(8)));
    assert_eq!(control.allocs_since(), 1, "the probe counts here");
}

#[test]
fn eviction_allocates_nothing() {
    let mut pool = ParticlePool::new();
    let (full, burst) = (gore(MAX_CUTOUT_PARTICLES), gore(1_000));
    pool.throw(&throw_of(&full), |_| Some(1));
    pool.step_in(1.0, &CollisionBudget::UNLIMITED, &mut Floor);
    let probe = AllocSnapshot::arm();
    pool.throw(&throw_of(&burst), |_| Some(2));
    assert_eq!(probe.allocs_since(), 0);
    assert_eq!(of(&pool, 2), 1_000);
    coast(&mut pool, 8.0);
    assert!(pool.is_empty());
}
