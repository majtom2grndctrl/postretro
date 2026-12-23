// See-through brushes as solids in the walkable grid: the floors they bury and
// the spans they block or cut apart. A solid brush buries the floor's geometry;
// a see-through one buries none, so its hull answers here.
// See: context/lib/build_pipeline.md §Navigation bake

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;

use super::mover_footprint::column_span;
use super::{Fragment, STEP_EPS};
use crate::geometry_utils::{clip_winding_to_half_spaces, polygon_area};
use crate::map_data::{BrushPlane, BrushVolume, NavParams};
use crate::partition::Aabb;

/// How far a hull must reach past a column's centre line, or into the height a
/// body needs, to count: one that only touches either blocks nothing.
const CONTACT_EPS_M: f64 = 1.0e-4;

/// How far over a floor to start looking for a hull, clear of a surface the
/// hull itself carries.
const COVERED_PROBE_M: f64 = 1.0e-3;

/// A hull meeting the sweep between two columns by less area than this only
/// touches it.
const MIN_OVERLAP_M2: f64 = 1.0e-9;

/// The brushes of `brushes` that `see_through` flags, in map order.
pub fn see_through_hulls<'a>(
    brushes: &'a [BrushVolume],
    see_through: &[bool],
) -> Vec<&'a BrushVolume> {
    brushes
        .iter()
        .zip(see_through)
        .filter_map(|(brush, &see_through)| see_through.then_some(brush))
        .collect()
}

/// The see-through brushes over the grid being rasterized. No result depends on
/// their order.
pub(super) struct SeeThroughSolid<'a> {
    pub(super) brushes: &'a [&'a BrushVolume],
    pub(super) origin: DVec3,
    pub(super) cell_size: f64,
    pub(super) dim_x: u32,
    pub(super) dim_z: u32,
}

/// Two spans of neighbouring columns a body can step between, each as its
/// column's grid index and its place in that column. The near column is the one
/// at lower x or z.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Link {
    near: (usize, usize),
    far: (usize, usize),
}

impl SeeThroughSolid<'_> {
    /// Drop every floor sample with a hull over the column's centre less than
    /// `reach` above it. A solid brush resting there would have buried it, and
    /// nothing can stand under one that close. Left in, the sample would merge
    /// with the walk surface on the hull's top and sink that column to it.
    pub(super) fn bury_floors(&self, fragments: &mut [Vec<Fragment>], reach: f32) {
        for brush in self.brushes {
            for (x, z) in self.columns_near(&brush.aabb) {
                let centre = self.centre(x, z);
                fragments[self.index(x, z)].retain(|fragment| {
                    let over = f64::from(fragment.max_y) + COVERED_PROBE_M;
                    let near = [over, over + f64::from(reach)];
                    !(fragment.walkable && hull_meets_line(&brush.planes, centre, near))
                });
            }
        }
    }

    /// Drop every walkable span a hull blocks at its column's centre, where a
    /// solid brush would have buried it. Then break each link a hull crosses
    /// between two centres, since a pane can pass between them.
    pub(super) fn drop_blocked_spans(&self, cells: &mut [Vec<f32>], params: &NavParams) {
        for brush in self.brushes {
            for (x, z) in self.columns_near(&brush.aabb) {
                let centre = self.centre(x, z);
                cells[self.index(x, z)]
                    .retain(|&floor| !hull_meets_line(&brush.planes, centre, body(floor, params)));
            }
        }
        self.cut_crossed_links(cells, params);
    }

    /// Break every link a hull crosses by dropping its far span. Regions grow
    /// and join only along these links, so no route passes a hull that parts
    /// every pair of columns it runs between, however thin it is or however it
    /// lies. A hull with no floor past it crosses no link and costs nothing.
    fn cut_crossed_links(&self, cells: &mut [Vec<f32>], params: &NavParams) {
        // A link counts as crossed when hulls meet it a hair to either side, not
        // on its own line: two panes meeting end to end on that line each only
        // touch it, yet close it together, and one ending there leaves it open.
        let mut crossed: BTreeMap<Link, [bool; 2]> = BTreeMap::new();
        for brush in self.brushes {
            let inward: Vec<(DVec3, f64)> = brush
                .planes
                .iter()
                .map(|plane| (-plane.normal, -plane.distance))
                .collect();
            for (near, far) in self.neighbours_near(&brush.aabb) {
                let ends = [self.centre(near.0, near.1), self.centre(far.0, far.1)];
                let aside = (ends[1] - ends[0]).cross(DVec3::Y).normalize() * CONTACT_EPS_M;
                let (near, far) = (self.index(near.0, near.1), self.index(far.0, far.1));
                for (link, floors) in links_between(cells, near, far, params.step_height) {
                    let bodies = floors.map(|floor| body(floor, params));
                    for (side, shift) in [-aside, aside].into_iter().enumerate() {
                        let ends = ends.map(|end| end + shift);
                        if hull_meets_sweep(&brush.aabb, &inward, ends, bodies) {
                            crossed.entry(link).or_default()[side] = true;
                        }
                    }
                }
            }
        }

        let mut dropped = BTreeSet::new();
        for (link, sides) in crossed {
            if sides == [true; 2] && !dropped.contains(&link.near) {
                dropped.insert(link.far);
            }
        }
        // From the last, so the places of a column's other spans hold.
        for (column, place) in dropped.into_iter().rev() {
            cells[column].remove(place);
        }
    }

    /// The columns `bounds` reaches into, or merely touches.
    fn columns_near(&self, bounds: &Aabb) -> impl Iterator<Item = (u32, u32)> + use<> {
        let (min, max) = (bounds.min - self.origin, bounds.max - self.origin);
        let (x0, x1) = column_span(min.x, max.x, self.cell_size, self.dim_x);
        let (z0, z1) = column_span(min.z, max.z, self.cell_size, self.dim_z);
        (z0..z1).flat_map(move |z| (x0..x1).map(move |x| (x, z)))
    }

    /// Each pair of edge-sharing columns `bounds` could lie between the centres
    /// of, the lower first.
    fn neighbours_near(
        &self,
        bounds: &Aabb,
    ) -> impl Iterator<Item = ((u32, u32), (u32, u32))> + use<> {
        let (dim_x, dim_z) = (self.dim_x, self.dim_z);
        let reach = Aabb {
            min: bounds.min - DVec3::new(self.cell_size, 0.0, self.cell_size),
            max: bounds.max,
        };
        self.columns_near(&reach)
            .flat_map(|(x, z)| [((x, z), (x + 1, z)), ((x, z), (x, z + 1))])
            .filter(move |&(_, (x, z))| x < dim_x && z < dim_z)
    }

    /// The centre of column `(x, z)`, at the grid origin's height.
    fn centre(&self, x: u32, z: u32) -> DVec3 {
        let cells = DVec3::new(f64::from(x) + 0.5, 0.0, f64::from(z) + 0.5);
        self.origin + cells * self.cell_size
    }

    fn index(&self, x: u32, z: u32) -> usize {
        z as usize * self.dim_x as usize + x as usize
    }
}

