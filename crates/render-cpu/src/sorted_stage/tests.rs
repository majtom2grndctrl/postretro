// Sorted-stage order on named scenes: panes, water, tanks and rings.
// See: context/lib/testing_guide.md

use glam::{Mat4, Quat, Vec3};

use super::{SortedStageOrder, StageView, UnitOutline};

pub(super) fn view_proj(eye: Vec3, target: Vec3) -> Mat4 {
    glam::camera::rh::proj::directx::perspective(1.2, 16.0 / 9.0, 0.05, 500.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y)
}

/// The parallelogram from `corner` along `u` and `v`.
pub(super) fn quad(corner: Vec3, u: Vec3, v: Vec3) -> UnitOutline {
    let ring = [corner, corner + u, corner + u + v, corner + v];
    UnitOutline::from_polygons(u.cross(v).normalize(), [&ring[..]]).expect("a quad has an area")
}

/// An upright pane facing +Z at `z`.
fn pane(x: [f32; 2], y: [f32; 2], z: f32) -> UnitOutline {
    quad(
        Vec3::new(x[0], y[0], z),
        Vec3::X * (x[1] - x[0]),
        Vec3::Y * (y[1] - y[0]),
    )
}

/// Level water at `y`.
fn water(x: [f32; 2], y: f32, z: [f32; 2]) -> UnitOutline {
    quad(
        Vec3::new(x[0], y, z[1]),
        Vec3::X * (x[1] - x[0]),
        Vec3::Z * (z[0] - z[1]),
    )
}

fn turned(outline: &UnitOutline, about_y: f32) -> UnitOutline {
    let turn = Quat::from_rotation_y(about_y);
    let ring: Vec<Vec3> = outline
        .as_unit()
        .corners
        .iter()
        .map(|&p| turn * p)
        .collect();
    UnitOutline::from_polygons(turn * outline.normal(), [&ring[..]]).expect("turning keeps area")
}

pub(super) fn draw_order(
    order: &mut SortedStageOrder,
    units: &[UnitOutline],
    eye: Vec3,
    target: Vec3,
) -> Vec<u32> {
    order.begin(StageView::new(view_proj(eye, target), eye));
    for (id, unit) in units.iter().enumerate() {
        order.push(id as u32, unit.as_unit());
    }
    order.resolve().to_vec()
}

/// The order of `units`, checked to be the same surfaces whichever way round
/// they are pushed, so no index tie decided it.
fn settled_order(units: &[UnitOutline], eye: Vec3, target: Vec3) -> Vec<u32> {
    let mut order = SortedStageOrder::default();
    let forward = draw_order(&mut order, units, eye, target);
    let reversed: Vec<UnitOutline> = units.iter().rev().cloned().collect();
    let backward: Vec<u32> = draw_order(&mut order, &reversed, eye, target)
        .into_iter()
        .map(|id| units.len() as u32 - 1 - id)
        .collect();
    assert_eq!(forward, backward, "the scene settles its own order");
    forward
}

/// Whether `over` draws after `under`.
fn draws_over(order: &[u32], over: u32, under: u32) -> bool {
    let place = |unit| order.iter().position(|&id| id == unit).expect("unit drew");
    place(over) > place(under)
}

/// Distance from the eye to a unit's bounds centre: what the stage must not
/// sort by.
fn centre_distance(unit: &UnitOutline, eye: Vec3) -> f32 {
    let (min, max) = unit.bounds();
    ((min + max) * 0.5).distance(eye)
}

#[test]
fn panes_in_line_draw_the_farther_first_from_either_side() {
    let units = [
        pane([-1.0, 1.0], [0.0, 2.0], -2.0),
        pane([-1.0, 1.0], [0.0, 2.0], -4.0),
        pane([-1.0, 1.0], [0.0, 2.0], -6.0),
    ];
    let from = |z: f32| settled_order(&units, Vec3::new(0.2, 1.1, z), Vec3::new(0.0, 1.0, -4.0));
    assert_eq!(from(1.0), [2, 1, 0]);
    assert_eq!(from(-9.0), [0, 1, 2]);
}

