//! The SH drain meter over real drains: the facts a playback row differences
//! (evicted clusters, released words and rows, staged bytes, copy commands,
//! installed clusters and bytes) and the phase split under CPU timing.
//! See: context/lib/testing_guide.md

use std::time::Instant;

use super::install_tests::SyntheticMap;
use super::pool_admission::PoolAdmission;
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::uploads::UploadQueue;

fn phase_sum(counters: &ShDrainCounters) -> u64 {
    counters.phase_ns.iter().sum()
}

/// What `cluster_id`'s eviction will release on an unshared map: every probe
/// word and every sparse row it names.
fn names(state: &ShResidencyState, cluster_id: u32) -> (u64, u64) {
    let installed = &state.installed[&cluster_id];
    (
        installed.probes.len() as u64,
        installed.sparse_rows.len() as u64,
    )
}

// CPU-only drains (no GPU pools) still count what they install and release;
// they stage nothing. Untimed, every phase reads zero.
#[test]
fn drain_meter_counts_installs_and_evictions_and_times_nothing_untimed() {
    let map = SyntheticMap::new([8, 4, 4], [1, 1, 1]);
    let mut state = map.state();
    let ready = vec![map.prepared(&state, 0), map.prepared(&state, 1)];
    let payload: u64 = ready
        .iter()
        .map(|ready| ready.chunk.bytes.len() as u64)
        .sum();
    let mut outcome = ShDrainOutcome::default();
    state.meter.open(false);
    state
        .install_ready(
            None,
            ready,
            PoolAdmission::default(),
            &mut super::pool_admission::Departures::default(),
            &mut outcome,
        )
        .unwrap();
    assert_eq!(outcome.placed, [0, 1]);
    let (words, rows) = names(&state, 0);
    assert!(words > 0 && rows > 0, "the cluster names words and rows");

    state.targets.remove(&0);
    let mut request = super::requests::WordRequest::default();
    state
        .promote_and_evict(
            &mut request,
            &ProbeDepthTileReferences::default(),
            vec![0],
            &mut outcome,
        )
        .unwrap();
    state.meter.close();
    assert_eq!(outcome.evicted, [0]);

    let counters = state.meter.counters();
    assert_eq!(counters.installed_clusters, 2);
    assert_eq!(counters.installed_bytes, payload);
    assert_eq!(counters.evicted_clusters, 1);
    assert_eq!(counters.released_words, words);
    assert_eq!(counters.released_rows, rows);
    assert_eq!((counters.staged_bytes, counters.copy_commands), (0, 0));
    assert_eq!(phase_sum(&counters), 0, "untimed: no phase is charged");
}

// One production drain that evicts a cluster and installs another fills
// every fact, stages and copies through the SH staging pool, and, timed,
// splits its CPU into phases that sum to no more than the drain's wall time.
#[test]
fn a_timed_drain_with_installs_and_evictions_fills_facts_and_phases() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH drain meter") else {
        return;
    };
    let mut f = UploadOrderSh::with_direct_compose(&device, &raw);
    let queue = UploadQueue::new(&device, raw, true);
    f.state.targets = BTreeSet::from([0]);
    f.drain(&device, &queue, 0);
    f.compose(&device, &queue);
    f.drain_many(&device, &queue, &[]).unwrap();
    assert!(f.state.sampleable.contains(&0));
    let (words, rows) = names(&f.state, 0);
    let payload = f.prepared(1).chunk.bytes.len() as u64;

    let before = f.state.meter.counters();
    // The wall clock brackets the meter's, so the phases cannot exceed it.
    let started = Instant::now();
    f.state.meter.open(true);
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                target_add: vec![1],
                target_remove: vec![0],
                evictions: vec![0],
                mandatory: vec![1],
                ..Default::default()
            },
            &[1],
        )
        .unwrap();
    f.state.meter.close();
    let wall = started.elapsed().as_nanos() as u64;
    assert_eq!(
        (outcome.evicted.as_slice(), outcome.placed.as_slice()),
        (&[0][..], &[1][..])
    );

    let frame = f.state.meter.counters().since(before);
    assert_eq!(frame.evicted_clusters, 1);
    assert_eq!((frame.released_words, frame.released_rows), (words, rows));
    assert_eq!(
        (frame.installed_clusters, frame.installed_bytes),
        (1, payload)
    );
    assert!(frame.staged_bytes > 0 && frame.copy_commands > 0);
    // Landed this drain (the unit tests' synchronous landing), built on the
    // stream thread.
    assert!(frame.stream_batches > 0 && frame.stream_build_ns > 0);
    for phase in [
        ShDrainPhase::Targets,
        ShDrainPhase::EvictionBookkeeping,
        ShDrainPhase::EvictionPacking,
        ShDrainPhase::InstallPlacement,
        ShDrainPhase::PayloadPack,
        ShDrainPhase::StreamSend,
        ShDrainPhase::Submit,
        ShDrainPhase::StreamLand,
    ] {
        assert!(frame.phase(phase) > 0, "{phase:?} ran in this drain");
    }
    // The stream thread's work is no frame-thread phase.
    for phase in [
        ShDrainPhase::StagingAcquire,
        ShDrainPhase::StagingCopy,
        ShDrainPhase::CopyRecording,
        ShDrainPhase::EncoderFinish,
    ] {
        assert_eq!(frame.phase(phase), 0, "{phase:?} is the stream thread's");
    }
    assert_eq!(frame.phase(ShDrainPhase::PoolGrowth), 0, "no pool grew");
    assert!(phase_sum(&frame) <= wall, "phases are exclusive");

    // The meter is closed: a drain no one opened counts but times nothing.
    let closed = f.state.meter.counters();
    f.drain_many(&device, &queue, &[]).unwrap();
    assert_eq!(f.state.meter.counters().phase_ns, closed.phase_ns);
    eprintln!("[ShDrainMeter] timed install and eviction drain split on GPU");
}

// SH's fixed work is measured whether or not CPU timing is on: the drain's
// time outside promotion, eviction and placement. A budgeted step's time is
// left out; a pinned fixed phase keeps what nests inside it. Lower bounds
// only, since sleeps can run long.
#[test]
fn an_untimed_drain_measures_its_fixed_work_without_its_budgeted_steps() {
    use std::time::Duration;
    let ms = Duration::from_millis;
    let mut meter = ShDrainMeter::default();
    let outside = Instant::now();
    meter.open(false);
    meter.enter(ShDrainPhase::Targets);
    std::thread::sleep(ms(2));
    meter.enter(ShDrainPhase::Promotion);
    std::thread::sleep(ms(3));
    meter.enter(ShDrainPhase::EvictionBookkeeping);
    std::thread::sleep(ms(1));
    meter.enter(ShDrainPhase::StreamSend);
    std::thread::sleep(ms(1));
    meter.enter(ShDrainPhase::InstallPlacement);
    std::thread::sleep(ms(2));
    let resume = meter.pin(ShDrainPhase::MoverDepthTiles);
    meter.enter(ShDrainPhase::Promotion);
    std::thread::sleep(ms(1));
    meter.unpin(resume);
    meter.close();
    let total = outside.elapsed();
    let fixed = meter.fixed.last_fixed();
    assert_eq!(
        meter.counters().phase_ns,
        [0; ShDrainPhase::COUNT],
        "untimed"
    );
    assert!(
        fixed >= ms(4),
        "targets, send and the pinned flush: {fixed:?}"
    );
    assert!(
        fixed + ms(6) <= total,
        "promotion, eviction and placement are left out: {fixed:?} of {total:?}"
    );
}
