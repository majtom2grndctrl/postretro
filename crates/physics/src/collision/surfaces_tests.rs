// Which triangles each query stops at, and that the pass is made inside the cast.
// See: context/lib/entity_model.md §7, §7c · context/lib/testing_guide.md

use super::OverlapSurface::{Texture, Untextured};
use super::*;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::{
    cast_sphere_exact_combined, contact_is_sky, line_of_sight_combined,
};
use crate::collision::test_surfaces::{SeeThroughRules, SurfacedLevel, fence, glass};
use crate::collision::{
    CollisionCapsule, CollisionWorld, MovingBody, cast_ray, cast_ray_parry, cast_sphere_exact,
    line_of_sight,
};

const RANGE: f32 = 20.0;
/// GJK leaves a ball's contact this close to the exact distance.
const EPS: f32 = 1.0e-3;

fn leaf(texture: u32, first_triangle: u32, triangles: u32) -> LeafSurface {
    LeafSurface {
        texture,
        index_offset: first_triangle * 3,
        index_count: triangles * 3,
    }
}

#[test]
fn each_leaf_textures_its_own_triangle_range() {
    let names = vec![
        String::from("metal/floor_grate"),
        String::from("concrete/wall"),
    ];
    let table = SurfaceTable::from_leaves(5, [leaf(1, 0, 2), leaf(0, 2, 2)], names);
    let textures: Vec<_> = (0..5).map(|triangle| table.surface_of(triangle)).collect();
    assert_eq!(
        textures,
        [Texture(1), Texture(1), Texture(0), Texture(0), Untextured]
    );
}

#[test]
fn a_leaf_past_the_names_or_the_mesh_leaves_its_triangles_untextured() {
    let names = vec![String::from("metal/floor_grate")];
    // Texture 3 has no name; the second leaf runs past the mesh's end.
    let table = SurfaceTable::from_leaves(3, [leaf(3, 0, 1), leaf(0, 2, 4)], names);
    let textures: Vec<_> = (0..4).map(|triangle| table.surface_of(triangle)).collect();
    assert_eq!(textures, [Untextured, Untextured, Texture(0), Untextured]);
}

#[test]
fn each_triangle_takes_the_rules_of_the_texture_it_wears() {
    let names = ["fence", "glass", "wall"].map(String::from).to_vec();
    let table = SurfaceTable::from_leaves(4, [leaf(2, 0, 1), leaf(1, 1, 1), leaf(0, 2, 1)], names)
        .with_texture_surfaces(|texture| {
            [fence(), glass(), TextureSurface::Opaque][texture as usize]
        });
    let bits: Vec<_> = (0..5).map(|triangle| table.bits_of(triangle)).collect();
    // The fourth triangle has no texture; the fifth is past the mesh.
    assert_eq!(bits, [0, PASSES_SIGHT, PASSES_SHOTS | PASSES_SIGHT, 0, 0]);
}

fn with_rules(
    class: fn(SeeThroughRules) -> TextureSurface,
    shots: SurfaceRule,
    sight: SurfaceRule,
) -> TextureSurface {
    class(SeeThroughRules { shots, sight })
}

fn ray_distance(world: &CollisionWorld, rule: StopRule) -> Option<f32> {
    cast_ray_parry(world, Vec3::ZERO, Vec3::X, RANGE, rule).map(|hit| hit.time_of_impact)
}

/// How far a ball's leading surface gets.
fn ball_distance(world: &CollisionWorld, radius: f32, rule: StopRule) -> Option<f32> {
    cast_sphere_exact(world, Vec3::ZERO, radius, Vec3::X, RANGE, rule)
        .map(|hit| hit.time_of_impact + radius)
}

fn assert_stops_at(actual: Option<f32>, expected: f32, what: &str) {
    let Some(actual) = actual else {
        panic!("{what}: nothing hit, expected {expected}");
    };
    assert!(
        (actual - expected).abs() < EPS,
        "{what}: stopped at {actual}, expected {expected}"
    );
}

