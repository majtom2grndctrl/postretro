//! Sampled potentially-visible sets per camera cell.
//!
//! The CellResidencySet bake's visible-set input; the test-only
//! `lightmap_residency_dry_run` measures the same sets.
//!
//! The engine bakes no PVS (id 14 is retired): the runtime walks portals from
//! the eye every frame. This samples that same walk
//! (`postretro_visibility::determine_visible_cells`) from a lattice of eye
//! points inside the cell, six cube faces per point, and unions what it
//! reaches. The walk's visible set is a conservative superset of true
//! visibility per projection, and how far it over-includes depends on FOV,
//! aspect and view direction (`rendering_pipeline.md` §2). A sampled set is
//! therefore neither a bound on true visibility nor FOV-independent: it is
//! what these cube faces reach from these eye points, and a runtime view at
//! another projection or pose can draw cells it lacks.
//!
//! The lattice spans the cell volume, a free-fly camera anywhere in the cell,
//! not a standing player's eye: 10–90% of the AABB on every axis, ceiling
//! bands included. A cell with no accepted eye point keeps the set {cell}
//! alone.
//!
//! See: context/lib/rendering_pipeline.md §2

use glam::Vec3;
use postretro_level_loader::LevelWorld;
use postretro_visibility::{
    PortalWalkScratch, TimingGate, VisibilityPath, VisibleCells, determine_visible_cells,
    portal_traverse,
};
use rayon::prelude::*;

use postretro_level_format::cells::CellsSection;
use postretro_level_format::portals::PortalsSection;

use super::walk_memo::{WalkMemo, walk_dependencies};
use crate::bake_control::BakeControl;
use crate::reporter::UnitKind;

/// Eye-point lattice per axis, as fractions of the cell AABB. Inset from the
/// faces so a point on a shared boundary doesn't locate into the neighbour.
pub(crate) const LATTICE_FRACTIONS: [f32; 3] = [0.1, 0.5, 0.9];
pub(crate) const LATTICE_STEPS: usize = LATTICE_FRACTIONS.len();
/// Lattice points per cell: every combination of `LATTICE_FRACTIONS`.
pub(crate) const LATTICE_POINTS: usize = LATTICE_STEPS * LATTICE_STEPS * LATTICE_STEPS;
/// A lattice point outside its cell (a cell's AABB is not the cell) retries
/// at these fractions of its offset from the centroid.
const INSET_SCALES: [f32; 2] = [0.5, 0.25];
/// 90° per cube face plus 2° either side, so cells on a face seam are inside
/// both neighbouring frusta rather than clipped by both.
pub(crate) const CUBE_FACE_FOV_DEGREES: f32 = 94.0;
/// Must match `MAX_FOV_DEG` in `crates/postretro/src/camera.rs`; the test-only
/// dry-run report states it as the widest runtime camera.
#[cfg(test)]
pub(crate) const RUNTIME_MAX_FOV_DEGREES: f32 = 130.0;
/// Must match `NEAR` / `FAR` in `crates/postretro/src/camera.rs`: the engine
/// has no draw distance past the far plane.
pub(crate) const NEAR: f32 = 0.1;
pub(crate) const FAR: f32 = 4096.0;

/// View direction and up vector of each cube face; +Y is world up.
const CUBE_FACES: [(Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::Y),
    (Vec3::NEG_X, Vec3::Y),
    (Vec3::Z, Vec3::Y),
    (Vec3::NEG_Z, Vec3::Y),
    (Vec3::Y, Vec3::Z),
    (Vec3::NEG_Y, Vec3::Z),
];

/// Which lattice subset a PVS unions over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleDensity {
    /// Centroid plus the 8 inset corners.
    Sparse,
    /// The full inset lattice, a superset of `Sparse`. Only tests name it; the
    /// bake reads `SampledPvs::dense` directly.
    #[cfg_attr(not(test), allow(dead_code))]
    Dense,
}

impl SampleDensity {
    fn includes(self, lattice: [usize; 3]) -> bool {
        let centre = LATTICE_STEPS / 2;
        match self {
            SampleDensity::Dense => true,
            SampleDensity::Sparse => {
                lattice == [centre; 3]
                    || lattice
                        .iter()
                        .all(|&axis| axis == 0 || axis == LATTICE_STEPS - 1)
            }
        }
    }
}

