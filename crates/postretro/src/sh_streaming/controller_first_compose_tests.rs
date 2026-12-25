//! Clusters the renderer may promote ahead of their first compose, and those
//! a failed one takes back.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::limit_tests::{hand_off, independent, ready_all, reply, view};
use super::*;

/// One drain that lands promotions of `clusters`.
fn promoted(c: &mut ShResidencyController, clusters: &[u32]) {
    let (batch, _) = hand_off(c);
    assert!(batch.ready.is_empty());
    c.apply_drain_outcome(ShDrainOutcome {
        sampleable: clusters.to_vec(),
        ..ShDrainOutcome::default()
    })
    .unwrap();
}

/// Clusters 0 and 1 of three installed and drawn, neither sampleable.
fn two_installed() -> ShResidencyController {
    let mut c = independent(3);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(batch.settle, [0u32; 0], "nothing is with the renderer yet");
    reply(&mut c, batch, &[]);
    c
}

#[test]
fn the_hand_off_names_settle_targets_installed_and_not_yet_sampleable() {
    let mut c = two_installed();
    c.stream_beside();
    promoted(&mut c, &[1]);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(batch.settle, [0], "sampleable already, 1 is not named");
    reply(&mut c, batch, &[]);

    view(&mut c, &[1], 0.1);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(batch.settle, [0u32; 0], "out of view, 0 is hysteresis");
}

// The level the frame draws composes its clusters itself, so its drains name
// none, though one is still on its way.
#[test]
fn a_running_levels_hand_off_names_no_settle_target() {
    let mut c = two_installed();
    c.stream_beside();
    c.promote();
    let (batch, _) = hand_off(&mut c);
    assert_eq!(c.state(0), Some(ClusterResidencyState::InstalledUncomposed));
    assert_eq!(batch.settle, [0u32; 0]);
}

// P69: a frame that took both clusters back counts the drawn one as its own
// awaiting-compose miss, and the next frame's update does as well, until a
// drain names it sampleable again.
#[test]
fn a_withdrawn_drawn_cluster_is_that_frames_awaiting_compose_miss() {
    let mut c = two_installed();
    promoted(&mut c, &[0, 1]);
    view(&mut c, &[1], 0.1);
    assert_eq!(c.latest_update_miss_frames().awaiting_compose, 0);
    c.withdraw_sampleable(&[0, 1]).unwrap();
    assert_eq!(c.latest_update_miss_frames().awaiting_compose, 1);
    assert_eq!(c.state(1), Some(ClusterResidencyState::InstalledUncomposed));
    view(&mut c, &[1], 0.2);
    assert_eq!(c.latest_update_miss_frames().awaiting_compose, 1);
    promoted(&mut c, &[0, 1]);
    view(&mut c, &[1], 0.3);
    assert_eq!(c.latest_update_miss_frames().awaiting_compose, 0);
}

#[test]
fn a_cluster_promoted_and_withdrawn_in_one_frame_is_one_miss() {
    let mut c = two_installed();
    view(&mut c, &[0], 0.1);
    promoted(&mut c, &[0]);
    c.withdraw_sampleable(&[0]).unwrap();
    assert_eq!(c.latest_update_miss_frames().awaiting_compose, 1);
}
