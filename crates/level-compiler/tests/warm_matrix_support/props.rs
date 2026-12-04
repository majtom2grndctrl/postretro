//! Sloped props for the warm matrix: a pyramid and a cone, whose apexes meet four and eight
//! planes, and a hip roof and a turned box, whose sides are non-axial. Written ahead of the
//! world brushes ([`super::Scene::ahead`]), on room A's floor clear of its crate, lamp, bench
//! and doorway wall. Off-centre, uneven coordinates put the apexes' parser corners off the
//! `f32` grid.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use super::{Brush, Side, WALL};

/// A side through `a`, `b` and `c`, its points wound so the plane faces
/// away from `inside`.
fn facing_out([a, b, c]: [[i64; 3]; 3], inside: [i64; 3]) -> Side {
    let sub = |p: [i64; 3], q: [i64; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let (u, v) = (sub(c, a), sub(b, a));
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let w = sub(inside, a);
    let points = if n[0] * w[0] + n[1] * w[1] + n[2] * w[2] < 0 {
        [a, b, c]
    } else {
        [a, c, b]
    };
    Side {
        points,
        texture: WALL,
    }
}

fn pyramid() -> Brush {
    let base = [[177, -63], [225, -65], [227, -16], [179, -15]].map(|[x, y]| [x, y, 0]);
    let apex = [203, -41, 71];
    let inside = [202, -40, 14];
    let mut sides = vec![facing_out([base[0], base[1], base[2]], inside)];
    sides.extend((0..4).map(|i| facing_out([base[i], base[(i + 1) % 4], apex], inside)));
    Brush(sides)
}

fn cone() -> Brush {
    let (cx, cy) = (199, 101);
    let rim: Vec<[i64; 3]> = [
        (40, 0),
        (28, 28),
        (0, 40),
        (-28, 28),
        (-40, 0),
        (-28, -28),
        (0, -40),
        (28, -28),
    ]
    .iter()
    .map(|&(x, y)| [cx + x, cy + y, 0])
    .collect();
    let inside = [cx, cy, 24];
    let mut sides = vec![facing_out([rim[0], rim[2], rim[4]], inside)];
    sides.extend((0..8).map(|i| facing_out([rim[i], rim[(i + 1) % 8], [cx, cy, 97]], inside)));
    Brush(sides)
}

fn hip_roof() -> Brush {
    let (x0, y0, x1, y1, h) = (41, -59, 121, -21, 33);
    let ym = (y0 + y1) / 2;
    let (r0, r1) = ([x0 + 21, ym, h], [x1 - 21, ym, h]);
    let b = [[x0, y0, 0], [x1, y0, 0], [x1, y1, 0], [x0, y1, 0]];
    let inside = [(x0 + x1) / 2, ym, 8];
    Brush(vec![
        facing_out([b[0], b[1], b[2]], inside),
        facing_out([b[0], b[1], r1], inside),
        facing_out([b[2], b[3], r0], inside),
        facing_out([b[1], b[2], r1], inside),
        facing_out([b[3], b[0], r0], inside),
    ])
}

fn turned_box() -> Brush {
    let ([ox, oy], h) = ([-31, -41], 41);
    let at = |s: i64, t: i64, z: i64| [ox + 29 * s - 17 * t, oy + 17 * s + 29 * t, z];
    let inside = [ox + 6, oy + 23, h / 2];
    Brush(vec![
        facing_out([at(0, 0, 0), at(0, 1, 0), at(0, 0, 1)], inside),
        facing_out([at(1, 0, 0), at(1, 1, 0), at(1, 0, 1)], inside),
        facing_out([at(0, 0, 0), at(1, 0, 0), at(0, 0, 1)], inside),
        facing_out([at(0, 1, 0), at(1, 1, 0), at(0, 1, 1)], inside),
        facing_out([[0, 0, 0], [1, 0, 0], [0, 1, 0]], inside),
        facing_out([[0, 0, h], [1, 0, h], [0, 1, h]], inside),
    ])
}

/// The four sloped props.
pub fn slopes() -> Vec<Brush> {
    vec![pyramid(), cone(), hip_roof(), turned_box()]
}