#[test]
fn long_pane_near_the_eye_draws_over_the_short_one_behind_it() {
    let units = [
        pane([-0.5, 40.0], [0.0, 2.0], -2.0),
        pane([-0.5, 0.5], [0.0, 2.0], -4.0),
    ];
    let eye = Vec3::new(0.0, 1.0, 0.0);
    assert!(centre_distance(&units[0], eye) > centre_distance(&units[1], eye));
    assert_eq!(
        settled_order(&units, eye, Vec3::new(0.0, 1.0, -4.0)),
        [1, 0]
    );
}

#[test]
fn railing_over_a_pool_draws_over_the_water_from_both_banks() {
    let pool = water([-5.0, 5.0], 0.0, [-10.0, 1.0]);
    for foot in [0.0, 0.2] {
        let units = [pane([-4.0, 4.0], [foot, 1.1], -5.0), pool.clone()];
        for (eye, target) in [
            (Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.0, 0.0, -6.0)),
            (Vec3::new(0.5, 1.6, -13.0), Vec3::new(0.0, 0.0, -4.0)),
        ] {
            assert_eq!(settled_order(&units, eye, target), [1, 0], "foot {foot}");
        }
    }
}

#[test]
fn railing_beyond_near_water_keeps_its_place_behind_two_kinds_of_pane() {
    let eye = Vec3::new(0.0, 1.6, 0.0);
    let target = Vec3::new(0.5, 0.4, -5.0);
    let pool = water([-8.0, 1.0], 0.0, [-10.0, 2.0]);
    let railing = pane([-8.0, 5.0], [0.1, 1.1], -5.0);

    let hung_under = pane([0.0, 0.9], [-1.0, -0.1], -3.0);
    let units = [railing.clone(), hung_under, pool.clone()];
    let order = settled_order(&units, eye, target);
    assert!(draws_over(&order, 0, 2), "railing over water: {order:?}");
    assert!(draws_over(&order, 2, 1), "water over the pane: {order:?}");

    // Crosses the pool's level, with none of the pool in front of its foot.
    let beside = pane([2.0, 4.0], [-0.5, 1.2], -3.0);
    let units = [beside, pool, railing];
    let mut order = SortedStageOrder::default();
    let order = draw_order(&mut order, &units, eye, target);
    assert!(draws_over(&order, 2, 1), "railing over water: {order:?}");
    assert!(draws_over(&order, 0, 2), "pane over railing: {order:?}");
}

#[test]
fn short_pane_before_a_longer_one_draws_over_it_square_and_turned() {
    let long = pane([-12.0, 1.0], [0.0, 2.0], -4.0);
    let short = pane([0.4, 1.0], [0.0, 2.0], -3.5);
    let eye = Vec3::new(-1.0, 1.0, 0.0);
    let target = Vec3::new(0.2, 1.0, -4.0);
    for turn in [0.0, std::f32::consts::FRAC_PI_4] {
        let units = [turned(&short, turn), turned(&long, turn)];
        let spin = Quat::from_rotation_y(turn);
        assert_eq!(settled_order(&units, spin * eye, spin * target), [1, 0]);
    }
}

