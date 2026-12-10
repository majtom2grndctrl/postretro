//! Load-time tables the probe controller reads: class membership, the
//! relation inverted per cell, each world probe's bound-face boxes, cell
//! boxes, pins widened to whole clusters, band priorities and pool slots.
//! See: context/lib/rendering_pipeline.md §4 (Planned reflection-probe residency)

use std::ops::{Index, IndexMut};

#[cfg(test)]
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::reflection_probes::{
    CellProbes, ProbeBounds, ReflectionProbeClass, ReflectionProbeRelation,
    ReflectionProbesSection, reflects_within,
};
use postretro_render_cpu::fluid_surface::reflection::probe_class_layout_usable;
use postretro_render_cpu::reflection_probe_pool::stream_class_slots;

use super::ProbeStreamingError;
use crate::streaming::cluster_hints::ClusterHints;

/// One value per probe class, indexed by [`ReflectionProbeClass`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PerClass<T> {
    pub(crate) water: T,
    pub(crate) world: T,
}

impl<T> Index<ReflectionProbeClass> for PerClass<T> {
    type Output = T;
    fn index(&self, class: ReflectionProbeClass) -> &T {
        match class {
            ReflectionProbeClass::Water => &self.water,
            ReflectionProbeClass::World => &self.world,
        }
    }
}

impl<T> IndexMut<ReflectionProbeClass> for PerClass<T> {
    fn index_mut(&mut self, class: ReflectionProbeClass) -> &mut T {
        match class {
            ReflectionProbeClass::Water => &mut self.water,
            ReflectionProbeClass::World => &mut self.world,
        }
    }
}

const WATER_BIT: u8 = 1;
const WORLD_BIT: u8 = 2;

fn class_bit(class: ReflectionProbeClass) -> u8 {
    match class {
        ReflectionProbeClass::Water => WATER_BIT,
        ReflectionProbeClass::World => WORLD_BIT,
    }
}

/// What the tables are built from, gathered from the loaded level.
#[derive(Debug, Clone)]
pub(crate) struct ProbeTableParts {
    /// Per probe in record order: whether it holds a water tile and a world
    /// tile its class's pool can hold. A probe binding both is in both
    /// classes.
    pub(crate) classes: Vec<(bool, bool)>,
    /// Section 54's cell→probe relation.
    pub(crate) relation: ReflectionProbeRelation,
    /// Each world binding's probe and its face's box, in binding order.
    pub(crate) world_faces: Vec<(u32, ProbeBounds)>,
    /// Each runtime cell's box.
    pub(crate) cell_bounds: Vec<ProbeBounds>,
    /// Cells every camera cell pins: each id-49 pinned cluster's members.
    pub(crate) pinned_cells: Vec<u32>,
    /// Each cell's id-49 prefetch priority (its cluster's), 0..=3.
    pub(crate) cell_priority: Vec<u8>,
    /// Section 54's compiled bound per class.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) bounds: PerClass<u32>,
    /// Each class's streamed pool slots, as the renderer allocates them
    /// (`stream_class_slots`): 0 for a class whose tile layout cannot be
    /// pooled, so nothing of it is demanded or read.
    pub(crate) slots: PerClass<usize>,
    /// Section 54's reflection distance, metres.
    pub(crate) reflection_distance: f32,
}

/// The level's probe facts, fixed for the load. Cell-graph facts and face
/// and cell boxes only: nothing here knows a camera point.
#[derive(Debug, Clone)]
pub(crate) struct ProbeLevelTables {
    classes: Vec<u8>,
    by_cell: CellProbes,
    /// Per probe, its bound world faces' boxes: `world_faces[offsets[p]..offsets[p+1]]`.
    world_face_offsets: Vec<u32>,
    world_faces: Vec<ProbeBounds>,
    cell_bounds: Vec<ProbeBounds>,
    pinned_cells: Vec<u32>,
    cell_priority: Vec<u8>,
    slots: PerClass<usize>,
    #[cfg(any(test, feature = "capture"))]
    bounds: PerClass<u32>,
    #[cfg(test)]
    class_counts: PerClass<usize>,
    reflection_distance: f32,
}

