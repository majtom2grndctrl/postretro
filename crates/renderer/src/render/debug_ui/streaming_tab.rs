//! Streaming tab: SH cluster residency and lightmap cell-block residency
//! gauges, cumulative counters, the level's lead L lever and the play drain
//! cap lever.
//!
//! Rows are built as plain label/value strings first so the grouping and
//! formatting are testable without an egui context.

use super::super::Renderer;
#[cfg(test)]
use super::super::ShComposePassDiagnostics;
use super::super::ShStreamingLiveDiagnostics;
use super::super::{LightmapStreamingLiveDiagnostics, StreamingReachLever};
use super::drain_cap_lever::{StreamingDrainCapLever, draw_drain_cap_lever};
use super::memory_block::{MemoryFeed, draw_rows, pool_rows};

/// The Streaming tab's lightmap input: the live counters, shown read-only.
#[derive(Debug)]
pub struct LightmapStreamingTab<'a> {
    pub diagnostics: &'a LightmapStreamingLiveDiagnostics,
}

pub(super) fn draw_streaming_tab(
    ui: &mut egui::Ui,
    renderer: &mut Renderer,
    diagnostics: Option<&ShStreamingLiveDiagnostics>,
    lightmap: Option<LightmapStreamingTab<'_>>,
    reach: Option<&mut StreamingReachLever>,
    drain_cap: &mut StreamingDrainCapLever,
    memory: MemoryFeed<'_>,
) {
    // The reach is the level's, not a resource's: present for a level that
    // streams SH alone and after a lightmap decline.
    if let Some(reach) = reach {
        ui.label("Lead L (m)");
        let max_lead = reach.max_lead_metres.max(0.0);
        ui.add(egui::Slider::new(&mut reach.lead_metres, 0.0..=max_lead).step_by(0.5));
        ui.label(
            egui::RichText::new("Dev-tools lever: one reach for SH and lightmap, next frame.")
                .weak(),
        );
        ui.separator();
    }
    draw_drain_cap_lever(ui, drain_cap);
    ui.separator();
    egui::CollapsingHeader::new("Lightmap blocks")
        .default_open(true)
        .show(ui, |ui| match lightmap {
            Some(tab) => draw_lightmap_streaming(ui, tab),
            None => {
                ui.label("Lightmap streaming inactive");
            }
        });
    ui.separator();
    draw_sh_streaming(ui, renderer, diagnostics, memory);
}

fn draw_lightmap_streaming(ui: &mut egui::Ui, tab: LightmapStreamingTab<'_>) {
    for section in lightmap_sections(tab.diagnostics) {
        egui::CollapsingHeader::new(section.title)
            .id_salt(("lightmap_streaming", section.title))
            .default_open(true)
            .show(ui, |ui| {
                egui::Grid::new(("lightmap_streaming_grid", section.title))
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for (label, value) in &section.rows {
                            ui.label(*label);
                            ui.label(egui::RichText::new(value).monospace());
                            ui.end_row();
                        }
                    });
            });
    }
}

