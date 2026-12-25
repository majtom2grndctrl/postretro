// Convex hulls that bury no geometry, as solids in the walkable grid: the floors
// and spans they block and the steps between columns they cut. An opaque brush
// buries the floor under it, so the triangles the grid is rasterized from show
// it; a blocking volume or a see-through brush leaves that floor, so it answers
// here. The two are measured differently (see `Faces`), and share the rest.
// See: context/lib/build_pipeline.md §Navigation bake

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;

use super::floor_profile::{FloorRun, floor_between};
use super::mover_footprint::column_span;
use super::{Fragment, STEP_EPS, Triangle};
use crate::geometry_utils::{AROUND, CONTACT_M, clip_winding_to_half_spaces, polygon_area};
use crate::map_data::NavParams;
use crate::partition::Aabb;

/// How far to each side of a line to look for a volume. A hull has to stand on
/// both sides to be over it, and two that meet on it do so between them. Clear of what
/// [`CONTACT_M`] takes off each, unless their seam runs within a few degrees of
/// a direction in [`AROUND`]: a span can then survive inside a solid, cut off
/// from its neighbours by the links the solid crosses.
const BESIDE_M: f64 = 5.0e-4;

/// Where to look round a line for a drawn hull, in [`AROUND`]'s order, so a
/// volume and a drawn hull that meet on a line stand all round it.
const BESIDE_DRAWN: [DVec3; 4] = [
    DVec3::new(CONTACT_M, 0.0, CONTACT_M),
    DVec3::new(-CONTACT_M, 0.0, CONTACT_M),
    DVec3::new(-CONTACT_M, 0.0, -CONTACT_M),
    DVec3::new(CONTACT_M, 0.0, -CONTACT_M),
];

/// How far over a floor to start looking for a hull resting on it, clear of a
/// surface the hull itself carries.
const RESTING_M: f64 = 1.0e-3;

/// A hull meeting a body's sweep by less area than this only touches it.
const MIN_OVERLAP_M2: f64 = 1.0e-9;

/// A convex solid.
pub(super) struct Hull {
    faces: Faces,
    bounds: Aabb,
    /// Half-spaces, facing in: a point `p` is inside when every
    /// `normal.dot(p) >= distance`.
    inward: Vec<(DVec3, f64)>,
}

/// Whether a hull's own faces are among the triangles the grid is rasterized
/// from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Faces {
    /// Its top is floor, so a body steps up on it, and it is in the way only of
    /// what a body cannot step over. That is measured from the straight line
    /// between two floors: the drawn floor between them can be the hull's own
    /// foot, and a body lifted onto it would step over the rest.
    Drawn,
    /// Nothing stands on it, so it is in the way from the feet up, all along
    /// the drawn floor. It is [`CONTACT_M`] smaller on every side than it was
    /// given: one flush with the floor, or with the drawn step it is tucked
    /// into, is in no body's way.
    Undrawn,
}

impl Hull {
    /// From bounds and outward planes.
    pub(super) fn new(
        faces: Faces,
        bounds: Aabb,
        planes: impl Iterator<Item = (DVec3, f64)>,
    ) -> Self {
        let shrink = match faces {
            Faces::Drawn => 0.0,
            Faces::Undrawn => CONTACT_M,
        };
        Self {
            faces,
            bounds,
            inward: planes
                .map(|(normal, distance)| (-normal, shrink - distance))
                .collect(),
        }
    }

    pub(super) fn is_near(&self, min: DVec3, max: DVec3) -> bool {
        self.bounds.min.cmple(max).all() && self.bounds.max.cmpge(min).all()
    }

    /// The part of a body the hull is in the way of.
    fn blocks(&self, params: &NavParams) -> BodyBand {
        let height = f64::from(params.agent_height);
        match self.faces {
            Faces::Drawn => BodyBand {
                bottom: f64::from(params.step_height) + CONTACT_M,
                top: height - CONTACT_M,
            },
            Faces::Undrawn => BodyBand {
                bottom: 0.0,
                top: height,
            },
        }
    }

    /// Where a body on `footing` stands, for this hull.
    fn stand(&self, footing: Footing) -> f64 {
        f64::from(match self.faces {
            Faces::Drawn => footing.floor,
            Faces::Undrawn => footing.feet,
        })
    }

