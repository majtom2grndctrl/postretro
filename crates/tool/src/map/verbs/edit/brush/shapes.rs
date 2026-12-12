//! The solids the create verbs build, exactly, from typed corners and
//! points: box, convex hull, ramp, stairs, cylinder and room shell.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use num_bigint::BigInt;
use num_traits::{ToPrimitive, Zero};

use super::super::exact_args::{box_solid, point_text};
use crate::map::exact::{Point, Q, Solid, hull};

/// Which way a ramp or flight climbs: an axis, x or y, and its sign.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rise {
    pub(super) axis: usize,
    pub(super) positive: bool,
}

impl Rise {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (sign, axis) = text.split_at_checked(1)?;
        let positive = match sign {
            "+" => true,
            "-" => false,
            _ => return None,
        };
        let axis = match axis {
            "x" => 0,
            "y" => 1,
            _ => return None,
        };
        Some(Self { axis, positive })
    }
}

fn q(value: i64) -> Q {
    Q::from_integer(BigInt::from(value))
}

/// A box, or the axis it is flat on.
pub(super) fn cuboid(low: &Point, high: &Point) -> Result<Solid, String> {
    box_solid(low, high).map_err(|axis| {
        format!(
            "the box {}..{} is flat on {axis}",
            point_text(low),
            point_text(high)
        )
    })
}

/// The hull of `points`, and a note for each point it drops.
pub(super) fn convex(points: &[Point]) -> Result<(Solid, Vec<String>), String> {
    if points.len() < 4 {
        return Err("brush convex needs at least four points".to_string());
    }
    let (solid, dropped) = hull(points).map_err(|_| {
        "the points lie in one plane (or one line), so they bound no solid".to_string()
    })?;
    let notes = dropped
        .into_iter()
        .map(|at| {
            format!(
                "point {} lies inside the hull or within one of its faces; dropped",
                point_text(&points[at])
            )
        })
        .collect();
    Ok((solid, notes))
}

/// One wedge filling the box: its floor, a sloped top rising toward
/// `rise`, a full-height face on that side, and the two sides.
pub(super) fn ramp(low: &Point, high: &Point, rise: Rise) -> Result<Solid, String> {
    cuboid(low, high)?;
    let high_side = if rise.positive {
        &high.0[rise.axis]
    } else {
        &low.0[rise.axis]
    };
    let across = 1 - rise.axis;
    let mut points = Vec::with_capacity(6);
    for along in [&low.0[rise.axis], &high.0[rise.axis]] {
        for side in [&low.0[across], &high.0[across]] {
            let mut at = [Q::zero(), Q::zero(), low.0[2].clone()];
            at[rise.axis] = along.clone();
            at[across] = side.clone();
            points.push(Point(at.clone()));
            if along == high_side {
                at[2] = high.0[2].clone();
                points.push(Point(at));
            }
        }
    }
    hull(&points)
        .map(|(solid, _)| solid)
        .map_err(|_| "the ramp's box bounds no wedge".to_string())
}

/// `steps` boxes, each solid from the box's floor to its tread, equal rise
/// and run, climbing toward `rise`.
pub(super) fn stairs(
    low: &Point,
    high: &Point,
    rise: Rise,
    steps: u32,
) -> Result<Vec<Solid>, String> {
    cuboid(low, high)?;
    let n = q(i64::from(steps));
    let run = (&high.0[rise.axis] - &low.0[rise.axis]) / &n;
    let lift = (&high.0[2] - &low.0[2]) / &n;
    (0..steps)
        .map(|step| {
            // Counted from the low end of the flight.
            let from_bottom = if rise.positive {
                step
            } else {
                steps - 1 - step
            };
            let (mut a, mut b) = (low.clone(), high.clone());
            a.0[rise.axis] = &low.0[rise.axis] + &run * q(i64::from(step));
            b.0[rise.axis] = &low.0[rise.axis] + &run * q(i64::from(step + 1));
            b.0[2] = &low.0[2] + &lift * q(i64::from(from_bottom + 1));
            cuboid(&a, &b)
        })
        .collect()
}

