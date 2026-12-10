// Test tap for the probe-fit census: the probe stage files its placement and stops before capture, then the pipeline files the cells, id 51 and pins the fit reads.
// See: context/lib/resource_management.md §5.3

use std::cell::RefCell;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::cluster_directory::CanonicalCellPartition;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;

use super::super::placement::PlacedProbe;
use super::census::FitCensusInputs;
use super::fit_sets::FitProbe;
use super::pins::pinned_cells;
use super::relation::bake_relation;
use crate::geometry::GeometryResult;

enum Tap {
    Off,
    Armed,
    Placed(Vec<PlacedProbe>),
    Filed(Option<FitCensusInputs>),
}

thread_local! {
    static TAP: RefCell<Tap> = const { RefCell::new(Tap::Off) };
}

/// Arm the tap on this thread: the next pipeline run here places probes,
/// captures none, and files the census inputs.
pub(crate) fn arm_fit_census() {
    TAP.with(|tap| *tap.borrow_mut() = Tap::Armed);
}

/// The probe stage's placement. Armed, the tap keeps it and the stage stops
/// before capture (returns `true`); unarmed, nothing happens.
pub(crate) fn file_placement(probes: &[PlacedProbe]) -> bool {
    TAP.with(|tap| {
        let mut tap = tap.borrow_mut();
        if matches!(*tap, Tap::Armed) {
            *tap = Tap::Placed(probes.to_vec());
            true
        } else {
            false
        }
    })
}

/// What the pipeline holds after the probe stage that the fit reads.
pub(crate) struct CensusWorld<'a> {
    pub residency: Option<&'a CellResidencySetSection>,
    pub cells: &'a CellsSection,
    pub pinned_cell_ids: &'a [u32],
    pub partition: &'a CanonicalCellPartition,
    pub geometry: &'a GeometryResult,
    pub environment: &'a EnvironmentVolumesSection,
}

/// File the census inputs from the placement the stage filed and `world`.
/// A stage that placed nothing files `None`; an unarmed tap does nothing.
pub(crate) fn file_fit_census_world(world: CensusWorld<'_>) -> anyhow::Result<()> {
    let state = TAP.with(|tap| std::mem::replace(&mut *tap.borrow_mut(), Tap::Off));
    let filed = match state {
        Tap::Off => return Ok(()),
        Tap::Armed => None,
        Tap::Placed(probes) => Some(census_inputs(&probes, &world)?),
        Tap::Filed(inputs) => inputs,
    };
    TAP.with(|tap| *tap.borrow_mut() = Tap::Filed(filed));
    Ok(())
}

/// What the last armed run filed: `None` when no run reached the pipeline's
/// hook, `Some(None)` when the stage placed no probe. Disarms the tap.
pub(crate) fn take_fit_census() -> Option<Option<FitCensusInputs>> {
    TAP.with(
        |tap| match std::mem::replace(&mut *tap.borrow_mut(), Tap::Off) {
            Tap::Filed(inputs) => Some(inputs),
            Tap::Off | Tap::Armed | Tap::Placed(_) => None,
        },
    )
}

fn census_inputs(
    probes: &[PlacedProbe],
    world: &CensusWorld<'_>,
) -> anyhow::Result<FitCensusInputs> {
    let relation = bake_relation(probes, world.cells, world.environment)?;
    // The relation keys world faces by the cells' face ranges; each face's
    // own id-17 cell must agree, or the ranges are not in final numbering.
    for (index, probe) in probes.iter().enumerate() {
        for &face in &probe.world_faces {
            let cell = world.geometry.geometry.faces[face as usize].leaf_index;
            anyhow::ensure!(
                relation.cells_of(index).binary_search(&cell).is_ok(),
                "probe {index}: world face {face} is in cell {cell} by id 17, not by the cell face ranges"
            );
        }
    }
    Ok(FitCensusInputs {
        relation,
        probes: probes
            .iter()
            .map(|probe| FitProbe::of(probe, world.geometry))
            .collect::<anyhow::Result<_>>()?,
        residency: world.residency.cloned(),
        cells: world.cells.clone(),
        pinned: pinned_cells(
            world.pinned_cell_ids,
            world.partition,
            world.cells.cells.len(),
        )?,
    })
}
