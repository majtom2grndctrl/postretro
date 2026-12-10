// Reflection probe GPU residency meter: the probe rows of the active level set,
// with the glossy overlay's and floor layer's target rows appended.
// See: context/lib/resource_management.md §5.3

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

/// Resident bytes of the active level's reflection probe records: per pool
/// (water, then world-face) the colour array with every mip, the distance
/// array, the share table, the live-lighting sums and the slot map, read
/// back from what the level bound. The glossy overlay's and floor layer's
/// targets follow as appended rows; the level-id streams the maps resolve
/// stay with their meshes' meters (fluid, glossy). A level with
/// no probes, and no active level, report [`Self::EMPTY`]. The fluid
/// install's dummies are not probes and never appear here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReflectionProbeResidencyReport {
    pub allocations: Vec<ResidencyAllocation>,
    pub total_bytes: u64,
    /// How the level's probes reside (`POSTRETRO_REFLECTION_PROBE_STREAMING`),
    /// `None` with no probes.
    pub mode: Option<postretro_level_loader::ReflectionProbeStreamingMode>,
}

impl ReflectionProbeResidencyReport {
    /// No rows and no bytes: no probes and no glossy targets resident.
    pub const EMPTY: Self = Self {
        allocations: Vec::new(),
        total_bytes: 0,
        mode: None,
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
        }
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
        format!(
            "[Renderer] Reflection probe residency ({mode}): {rows}; total {} B ({:.2} MiB)",
            self.total_bytes,
            self.total_bytes as f64 / (1024.0 * 1024.0),
        )
    }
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