#[test]
fn panes_crossing_each_others_planes_apart_settle_by_depth() {
    // Their planes meet along the line y = 0, z = -4. Both panes cross it,
    // side by side, then slant over one another above it.
    let upright = quad(
        Vec3::new(-2.0, -1.0, -4.0),
        Vec3::X * 1.5,
        Vec3::new(1.5, 2.0, 0.0),
    );
    let leaning = quad(
        Vec3::new(1.4, -1.0, -5.0),
        Vec3::X * 1.5,
        Vec3::new(-1.8, 2.0, 2.0),
    );
    for (unit, other) in [(&upright, &leaning), (&leaning, &upright)] {
        let (unit, other) = (unit.as_unit(), other.as_unit());
        let height = |p: &Vec3| other.normal.dot(*p - other.point);
        assert!(unit.corners.iter().any(|p| height(p) > 0.1));
        assert!(unit.corners.iter().any(|p| height(p) < -0.1));
    }
    let units = [leaning, upright];
    assert_eq!(settled_order(&units, Vec3::ZERO, Vec3::NEG_Z), [1, 0]);
}
#[test]
fn flush_units_order_by_index_as_the_eye_moves() {
    // A tank: the far wall's inner face, the water's side flush on it, the
    // water's top and the near wall's outer face.
    let units = [
        pane([-2.0, 2.0], [0.0, 2.0], -5.0),
        pane([-2.0, 2.0], [0.0, 1.5], -5.0),
        water([-2.0, 2.0], 1.5, [-5.0, -3.0]),
        pane([-2.0, 2.0], [0.0, 2.0], -2.9),
    ];
    let mut order = SortedStageOrder::default();
    for step in 0..200 {
        let t = step as f32 * 0.1;
        let eye = Vec3::new(3.0 * t.sin(), 2.4 + 0.7 * (t * 1.3).cos(), 0.5 * t.cos());
        let drawn = draw_order(&mut order, &units, eye, Vec3::new(0.0, 1.0, -5.0));
        assert_eq!(drawn, [0, 1, 2, 3], "step {step} from {eye}");
    }
}

#[test]
fn flush_units_keep_their_order_when_another_pane_comes_before_one_of_them() {
    // The last two lie in one plane and overlap. The first hides part of the
    // very last alone, which would otherwise pull it ahead of its neighbour.
    let units = [
        pane([-1.0, -0.2], [0.0, 2.0], -2.0),
        pane([0.2, 1.0], [0.0, 2.0], -4.0),
        pane([-2.0, 1.0], [0.0, 2.0], -4.0),
    ];
    let (eye, target) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -4.0));
    let mut order = SortedStageOrder::default();
    assert_eq!(draw_order(&mut order, &units[1..], eye, target), [0, 1]);
    assert_eq!(draw_order(&mut order, &units, eye, target), [1, 2, 0]);
}

#[test]
fn crossing_panes_and_a_ring_hold_one_order_while_the_eye_is_still() {
    // Four strips woven over and under round a square: no order is true.
    let strip = |from: Vec3, to: Vec3| {
        let along = to - from;
        quad(from, along, along.cross(Vec3::Z).normalize() * 0.4)
    };
    let ring = [
        strip(Vec3::new(-1.0, 1.0, -4.2), Vec3::new(1.4, 1.0, -3.8)),
        strip(Vec3::new(1.0, 1.4, -4.2), Vec3::new(1.0, -1.0, -3.8)),
        strip(Vec3::new(1.4, -1.0, -4.2), Vec3::new(-1.0, -1.0, -3.8)),
        strip(Vec3::new(-1.0, -1.4, -4.2), Vec3::new(-1.0, 1.4, -3.8)),
    ];
    let cross = [
        quad(
            Vec3::new(-1.0, -1.0, -4.5),
            Vec3::new(2.0, 0.0, 1.0),
            Vec3::Y * 2.0,
        ),
        quad(
            Vec3::new(-1.0, -1.0, -3.5),
            Vec3::new(2.0, 0.0, -1.0),
            Vec3::Y * 2.0,
        ),
    ];
    let mut order = SortedStageOrder::default();
    for units in [&ring[..], &cross[..]] {
        let first = draw_order(&mut order, units, Vec3::ZERO, Vec3::new(0.0, 0.0, -4.0));
        assert_eq!(first.len(), units.len());
        for _ in 0..5 {
            let again = draw_order(&mut order, units, Vec3::ZERO, Vec3::new(0.0, 0.0, -4.0));
            assert_eq!(again, first);
        }
    }
}

#[test]
fn a_ring_draws_by_nearer_bounds_with_the_rest_true_around_it() {
    let far = pane([-3.0, 3.0], [-2.0, 2.0], -9.0);
    let near = pane([-3.0, 3.0], [-2.0, 2.0], -1.0);
    // Cut through each other; the second reaches nearer the eye.
    let first = quad(
        Vec3::new(-1.0, -1.0, -4.5),
        Vec3::new(2.0, 0.0, 1.0),
        Vec3::Y * 2.0,
    );
    let second = quad(
        Vec3::new(-1.0, -1.0, -3.0),
        Vec3::new(2.0, 0.0, -2.0),
        Vec3::Y * 2.0,
    );
    let units = [near, second, far, first];
    let order = settled_order(&units, Vec3::ZERO, Vec3::NEG_Z);
    assert_eq!(order, [2, 3, 1, 0]);
}

