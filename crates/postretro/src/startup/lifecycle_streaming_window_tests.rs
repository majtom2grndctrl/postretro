//! Streaming window events carry the memory ledger's pool rows: on a Running
//! frame whose drain closes a window, the event's `now.pools` are the rows a
//! memory snapshot lists right after that frame, field for field.
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting) · context/lib/development_guide.md §6.5

use postretro_memory::{Family, HighWaterRead};
use postretro_renderer::MemoryReads;
use postretro_telemetry::Kind;
use serde_json::Value;

use super::lifecycle_commit_tests::CommitCase;
use super::lifecycle_load_tests::beside::{running_frame, running_level};
use super::lifecycle_test_fixtures::{lifecycle_events, telemetry_hub};
use crate::session::level_streaming::LevelStreaming;

/// Longer than a log window, so a frame after this step closes one when
/// anything was counted since the last.
const WINDOW_STEP_SECONDS: f32 = 6.0;

/// Running frames that each may close a window before the test gives up.
const WINDOW_FRAMES: usize = 12;

// Streaming window events carry the snapshot's own pool rows: SH on the
// streamed-SH level, the lightmap and mask pools on the
// textured level. Each event is compared with a snapshot taken after the
// frame that closed it: nothing between the close and the snapshot moves
// those pools, and both reads peek the high-water.
#[test]
fn streaming_events_match_pool_rows_after_drain() {
    let test = "streaming_events_match_pool_rows_after_drain";
    for (case, kind, family) in [
        (
            CommitCase::streamed_sh(),
            Kind::ShStreamingWindow,
            Family::Sh,
        ),
        (
            CommitCase::textured(),
            Kind::LightmapStreamingWindow,
            Family::Lightmap,
        ),
    ] {
        let (hub, _scope) = telemetry_hub();
        let Some((mut app, exit)) = running_level(test, &case) else {
            return;
        };
        let mut seen = windows(&hub, kind).len();
        let mut matched = false;
        for _ in 0..WINDOW_FRAMES {
            let streaming = &mut app.session.as_mut().expect("a session").streaming;
            streaming.advance_clock(WINDOW_STEP_SECONDS);
            running_frame(&mut app, &exit).expect("Running");
            let windows = windows(&hub, kind);
            let closed = windows[seen..]
                .iter()
                .find(|payload| payload["partial"] == Value::Bool(false))
                .cloned();
            seen = windows.len();
            let Some(event) = closed else {
                continue;
            };
            let expected = snapshot_pools(&app, family);
            assert!(
                !expected.is_empty(),
                "{}: the level's {family:?} pools are in the ledger",
                case.label
            );
            assert_eq!(
                event["now"]["pools"],
                Value::Array(expected),
                "{}: the window's pools are the snapshot's rows",
                case.label
            );
            matched = true;
            break;
        }
        assert!(matched, "{}: no {kind:?} window closed", case.label);
    }
}

/// Every streaming window event of `kind` the hub holds, in order.
fn windows(hub: &postretro_telemetry::Hub, kind: Kind) -> Vec<Value> {
    lifecycle_events(hub)
        .into_iter()
        .filter(|event| event.kind == kind)
        .map(|event| event.payload)
        .collect()
}

/// The memory snapshot's pools of `family` as a window event carries them:
/// the same rows, the family implied by the event's kind and each room's
/// run listing left out.
fn snapshot_pools(app: &crate::App, family: Family) -> Vec<Value> {
    let renderer = app.renderer.as_ref().expect("a renderer");
    let mandatory = app
        .running_level_streaming()
        .and_then(LevelStreaming::sh)
        .map(|sh| sh.mandatory_targets());
    let snapshot = renderer.memory_snapshot_with(MemoryReads {
        sh_mandatory_clusters: mandatory.as_deref(),
        high_water: HighWaterRead::Peek,
    });
    snapshot
        .pools
        .iter()
        .filter(|pool| pool.family == family)
        .map(|pool| {
            let mut pool = serde_json::to_value(pool).expect("a pool serializes");
            let fields = pool.as_object_mut().expect("a pool is an object");
            fields.remove("family");
            for row in fields["rows"].as_array_mut().expect("rows") {
                let room = row["room"].as_object_mut().expect("a room");
                room.remove("runs");
                room.remove("listed_all");
            }
            pool
        })
        .collect()
}
