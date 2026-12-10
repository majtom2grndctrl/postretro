// The per-cell fit in placement: which placed probes each class keeps so every camera cell's fit set fits its ceiling, its warnings and refusals, and the relation and pool bounds section 54 stores.
// See: context/lib/resource_management.md §5.1 (Drops and cap), §5.3, §5.4 (Cap)

use std::fmt::Write;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::reflection_probes::{
    ReflectionProbeClass, ReflectionProbeRelation, ReflectionProbesSection, WATER_PROBE_CEILING,
    WORLD_PROBE_CEILING,
};

use super::super::ReflectionProbeInputs;
use super::super::placement::PlacedProbe;
use super::super::placement::cap::{binds_water, named_probe, retain, volume_label};
use super::super::placement_log::{PlacementLog, placement_warn};
use super::drops::{ClassDrops, ClassSets, Overfull, drop_to_ceiling};
use super::fit_sets::{CellFit, FitProbe, FitReach, FitScene};
use super::pins::pinned_cells;
use super::relation::{ProbeCellRelation, bake_relation};
use crate::geometry::GeometryResult;
use crate::map_data::MapReflectionVolume;

/// Dropped probes a fit warning names before it counts the rest.
const NAMED_DROPS: usize = 16;

/// Each class's slot ceiling: the most probes of that class any camera
/// cell's fit set may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClassCeilings {
    pub water: usize,
    pub world: usize,
}

impl ClassCeilings {
    /// The pools' ceilings, which the runtime allocates within.
    pub(crate) const PRODUCTION: Self = Self {
        water: WATER_PROBE_CEILING,
        world: WORLD_PROBE_CEILING,
    };

    fn of(&self, class: ReflectionProbeClass) -> usize {
        match class {
            ReflectionProbeClass::Water => self.water,
            ReflectionProbeClass::World => self.world,
        }
    }
}

/// The cell graph a fit reads: a usable id 51, the runtime cells and the
/// pinned cells widened to their clusters. Never a camera pose.
#[derive(Clone, Copy)]
pub(crate) struct FitGraph<'a> {
    pub residency: &'a CellResidencySetSection,
    pub cells: &'a CellsSection,
    pub pinned: &'a [u32],
}

/// Everything the per-cell fit reads beside the placed probes.
pub(crate) struct CellFitScene<'a> {
    pub residency: &'a CellResidencySetSection,
    pub cells: &'a CellsSection,
    /// Pinned cells, each widened to every member of its cluster.
    pub pinned: Vec<u32>,
    /// Id 52 and the static world: the bound faces' cells and bounds.
    pub volumes: &'a EnvironmentVolumesSection,
    pub geometry: &'a GeometryResult,
    /// Metres from a camera cell's bounds within which a bound world face
    /// puts its probe in that cell's world fit set.
    pub reflection_distance: f32,
    pub ceilings: ClassCeilings,
}

impl<'a> CellFitScene<'a> {
    /// The fit for `inputs`, or `None` when its id 51 is absent or unusable
    /// for its cells: such a level keeps the level-wide cap.
    pub(crate) fn of(inputs: &ReflectionProbeInputs<'a>) -> anyhow::Result<Option<Self>> {
        let fit = inputs.fit;
        let cell_count = fit.cells.cells.len();
        let Some(residency) = fit.residency.filter(|r| r.is_usable(cell_count)) else {
            return Ok(None);
        };
        let environment: &'a EnvironmentVolumesSection = inputs.environment_volumes;
        Ok(Some(Self {
            residency,
            cells: fit.cells,
            pinned: pinned_cells(fit.pinned_cell_ids, fit.partition, cell_count)?,
            volumes: environment,
            geometry: inputs.geometry,
            reflection_distance: fit.reflection_distance,
            ceilings: fit.ceilings,
        }))
    }

