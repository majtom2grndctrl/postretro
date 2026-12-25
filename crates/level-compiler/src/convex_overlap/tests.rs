use super::*;
use glam::DQuat;

/// A box turned about its centre.
struct TurnedBox {
    centre: DVec3,
    half: DVec3,
    turn: DQuat,
}

impl TurnedBox {
    fn level(min: [f64; 3], max: [f64; 3]) -> Self {
        let (min, max) = (DVec3::from(min), DVec3::from(max));
        Self {
            centre: (min + max) * 0.5,
            half: (max - min) * 0.5,
            turn: DQuat::IDENTITY,
        }
    }

    fn axes(&self) -> [DVec3; 3] {
        [DVec3::X, DVec3::Y, DVec3::Z].map(|axis| self.turn * axis)
    }

    fn corners(&self) -> Vec<DVec3> {
        (0..8)
            .map(|corner| {
                let side = |bit: u32| if corner & bit == 0 { -1.0 } else { 1.0 };
                let at = self.half * DVec3::new(side(1), side(2), side(4));
                self.centre + self.turn * at
            })
            .collect()
    }

    fn solid(&self) -> ConvexSolid {
        ConvexSolid::new((0..3).flat_map(|index| {
            let axis = self.axes()[index];
            let middle = axis.dot(self.centre);
            let half = self.half[index];
            [(axis, middle + half), (-axis, half - middle)]
        }))
    }
}

fn swept(corners: &[DVec3], along: DVec3) -> Vec<DVec3> {
    corners
        .iter()
        .flat_map(|&corner| [corner, corner + along])
        .collect()
}

/// The widest gap between two hulls along any of `axes`; negative when none
/// parts them.
fn widest_gap(one: &[DVec3], other: &[DVec3], axes: &[DVec3]) -> f64 {
    let span = |points: &[DVec3], axis: DVec3| {
        points
            .iter()
            .map(|point| point.dot(axis))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
                (low.min(at), high.max(at))
            })
    };
    axes.iter()
        .filter_map(|axis| axis.try_normalize())
        .map(|axis| {
            let (one, other) = (span(one, axis), span(other, axis));
            (one.0 - other.1).max(other.0 - one.1)
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

// A box swept along a line has faces only along its own faces, and along the
// line and one of its edges, so the axes to try against another box are few and
// known. That makes them an independent answer.
#[test]
fn a_swept_box_meets_a_box_exactly_when_no_separating_axis_parts_them() {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut unit = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    let mut outcomes = [0; 2];
    for case in 0..4_000 {
        let mut vector = |reach: f64| {
            DVec3::from([0; 3].map(|_| {
                let at = (unit() * 2.0 - 1.0) * reach;
                // Some on a grid, so faces and edges line up.
                if case % 2 == 0 { at.round() } else { at }
            }))
        };
        let far_from_origin = DVec3::new(200.0, 3.0, -150.0);
        let mut turned = |centre: DVec3, turns: bool| TurnedBox {
            centre,
            half: vector(2.0).abs() + DVec3::new(0.0125, 0.5, 0.25),
            turn: match vector(3.0).try_normalize() {
                Some(axis) if turns => DQuat::from_axis_angle(axis, f64::from(case)),
                _ => DQuat::IDENTITY,
            },
        };
        let moving = turned(far_from_origin, case % 3 == 0);
        let still = turned(far_from_origin, case % 5 == 0);
        let still = TurnedBox {
            centre: still.centre + vector(6.0),
            ..still
        };
        let along = vector(8.0);

        let path = swept(&moving.corners(), along);
        let core = TurnedBox {
            half: still.half - CONTACT_M,
            ..still
        };
        let mut axes = [moving.axes(), still.axes()].concat();
        for one in moving.axes().into_iter().chain([along]) {
            for other in still.axes().into_iter().chain([along]) {
                axes.push(one.cross(other));
            }
        }
        let gap = widest_gap(&path, &core.corners(), &axes);
        if gap.abs() < 1.0e-5 {
            continue;
        }
        assert_eq!(
            still.solid().meets_hull(&path),
            gap < 0.0,
            "case {case}, gap {gap}"
        );
        outcomes[usize::from(gap < 0.0)] += 1;
    }
    assert!(
        outcomes.iter().all(|&count| count > 100),
        "both answers come up: {outcomes:?}"
    );
}

#[test]
fn a_hull_that_only_touches_a_face_an_edge_or_a_corner_does_not_meet_the_solid() {
    let solid = TurnedBox::level([0.0; 3], [1.0; 3]).solid();
    for (touch, min) in [
        ("face", [1.0, 0.25, 0.25]),
        ("edge", [1.0, 1.0, 0.25]),
        ("corner", [1.0, 1.0, 1.0]),
    ] {
        let beside = |nudge: f64| {
            let min = min.map(|at| at - nudge);
            TurnedBox::level(min, min.map(|at| at + 0.5)).corners()
        };
        assert!(!solid.meets_hull(&beside(0.0)), "{touch}");
        assert!(
            solid.meets_hull(&beside(0.001)),
            "{touch}, a millimetre further in"
        );
    }
}

#[test]
fn a_line_is_held_by_the_length_of_it_inside() {
    let solid = TurnedBox::level([0.0; 3], [1.0; 3]).solid();
    let upright = |x: f64, low: f64, high: f64| {
        solid.holds_line(DVec3::new(x, low, 0.5), DVec3::new(x, high, 0.5))
    };
    assert!(upright(0.5, 0.25, 0.75), "wholly inside");
    assert!(upright(0.5, -1.0, 2.0), "right through");
    assert!(upright(0.5, 0.99, 2.0), "its foot alone");
    assert!(!upright(0.5, 1.0, 2.0), "standing on the top");
    assert!(!upright(0.5, 1.0 - 0.5 * CONTACT_M, 2.0), "by a hair");
    assert!(!upright(1.01, 0.25, 0.75), "beside it");
    assert!(
        !solid.holds_line(DVec3::new(-1.0, 0.5, 0.5), DVec3::new(0.5, 3.0, 0.5)),
        "past a corner"
    );
}