/// A ray and balls at zero and half a metre all stop at `expected` under `rule`.
fn assert_casts_stop_at(world: &CollisionWorld, rule: StopRule, expected: f32, what: &str) {
    assert_stops_at(ray_distance(world, rule), expected, &format!("{what}, ray"));
    for radius in [0.0, 0.5] {
        assert_stops_at(
            ball_distance(world, radius, rule),
            expected,
            &format!("{what}, ball {radius}"),
        );
    }
}

#[test]
fn each_query_stops_only_at_the_surfaces_its_rule_names() {
    use SurfaceRule::{Pass, Stop};
    const PANE: f32 = 3.0;
    const WALL: f32 = 6.0;
    let cutout = |shots, sight| with_rules(TextureSurface::Cutout, shots, sight);
    let translucent = |shots, sight| with_rules(TextureSurface::Translucent, shots, sight);
    for (surface, shots, sight) in [
        (TextureSurface::Opaque, Stop, Stop),
        (TextureSurface::Sky, Stop, Stop),
        (fence(), Pass, Pass),
        (glass(), Stop, Pass),
        (cutout(Stop, Pass), Stop, Pass),
        (cutout(Pass, Stop), Pass, Stop),
        (translucent(Pass, Pass), Pass, Pass),
        (translucent(Stop, Stop), Stop, Stop),
    ] {
        let world = SurfacedLevel::default()
            .with_pane(Vec3::X, PANE, 0.1, surface)
            .with_pane(Vec3::X, WALL, 0.1, TextureSurface::Opaque)
            .build();
        let first = |rule: SurfaceRule| if rule == Pass { WALL } else { PANE };
        let what = format!("{surface:?}");
        assert_casts_stop_at(&world, StopRule::Shots, first(shots), &what);
        assert_casts_stop_at(&world, StopRule::Sight, first(sight), &what);
        assert_casts_stop_at(&world, StopRule::EveryClass, PANE, &what);

        let between = Vec3::X * 4.5;
        let combined = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
        for (rule, passes) in [
            (StopRule::Shots, shots == Pass),
            (StopRule::Sight, sight == Pass),
            (StopRule::EveryClass, false),
        ] {
            assert_eq!(
                line_of_sight(Vec3::ZERO, between, &world, rule),
                passes,
                "{what} {rule:?}"
            );
            assert_eq!(
                line_of_sight_combined(Vec3::ZERO, between, &combined, rule),
                passes,
                "{what} {rule:?}, combined"
            );
        }

        let ground = cast_ray(&world, Vec3::ZERO, Vec3::X, RANGE).map(|hit| hit.time_of_impact);
        assert_stops_at(ground, PANE, &format!("{what}, placement ray"));
        let body = world
            .walls(MovingBody::Player)
            .cast_capsule(
                Vec3::ZERO,
                &CollisionCapsule::new(0.4, 0.8).parry(),
                Vec3::X,
                RANGE,
            )
            .expect("movement meets the pane");
        assert!(body.time_of_impact < PANE - 0.4, "{what}: movement stops");
    }
}

#[test]
fn a_stopping_face_flush_behind_a_passed_one_still_stops_the_cast() {
    let grate_on_wall = SurfacedLevel::default()
        .with_pane(Vec3::X, 5.0, 0.1, fence())
        .with_pane(Vec3::X, 5.1, 0.1, TextureSurface::Opaque)
        .build();
    assert_casts_stop_at(&grate_on_wall, StopRule::Shots, 5.1, "grate on a wall");

    let fence_before_glass = SurfacedLevel::default()
        .with_pane(Vec3::X, 5.0, 0.05, fence())
        .with_pane(Vec3::X, 5.07, 0.05, glass())
        .build();
    assert_casts_stop_at(
        &fence_before_glass,
        StopRule::Shots,
        5.07,
        "a fence two centimetres before glass",
    );
}

#[test]
fn casts_cross_eight_fence_layers_and_reach_the_wall_behind() {
    let world = fence_layers(8);
    assert_casts_stop_at(&world, StopRule::Shots, 8.0, "shots");
    assert_casts_stop_at(&world, StopRule::Sight, 8.0, "sight");
    assert_casts_stop_at(&world, StopRule::EveryClass, 1.0, "every class");
}

