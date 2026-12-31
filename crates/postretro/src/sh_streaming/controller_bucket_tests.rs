//! The wait's miss bucket at the controller, and Sampleable following the
//! renderer: each drawn frame of a wait counts in the wait's bucket, an
//! episode with any drawn frame in a wait counts there and in no other,
//! compose runs from install until the renderer names the cluster
//! sampleable, and a cluster parked behind a retirement stays in held by
//! drain budget.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Bounded SH pool)

use super::tests::{controller, topology};
use super::*;
use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_renderer::ShMissBuckets;
use postretro_visibility::VisibleCells;

fn independent(count: usize) -> ShResidencyController {
    controller(topology((0..count as u32).collect(), vec![vec![]; count]))
}

fn view(c: &mut ShResidencyController, visible: &[u32], now: f64) {
    c.update_targets(&VisibleCells::Culled(visible.to_vec()), None, now)
        .unwrap();
}

fn prepared(c: &ShResidencyController, id: u32) -> PreparedShCluster {
    PreparedShCluster {
        verdict: Default::default(),
        generation: c.generation(),
        content_tag: c.content_tag(),
        chunk: DecodedClusterShPayload {
            cluster_id: id,
            bytes: vec![0; 64],
            blocks: Vec::new(),
        },
    }
}

fn ready_all(c: &mut ShResidencyController) {
    for request in c.take_requests().unwrap() {
        let ready = prepared(c, request.cluster_id);
        assert_eq!(c.admit_prepared(ready).unwrap(), ShDrainAdmission::Ready);
    }
}

fn handed(batch: &ShDrainBatch) -> Vec<u32> {
    batch.ready.iter().map(|p| p.chunk.cluster_id).collect()
}

/// One drain whose renderer answers with `outcome`, every handed cluster
/// not named there placed.
fn drain(c: &mut ShResidencyController, outcome: impl FnOnce(&mut ShDrainBatch) -> ShDrainOutcome) {
    let mut batch = c.take_async_drain_batch().unwrap();
    let outcome = outcome(&mut batch);
    c.apply_drain_outcome(outcome).unwrap();
}

fn episodes(c: &ShResidencyController) -> ShMissBuckets {
    c.counters().miss_buckets
}

fn only(pick: fn(&mut ShMissBuckets) -> &mut u64, count: u64) -> ShMissBuckets {
    let mut buckets = ShMissBuckets::default();
    *pick(&mut buckets) = count;
    buckets
}

/// AC 35 (P69): a drawn cluster whose episode began read in flight, then
/// held by the budget, files in the wait's bucket once a drawn frame finds
/// it placed with its writes out, and stays there through compose. Each
/// frame counts in its own bucket.
#[test]
fn an_episode_with_any_drawn_frame_in_a_wait_counts_in_the_wait_bucket_alone() {
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    assert_eq!(
        c.latest_update_miss_frames(),
        only(|b| &mut b.outside_reach, 1)
    );
    assert_eq!(episodes(&c), only(|b| &mut b.outside_reach, 1));

    ready_all(&mut c);
    view(&mut c, &[0], 0.1);
    assert_eq!(
        c.latest_update_miss_frames(),
        only(|b| &mut b.held_by_drain_budget, 1)
    );
    assert_eq!(c.counters().misses, 1, "the same episode");

    // Placed, its writes out: the frame waits, and the episode moves.
    drain(&mut c, |batch| ShDrainOutcome {
        placed: handed(batch),
        ..ShDrainOutcome::default()
    });
    view(&mut c, &[0], 0.2);
    assert_eq!(
        c.latest_update_miss_frames(),
        only(|b| &mut b.waiting_on_stream, 1)
    );
    assert_eq!(episodes(&c), only(|b| &mut b.waiting_on_stream, 1));
    assert_eq!(c.counters().misses, 1);

    // Landed: compose frames, the episode stays in the wait's bucket.
    drain(&mut c, |_| ShDrainOutcome {
        installed: vec![0],
        ..ShDrainOutcome::default()
    });
    view(&mut c, &[0], 0.3);
    assert_eq!(
        c.latest_update_miss_frames(),
        only(|b| &mut b.awaiting_compose, 1)
    );
    assert_eq!(episodes(&c), only(|b| &mut b.waiting_on_stream, 1));

    // Sampleable: the episode ends unmoved; a fresh one counts afresh.
    drain(&mut c, |_| ShDrainOutcome {
        sampleable: vec![0],
        ..ShDrainOutcome::default()
    });
    view(&mut c, &[0, 1], 0.4);
    assert_eq!(
        c.latest_update_miss_frames(),
        only(|b| &mut b.outside_reach, 1),
        "cluster 0 is lit; cluster 1 was no target before this frame"
    );
    let mut expected = only(|b| &mut b.waiting_on_stream, 1);
    expected.outside_reach = 1;
    assert_eq!(episodes(&c), expected);
    assert_eq!(c.counters().misses, 2, "buckets sum to the episodes");
}

