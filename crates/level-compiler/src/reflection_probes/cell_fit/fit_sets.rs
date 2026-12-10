// Each camera cell's fit set per probe class: the probes bound in its id-51 cells within a lead and in the pinned cells, world-face probes kept only within the reflection distance of the camera cell's bounds.
// See: context/lib/resource_management.md §5.3

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::CellsSection;

use super::super::placement::PlacedProbe;
use super::face_bounds::{FaceBounds, world_face_bounds};
use super::relation::{CellProbes, ProbeCellRelation};
use crate::cell_residency_bake::camera_cells;
use crate::geometry::GeometryResult;

/// What the fit reads of one placed probe: whether it binds water, and the
/// bounds of each world face it binds. A probe binding both is in both
/// classes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FitProbe {
    pub binds_water: bool,
    pub world_faces: Vec<FaceBounds>,
}

impl FitProbe {
    pub(crate) fn of(probe: &PlacedProbe, geometry: &GeometryResult) -> anyhow::Result<Self> {
        Ok(Self {
            binds_water: !probe.fluid_faces.is_empty(),
            world_faces: probe
                .world_faces
                .iter()
                .map(|&face| world_face_bounds(geometry, face))
                .collect::<anyhow::Result<_>>()?,
        })
    }

    pub(crate) fn binds_world(&self) -> bool {
        !self.world_faces.is_empty()
    }

    /// Whether any bound world face lies within `distance` of `cell`'s
    /// bounds; `None` is no reflection distance.
    fn reflects_within(&self, cell: &FaceBounds, distance: Option<f32>) -> bool {
        match distance {
            None => self.binds_world(),
            Some(d) => self
                .world_faces
                .iter()
                .any(|face| cell.distance_to(face) <= d),
        }
    }
}

/// How far a camera cell's fit reaches: the id-51 lead and, for world-face
/// probes, the reflection distance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FitReach {
    /// Id-51 entries at or below this lead (id-46 fixed point) count;
    /// [`FitReach::EVERY_LEAD`] takes a camera cell's whole list.
    pub lead: u32,
    /// Metres from the camera cell's bounds; `None` filters nothing.
    pub reflection_distance: Option<f32>,
}

impl FitReach {
    /// Every id-51 entry, whatever the section's maximum lead.
    pub(crate) const EVERY_LEAD: u32 = u32::MAX;

    /// `metres` of lead in id-46 fixed point, id 51's unit.
    #[cfg(test)]
    pub(crate) fn lead_from_metres(metres: u32) -> u32 {
        metres.saturating_mul(
            postretro_level_format::cell_visibility::CELL_VISIBILITY_DISTANCE_FIXED_POINT_SCALE,
        )
    }
}

/// One camera cell's fit sets, probe indices ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CellFit {
    pub camera_cell: u32,
    pub water: Vec<u32>,
    pub world: Vec<u32>,
}

/// What every camera cell's fit reads: the relation, the probes, a usable
/// id 51, the runtime cells and the widened pins. Never a camera pose.
pub(crate) struct FitScene<'a> {
    probes: &'a [FitProbe],
    residency: &'a CellResidencySetSection,
    cells: &'a CellsSection,
    pinned: &'a [u32],
    by_cell: CellProbes,
    camera_cells: Vec<u32>,
}

impl<'a> FitScene<'a> {
    /// The scene, or an error when id 51 is not usable for `cells` (the
    /// level keeps the level-wide cap instead) or the inputs disagree.
    pub(crate) fn new(
        relation: &ProbeCellRelation,
        probes: &'a [FitProbe],
        residency: &'a CellResidencySetSection,
        cells: &'a CellsSection,
        pinned: &'a [u32],
    ) -> anyhow::Result<Self> {
        let cell_count = cells.cells.len();
        anyhow::ensure!(
            residency.is_usable(cell_count),
            "id 51 is not usable for {cell_count} runtime cell(s)"
        );
        anyhow::ensure!(
            relation.probe_count() == probes.len(),
            "the relation covers {} probe(s), the fit {}",
            relation.probe_count(),
            probes.len()
        );
        if let Some(&cell) = pinned.iter().find(|&&cell| cell as usize >= cell_count) {
            anyhow::bail!("pinned cell {cell} is past the level's {cell_count}");
        }
        Ok(Self {
            probes,
            residency,
            cells,
            pinned,
            by_cell: relation.probes_by_cell(cell_count)?,
            camera_cells: camera_cells(cells),
        })
    }

    /// Cells the camera can stand in, ascending: the fit's domain.
    #[cfg(test)]
    pub(crate) fn camera_cells(&self) -> &[u32] {
        &self.camera_cells
    }

    /// Every camera cell's fit sets at `reach`, camera cells ascending.
    pub(crate) fn fit_sets(&self, reach: FitReach) -> Vec<CellFit> {
        let mut scratch = FitScratch::new(self.cells.cells.len(), self.probes.len());
        self.camera_cells
            .iter()
            .map(|&cell| self.cell_fit(cell, reach, &mut scratch))
            .collect()
    }

    fn cell_fit(&self, camera_cell: u32, reach: FitReach, scratch: &mut FitScratch) -> CellFit {
        let stamp = scratch.next_stamp();
        let camera_bounds = FaceBounds::of_cell(&self.cells.cells[camera_cell as usize]);
        let demanded = self
            .residency
            .entries_for(camera_cell as usize)
            .iter()
            .take_while(|entry| entry.lead <= reach.lead)
            .map(|entry| entry.cell_id)
            .chain(self.pinned.iter().copied());
        let mut candidates = Vec::new();
        for cell in demanded {
            let Some(seen) = scratch.cells.get_mut(cell as usize) else {
                continue;
            };
            if *seen == stamp {
                continue;
            }
            *seen = stamp;
            for &probe in self.by_cell.probes_in(cell) {
                let seen = &mut scratch.probes[probe as usize];
                if *seen != stamp {
                    *seen = stamp;
                    candidates.push(probe);
                }
            }
        }
        candidates.sort_unstable();
        let mut fit = CellFit {
            camera_cell,
            water: Vec::new(),
            world: Vec::new(),
        };
        for probe in candidates {
            let record = &self.probes[probe as usize];
            if record.binds_water {
                fit.water.push(probe);
            }
            if record.reflects_within(&camera_bounds, reach.reflection_distance) {
                fit.world.push(probe);
            }
        }
        fit
    }
}

/// Per-camera-cell visit marks, reused across cells: a cell or probe is
/// seen this cell when it holds this cell's stamp.
struct FitScratch {
    stamp: u32,
    cells: Vec<u32>,
    probes: Vec<u32>,
}

impl FitScratch {
    fn new(cell_count: usize, probe_count: usize) -> Self {
        Self {
            stamp: 0,
            cells: vec![0; cell_count],
            probes: vec![0; probe_count],
        }
    }

    fn next_stamp(&mut self) -> u32 {
        self.stamp += 1;
        self.stamp
    }
}

#[cfg(test)]
#[path = "fit_sets_tests.rs"]
mod tests;