/// A prism of `sides` faces along `axis`, its rim the vertex-aligned polygon
/// TrenchBroom draws in the box's cross-section, each rim vertex snapped to
/// `grid`. `Err` when the snapped rim loses a side.
pub(super) fn cylinder(
    low: &Point,
    high: &Point,
    axis: usize,
    sides: u32,
    grid: &Option<Q>,
) -> Result<Solid, String> {
    cuboid(low, high)?;
    let [a, b] = match axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let f = |value: &Q| value.to_f64().unwrap_or(f64::NAN);
    let (min_a, size_a) = (f(&low.0[a]), f(&high.0[a]) - f(&low.0[a]));
    let (min_b, size_b) = (f(&low.0[b]), f(&high.0[b]) - f(&low.0[b]));
    let mut rim: Vec<(Q, Q)> = Vec::with_capacity(sides as usize);
    for i in 0..sides {
        // `makeVertexAlignedCircle`: the unit circle from -90°, then mapped
        // onto the box's cross-section.
        let angle = f64::from(i) * 2.0 * std::f64::consts::PI / f64::from(sides)
            - std::f64::consts::FRAC_PI_2;
        let unit = (libm::cos(angle), libm::sin(angle));
        let u = min_a + size_a * (unit.0 * 0.5 + 0.5);
        let v = min_b + size_b * (unit.1 * 0.5 + 0.5);
        let vertex = (snap(u, grid), snap(v, grid));
        if !rim.contains(&vertex) {
            rim.push(vertex);
        }
    }
    let lost = || {
        format!(
            "a {sides}-sided cylinder in this box loses a side when its rim snaps to the grid; \
             use fewer sides, a bigger box or a finer --grid"
        )
    };
    if rim.len() != sides as usize {
        return Err(lost());
    }
    let mut points = Vec::with_capacity(2 * rim.len());
    for end in [&low.0[axis], &high.0[axis]] {
        for (u, v) in &rim {
            let mut at = [Q::zero(), Q::zero(), Q::zero()];
            at[axis] = end.clone();
            at[a] = u.clone();
            at[b] = v.clone();
            points.push(Point(at));
        }
    }
    let (solid, dropped) = hull(&points).map_err(|_| lost())?;
    if !dropped.is_empty() || solid.planes.len() != sides as usize + 2 {
        return Err(lost());
    }
    Ok(solid)
}

/// `value` to the nearest multiple of `grid`; under no grid, the double's
/// exact value.
fn snap(value: f64, grid: &Option<Q>) -> Q {
    let exact = Q::from_float(value).unwrap_or_else(Q::zero);
    match grid {
        Some(step) => (exact / step).round() * step,
        None => exact,
    }
}

/// Six slabs `wall` thick outside the box, sealing it: floor and ceiling
/// over the full outer extent, walls between them.
pub(super) fn room(low: &Point, high: &Point, wall: &Q) -> Result<Vec<Solid>, String> {
    cuboid(low, high)?;
    let outer_low = Point(std::array::from_fn(|axis| &low.0[axis] - wall));
    let outer_high = Point(std::array::from_fn(|axis| &high.0[axis] + wall));
    let slab = |ranges: [(&Q, &Q); 3]| {
        cuboid(
            &Point(ranges.map(|(a, _)| a.clone())),
            &Point(ranges.map(|(_, b)| b.clone())),
        )
    };
    let x_out = (&outer_low.0[0], &outer_high.0[0]);
    let y_out = (&outer_low.0[1], &outer_high.0[1]);
    let x_in = (&low.0[0], &high.0[0]);
    let z_in = (&low.0[2], &high.0[2]);
    Ok(vec![
        slab([x_out, y_out, (&outer_low.0[2], &low.0[2])])?,
        slab([x_out, y_out, (&high.0[2], &outer_high.0[2])])?,
        slab([(&outer_low.0[0], &low.0[0]), y_out, z_in])?,
        slab([(&high.0[0], &outer_high.0[0]), y_out, z_in])?,
        slab([x_in, (&outer_low.0[1], &low.0[1]), z_in])?,
        slab([x_in, (&high.0[1], &outer_high.0[1]), z_in])?,
    ])
}
