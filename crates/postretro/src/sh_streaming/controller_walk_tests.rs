//! AC 36 (P51, P78): the controller's departure order, victim list,
//! mandatory set, per-update state walk and the workers' target publish
//! cost work bounded by what changed since the last drain, counted, not
//! timed, at cluster counts N and 4N.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Capacity order)

use std::collections::BTreeSet;

use super::target_index::WalkWork;
use super::tests::{controller, hinted_topology};
use super::*;
use crate::streaming::drain_budget::DrainClass;
use crate::streaming::target_set::TargetSet;
use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_visibility::VisibleCells;

fn view(c: &mut ShResidencyController, visible: &[u32], now: f64) {
    c.update_targets(&VisibleCells::Culled(visible.to_vec()), None, now)
        .unwrap();
}

fn ready_all(c: &mut ShResidencyController) {
    for request in c.take_requests().unwrap() {
        let ready = PreparedShCluster {
            verdict: Default::default(),
            generation: c.generation(),
            content_tag: c.content_tag(),
            chunk: DecodedClusterShPayload {
                cluster_id: request.cluster_id,
                bytes: vec![0; 64],
                blocks: Vec::new(),
            },
        };
        assert_eq!(c.admit_prepared(ready).unwrap(), ShDrainAdmission::Ready);
    }
}

/// One drain whose renderer evicts nothing and returns every handed
/// cluster to wait: every departure carries over, and mandatory work stays
/// ready, so each drain names the whole departure order, victim list and
/// mandatory set.
fn waiting_drain(c: &mut ShResidencyController) -> ShDrainBatch {
    let mut batch = c.take_async_drain_batch().unwrap();
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: std::mem::take(&mut batch.ready),
        ..ShDrainOutcome::default()
    })
    .unwrap();
    batch
}

fn work_minus(after: WalkWork, before: WalkWork) -> WalkWork {
    WalkWork {
        classified: after.classified - before.classified,
        rekeyed: after.rekeyed - before.rekeyed,
        retry_checks: after.retry_checks - before.retry_checks,
        published: after.published - before.published,
    }
}

/// Publishes the controller's target changes into `table` as the session
/// does, then checks the table holds exactly the targets and their classes.
fn publish(c: &mut ShResidencyController, table: &TargetSet, key_count: u32) {
    match c.take_worker_target_changes() {
        WorkerTargets::Whole => table.publish(c.target_classes()),
        WorkerTargets::Changes(changes) => {
            for (key, class) in changes {
                table.set(key, class);
            }
        }
    }
    let held: Vec<(u32, DrainClass)> = (0..key_count)
        .filter_map(|key| table.class(key).map(|class| (key, class)))
        .collect();
    assert_eq!(held, c.target_classes().collect::<Vec<_>>());
}

/// `n` clusters in quarters: departed residents, residents on hysteresis
/// (the capacity victims), pins (mandatory, absent), and a small view whose
/// clusters wait on the renderer. Then eight frames, each swapping one
/// drawn cluster: a constant change. Returns the walks' work over those
/// frames and the sizes the last drain named.
fn walk(n: u32) -> (WalkWork, usize, usize, usize) {
    let quarter = n / 4;
    let departed: Vec<u32> = (0..quarter).collect();
    let lingering: Vec<u32> = (quarter..2 * quarter).collect();
    let pins: BTreeSet<u32> = (2 * quarter..3 * quarter).collect();
    let view_set: Vec<u32> = (3 * quarter..3 * quarter + 4).collect();
    let mut c = controller(hinted_topology(
        (0..n).collect(),
        vec![vec![]; n as usize],
        Vec::new(),
        pins.clone(),
        Vec::new(),
    ));

    // Setup, unmeasured: residents everywhere, two hysteresis cohorts.
    let table = TargetSet::new(n);
    let residents: Vec<u32> = departed.iter().chain(&lingering).copied().collect();
    view(&mut c, &residents, 0.0);
    publish(&mut c, &table, n);
    for &id in &residents {
        c.force_state(id, ClusterResidencyState::Sampleable);
    }
    view(&mut c, &lingering, 0.1);
    view(&mut c, &view_set[..2], 1.5);
    view(&mut c, &view_set[..2], 2.2);
    ready_all(&mut c);
    waiting_drain(&mut c);
    view(&mut c, &view_set[..3], 2.25);
    publish(&mut c, &table, n);
    waiting_drain(&mut c);

    // Measured: one drawn cluster swaps each frame, while every departed
    // resident stays carried, every lingering resident stays a victim and
    // a mandatory cluster stays waiting.
    let before = c.walk_work();
    let mut last = ShDrainBatch::default();
    for frame in 0..8u32 {
        let swapped = view_set[2 + (frame as usize % 2)];
        view(
            &mut c,
            &[view_set[0], view_set[1], swapped],
            2.3 + f64::from(frame) * 0.1,
        );
        publish(&mut c, &table, n);
        last = waiting_drain(&mut c);
    }
    let work = work_minus(c.walk_work(), before);
    (
        work,
        last.evictions.len(),
        last.victims.len(),
        last.mandatory.len(),
    )
}

