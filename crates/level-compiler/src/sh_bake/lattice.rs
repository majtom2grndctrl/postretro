// The world-fixed probe lattice the SH probe and affinity grids anchor to, and a probe's identity on it.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::cmp::Ordering;

use glam::DVec3;

use crate::affinity_grid::AFFINITY_FACTOR;

/// Smallest probe spacing the lattice divides by, so a zero spacing still
/// lays out a finite grid.
const MIN_SPACING_METERS: f32 = 1.0e-4;

/// A probe's identity: its integer coordinate on the world lattice, the probe
/// at `(coordinate + ½) × spacing` ([`ProbeLattice::position_of`]). A grid
/// that grows, shrinks or shifts keeps every shared probe's coordinate, where
/// its linear index moves.
///
/// Ordered z, then y, then x: within any one grid that is the linear probe
/// order (`x + y·nx + z·nx·ny`), so a sort by coordinate and a sort by index
/// agree, and two grids agree on the order of the probes they share.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ProbeLatticeCoord(pub(crate) [i32; 3]);

impl Ord for ProbeLatticeCoord {
    fn cmp(&self, other: &Self) -> Ordering {
        let [x, y, z] = self.0;
        let [ox, oy, oz] = other.0;
        (z, y, x).cmp(&(oz, oy, ox))
    }
}

impl PartialOrd for ProbeLatticeCoord {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl ProbeLatticeCoord {
    /// The probe's soft-visibility seed index: its coordinate packed 21 bits
    /// per axis (x low, then y, then z), two's complement. Every probe-point
    /// bake seeds from it, never from a linear probe index, so a grid that
    /// grows or shifts moves no probe's noise. Distinct for every coordinate
    /// within 2²⁰ probes of the world origin on each axis.
    pub(crate) fn seed_index(self) -> u64 {
        const AXIS_BITS: u32 = 21;
        const AXIS_MASK: u64 = (1 << AXIS_BITS) - 1;
        let [x, y, z] = self.0.map(|c| u64::from(c as u32) & AXIS_MASK);
        x | (y << AXIS_BITS) | (z << (2 * AXIS_BITS))
    }

    /// The affinity cell holding this probe: its coordinate floor-divided by
    /// [`AFFINITY_FACTOR`] per axis.
    // Per-cell cache keys adopt the cell identity with the per-entry SH deltas.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn affinity_cell(self) -> AffinityCellCoord {
        let factor = AFFINITY_FACTOR as i32;
        AffinityCellCoord(self.0.map(|c| c.div_euclid(factor)))
    }
}

/// An affinity cell's identity: the world-lattice coordinate of its first
/// probe divided by [`AFFINITY_FACTOR`]. Ordered as [`ProbeLatticeCoord`].
// Per-cell cache keys adopt it with the per-entry SH deltas.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AffinityCellCoord(pub(crate) [i32; 3]);

impl Ord for AffinityCellCoord {
    fn cmp(&self, other: &Self) -> Ordering {
        let [x, y, z] = self.0;
        let [ox, oy, oz] = other.0;
        (z, y, x).cmp(&(oz, oy, ox))
    }
}

impl PartialOrd for AffinityCellCoord {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The span of the world lattice one probe grid covers.
///
/// The lattice step is the probe spacing, half a step off the world origin;
/// the grid's first probe snaps down to a multiple of [`AFFINITY_FACTOR`]
/// probes, so the affinity cells it groups are world-fixed too. A probe's
/// position is computed from its coordinate alone, so bounds that grow on any
/// side move no probe and no affinity cell, bit for bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ProbeLattice {
    /// Coordinate of linear probe 0; each component a multiple of
    /// [`AFFINITY_FACTOR`].
    min: [i32; 3],
    dims: [u32; 3],
    spacing: f32,
}

impl ProbeLattice {
    /// The smallest snapped span whose probes cover `[min, max]`: its first
    /// probe at or below `min`, on an affinity-cell boundary, and its last at
    /// or above `max`, per axis.
    pub(crate) fn covering(min: DVec3, max: DVec3, spacing: f32) -> Self {
        let spacing = spacing.max(MIN_SPACING_METERS);
        let half = half_step(spacing);
        let factor = i64::from(AFFINITY_FACTOR);
        let axis = |lo: f64, hi: f64| -> (i32, u32) {
            let first = floor_coord(lo, half, factor) * factor;
            let last = ceil_coord(hi.max(lo), half);
            let count = (last - first + 1).clamp(1, i64::from(u32::MAX)) as u32;
            (saturate_i32(first), count)
        };
        let (x, nx) = axis(min.x, max.x);
        let (y, ny) = axis(min.y, max.y);
        let (z, nz) = axis(min.z, max.z);
        Self {
            min: [x, y, z],
            dims: [nx, ny, nz],
            spacing,
        }
    }

    /// The span of `dims` probes whose first sits at `min`.
    #[cfg(test)]
    pub(crate) fn span(min: [i32; 3], dims: [u32; 3], spacing: f32) -> Self {
        Self { min, dims, spacing }
    }

