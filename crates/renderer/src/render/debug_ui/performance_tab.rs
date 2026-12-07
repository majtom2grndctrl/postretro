// Performance tab: CPU stage timing, the memory ledger block, lightmap memory rows and GPU
// pass timing.
// See: context/lib/rendering_pipeline.md §12

use super::super::Renderer;
use super::super::frame_timing::{FrameTimingSnapshot, PassTiming};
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
