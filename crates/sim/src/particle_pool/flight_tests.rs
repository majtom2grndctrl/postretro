// Colliding particles: the traced path against frame-stepped motion, and walls.
// See: context/lib/entity_model.md §8.

use super::flight::MAX_CASTS;
use super::tests::{close, close_vec, effect, throw_of};
use super::*;
use postretro_collision::{
    ConvexLeaf, EnvironmentView, EnvironmentVolume, EnvironmentVolumes, LeafPlane,
    resolve_particle_accelerations,
};
use postretro_foundation::{DrawRange, ParticleCollide, SurfaceId, SurfaceRegistry};
use postretro_physics::collision::moving::{CombinedCollisionWorld, MoverCollider};
use postretro_physics::collision::particle_queries::{ParticleHit, cast_particle};
use postretro_physics::collision::test_movers::DoorPoses;
use postretro_physics::collision::test_surfaces::{SurfacedLevel, TextureSurface, glass};
use postretro_physics::collision::{CollisionWorld, MovingBody};

/// How far a drawn point may sit from the path it stands for: one chord's bend
/// and the steps' own error.
const PATH_TOLERANCE: f32 = 0.05;

pub(super) struct TestWorld<'a> {
    environment: EnvironmentView<'a>,
    collision: Option<CombinedCollisionWorld<'a>>,
    pub(super) casts: usize,
    /// Points whose gravity and push were asked for.
    pulls: usize,
}

impl<'a> TestWorld<'a> {
    pub(super) fn new(
        volumes: &'a EnvironmentVolumes,
        collision: Option<&'a CollisionWorld>,
    ) -> Self {
        Self {
            environment: EnvironmentView::new(-9.81, volumes, &[]),
            collision: collision
                .map(|level| CombinedCollisionWorld::static_only(level, MovingBody::Nobody)),
            casts: 0,
            pulls: 0,
        }
    }

    /// Beside the level, `doors` where `poses` has them now.
    pub(super) fn with_doors(self, doors: &'a [MoverCollider], poses: &'a DoorPoses) -> Self {
        Self {
            collision: self.collision.map(|level| {
                CombinedCollisionWorld::new(level.static_world, doors, poses, MovingBody::Nobody)
            }),
            ..self
        }
    }
}

impl ParticleWorld for TestWorld<'_> {
    fn accelerations(&mut self, positions: &[Vec3], accelerations: &mut [(f32, Vec3)]) {
        self.pulls += positions.len();
        resolve_particle_accelerations(self.environment, positions, accelerations);
    }

    fn cast(&mut self, from: Vec3, to: Vec3) -> Option<ParticleHit> {
        self.casts += 1;
        cast_particle(self.collision.as_ref()?, from, to)
    }

    fn surface_of(&self, texture: u16) -> Option<SurfaceId> {
        let level = self.collision.as_ref()?.static_world;
        SurfaceRegistry::default().claim(level.texture_name(texture)?)
    }
}

