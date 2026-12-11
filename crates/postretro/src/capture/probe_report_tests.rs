// The capture report's probe block: mode, rows and total, each pool's slots, resident count,
// bound and preload refusals, and the level-id streams outside the total.
// See: context/lib/rendering_pipeline.md §7.8

use postretro_level_format::reflection_probes::ReflectionProbeClass::{Water, World};
use postretro_level_loader::ReflectionProbeStreamingMode;

use super::probes::CaptureProbeResidency;
use super::report_residency::ReflectionProbeResidencyReportJson;
use crate::probe_streaming::tables::PerClass;
use crate::render::{
    ReflectionProbePoolOccupancy, ReflectionProbeResidencyReport, ResidencyAllocation,
    ResidencyAllocationShape, ResidencyAllocationState,
};
use crate::session::probe_residency::ProbePreloadSummary;

fn row(name: &'static str, bytes: u64) -> ResidencyAllocation {
    ResidencyAllocation {
        name,
        sources: Vec::new(),
        bytes,
        state: ResidencyAllocationState::Data,
        shape: ResidencyAllocationShape::Buffer {
            binding_bytes: bytes,
        },
    }
}

fn streamed_report() -> ReflectionProbeResidencyReport {
    ReflectionProbeResidencyReport {
        allocations: vec![row("probe_world_colour", 1000)],
        total_bytes: 1000,
        mode: Some(ReflectionProbeStreamingMode::Stream),
        pools: vec![
            ReflectionProbePoolOccupancy {
                class: Water,
                slots: 0,
                resident: 0,
                bound: 0,
            },
            ReflectionProbePoolOccupancy {
                class: World,
                slots: 110,
                resident: 110,
                bound: 88,
            },
        ],
        index_streams: vec![row("probe_fluid_index", 40), row("probe_world_index", 400)],
    }
}

// A streamed capture names its refused probes, per pool
// and in all, beside each pool's slots, resident count and bound, and the
// drawn world probes a pose outside any camera cell leaves undemanded; the
// level-id streams appear with their bytes, outside the total.
#[test]
fn a_streamed_capture_reports_pools_refused_probes_and_index_streams() {
    let preload = CaptureProbeResidency {
        streamed: Some(ProbePreloadSummary {
            slots: PerClass {
                water: 0,
                world: 110,
            },
            bounds: PerClass {
                water: 0,
                world: 88,
            },
            settle_set: PerClass {
                water: 0,
                world: 117,
            },
            installed: PerClass {
                water: 0,
                world: 110,
            },
            refused: PerClass { water: 0, world: 7 },
            undemanded_without_cell: 3,
        }),
    };
    let json = serde_json::to_value(ReflectionProbeResidencyReportJson::new(
        streamed_report(),
        preload,
    ))
    .unwrap();
    assert_eq!(json["mode"], "stream");
    assert_eq!(json["total_bytes"], 1000);
    assert_eq!(json["refused_probes"], 7);
    assert_eq!(json["undemanded_without_cell"], 3);
    assert_eq!(json["index_stream_bytes"], 440);
    assert_eq!(json["index_streams"][1]["name"], "probe_world_index");
    let world = &json["pools"][1];
    assert_eq!(world["class"], "world");
    assert_eq!(
        (
            &world["slots"],
            &world["resident"],
            &world["bound"],
            &world["refused"]
        ),
        (
            &serde_json::json!(110),
            &serde_json::json!(110),
            &serde_json::json!(88),
            &serde_json::json!(7)
        )
    );

    // All-resident refuses nothing and names no refusal.
    let resident = serde_json::to_value(ReflectionProbeResidencyReportJson::new(
        streamed_report(),
        CaptureProbeResidency::default(),
    ))
    .unwrap();
    assert!(resident.get("refused_probes").is_none());
    assert!(resident.get("undemanded_without_cell").is_none());
    assert!(resident["pools"][1].get("refused").is_none());
}
