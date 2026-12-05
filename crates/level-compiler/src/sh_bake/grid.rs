// SH probe grid: layout, per-probe positions, and validity.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;

use glam::{DVec3, Vec3};

use super::lattice::{ProbeLattice, ProbeLatticeCoord, coord_of, linear_of};
#[cfg(test)]
use super::{ShBakeCtx, ShConfig};
use crate::geometry::GeometryResult;
use crate::partition::{BspTree, find_leaf_for_point};

/// Geometry-derived layout of the probe grid, independent of lighting. Shared by
/// the whole-volume bake, the direct and scatter bakes and the SH base's
/// cached-volume key, so all resolve the same grid origin/dims, per-probe
/// positions, validity, and `far_sentinel`.
///
/// The grid is a span of the world lattice ([`ProbeLattice`]): `origin` is
/// its first probe, snapped to an affinity-cell boundary at or below the
/// geometry's minimum, and `lattice_min` that probe's lattice coordinate.
/// `probe_positions`/`validity` are indexed by the flat linear probe index
/// (`x + y*nx + z*nx*ny`, x-fastest); a probe's identity across builds is its
/// [`ProbeLatticeCoord`] ([`Self::lattice_coord`]), never that index.
/// `is_empty()` is true when the map has no geometry (the empty-section
/// degradation path).
pub(crate) struct ProbeGridLayout {
    pub(crate) origin: DVec3,
    pub(crate) lattice_min: [i32; 3],
    pub(crate) dims: [u32; 3],
    pub(crate) cell_size: [f32; 3],
    pub(crate) far_sentinel: f32,
    pub(crate) probe_positions: Vec<DVec3>,
    pub(crate) validity: Vec<u8>,
}

impl ProbeGridLayout {
    /// A grid with no probes, as a map with no geometry lays out.
    #[cfg(test)]
    pub(crate) fn no_probes() -> Self {
        Self {
            origin: DVec3::ZERO,
            lattice_min: [0; 3],
            dims: [0, 0, 0],
            cell_size: [1.0; 3],
            far_sentinel: 0.0,
            probe_positions: Vec::new(),
            validity: Vec::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.probe_positions.is_empty()
    }

    pub(crate) fn total_probes(&self) -> usize {
        self.probe_positions.len()
    }

    /// Probe `probe`'s identity: its world-lattice coordinate.
    pub(crate) fn lattice_coord(&self, probe: usize) -> ProbeLatticeCoord {
        coord_of(self.lattice_min, self.dims, probe)
    }

    /// Probe `probe`'s soft-visibility seed index, from its identity
    /// ([`ProbeLatticeCoord::seed_index`]).
    pub(crate) fn probe_seed(&self, probe: usize) -> u64 {
        self.lattice_coord(probe).seed_index()
    }

    /// The linear index of the probe at `coord`, or `None` when this grid
    /// does not hold it.
    pub(crate) fn probe_of(&self, coord: ProbeLatticeCoord) -> Option<usize> {
        linear_of(self.lattice_min, self.dims, coord)
    }

    /// Every probe as `(identity, valid)`, in linear order, which is
    /// ascending coordinate order: the probe set [`validity_diff`] reads.
    ///
    /// [`validity_diff`]: super::validity_diff
    pub(crate) fn probe_set(&self) -> impl Iterator<Item = (ProbeLatticeCoord, bool)> + '_ {
        self.validity
            .iter()
            .enumerate()
            .map(|(probe, &valid)| (self.lattice_coord(probe), valid != 0))
    }
}

/// Build the probe-grid layout from geometry + probe spacing: the grid every
/// whole-volume bake gathers over. A build lays it out once
/// ([`crate::probe_grid::ProbeGrid`]); tests lay out their own.
#[cfg(test)]
pub(crate) fn probe_grid_layout(inputs: &ShBakeCtx<'_>, config: &ShConfig) -> ProbeGridLayout {
    probe_grid_layout_of(
        inputs.geometry,
        inputs.tree,
        inputs.exterior_leaves,
        config.probe_spacing,
    )
}