#[test]
fn equal_bounds_in_a_ring_fall_back_to_push_order() {
    let units = [
        quad(
            Vec3::new(-1.0, -1.0, -4.5),
            Vec3::new(2.0, 0.0, 1.0),
            Vec3::Y * 2.0,
        ),
        quad(
            Vec3::new(-1.0, -1.0, -3.5),
            Vec3::new(2.0, 0.0, -1.0),
            Vec3::Y * 2.0,
        ),
    ];
    let mut order = SortedStageOrder::default();
    let target = Vec3::new(0.0, 0.0, -4.0);
    assert_eq!(draw_order(&mut order, &units, Vec3::ZERO, target), [0, 1]);
}

#[test]
fn units_sharing_no_pixel_are_left_unordered_by_their_planes() {
    // Side by side: every plane test has an opinion, no pixel does. Push
    // order stands, both ways round.
    let units = [
        pane([0.5, 1.5], [0.0, 1.0], -2.0),
        pane([-1.5, -0.5], [0.0, 1.0], -4.0),
    ];
    let mut order = SortedStageOrder::default();
    let (eye, target) = (Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 0.5, -3.0));
    assert_eq!(draw_order(&mut order, &units, eye, target), [0, 1]);
    let swapped = [units[1].clone(), units[0].clone()];
    assert_eq!(draw_order(&mut order, &swapped, eye, target), [0, 1]);
}

#[test]
fn water_under_the_eye_clips_at_the_near_plane_and_still_orders() {
    // The pool runs under and behind the eye.
    let units = [
        pane([-1.0, 1.0], [-2.0, -0.5], -3.0),
        water([-50.0, 50.0], 0.0, [-60.0, 60.0]),
        pane([-1.0, 1.0], [0.5, 1.5], -3.0),
    ];
    let order = settled_order(&units, Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.0, 0.0, -3.0));
    assert!(
        draws_over(&order, 1, 0) && draws_over(&order, 2, 1),
        "{order:?}"
    );
}

#[test]
fn a_unit_seen_edge_on_draws_and_one_off_screen_does_not() {
    let units = [
        water([-1.0, 1.0], 1.0, [-4.0, -2.0]),
        pane([-1.0, 1.0], [0.0, 2.0], -3.0),
        pane([-1.0, 1.0], [0.0, 2.0], 6.0),
        pane([90.0, 91.0], [0.0, 2.0], -3.0),
    ];
    let mut order = SortedStageOrder::default();
    let eye = Vec3::new(0.0, 1.0, 0.0);
    let drawn = draw_order(&mut order, &units, eye, Vec3::new(0.0, 1.0, -3.0));
    assert_eq!(drawn, [0, 1]);
    assert!(draw_order(&mut order, &units, eye, Vec3::new(0.0, 60.0, 0.1)).is_empty());
}

#[test]
fn an_order_of_two_hundred_units_with_rings_settles_and_keeps_its_buffers() {
    // Panes at every heading through one another, over water.
    let mut units = vec![water([-20.0, 20.0], 0.0, [-40.0, 0.0])];
    for i in 1..200 {
        let turn = Quat::from_rotation_y(i as f32 * 2.399);
        let at = Vec3::new((i % 14) as f32 - 7.0, 0.3, -3.0 - (i % 11) as f32);
        units.push(quad(at, turn * Vec3::X * 2.0, Vec3::Y * 1.5));
    }
    let mut order = SortedStageOrder::default();
    let (eye, target) = (Vec3::new(0.0, 2.5, 4.0), Vec3::new(0.0, 0.5, -8.0));
    let first = draw_order(&mut order, &units, eye, target);
    let mut sorted = first.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..200).collect::<Vec<u32>>());

    let warm = order.capacity();
    for _ in 0..3 {
        assert_eq!(draw_order(&mut order, &units, eye, target), first);
    }
    assert_eq!(order.capacity(), warm, "a warm order grows no buffer");
}

