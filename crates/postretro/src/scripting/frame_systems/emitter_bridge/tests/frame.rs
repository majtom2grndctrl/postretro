// Emitters within the whole particle frame: throw, step, collect, and what that
// allocates.

use super::*;
use crate::alloc_probe::AllocSnapshot;
use postretro_collision::EnvironmentView;
use postretro_render_cpu::smoke::{SPRITE_INSTANCE_SIZE, SpriteInstance};
use postretro_visibility::VisibleCells;

impl Harness {
    fn step_and_collect(&mut self, delta: f32, environment: EnvironmentView<'_>) {
        postretro_sim::scripting_systems::particle_sim::tick_batched(
            &mut self.pool,
            delta,
            |positions, accelerations| {
                postretro_collision::resolve_particle_accelerations(
                    environment,
                    positions,
                    accelerations,
                )
            },
        );
        self.collector.collect_at_tick(
            &self.registry,
            &self.pool,
            None,
            &VisibleCells::DrawAll,
            0.0,
            None,
        );
    }

    fn drawn(&self) -> usize {
        let bytes = self.collector.iter_collections().map(|(_, bytes)| bytes);
        bytes.map(<[u8]>::len).sum::<usize>() / SPRITE_INSTANCE_SIZE
    }
}

#[test]
fn what_an_emitter_throws_steps_once_before_it_is_drawn() {
    let mut harness = Harness::new(vec![ParticleLayer {
        speed: DrawRange::fixed(2.0),
        ..burst(5)
    }]);
    harness.spawn();
    harness.emit(0.05);
    assert!(
        harness
            .pool
            .iter()
            .all(|particle| particle.age.abs() < 1e-6)
    );
    harness.step_and_collect(0.05, EnvironmentView::level_only(0.0));
    assert!(
        harness
            .pool
            .iter()
            .all(|particle| (particle.age - 0.05).abs() < 1e-6)
    );
    assert_eq!(harness.drawn(), 5);
    for (_, bytes) in harness.collector.iter_collections() {
        for instance in bytes.as_chunks::<SPRITE_INSTANCE_SIZE>().0 {
            let position = SpriteInstance::unpack(instance).position;
            assert_close(position, Vec3::new(0.0, 0.1, 0.0));
        }
    }
}

/// Particles a second, so a frame of [`CYCLE_FRAME`] throws one for each unit
/// of an emitter's rate scale.
const CYCLE_RATE: f32 = 100.0;
const CYCLE_FRAME: f32 = 0.01;

/// One frame that throws and draws about `live` particles and one that ends
/// them all, by the real producer, step and collector. The emitters stay the
/// same few at every `live`, so work for each of them may allocate.
fn allocation_cycle(
    harness: &mut Harness,
    ids: &[EntityId; 3],
    live: usize,
    environment: EnvironmentView<'_>,
) -> usize {
    let probe = AllocSnapshot::arm();
    for (scale, delta) in [((live / 3) as f32, CYCLE_FRAME), (0.0, 5.0 * CYCLE_FRAME)] {
        for &id in ids {
            harness.scale(id, scale);
        }
        harness.emit(delta);
        harness.step_and_collect(delta, environment);
        std::hint::black_box(harness.drawn());
        if scale > 0.0 {
            assert!(harness.pool.len().abs_diff(live) <= 6);
            assert_eq!(harness.drawn(), harness.pool.len());
        } else {
            assert!(harness.pool.is_empty());
            assert_eq!(harness.drawn(), 0);
        }
    }
    probe.allocs_since()
}

#[test]
fn full_particle_frame_allocations_are_independent_of_live_count() {
    let control = AllocSnapshot::arm();
    std::hint::black_box(Vec::<u8>::with_capacity(32));
    assert!(
        control.allocs_since() > 0,
        "the binary allocation probe must be active"
    );
    let mut harness = Harness::new(vec![ParticleLayer {
        rate: CYCLE_RATE,
        ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(20.0))
    }]);
    let volumes = postretro_collision::EnvironmentVolumes::build(vec![
        allocation_test_volume(
            postretro_collision::ContentsMask::GRAVITY | postretro_collision::ContentsMask::PUSH,
            None,
        ),
        allocation_test_volume(postretro_collision::ContentsMask::FLUID, Some(1)),
        allocation_test_volume(
            postretro_collision::ContentsMask::GRAVITY
                | postretro_collision::ContentsMask::PUSH
                | postretro_collision::ContentsMask::FLUID,
            Some(1),
        ),
    ]);
    let timer = postretro_collision::EnvironmentQueryTimer::new();
    let untimed = EnvironmentView::new(0.0, &volumes, &[]);
    let timed = untimed.timed(&timer);
    let ids = std::array::from_fn(|_| harness.spawn());
    for environment in [untimed, timed] {
        allocation_cycle(&mut harness, &ids, 9_000, environment);
        allocation_cycle(&mut harness, &ids, 9_000, environment);
        let small = allocation_cycle(&mut harness, &ids, 90, environment);
        let large = allocation_cycle(&mut harness, &ids, 9_000, environment);
        assert_eq!(
            small,
            large,
            "allocations may follow emitters, never particles; timed={}",
            environment.timer.is_some(),
        );
    }
}

fn allocation_test_volume(
    contents: postretro_collision::ContentsMask,
    fluid: Option<u16>,
) -> postretro_collision::EnvironmentVolume {
    use glam::Vec3;
    use postretro_collision::{ConvexLeaf, LeafPlane};

    let min = Vec3::splat(-100.0);
    let max = Vec3::splat(100.0);
    let plane = |normal: Vec3, distance: f32| LeafPlane { normal, distance };
    let leaf = ConvexLeaf {
        planes: vec![
            plane(Vec3::X, max.x),
            plane(Vec3::NEG_X, -min.x),
            plane(Vec3::Y, max.y),
            plane(Vec3::NEG_Y, -min.y),
            plane(Vec3::Z, max.z),
            plane(Vec3::NEG_Z, -min.z),
        ],
        aabb_min: min,
        aabb_max: max,
    };
    let has_gravity = contents.contains(postretro_collision::ContentsMask::GRAVITY);
    let has_push = contents.contains(postretro_collision::ContentsMask::PUSH);
    postretro_collision::EnvironmentVolume {
        source_entity: 0,
        priority: 0,
        gravity: has_gravity.then_some(0.0),
        push: has_push.then_some(Vec3::ZERO),
        force: 1.0,
        fluid,
        brushes: vec![leaf],
    }
}