    /// The lattice covering every vertex in `vertices`, or `None` when there
    /// are none.
    pub(crate) fn covering_vertices<'a>(
        vertices: impl IntoIterator<Item = &'a [f32; 3]>,
        spacing: f32,
    ) -> Option<Self> {
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for v in vertices {
            let p = DVec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
            min = min.min(p);
            max = max.max(p);
        }
        min.x.is_finite().then(|| Self::covering(min, max, spacing))
    }

    /// Probes per axis.
    pub(crate) fn dims(&self) -> [u32; 3] {
        self.dims
    }

    /// Coordinate of linear probe 0.
    pub(crate) fn min_coord(&self) -> [i32; 3] {
        self.min
    }

    /// World position of linear probe 0: the grid origin the format stores.
    pub(crate) fn origin(&self) -> DVec3 {
        self.position_of(ProbeLatticeCoord(self.min))
    }

    pub(crate) fn probe_count(&self) -> usize {
        self.dims.iter().map(|&d| d as usize).product()
    }

    /// The coordinate of linear probe `linear` (x fastest, then y, then z).
    pub(crate) fn coord(&self, linear: usize) -> ProbeLatticeCoord {
        coord_of(self.min, self.dims, linear)
    }

    /// The linear index of `coord`, or `None` when this span does not hold it.
    #[cfg(test)]
    pub(crate) fn linear(&self, coord: ProbeLatticeCoord) -> Option<usize> {
        linear_of(self.min, self.dims, coord)
    }

    /// World position of `coord`.
    pub(crate) fn position_of(&self, coord: ProbeLatticeCoord) -> DVec3 {
        let half = half_step(self.spacing);
        DVec3::from(coord.0.map(|c| lattice_position(i64::from(c), half)))
    }

    /// World position of linear probe `linear`.
    pub(crate) fn position(&self, linear: usize) -> DVec3 {
        self.position_of(self.coord(linear))
    }

    /// Affinity cells per axis: `ceil(dims / AFFINITY_FACTOR)`.
    pub(crate) fn affinity_dims(&self) -> [u32; 3] {
        self.dims.map(|d| d.div_ceil(AFFINITY_FACTOR).max(1))
    }

    /// The identity of linear affinity cell `cell` (x fastest).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn affinity_cell(&self, cell: usize) -> AffinityCellCoord {
        let factor = AFFINITY_FACTOR as i32;
        let first = self.min.map(|c| c / factor);
        AffinityCellCoord(coord_of(first, self.affinity_dims(), cell).0)
    }

    /// Edge of one affinity cell, meters.
    pub(crate) fn affinity_cell_meters(&self) -> f64 {
        f64::from(self.spacing) * f64::from(AFFINITY_FACTOR)
    }

    /// World minimum corner of affinity cell `[x, y, z]` (grid-local).
    pub(crate) fn affinity_cell_min(&self, local: [u32; 3]) -> DVec3 {
        let factor = AFFINITY_FACTOR as i32;
        let coord = std::array::from_fn(|axis| self.min[axis] + local[axis] as i32 * factor);
        self.position_of(ProbeLatticeCoord(coord))
    }

    /// The grid-local affinity cell holding world coordinate `p`, clamped into
    /// the grid per axis. Reads the world cell first, so a point on a cell
    /// boundary resolves the same way whatever the grid's origin.
    pub(crate) fn affinity_cell_clamped(&self, p: DVec3) -> [usize; 3] {
        let half = half_step(self.spacing);
        let dims = self.affinity_dims();
        let factor = i64::from(AFFINITY_FACTOR);
        let axis = |v: f64, axis: usize| -> usize {
            let world = floor_coord(v, half, factor);
            let local = world - i64::from(self.min[axis]) / factor;
            local.clamp(0, i64::from(dims[axis]) - 1) as usize
        };
        [axis(p.x, 0), axis(p.y, 1), axis(p.z, 2)]
    }
}

/// The coordinate of linear probe `linear` in the span starting at `min`.
pub(super) fn coord_of(min: [i32; 3], dims: [u32; 3], linear: usize) -> ProbeLatticeCoord {
    let nx = dims[0] as usize;
    let ny = dims[1] as usize;
    let z = linear / (nx * ny);
    let rem = linear - z * nx * ny;
    let y = rem / nx;
    let x = rem - y * nx;
    ProbeLatticeCoord([min[0] + x as i32, min[1] + y as i32, min[2] + z as i32])
}

/// The linear index of `coord` in the span starting at `min`, or `None`
/// when the span does not hold it.
pub(super) fn linear_of(min: [i32; 3], dims: [u32; 3], coord: ProbeLatticeCoord) -> Option<usize> {
    let mut linear = 0usize;
    let mut stride = 1usize;
    for axis in 0..3 {
        let local = i64::from(coord.0[axis]) - i64::from(min[axis]);
        if !(0..i64::from(dims[axis])).contains(&local) {
            return None;
        }
        linear += local as usize * stride;
        stride *= dims[axis] as usize;
    }
    Some(linear)
}

