// Sky faces and the sun: the crossing rule, its parity with brute force, and what flags a face.
// See: context/lib/build_pipeline.md §Ray traversal

use std::cell::Cell;

use glam::{DVec3, Vec3};

use super::super::test_fixtures::{Scene, XorShift, point_light, triangles_geometry};
use super::super::{
    LightRay, Occluder, TraceRay, light_ray_clear, light_ray_clear_brute_force,
    primitive_triangles, segment_clear, segment_clear_brute_force, segment_clear_remembering,
};
use super::*;

const STACK_EDGE: f32 = 8.0;

/// A level square of two triangles, `STACK_EDGE` to a side, at height `y`.
fn sheet(y: f32) -> [[Vec3; 3]; 2] {
    let v = |x: f32, z: f32| Vec3::new(x, y, z);
    let e = STACK_EDGE;
    [
        [v(0.0, 0.0), v(0.0, e), v(e, e)],
        [v(0.0, 0.0), v(e, e), v(e, 0.0)],
    ]
}

/// A level sheet's height, and whether it shows a sky.
type Sheet = (f32, bool);

/// The given sheets, one over another.
fn stack(sheets: &[Sheet]) -> Scene {
    let triangles: Vec<_> = sheets.iter().flat_map(|&(y, _)| sheet(y)).collect();
    let mut scene = Scene::new(&triangles);
    let shows = sheets.iter().flat_map(|&(_, sky)| [sky; 2]).collect();
    set_sky_faces(&mut scene.geometry, shows);
    scene
}

const BELOW: Vec3 = Vec3::new(2.0, 0.0, 3.0);
const ABOVE: Vec3 = Vec3::new(4.0, 20.0, 5.0);

fn clear(scene: &Scene, from: Vec3, to: Vec3, at_sky: AtSky) -> bool {
    segment_clear(
        &scene.bvh,
        &scene.primitives,
        &scene.geometry,
        from,
        to,
        at_sky,
    )
}

/// The reverse trace, light to receiver, bounded at the receiver itself.
fn reverse(receiver: Vec3, light: Vec3) -> LightRay {
    let length = (receiver - light).length();
    let dir = (receiver - light) / length;
    LightRay {
        ray: TraceRay::new(light + dir * super::super::RAY_EPSILON, dir),
        receiver: length - super::super::RAY_EPSILON,
        max_distance: length - 2.0 * super::super::RAY_EPSILON,
    }
}

fn reverse_clear(scene: &Scene, receiver: Vec3, light: Vec3, at_sky: AtSky) -> bool {
    light_ray_clear(
        &scene.bvh,
        &scene.primitives,
        &scene.geometry,
        &reverse(receiver, light),
        at_sky,
    )
}

// Each row runs both ways the bakes trace: from the receiver, and from the
// light, as the chunk light lists do.
#[test]
fn a_suns_segment_ends_lit_at_the_sky_nearest_its_receiver() {
    const SKY: bool = true;
    const WALL: bool = false;
    let rows: [(&str, &[Sheet], bool); 8] = [
        ("a bare sky face", &[(10.0, SKY)], true),
        ("a wall", &[(10.0, WALL)], false),
        ("a wall beyond the sky", &[(10.0, SKY), (12.0, WALL)], true),
        ("a wall before the sky", &[(8.0, WALL), (10.0, SKY)], false),
        (
            "a room with a sky of its own beyond",
            &[(10.0, SKY), (12.0, WALL), (14.0, SKY)],
            true,
        ),
        (
            "a wall before the nearer of two skies",
            &[(8.0, WALL), (10.0, SKY), (14.0, SKY)],
            false,
        ),
        ("a sky past a sky", &[(10.0, SKY), (14.0, SKY)], true),
        ("nothing", &[(30.0, WALL)], true),
    ];
    for (name, sheets, lit) in rows {
        let scene = stack(sheets);
        assert_eq!(clear(&scene, BELOW, ABOVE, AtSky::Lit), lit, "{name}");
        assert_eq!(
            reverse_clear(&scene, BELOW, ABOVE, AtSky::Lit),
            lit,
            "{name}, traced from the light"
        );
        let open = name == "nothing";
        assert_eq!(clear(&scene, BELOW, ABOVE, AtSky::Blocked), open, "{name}");
        assert_eq!(
            reverse_clear(&scene, BELOW, ABOVE, AtSky::Blocked),
            open,
            "{name}, traced from the light"
        );
    }
}