    fn graph(&self) -> FitGraph<'_> {
        FitGraph {
            residency: self.residency,
            cells: self.cells,
            pinned: &self.pinned,
        }
    }

    /// Every id-51 entry, the section's maximum lead, so the fit covers any
    /// lead the runtime can use; world faces within the reflection distance.
    pub(crate) fn reach(&self) -> FitReach {
        FitReach {
            lead: FitReach::EVERY_LEAD,
            reflection_distance: Some(self.reflection_distance),
        }
    }

    /// `probes`' relation and fit records.
    fn relate(&self, probes: &[PlacedProbe]) -> anyhow::Result<(ProbeCellRelation, Vec<FitProbe>)> {
        let relation = bake_relation(probes, self.cells, self.volumes)?;
        let fits = probes
            .iter()
            .map(|probe| FitProbe::of(probe, self.geometry))
            .collect::<anyhow::Result<_>>()?;
        Ok((relation, fits))
    }

    /// Fold what the fit reads into a placement key: the reflection
    /// distance, both ceilings, id 51, the widened pins, and the cells'
    /// bounds, flags and face ranges (the relation's cell side). The faces
    /// and id 52 the relation reads already key placement.
    pub(crate) fn fold_key(&self, hasher: &mut blake3::Hasher) {
        hasher.update(&self.reflection_distance.to_bits().to_le_bytes());
        hasher.update(&(self.ceilings.water as u64).to_le_bytes());
        hasher.update(&(self.ceilings.world as u64).to_le_bytes());
        let id51 = self.residency;
        hasher.update(&id51.max_lead.to_le_bytes());
        hasher.update(&(id51.offsets.len() as u64).to_le_bytes());
        for offset in &id51.offsets {
            hasher.update(&offset.to_le_bytes());
        }
        hasher.update(&(id51.entries.len() as u64).to_le_bytes());
        for entry in &id51.entries {
            hasher.update(&entry.lead.to_le_bytes());
            hasher.update(&entry.cell_id.to_le_bytes());
        }
        hasher.update(&(self.pinned.len() as u64).to_le_bytes());
        for cell in &self.pinned {
            hasher.update(&cell.to_le_bytes());
        }
        hasher.update(&(self.cells.cells.len() as u64).to_le_bytes());
        for cell in &self.cells.cells {
            for value in cell.bounds_min.iter().chain(&cell.bounds_max) {
                hasher.update(&value.to_le_bytes());
            }
            hasher.update(&cell.flags.to_le_bytes());
            hasher.update(&cell.face_start.to_le_bytes());
            hasher.update(&cell.face_count.to_le_bytes());
        }
    }
}

/// The placed `probes` (record order, after every other drop) the per-cell
/// fit keeps, in their order. A probe whose bound faces touch no runtime
/// cell drops first, warning: no camera cell would ever demand it. Then each
/// class drops within itself until every camera cell's fit set fits its
/// ceiling ([`fit_keep`]).
pub(crate) fn fit_probes(
    probes: Vec<PlacedProbe>,
    scene: &CellFitScene<'_>,
    volumes: &[MapReflectionVolume],
    log: &PlacementLog,
) -> anyhow::Result<Vec<PlacedProbe>> {
    let relation = bake_relation(&probes, scene.cells, scene.volumes)?;
    let related: Vec<bool> = (0..probes.len())
        .map(|probe| !relation.cells_of(probe).is_empty())
        .collect();
    let probes = if related.contains(&false) {
        let unrelated: Vec<String> = probes
            .iter()
            .zip(&related)
            .filter(|&(_, &kept)| !kept)
            .map(|(probe, _)| named_probe(probe, volumes))
            .collect();
        placement_warn!(
            log,
            "[ReflectionProbes] {} probe(s) bind faces in no runtime cell, so no camera cell \
             demands them; dropped, their faces reflect nothing: {}",
            unrelated.len(),
            name_list(&unrelated)
        );
        retain(probes, &related)
    } else {
        probes
    };
    let (relation, fits) = scene.relate(&probes)?;
    let keep = fit_keep(
        &probes,
        &fits,
        &relation,
        scene.graph(),
        scene.reach(),
        scene.ceilings,
        volumes,
        log,
    )?;
    Ok(retain(probes, &keep))
}