/// AC 35 (P68, P69): the renderer's limits returning a cluster to wait,
/// the in-hand cap holding it back, and an eviction a limit stopped
/// part-way each count a drawn frame in the wait's bucket; a cluster parked
/// behind a retiring generation, returned as a deferral, stays in held by
/// drain budget, frame and episode.
#[test]
fn limit_cap_and_eviction_waits_count_in_the_wait_bucket_and_a_parked_cluster_in_the_budget() {
    let mut c = independent(3);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    // Cluster 0 waits on the renderer's limits; cluster 1 parks behind a
    // retiring generation.
    drain(&mut c, |batch| {
        let (waiting, deferred) = std::mem::take(&mut batch.ready)
            .into_iter()
            .partition(|prepared| prepared.chunk.cluster_id == 0);
        ShDrainOutcome {
            waiting,
            deferred,
            ..ShDrainOutcome::default()
        }
    });
    let before = episodes(&c);
    view(&mut c, &[0, 1], 0.1);
    let mut frames = only(|b| &mut b.waiting_on_stream, 1);
    frames.held_by_drain_budget = 1;
    assert_eq!(c.latest_update_miss_frames(), frames);
    let mut moved = before;
    moved.outside_reach -= 1;
    moved.waiting_on_stream += 1;
    assert_eq!(
        episodes(&c),
        moved,
        "the waiting cluster's episode moved into the wait's bucket; the \
         parked one's stays where it began"
    );

    // An eviction a limit stopped part-way: the wait's bucket.
    c.force_state(2, ClusterResidencyState::Sampleable);
    view(&mut c, &[2], 1.0);
    view(&mut c, &[], 4.0);
    // Its hysteresis window passes: a departure.
    view(&mut c, &[], 6.5);
    let batch = c.take_async_drain_batch().unwrap();
    assert!(batch.evictions.contains(&2));
    c.apply_drain_outcome(ShDrainOutcome {
        evicting: vec![2],
        waiting: batch.ready,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    view(&mut c, &[2], 6.6);
    assert_eq!(
        c.latest_update_miss_frames(),
        only(|b| &mut b.waiting_on_stream, 1)
    );
}

/// AC 15 (P83) and AC 26 (P88), the controller's half: an installed
/// cluster counts in compose, part-promoted included, through every drain
/// until the renderer names it sampleable, however many drains pass; only
/// that drain's outcome makes it Sampleable.
#[test]
fn sampleable_follows_the_renderers_report_and_compose_counts_until_it() {
    let mut c = independent(1);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    drain(&mut c, |batch| ShDrainOutcome {
        placed: handed(batch),
        installed: handed(batch),
        ..ShDrainOutcome::default()
    });
    for frame in 1..6 {
        view(&mut c, &[0], f64::from(frame) * 0.1);
        assert_eq!(
            c.latest_update_miss_frames(),
            only(|b| &mut b.awaiting_compose, 1),
            "frame {frame}: no drain has named it sampleable"
        );
        assert_eq!(c.state(0), Some(ClusterResidencyState::InstalledUncomposed));
        drain(&mut c, |_| ShDrainOutcome::default());
    }
    drain(&mut c, |_| ShDrainOutcome {
        sampleable: vec![0],
        ..ShDrainOutcome::default()
    });
    assert_eq!(c.state(0), Some(ClusterResidencyState::Sampleable));
    view(&mut c, &[0], 1.0);
    assert_eq!(c.latest_update_miss_frames(), ShMissBuckets::default());
    assert_eq!(c.report_snapshot().sampleable_clusters, 1);
}

/// A sampleable report names only a cluster the controller installed, this
/// drain or earlier; anything else rejects the whole outcome.
#[test]
fn a_sampleable_report_for_a_cluster_not_installed_is_rejected_whole() {
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let batch = c.take_async_drain_batch().unwrap();
    let before = c.report_snapshot();
    assert!(matches!(
        c.apply_drain_outcome(ShDrainOutcome {
            placed: handed(&batch),
            sampleable: vec![1],
            ..ShDrainOutcome::default()
        }),
        Err(ShResidencyControllerError::InvalidDrainOutcome(_))
    ));
    assert_eq!(c.report_snapshot(), before);
    // Placed, installed and promoted at once, as a stand-in renderer may.
    c.apply_drain_outcome(ShDrainOutcome {
        placed: handed(&batch),
        installed: vec![0],
        sampleable: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.state(0), Some(ClusterResidencyState::Sampleable));
    assert_eq!(c.state(1), Some(ClusterResidencyState::Placed));
}

/// Device-limit and whole-map-cap misses keep their own buckets.
#[test]
fn device_limit_and_whole_map_cap_misses_keep_their_buckets() {
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    drain(&mut c, |_| ShDrainOutcome {
        refused: vec![0],
        whole_map_refused: vec![1],
        ..ShDrainOutcome::default()
    });
    view(&mut c, &[], 0.1);
    view(&mut c, &[0, 1], 0.2);
    let mut frames = only(|b| &mut b.device_limited, 1);
    frames.at_whole_map_cap = 1;
    assert_eq!(c.latest_update_miss_frames(), frames);
}

/// AC 40 (P57) and AC 38 (P19), the controller's half: while the renderer
/// clears the pool a replaced controller left, every ready cluster comes
/// back `waiting`; it rides each hand-off uncharged, is never refused,
/// suppressed or charged again, and each drawn frame of it counts in the
/// wait's bucket. The clear holds the settle open, so Settling draws its
/// first frame with it complete; the drain that lands its last batch places
/// the waiters.
#[test]
fn a_replacement_clears_waiters_ride_uncharged_in_the_wait_bucket_and_hold_the_settle() {
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let charged = c.counters();
    for (drain_at, now) in [(0, 0.1), (1, 0.2), (2, 0.3)] {
        drain(&mut c, |batch| ShDrainOutcome {
            waiting: std::mem::take(&mut batch.ready),
            clearing: true,
            ..ShDrainOutcome::default()
        });
        assert_eq!(
            c.unsettled_targets(),
            Some(3),
            "drain {drain_at}: two settle targets and the clear"
        );
        view(&mut c, &[0, 1], now);
        assert_eq!(
            c.latest_update_miss_frames(),
            only(|b| &mut b.waiting_on_stream, 2),
            "drain {drain_at}: each drawn frame waits"
        );
    }
    assert_eq!(episodes(&c), only(|b| &mut b.waiting_on_stream, 2));
    assert_eq!(c.counters().misses, charged.misses, "the same two episodes");
    // The clear's last batch lands: the waiters ride the hand-off, are
    // placed, and the clear no longer holds the settle.
    let mut handed_last = Vec::new();
    drain(&mut c, |batch| {
        handed_last = handed(batch);
        ShDrainOutcome {
            placed: handed(batch),
            ..ShDrainOutcome::default()
        }
    });
    assert_eq!(handed_last, [0, 1], "both rode the hand-off");
    assert_eq!(c.unsettled_targets(), Some(2), "the clear is done");
    assert!(c.take_requests().unwrap().is_empty(), "none was read again");
}

/// A held level whose sampled rows changed past what its frames composed, or
/// whose compose failed, would draw its first frame catching up.
#[test]
fn a_held_levels_compose_behind_its_storage_holds_the_settle() {
    let mut c = independent(1);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    drain(&mut c, |batch| ShDrainOutcome {
        installed: handed(batch),
        placed: handed(batch),
        ..ShDrainOutcome::default()
    });
    drain(&mut c, |_| ShDrainOutcome {
        sampleable: vec![0],
        ..ShDrainOutcome::default()
    });
    for (compose_behind, unsettled) in [(true, 1), (false, 0), (true, 1)] {
        drain(&mut c, |_| ShDrainOutcome {
            compose_behind,
            ..ShDrainOutcome::default()
        });
        assert_eq!(c.unsettled_targets(), Some(unsettled));
    }
}

/// A cluster read while a replacement clear is out is offered to no
/// admission: it rides each hand-off uncharged beside the clear's other
/// waiters, each drawn frame of it counts in the wait's bucket, and the
/// drain that lands the clear's last batch places it.
#[test]
fn a_cluster_readied_mid_clear_rides_uncharged_in_the_wait_bucket() {
    use crate::streaming::load::LoadRank;
    use crate::streaming::request::StreamResource;
    use crate::streaming::shared_drain::SharedDrain;
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    drain(&mut c, |batch| ShDrainOutcome {
        waiting: std::mem::take(&mut batch.ready),
        clearing: true,
        ..ShDrainOutcome::default()
    });
    // Read after the clear began.
    view(&mut c, &[0, 1], 0.1);
    ready_all(&mut c);
    assert_eq!(c.state(1), Some(ClusterResidencyState::Ready));
    assert!(c.states[1].waiting, "it waits with the clear");
    view(&mut c, &[0, 1], 0.2);
    assert_eq!(
        c.latest_update_miss_frames(),
        only(|b| &mut b.waiting_on_stream, 2)
    );
    assert_eq!(episodes(&c), only(|b| &mut b.waiting_on_stream, 2));
    for clearing in [true, false] {
        let mut shared = SharedDrain::default();
        let offered = c
            .begin_drain(true, &mut shared.offers(LoadRank::Running))
            .unwrap();
        shared.admit().unwrap();
        let mut batch = c
            .finish_drain(offered, shared.share(LoadRank::Running))
            .unwrap();
        assert_eq!(handed(&batch), [0, 1], "both ride");
        assert_eq!(
            shared
                .share(LoadRank::Running)
                .admission(StreamResource::Sh)
                .bytes,
            0,
            "nothing is charged"
        );
        let outcome = if clearing {
            ShDrainOutcome {
                waiting: std::mem::take(&mut batch.ready),
                clearing: true,
                ..ShDrainOutcome::default()
            }
        } else {
            // The clear's last batch lands: both are placed.
            ShDrainOutcome {
                placed: handed(&batch),
                ..ShDrainOutcome::default()
            }
        };
        c.apply_drain_outcome(outcome).unwrap();
    }
    assert_eq!(c.state(1), Some(ClusterResidencyState::Placed));
}