/// `count` fences half a metre apart from x = 1, before a wall at x = 8.
fn fence_layers(count: usize) -> CollisionWorld {
    (0..count)
        .fold(SurfacedLevel::default(), |level, layer| {
            level.with_pane(Vec3::X, 1.0 + 0.5 * layer as f32, 0.1, fence())
        })
        .with_pane(Vec3::X, 8.0, 0.1, TextureSurface::Opaque)
        .build()
}

#[test]
fn a_level_nothing_passes_keeps_the_plain_mesh_query() {
    let opaque = SurfacedLevel::default()
        .with_pane(Vec3::X, 3.0, 0.1, TextureSurface::Opaque)
        .build();
    let glazed = SurfacedLevel::default()
        .with_pane(Vec3::X, 3.0, 0.1, glass())
        .build();
    let filters =
        |world: &CollisionWorld, rule| world.surfaces.stopping_mesh(&world.mesh, rule).is_some();
    let sky = SurfacedLevel::default()
        .with_pane(Vec3::X, 3.0, 0.1, TextureSurface::Sky)
        .build();
    for rule in [StopRule::EveryClass, StopRule::Shots, StopRule::Sight] {
        assert!(!filters(&opaque, rule), "{rule:?}");
        assert!(!filters(&sky, rule), "{rule:?}, sky");
        assert_eq!(filters(&glazed, rule), rule == StopRule::Sight, "{rule:?}");
    }
}

#[test]
fn a_level_reports_when_a_surface_stops_only_one_of_shots_and_sight() {
    use SurfaceRule::{Pass, Stop};
    let cutout = |shots, sight| with_rules(TextureSurface::Cutout, shots, sight);
    let translucent = |shots, sight| with_rules(TextureSurface::Translucent, shots, sight);
    let level = |surfaces: &[TextureSurface]| {
        surfaces
            .iter()
            .enumerate()
            .fold(SurfacedLevel::default(), |level, (index, &surface)| {
                level.with_pane(Vec3::X, 3.0 + index as f32, 0.1, surface)
            })
            .build()
    };
    for (surfaces, differ) in [
        (vec![TextureSurface::Opaque], false),
        (vec![TextureSurface::Opaque, fence()], false),
        (vec![translucent(Pass, Pass), cutout(Stop, Stop)], false),
        (vec![TextureSurface::Opaque, glass()], true),
        (vec![fence(), cutout(Pass, Stop)], true),
        (vec![cutout(Stop, Pass), TextureSurface::Opaque], true),
    ] {
        let world = level(&surfaces);
        assert_eq!(world.shots_and_sight_differ(), differ, "{surfaces:?}");
    }
    assert!(!CollisionWorld::new().shots_and_sight_differ());
}

// The filtered path must agree with the plain one on every triangle it keeps.
#[test]
fn a_filtered_cast_matches_a_level_without_the_passed_surfaces() {
    let solid = |level: SurfacedLevel| {
        level
            .with_box(
                Vec3::new(6.0, -1.0, -3.0),
                Vec3::new(7.0, 0.5, 3.0),
                TextureSurface::Opaque,
            )
            .with_pane(Vec3::X, 9.0, 0.2, glass())
    };
    let bare = solid(SurfacedLevel::default()).build();
    let fenced = solid(SurfacedLevel::default().with_pane(Vec3::X, 4.0, 0.1, fence())).build();
    for step in 0..24 {
        let dir = Vec3::new(1.0, 0.02 * step as f32 - 0.2, 0.01 * step as f32).normalize();
        let ray = |world: &CollisionWorld| {
            cast_ray_parry(world, Vec3::ZERO, dir, RANGE, StopRule::Shots)
                .map(|hit| (hit.time_of_impact, hit.normal))
        };
        assert_same_hit(ray(&fenced), ray(&bare), &format!("ray toward {dir:?}"));
        for radius in [0.0, 0.5] {
            let ball = |world: &CollisionWorld| {
                cast_sphere_exact(world, Vec3::ZERO, radius, dir, RANGE, StopRule::Shots)
                    .map(|hit| (hit.time_of_impact, hit.normal))
            };
            let what = format!("ball {radius} toward {dir:?}");
            assert_same_hit(ball(&fenced), ball(&bare), &what);
        }
    }
}