/// Which of `probes` keep their slots, per class over every camera cell's
/// fit set at `reach`. Water drops only derived water probes; the world
/// class drops only probes binding world faces alone, authored ones
/// included. Authored water, and probes binding water and world faces,
/// never drop: a camera cell they alone hold past a ceiling refuses the
/// build, naming the cell and the ceiling. One warning per class that
/// dropped names the count, the worst camera cell and the dropped probes.
#[allow(clippy::too_many_arguments)]
pub(super) fn fit_keep(
    probes: &[PlacedProbe],
    fits: &[FitProbe],
    relation: &ProbeCellRelation,
    graph: FitGraph<'_>,
    reach: FitReach,
    ceilings: ClassCeilings,
    volumes: &[MapReflectionVolume],
    log: &PlacementLog,
) -> anyhow::Result<Vec<bool>> {
    let scene = FitScene::new(relation, fits, graph.residency, graph.cells, graph.pinned)?;
    let sets = scene.fit_sets(reach);
    let area: Vec<f64> = probes.iter().map(|probe| probe.bound_area).collect();
    let mut keep = vec![true; probes.len()];
    for class in ReflectionProbeClass::ALL {
        let droppable: Vec<bool> = probes
            .iter()
            .map(|probe| match class {
                ReflectionProbeClass::Water => !probe.authored && binds_water(probe),
                ReflectionProbeClass::World => !binds_water(probe),
            })
            .collect();
        let ceiling = ceilings.of(class);
        let drops = drop_to_ceiling(&ClassSets {
            sets: sets
                .iter()
                .map(|fit| (fit.camera_cell, class_set(fit, class)))
                .collect(),
            ceiling,
            droppable: &droppable,
            area: &area,
        })
        .map_err(|overfull| {
            let pinned = held_through_pins(&overfull.held, relation, graph.pinned);
            refusal(class, &overfull, ceiling, pinned, probes, volumes)
        })?;
        warn_drops(class, &drops, ceiling, probes, volumes, log);
        for &probe in &drops.dropped {
            keep[probe as usize] = false;
        }
    }
    Ok(keep)
}

fn class_set(fit: &CellFit, class: ReflectionProbeClass) -> &[u32] {
    match class {
        ReflectionProbeClass::Water => &fit.water,
        ReflectionProbeClass::World => &fit.world,
    }
}

fn class_name(class: ReflectionProbeClass) -> &'static str {
    match class {
        ReflectionProbeClass::Water => "water",
        ReflectionProbeClass::World => "world-face",
    }
}

fn warn_drops(
    class: ReflectionProbeClass,
    drops: &ClassDrops,
    ceiling: usize,
    probes: &[PlacedProbe],
    volumes: &[MapReflectionVolume],
    log: &PlacementLog,
) {
    let Some((worst, size)) = drops.worst.filter(|_| !drops.dropped.is_empty()) else {
        return;
    };
    let named: Vec<String> = drops
        .dropped
        .iter()
        .map(|&probe| named_probe(&probes[probe as usize], volumes))
        .collect();
    let (what, order) = match class {
        ReflectionProbeClass::Water => ("derived water", "smallest bound water first"),
        ReflectionProbeClass::World => ("glossy world", "smallest bound area first"),
    };
    let name = class_name(class);
    placement_warn!(
        log,
        "[ReflectionProbes] {} {what} probe(s) dropped so every camera cell's {name} fit set \
         fits the {ceiling}-probe {name} ceiling, {order}; worst camera cell {worst} held {size}; \
         their faces reflect nothing: {}",
        named.len(),
        name_list(&named)
    );
}