/// [`probe_grid_layout`] from its inputs alone: the world faces, the BSP
/// tree and exterior leaves that classify each probe, and the spacing. No
/// ray is traced, so the SH working-set gate places the grid before any SH
/// work.
pub(crate) fn probe_grid_layout_of(
    geometry: &GeometryResult,
    tree: &BspTree,
    exterior_leaves: &HashSet<usize>,
    probe_spacing_meters: f32,
) -> ProbeGridLayout {
    #[cfg(test)]
    crate::bake_counters::bump(|counts| counts.probe_grid_layouts += 1);
    let cell_size = [probe_spacing_meters; 3];
    // Sky-miss rays contribute this distance to the depth moments. Cell-relative
    // (4× the full 3D cell diagonal) so it reads as "fully open" at the
    // probe-spacing scale the runtime Chebyshev interpolant operates in.
    let far_sentinel = 4.0 * Vec3::from(cell_size).length();
    let Some(lattice) = probe_lattice(geometry, probe_spacing_meters) else {
        return ProbeGridLayout {
            origin: DVec3::ZERO,
            lattice_min: [0; 3],
            dims: [0, 0, 0],
            cell_size,
            far_sentinel,
            probe_positions: Vec::new(),
            validity: Vec::new(),
        };
    };

    let probe_positions: Vec<DVec3> = (0..lattice.probe_count())
        .map(|i| lattice.position(i))
        .collect();

    let validity: Vec<u8> = probe_positions
        .iter()
        .map(|&p| u8::from(probe_is_valid(tree, exterior_leaves, p)))
        .collect();

    ProbeGridLayout {
        origin: lattice.origin(),
        lattice_min: lattice.min_coord(),
        dims: lattice.dims(),
        cell_size,
        far_sentinel,
        probe_positions,
        validity,
    }
}

/// The probe grid's dimensions alone, as [`probe_grid_layout`] resolves
/// them, without placing or classifying a probe: `[0, 0, 0]` for a map with
/// no geometry. For the SH base working-set gate, which prices the volume
/// before any SH work.
pub(crate) fn probe_grid_dims(geometry: &GeometryResult, probe_spacing: f32) -> [u32; 3] {
    probe_lattice(geometry, probe_spacing).map_or([0, 0, 0], |lattice| lattice.dims())
}

/// The span of the world lattice covering every world vertex, or `None` for
/// a map with no geometry. The affinity grid resolves the same span from the
/// same vertices (`affinity_grid`).
pub(crate) fn probe_lattice(geometry: &GeometryResult, probe_spacing: f32) -> Option<ProbeLattice> {
    ProbeLattice::covering_vertices(
        geometry.geometry.vertices.iter().map(|v| &v.position),
        probe_spacing,
    )
}

/// z-major, then y, then x — matches the format crate's probe iteration order.
pub(super) fn probe_index_to_xyz(linear: usize, dims: [u32; 3]) -> (u32, u32, u32) {
    let nx = dims[0] as usize;
    let ny = dims[1] as usize;
    let z = linear / (nx * ny);
    let rem = linear - z * nx * ny;
    let y = rem / nx;
    let x = rem - y * nx;
    (x as u32, y as u32, z as u32)
}

pub(super) fn probe_is_valid(tree: &BspTree, exterior: &HashSet<usize>, pos: DVec3) -> bool {
    if tree.leaves.is_empty() {
        return true;
    }
    let leaf = find_leaf_for_point(tree, pos);
    if tree.leaves[leaf].is_solid {
        return false;
    }
    // Exterior leaves pour out-of-map radiance into trilinear neighbors — see sub-plan 10 §"Fix D".
    !exterior.contains(&leaf)
}

pub(crate) fn vec3_from(v: DVec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

pub(crate) fn probe_is_valid_pub(tree: &BspTree, exterior: &HashSet<usize>, pos: DVec3) -> bool {
    probe_is_valid(tree, exterior, pos)
}
