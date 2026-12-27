// Where colliding pieces land: bounces, doors, spawn areas and the record.
// See: context/lib/entity_model.md §8.

use glam::Quat;

use super::flight::{Flight, MAX_CASTS};
use super::flight_tests::{TestWorld, layer, only, room, throw};
use super::tests::{close, close_vec, effect, throw_of};
use super::*;
use postretro_collision::EnvironmentVolumes;
use postretro_foundation::{DrawRange, ParticleCollide, SpawnArea, SurfaceRegistry};
use postretro_physics::collision::CollisionWorld;
use postretro_physics::collision::test_movers::{DoorPoses, door_slab};
use postretro_physics::collision::test_surfaces::{SurfacedLevel, TextureSurface, glass};

const KINDS: [ParticleCollide; 3] = [
    ParticleCollide::Die,
    ParticleCollide::Stick,
    ParticleCollide::Bounce(0.5),
];

fn step(pool: &mut ParticlePool, delta: f32, world: &mut TestWorld<'_>) {
    pool.step_in(delta, &CollisionBudget::UNLIMITED, world);
}

fn still_air() -> EnvironmentVolumes {
    EnvironmentVolumes::build(Vec::new())
}

fn inside_the_room(position: Vec3) -> bool {
    position.abs().max_element() < 1.5 && position.y > -1.0
}

#[test]
fn nothing_that_collides_draws_beyond_a_wall_at_any_frame_rate_or_once_out_of_casts() {
    let volumes = still_air();
    let room = room();
    let shower = |collide| ParticleLayer {
        burst: [200, 200],
        spread_degrees: 180.0,
        speed: DrawRange::new(2.0, 9.0),
        lifetime_ms: DrawRange::fixed(4000.0),
        ..layer(collide)
    };
    let bouncing_for_ever = ParticleCollide::Bounce(1.0);
    for collide in KINDS.into_iter().chain([bouncing_for_ever]) {
        for (delta, frames) in [(1.0 / 20.0, 78), (1.0 / 240.0, 936), (0.5, 7)] {
            let mut pool = ParticlePool::new();
            throw(&mut pool, &shower(Some(collide)), Vec3::Y, 11);
            let mut world = TestWorld::new(&volumes, Some(&room));
            for _ in 0..frames {
                step(&mut pool, delta, &mut world);
                for piece in pool.iter() {
                    assert!(
                        inside_the_room(piece.position),
                        "{collide:?} left the room at {}, {delta} s a frame",
                        piece.position
                    );
                }
            }
            assert!(world.casts <= 200 * usize::from(MAX_CASTS));
            if collide == ParticleCollide::Die {
                assert!(pool.is_empty());
            } else {
                assert_eq!(pool.len(), 200);
                assert!(pool.iter().all(|piece| piece.velocity == Vec3::ZERO));
            }
        }
    }

    let mut pool = ParticlePool::new();
    throw(&mut pool, &shower(None), Vec3::Y, 11);
    step(&mut pool, 0.5, &mut TestWorld::new(&volumes, Some(&room)));
    assert!(pool.iter().any(|piece| !inside_the_room(piece.position)));
}

/// A pellet let go a metre above the floor.
fn pellet(keep: f32) -> ParticlePool {
    let mut pool = ParticlePool::new();
    let pellet = ParticleLayer {
        speed: DrawRange::ZERO,
        drag: DrawRange::ZERO,
        lifetime_ms: DrawRange::fixed(4000.0),
        ..layer(Some(ParticleCollide::Bounce(keep)))
    };
    throw(&mut pool, &pellet, Vec3::Y, 1);
    pool
}