fn assert_same_hit(through: Option<(f32, Vec3)>, plain: Option<(f32, Vec3)>, what: &str) {
    let same = match (through, plain) {
        (Some((toi, normal)), Some((plain_toi, plain_normal))) => {
            (toi - plain_toi).abs() < EPS && normal.distance(plain_normal) < EPS
        }
        (None, None) => true,
        _ => false,
    };
    assert!(same, "{what}: {through:?} against {plain:?}");
}

#[test]
fn casts_past_see_through_surfaces_do_not_allocate() {
    use postretro_sim::alloc_probe::AllocSnapshot;

    let world = fence_layers(8);
    let combined = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
    let aim = Vec3::X * 7.0;
    let cast = || {
        let hit =
            cast_sphere_exact_combined(&combined, Vec3::ZERO, 0.1, Vec3::X, RANGE, StopRule::Shots);
        let sees = line_of_sight_combined(Vec3::ZERO, aim, &combined, StopRule::Sight);
        usize::from(hit.is_some()) + usize::from(sees)
    };
    // Warm any lazily built parry state before arming.
    assert_eq!(cast(), 2);

    let snapshot = AllocSnapshot::arm();
    let found: usize = (0..32).map(|_| cast()).sum();
    let allocs = snapshot.allocs_since();
    assert_eq!(found, 64);
    assert_eq!(allocs, 0, "filtered casts allocated {allocs} times");
}

/// Where a shot of `radius` from `origin` along `dir` ends, and whether that is
/// sky.
fn ends_on_sky(world: &CollisionWorld, origin: Vec3, radius: f32, dir: Vec3) -> bool {
    let hit = cast_sphere_exact(world, origin, radius, dir, RANGE, StopRule::Shots)
        .expect("the shot ends on something");
    let point = origin + dir * hit.time_of_impact;
    contact_is_sky(world, point, radius, hit.normal)
}

#[test]
fn a_shot_ends_on_sky_only_where_sky_is_what_stopped_it() {
    let level = |near, far| {
        SurfacedLevel::default()
            .with_pane(Vec3::X, 3.0, 0.1, near)
            .with_pane(Vec3::X, 6.0, 0.1, far)
            .build()
    };
    let (sky, wall) = (TextureSurface::Sky, TextureSurface::Opaque);
    // Square on, and aslant.
    let shots = [
        (Vec3::ZERO, Vec3::X),
        (
            Vec3::new(0.0, -0.3, -2.0),
            Vec3::new(1.0, 0.1, 0.5).normalize(),
        ),
    ];
    for radius in [0.0, 0.1, 0.5] {
        for (origin, dir) in shots {
            for (near, far, on_sky) in [
                (sky, wall, true),
                (wall, sky, false),
                (glass(), sky, false),
                (fence(), sky, true),
                (fence(), wall, false),
            ] {
                assert_eq!(
                    ends_on_sky(&level(near, far), origin, radius, dir),
                    on_sky,
                    "{near:?} before {far:?}, radius {radius}, along {dir}"
                );
            }
        }
    }
    assert!(!contact_is_sky(
        &level(wall, wall),
        Vec3::X * 3.0,
        0.0,
        Vec3::NEG_X
    ));
}

#[test]
fn a_shot_into_the_seam_between_sky_and_brick_ends_on_the_brick() {
    let world = SurfacedLevel::default()
        .with_box(
            Vec3::new(3.0, -5.0, -5.0),
            Vec3::new(3.1, 5.0, 0.0),
            TextureSurface::Opaque,
        )
        .with_box(
            Vec3::new(3.0, -5.0, 0.0),
            Vec3::new(3.1, 5.0, 5.0),
            TextureSurface::Sky,
        )
        .build();
    for (z, on_sky) in [(-1.0, false), (0.0, false), (1.0, true)] {
        let origin = Vec3::Z * z;
        assert_eq!(ends_on_sky(&world, origin, 0.0, Vec3::X), on_sky, "z {z}");
        assert_eq!(ends_on_sky(&world, origin, 0.1, Vec3::X), on_sky, "z {z}");
    }
}
