// Reflection probe GPU residency meter: the probe rows of the active level set,
// with the glossy overlay's and floor layer's target rows appended.
// See: context/lib/resource_management.md §5.3

use postretro_level_format::reflection_probes::ReflectionProbeClass;

use super::level_resource_set::LevelResourceSet;
use super::residency::{ResidencyAllocation, allocation_total_bytes};

/// The water pool's rows: slot-sized arrays, the table and sums at the water
/// ceiling, and the level-id → slot map.
pub const REFLECTION_PROBE_COLOUR: &str = "probe_colour";
pub const REFLECTION_PROBE_DISTANCE: &str = "probe_distance";
pub const REFLECTION_PROBE_SHARE_TABLE: &str = "probe_share_table";
pub const REFLECTION_PROBE_SUMS: &str = "probe_sums";
pub const REFLECTION_PROBE_SLOT_MAP: &str = "probe_slot_map";
/// The world pool's rows: slot-sized arrays, table and sums, and its map.
pub const REFLECTION_PROBE_WORLD_COLOUR: &str = "probe_world_colour";
pub const REFLECTION_PROBE_WORLD_DISTANCE: &str = "probe_world_distance";
pub const REFLECTION_PROBE_WORLD_SHARE_TABLE: &str = "probe_world_share_table";
pub const REFLECTION_PROBE_WORLD_SUMS: &str = "probe_world_sums";
pub const REFLECTION_PROBE_WORLD_SLOT_MAP: &str = "probe_world_slot_map";
/// The level-id streams the maps resolve: the fluid probe-index vertex
/// buffer and the glossy overlay's world probe stream. Reported beside the
/// probe rows, outside the probe total: the fluid and glossy meters own them.
pub const REFLECTION_PROBE_FLUID_INDEX: &str = "probe_fluid_index";
pub const REFLECTION_PROBE_WORLD_INDEX: &str = "probe_world_index";

/// One class pool's occupancy as it stands: slots, slots holding a probe,
/// and the compiled bound the streamed pool was sized from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReflectionProbePoolOccupancy {
    pub class: ReflectionProbeClass,
    pub slots: u32,
    pub resident: u32,
    pub bound: u32,
}

/// Resident bytes of the active level's reflection probe records: per pool
/// (water, then world-face) the colour array with every mip, the distance
/// array, the share table, the live-lighting sums and the slot map, read
/// back from what the level bound. The glossy overlay's and floor layer's
/// targets follow as appended rows. The level-id streams the maps resolve
/// are listed in `index_streams`, outside `total_bytes`: the fluid and
/// glossy meters already count them, so no total counts them twice. A level
/// with no probes, and no active level, report [`Self::EMPTY`]. The fluid
/// install's dummies are not probes and never appear here. The renderer
/// builds the report from the live pools on every read, so an install,
/// eviction or unload shows on the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReflectionProbeResidencyReport {
    pub allocations: Vec<ResidencyAllocation>,
    pub total_bytes: u64,
    /// How the level's probes reside (`POSTRETRO_REFLECTION_PROBE_STREAMING`),
    /// `None` with no probes.
    pub mode: Option<postretro_level_loader::ReflectionProbeStreamingMode>,
    /// Per class pool (water, then world-face): slots, resident, bound.
    pub pools: Vec<ReflectionProbePoolOccupancy>,
    /// The level-id streams, outside `total_bytes`.
    pub index_streams: Vec<ResidencyAllocation>,
}

impl ReflectionProbeResidencyReport {
    /// No rows and no bytes: no probes and no glossy targets resident.
    pub const EMPTY: Self = Self {
        allocations: Vec::new(),
        total_bytes: 0,
        mode: None,
        pools: Vec::new(),
        index_streams: Vec::new(),
    };

    pub(super) fn new(
        rows: Vec<ResidencyAllocation>,
        mode: Option<postretro_level_loader::ReflectionProbeStreamingMode>,
    ) -> Self {
        let allocations = rows;
        let total_bytes = allocation_total_bytes(&allocations);
        Self {
            allocations,
            total_bytes,
            mode,
            pools: Vec::new(),
            index_streams: Vec::new(),
        }
    }

    pub(super) fn with_pools(mut self, pools: Vec<ReflectionProbePoolOccupancy>) -> Self {
        self.pools = pools;
        self
    }

    /// This report with a level-id stream listed, outside the total.
    pub(super) fn with_index_stream(mut self, row: ResidencyAllocation) -> Self {
        self.index_streams.push(row);
        self
    }

    /// Bytes of the level-id streams, which `total_bytes` leaves out.
    pub fn index_stream_bytes(&self) -> u64 {
        allocation_total_bytes(&self.index_streams)
    }

    /// `class`'s pool occupancy, `None` with no probes.
    pub fn pool(&self, class: ReflectionProbeClass) -> Option<ReflectionProbePoolOccupancy> {
        self.pools.iter().copied().find(|pool| pool.class == class)
    }

