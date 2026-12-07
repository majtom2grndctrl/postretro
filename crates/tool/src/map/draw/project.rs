//! Which way a render looks, and what part of each solid it draws: the
//! polygon a cut plane makes through a brush, or a brush's outline seen
//! from the cut. Outlines are 2D convex hulls of points snapped to a
//! thousandth of a unit, so the order a brush's faces are written in cannot
//! change a drawn coordinate.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::{DVec2, DVec3};

use crate::map::geometry::{Hull, ON_PLANE_EPSILON};
use crate::map::view::Bounds;

/// How a render looks at the map: orthographic, toward `look`, with
/// `right` and `up` the image's axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Projection {
    pub(crate) mode: Mode,
    /// The coordinate the cut plane or elevation line sits at.
    pub(crate) at: f64,
    pub(crate) look: DVec3,
    pub(crate) right: DVec3,
    pub(crate) up: DVec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `--plan`: a horizontal cut, looking down.
    Plan,
    /// `--section`: a vertical cut, looking along +x or +y.
    Section,
    /// `--elevation`: what lies beyond a line, outlines only.
    Elevation,
}

/// What a render draws of one brush.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Part {
    /// The cut plane passes through its interior: the polygon it cuts.
    Cut(Vec<DVec2>),
    /// It lies beyond the cut, or seen in elevation: its outline.
    Beyond(Vec<DVec2>),
}

impl Projection {
    pub(crate) fn plan(z: f64) -> Self {
        Self {
            mode: Mode::Plan,
            at: z,
            look: DVec3::NEG_Z,
            right: DVec3::X,
            up: DVec3::Y,
        }
    }

    /// `axis` is 0 for x, 1 for y. A section looks along the positive
    /// axis; its near side is the lower coordinate.
    pub(crate) fn section(axis: usize, at: f64) -> Self {
        Self::looking(Mode::Section, axis_vector(axis), at)
    }

    /// `sign` is the direction the elevation looks along `axis`.
    pub(crate) fn elevation(axis: usize, sign: f64, at: f64) -> Self {
        Self::looking(Mode::Elevation, axis_vector(axis) * sign, at)
    }

    fn looking(mode: Mode, look: DVec3, at: f64) -> Self {
        Self {
            mode,
            at,
            look,
            // The viewer's right, with +z up.
            right: look.cross(DVec3::Z),
            up: DVec3::Z,
        }
    }

    /// How far `point` lies beyond the cut along the view; negative on
    /// the near side.
    pub(crate) fn depth(&self, point: DVec3) -> f64 {
        self.look.dot(point) - self.look.dot(self.look.abs() * self.at)
    }

    /// Image coordinates of a map point, in map units.
    pub(crate) fn flatten(&self, point: DVec3) -> DVec2 {
        DVec2::new(self.right.dot(point), self.up.dot(point))
    }

    /// The 2D box a 3D box covers in the image.
    pub(crate) fn flatten_bounds(&self, bounds: &Bounds) -> (DVec2, DVec2) {
        let corners = (0..8).map(|corner| {
            DVec3::new(
                if corner & 1 == 0 {
                    bounds.min.x
                } else {
                    bounds.max.x
                },
                if corner & 2 == 0 {
                    bounds.min.y
                } else {
                    bounds.max.y
                },
                if corner & 4 == 0 {
                    bounds.min.z
                } else {
                    bounds.max.z
                },
            )
        });
        corners.map(|corner| self.flatten(corner)).fold(
            (DVec2::INFINITY, DVec2::NEG_INFINITY),
            |(low, high), point| (low.min(point), high.max(point)),
        )
    }

    /// What this view draws of a solid. A brush touching the cut only with
    /// a face lies on the side its solid occupies.
    pub(crate) fn part(&self, hull: &Hull) -> Option<Part> {
        let (near, far) = hull
            .vertices()
            .map(|vertex| self.depth(vertex))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), depth| {
                (low.min(depth), high.max(depth))
            });
        if far <= ON_PLANE_EPSILON {
            return None;
        }
        let straddles = near < -ON_PLANE_EPSILON;
        let points: Vec<DVec3> = match (straddles, self.mode) {
            (false, _) => hull.vertices().collect(),
            (true, Mode::Elevation) => self.beyond_points(hull),
            (true, Mode::Plan | Mode::Section) => self.cut_points(hull),
        };
        let outline = convex_outline(points.into_iter().map(|point| self.flatten(point)));
        if outline.len() < 3 {
            return None;
        }
        Some(if straddles && self.mode != Mode::Elevation {
            Part::Cut(outline)
        } else {
            Part::Beyond(outline)
        })
    }

    /// Where the cut plane meets the solid's edges.
    fn cut_points(&self, hull: &Hull) -> Vec<DVec3> {
        let mut points = Vec::new();
        for (a, b) in edges(hull) {
            let (da, db) = (self.depth(a), self.depth(b));
            if da.abs() <= ON_PLANE_EPSILON {
                points.push(a);
            }
            if let Some(point) = crossing(a, da, b, db) {
                points.push(point);
            }
        }
        points
    }

    /// The vertices of the solid's part beyond the line.
    fn beyond_points(&self, hull: &Hull) -> Vec<DVec3> {
        let mut points = Vec::new();
        for (a, b) in edges(hull) {
            let (da, db) = (self.depth(a), self.depth(b));
            if da >= -ON_PLANE_EPSILON {
                points.push(a);
            }
            if let Some(point) = crossing(a, da, b, db) {
                points.push(point);
            }
        }
        points
    }
}

fn axis_vector(axis: usize) -> DVec3 {
    if axis == 0 { DVec3::X } else { DVec3::Y }
}

/// Every edge of every face polygon; shared edges come twice, which the
/// outline's dedup absorbs.
fn edges(hull: &Hull) -> impl Iterator<Item = (DVec3, DVec3)> + '_ {
    hull.faces.iter().flat_map(|face| {
        let polygon = &face.polygon;
        (0..polygon.len()).map(move |index| (polygon[index], polygon[(index + 1) % polygon.len()]))
    })
}

/// Where the edge `a`–`b` crosses depth zero, strictly between its ends.
fn crossing(a: DVec3, da: f64, b: DVec3, db: f64) -> Option<DVec3> {
    let crosses = (da < -ON_PLANE_EPSILON && db > ON_PLANE_EPSILON)
        || (da > ON_PLANE_EPSILON && db < -ON_PLANE_EPSILON);
    crosses.then(|| a + (b - a) * (da / (da - db)))
}

/// A thousandth of a unit, as descriptors print; `-0` as `0`.
fn snap(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0 + 0.0
}

/// The convex hull of `points` snapped to a thousandth of a unit,
/// counter-clockwise from the lowest-leftmost point (Andrew's monotone
/// chain). Collinear points are dropped.
pub(crate) fn convex_outline(points: impl Iterator<Item = DVec2>) -> Vec<DVec2> {
    let mut points: Vec<DVec2> = points
        .map(|point| DVec2::new(snap(point.x), snap(point.y)))
        .collect();
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let turn = |o: DVec2, a: DVec2, b: DVec2| (a - o).perp_dot(b - o);
    let mut lower: Vec<DVec2> = Vec::new();
    for &point in &points {
        while lower.len() >= 2 && turn(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
        {
            lower.pop();
        }
        lower.push(point);
    }
    let mut upper: Vec<DVec2> = Vec::new();
    for &point in points.iter().rev() {
        while upper.len() >= 2 && turn(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
        {
            upper.pop();
        }
        upper.push(point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}