/// The heights a body on `floor` fills above what it can step over.
fn body(floor: f32, params: &NavParams) -> [f64; 2] {
    let floor = f64::from(floor);
    [
        floor + f64::from(params.step_height) + CONTACT_EPS_M,
        floor + f64::from(params.agent_height) - CONTACT_EPS_M,
    ]
}

/// Every link between columns `near` and `far` of `cells`, with its two floors,
/// by the step test the region and portal passes use.
fn links_between(
    cells: &[Vec<f32>],
    near: usize,
    far: usize,
    step: f32,
) -> impl Iterator<Item = (Link, [f32; 2])> {
    let fars = &cells[far];
    cells[near].iter().enumerate().flat_map(move |(i, &a)| {
        fars.iter()
            .enumerate()
            .filter(move |&(_, &b)| (a - b).abs() <= step + STEP_EPS)
            .map(move |(j, &b)| {
                let link = Link {
                    near: (near, i),
                    far: (far, j),
                };
                (link, [a, b])
            })
    })
}

/// Whether the hull inside `planes` holds any of the upright line through
/// `centre` between the heights `low` and `high`.
fn hull_meets_line(planes: &[BrushPlane], centre: DVec3, [low, high]: [f64; 2]) -> bool {
    let (mut low, mut high) = (low, high);
    for plane in planes {
        let level = DVec3::new(centre.x, 0.0, centre.z);
        let room = plane.distance - plane.normal.dot(level) - CONTACT_EPS_M;
        let rise = plane.normal.y;
        if rise.abs() < 1.0e-9 {
            if room <= 0.0 {
                return false;
            }
        } else if rise > 0.0 {
            high = high.min(room / rise);
        } else {
            low = low.max(room / rise);
        }
    }
    !planes.is_empty() && low < high
}

/// Whether a hull, given as its `bounds` and the half-spaces `inward` of its
/// planes, shares area with the upright sweep of a body from one of `ends` to
/// the other, filling the heights `bodies` at each. The sweep slopes with the
/// floor, so neither a ramp nor a ceiling that climbs with it gets in the way.
fn hull_meets_sweep(
    bounds: &Aabb,
    inward: &[(DVec3, f64)],
    ends: [DVec3; 2],
    bodies: [[f64; 2]; 2],
) -> bool {
    let [[low_a, high_a], [low_b, high_b]] = bodies;
    let apart = bounds.max.y <= low_a.min(low_b) || bounds.min.y >= high_a.max(high_b);
    if apart || low_a >= high_a || inward.is_empty() {
        return false;
    }
    let at = |end: DVec3, y: f64| DVec3::new(end.x, y, end.z);
    let sweep = vec![
        at(ends[0], low_a),
        at(ends[1], low_b),
        at(ends[1], high_b),
        at(ends[0], high_a),
    ];
    clip_winding_to_half_spaces(sweep, inward, 0.0)
        .is_some_and(|shared| polygon_area(&shared) > MIN_OVERLAP_M2)
}