/// Where eye points landed and how the walks from them ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SamplingStats {
    pub candidates: usize,
    /// Lattice points the cell locator placed in their own cell.
    pub in_cell: usize,
    /// Lattice points that landed after moving toward the centroid.
    pub inset: usize,
    /// Lattice points no inset brought into the cell; never walked.
    pub rejected: usize,
    /// Where each lattice point that missed its cell first located.
    pub missed_into_solid: usize,
    pub missed_into_exterior: usize,
    pub missed_into_other_cell: usize,
    /// Camera cells with no accepted eye point: their PVS is the cell alone.
    pub cells_without_eye: usize,
    pub walks: usize,
    /// Walks that hit the portal walk's step cap. The runtime would draw a
    /// frustum-culled fallback; the sample keeps the capped walk's partial
    /// reach instead.
    pub step_limit_walks: usize,
    /// Walks the runtime answered with any other frustum-all fallback
    /// (solid, exterior, no portals). Their cells are not added.
    pub frustum_all_walks: usize,
}

impl SamplingStats {
    fn add(&mut self, other: &SamplingStats) {
        self.candidates += other.candidates;
        self.in_cell += other.in_cell;
        self.inset += other.inset;
        self.rejected += other.rejected;
        self.missed_into_solid += other.missed_into_solid;
        self.missed_into_exterior += other.missed_into_exterior;
        self.missed_into_other_cell += other.missed_into_other_cell;
        self.cells_without_eye += other.cells_without_eye;
        self.walks += other.walks;
        self.step_limit_walks += other.step_limit_walks;
        self.frustum_all_walks += other.frustum_all_walks;
    }
}

/// Sampled PVS of every camera cell at both densities: the test-only dry
/// run's sets. The bake samples through [`sample_dense_memoized`].
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SampledPvs {
    /// Indexed by cell id; ascending drawable cells plus the cell itself.
    /// Empty for cells that are not camera cells. The sparse sets feed the
    /// dry run's density convergence check.
    pub sparse: Vec<Vec<u32>>,
    pub dense: Vec<Vec<u32>>,
    pub stats: SamplingStats,
}

/// Sample every camera cell in parallel, one governor permit and one progress
/// unit per camera cell.
#[cfg(test)]
pub(crate) fn sample_pvs(
    world: &LevelWorld,
    camera_cells: &[u32],
    control: &BakeControl,
) -> SampledPvs {
    let samples: Vec<CellSample> = camera_cells
        .par_iter()
        .map_init(PortalWalkScratch::new, |scratch, &cell| {
            let _permit = control.governor().enter();
            let sample = sample_cell(world, cell, scratch);
            control.advance_fresh(1);
            sample
        })
        .collect();
    let mut result = SampledPvs {
        sparse: vec![Vec::new(); world.cell_count()],
        dense: vec![Vec::new(); world.cell_count()],
        stats: SamplingStats::default(),
    };
    for (&cell, sample) in camera_cells.iter().zip(samples) {
        result.stats.add(&sample.stats);
        result.sparse[cell as usize] = sample.sparse;
        result.dense[cell as usize] = sample.dense;
    }
    result
}

/// The bake's sampled sets, with how many camera cells the walk memo
/// served.
pub(crate) struct MemoizedPvs {
    /// Indexed by cell id: per camera cell, its ascending drawable sampled
    /// cells plus itself; empty for other cells.
    pub dense: Vec<Vec<u32>>,
    pub stats: SamplingStats,
    /// Camera cells whose walk entry served: they walked nothing.
    pub served: usize,
    /// The cells each camera cell's walks read, summed over camera cells:
    /// how wide a typical walk's dependency set is. Zero without a memo.
    pub dependency_cells: usize,
    /// Each camera cell's walk entry key input, served or filed, in camera
    /// order; empty without a memo.
    pub entry_keys: Vec<[u8; 32]>,
}