/// The answer for one receiver and light, which both trace directions and
/// their brute-force references must share.
fn agreed(scene: &Scene, receiver: Vec3, light: Vec3, at_sky: AtSky) -> bool {
    let answers = [
        clear(scene, receiver, light, at_sky),
        segment_clear_brute_force(&scene.geometry, receiver, light, at_sky),
        reverse_clear(scene, receiver, light, at_sky),
        light_ray_clear_brute_force(&scene.geometry, &reverse(receiver, light), at_sky),
    ];
    assert_eq!(
        answers, [answers[0]; 4],
        "{receiver} -> {light}, {at_sky:?}"
    );
    answers[0]
}

/// A trace starts 1 mm along its segment, so a receiver closer than that to a
/// sky starts beyond it, in whatever stands there.
#[test]
fn a_receiver_within_the_lift_of_a_sky_is_lit() {
    let scene = stack(&[(4.0, true), (4.3, false)]);
    let at = |y: f32| Vec3::new(2.0, y, 3.0);
    for gap in [1.0e-4, 5.0e-4, 9.0e-4, 1.1e-3, 1.0e-2] {
        assert!(agreed(&scene, at(4.0 - gap), ABOVE, AtSky::Lit), "{gap}");
        assert!(!agreed(&scene, at(4.0 - gap), ABOVE, AtSky::Blocked));
        // Just over the sky, it stands behind the receiver and ends nothing.
        assert!(!agreed(&scene, at(4.0 + gap), ABOVE, AtSky::Lit), "{gap}");
    }
}

/// The planar quad `corners`, in order around it.
fn quad([a, b, c, d]: [Vec3; 4]) -> [[Vec3; 3]; 2] {
    [[a, b, c], [a, c, d]]
}

/// `quads` with a lid over them at y 6, `true` for one that shows a sky.
fn under_a_lid(quads: &[([Vec3; 4], bool)]) -> Scene {
    let lid = [(-20.0, -20.0), (-20.0, 40.0), (40.0, 40.0), (40.0, -20.0)]
        .map(|(x, z)| Vec3::new(x, 6.0, z));
    let triangles: Vec<_> = quads
        .iter()
        .map(|&(corners, _)| corners)
        .chain([lid])
        .flat_map(quad)
        .collect();
    let mut scene = Scene::new(&triangles);
    let shows = quads.iter().map(|&(_, sky)| sky).chain([false]);
    set_sky_faces(
        &mut scene.geometry,
        shows.flat_map(|sky| [sky; 2]).collect(),
    );
    scene
}

/// A level quad at y 4 from x `x0` to `x1`, z 0 to 8.
fn level([x0, x1]: [f32; 2]) -> [Vec3; 4] {
    [(x0, 0.0), (x0, 8.0), (x1, 8.0), (x1, 0.0)].map(|(x, z)| Vec3::new(x, 4.0, z))
}

/// The answers for rays from random receivers on the floor through `aim(z)`.
fn through(scene: &Scene, aim: impl Fn(f32) -> Vec3) -> bool {
    let mut rng = XorShift(0x0DD5_EA0F_5EA5_1DE5);
    let mut answers = (0..64).map(|_| {
        let receiver = Vec3::new(rng.range(1.0, 3.0) as f32, 0.0, rng.range(1.0, 7.0) as f32);
        let aim = aim(rng.range(1.0, 7.0) as f32);
        agreed(
            scene,
            receiver,
            receiver + (aim - receiver) * 4.0,
            AtSky::Lit,
        )
    });
    let first = answers.next().unwrap();
    assert!(answers.all(|answer| answer == first));
    first
}

/// The join of a sky ceiling and the wall that meets it at x 8. What a ray
/// crosses first decides, though the hit test's 0.5 mm tolerance lets a ray
/// near the join hit both.
#[test]
fn a_ray_past_the_join_of_sky_and_wall_goes_by_what_it_meets_first() {
    let wall = [(0.0, 0.0), (0.0, 8.0), (4.0, 8.0), (4.0, 0.0)].map(|(y, z)| Vec3::new(8.0, y, z));
    let scene = under_a_lid(&[(level([0.0, 8.0]), true), (wall, false)]);
    for off in [1.0e-4, 3.0e-4, 1.0e-3, 0.1] {
        assert!(
            through(&scene, |z| Vec3::new(8.0 - off, 4.0, z)),
            "{off} m into the sky"
        );
        assert!(
            !through(&scene, |z| Vec3::new(8.0, 4.0 - off, z)),
            "{off} m down the wall"
        );
    }
}