fn draw_sh_streaming(
    ui: &mut egui::Ui,
    renderer: &mut Renderer,
    diagnostics: Option<&ShStreamingLiveDiagnostics>,
    mut memory: MemoryFeed<'_>,
) {
    let mut force_full_resident = renderer.force_full_resident_sh_compose();
    if ui
        .checkbox(
            &mut force_full_resident,
            "Force full-resident SH compose (exactness oracle)",
        )
        .changed()
    {
        renderer.set_force_full_resident_sh_compose(force_full_resident);
    }
    let Some(diagnostics) = diagnostics else {
        ui.label("SH streaming inactive");
        return;
    };
    for section in streaming_sections(diagnostics) {
        egui::CollapsingHeader::new(section.title)
            .default_open(true)
            .show(ui, |ui| {
                egui::Grid::new(("sh_streaming_grid", section.title))
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for (label, value) in &section.rows {
                            ui.label(*label);
                            ui.label(egui::RichText::new(value).monospace());
                            ui.end_row();
                        }
                    });
            });
    }
    // The pools as the memory ledger states them, every figure physical:
    // the same snapshot the Performance tab's memory block shows, read on
    // its cadence, never per frame.
    egui::CollapsingHeader::new("Pools (physical bytes)")
        .id_salt("sh_streaming_pools")
        .default_open(true)
        .show(ui, |ui| {
            memory.refresh(renderer);
            let rows = memory.panel.snapshot().map_or_else(Vec::new, |snapshot| {
                pool_rows(
                    snapshot
                        .pools
                        .iter()
                        .filter(|pool| pool.family == postretro_memory::Family::Sh),
                )
            });
            draw_rows(ui, "sh_streaming_pool_grid", &rows);
        });
}