#[test]
fn begin_forgets_the_last_frames_units() {
    let units = [pane([-1.0, 1.0], [0.0, 2.0], -3.0)];
    let mut order = SortedStageOrder::default();
    let (eye, target) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -3.0));
    assert_eq!(draw_order(&mut order, &units, eye, target), [0]);
    order.begin(StageView::new(view_proj(eye, target), eye));
    assert!(order.order().is_empty());
    assert!(order.resolve().is_empty());
}

#[test]
fn an_outline_keeps_a_fans_corners_and_splits_a_dented_face() {
    let ring = [
        Vec3::ZERO,
        Vec3::X,
        // A T-junction insert.
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(2.0, 1.0, 0.0),
        Vec3::Y,
    ];
    let fan: Vec<[Vec3; 3]> = (1..4).map(|i| [ring[0], ring[i], ring[i + 1]]).collect();
    let outline = UnitOutline::from_triangles(&fan).expect("an area");
    assert!(outline.normal().abs_diff_eq(Vec3::Z, 1.0e-6));
    assert_eq!(outline.as_unit().piece_ends, [4]);
    assert!(outline.faces(Vec3::Z) && !outline.faces(Vec3::NEG_Z));

    // An L: two triangles of it leave a third of the hull bare.
    let bent = [
        [Vec3::ZERO, Vec3::X * 2.0, Vec3::Y * 0.5],
        [Vec3::ZERO, Vec3::X * 0.5, Vec3::Y * 2.0],
    ];
    let outline = UnitOutline::from_triangles(&bent).expect("an area");
    assert_eq!(outline.as_unit().piece_ends, [3, 6]);
    assert!(UnitOutline::from_triangles(&[[Vec3::ZERO, Vec3::X, Vec3::X * 2.0]]).is_none());
}

#[test]
fn a_flat_view_with_its_eye_elsewhere_shows_every_unit_on_screen() {
    let units = [
        pane([-1.0, 1.0], [-1.0, 1.0], 0.5),
        pane([2.0, 3.0], [-1.0, 1.0], 0.5),
    ];
    for eye in [Vec3::NEG_Z, Vec3::new(0.7, -0.4, -3.0)] {
        let mut order = SortedStageOrder::default();
        order.begin(StageView::new(Mat4::IDENTITY, eye));
        for (id, unit) in units.iter().enumerate() {
            order.push(id as u32, unit.as_unit());
        }
        assert_eq!(order.resolve(), [0], "eye {eye}: the second is off screen");
    }
}

// Projected from world positions, the pools' shared edge rounds to an overlap
// in these views, which closes a ring with the pane and draws it over the near
// pool.
#[test]
fn touching_pools_and_the_pane_on_their_joint_hold_one_order_far_from_the_origin() {
    let level = 1.6256;
    for (joint, yaw) in [(119.9896_f32, -36.0_f32), (239.9792, 36.0)] {
        let units = [
            water([joint - 4.064, joint], level, [-66.0908, -57.9628]),
            water([joint, joint + 4.064], level, [-68.1228, -56.9468]),
            quad(
                Vec3::new(joint, level - 1.0, -58.9948),
                Vec3::NEG_Z * 6.0,
                Vec3::Y * 2.2,
            ),
        ];
        let (side, ahead) = yaw.to_radians().sin_cos();
        let mut order = SortedStageOrder::default();
        for frame in 0..2000 {
            let along = frame as f32 * 1.0e-3;
            let eye = Vec3::new(joint - 0.1, level + 0.2, -60.6 - along);
            let target = eye + Vec3::new(ahead, -0.32, side);
            assert_eq!(
                draw_order(&mut order, &units, eye, target),
                [1, 2, 0],
                "joint {joint}, frame {frame}: far pool, pane, near pool"
            );
        }
    }
}
