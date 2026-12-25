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

/// How far to each side of a line a hull must stand to count as over it, and
/// how far into the space a body needs: one that only touches either blocks
/// nothing. Two that meet on a line stand on both sides of it between them.
const CONTACT_EPS_M: f64 = 1.0e-4;

/// How far over a floor to start looking for a hull, clear of a surface the
/// hull itself carries.
const COVERED_PROBE_M: f64 = 1.0e-3;

/// A hull meeting the sweep between two columns by less area than this only
/// touches it.
const MIN_OVERLAP_M2: f64 = 1.0e-9;

/// A grid column, by x and z.
type Column = (u32, u32);

/// An entry of a column, by its place in the column's list.
type Place = (Column, usize);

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

/// Two spans of neighbouring columns a body can step between, the near one at
/// lower x or z.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Link {
    near: Place,
    far: Place,
}

impl SeeThroughSolid<'_> {
    /// Drop every floor sample with a hull over the column's centre less than
    /// `reach` above it. A solid brush resting there would have buried it, and
    /// nothing can stand under one that close. Left in, the sample would merge
    /// with the walk surface on the hull's top and sink that column to it.
    pub(super) fn bury_floors(&self, fragments: &mut [Vec<Fragment>], reach: f32) {
        let covered = self.covered(fragments, |fragment| {
            let over = f64::from(fragment.max_y) + COVERED_PROBE_M;
            fragment.walkable.then_some([over, over + f64::from(reach)])
        });
        self.remove(fragments, covered);
    }

    /// Drop every walkable span a hull blocks at its column's centre, where a
    /// solid brush would have buried it. Then break each link a hull crosses
    /// between two centres, since a pane can pass between them.
    pub(super) fn drop_blocked_spans(&self, cells: &mut [Vec<f32>], params: &NavParams) {
        let covered = self.covered(cells, |&floor| Some(body(floor, params)));
        self.remove(cells, covered);
        let cut = self.cut_links(cells, params);
        self.remove(cells, cut);
    }

    /// The entries of `columns` with a hull over the column's centre between
    /// the heights `band` gives; it skips an entry with none.
    fn covered<T>(
        &self,
        columns: &[Vec<T>],
        band: impl Fn(&T) -> Option<[f64; 2]>,
    ) -> BTreeSet<Place> {
        let mut sides: BTreeMap<Place, [bool; 4]> = BTreeMap::new();
        for brush in self.brushes {
            for column in self.columns_near(&brush.aabb) {
                let centre = self.centre(column);
                for (place, entry) in columns[self.index(column)].iter().enumerate() {
                    let Some(band) = band(entry) else { continue };
                    for (side, (x, z)) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
                        .into_iter()
                        .enumerate()
                    {
                        let line = centre + DVec3::new(x, 0.0, z) * CONTACT_EPS_M;
                        if hull_meets_line(&brush.planes, line, band) {
                            sides.entry((column, place)).or_default()[side] = true;
                        }
                    }
                }
            }
        }
        on_every_side(sides).collect()
    }

    /// The spans to drop so that no route passes a hull that parts every pair of
    /// columns it runs between, however thin it is or however it lies: the far
    /// span of each link a hull crosses, unless only a corner crosses it (see
    /// [`Self::is_corner`]). Regions grow and join only along links.
    /// A hull with no floor past it crosses no link and costs nothing.
    fn cut_links(&self, cells: &[Vec<f32>], params: &NavParams) -> BTreeSet<Place> {
        let mut sides: BTreeMap<Link, [bool; 2]> = BTreeMap::new();
        for brush in self.brushes {
            let inward: Vec<(DVec3, f64)> = brush
                .planes
                .iter()
                .map(|plane| (-plane.normal, -plane.distance))
                .collect();
            for (near, far) in self.neighbours_near(&brush.aabb) {
                let (from, to) = (self.centre(near), self.centre(far));
                let along = (to - from).normalize() * CONTACT_EPS_M;
                let aside = along.cross(DVec3::Y);
                for near in self.places(cells, near) {
                    for far in self.places(cells, far) {
                        let floors = [near, far].map(|place| self.floor(cells, place));
                        if !steps(floors, params) {
                            continue;
                        }
                        let bodies = floors.map(|floor| body(floor, params));
                        for (side, shift) in [-aside, aside].into_iter().enumerate() {
                            let ends = [from + along + shift, to - along + shift];
                            if hull_meets_sweep(&brush.aabb, &inward, ends, bodies) {
                                sides.entry(Link { near, far }).or_default()[side] = true;
                            }
                        }
                    }
                }
            }
        }

        let crossed: BTreeSet<Link> = on_every_side(sides).collect();
        let mut dropped = BTreeSet::new();
        for link in &crossed {
            if !dropped.contains(&link.near) && !self.is_corner(cells, &crossed, link, params) {
                dropped.insert(link.far);
            }
        }
        dropped
    }

    /// Whether only a corner of a solid pokes across `link`: its two spans are
    /// joined clear of every hull round the block of four columns to one side,
    /// so they lie on one side of any pane, and to the other side there is no
    /// such ring at all. A crossed ring there is how a thin pane's free end
    /// looks, and its link is cut to keep the agent radius off that end. A wall
    /// under about a column thick, or a sharp jamb, can look the same when
    /// turned off the grid, and a doorway in it may lose a column.
    fn is_corner(
        &self,
        cells: &[Vec<f32>],
        crossed: &BTreeSet<Link>,
        link: &Link,
        params: &NavParams,
    ) -> bool {
        let clear = |[one, other]: [Place; 2]| {
            let (near, far) = (one.min(other), one.max(other));
            !crossed.contains(&Link { near, far })
        };
        let linked = |leg: [Place; 2]| steps(leg.map(|place| self.floor(cells, place)), params);
        // `None` with no ring to that side, else whether one is clear.
        let ring = |side: i32| -> Option<bool> {
            let (a, b) = (link.near, link.far);
            let (dx, dz) = if a.0.1 == b.0.1 { (0, side) } else { (side, 0) };
            let beside = |(x, z): Column| {
                let column = (x.checked_add_signed(dx)?, z.checked_add_signed(dz)?);
                (column.0 < self.dim_x && column.1 < self.dim_z).then_some(column)
            };
            let (by_a, by_b) = (beside(a.0)?, beside(b.0)?);
            self.places(cells, by_a)
                .flat_map(|c| self.places(cells, by_b).map(move |d| (c, d)))
                .map(|(c, d)| [[a, c], [c, d], [d, b]])
                .filter(|legs| legs.iter().all(|&leg| linked(leg)))
                .map(|legs| legs.into_iter().all(clear))
                .reduce(|one, other| one || other)
        };
        matches!((ring(-1), ring(1)), (Some(true), None) | (None, Some(true)))
    }

    /// Take `gone` out of `columns`, last first, so the places of a column's
    /// other entries hold.
    fn remove<T>(&self, columns: &mut [Vec<T>], gone: BTreeSet<Place>) {
        for (column, place) in gone.into_iter().rev() {
            columns[self.index(column)].remove(place);
        }
    }

    fn places(&self, cells: &[Vec<f32>], column: Column) -> impl Iterator<Item = Place> + use<> {
        (0..cells[self.index(column)].len()).map(move |place| (column, place))
    }

    fn floor(&self, cells: &[Vec<f32>], (column, place): Place) -> f32 {
        cells[self.index(column)][place]
    }

    /// The columns `bounds` reaches into, or merely touches.
    fn columns_near(&self, bounds: &Aabb) -> impl Iterator<Item = Column> + use<> {
        let (min, max) = (bounds.min - self.origin, bounds.max - self.origin);
        let (x0, x1) = column_span(min.x, max.x, self.cell_size, self.dim_x);
        let (z0, z1) = column_span(min.z, max.z, self.cell_size, self.dim_z);
        (z0..z1).flat_map(move |z| (x0..x1).map(move |x| (x, z)))
    }

    /// Each pair of edge-sharing columns `bounds` could lie between the centres
    /// of, the lower first.
    fn neighbours_near(&self, bounds: &Aabb) -> impl Iterator<Item = (Column, Column)> + use<> {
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
    fn centre(&self, (x, z): Column) -> DVec3 {
        let cells = DVec3::new(f64::from(x) + 0.5, 0.0, f64::from(z) + 0.5);
        self.origin + cells * self.cell_size
    }

    fn index(&self, (x, z): Column) -> usize {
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

/// Whether a body can step between two floors, by the test the region and
/// portal passes use.
fn steps([a, b]: [f32; 2], params: &NavParams) -> bool {
    (a - b).abs() <= params.step_height + STEP_EPS
}

/// The keys hulls stand on every side of.
fn on_every_side<K, const N: usize>(sides: BTreeMap<K, [bool; N]>) -> impl Iterator<Item = K> {
    sides
        .into_iter()
        .filter_map(|(key, sides)| (sides == [true; N]).then_some(key))
}

/// Whether the hull inside `planes` holds any of the upright line through
/// `at` between the heights `low` and `high`.
fn hull_meets_line(planes: &[BrushPlane], at: DVec3, [low, high]: [f64; 2]) -> bool {
    let (mut low, mut high) = (low, high);
    for plane in planes {
        let room = plane.distance - plane.normal.dot(DVec3::new(at.x, 0.0, at.z));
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