    /// This report with `row` appended after the probe rows, totalled.
    pub(super) fn with_row(mut self, row: ResidencyAllocation) -> Self {
        self.allocations.push(row);
        self.total_bytes = allocation_total_bytes(&self.allocations);
        self
    }

    /// Bytes of the row named `name`, one of the `REFLECTION_PROBE_*` names
    /// or `GLOSSY_STATIC_DIFFUSE`.
    pub fn bytes(&self, name: &str) -> Option<u64> {
        self.allocations
            .iter()
            .find(|row| row.name == name)
            .map(|row| row.bytes)
    }

    pub(super) fn log_line(&self) -> String {
        let rows = self
            .allocations
            .iter()
            .map(|row| format!("{} {} B", row.name, row.bytes))
            .collect::<Vec<_>>()
            .join(", ");
        let mode = self.mode.map_or("none", |mode| mode.as_str());
        let mut line = format!(
            "[Renderer] Reflection probe residency ({mode}): {rows}; total {} B ({:.2} MiB)",
            self.total_bytes,
            self.total_bytes as f64 / (1024.0 * 1024.0),
        );
        if !self.pools.is_empty() {
            let pools = self
                .pools
                .iter()
                .map(|pool| pool_label(*pool))
                .collect::<Vec<_>>()
                .join(", ");
            line.push_str(&format!("; pools {pools}"));
        }
        if !self.index_streams.is_empty() {
            let streams = self
                .index_streams
                .iter()
                .map(|row| format!("{} {} B", row.name, row.bytes))
                .collect::<Vec<_>>()
                .join(", ");
            line.push_str(&format!(
                "; index streams {streams} (fluid and glossy meters, outside the total)"
            ));
        }
        line
    }
}

/// `level`'s probe report without the glossy targets: its pools' rows and
/// occupancy, and the level-id streams its probe readers resolve. A level
/// without probes reports [`ReflectionProbeResidencyReport::EMPTY`], its
/// fluid index stream (all no-probe) included.
pub(super) fn level_probe_report(level: &LevelResourceSet) -> ReflectionProbeResidencyReport {
    let Some(probes) = level.reflection_probes.as_ref() else {
        return ReflectionProbeResidencyReport::EMPTY;
    };
    let section = [postretro_level_format::SectionId::ReflectionProbes as u16];
    let index_row = |name, buffer: &wgpu::Buffer| {
        super::reflection_probe_resources::buffer_row(name, buffer, &section, true)
    };
    let fluid = level
        .fluid_surfaces
        .as_ref()
        .map(|fluid| index_row(REFLECTION_PROBE_FLUID_INDEX, fluid.probe_index_buffer()));
    let world = level
        .glossy
        .as_ref()
        .map(|glossy| index_row(REFLECTION_PROBE_WORLD_INDEX, glossy.world_probes()));
    fluid.into_iter().chain(world).fold(
        probes.residency_report(),
        ReflectionProbeResidencyReport::with_index_stream,
    )
}

/// `water 3/12 slots resident (bound 9)`: one pool's occupancy, as the load
/// line and the dev panel print it.
pub fn pool_label(pool: ReflectionProbePoolOccupancy) -> String {
    format!(
        "{} {}/{} slots resident (bound {})",
        pool.class, pool.resident, pool.slots, pool.bound
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::residency::{
        ResidencyAllocationShape, ResidencyAllocationState, ResidencySource,
    };

    fn row(name: &'static str, bytes: u64) -> ResidencyAllocation {
        ResidencyAllocation {
            name,
            sources: vec![ResidencySource::Section(54)],
            bytes,
            state: ResidencyAllocationState::Data,
            shape: ResidencyAllocationShape::Buffer {
                binding_bytes: bytes,
            },
        }
    }

    #[test]
    fn probe_report_keeps_its_rows_in_order_and_totals_them() {
        let report = ReflectionProbeResidencyReport::new(
            vec![
                row(REFLECTION_PROBE_COLOUR, 1),
                row(REFLECTION_PROBE_DISTANCE, 2),
                row(REFLECTION_PROBE_SHARE_TABLE, 4),
                row(REFLECTION_PROBE_SUMS, 8),
            ],
            Some(postretro_level_loader::ReflectionProbeStreamingMode::AllResident),
        );
        let names: Vec<_> = report.allocations.iter().map(|row| row.name).collect();
        assert_eq!(
            names,
            [
                REFLECTION_PROBE_COLOUR,
                REFLECTION_PROBE_DISTANCE,
                REFLECTION_PROBE_SHARE_TABLE,
                REFLECTION_PROBE_SUMS,
            ]
        );
        assert_eq!(report.total_bytes, 15);
        assert_eq!(report.bytes(REFLECTION_PROBE_SUMS), Some(8));
        assert_eq!(report.bytes("probe_index"), None);
        assert_eq!(
            report.log_line(),
            "[Renderer] Reflection probe residency (all-resident): probe_colour 1 B, \
             probe_distance 2 B, probe_share_table 4 B, probe_sums 8 B; total 15 B (0.00 MiB)"
        );
    }
}