/// How many of `held` bind a face in a pinned cell: those count in every
/// camera cell's fit set, whatever its id-51 list reaches.
fn held_through_pins(held: &[u32], relation: &ProbeCellRelation, pinned: &[u32]) -> usize {
    held.iter()
        .filter(|&&probe| {
            relation
                .cells_of(probe as usize)
                .iter()
                .any(|cell| pinned.contains(cell))
        })
        .count()
}

fn refusal(
    class: ReflectionProbeClass,
    overfull: &Overfull,
    ceiling: usize,
    pinned: usize,
    probes: &[PlacedProbe],
    volumes: &[MapReflectionVolume],
) -> anyhow::Error {
    let mut boxes: Vec<u32> = overfull
        .held
        .iter()
        .map(|&probe| probes[probe as usize].source_entity)
        .collect();
    boxes.sort_unstable();
    boxes.dedup();
    let boxes: Vec<String> = boxes
        .iter()
        .map(|&entity| volume_label(entity, volumes))
        .collect();
    let held = match class {
        ReflectionProbeClass::Water => "reflection volume probe(s) binding water",
        ReflectionProbeClass::World => "reflection volume probe(s) binding water and glossy faces",
    };
    let name = class_name(class);
    let pins = if pinned == 0 {
        String::new()
    } else {
        format!(
            " ({pinned} of them bound in cells a stream_resident_volume pins, so counted from \
             every camera cell)"
        )
    };
    anyhow::anyhow!(
        "camera cell {}'s {name} fit set holds {} {held}{pins}, past the {ceiling}-probe {name} \
         ceiling: {}; remove, shrink or merge reflection volumes until every camera cell \
         reaches at most {ceiling} of them",
        overfull.camera_cell,
        overfull.held.len(),
        name_list(&boxes)
    )
}

/// `names` joined, the first [`NAMED_DROPS`] named and the rest counted, so
/// a large map's warning stays one readable line.
fn name_list(names: &[String]) -> String {
    let mut out = names
        .iter()
        .take(NAMED_DROPS)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    if names.len() > NAMED_DROPS {
        let _ = write!(out, "; and {} more", names.len() - NAMED_DROPS);
    }
    out
}

/// What section 54 stores of the fit: the relation over the kept probes and
/// each class's pool bound, its largest fit set over camera cells.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SectionFit {
    pub relation: ReflectionProbeRelation,
    pub water_pool_bound: u32,
    pub world_pool_bound: u32,
}

impl SectionFit {
    pub(crate) fn write_into(self, section: &mut ReflectionProbesSection) {
        section.relation = self.relation;
        section.water_pool_bound = self.water_pool_bound;
        section.world_pool_bound = self.world_pool_bound;
    }
}

/// The relation and bounds of the kept `probes`, which [`fit_probes`]
/// already brought within the ceilings. Pinned cells count in every bound.
pub(crate) fn section_fit(
    probes: &[PlacedProbe],
    scene: &CellFitScene<'_>,
) -> anyhow::Result<SectionFit> {
    let (relation, fits) = scene.relate(probes)?;
    let graph = scene.graph();
    let sets = FitScene::new(&relation, &fits, graph.residency, graph.cells, graph.pinned)?
        .fit_sets(scene.reach());
    let bound = |class| {
        sets.iter()
            .map(|fit| class_set(fit, class).len())
            .max()
            .unwrap_or(0)
    };
    let (water, world) = (
        bound(ReflectionProbeClass::Water),
        bound(ReflectionProbeClass::World),
    );
    anyhow::ensure!(
        water <= scene.ceilings.water && world <= scene.ceilings.world,
        "the kept probes' bounds (water {water}, world {world}) pass the ceilings after the fit"
    );
    if let Some(probe) = (0..relation.probe_count()).find(|&p| relation.cells_of(p).is_empty()) {
        anyhow::bail!("kept probe {probe} lists no runtime cell after the fit");
    }
    Ok(SectionFit {
        relation: relation.into_section(),
        water_pool_bound: u32::try_from(water)?,
        world_pool_bound: u32::try_from(world)?,
    })
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;
