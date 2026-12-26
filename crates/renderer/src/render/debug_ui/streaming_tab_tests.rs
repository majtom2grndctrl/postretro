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
        mirror_misses: 6,
        last_frame_drawn_not_resident: 1,
        miss_buckets: crate::render::LightmapMissBuckets {
            outside_reach: 1,
            read_in_flight: 2,
            waiting_on_permit: 3,
            waiting_on_in_hand_cap: 4,
            held_by_drain_budget: 5,
            awaiting_renderer_drain: 6,
            deferred_by_pool: 7,
            waiting_on_hold: 10,
            waiting_on_stream: 11,
            cut_by_frame_budget: 12,
            refused: 8,
            failed: 9,
        },
        holds: 2,
        hold_deferrals: 11,
        longest_hold_frames: 30,
        holds_past_ceiling: 1,
        resize_holds_past_ceiling: 5,
        growth_waits: 6,
        longest_growth_wait_frames: 7,
        growth_waits_past_ceiling: 8,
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
        value("Residency", "Optional mirror's misses, block-frames"),
        "6"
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
            "Not resident, block-frames: budget / renderer drain / deferred / hold / \
             stream / frame budget / refused / failed"
        ),
        "5 / 6 / 7 / 10 / 11 / 12 / 8 / 9"
    );
    assert_eq!(
        value(
            "Residency",
            "Level holds (pairs waited, longest frames, past ceiling, resizes past it)"
        ),
        "2 (11, 30, 1, 5)"
    );
    assert_eq!(
        value(
            "Residency",
            "Growths made to wait (longest frames, past ceiling)"
        ),
        "6 (7, 8)"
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
            waiting_on_stream: 7,
            ..Default::default()
        },
        mirror_misses: 9,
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
    // The wait's bucket beside the others (AC 35).
    assert_eq!(
        value(
            "Installs",
            "Miss episodes: budget / stream / compose / failed / device limit / map cap"
        ),
        "0 / 7 / 0 / 0 / 5 / 0"
    );
    assert_eq!(value("Installs", "Optional mirror's miss episodes"), "9");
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