    /// The points round an upright line the hull must hold to be over it.
    fn probes(&self) -> [DVec3; 4] {
        match self.faces {
            Faces::Drawn => BESIDE_DRAWN,
            Faces::Undrawn => AROUND.map(|aside| aside * BESIDE_M),
        }
    }

    /// Whether the hull holds any of the upright line through `at` between two
    /// heights.
    fn meets_line(&self, at: DVec3, [mut low, mut high]: [f64; 2]) -> bool {
        for &(normal, distance) in &self.inward {
            let short = distance - normal.dot(DVec3::new(at.x, 0.0, at.z));
            if normal.y.abs() < 1.0e-9 {
                if short >= 0.0 {
                    return false;
                }
            } else if normal.y > 0.0 {
                low = low.max(short / normal.y);
            } else {
                high = high.min(short / normal.y);
            }
        }
        !self.inward.is_empty() && low < high
    }

    /// Whether the hull reaches into the space a body fills walking `run`.
    fn meets_sweep(&self, [start, end]: FloorRun, body: BodyBand) -> bool {
        let low = start.y.min(end.y) + body.bottom;
        let high = start.y.max(end.y) + body.top;
        let apart = self.bounds.max.y <= low || self.bounds.min.y >= high;
        if apart || self.inward.is_empty() || body.bottom >= body.top {
            return false;
        }
        let sweep = vec![
            start + DVec3::Y * body.bottom,
            end + DVec3::Y * body.bottom,
            end + DVec3::Y * body.top,
            start + DVec3::Y * body.top,
        ];
        clip_winding_to_half_spaces(sweep, &self.inward, 0.0)
            .is_some_and(|shared| polygon_area(&shared) > MIN_OVERLAP_M2)
    }
}

/// Heights over a body's feet.
#[derive(Clone, Copy)]
struct BodyBand {
    bottom: f64,
    top: f64,
}

/// One walkable span while hulls are taken out of the grid.
#[derive(Debug, Clone, Copy)]
pub(super) struct Footing {
    /// The span's recorded floor, which steps are measured between.
    pub(super) floor: f32,
    /// Where a body's feet are. Higher than `floor` where a low slab merged
    /// with the ground under it.
    pub(super) feet: f32,
}

/// Whether `hulls` between them cross the walk from `from` to `to` over the
/// drawn floor of `triangles`.
pub(super) fn hulls_cross_walk(
    hulls: &[&Hull],
    triangles: &[&Triangle],
    [from, to]: [DVec3; 2],
    params: &NavParams,
) -> bool {
    !hulls.is_empty()
        && beside(from, to).into_iter().all(|[from, to]| {
            let runs = floor_between(triangles.iter().copied(), from, to, params);
            hulls.iter().any(|hull| {
                let body = hull.blocks(params);
                runs.iter().any(|&run| hull.meets_sweep(run, body))
            })
        })
}

/// The line from `from` to `to`, a hair to each side.
fn beside(from: DVec3, to: DVec3) -> [[DVec3; 2]; 2] {
    let aside = DVec3::new(from.z - to.z, 0.0, to.x - from.x).normalize_or_zero() * BESIDE_M;
    [[from - aside, to - aside], [from + aside, to + aside]]
}

/// The straight walk between two floors, a hair to each side in the order of
/// [`beside`], and a hair short of both columns' centres.
fn beside_drawn([from, to]: [DVec3; 2]) -> [FloorRun; 2] {
    let along = DVec3::new(to.x - from.x, 0.0, to.z - from.z).normalize() * CONTACT_M;
    let aside = along.cross(DVec3::Y);
    [-aside, aside].map(|aside| [from + along + aside, to - along + aside])
}

/// A grid column, by x and z.
type Column = (u32, u32);

/// An entry of a column, by its place in the column's list.
type Place = (Column, usize);

type HullIndices = BTreeSet<usize>;

/// The floors taken out for lying in or under hulls, each with those hulls.
pub(super) type Solid = BTreeMap<Column, Vec<(f32, HullIndices)>>;

/// Two spans of neighbouring columns a body can step between, the near one at
/// lower x or z.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Link {
    near: Place,
    far: Place,
}

/// The grid being rasterized, and the hulls over it. No result depends on the
/// hulls' order.
pub(super) struct HullSolid<'a> {
    pub(super) hulls: &'a [Hull],
    pub(super) triangles: &'a [Triangle],
    pub(super) origin: DVec3,
    pub(super) cell_size: f64,
    pub(super) dim_x: u32,
    pub(super) dim_z: u32,
    pub(super) params: &'a NavParams,
}