/// A sky brush beside a brick one, undersides level, joined at x 4. The seam
/// lets no more than the tolerance's 0.5 mm of extra sun in, and no dark line.
#[test]
fn the_seam_between_a_sky_and_a_level_ceiling_is_lit() {
    let scene = under_a_lid(&[(level([0.0, 4.0]), true), (level([4.0, 8.0]), false)]);
    for (off, lit) in [
        (-0.1, true),
        (-1.0e-4, true),
        (0.0, true),
        (3.0e-4, true),
        (1.0e-3, false),
        (0.1, false),
    ] {
        assert_eq!(
            through(&scene, |z| Vec3::new(4.0 + off, 4.0, z)),
            lit,
            "{off}"
        );
    }
}

/// Scattered triangles from a few centimetres to a few metres across, a
/// third of them sky.
fn scattered(rng: &mut XorShift, count: usize) -> Scene {
    let triangles: Vec<[Vec3; 3]> = (0..count)
        .map(|_| {
            let centre = DVec3::new(
                rng.range(-8.0, 8.0),
                rng.range(-8.0, 8.0),
                rng.range(-8.0, 8.0),
            );
            let size = rng.log_range(-1.0, 0.8);
            [(); 3].map(|()| (centre + rng.unit_vec() * size).as_vec3())
        })
        .collect();
    let mut scene = Scene::new(&triangles);
    let shows = (0..count).map(|_| rng.unit() < 0.34).collect();
    set_sky_faces(&mut scene.geometry, shows);
    scene
}

#[test]
fn a_suns_answer_matches_brute_force_both_ways() {
    let mut rng = XorShift(0x5CA1_AB1E_0DDB_A115);
    // Lit past a sky that a wall-blind trace would call blocked; blocked; and
    // clear of everything.
    let (mut through, mut blocked, mut open) = (0, 0, 0);
    for _ in 0..40 {
        let scene = scattered(&mut rng, 48);
        for _ in 0..200 {
            let mut end = || {
                DVec3::new(
                    rng.range(-10.0, 10.0),
                    rng.range(-10.0, 10.0),
                    rng.range(-10.0, 10.0),
                )
                .as_vec3()
            };
            let (from, to) = (end(), end());
            for at_sky in [AtSky::Lit, AtSky::Blocked] {
                assert_eq!(
                    clear(&scene, from, to, at_sky),
                    segment_clear_brute_force(&scene.geometry, from, to, at_sky),
                    "{from} -> {to}, {at_sky:?}"
                );
                assert_eq!(
                    reverse_clear(&scene, from, to, at_sky),
                    light_ray_clear_brute_force(&scene.geometry, &reverse(from, to), at_sky),
                    "{from} -> {to} from the light, {at_sky:?}"
                );
            }
            match (
                clear(&scene, from, to, AtSky::Lit),
                clear(&scene, from, to, AtSky::Blocked),
            ) {
                (true, true) => open += 1,
                (true, false) => through += 1,
                (false, false) => blocked += 1,
                (false, true) => panic!("{from} -> {to}: a sky face darkened a clear segment"),
            }
        }
    }
    assert!(
        through > 200 && blocked > 200 && open > 200,
        "{through} through a sky, {blocked} blocked, {open} open"
    );
}