/// Probe `g` sits at `(2g + PHASE_HALF_STEPS) × spacing / 2`: half a step
/// off the world origin's planes. TrenchBroom faces sit on whole units, a
/// floor top at 0 above all, and at 0.0254 m per unit no whole unit but 0
/// lies on a whole meter short of 127 m, so a lattice through 0 would lay a
/// probe plane on every floor at 0. Half a step off at the 1 m default, a
/// probe plane first meets a whole unit 63.5 m out, then every 127 m. Tests
/// derive probe positions from the lattice, so the phase stays this one
/// constant.
const PHASE_HALF_STEPS: i64 = 1;

/// Coordinates past this many meters saturate: far beyond any map, and
/// short of where an `i64` index or an `f64` product would lose exactness.
const FAR_METERS: f64 = 1.0e12;

fn half_step(spacing: f32) -> f64 {
    f64::from(spacing) * 0.5
}

/// World position of lattice coordinate `g` on one axis. Exact: the
/// integer and the half step each fit an `f64` mantissa with room to spare,
/// so the product carries no rounding and depends on `g` alone.
fn lattice_position(g: i64, half: f64) -> f64 {
    (2 * g + PHASE_HALF_STEPS) as f64 * half
}

fn sanitize(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-FAR_METERS, FAR_METERS)
    }
}

/// The largest `k` whose probe `k × scale` sits at or below `v`. The division
/// only guesses; exact positions decide, so the answer never depends on the
/// division's rounding. A NaN reads as 0; an infinity saturates.
fn floor_coord(v: f64, half: f64, scale: i64) -> i64 {
    let v = sanitize(v);
    let at = |k: i64| lattice_position(k * scale, half);
    let mut k = ((v / half - PHASE_HALF_STEPS as f64) / (2 * scale) as f64).floor() as i64;
    if at(k) > v {
        k -= 1;
    }
    if at(k + 1) <= v {
        k += 1;
    }
    k
}

/// The smallest probe coordinate at or above `v`, read as [`floor_coord`]
/// reads `v`.
fn ceil_coord(v: f64, half: f64) -> i64 {
    let v = sanitize(v);
    let at = |g: i64| lattice_position(g, half);
    let mut g = ((v / half - PHASE_HALF_STEPS as f64) / 2.0).ceil() as i64;
    if at(g) < v {
        g += 1;
    }
    if at(g - 1) >= v {
        g -= 1;
    }
    g
}

fn saturate_i32(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// The probes whose validity differs between a baseline probe set and the
/// current one. A probe absent from a set reads as invalid there, so a
/// probe that bounds growth adds valid is `gained`, and one that leaves the
/// grid valid is `lost`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ValidityDiff {
    /// Valid now, invalid or absent in the baseline: its rays trace fresh.
    pub(crate) gained: Vec<ProbeLatticeCoord>,
    /// Valid in the baseline, invalid or absent now: its records retire.
    pub(crate) lost: Vec<ProbeLatticeCoord>,
}

/// [`ValidityDiff`] of two probe sets, each `(coordinate, valid)` in
/// ascending coordinate order, as a grid lists its probes in linear order
/// ([`ProbeGridLayout::probe_set`](super::ProbeGridLayout::probe_set)).
/// One merge walk; each list ascending.
pub(crate) fn validity_diff(
    baseline: impl IntoIterator<Item = (ProbeLatticeCoord, bool)>,
    current: impl IntoIterator<Item = (ProbeLatticeCoord, bool)>,
) -> ValidityDiff {
    let mut diff = ValidityDiff::default();
    let mut baseline = ascending(baseline.into_iter()).peekable();
    let mut current = ascending(current.into_iter()).peekable();
    loop {
        let order = match (baseline.peek(), current.peek()) {
            (None, None) => break,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some((b, _)), Some((c, _))) => b.cmp(c),
        };
        let (coord, was, now) = match order {
            Ordering::Less => {
                let (coord, was) = baseline.next().expect("peeked");
                (coord, was, false)
            }
            Ordering::Greater => {
                let (coord, now) = current.next().expect("peeked");
                (coord, false, now)
            }
            Ordering::Equal => {
                let (coord, was) = baseline.next().expect("peeked");
                let (_, now) = current.next().expect("peeked");
                (coord, was, now)
            }
        };
        match (was, now) {
            (false, true) => diff.gained.push(coord),
            (true, false) => diff.lost.push(coord),
            _ => {}
        }
    }
    diff
}

/// `probes`, asserting (in debug builds) that it ascends strictly.
fn ascending(
    probes: impl Iterator<Item = (ProbeLatticeCoord, bool)>,
) -> impl Iterator<Item = (ProbeLatticeCoord, bool)> {
    let mut previous: Option<ProbeLatticeCoord> = None;
    probes.inspect(move |&(coord, _)| {
        debug_assert!(
            previous.is_none_or(|p| p < coord),
            "a probe set must list each coordinate once, ascending"
        );
        previous = Some(coord);
    })
}

#[cfg(test)]
#[path = "lattice_tests.rs"]
mod tests;