struct StreamingSection {
    title: &'static str,
    rows: Vec<(&'static str, String)>,
}

fn streaming_sections(d: &ShStreamingLiveDiagnostics) -> [StreamingSection; 5] {
    [
        StreamingSection {
            title: "Residency",
            rows: vec![
                ("Target clusters", d.target_clusters.to_string()),
                ("Lead clusters", d.lead_clusters.to_string()),
                ("Sampleable clusters", d.sampleable_clusters.to_string()),
                ("Queued clusters", d.queued_clusters.to_string()),
                ("Ready clusters", d.ready_clusters.to_string()),
                ("Permits in use", d.permits_in_use.to_string()),
                // Physical bytes. Live, high-water and free room sit in the
                // physical pool rows below; the source-unit occupancy is
                // never set against this figure.
                ("Pool capacity", format_bytes(d.active_capacity_bytes)),
            ],
        },
        StreamingSection {
            title: "I/O",
            rows: vec![
                ("Physical reads", d.reads_issued.to_string()),
                (
                    "Coalesced reads",
                    format!(
                        "{} ({} of reads)",
                        d.coalesced_reads,
                        format_percent(d.coalesced_reads, d.reads_issued),
                    ),
                ),
                ("Read bytes", format_bytes(d.read_bytes)),
                (
                    "Gap bytes",
                    format!(
                        "{} ({} of read)",
                        format_bytes(d.gap_bytes),
                        format_percent(d.gap_bytes, d.read_bytes),
                    ),
                ),
                (
                    "Read latency p50/p95/max",
                    format!(
                        "{:.2} / {:.2} / {:.2} ms",
                        d.read_latency_p50_ms, d.read_latency_p95_ms, d.read_latency_max_ms,
                    ),
                ),
                (
                    "Decode latency max",
                    format!("{:.2} ms", d.decode_latency_max_ms),
                ),
                (
                    "Discarded reads",
                    format!(
                        "{} ({})",
                        d.discarded_reads,
                        format_bytes(d.discarded_read_bytes),
                    ),
                ),
                ("Cancelled requests", d.cancelled_requests.to_string()),
            ],
        },
        StreamingSection {
            title: "Installs",
            rows: vec![
                ("Installs", d.installs.to_string()),
                ("Evictions", d.evictions.to_string()),
                ("Miss episodes", d.misses.to_string()),
                (
                    "Miss episodes: reach / pressure / in flight",
                    format!(
                        "{} / {} / {}",
                        d.miss_buckets.outside_reach,
                        d.miss_buckets.trimmed_by_pressure,
                        d.miss_buckets.read_in_flight,
                    ),
                ),
                (
                    "Miss episodes: budget / compose / failed / device limit / map cap",
                    format!(
                        "{} / {} / {} / {} / {}",
                        d.miss_buckets.held_by_drain_budget,
                        d.miss_buckets.awaiting_compose,
                        d.miss_buckets.failed,
                        d.miss_buckets.device_limited,
                        d.miss_buckets.at_whole_map_cap,
                    ),
                ),
                ("Re-reads", d.rereads.to_string()),
                ("Retries", d.retries.to_string()),
                ("Decoded installed", format_bytes(d.decoded_bytes_installed)),
                (
                    "Decoded last/max drain",
                    format!(
                        "{} / {}",
                        format_bytes(d.last_drain_decoded_bytes),
                        format_bytes(d.max_drain_decoded_bytes),
                    ),
                ),
                ("Budget-limited drains", d.budget_limited_drains.to_string()),
                (
                    "Install CPU last/max drain",
                    format!(
                        "{} / {}",
                        format_micros(d.install_cpu_last_drain_micros),
                        format_micros(d.install_cpu_max_drain_micros),
                    ),
                ),
                (
                    "Install CPU max steady drain",
                    format_micros(d.install_cpu_max_steady_drain_micros),
                ),
                (
                    "Install CPU total",
                    format_micros(d.install_cpu_total_micros),
                ),
            ],
        },
        StreamingSection {
            title: "Pool growth",
            rows: vec![
                ("Growth events", d.pool_growth_events.to_string()),
                ("Capacity added", format_bytes(d.pool_growth_bytes)),
                ("Growth CPU", format_micros(d.pool_growth_cpu_micros)),
            ],
        },
        StreamingSection {
            title: "Compose (current frame)",
            rows: vec![
                (
                    "Indirect rows/dispatches",
                    format!(
                        "{} / {}",
                        d.indirect_compose.rows_composed, d.indirect_compose.dispatches
                    ),
                ),
                (
                    "Indirect lagged composed/remaining",
                    format!(
                        "{} / {}",
                        d.indirect_compose.lagged_rows_composed,
                        d.indirect_compose.resident_rows_still_lagging
                    ),
                ),
                (
                    "Static direct rows/dispatches",
                    format!(
                        "{} / {}",
                        d.static_direct_compose.rows_composed, d.static_direct_compose.dispatches
                    ),
                ),
                (
                    "Static direct lagged composed/remaining",
                    format!(
                        "{} / {}",
                        d.static_direct_compose.lagged_rows_composed,
                        d.static_direct_compose.resident_rows_still_lagging
                    ),
                ),
                (
                    "Animated direct rows/dispatches",
                    format!(
                        "{} / {}",
                        d.animated_direct_compose.rows_composed,
                        d.animated_direct_compose.dispatches
                    ),
                ),
                (
                    "Animated direct lagged composed/remaining",
                    format!(
                        "{} / {}",
                        d.animated_direct_compose.lagged_rows_composed,
                        d.animated_direct_compose.resident_rows_still_lagging
                    ),
                ),
                ("CPU planning", format_micros(d.compose_planning_cpu_micros)),
            ],
        },
    ]
}

fn lightmap_sections(d: &LightmapStreamingLiveDiagnostics) -> [StreamingSection; 4] {
    let split = |lightmap: u64, shadowmask: u64| {
        format!(
            "{} (id 22 {}, id 42 {})",
            format_bytes(lightmap + shadowmask),
            format_bytes(lightmap),
            format_bytes(shadowmask),
        )
    };
    [
        StreamingSection {
            title: "Residency",
            rows: vec![
                (
                    "Resident blocks",
                    format!("{} of {}", d.resident_blocks, d.block_count),
                ),
                (
                    "Resident bytes",
                    split(d.resident_lightmap_bytes, d.resident_shadowmask_bytes),
                ),
                ("Mandatory blocks", d.mandatory_blocks.to_string()),
                (
                    "Mandatory bytes",
                    split(d.mandatory_lightmap_bytes, d.mandatory_shadowmask_bytes),
                ),
                (
                    "Visible misses, block-frames (outside set / not resident)",
                    format!(
                        "{} / {} (last frame {} / {})",
                        d.drawn_outside_baked_set,
                        d.drawn_not_resident,
                        d.last_frame_drawn_outside_baked_set,
                        d.last_frame_drawn_not_resident,
                    ),
                ),
                (
                    "Not resident, block-frames: reach / in flight / permit / in-hand cap",
                    format!(
                        "{} / {} / {} / {}",
                        d.miss_buckets.outside_reach,
                        d.miss_buckets.read_in_flight,
                        d.miss_buckets.waiting_on_permit,
                        d.miss_buckets.waiting_on_in_hand_cap,
                    ),
                ),
                (
                    "Not resident, block-frames: budget / renderer drain / deferred / refused / \
                     failed",
                    format!(
                        "{} / {} / {} / {} / {}",
                        d.miss_buckets.held_by_drain_budget,
                        d.miss_buckets.awaiting_renderer_drain,
                        d.miss_buckets.deferred_by_pool,
                        d.miss_buckets.refused,
                        d.miss_buckets.failed,
                    ),
                ),
            ],
        },
        StreamingSection {
            title: "Pool",
            rows: vec![
                (
                    "Layers (peak)",
                    format!(
                        "{} ({})",
                        d.pool_layers.lightmap, d.peak_pool_layers.lightmap
                    ),
                ),
                (
                    "Mask layers (peak)",
                    format!("{} ({})", d.pool_layers.mask, d.peak_pool_layers.mask),
                ),
                ("Pool bytes", format_bytes(d.pool_bytes.lightmap)),
                ("Mask pool bytes", format_bytes(d.pool_bytes.mask)),
                (
                    "Retiring bytes",
                    format_bytes(d.retiring_pool_bytes.lightmap),
                ),
                (
                    "Mask retiring bytes",
                    format_bytes(d.retiring_pool_bytes.mask),
                ),
                (
                    "Growth transient peak",
                    format_bytes(d.growth_transient_peak_bytes),
                ),
                (
                    "Band headroom (texels)",
                    d.band_headroom_texels.lightmap.to_string(),
                ),
                (
                    "Mask band headroom (texels)",
                    d.band_headroom_texels.mask.to_string(),
                ),
                (
                    "Repacks (mask)",
                    format!("{} ({})", d.repacks.lightmap, d.repacks.mask),
                ),
                (
                    "Compactions (mask)",
                    format!("{} ({})", d.compactions.lightmap, d.compactions.mask),
                ),
                (
                    "Compaction rollbacks (mask)",
                    format!(
                        "{} ({})",
                        d.compaction_rollbacks.lightmap, d.compaction_rollbacks.mask
                    ),
                ),
                (
                    "Growths (mask)",
                    format!("{} ({})", d.growths.lightmap, d.growths.mask),
                ),
            ],
        },
        StreamingSection {
            title: "Reads",
            rows: vec![
                ("Pairs requested", d.reads_requested.to_string()),
                ("Physical reads", d.physical_reads.to_string()),
                (
                    "Bytes read",
                    split(d.lightmap_bytes_read, d.shadowmask_bytes_read),
                ),
                ("In flight", format_bytes(d.in_flight_read_bytes)),
                ("Failed reads", d.failed_reads.to_string()),
                ("Cancelled reads", d.cancelled_reads.to_string()),
            ],
        },
        StreamingSection {
            title: "Installs",
            rows: vec![
                ("Installs", d.installs.to_string()),
                ("Evictions", d.evictions.to_string()),
                ("Refusals", d.refusals.to_string()),
                ("Deferrals", d.deferrals.to_string()),
                ("Failed installs", d.failed_installs.to_string()),
                (
                    "Install CPU last/max drain",
                    format!(
                        "{} / {}",
                        format_micros(d.last_drain_install_micros),
                        format_micros(d.max_drain_install_micros),
                    ),
                ),
            ],
        },
    ]
}

/// Binary units, one decimal place above bytes.
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = UNITS[0];
    for next in &UNITS[1..] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

fn format_micros(micros: u64) -> String {
    if micros < 1_000 {
        format!("{micros} µs")
    } else if micros < 1_000_000 {
        format!("{:.2} ms", micros as f64 / 1_000.0)
    } else {
        format!("{:.2} s", micros as f64 / 1_000_000.0)
    }
}

/// `part` as a whole percentage of `whole`; a dash when `whole` is zero.
fn format_percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "-".to_string();
    }
    format!("{:.0}%", part as f64 * 100.0 / whole as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_render_cpu::lightmap_pool::PerPool;

    #[test]
    fn bytes_format_in_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(8 * 1024 * 1024), "8.0 MiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024 / 2), "1.5 GiB");
    }

    #[test]
    fn install_times_scale_from_micros_to_seconds() {
        assert_eq!(format_micros(850), "850 µs");
        assert_eq!(format_micros(12_345), "12.35 ms");
        assert_eq!(format_micros(3_210_000), "3.21 s");
    }

    #[test]
    fn percentages_tolerate_an_empty_denominator() {
        assert_eq!(format_percent(5, 0), "-");
        assert_eq!(format_percent(1, 4), "25%");
    }

    #[test]
    fn lightmap_sections_split_bytes_by_section_and_show_misses_and_each_pools_work() {
        let diagnostics = LightmapStreamingLiveDiagnostics {
            block_count: 198,
            resident_blocks: 41,
            resident_lightmap_bytes: 1024 * 1024,
            resident_shadowmask_bytes: 2 * 1024 * 1024,
            drawn_outside_baked_set: 3,
            drawn_not_resident: 5,
            last_frame_drawn_not_resident: 1,
            miss_buckets: crate::render::LightmapMissBuckets {
                outside_reach: 1,
                read_in_flight: 2,
                waiting_on_permit: 3,
                waiting_on_in_hand_cap: 4,
                held_by_drain_budget: 5,
                awaiting_renderer_drain: 6,
                deferred_by_pool: 7,
                refused: 8,
                failed: 9,
            },
            pool_layers: PerPool {
                lightmap: 7,
                mask: 3,
            },
            peak_pool_layers: PerPool {
                lightmap: 9,
                mask: 4,
            },
            repacks: PerPool {
                lightmap: 6,
                mask: 5,
            },
            compactions: PerPool {
                lightmap: 2,
                mask: 3,
            },
            compaction_rollbacks: PerPool {
                lightmap: 0,
                mask: 1,
            },
            ..LightmapStreamingLiveDiagnostics::default()
        };
        let sections = lightmap_sections(&diagnostics);
        let value = |title: &str, label: &str| {
            sections
                .iter()
                .find(|section| section.title == title)
                .and_then(|section| section.rows.iter().find(|(row, _)| *row == label))
                .map(|(_, value)| value.clone())
                .unwrap()
        };
        assert_eq!(value("Residency", "Resident blocks"), "41 of 198");
        assert_eq!(
            value("Residency", "Resident bytes"),
            "3.0 MiB (id 22 1.0 MiB, id 42 2.0 MiB)"
        );
        assert_eq!(
            value(
                "Residency",
                "Visible misses, block-frames (outside set / not resident)"
            ),
            "3 / 5 (last frame 0 / 1)"
        );
        assert_eq!(
            value(
                "Residency",
                "Not resident, block-frames: reach / in flight / permit / in-hand cap"
            ),
            "1 / 2 / 3 / 4"
        );
        assert_eq!(
            value(
                "Residency",
                "Not resident, block-frames: budget / renderer drain / deferred / refused / \
                 failed"
            ),
            "5 / 6 / 7 / 8 / 9"
        );
        assert_eq!(value("Pool", "Layers (peak)"), "7 (9)");
        assert_eq!(value("Pool", "Mask layers (peak)"), "3 (4)");
        assert_eq!(value("Pool", "Repacks (mask)"), "6 (5)");
        assert_eq!(value("Pool", "Compactions (mask)"), "2 (3)");
        assert_eq!(value("Pool", "Compaction rollbacks (mask)"), "0 (1)");
    }

    #[test]
    fn sections_group_gauges_io_installs_growth_and_compose() {
        let diagnostics = ShStreamingLiveDiagnostics {
            miss_buckets: crate::render::ShMissBuckets {
                device_limited: 5,
                ..Default::default()
            },
            reads_issued: 8,
            coalesced_reads: 2,
            active_capacity_bytes: 4 * 1024 * 1024,
            logical_occupancy_bytes: 1024 * 1024,
            pool_growth_events: 3,
            pool_growth_bytes: 2048,
            install_cpu_last_drain_micros: 420,
            install_cpu_max_drain_micros: 1_500,
            install_cpu_max_steady_drain_micros: 600,
            pool_growth_cpu_micros: 900,
            indirect_compose: ShComposePassDiagnostics {
                rows_composed: 27,
                entry_rows_composed: 26,
                dispatches: 1,
                lagged_rows_composed: 8,
                resident_rows_still_lagging: 6,
            },
            static_direct_compose: ShComposePassDiagnostics {
                rows_composed: 4,
                entry_rows_composed: 3,
                dispatches: 1,
                lagged_rows_composed: 2,
                resident_rows_still_lagging: 3,
            },
            animated_direct_compose: ShComposePassDiagnostics {
                rows_composed: 19,
                entry_rows_composed: 18,
                dispatches: 2,
                lagged_rows_composed: 7,
                resident_rows_still_lagging: 5,
            },
            compose_planning_cpu_micros: 1_250,
            ..ShStreamingLiveDiagnostics::default()
        };
        let sections = streaming_sections(&diagnostics);
        let titles: Vec<_> = sections.iter().map(|section| section.title).collect();
        assert_eq!(
            titles,
            [
                "Residency",
                "I/O",
                "Installs",
                "Pool growth",
                "Compose (current frame)"
            ]
        );

        let value = |title: &str, label: &str| {
            sections
                .iter()
                .find(|section| section.title == title)
                .and_then(|section| section.rows.iter().find(|(row, _)| *row == label))
                .map(|(_, value)| value.clone())
                .unwrap()
        };
        // Capacity is physical; the source-unit occupancy is never shown as
        // a share of it.
        assert_eq!(value("Residency", "Pool capacity"), "4.0 MiB");
        let residency = &sections[0].rows;
        assert!(
            residency
                .iter()
                .all(|(label, value)| !label.contains("ogical") && !value.contains('%')),
            "{residency:?}"
        );
        assert_eq!(
            value(
                "Installs",
                "Miss episodes: budget / compose / failed / device limit / map cap"
            ),
            "0 / 0 / 0 / 5 / 0"
        );
        assert_eq!(value("I/O", "Coalesced reads"), "2 (25% of reads)");
        assert_eq!(
            value("Installs", "Install CPU last/max drain"),
            "420 µs / 1.50 ms"
        );
        assert_eq!(value("Installs", "Install CPU max steady drain"), "600 µs");
        assert_eq!(value("Pool growth", "Growth events"), "3");
        assert_eq!(value("Pool growth", "Capacity added"), "2.0 KiB");
        assert_eq!(value("Pool growth", "Growth CPU"), "900 µs");
        assert_eq!(
            value("Compose (current frame)", "Indirect rows/dispatches"),
            "27 / 1"
        );
        assert_eq!(
            value(
                "Compose (current frame)",
                "Static direct lagged composed/remaining"
            ),
            "2 / 3"
        );
        assert_eq!(
            value("Compose (current frame)", "Animated direct rows/dispatches"),
            "19 / 2"
        );
        assert_eq!(value("Compose (current frame)", "CPU planning"), "1.25 ms");
    }
}