#[test]
fn a_remembered_occluder_never_changes_a_suns_answer() {
    let mut rng = XorShift(0x1CEB_00DA_5EED_F00D);
    let (mut lit, mut dark) = (0, 0);
    for _ in 0..16 {
        let scene = scattered(&mut rng, 32);
        for _ in 0..60 {
            let from = (rng.unit_vec() * 7.0).as_vec3();
            let to = (rng.unit_vec() * 12.0).as_vec3();
            let empty = clear(&scene, from, to, AtSky::Lit);
            for prim in &scene.primitives {
                for tri in primitive_triangles(prim) {
                    let cached = Cell::new(Some(Occluder::new(
                        &scene.bvh,
                        &scene.primitives,
                        prim,
                        tri,
                    )));
                    let answer = segment_clear_remembering(
                        &scene.bvh,
                        &scene.primitives,
                        &scene.geometry,
                        from,
                        to,
                        AtSky::Lit,
                        &cached,
                    );
                    assert_eq!(answer, empty, "{from} -> {to} with triangle {tri} cached");
                }
            }
            *if empty { &mut lit } else { &mut dark } += 1;
        }
    }
    assert!(lit > 50 && dark > 50, "{lit} lit, {dark} dark");
}

/// The memory a point light leaves is the sky face itself, which a sun's next
/// segment must pass.
#[test]
fn a_sky_face_remembered_as_an_occluder_does_not_block_the_sun() {
    let scene = stack(&[(10.0, true), (12.0, false)]);
    let memory = Cell::new(None);
    let trace = |at_sky| {
        segment_clear_remembering(
            &scene.bvh,
            &scene.primitives,
            &scene.geometry,
            BELOW,
            ABOVE,
            at_sky,
            &memory,
        )
    };
    assert!(!trace(AtSky::Blocked));
    assert!(memory.get().is_some(), "the blocked trace remembers");
    assert!(trace(AtSky::Lit));
    assert!(!trace(AtSky::Blocked));
}

#[test]
fn only_a_sun_with_baked_shadows_shines_through_a_sky() {
    let light = |light_type, shadow_type| {
        let mut light = point_light(ABOVE);
        light.light_type = light_type;
        light.shadow_type = shadow_type;
        AtSky::for_light(&light)
    };
    use LightType::{Area, Directional, Point, Spot};
    assert_eq!(light(Directional, ShadowType::StaticLightMap), AtSky::Lit);
    assert_eq!(light(Directional, ShadowType::Sdf), AtSky::Blocked);
    for light_type in [Point, Spot, Area] {
        for shadow_type in [ShadowType::StaticLightMap, ShadowType::Sdf] {
            assert_eq!(light(light_type, shadow_type), AtSky::Blocked);
        }
    }
}

/// Four sheets wearing brick, roof, roof and brick, the third sheet's faces a
/// see-through brush's.
fn textured_sheets() -> GeometryResult {
    let heights = [0.0, 4.0, 8.0, 12.0];
    let triangles: Vec<_> = heights.into_iter().flat_map(sheet).collect();
    let mut geometry = triangles_geometry(&triangles);
    geometry.texture_names.names = vec!["test/brick".to_owned(), "test/roof".to_owned()];
    for (face, meta) in geometry.geometry.faces.iter_mut().enumerate() {
        meta.texture_index = [0, 1, 1, 0][face / 2];
    }
    geometry.see_through = (0..8).map(|face| face / 2 == 2).collect();
    geometry
}

#[test]
fn a_face_shows_a_sky_by_its_texture_unless_its_brush_is_see_through() {
    let mut geometry = textured_sheets();
    let before: Vec<_> = (0..8).map(|face| geometry.face_id(face)).collect();
    flag_sky_faces(&mut geometry, |name| name == "test/roof");
    let shows: Vec<_> = (0..8).filter(|&face| geometry.shows_sky(face)).collect();
    assert_eq!(shows, [2, 3]);
    assert_eq!(
        geometry.sky.tree().map(|tree| tree.triangles.len()),
        Some(2)
    );

    // Whole ids tell a sky from a wall; seeds, which read the geometry part,
    // do not move.
    for (face, before) in before.into_iter().enumerate() {
        let after = geometry.face_id(face);
        assert_eq!(after.geometry, before.geometry, "face {face}");
        let moved = after.variant != before.variant;
        assert_eq!(moved, geometry.shows_sky(face), "face {face}");
    }
}

#[test]
fn a_geometry_with_no_sky_is_left_as_it_was() {
    let mut geometry = textured_sheets();
    flag_sky_faces(&mut geometry, |_| false);
    assert!(geometry.sky.is_empty());
    assert!(geometry.face_ids.is_empty(), "no id is written");
    set_sky_faces(&mut geometry, vec![false; 8]);
    assert!(geometry.sky.is_empty() && geometry.sky.tree().is_none());
}
