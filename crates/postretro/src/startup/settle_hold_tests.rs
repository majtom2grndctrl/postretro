// The settle hold: its decision, its timeout and the share of the bar it moves.
// See: context/lib/boot_sequence.md §1 (Settling)

use postretro_entities::slot_table::SlotValue;
use postretro_level_loader::LoadPhase;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::startup::BootState;
use crate::startup::settling_test_fixtures::{
    BUNDLE_SHARE, TIMEOUT_WARNING, progress, release, report, settling_app, unsettled,
};

// A settle on the deadline frame is a settle, not a timeout.
#[test]
fn settle_on_deadline_frame_releases_without_warning() {
    let settled = report(ResourceSettle::Settled, ResourceSettle::NotStreamed);
    assert_eq!(
        settle_decision(settled, SETTLE_TIMEOUT),
        Some(SettleRelease::Settled)
    );
    assert_eq!(
        settle_decision(settled, SETTLE_TIMEOUT - Duration::from_millis(1)),
        Some(SettleRelease::Settled)
    );
    let pending = report(ResourceSettle::Unsettled(2), ResourceSettle::NotAsked);
    assert_eq!(
        settle_decision(pending, SETTLE_TIMEOUT - Duration::from_millis(1)),
        None
    );
    assert_eq!(
        settle_decision(pending, SETTLE_TIMEOUT),
        Some(SettleRelease::TimedOut(pending))
    );
}

// A growing shortfall holds the bar; a shrinking one advances it;
// a release fills it. Settling's units go to the load's Settling phase.
#[test]
fn settle_progress_is_monotone_and_reaches_one_before_reveal() {
    let started = Instant::now();
    let mut app = settling_app(started);
    let shown = |app: &App| match progress(app) {
        SlotValue::Number(shown) => shown,
        other => panic!("progress is a number: {other:?}"),
    };
    app.advance_settle(unsettled(4), started);
    let start = shown(&app);
    assert!((start - BUNDLE_SHARE).abs() < 1e-5, "{start}");
    app.advance_settle(unsettled(2), started);
    let half = shown(&app);
    assert!(half > start && half < 1.0, "{half}");
    let counter = app.loading_screen_progress().unwrap();
    assert_eq!(counter.phase(LoadPhase::Settling).counts(), (2, 4));
    // A shortfall that grows stalls the bar instead of moving it back.
    app.advance_settle(unsettled(8), started);
    assert_eq!(shown(&app), half);
    app.advance_settle(
        report(ResourceSettle::Unsettled(3), ResourceSettle::NotStreamed),
        started + SETTLE_TIMEOUT,
    );
    assert!(release(&app).is_some(), "timed out");
    assert_eq!(shown(&app), 1.0, "a timed-out release fills the bar too");
    assert!(counter.is_finished());
}

#[test]
fn device_limited_mandatory_sh_reveals_into_running_only_at_timeout() {
    use crate::render::LevelSetId;
    use crate::session::level_streaming::WantedStreaming;
    use crate::session::level_streaming::test_fixture::OneLoadFrame;
    use crate::session::sh_residency::ShStreamingSession;
    use crate::sh_streaming::sync_manifest_test_fixture;
    use crate::streaming::load::LoadRank;
    use postretro_level_loader::{ShDrainOutcome, ShStreamingMode};
    use postretro_stage_timing::StageFrame;
    use postretro_visibility::{VisibilityPath, VisibleCells};
    use std::sync::Arc;

    let (_temp, path) = sync_manifest_test_fixture::write_one_cluster_prl();
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = Arc::clone(world.sh_stream_manifest().unwrap());
    let started = Instant::now();
    let mut app = settling_app(started);
    let capture = LogCapture::start();
    let streaming = &mut app.session.as_mut().unwrap().streaming;
    let set = LevelSetId::for_test(1);
    streaming
        .install_empty(LoadRank::Running, set)
        .ensure_sessions(
            WantedStreaming {
                sh: Some((&manifest, ShStreamingMode::SyncProof)),
                lightmap: None,
                cluster_directory: world.cluster_directory(),
                residency_set: None,
                probe: None,
            },
            |manifest, _, hints, _| ShStreamingSession::from_manifest(manifest, hints.unwrap()),
        )
        .unwrap();
    let cpu = StageFrame::default();
    let visible = VisibleCells::Culled(vec![0]);
    let frame = OneLoadFrame {
        visible_cells: &visible,
        main_visible_cells: &visible,
        sh_visible_cells: &visible,
        camera_cell: Some(0),
        path: VisibilityPath::PrlPortal { walk_reach: 0 },
        monotonic_seconds: 0.0,
        settling: true,
        cpu: &cpu,
    };
    let [running, _] = streaming
        .prepare_drains(frame.clock(), std::iter::once(frame.load(set, None)))
        .unwrap();
    assert_eq!(running.unwrap().batch.ready.len(), 1);
    let load = streaming.running_mut().unwrap();
    load.sh_mut()
        .unwrap()
        .apply_controller_outcome(ShDrainOutcome {
            refused: vec![0],
            ..Default::default()
        })
        .unwrap();
    let report = load.settle_report();
    assert_eq!(
        report[crate::streaming::request::StreamResource::Sh],
        ResourceSettle::Unsettled(1)
    );
    app.advance_settle(report, started + SETTLE_TIMEOUT - Duration::from_millis(1));
    assert_eq!(release(&app), None);
    assert_eq!(app.boot_state, BootState::Settling);
    app.advance_settle(report, started + SETTLE_TIMEOUT);
    assert!(app.reveal_if_released());
    assert_eq!(app.boot_state, BootState::Running);
    assert!(app.exit_result.is_ok());
    capture.assert_logged_once(log::Level::Warn, "device limit refused cluster 0");
    capture.assert_logged_once(log::Level::Warn, TIMEOUT_WARNING);
    capture.assert_not_logged(log::Level::Warn, "read/decode failed");
}

#[test]
fn settle_progress_never_decreases_across_a_growing_set() {
    let started = Instant::now();
    let mut app = settling_app(started);
    let mut last = BUNDLE_SHARE;
    for count in [4, 2, 6, 3, 0] {
        app.advance_settle(unsettled(count), started);
        let SlotValue::Number(shown) = progress(&app) else {
            panic!("progress is a number");
        };
        assert!(shown >= last, "{count}: {shown} < {last}");
        assert!(shown < 1.0, "{count}: below 1.0 until the release");
        last = shown;
    }
    app.advance_settle(
        report(ResourceSettle::Settled, ResourceSettle::NotStreamed),
        started,
    );
    assert!(release(&app).is_some());
    let SlotValue::Number(shown) = progress(&app) else {
        panic!("progress is a number");
    };
    assert_eq!(shown, 1.0, "the settled frame fills the bar");
}
