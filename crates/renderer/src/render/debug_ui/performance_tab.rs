// Performance tab: CPU stage timing, the memory ledger block, lightmap and reflection
// probe memory rows and GPU pass timing.
// See: context/lib/rendering_pipeline.md §12

use super::super::Renderer;
use super::super::frame_timing::{FrameTimingSnapshot, PassTiming};
use super::super::reflection_probe_residency::{ReflectionProbeResidencyReport, pool_label};
use super::cpu_timing_block::{self, CpuTimingPanel};
use super::memory_block::{self, MemoryFeed};

/// GPU and CPU windows sit side by side but never align: the GPU window counts
/// completed readbacks, the CPU window counted in-level frames.
pub(super) fn draw_performance_tab(
    ui: &mut egui::Ui,
    frame_timing: Option<&FrameTimingSnapshot>,
    cpu_timing: CpuTimingPanel<'_>,
    renderer: &Renderer,
    memory: MemoryFeed<'_>,
) {
    cpu_timing_block::draw_cpu_timing(ui, cpu_timing);
    memory_block::draw_memory_block(ui, renderer, memory);
    egui::CollapsingHeader::new("Lightmap memory")
        .default_open(true)
        .show(ui, |ui| match renderer.lightmap_residency_report() {
            Some(report) => {
                for row in &report.allocations {
                    ui.label(residency_bytes_label(row.name, row.bytes));
                }
                ui.label(residency_bytes_label("total", report.total_bytes));
            }
            None => {
                ui.label("Lightmap memory unavailable");
            }
        });
    egui::CollapsingHeader::new("Reflection probe memory")
        .default_open(true)
        .show(ui, |ui| {
            match renderer.reflection_probe_residency_report() {
                Some(report) => {
                    for line in probe_memory_lines(&report) {
                        ui.label(line);
                    }
                }
                None => {
                    ui.label("Reflection probe memory unavailable");
                }
            }
        });
    egui::CollapsingHeader::new("GPU Timing")
        .default_open(true)
        .show(ui, |ui| match frame_timing {
            Some(snapshot) if !snapshot.passes.is_empty() => {
                for pass in &snapshot.passes {
                    ui.label(pass_timing_label(pass, snapshot.readbacks));
                }
            }
            _ => {
                ui.label("GPU timing unavailable");
            }
        });
}

/// Same byte count the load log and capture report print, with MiB for
/// reading at a glance.
fn residency_bytes_label(name: &str, bytes: u64) -> String {
    format!(
        "{name}: {:.2} MiB ({bytes} B)",
        bytes as f64 / (1024.0 * 1024.0)
    )
}

/// The probe report as the panel prints it: the mode, each row, the total,
/// each pool's occupancy, then the level-id streams, which the total leaves
/// out because the fluid and glossy meters count them.
fn probe_memory_lines(report: &ReflectionProbeResidencyReport) -> Vec<String> {
    let mut lines = vec![format!(
        "mode: {}",
        report.mode.map_or("no probes", |mode| mode.as_str())
    )];
    lines.extend(
        report
            .allocations
            .iter()
            .map(|row| residency_bytes_label(row.name, row.bytes)),
    );
    lines.push(residency_bytes_label("total", report.total_bytes));
    lines.extend(report.pools.iter().map(|pool| pool_label(*pool)));
    lines.extend(report.index_streams.iter().map(|row| {
        format!(
            "{} (fluid and glossy meters, outside the total)",
            residency_bytes_label(row.name, row.bytes)
        )
    }));
    lines
}

/// `—` for a pass not sampled in the window, so it never reads as zero cost;
/// `(n/N)` when it ran in only some readbacks, since the mean is per run.
fn pass_timing_label(pass: &PassTiming, readbacks: u32) -> String {
    let label = pass.label;
    let timing = match pass.average_ms {
        Some(ms) if pass.sampled_readbacks < readbacks => {
            format!("{ms:.2} ms ({}/{readbacks})", pass.sampled_readbacks)
        }
        Some(ms) => format!("{ms:.2} ms"),
        None => "—".to_string(),
    };
    match pass.malformed_readbacks {
        0 => format!("{label}: {timing}"),
        malformed => format!("{label}: {timing}, {malformed} malformed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(average_ms: Option<f32>, sampled: u32, malformed: u32) -> PassTiming {
        PassTiming {
            label: "forward",
            average_ms,
            sampled_readbacks: sampled,
            malformed_readbacks: malformed,
        }
    }

    // AC 35: the panel prints the probe report's rows, total, per-pool
    // occupancy and the index streams, the last marked outside the total.
    #[test]
    fn probe_memory_lines_print_rows_total_pools_and_index_streams() {
        use super::super::super::reflection_probe_residency::ReflectionProbePoolOccupancy;
        use super::super::super::residency::{
            ResidencyAllocation, ResidencyAllocationShape, ResidencyAllocationState,
        };
        use postretro_level_format::reflection_probes::ReflectionProbeClass;
        let row = |name, bytes| ResidencyAllocation {
            name,
            sources: Vec::new(),
            bytes,
            state: ResidencyAllocationState::Data,
            shape: ResidencyAllocationShape::Buffer {
                binding_bytes: bytes,
            },
        };
        let report = ReflectionProbeResidencyReport {
            allocations: vec![row("probe_world_colour", 1024 * 1024)],
            total_bytes: 1024 * 1024,
            mode: Some(postretro_level_loader::ReflectionProbeStreamingMode::Stream),
            pools: vec![ReflectionProbePoolOccupancy {
                class: ReflectionProbeClass::World,
                slots: 110,
                resident: 12,
                bound: 88,
            }],
            index_streams: vec![row("probe_world_index", 400)],
        };
        assert_eq!(
            probe_memory_lines(&report),
            [
                "mode: stream",
                "probe_world_colour: 1.00 MiB (1048576 B)",
                "total: 1.00 MiB (1048576 B)",
                "world 12/110 slots resident (bound 88)",
                "probe_world_index: 0.00 MiB (400 B) (fluid and glossy meters, outside the total)",
            ]
        );
        assert_eq!(
            probe_memory_lines(&ReflectionProbeResidencyReport::EMPTY),
            ["mode: no probes", "total: 0.00 MiB (0 B)"]
        );
    }

    #[test]
    fn pass_timing_label_distinguishes_unsampled_partial_and_full_passes() {
        assert_eq!(pass_timing_label(&pass(None, 0, 0), 120), "forward: —");
        assert_eq!(
            pass_timing_label(&pass(Some(1.5), 60, 0), 120),
            "forward: 1.50 ms (60/120)"
        );
        assert_eq!(
            pass_timing_label(&pass(Some(1.5), 120, 0), 120),
            "forward: 1.50 ms"
        );
        assert_eq!(
            pass_timing_label(&pass(Some(1.5), 118, 2), 120),
            "forward: 1.50 ms (118/120), 2 malformed"
        );
    }
}