impl ProbeLevelTables {
    pub(crate) fn new(parts: ProbeTableParts) -> Result<Self, ProbeStreamingError> {
        let invalid = |message: String| Err(ProbeStreamingError::Level(message));
        let probe_count = parts.classes.len();
        let cell_count = parts.cell_bounds.len();
        if parts.relation.offsets.len() != probe_count + 1 {
            return invalid(format!(
                "the relation covers {} probe(s), the section {probe_count}",
                parts.relation.offsets.len().saturating_sub(1)
            ));
        }
        if parts.cell_priority.len() != cell_count {
            return invalid(format!(
                "{} cell priorities for {cell_count} cells",
                parts.cell_priority.len()
            ));
        }
        if let Some(cell) = parts
            .pinned_cells
            .iter()
            .find(|&&cell| cell as usize >= cell_count)
        {
            return invalid(format!("pinned cell {cell} is past the {cell_count} cells"));
        }
        let by_cell = parts
            .relation
            .probes_by_cell(cell_count)
            .map_err(|error| ProbeStreamingError::Level(error.to_string()))?;
        let (world_face_offsets, world_faces) = group_world_faces(&parts.world_faces, probe_count)?;
        let classes: Vec<u8> = parts
            .classes
            .iter()
            .map(|&(water, world)| (u8::from(water) * WATER_BIT) | (u8::from(world) * WORLD_BIT))
            .collect();
        let class_counts = PerClass {
            water: classes.iter().filter(|&&c| c & WATER_BIT != 0).count(),
            world: classes.iter().filter(|&&c| c & WORLD_BIT != 0).count(),
        };
        for class in ReflectionProbeClass::ALL {
            if parts.slots[class] > class_counts[class] {
                return invalid(format!(
                    "{} {class} slot(s) for {} {class} probe(s)",
                    parts.slots[class], class_counts[class]
                ));
            }
        }
        let mut pinned_cells = parts.pinned_cells;
        pinned_cells.sort_unstable();
        pinned_cells.dedup();
        Ok(Self {
            classes,
            by_cell,
            world_face_offsets,
            world_faces,
            cell_bounds: parts.cell_bounds,
            pinned_cells,
            cell_priority: parts.cell_priority,
            slots: parts.slots,
            #[cfg(any(test, feature = "capture"))]
            bounds: parts.bounds,
            #[cfg(test)]
            class_counts,
            reflection_distance: parts.reflection_distance,
        })
    }

    /// The tables of a decoded section. `world_face_bounds` holds each world
    /// binding's face box in binding order
    /// (`postretro_level_loader::reflection_world_face_bounds`); `hints` is
    /// the level's id 49, `None` without one (no pins, no priorities).
    pub(crate) fn from_section(
        section: &ReflectionProbesSection,
        world_face_bounds: &[ProbeBounds],
        cell_bounds: Vec<ProbeBounds>,
        hints: Option<&ClusterHints>,
    ) -> Result<Self, ProbeStreamingError> {
        if world_face_bounds.len() != section.world_bindings.len() {
            return Err(ProbeStreamingError::Level(format!(
                "{} world face boxes for {} world bindings",
                world_face_bounds.len(),
                section.world_bindings.len()
            )));
        }
        let cell_count = cell_bounds.len();
        let (pinned_cells, cell_priority) = match hints {
            Some(hints) => pins_and_priorities(hints, cell_count)?,
            None => (Vec::new(), vec![0; cell_count]),
        };
        // A class whose tile layout its pool cannot hold loads empty, as the
        // renderer builds it with no slot: none of its probes is demanded,
        // read or counted as a miss, and the other class streams unaffected.
        let pooled = PerClass {
            water: probe_class_layout_usable(section, ReflectionProbeClass::Water),
            world: probe_class_layout_usable(section, ReflectionProbeClass::World),
        };
        Self::new(ProbeTableParts {
            classes: section
                .probes
                .iter()
                .map(|probe| {
                    (
                        pooled.water && probe.tile(ReflectionProbeClass::Water).is_some(),
                        pooled.world && probe.tile(ReflectionProbeClass::World).is_some(),
                    )
                })
                .collect(),
            relation: section.relation.clone(),
            world_faces: section
                .world_bindings
                .iter()
                .zip(world_face_bounds)
                .map(|(binding, &bounds)| (binding.probe, bounds))
                .collect(),
            cell_bounds,
            pinned_cells,
            cell_priority,
            #[cfg(any(test, feature = "capture"))]
            bounds: PerClass {
                water: section.water_pool_bound,
                world: section.world_pool_bound,
            },
            slots: PerClass {
                water: stream_class_slots(section, ReflectionProbeClass::Water),
                world: stream_class_slots(section, ReflectionProbeClass::World),
            },
            reflection_distance: section.reflection_distance,
        })
    }

    pub(crate) fn probe_count(&self) -> usize {
        self.classes.len()
    }

    pub(crate) fn cell_count(&self) -> usize {
        self.cell_bounds.len()
    }

    pub(crate) fn in_class(&self, probe: u32, class: ReflectionProbeClass) -> bool {
        self.classes[probe as usize] & class_bit(class) != 0
    }

    /// The class's streamed pool: its bound plus the shared margin, within
    /// its ceiling and its probe count; 0 when its tile layout cannot be
    /// pooled.
    pub(crate) fn slots(&self, class: ReflectionProbeClass) -> usize {
        self.slots[class]
    }