/// A box of low gravity and a side push, from x = 1 to x = 2.5.
fn updraught() -> EnvironmentVolumes {
    let min = Vec3::new(1.0, -20.0, -20.0);
    let max = Vec3::new(2.5, 20.0, 20.0);
    let planes = [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .flat_map(|axis| {
            [
                LeafPlane {
                    normal: axis,
                    distance: max.dot(axis),
                },
                LeafPlane {
                    normal: -axis,
                    distance: -min.dot(axis),
                },
            ]
        })
        .collect();
    EnvironmentVolumes::build(vec![EnvironmentVolume {
        source_entity: 0,
        priority: 0,
        gravity: Some(-2.0),
        push: Some(Vec3::Z * 3.0),
        force: 1.0,
        fluid: Some(0),
        brushes: vec![ConvexLeaf {
            planes,
            aabb_min: min,
            aabb_max: max,
        }],
    }])
}

pub(super) fn layer(collide: Option<ParticleCollide>) -> ParticleLayer {
    ParticleLayer {
        burst: [1, 1],
        speed: DrawRange::fixed(5.0),
        gravity_scale: DrawRange::fixed(1.0),
        drag: DrawRange::fixed(0.4),
        size: Some(DrawRange::fixed(0.1)),
        collide,
        ..ParticleLayer::new(ParticleBlend::Cutout, "chip", DrawRange::fixed(1500.0))
    }
}

pub(super) fn throw(pool: &mut ParticlePool, layer: &ParticleLayer, normal: Vec3, tick: u64) {
    let effect = effect("debris", vec![layer.clone()]);
    let throw = EffectThrow {
        normal,
        tick,
        ..throw_of(&effect)
    };
    pool.throw(&throw, |_| Some(3));
}

pub(super) fn only(pool: &ParticlePool) -> ParticleView {
    assert_eq!(pool.len(), 1);
    pool.iter().next().unwrap()
}

#[test]
fn the_traced_path_follows_finely_stepped_motion_through_drag_and_volumes() {
    let volumes = updraught();
    let up_and_across = Vec3::new(1.0, 1.0, 0.0).normalize();

    // The same throw with no collision, stepped far finer than any frame.
    const FINE: usize = 128;
    for frames_per_second in [20.0_f32, 60.0, 240.0] {
        let delta = 1.0 / frames_per_second;
        let mut traced = ParticlePool::new();
        throw(
            &mut traced,
            &layer(Some(ParticleCollide::Stick)),
            up_and_across,
            1,
        );
        let mut fine = ParticlePool::new();
        throw(&mut fine, &layer(None), up_and_across, 1);
        let mut world = TestWorld::new(&volumes, None);
        let frames = (1.4 * frames_per_second) as usize;
        for frame in 0..frames {
            traced.step_in(delta, &CollisionBudget::UNLIMITED, &mut world);
            for _ in 0..FINE {
                fine.step_in(
                    delta / FINE as f32,
                    &CollisionBudget::UNLIMITED,
                    &mut TestWorld::new(&volumes, None),
                );
            }
            let (traced, fine) = (only(&traced), only(&fine));
            let apart = traced.position.distance(fine.position);
            assert!(
                apart < PATH_TOLERANCE,
                "{frames_per_second} fps, frame {frame}: {apart} m apart"
            );
        }
        // The run crossed the volume, and its push turned the path.
        assert!(only(&traced).position.x > 2.5);
        assert!(only(&traced).position.z > 0.1);
        assert!(world.casts <= usize::from(MAX_CASTS));
    }
}

#[test]
fn the_same_throw_flies_the_same_path_at_every_frame_rate() {
    let volumes = updraught();
    let run = |delta: f32, frames: usize| {
        let mut pool = ParticlePool::new();
        throw(&mut pool, &layer(Some(ParticleCollide::Stick)), Vec3::X, 7);
        let mut world = TestWorld::new(&volumes, None);
        for _ in 0..frames {
            pool.step_in(delta, &CollisionBudget::UNLIMITED, &mut world);
        }
        only(&pool).position
    };
    let slow = run(0.05, 20);
    close_vec(run(0.005, 200), slow);
    close_vec(run(1.0, 1), slow);
}

/// A closed room of glass around the origin: 1 m to the floor, 1.5 m to the
/// walls and ceiling.
pub(super) fn room() -> CollisionWorld {
    [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::Z, Vec3::NEG_Z]
        .into_iter()
        .fold(
            SurfacedLevel::default().with_pane(Vec3::NEG_Y, 1.0, 0.1, glass()),
            |level, direction| level.with_pane(direction, 1.5, 0.1, glass()),
        )
        .build()
}

#[test]
fn a_piece_that_sticks_never_draws_beyond_a_wall_and_rests_at_its_landing() {
    let volumes = updraught();
    let room = room();
    let mut chips = layer(Some(ParticleCollide::Stick));
    chips.burst = [200, 200];
    chips.spread_degrees = 80.0;
    chips.speed = DrawRange::new(2.0, 8.0);
    for (delta, frames) in [(1.0 / 20.0, 28), (1.0 / 240.0, 336), (0.5, 2)] {
        let mut pool = ParticlePool::new();
        throw(&mut pool, &chips, Vec3::Y, 11);
        assert_eq!(pool.len(), 200);
        let mut world = TestWorld::new(&volumes, Some(&room));
        for _ in 0..frames {
            pool.step_in(delta, &CollisionBudget::UNLIMITED, &mut world);
            for chip in pool.iter() {
                let position = chip.position;
                assert!(
                    position.x.abs() < 1.5
                        && position.z.abs() < 1.5
                        && (-1.0..1.5).contains(&position.y),
                    "{position} is outside the room, at {delta} s a frame"
                );
            }
        }
        // Landed pieces stay put for the rest of their lives.
        let resting = |pool: &ParticlePool| {
            pool.iter()
                .filter(|chip| chip.velocity == Vec3::ZERO)
                .map(|chip| chip.position)
                .collect::<Vec<_>>()
        };
        let landed = resting(&pool);
        assert!(landed.len() > 100, "{} landed", landed.len());
        pool.step_in(0.01, &CollisionBudget::UNLIMITED, &mut world);
        let still = resting(&pool);
        assert!(landed.iter().all(|position| still.contains(position)));
    }
}

#[test]
fn a_settled_piece_keeps_the_turn_it_landed_with() {
    let volumes = EnvironmentVolumes::build(Vec::new());
    let room = room();
    let mut chip = layer(Some(ParticleCollide::Stick));
    chip.rotation_degrees = DrawRange::fixed(90.0);
    chip.spin_degrees_per_second = DrawRange::fixed(360.0);
    let turned = |delta: f32, frames: usize| {
        let mut pool = ParticlePool::new();
        throw(&mut pool, &chip, Vec3::NEG_Y, 1);
        let mut world = TestWorld::new(&volumes, Some(&room));
        for _ in 0..frames {
            pool.step_in(delta, &CollisionBudget::UNLIMITED, &mut world);
        }
        assert_eq!(only(&pool).velocity, Vec3::ZERO);
        only(&pool).rotation
    };
    let landed = turned(0.01, 60);
    // It fell a metre at about 5 m/s, turning once a second.
    assert!((1.3..2.0).contains(&(landed / std::f32::consts::FRAC_PI_2)));
    close(turned(0.01, 120), landed);
    close(turned(0.6, 1), landed);
}

#[test]
fn a_piece_ends_where_it_meets_the_sky() {
    let volumes = EnvironmentVolumes::build(Vec::new());
    let sky = SurfacedLevel::default()
        .with_pane(Vec3::X, 2.0, 0.1, TextureSurface::Sky)
        .build();
    let mut pool = ParticlePool::new();
    throw(&mut pool, &layer(Some(ParticleCollide::Stick)), Vec3::X, 1);
    let mut world = TestWorld::new(&volumes, Some(&sky));
    pool.step_in(0.2, &CollisionBudget::UNLIMITED, &mut world);
    assert_eq!(pool.len(), 1);
    pool.step_in(0.6, &CollisionBudget::UNLIMITED, &mut world);
    assert!(pool.is_empty());
    assert_eq!(pool.parameter_block_count(), 0);
}

#[test]
fn a_piece_makes_no_more_casts_than_its_own_limit() {
    let volumes = EnvironmentVolumes::build(Vec::new());
    let mut long = layer(Some(ParticleCollide::Stick));
    long.lifetime_ms = DrawRange::fixed(8000.0);
    let mut pool = ParticlePool::new();
    throw(&mut pool, &long, Vec3::Y, 1);
    let mut world = TestWorld::new(&volumes, None);
    for _ in 0..790 {
        pool.step_in(0.01, &CollisionBudget::UNLIMITED, &mut world);
    }
    assert_eq!(pool.len(), 1);
    assert_eq!(world.casts, usize::from(MAX_CASTS));
}

#[test]
fn a_life_of_minutes_costs_no_more_than_a_few_hundred_path_steps_a_frame() {
    let volumes = EnvironmentVolumes::build(Vec::new());
    for gravity in [1.0, 0.0] {
        let mut long = layer(Some(ParticleCollide::Bounce(0.4)));
        long.lifetime_ms = DrawRange::fixed(600_000.0);
        long.gravity_scale = DrawRange::fixed(gravity);
        let mut pool = ParticlePool::new();
        throw(&mut pool, &long, Vec3::Y, 1);
        let mut world = TestWorld::new(&volumes, None);
        for frame in 0..600 {
            world.pulls = 0;
            pool.step_in(1.0 / 60.0, &CollisionBudget::UNLIMITED, &mut world);
            assert!(world.pulls < 700, "frame {frame}: {} steps", world.pulls);
        }
        assert_eq!(pool.len(), 1);
    }
}

#[test]
fn a_piece_on_a_slope_too_steep_to_hold_it_tumbles_down_and_wastes_no_cast() {
    let volumes = EnvironmentVolumes::build(Vec::new());
    // Sixty degrees from level, a metre below the throw.
    let (sin, cos) = 60.0_f32.to_radians().sin_cos();
    let (out, down) = (Vec3::new(sin, cos, 0.0), Vec3::new(cos, -sin, 0.0));
    let corners = [(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)];
    let ramp = CollisionWorld::from_textured_triangles_for_test(
        corners
            .map(|(along, across)| down * along + Vec3::Z * across - out)
            .to_vec(),
        vec![[0, 1, 2], [0, 2, 3]],
        vec![0, 0],
        vec!["ramp".to_owned()],
    );
    let mut pool = ParticlePool::new();
    let chip = layer(Some(ParticleCollide::Bounce(0.3)));
    throw(&mut pool, &chip, Vec3::NEG_Y, 1);
    let mut world = TestWorld::new(&volumes, Some(&ramp));
    let mut met = None;
    for frame in 0..66 {
        world.casts = 0;
        pool.step_in(1.0 / 60.0, &CollisionBudget::UNLIMITED, &mut world);
        assert!(world.casts <= 2, "frame {frame}: {} casts", world.casts);
        let chip = only(&pool);
        assert!(chip.position.dot(out) > -1.0, "never behind the slope");
        if chip.position.dot(out) < -0.9 {
            met.get_or_insert(chip.position);
        }
    }
    let gone = (only(&pool).position - met.expect("it reached the slope")).dot(down);
    assert!(gone > 0.5, "{gone} m down the slope since");
}

#[test]
fn a_colliding_emitter_on_a_floor_throws_off_it() {
    let volumes = EnvironmentVolumes::build(Vec::new());
    let floor = SurfacedLevel::default()
        .with_pane(Vec3::NEG_Y, 0.0, 0.1, glass())
        .build();
    for collide in [
        ParticleCollide::Die,
        ParticleCollide::Stick,
        ParticleCollide::Bounce(0.4),
    ] {
        let mut pool = ParticlePool::new();
        throw(&mut pool, &layer(Some(collide)), Vec3::Y, 1);
        let mut world = TestWorld::new(&volumes, Some(&floor));
        for _ in 0..12 {
            pool.step_in(1.0 / 60.0, &CollisionBudget::UNLIMITED, &mut world);
        }
        let height = only(&pool).position.y;
        assert!((0.5..1.0).contains(&height), "{collide:?}: {height}");
    }
}

#[test]
fn a_throw_draws_its_layer_and_repeats_from_its_tick() {
    let mut chips = layer(None);
    chips.burst = [4, 7];
    chips.lifetime_ms = DrawRange::new(500.0, 900.0);
    chips.speed = DrawRange::new(3.0, 7.0);
    chips.spread_degrees = 35.0;
    chips.size = Some(DrawRange::new(0.05, 0.2));
    let thrown = |tick: u64| {
        let mut pool = ParticlePool::new();
        throw(&mut pool, &chips, Vec3::Z, tick);
        pool.iter()
            .map(|chip| {
                assert_eq!(chip.blend, ParticleBlend::Cutout);
                assert_eq!(chip.collection, 3);
                (chip.velocity, chip.lifetime, chip.across(1.0))
            })
            .collect::<Vec<_>>()
    };
    let mut counts = [false; 8];
    for tick in 0..64 {
        let burst = thrown(tick);
        counts[burst.len()] = true;
        for (velocity, lifetime, size) in &burst {
            assert!((3.0 - 1e-3..=7.0 + 1e-3).contains(&velocity.length()));
            assert!(velocity.angle_between(Vec3::Z).to_degrees() <= 35.1);
            assert!((0.5..=0.9).contains(lifetime));
            assert!((0.05..=0.2).contains(size));
        }
        assert_eq!(burst, thrown(tick));
        assert_ne!(burst, thrown(tick + 1));
    }
    assert_eq!(counts, [false, false, false, false, true, true, true, true]);
}