/// AC 36 (P51, P78): at 4N clusters, with four times the departed
/// residents, capacity victims and mandatory targets, the walks do the same
/// work as at N when the same constant change happens each frame.
#[test]
fn the_controllers_walks_cost_work_bounded_by_change_at_n_and_4n() {
    let (n_work, n_departures, n_victims, n_mandatory) = walk(64);
    let (wide_work, wide_departures, wide_victims, wide_mandatory) = walk(256);

    // The sets the drains named grew with the map...
    assert_eq!((n_departures, wide_departures), (16, 64));
    assert_eq!((n_victims, wide_victims), (16, 64));
    assert_eq!(n_mandatory, 16 + 3);
    assert_eq!(wide_mandatory, 64 + 3);
    eprintln!("[ShWalkProof] N {n_work:?}, 4N {wide_work:?}");
    // ...but deciding them did not: the work is what changed. The first
    // measured frame draws what the last setup frame drew; each of the seven
    // after swaps one drawn cluster, so two clusters are reclassified,
    // re-keyed and published to the workers' table a frame (one turns
    // Visible, one falls to Hysteresis), and no failed cluster is checked
    // for a retry.
    assert_eq!(wide_work, n_work, "N {n_work:?}, 4N {wide_work:?}");
    assert_eq!(
        n_work,
        WalkWork {
            classified: 14,
            rekeyed: 14,
            retry_checks: 0,
            published: 14,
        }
    );
}

/// The workers' table hears every target once when it is new, then only
/// changes: a cluster that joins, leaves or changes drain class, once each,
/// and nothing on a frame that changed nothing.
#[test]
fn the_workers_table_is_published_whole_once_then_by_change() {
    let n = 64;
    let mut c = controller(hinted_topology(
        (0..n).collect(),
        vec![vec![]; n as usize],
        Vec::new(),
        (0..16).collect(),
        Vec::new(),
    ));
    let table = TargetSet::new(n);
    view(&mut c, &[20, 21], 0.0);
    let before = c.walk_work().published;
    publish(&mut c, &table, n);
    assert_eq!(
        c.walk_work().published - before,
        18,
        "whole: 16 pins, 2 drawn"
    );

    let before = c.walk_work().published;
    view(&mut c, &[20, 21], 0.1);
    publish(&mut c, &table, n);
    assert_eq!(c.walk_work().published - before, 0, "nothing changed");

    view(&mut c, &[21, 22], 0.2);
    publish(&mut c, &table, n);
    assert_eq!(c.walk_work().published - before, 2, "20 lingers, 22 joins");
    assert_eq!(table.class(20), Some(DrainClass::Hysteresis));

    // A replaced table gets every target again, once.
    let table = TargetSet::new(n);
    c.republish_worker_targets();
    let before = c.walk_work().published;
    publish(&mut c, &table, n);
    assert_eq!(
        c.walk_work().published - before,
        c.target_classes().count() as u64
    );
    assert!(matches!(
        c.take_worker_target_changes(),
        WorkerTargets::Changes(changes) if changes.is_empty()
    ));
}
