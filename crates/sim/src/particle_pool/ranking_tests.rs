// A step short of casts: who keeps collision, and what becomes of the rest.
// See: context/lib/entity_model.md §8.

use glam::{Mat4, Vec4};

use super::flight::Flight;
use super::flight_tests::{TestWorld, layer, room};
use super::tests::{assert_same, by_lifetime, close_vec, effect, throw_of};
use super::*;
use postretro_collision::EnvironmentVolumes;
use postretro_foundation::{DrawRange, ParticleCollide};

/// From the origin along +X, a quarter turn wide and high.
fn looking_along_x() -> Viewpoint {
    Viewpoint {
        position: Vec3::ZERO,
        view_projection: Mat4::from_cols(Vec4::W, Vec4::Y, Vec4::X, Vec4::Z),
    }
}

fn budget(casts: usize, viewpoint: Option<Viewpoint>) -> CollisionBudget {
    CollisionBudget { casts, viewpoint }
}

/// `count` pieces of `blend` that stick, each with a life of its own.
fn pieces(blend: ParticleBlend, count: u32) -> ParticleLayer {
    ParticleLayer {
        blend,
        burst: [count; 2],
        spread_degrees: 180.0,
        speed: DrawRange::fixed(1.0),
        lifetime_ms: DrawRange::new(3000.0, 6000.0),
        ..layer(Some(ParticleCollide::Stick))
    }
}

fn throw_at(pool: &mut ParticlePool, layer: ParticleLayer, point: Vec3, group: usize) {
    let effect = effect("crowd", vec![layer]);
    let throw = EffectThrow {
        point,
        ..throw_of(&effect)
    };
    pool.throw(&throw, |_| Some(group));
}

/// How many of a group still collide.
fn colliding(pool: &ParticlePool, group: usize) -> usize {
    pool.iter()
        .zip(&pool.flights)
        .filter(|(view, flight)| {
            view.collection == group && !matches!(flight, Flight::Free | Flight::New)
        })
        .count()
}

fn step(pool: &mut ParticlePool, delta: f32, budget: CollisionBudget, level: bool) {
    let (volumes, room) = (EnvironmentVolumes::build(Vec::new()), room());
    let mut world = TestWorld::new(&volumes, level.then_some(&room));
    pool.step_in(delta, &budget, &mut world);
    assert_eq!(world.casts, pool.casts(), "every cast is counted");
}

#[test]
fn a_crowded_step_takes_collision_from_the_least_noticeable_for_good() {
    use ParticleBlend::{Additive, Cutout};

    // By the group's number, from the most noticeable to the least.
    let groups = [
        (Cutout, Vec3::X * 3.0),
        (Cutout, Vec3::X * 20.0),
        (Additive, Vec3::X * 2.0),
        (Cutout, Vec3::NEG_X * 2.0),
        (Additive, Vec3::NEG_X * 2.0),
    ];
    let view = Some(looking_along_x());
    let mut pool = ParticlePool::new();
    // The second is due its next stretch as the rest are born: one ranking.
    throw_at(&mut pool, pieces(Cutout, 40), groups[1].1, 1);
    step(&mut pool, 0.14, budget(40, view), false);
    assert_eq!(colliding(&pool, 1), 40, "enough for every one");
    let before = by_lifetime(&pool);
    for (group, (blend, point)) in groups.into_iter().enumerate().rev() {
        if group != 1 {
            throw_at(&mut pool, pieces(blend, 40), point, group);
        }
    }
    step(&mut pool, 0.04, budget(60, view), false);
    assert_eq!(pool.casts(), 60);
    assert_eq!(pool.len(), 200, "losing collision removes nobody");
    let kept: [usize; 5] = std::array::from_fn(|group| colliding(&pool, group));
    assert_eq!(kept, [40, 20, 0, 0, 0]);

    // One that lost it flies on from where it was, at the speed it had. A path
    // still traced bends down by more in that time.
    let mut after = by_lifetime(&pool);
    after.retain(|view| view.collection == 1);
    let straight = before
        .iter()
        .zip(&after)
        .filter(|(before, after)| {
            let flown = before.position + before.velocity * 0.04;
            flown.distance(after.position) < 1.0e-4
        })
        .count();
    assert_eq!(straight, 20);

    // None takes it up again, however many casts there are to spare.
    for _ in 0..20 {
        step(&mut pool, 0.05, CollisionBudget::UNLIMITED, false);
    }
    let still: [usize; 5] = std::array::from_fn(|group| colliding(&pool, group));
    assert_eq!(still, kept);
}