#[test]
fn a_pellet_bounces_back_with_the_share_it_keeps_and_settles_on_the_floor() {
    let volumes = still_air();
    let room = room();
    // Half its size off a floor a metre down.
    const REST: f32 = -0.95;
    let mut pool = pellet(0.5);
    let mut world = TestWorld::new(&volumes, Some(&room));
    let mut landings = Vec::new();
    let mut heights = Vec::new();
    for _ in 0..220 {
        step(&mut pool, 1.0 / 60.0, &mut world);
        landings.extend_from_slice(pool.landings());
        heights.push(only(&pool).position.y);
    }
    // Half the speed lifts it to a quarter of the height it fell from.
    let struck = heights.iter().position(|&y| y < REST + 0.1).unwrap();
    let apex = heights[struck + 5..].iter().copied().fold(-1.0, f32::max);
    assert!((apex - REST * 0.75).abs() < 0.05, "it rose to {apex}");
    assert!(heights.iter().all(|&y| y > REST - 1.0e-3), "it never sinks");
    // At rest, and it never stirs again.
    assert!(heights[100..].iter().all(|&y| (y - REST).abs() < 1.0e-3));
    assert_eq!(only(&pool).velocity, Vec3::ZERO);
    assert_eq!(landings.len(), 1, "only its rest is a landing");
    close_vec(landings[0].normal, Vec3::Y);
    close(landings[0].point.y, -1.0);

    // The same bounces, frame by frame or inside one that stalls.
    let at_1_1 = |delta: f32, frames: usize| {
        let mut pool = pellet(0.5);
        for _ in 0..frames {
            step(&mut pool, delta, &mut TestWorld::new(&volumes, Some(&room)));
        }
        only(&pool).position
    };
    let fine = at_1_1(1.1 / 264.0, 264);
    for (delta, frames) in [(0.05, 22), (0.55, 2), (1.1, 1)] {
        let apart = fine.distance(at_1_1(delta, frames));
        assert!(apart < 1.0e-3, "{apart} m apart at {delta} s a frame");
    }
}

#[test]
fn a_piece_too_slow_to_leave_a_wall_falls_on() {
    let volumes = still_air();
    let wall = SurfacedLevel::default()
        .with_pane(Vec3::X, 0.5, 0.1, glass())
        .build();
    let mut pool = ParticlePool::new();
    let slow = ParticleLayer {
        speed: DrawRange::fixed(3.0),
        ..layer(Some(ParticleCollide::Bounce(0.1)))
    };
    throw(&mut pool, &slow, Vec3::X, 1);
    let mut world = TestWorld::new(&volumes, Some(&wall));
    step(&mut pool, 0.3, &mut world);
    let struck = only(&pool);
    step(&mut pool, 0.3, &mut world);
    let falling = only(&pool);
    assert!(struck.position.x < 0.5 && falling.position.x < 0.5);
    assert!(falling.position.y < struck.position.y - 0.4);
    assert_eq!(pool.flights, [Flight::Flying]);
}

#[test]
fn a_piece_ends_on_a_door_that_is_closed_when_it_gets_there() {
    let volumes = still_air();
    let nothing = CollisionWorld::new();
    // Across the piece's way at x = 1, from the floor up to 2 m.
    let doors = [door_slab(7, 0.05, 3.0, 1.0)];
    let closed = Vec3::new(1.0, -1.5, 0.0);
    let open = closed + Vec3::Z * 5.0;
    let place = |position| DoorPoses::default().place(7, position, Quat::IDENTITY);
    for collide in KINDS {
        // The first 50 ms trace a stretch that ends short of the door.
        for (first, then, ends) in [
            (closed, closed, true),
            (open, closed, true),
            (open, open, false),
        ] {
            let mut pool = ParticlePool::new();
            throw(&mut pool, &layer(Some(collide)), Vec3::X, 1);
            let mut landings = Vec::new();
            for (poses, delta) in [(place(first), 0.05), (place(then), 0.3)] {
                let mut world = TestWorld::new(&volumes, Some(&nothing)).with_doors(&doors, &poses);
                step(&mut pool, delta, &mut world);
                landings.extend_from_slice(pool.landings());
            }
            if ends {
                assert!(pool.is_empty(), "{collide:?} outlived the door");
                assert_eq!(landings.len(), 1);
                assert_eq!(landings[0].mover, Some(7));
                assert_eq!(landings[0].surface, None);
                assert!((landings[0].point.x - 0.95).abs() < 1.0e-3);
            } else {
                assert!(only(&pool).position.x > 1.2, "{collide:?} flew past");
                assert!(landings.is_empty());
            }
        }
    }
}