impl HullSolid<'_> {
    /// Drop every floor sample with a drawn hull over its column's centre less
    /// than `reach` above it. An opaque brush resting there would have buried it,
    /// and nothing can stand under one that close. Left in, the sample would
    /// merge with the walk surface on the hull's top and sink that column to it.
    pub(super) fn bury_floors(&self, fragments: &mut [Vec<Fragment>], reach: f32) -> Solid {
        let covered = self.covered(fragments, |hull, fragment| {
            let over = f64::from(fragment.max_y) + RESTING_M;
            (hull.faces == Faces::Drawn && fragment.walkable)
                .then_some([over, over + f64::from(reach)])
        });
        let mut solid = Solid::new();
        self.take(fragments, covered, &mut solid, |fragment| fragment.max_y);
        solid
    }

    /// Drop every span a hull blocks at its column's centre, where an opaque
    /// brush would have left no floor. Then break each link a hull crosses between
    /// two centres, since a thin one can pass between them. `solid` holds the
    /// floors already buried.
    pub(super) fn drop_blocked_spans(&self, cells: &mut [Vec<Footing>], mut solid: Solid) {
        if self.hulls.is_empty() {
            return;
        }
        let covered = self.covered(cells, |hull, footing| {
            let stand = hull.stand(*footing);
            let body = hull.blocks(self.params);
            Some([stand + body.bottom, stand + body.top])
        });
        self.take(cells, covered, &mut solid, |footing| footing.floor);
        let cut = self.cut_links(cells, &solid);
        self.remove(cells, cut);
    }

    /// The entries of `columns` with hulls over the column's centre between the
    /// heights `band` gives for each, with those hulls. A hull it gives none for
    /// is not over the entry.
    fn covered<T>(
        &self,
        columns: &[Vec<T>],
        band: impl Fn(&Hull, &T) -> Option<[f64; 2]>,
    ) -> BTreeMap<Place, HullIndices> {
        let mut around: BTreeMap<Place, Met<4>> = BTreeMap::new();
        for (index, hull) in self.hulls.iter().enumerate() {
            let probes = hull.probes();
            for column in self.columns_near(&hull.bounds) {
                let centre = self.centre(column);
                for (place, entry) in columns[self.index(column)].iter().enumerate() {
                    let Some(band) = band(hull, entry) else {
                        continue;
                    };
                    for (side, aside) in probes.into_iter().enumerate() {
                        if hull.meets_line(centre + aside, band) {
                            let met = around.entry((column, place)).or_default();
                            met.meet(side, index);
                        }
                    }
                }
            }
        }
        met_on_every_side(around)
    }

    /// Take the `covered` entries out of `columns`, and their heights into
    /// `solid`.
    fn take<T>(
        &self,
        columns: &mut [Vec<T>],
        covered: BTreeMap<Place, HullIndices>,
        solid: &mut Solid,
        height: impl Fn(&T) -> f32,
    ) {
        let gone = covered.keys().copied().collect();
        for ((column, place), hulls) in covered {
            let floor = height(&columns[self.index(column)][place]);
            solid.entry(column).or_default().push((floor, hulls));
        }
        self.remove(columns, gone);
    }

    /// The spans to drop so that no route passes a hull that parts every pair of
    /// columns it runs between, however thin it is or however it lies: the far
    /// span of each link a hull crosses, unless only a corner crosses it (see
    /// [`Self::is_corner`]). Regions grow and join only along links.
    /// A hull with no floor past it crosses no link and costs nothing.
    fn cut_links(&self, cells: &[Vec<Footing>], solid: &Solid) -> BTreeSet<Place> {
        let floors = self.floors_near_volumes();
        let mut walks: BTreeMap<Link, [Vec<FloorRun>; 2]> = BTreeMap::new();
        let mut sides: BTreeMap<Link, Met<2>> = BTreeMap::new();
        for (index, hull) in self.hulls.iter().enumerate() {
            let body = hull.blocks(self.params);
            for (near, far) in self.neighbours_near(&hull.bounds) {
                for link in self.links(cells, near, far) {
                    let ends = [link.near, link.far].map(|place| self.end(cells, place, hull));
                    if !self.shares_heights(hull, ends) {
                        continue;
                    }
                    if hull.faces == Faces::Drawn {
                        for (side, run) in beside_drawn(ends).into_iter().enumerate() {
                            if hull.meets_sweep(run, body) {
                                sides.entry(link).or_default().meet(side, index);
                            }
                        }
                        continue;
                    }
                    let runs = walks.entry(link).or_insert_with(|| {
                        beside(ends[0], ends[1]).map(|[from, to]| {
                            let under = [near, far]
                                .into_iter()
                                .filter_map(|column| floors.get(&column))
                                .flatten()
                                .copied();
                            floor_between(under, from, to, self.params)
                        })
                    });
                    for (side, runs) in runs.iter().enumerate() {
                        if runs.iter().any(|&run| hull.meets_sweep(run, body)) {
                            sides.entry(link).or_default().meet(side, index);
                        }
                    }
                }
            }
        }

        let crossed = met_on_every_side(sides);
        let mut dropped = BTreeSet::new();
        for link in crossed.keys() {
            if !dropped.contains(&link.near) && !self.is_corner(cells, solid, &crossed, link) {
                dropped.insert(link.far);
            }
        }
        dropped
    }

    /// Whether only a corner of a solid pokes across `link`: its two spans are
    /// joined clear of every hull round the block of four columns to one side, so
    /// they lie on one side of any wall, and to the other side there is no such
    /// ring at all. A volume must also have taken the floor that ring needs
    /// itself. Two things look alike and are cut, to
    /// keep the agent radius off them. Past a thin wall's free end the ring is
    /// there but crossed. Past a thin stub's foot the floor was never there, or
    /// went under another hull. The grid is coarser than the difference. A wall
    /// that is turned off the grid, and thin, sharp or built in layers, can lose a
    /// doorway a column. A stub leaning into the wall behind it can go uncut.
    fn is_corner(
        &self,
        cells: &[Vec<Footing>],
        solid: &Solid,
        crossed: &BTreeMap<Link, HullIndices>,
        link: &Link,
    ) -> bool {
        let clear = |[one, other]: [Place; 2]| {
            let (near, far) = (one.min(other), one.max(other));
            !crossed.contains_key(&Link { near, far })
        };
        let (a, b) = (link.near, link.far);
        let beside = |(x, z): Column, side: i32| {
            let (dx, dz) = if a.0.1 == b.0.1 { (0, side) } else { (side, 0) };
            let column = (x.checked_add_signed(dx)?, z.checked_add_signed(dz)?);
            (column.0 < self.dim_x && column.1 < self.dim_z).then_some(column)
        };
        // `None` with no ring to that side, else whether one is clear.
        let ring = |side: i32| -> Option<bool> {
            let (by_a, by_b) = (beside(a.0, side)?, beside(b.0, side)?);
            self.places(cells, by_a)
                .flat_map(|c| self.places(cells, by_b).map(move |d| (c, d)))
                .map(|(c, d)| [[a, c], [c, d], [d, b]])
                .filter(|legs| legs.iter().all(|&leg| self.steps(cells, leg)))
                .map(|legs| legs.into_iter().all(clear))
                .reduce(|one, other| one || other)
        };
        let hulls = &crossed[link];
        let drawn = |&hull: &usize| self.hulls[hull].faces == Faces::Drawn;
        let is_solid = |side: i32| {
            hulls.iter().all(drawn)
                || [a, b].into_iter().any(|(column, place)| {
                    let floor = cells[self.index(column)][place].floor;
                    beside(column, side)
                        .and_then(|column| solid.get(&column))
                        .is_some_and(|floors| {
                            floors.iter().any(|(gone, taken_by)| {
                                self.is_step(*gone, floor) && !taken_by.is_disjoint(hulls)
                            })
                        })
                })
        };
        match (ring(-1), ring(1)) {
            (Some(true), None) => is_solid(1),
            (None, Some(true)) => is_solid(-1),
            _ => false,
        }
    }

    /// The links between two neighbouring columns, the lower first.
    fn links(
        &self,
        cells: &[Vec<Footing>],
        near: Column,
        far: Column,
    ) -> impl Iterator<Item = Link> {
        self.places(cells, near)
            .flat_map(move |near| self.places(cells, far).map(move |far| Link { near, far }))
            .filter(move |link| self.steps(cells, [link.near, link.far]))
    }

    /// Whether a body can step between two spans, by the test the region and
    /// portal passes use.
    fn steps(&self, cells: &[Vec<Footing>], ends: [Place; 2]) -> bool {
        let [a, b] = ends.map(|(column, place)| cells[self.index(column)][place].floor);
        self.is_step(a, b)
    }

    fn is_step(&self, a: f32, b: f32) -> bool {
        (a - b).abs() <= self.params.step_height + STEP_EPS
    }

    /// Whether `hull` lies at any height a body between `ends` can fill. Its
    /// feet can rise a step over the lower end on the way.
    fn shares_heights(&self, hull: &Hull, ends: [DVec3; 2]) -> bool {
        let low = ends[0].y.min(ends[1].y);
        let high = ends[0]
            .y
            .max(ends[1].y)
            .max(low + f64::from(self.params.step_height));
        let slack = 4.0 * f64::from(STEP_EPS);
        let body = hull.blocks(self.params);
        hull.bounds.max.y > low - slack + body.bottom && hull.bounds.min.y < high + slack + body.top
    }

    /// The triangles over each column a link near a volume runs through.
    fn floors_near_volumes(&self) -> BTreeMap<Column, Vec<&Triangle>> {
        let mut floors: BTreeMap<Column, Vec<&Triangle>> = self
            .hulls
            .iter()
            .filter(|hull| hull.faces == Faces::Undrawn)
            .flat_map(|hull| self.neighbours_near(&hull.bounds))
            .flat_map(|(near, far)| [near, far])
            .map(|column| (column, Vec::new()))
            .collect();
        for triangle in self.triangles {
            let facing = (triangle.b - triangle.a).cross(triangle.c - triangle.a);
            if facing.y <= 0.0 {
                continue;
            }
            let bounds = Aabb {
                min: triangle.a.min(triangle.b).min(triangle.c).as_dvec3() - BESIDE_M,
                max: triangle.a.max(triangle.b).max(triangle.c).as_dvec3() + BESIDE_M,
            };
            for column in self.columns_near(&bounds) {
                if let Some(over) = floors.get_mut(&column) {
                    over.push(triangle);
                }
            }
        }
        floors
    }

    /// Take `gone` out of `columns`, last first, so the places of a column's
    /// other entries hold.
    fn remove<T>(&self, columns: &mut [Vec<T>], gone: BTreeSet<Place>) {
        for (column, place) in gone.into_iter().rev() {
            columns[self.index(column)].remove(place);
        }
    }

    fn places(
        &self,
        cells: &[Vec<Footing>],
        column: Column,
    ) -> impl Iterator<Item = Place> + use<> {
        (0..cells[self.index(column)].len()).map(move |place| (column, place))
    }

    /// Where a body stands on a span, for `hull`, at its column's centre.
    fn end(&self, cells: &[Vec<Footing>], (column, place): Place, hull: &Hull) -> DVec3 {
        let mut at = self.centre(column);
        at.y = hull.stand(cells[self.index(column)][place]);
        at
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

    /// The centre of a column, at height zero.
    fn centre(&self, (x, z): Column) -> DVec3 {
        let cells = DVec3::new(f64::from(x) + 0.5, 0.0, f64::from(z) + 0.5);
        DVec3::new(self.origin.x, 0.0, self.origin.z) + cells * self.cell_size
    }

    fn index(&self, (x, z): Column) -> usize {
        z as usize * self.dim_x as usize + x as usize
    }
}

/// The hulls that meet a place or a link, and to which sides of it.
struct Met<const N: usize> {
    sides: [bool; N],
    hulls: HullIndices,
}

impl<const N: usize> Default for Met<N> {
    fn default() -> Self {
        Self {
            sides: [false; N],
            hulls: HullIndices::new(),
        }
    }
}

impl<const N: usize> Met<N> {
    fn meet(&mut self, side: usize, hull: usize) {
        self.sides[side] = true;
        self.hulls.insert(hull);
    }
}

/// The keys hulls stand on every side of, with those hulls.
fn met_on_every_side<K: Ord, const N: usize>(met: BTreeMap<K, Met<N>>) -> BTreeMap<K, HullIndices> {
    met.into_iter()
        .filter(|(_, met)| met.sides == [true; N])
        .map(|(key, met)| (key, met.hulls))
        .collect()
}