#[test]
fn a_long_frame_counts_each_cast_and_serves_the_ranks_in_turn() {
    // Two hundred pieces, half a second old by the end and due several casts.
    let crowd = |limit: usize| {
        let mut pool = ParticlePool::new();
        throw_at(&mut pool, pieces(ParticleBlend::Cutout, 200), Vec3::ZERO, 0);
        step(&mut pool, 0.5, budget(limit, None), true);
        assert!(pool.casts() <= limit, "{} casts of {limit}", pool.casts());
        assert_eq!(pool.len(), 200);
        pool
    };
    let all = crowd(usize::MAX);
    assert!(all.casts() > 3 * 200, "{} casts", all.casts());
    assert_eq!(colliding(&all, 0), 200);
    let mut fewer = 200;
    for limit in [450, 250, 100, 0] {
        let pool = crowd(limit);
        let kept = colliding(&pool, 0);
        assert!(kept < fewer, "{kept} kept collision with {limit} casts");
        assert!(kept * 5 + 5 > limit, "{limit} casts served only {kept}");
        fewer = kept;
        // Nobody looks and all are alike, so the first born keep it, and those
        // who do are just where they would be with casts for everyone.
        for (index, (flight, view)) in pool.flights.iter().zip(pool.iter()).enumerate() {
            assert_eq!(*flight == Flight::Free, index >= kept);
            if index < kept {
                close_vec(view.position, all.positions[index]);
            }
        }
    }
}

#[test]
fn the_same_pieces_keep_collision_wherever_the_pool_holds_them() {
    let kept = |shuffled: bool| {
        let mut pool = ParticlePool::new();
        if shuffled {
            // Gone by the ranked step, whose places the crowd's last then take.
            let mut brief = pieces(ParticleBlend::Additive, 64);
            brief.lifetime_ms = DrawRange::fixed(5.0);
            throw_at(&mut pool, brief, Vec3::ZERO, 9);
        }
        throw_at(&mut pool, pieces(ParticleBlend::Cutout, 100), Vec3::ZERO, 0);
        step(&mut pool, 0.01, CollisionBudget::UNLIMITED, false);
        assert_eq!(pool.len(), 100);
        step(&mut pool, 0.19, budget(30, None), false);
        let mut kept: Vec<_> = pool
            .iter()
            .zip(&pool.flights)
            .filter(|(_, flight)| **flight == Flight::Flying)
            .map(|(view, _)| view.lifetime.to_bits())
            .collect();
        assert_eq!(kept.len(), 30);
        kept.sort_unstable();
        kept
    };
    assert_eq!(kept(false), kept(true));
}

#[test]
fn a_piece_born_with_no_cast_left_flies_as_if_it_never_collided() {
    let thrown = |collide: Option<ParticleCollide>| {
        let mut pool = ParticlePool::new();
        let mut sparks = pieces(ParticleBlend::Additive, 50);
        sparks.collide = collide;
        let effect = effect("sparks", vec![sparks]);
        // On the last tick of a frame that stalled.
        let throw = EffectThrow {
            struck: true,
            age: 1.0 / 60.0 - 0.5,
            ..throw_of(&effect)
        };
        pool.throw(&throw, |_| Some(0));
        step(&mut pool, 0.5, budget(0, None), true);
        by_lifetime(&pool)
    };
    let free = thrown(None);
    assert_eq!(free.len(), 50);
    assert_same(&thrown(Some(ParticleCollide::Die)), &free, "out of casts");
}