/// Every camera cell's dense sampled set, each camera cell first offered to `memo`:
/// a cell its memo serves walks nothing, and every other cell walks and
/// files its entry with the cells its walks read. One governor permit and
/// one progress unit per camera cell either way. Eye points are located
/// every build: they read the locator, which no entry keys.
pub(crate) fn sample_dense_memoized(
    world: &LevelWorld,
    sections: (&CellsSection, &PortalsSection),
    camera_cells: &[u32],
    memo: Option<&WalkMemo<'_>>,
    control: &BakeControl,
) -> MemoizedPvs {
    let (cells, portals) = sections;
    let samples: Vec<CameraSample> = camera_cells
        .par_iter()
        .map_init(PortalWalkScratch::new, |scratch, &cell| {
            let _permit = control.governor().enter();
            let mut stats = SamplingStats::default();
            let eyes = eye_points(world, cell, &mut stats);
            let served = memo.and_then(|memo| memo.lookup(cell, &eyes));
            let sample = match served {
                Some(served) => {
                    stats.cells_without_eye = usize::from(eyes.is_empty());
                    stats.walks += eyes.len() * CUBE_FACES.len();
                    stats.step_limit_walks += served.step_limit_walks as usize;
                    stats.frustum_all_walks += served.frustum_all_walks as usize;
                    (
                        served.visible,
                        stats,
                        true,
                        served.dependency_cells,
                        Some(served.key_input),
                    )
                }
                None => {
                    let mut reached = memo.map(|_| vec![false; world.cell_count()]);
                    let sample =
                        walk_cell(world, cell, &eyes, stats, scratch, reached.as_deref_mut());
                    let (mut dependency_cells, mut key_input) = (0, None);
                    if let (Some(memo), Some(reached)) = (memo, reached) {
                        let reached: Vec<u32> = reached
                            .iter()
                            .enumerate()
                            .filter(|&(_, &hit)| hit)
                            .map(|(index, _)| index as u32)
                            .collect();
                        let deps = walk_dependencies(cells, portals, cell, &reached);
                        dependency_cells = deps.len();
                        key_input = memo.store(
                            cell,
                            &eyes,
                            &deps,
                            &sample.dense,
                            sample.stats.step_limit_walks as u32,
                            sample.stats.frustum_all_walks as u32,
                        );
                    }
                    (
                        sample.dense,
                        sample.stats,
                        false,
                        dependency_cells,
                        key_input,
                    )
                }
            };
            // A served camera cell walked nothing.
            let kind = if sample.2 {
                UnitKind::Cached
            } else {
                UnitKind::Fresh
            };
            control.advance(kind, 1);
            sample
        })
        .collect();
    let mut result = MemoizedPvs {
        dense: vec![Vec::new(); world.cell_count()],
        stats: SamplingStats::default(),
        served: 0,
        dependency_cells: 0,
        entry_keys: Vec::new(),
    };
    for (&cell, (dense, stats, served, dependency_cells, key_input)) in
        camera_cells.iter().zip(samples)
    {
        result.stats.add(&stats);
        result.dense[cell as usize] = dense;
        result.served += usize::from(served);
        result.dependency_cells += dependency_cells;
        result.entry_keys.extend(key_input);
    }
    result
}

/// The cells `camera`'s sampled walks read ([`walk_dependencies`]), walked
/// afresh: the oracle the walk memo's tests hold its entries against.
#[cfg(test)]
pub(crate) fn camera_dependencies(
    world: &LevelWorld,
    sections: (&CellsSection, &PortalsSection),
    camera: u32,
) -> Vec<u32> {
    let mut stats = SamplingStats::default();
    let eyes = eye_points(world, camera, &mut stats);
    let mut reached = vec![false; world.cell_count()];
    walk_cell(
        world,
        camera,
        &eyes,
        stats,
        &mut PortalWalkScratch::new(),
        Some(&mut reached),
    );
    let reached: Vec<u32> = (0..reached.len() as u32)
        .filter(|&cell| reached[cell as usize])
        .collect();
    walk_dependencies(sections.0, sections.1, camera, &reached)
}

/// Per camera cell: its dense set, its stats, whether its entry served, how
/// many cells its walks read, and its entry's key input.
type CameraSample = (Vec<u32>, SamplingStats, bool, usize, Option<[u8; 32]>);

struct CellSample {
    /// Only the test-only [`sample_pvs`] reads it.
    #[cfg_attr(not(test), allow(dead_code))]
    sparse: Vec<u32>,
    dense: Vec<u32>,
    stats: SamplingStats,
}

#[cfg(test)]
fn sample_cell(world: &LevelWorld, cell: u32, scratch: &mut PortalWalkScratch) -> CellSample {
    let mut stats = SamplingStats::default();
    let eyes = eye_points(world, cell, &mut stats);
    walk_cell(world, cell, &eyes, stats, scratch, None)
}

/// Sample `cell` from its accepted eye points `eyes`, adding to `stats`
/// (which already counts how the eye points landed). `reached`, when given,
/// gathers every cell any walk reached, drawable or not.
fn walk_cell(
    world: &LevelWorld,
    cell: u32,
    eyes: &[([usize; 3], Vec3)],
    mut stats: SamplingStats,
    scratch: &mut PortalWalkScratch,
    mut reached: Option<&mut [bool]>,
) -> CellSample {
    let mut sparse = vec![false; world.cell_count()];
    let mut dense = vec![false; world.cell_count()];
    let mut point_visible = vec![false; world.cell_count()];
    let mut walked_any = false;
    for &(lattice, eye) in eyes {
        walked_any = true;
        point_visible.fill(false);
        walk_cube_faces(
            world,
            cell,
            eye,
            scratch,
            &mut point_visible,
            reached.as_deref_mut(),
            &mut stats,
        );
        for (index, &seen) in point_visible.iter().enumerate() {
            if seen {
                dense[index] = true;
                if SampleDensity::Sparse.includes(lattice) {
                    sparse[index] = true;
                }
            }
        }
    }
    if !walked_any {
        stats.cells_without_eye = 1;
    }
    let collect = |marks: &mut [bool]| {
        marks[cell as usize] = true;
        marks
            .iter()
            .enumerate()
            .filter(|&(_, &seen)| seen)
            .map(|(index, _)| index as u32)
            .collect()
    };
    CellSample {
        sparse: collect(&mut sparse),
        dense: collect(&mut dense),
        stats,
    }
}