#[test]
fn a_spawn_area_starts_nothing_behind_the_struck_surface_or_past_a_wall() {
    let volumes = still_air();
    let wall = SurfacedLevel::default()
        .with_pane(Vec3::X, 0.3, 0.1, glass())
        .build();
    let puff = |collide| ParticleLayer {
        burst: [400, 400],
        speed: DrawRange::ZERO,
        gravity_scale: DrawRange::ZERO,
        spawn_area: Some(SpawnArea::Sphere(1.0)),
        ..layer(collide)
    };
    let starts = |collide, normal, struck| {
        let effect = effect("puff", vec![puff(collide)]);
        let throw = EffectThrow {
            normal,
            struck,
            ..throw_of(&effect)
        };
        let mut pool = ParticlePool::new();
        pool.throw(&throw, |_| Some(3));
        let mut world = TestWorld::new(&volumes, Some(&wall));
        step(&mut pool, 0.01, &mut world);
        let starts: Vec<_> = pool.iter().map(|piece| piece.position).collect();
        (starts, world.casts)
    };
    let stick = Some(ParticleCollide::Stick);
    for collide in [None, stick] {
        // Thrown off a surface through the source, facing away from the wall.
        let (struck, _) = starts(collide, Vec3::NEG_X, true);
        assert_eq!(struck.len(), 400);
        assert!(struck.iter().all(|start| start.x <= 0.0));
    }
    // An emitter beside the wall struck nothing and fills both sides of itself.
    let (clipped, casts) = starts(stick, Vec3::NEG_X, false);
    assert!(clipped.iter().all(|start| start.x < 0.3), "past the wall");
    assert!(clipped.iter().any(|start| start.x > 0.1));
    assert_eq!(casts, 2 * 400, "the way to the start costs a cast too");
    let (free, _) = starts(None, Vec3::NEG_X, false);
    // Every colliding one starts two millimetres out, away from this wall.
    let moved = free
        .iter()
        .zip(&clipped)
        .filter(|(free, clipped)| free.distance(**clipped) > 2.5e-3)
        .count();
    let beyond = free.iter().filter(|start| start.x > 0.3025).count();
    assert!(
        beyond > 50 && moved >= beyond && moved < 200,
        "{moved} moved"
    );
}

#[test]
fn a_landing_names_its_point_normal_surface_and_layer() {
    let volumes = still_air();
    // A wall facing +Z, half a metre along -Z.
    let corner = |x: f32, y: f32| Vec3::new(x, y, -0.5);
    let wall = CollisionWorld::from_textured_triangles_for_test(
        vec![
            corner(-4.0, -4.0),
            corner(4.0, -4.0),
            corner(4.0, 4.0),
            corner(-4.0, 4.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
        vec![1, 1],
        vec!["tile_01".to_owned(), "concrete_03".to_owned()],
    );
    let at_the_wall = |collide| ParticleLayer {
        burst: [3, 3],
        gravity_scale: DrawRange::ZERO,
        ..layer(Some(collide))
    };
    // The last lands as a bounce too slow to leave, with no pull to take it off.
    let rolls = ParticleCollide::Bounce(0.05);
    let layers = [ParticleCollide::Die, ParticleCollide::Stick, rolls].map(at_the_wall);
    let effect = effect("debris", layers.to_vec());
    let mut pool = ParticlePool::new();
    let throw = EffectThrow {
        normal: Vec3::NEG_Z,
        ..throw_of(&effect)
    };
    pool.throw(&throw, |_| Some(3));
    let mut world = TestWorld::new(&volumes, Some(&wall));
    let mut landings = Vec::new();
    for _ in 0..10 {
        step(&mut pool, 0.05, &mut world);
        landings.extend_from_slice(pool.landings());
    }
    assert_eq!(landings.len(), 9, "each piece lands once");
    for landing in &landings {
        assert!((landing.point - Vec3::NEG_Z * 0.5).length() < 1.0e-3);
        close_vec(landing.normal, Vec3::Z);
        assert_eq!(landing.mover, None);
        let surfaces = SurfaceRegistry::default();
        let surface = landing.surface.and_then(|id| surfaces.get(id));
        assert_eq!(surface.unwrap().name, "@postretro.concrete");
    }
    for landing in &landings {
        let layer_mates = landings.iter().filter(|other| other.block == landing.block);
        assert_eq!(layer_mates.count(), 3);
    }

    let sky = SurfacedLevel::default()
        .with_pane(Vec3::NEG_Z, 0.5, 0.1, TextureSurface::Sky)
        .build();
    pool.clear();
    pool.throw(&throw, |_| Some(3));
    step(&mut pool, 0.3, &mut TestWorld::new(&volumes, Some(&sky)));
    assert!(pool.is_empty() && pool.landings().is_empty());
}