    /// The class's compiled pool bound: its largest camera-cell fit set.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn bound(&self, class: ReflectionProbeClass) -> u32 {
        self.bounds[class]
    }

    #[cfg(test)]
    pub(crate) fn class_count(&self, class: ReflectionProbeClass) -> usize {
        self.class_counts[class]
    }

    pub(crate) fn probes_in(&self, cell: u32) -> &[u32] {
        self.by_cell.probes_in(cell)
    }

    pub(crate) fn pinned_cells(&self) -> &[u32] {
        &self.pinned_cells
    }

    pub(crate) fn cell_priority(&self, cell: u32) -> u8 {
        self.cell_priority.get(cell as usize).copied().unwrap_or(0)
    }

    /// Whether world-class probe `probe` reflects from `camera_cell`: one of
    /// its bound faces lies within the reflection distance of the camera
    /// cell's box. The compiler's world fit takes the same level-format test.
    pub(crate) fn reflects_from(&self, probe: u32, camera_cell: u32) -> bool {
        let Some(cell) = self.cell_bounds.get(camera_cell as usize) else {
            return false;
        };
        let start = self.world_face_offsets[probe as usize] as usize;
        let end = self.world_face_offsets[probe as usize + 1] as usize;
        reflects_within(
            cell,
            &self.world_faces[start..end],
            self.reflection_distance,
        )
    }

    /// `camera_cell`'s fit set in `class`, ascending: the probes of its id-51
    /// list at the section's maximum lead and of every pinned cell, world
    /// probes kept only where they reflect from the camera cell. The
    /// compiler's bound counts exactly this set.
    #[cfg(test)]
    pub(crate) fn fit_set(
        &self,
        residency: &CellResidencySetSection,
        camera_cell: u32,
        class: ReflectionProbeClass,
    ) -> Vec<u32> {
        let mut probes: Vec<u32> = residency
            .entries_for(camera_cell as usize)
            .iter()
            .map(|entry| entry.cell_id)
            .chain(self.pinned_cells.iter().copied())
            .flat_map(|cell| self.probes_in(cell).iter().copied())
            .filter(|&probe| self.in_class(probe, class))
            .filter(|&probe| {
                class == ReflectionProbeClass::Water || self.reflects_from(probe, camera_cell)
            })
            .collect();
        probes.sort_unstable();
        probes.dedup();
        probes
    }

    /// Heap bytes the tables hold: what a streamed level keeps on the CPU
    /// for demand, besides records and bindings.
    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        self.classes.capacity()
            + self.by_cell.heap_bytes()
            + self.world_face_offsets.capacity() * std::mem::size_of::<u32>()
            + (self.world_faces.capacity() + self.cell_bounds.capacity())
                * std::mem::size_of::<ProbeBounds>()
            + self.pinned_cells.capacity() * std::mem::size_of::<u32>()
            + self.cell_priority.capacity()
    }
}

/// Each probe's world faces, grouped by probe in binding order.
fn group_world_faces(
    faces: &[(u32, ProbeBounds)],
    probe_count: usize,
) -> Result<(Vec<u32>, Vec<ProbeBounds>), ProbeStreamingError> {
    let mut offsets = vec![0u32; probe_count + 1];
    for &(probe, _) in faces {
        let Some(count) = offsets.get_mut(probe as usize + 1) else {
            return Err(ProbeStreamingError::Level(format!(
                "a world binding names probe {probe}, past the {probe_count} probes"
            )));
        };
        *count += 1;
    }
    for i in 1..offsets.len() {
        offsets[i] += offsets[i - 1];
    }
    let mut cursor = offsets.clone();
    let mut grouped = vec![
        ProbeBounds {
            min: Default::default(),
            max: Default::default(),
        };
        faces.len()
    ];
    for &(probe, bounds) in faces {
        grouped[cursor[probe as usize] as usize] = bounds;
        cursor[probe as usize] += 1;
    }
    Ok((offsets, grouped))
}

/// The cells id 49 pins (each pinned cluster's members, as the compiler's
/// fit widens pins) and each cell's cluster priority.
fn pins_and_priorities(
    hints: &ClusterHints,
    cell_count: usize,
) -> Result<(Vec<u32>, Vec<u8>), ProbeStreamingError> {
    if hints.cell_to_cluster.len() != cell_count {
        return Err(ProbeStreamingError::Level(format!(
            "id 49 maps {} cells, the level has {cell_count}",
            hints.cell_to_cluster.len()
        )));
    }
    let mut pinned = Vec::new();
    let mut priority = Vec::with_capacity(cell_count);
    for (cell, &cluster) in hints.cell_to_cluster.iter().enumerate() {
        if hints.pinned.contains(&cluster) {
            pinned.push(cell as u32);
        }
        priority.push(hints.priority.get(cluster as usize).copied().unwrap_or(0));
    }
    Ok((pinned, priority))
}