/// Accepted eye points of `cell` with their lattice coordinates. Every point
/// returned locates to `cell`; the rest are counted and dropped.
pub(crate) fn eye_points(
    world: &LevelWorld,
    cell: u32,
    stats: &mut SamplingStats,
) -> Vec<([usize; 3], Vec3)> {
    let info = &world.cells[cell as usize];
    let (min, max) = (info.bounds_min, info.bounds_max);
    let centroid = (min + max) * 0.5;
    let in_cell = |point: Vec3| world.locate_cell(point) == cell as usize;
    let steps = || LATTICE_FRACTIONS.iter().copied().enumerate();
    let lattice = steps().flat_map(|(ix, fx)| {
        steps().flat_map(move |(iy, fy)| {
            steps().map(move |(iz, fz)| ([ix, iy, iz], Vec3::new(fx, fy, fz)))
        })
    });
    let mut points = Vec::with_capacity(LATTICE_POINTS);
    for (index, fraction) in lattice {
        stats.candidates += 1;
        let point = min + (max - min) * fraction;
        if in_cell(point) {
            stats.in_cell += 1;
            points.push((index, point));
            continue;
        }
        let landed = &world.cells[world.locate_cell(point)];
        if landed.is_solid {
            stats.missed_into_solid += 1;
        } else if landed.is_exterior {
            stats.missed_into_exterior += 1;
        } else {
            stats.missed_into_other_cell += 1;
        }
        let inset = INSET_SCALES
            .iter()
            .map(|&scale| centroid + (point - centroid) * scale)
            .find(|&candidate| in_cell(candidate));
        match inset {
            Some(candidate) => {
                stats.inset += 1;
                points.push((index, candidate));
            }
            None => stats.rejected += 1,
        }
    }
    points
}

/// Mark every drawable cell the runtime walk reaches from `eye` across the six
/// cube faces. `scratch` is this thread's own walk state.
fn walk_cube_faces(
    world: &LevelWorld,
    cell: u32,
    eye: Vec3,
    scratch: &mut PortalWalkScratch,
    visible: &mut [bool],
    mut reached: Option<&mut [bool]>,
    stats: &mut SamplingStats,
) {
    let projection = glam::camera::rh::proj::directx::perspective(
        CUBE_FACE_FOV_DEGREES.to_radians(),
        1.0,
        NEAR,
        FAR,
    );
    for (direction, up) in CUBE_FACES {
        stats.walks += 1;
        let view = glam::camera::rh::view::look_at_mat4(eye, eye + direction, up);
        let view_proj = projection * view;
        let (result, _) =
            determine_visible_cells(eye, view_proj, world, &[], false, scratch, TimingGate::OFF);
        match result.stats.path {
            VisibilityPath::PrlPortal { .. } => {
                if let VisibleCells::Culled(cells) = &result.visible_cells {
                    for &visible_cell in cells {
                        visible[visible_cell as usize] = true;
                    }
                }
                // Every cell the walk reached, the drawable ones above
                // among them.
                if let Some(reached) = reached.as_deref_mut() {
                    for &reached_cell in &result.fog_reachable {
                        reached[reached_cell as usize] = true;
                    }
                }
            }
            VisibilityPath::PortalStepLimitFallback { .. } => {
                stats.step_limit_walks += 1;
                // The capped walk's partial reach, not the runtime's frustum
                // fallback: it holds only cells the uncapped walk reaches.
                // Re-walked with the same inputs as the call above (eye,
                // view_proj, no blocked portals, same cap; `cell` is the
                // located cell, since eye points are accepted only where the
                // locator agrees), so this capped reach is a prefix of that
                // same walk.
                let walk = portal_traverse(eye, view_proj, cell as usize, world, scratch);
                for &reached_cell in walk.reached {
                    if world.cells[reached_cell as usize].is_drawable {
                        visible[reached_cell as usize] = true;
                    }
                    if let Some(reached) = reached.as_deref_mut() {
                        reached[reached_cell as usize] = true;
                    }
                }
            }
            VisibilityPath::EmptyWorldFallback
            | VisibilityPath::SolidCellFallback
            | VisibilityPath::ExteriorCellFallback
            | VisibilityPath::NoPortalsFallback => stats.frustum_all_walks += 1,
        }
        // Hand the allocation back for the next walk.
        if let VisibleCells::Culled(cells) = result.visible_cells {
            scratch.recycle_cells(cells);
        }
    }
}
