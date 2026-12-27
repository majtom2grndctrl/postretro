use super::*;
use postretro_level_format::lightmap_pool::PerPool;

// A streamed capture records the residency counters under
// `lightmap_streaming.counters`, field for field.
#[test]
fn lightmap_streaming_counters_serialize_every_measured_field() {
    let live = postretro_renderer::LightmapStreamingLiveDiagnostics {
        lead_metres: 16.0,
        resident_lightmap_bytes: 1,
        resident_shadowmask_bytes: 2,
        mandatory_blocks: 3,
        mandatory_lightmap_bytes: 4,
        mandatory_shadowmask_bytes: 5,
        pool_bytes: PerPool {
            lightmap: 6,
            mask: 21,
        },
        peak_pool_layers: PerPool {
            lightmap: 7,
            mask: 22,
        },
        repacks: PerPool {
            lightmap: 8,
            mask: 23,
        },
        compactions: PerPool {
            lightmap: 25,
            mask: 26,
        },
        compaction_rollbacks: PerPool {
            lightmap: 27,
            mask: 28,
        },
        growths: PerPool {
            lightmap: 9,
            mask: 24,
        },
        growth_transient_peak_bytes: 10,
        last_drain_install_micros: 11,
        max_drain_install_micros: 12,
        lightmap_bytes_read: 13,
        shadowmask_bytes_read: 14,
        drawn_outside_baked_set: 15,
        drawn_not_resident: 16,
        mirror_misses: 51,
        miss_buckets: postretro_renderer::LightmapMissBuckets {
            outside_reach: 31,
            read_in_flight: 32,
            waiting_on_permit: 33,
            waiting_on_in_hand_cap: 34,
            held_by_drain_budget: 35,
            awaiting_renderer_drain: 36,
            deferred_by_pool: 37,
            waiting_on_hold: 40,
            waiting_on_stream: 45,
            cut_by_frame_budget: 46,
            refused: 38,
            failed: 39,
        },
        failed_installs: 17,
        failed_reads: 18,
        refusals: 19,
        deferrals: 20,
        holds: 41,
        hold_deferrals: 42,
        longest_hold_frames: 43,
        holds_past_ceiling: 44,
        resize_holds_past_ceiling: 47,
        growth_waits: 48,
        longest_growth_wait_frames: 49,
        growth_waits_past_ceiling: 50,
        ..Default::default()
    };
    let json = serde_json::to_value(LightmapStreamingReportJson::from(
        CaptureLightmapResidency {
            mode: super::super::lightmap::CaptureLightmapMode::Stream,
            block_count: 198,
            resident_blocks: 41,
            forced_missing_blocks: 0,
            pool_layers: Some(PerPool {
                lightmap: 7,
                mask: 22,
            }),
            counters: Some(live),
        },
    ))
    .unwrap();
    // Two literals: one would pass `json!`'s recursion limit.
    let mut expected = serde_json::json!({
        "lead_metres": 16.0,
        "resident_lightmap_bytes": 1,
        "resident_shadowmask_bytes": 2,
        "mandatory_blocks": 3,
        "mandatory_lightmap_bytes": 4,
        "mandatory_shadowmask_bytes": 5,
        "pool_bytes": 6,
        "mask_pool_bytes": 21,
        "peak_pool_layers": 7,
        "mask_peak_pool_layers": 22,
        "repacks": 8,
        "mask_repacks": 23,
        "compactions": 25,
        "mask_compactions": 26,
        "compaction_rollbacks": 27,
        "mask_compaction_rollbacks": 28,
        "growths": 9,
        "mask_growths": 24,
        "growth_transient_peak_bytes": 10,
        "last_drain_install_micros": 11,
        "max_drain_install_micros": 12,
        "lightmap_bytes_read": 13,
        "shadowmask_bytes_read": 14,
    });
    let misses = serde_json::json!({
        "visible_misses_outside_baked_set": 15,
        "visible_misses_not_resident": 16,
        "mirror_misses": 51,
        "miss_unit": "block-frames",
        "miss_outside_reach": 31,
        "miss_read_in_flight": 32,
        "miss_waiting_on_permit": 33,
        "miss_waiting_on_in_hand_cap": 34,
        "miss_held_by_drain_budget": 35,
        "miss_awaiting_renderer_drain": 36,
        "miss_deferred_by_pool": 37,
        "miss_waiting_on_hold": 40,
        "miss_waiting_on_stream": 45,
        "miss_cut_by_frame_budget": 46,
        "miss_refused": 38,
        "miss_failed": 39,
        "failed_installs": 17,
        "failed_reads": 18,
        "refusals": 19,
        "deferrals": 20,
        "holds": 41,
        "hold_deferrals": 42,
        "longest_hold_frames": 43,
        "holds_past_ceiling": 44,
        "resize_holds_past_ceiling": 47,
        "growth_waits": 48,
        "longest_growth_wait_frames": 49,
        "growth_waits_past_ceiling": 50,
    });
    let serde_json::Value::Object(misses) = misses else {
        unreachable!("an object literal")
    };
    expected
        .as_object_mut()
        .expect("an object literal")
        .extend(misses);
    assert_eq!(json["counters"], expected);
    assert_eq!(json["mode"], "stream");
}
