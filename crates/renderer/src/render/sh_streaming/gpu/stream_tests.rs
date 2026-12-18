//! GPU proofs for the SH write stream: requests built on the stream thread
//! land in order and in bounded slices, an install commits at landing, and
//! session end, failure and Settling behave. Each test owns its stream thread
//! and orders it against the drains by handshake: it parks the thread or
//! waits for it to go idle, never sleeps.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

use std::collections::BTreeSet;
use std::sync::mpsc;
use std::time::Duration;

use super::depth_tile_texel_tests::{TILED, assert_tiled, texels, tiles};
use super::shared_storage_tests::{gpu_compose_words, gpu_sampled_words};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_depth_tile_rewrite::set_depth_tile_reference;
use crate::render::sh_indirection::decode_probe_indirection_word;
use crate::render::sh_streaming::PROBE_INDIRECTION_VALID_BIT;
use crate::render::stream_thread::StreamThread;
use crate::render::uploads::SliceBound;
use crate::render::uploads::stream_landing::{LandingPolicy, SliceLog};
use crate::render::uploads::work_counters::{self, StreamWork};
use postretro_level_format::probe_depth_tiles::{
    MomentSecondChannel, decode_moment_second_channel,
};
use postretro_level_loader::ShDrainOutcome;

/// Bricks 0–7 are clusters 0–7, one brick each, their probes interleaved in
/// dense order.
fn eight_clusters() -> SyntheticMap {
    SyntheticMap::new([16, 8, 4], [1, 1, 1]).direct_base_only()
}

const WIDE: SliceBound = SliceBound {
    bytes: 64 << 20,
    copies: 1 << 20,
};

/// A fixture whose SH stream runs on a thread the test holds. Its pools are
/// grown to the whole map first: the fixture undersizes them, and a growth
/// lands everything out, waiting on the thread (the interim growth flush),
/// which a parked thread would never answer.
struct Rig {
    f: UploadOrderSh,
    thread: StreamThread,
    queue: UploadQueue,
    device: GpuDevice,
    /// Log entries from warming the pools, before the test's own.
    warm_log: usize,
}

impl Rig {
    fn new(
        device: &GpuDevice,
        raw: wgpu::Queue,
        map: SyntheticMap,
        policy: LandingPolicy,
        bound: SliceBound,
    ) -> Self {
        Self::with_tiles(device, raw, map, policy, bound, false)
    }

    fn with_tiles(
        device: &GpuDevice,
        raw: wgpu::Queue,
        map: SyntheticMap,
        policy: LandingPolicy,
        bound: SliceBound,
        tiled: bool,
    ) -> Self {
        let section = tiled.then(tiles);
        let clusters = if tiled { 2 } else { 8 };
        let mut f = UploadOrderSh::with_map_and_tiles(device, &raw, 128, map, section.as_ref());
        f.state.set_landing_bound(bound);
        f.state.set_landing_policy(LandingPolicy::Synchronous);
        let thread = StreamThread::spawn(device.clone()).expect("spawn the stream thread");
        f.state.attach_stream(&thread);
        let mut rig = Self {
            f,
            thread,
            queue: UploadQueue::new(device, raw, true),
            device: device.clone(),
            warm_log: 0,
        };
        let all: Vec<u32> = (0..clusters).collect();
        let outcome = rig.drain(&all).expect("warming install");
        assert_eq!(outcome.placed, all);
        rig.evict(&all);
        rig.f.state.targets.extend(all);
        // Nothing is resident: no row the warm-up marked composes.
        rig.f.state.indirect_dirty_rows.clear();
        rig.f.state.direct_promotion_dirty_rows.clear();
        rig.f.state.direct_animated_dirty_rows.clear();
        rig.f.state.dirty_rows.clear();
        rig.f.state.set_landing_policy(policy);
        rig.warm_log = rig.f.state.stream_log().len();
        rig
    }

    fn drain(&mut self, ready: &[u32]) -> Result<ShDrainOutcome, ShResidencyDrainError> {
        self.f.drain_many(&self.device, &self.queue, ready)
    }

    fn drain_batch(
        &mut self,
        batch: ShDrainBatch,
        ready: &[u32],
    ) -> Result<ShDrainOutcome, ShResidencyDrainError> {
        self.f.drain_batch(&self.device, &self.queue, batch, ready)
    }

    /// Departures: the clusters leave the targets and evict.
    fn evict(&mut self, clusters: &[u32]) -> ShDrainOutcome {
        for cluster in clusters {
            self.f.state.targets.remove(cluster);
        }
        let outcome = self
            .drain_batch(
                ShDrainBatch {
                    evictions: clusters.to_vec(),
                    ..ShDrainBatch::default()
                },
                &[],
            )
            .expect("eviction drain");
        assert_eq!(outcome.evicted, clusters);
        outcome
    }

    /// Every job sent so far is built and its slices are on the lane.
    fn wait_idle(&self) {
        let (send, receive) = mpsc::channel();
        self.thread.run_on_thread(move || send.send(()).unwrap());
        receive.recv().expect("the stream thread answers");
    }

    /// Hold the thread until the sender is sent to or dropped.
    fn park(&self) -> mpsc::Sender<()> {
        let (send, receive) = mpsc::channel::<()>();
        self.thread.run_on_thread(move || {
            let _ = receive.recv();
        });
        send
    }

    /// The stream thread's counted work since the last read.
    fn stream_work(&self) -> StreamWork {
        let (send, receive) = mpsc::channel();
        self.thread
            .run_on_thread(move || send.send(work_counters::take()).unwrap());
        receive.recv().unwrap()
    }

    /// Drain until nothing is out, the thread idle before each.
    fn land_everything(&mut self) {
        for _ in 0..512 {
            if self.f.state.stream_out() == 0 {
                return;
            }
            self.wait_idle();
            self.drain(&[]).expect("landing drain");
        }
        panic!("the stream never emptied");
    }

    fn compose_if_dirty(&mut self) {
        if !self.f.state.indirect_dirty_rows.is_empty() {
            self.f.compose(&self.device, &self.queue);
        }
    }

    /// A history's frame: it composes whatever is dirty, possibly nothing.
    fn compose_frame(&mut self) {
        if !self.f.state.indirect_dirty_rows.is_empty() {
            self.f.compose_frame(&self.device, &self.queue, false);
        }
    }

    /// Install, land, compose and promote `clusters`.
    fn install_and_promote(&mut self, clusters: &[u32]) {
        let outcome = self.drain(clusters).expect("install drain");
        assert_eq!(outcome.placed, clusters);
        self.land_everything();
        self.compose_if_dirty();
        self.wait_idle();
        self.drain(&[]).expect("promotion drain");
        self.land_everything();
        for cluster in clusters {
            assert!(self.f.state.sampleable.contains(cluster), "{cluster}");
        }
    }

    fn texel_words(&self) -> Vec<u32> {
        texels(&self.f, &self.device, &self.queue)
            .into_iter()
            .map(texel_word)
            .collect()
    }

    /// Once everything has landed the GPU holds the mirrors.
    fn assert_gpu_matches_mirror(&self) {
        assert_eq!(self.f.state.stream_out(), 0);
        assert_eq!(
            gpu_compose_words(&self.f, &self.device, &self.queue),
            self.f.state.compose_words,
            "compose buffer = mirror"
        );
        assert_eq!(
            gpu_sampled_words(&self.f, &self.device, &self.queue),
            self.f.state.sampled_words,
            "sampled buffer = mirror"
        );
        assert_eq!(
            self.texel_words(),
            self.f.state.sampled_words,
            "moment texel B/A = sampled mirror"
        );
    }

    fn dense_of(&self, cluster: u32) -> Vec<u32> {
        self.f.state.installed[&cluster].probes.dense().collect()
    }

    fn log(&self) -> Vec<SliceLog> {
        self.f.state.stream_log()[self.warm_log..].to_vec()
    }
}

fn texel_word(texel: [u16; 4]) -> u32 {
    u32::from(texel[2]) | (u32::from(texel[3]) << 16)
}

fn valid(word: u32) -> bool {
    word & PROBE_INDIRECTION_VALID_BIT != 0
}

/// Fire `release` if `work` has not returned within a generous bound, and
/// report whether it had to: a drain that waits on a parked thread would
/// otherwise hang the test.
fn without_waiting<T>(release: mpsc::Sender<()>, work: impl FnOnce() -> T) -> (T, bool) {
    let (done, finished) = mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        let fired = finished.recv_timeout(Duration::from_secs(20)).is_err();
        let _ = release.send(());
        fired
    });
    let value = work();
    let _ = done.send(());
    (value, watchdog.join().unwrap())
}

/// AC 4 (eviction and promotion half): over promotion and eviction drains at
/// N and 4N clusters, the frame thread stages no byte, creates no staging
/// buffer, records no copy and finishes no encoder for SH streaming; the
/// stream thread does all of it.
#[test]
fn promotion_and_eviction_drains_do_no_byte_work_on_the_frame_thread() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream frame-thread work") else {
        return;
    };
    for evicted in [1u32, 4] {
        let mut rig = Rig::new(
            &device,
            raw.clone(),
            eight_clusters(),
            LandingPolicy::Bounded,
            WIDE,
        );
        let all: Vec<u32> = (0..8).collect();
        // Installs still pack on the frame thread until Task 6.
        rig.drain(&all).unwrap();
        rig.land_everything();
        rig.compose_if_dirty();

        let _ = work_counters::take();
        let _ = rig.stream_work();
        rig.wait_idle();
        rig.drain(&[]).unwrap();
        rig.land_everything();
        assert_eq!(rig.f.state.sampleable.len(), 8);
        let victims: Vec<u32> = (0..evicted).collect();
        rig.evict(&victims);
        rig.land_everything();

        assert_eq!(
            work_counters::take(),
            StreamWork::default(),
            "{evicted}: the frame thread did no SH byte work"
        );
        let stream = rig.stream_work();
        assert!(
            stream.staged_bytes > 0
                && stream.copies_recorded > 0
                && stream.dispatches_recorded > 0
                && stream.encoders_finished > 0,
            "{evicted}: the stream thread did it, its zeroing by span fill: {stream:?}"
        );
        rig.assert_gpu_matches_mirror();
    }
    eprintln!("[ShStreamProof] promotion and eviction byte work ran on the stream thread; GPU");
}

/// AC 4: a tile reference a mover rewrites reaches its texel in that
/// frame's own upload, with a batch writing the texel out (P89), and once
/// that batch lands the texel still carries the rewrite (AC 12, P12).
#[test]
fn a_rewrite_while_a_texel_batch_is_out_reaches_its_frame_and_survives_the_landing() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream tile rewrite") else {
        return;
    };
    let mut rig = Rig::with_tiles(
        &device,
        raw,
        SyntheticMap::new([8, 4, 4], [1, 1, 1]).direct_base_only(),
        LandingPolicy::Bounded,
        WIDE,
        true,
    );
    let outcome = rig.drain(&[0]).unwrap();
    assert_eq!(outcome.placed, [0]);
    rig.land_everything();
    rig.compose_if_dirty();

    // The promotion's request captures the texel with tile 0 and stays out.
    let release = rig.park();
    rig.drain(&[]).unwrap();
    assert!(rig.f.state.stream_out() > 0, "the promotion is out");
    set_depth_tile_reference(
        &mut rig.f.sh,
        Some(&mut rig.f.state),
        &rig.queue,
        TILED,
        Some(1),
    )
    .expect("a valid probe and tile");
    let references = rig.f.sh.depth_tiles.references();
    rig.f
        .state
        .flush_depth_tile_texels_now(&rig.device, &rig.queue, references)
        .unwrap();
    // The reference reaches the texel in this frame, under the word the GPU
    // holds until the promotion lands: still invalid (AC 15).
    let in_frame = texels(&rig.f, &rig.device, &rig.queue);
    assert_eq!(
        decode_moment_second_channel(in_frame[TILED as usize][1]),
        MomentSecondChannel::Tile(1)
    );
    assert!(
        !valid(texel_word(in_frame[TILED as usize])),
        "not ahead of its batch"
    );
    assert!(
        valid(rig.f.state.sampled_words[TILED as usize]),
        "the mirror leads"
    );

    release.send(()).unwrap();
    rig.land_everything();
    let landed = texels(&rig.f, &rig.device, &rig.queue);
    assert_tiled(&rig.f, &landed, TILED, 1, true);
    rig.assert_gpu_matches_mirror();
    eprintln!("[ShStreamProof] rewrite in its frame and after the landing; GPU");
}

/// AC 5: batches land in request order, a later one never ahead of an
/// earlier one with slices still to land, and an eviction's zeroing lands
/// before the install that took its range. Per drain the landing stays under
/// the bound (AC 17).
#[test]
fn an_evictions_zeroing_lands_before_the_install_that_took_its_range() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream request order") else {
        return;
    };
    let bound = SliceBound {
        bytes: 4096,
        copies: 4,
    };
    let mut rig = Rig::new(
        &device,
        raw,
        eight_clusters(),
        LandingPolicy::Bounded,
        bound,
    );
    rig.install_and_promote(&[0]);
    let slots = |rig: &Rig, cluster: u32| -> BTreeSet<u32> {
        rig.dense_of(cluster)
            .into_iter()
            .map(|dense| decode_probe_indirection_word(rig.f.state.compose_words[dense as usize]))
            .filter(|word| word.valid)
            .map(|word| word.slot)
            .collect()
    };
    let before = slots(&rig, 0);
    let first = rig.f.state.stream_next_ticket();
    let logged = rig.log().len();

    // Cluster 0 departs; the next drain places cluster 1 in its range, the
    // zeroing still landing. (Departures leave after a drain's installs, so
    // an install takes a departure's room in its drain only when it needs
    // it: `drain_limits_tests.rs`.)
    rig.f.state.targets.remove(&0);
    let outcome = rig
        .drain_batch(
            ShDrainBatch {
                evictions: vec![0],
                ..ShDrainBatch::default()
            },
            &[],
        )
        .unwrap();
    assert_eq!(outcome.evicted, [0]);
    let outcome = rig
        .drain_batch(
            ShDrainBatch {
                mandatory: vec![1],
                ..ShDrainBatch::default()
            },
            &[1],
        )
        .unwrap();
    assert_eq!(outcome.placed, [1]);
    assert!(
        !before.is_disjoint(&slots(&rig, 1)),
        "the install takes the evicted range"
    );
    rig.land_everything();

    let log = rig.log()[logged..].to_vec();
    let tickets: Vec<u64> = log.iter().map(|slice| slice.ticket).collect();
    assert!(
        tickets.windows(2).all(|pair| pair[0] <= pair[1]),
        "{tickets:?}"
    );
    assert_eq!(
        tickets.first(),
        Some(&first),
        "the eviction's zeroing first"
    );
    assert!(*tickets.last().unwrap() > first, "then the install");
    for pair in log
        .windows(2)
        .filter(|pair| pair[0].ticket == pair[1].ticket)
    {
        assert_eq!(pair[1].records.start, pair[0].records.end, "whole records");
    }
    for drain in log.iter().map(|slice| slice.drain).collect::<BTreeSet<_>>() {
        let slices: Vec<&SliceLog> = log.iter().filter(|slice| slice.drain == drain).collect();
        let bytes: u64 = slices.iter().map(|slice| slice.bytes).sum();
        let copies: u32 = slices.iter().map(|slice| slice.copies).sum();
        assert!(
            slices.len() == 1 || (bytes <= bound.bytes && copies <= bound.copies),
            "drain {drain}: {bytes} B, {copies} copies in {} slices",
            slices.len()
        );
    }
    rig.compose_if_dirty();
    rig.wait_idle();
    rig.drain(&[]).unwrap();
    rig.land_everything();
    assert!(rig.f.state.sampleable.contains(&1));
    rig.assert_gpu_matches_mirror();
    eprintln!("[ShStreamProof] zeroing landed before the install in its range; GPU");
}

/// AC 11: a cluster evicted and requested again while its eviction batch is
/// out, and a cluster first-writing words that batch zeroes, end resident
/// with their references counted once and no stale zero.
#[test]
fn a_cluster_back_while_its_eviction_is_out_ends_resident_without_a_stale_zero() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream re-request") else {
        return;
    };
    for (map, again) in [
        (eight_clusters(), 0u32),
        // Cluster 1 also names cluster 0's brick: its words first.
        (eight_clusters().with_halo_brick(1, 0), 1),
    ] {
        let mut rig = Rig::new(&device, raw.clone(), map, LandingPolicy::Bounded, WIDE);
        rig.install_and_promote(&[0]);
        let release = rig.park();
        rig.evict(&[0]);
        assert!(rig.f.state.stream_out() > 0, "the zeroing is out");
        rig.f.state.targets.insert(again);
        let outcome = rig.drain(&[again]).unwrap();
        assert_eq!(outcome.placed, [again], "placed behind the zeroing");
        assert!(!rig.f.state.sampleable.contains(&again));
        release.send(()).unwrap();
        rig.land_everything();
        rig.compose_if_dirty();
        rig.wait_idle();
        rig.drain(&[]).unwrap();
        rig.land_everything();
        assert!(rig.f.state.sampleable.contains(&again), "{again} resident");
        assert_eq!(
            rig.f.state.resident_rows(),
            rig.f.state.rebuilt_resident_rows(),
            "references counted once"
        );
        for dense in rig.dense_of(again) {
            assert!(
                valid(rig.f.state.sampled_words[dense as usize]),
                "no stale zero"
            );
        }
        rig.assert_gpu_matches_mirror();
    }
    eprintln!("[ShStreamProof] re-requested and first-writing clusters resident; GPU");
}

/// AC 13 (P32, live case): a promotion whose bridged span covers words an
/// out eviction zeroes ends with the later state, and the mirror matches the
/// GPU.
#[test]
fn a_promotion_bridging_words_an_out_eviction_zeroes_ends_with_the_later_state() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream bridged promotion") else {
        return;
    };
    let mut rig = Rig::new(&device, raw, eight_clusters(), LandingPolicy::Bounded, WIDE);
    rig.install_and_promote(&[0]);
    let mut zeroed = rig.dense_of(0);
    zeroed.sort_unstable();
    let outcome = rig.drain(&[1]).unwrap();
    assert_eq!(outcome.placed, [1]);
    let mut promoted = rig.dense_of(1);
    promoted.sort_unstable();
    // Some word of cluster 0 lies inside a promotion bridge of cluster 1.
    let bridged = zeroed.iter().any(|&dense| {
        promoted.windows(2).any(|pair| {
            pair[0] < dense && dense < pair[1] && pair[1] - pair[0] <= WORD_SPAN_MAX_GAP + 1
        })
    });
    assert!(bridged, "the fixture interleaves the two clusters' words");

    // Cluster 1's install lands as cluster 0 departs; the zeroing stays out.
    rig.wait_idle();
    let release = rig.park();
    rig.evict(&[0]);
    assert!(rig.f.state.installed[&1].landed);
    rig.compose_if_dirty();
    rig.drain(&[]).unwrap();
    // Promoted, its request queued behind the zeroing: sampleable only in
    // the drain that request lands (AC 15).
    assert!(
        !rig.f.state.sampleable.contains(&1),
        "sampleable ahead of its words"
    );
    release.send(()).unwrap();
    rig.land_everything();
    assert!(rig.f.state.sampleable.contains(&1));
    for dense in zeroed {
        assert!(!valid(rig.f.state.sampled_words[dense as usize]));
    }
    for dense in promoted {
        assert!(valid(rig.f.state.sampled_words[dense as usize]));
    }
    rig.assert_gpu_matches_mirror();
    eprintln!("[ShStreamProof] bridged promotion over an out zeroing; GPU");
}

/// A deterministic history: departures and installs over eight clusters,
/// composing as a frame would.
fn history(rig: &mut Rig, mut check: impl FnMut(&Rig)) -> Vec<(Vec<u32>, Vec<u32>, Vec<u32>)> {
    let mut seed = 0x2545_f491_u32;
    let mut next = move |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % below
    };
    let mut trace = Vec::new();
    for _ in 0..24 {
        let resident: Vec<u32> = rig.f.state.installed.keys().copied().collect();
        let mut batch = ShDrainBatch::default();
        if !resident.is_empty() && next(3) == 0 {
            let victim = resident[next(resident.len() as u32) as usize];
            rig.f.state.targets.remove(&victim);
            batch.evictions = vec![victim];
        }
        let absent: Vec<u32> = (0..8)
            .filter(|cluster| !resident.contains(cluster) && !batch.evictions.contains(cluster))
            .collect();
        let mut ready = Vec::new();
        if !absent.is_empty() && next(2) == 0 {
            let cluster = absent[next(absent.len() as u32) as usize];
            rig.f.state.targets.insert(cluster);
            batch.mandatory = vec![cluster];
            ready.push(cluster);
        }
        let outcome = rig.drain_batch(batch, &ready).expect("history drain");
        check(rig);
        rig.compose_frame();
        trace.push((
            outcome.placed,
            outcome.evicted,
            rig.f.state.sampleable.iter().copied().collect(),
        ));
    }
    trace
}

/// AC 14 (P17): over histories under fixed-count landing, after every
/// drain, every word the GPU can sample either is the mirror's or names
/// storage no landed install has reused; once nothing is out, the GPU holds
/// the mirror and every valid word names live storage.
#[test]
fn no_sampleable_word_names_reused_storage_between_request_and_landing() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream invariant") else {
        return;
    };
    for count in [1, 2] {
        let mut rig = Rig::new(
            &device,
            raw.clone(),
            eight_clusters(),
            LandingPolicy::FixedCount(count),
            WIDE,
        );
        let mut stale_seen = 0;
        history(&mut rig, |rig| {
            let state = &rig.f.state;
            let live: BTreeSet<u32> = state
                .installed
                .values()
                .filter(|installed| installed.landed)
                .flat_map(|installed| installed.probes.dense())
                .map(|dense| decode_probe_indirection_word(state.compose_words[dense as usize]))
                .filter(|word| word.valid)
                .map(|word| word.slot)
                .collect();
            let sampled = gpu_sampled_words(&rig.f, &rig.device, &rig.queue);
            let texel_words = rig.texel_words();
            for (dense, mirror) in state.sampled_words.iter().enumerate() {
                for gpu in [sampled[dense], texel_words[dense]] {
                    if valid(gpu) && gpu != *mirror {
                        stale_seen += 1;
                        assert!(state.stream_out() > 0, "a stale word only while out");
                        let slot = decode_probe_indirection_word(gpu).slot;
                        assert!(
                            !live.contains(&slot),
                            "probe {dense}: stale word names slot {slot}, reused by a landed install"
                        );
                    }
                }
                if state.stream_out() == 0 && valid(*mirror) {
                    assert!(live.contains(&decode_probe_indirection_word(*mirror).slot));
                }
            }
            if state.stream_out() == 0 {
                assert_eq!(sampled, state.sampled_words);
            }
        });
        rig.land_everything();
        rig.assert_gpu_matches_mirror();
        eprintln!("[ShStreamProof] fixed count {count}: {stale_seen} stale words, none reused");
    }
}

/// AC 16 (P14): a batch built before the next drain lands in that drain,
/// once; under a fixed landing count two runs of one history agree exactly.
#[test]
fn a_built_batch_lands_in_the_next_drain_once_and_fixed_counts_repeat() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream landing count") else {
        return;
    };
    let mut rig = Rig::new(
        &device,
        raw.clone(),
        eight_clusters(),
        LandingPolicy::Bounded,
        WIDE,
    );
    let first = rig.f.state.stream_next_ticket();
    rig.drain(&[0, 1]).unwrap();
    let asked = rig.log().len();
    let tickets = rig.f.state.stream_next_ticket();
    assert!(tickets > first);
    rig.wait_idle();
    rig.drain(&[]).unwrap();
    let log = rig.log();
    let landed: Vec<&SliceLog> = log[asked..]
        .iter()
        .filter(|slice| (first..tickets).contains(&slice.ticket))
        .collect();
    let drains: BTreeSet<u64> = landed.iter().map(|slice| slice.drain).collect();
    assert_eq!(drains.len(), 1, "all in the next drain");
    let mut lasts: Vec<u64> = landed
        .iter()
        .filter(|slice| slice.last)
        .map(|slice| slice.ticket)
        .collect();
    lasts.sort_unstable();
    assert_eq!(lasts, (first..tickets).collect::<Vec<_>>(), "each once");
    let unique: BTreeSet<(u64, u32)> = log
        .iter()
        .map(|slice| (slice.ticket, slice.index))
        .collect();
    assert_eq!(unique.len(), log.len(), "no slice lands twice");

    let run = |raw: wgpu::Queue| {
        let mut rig = Rig::new(
            &device,
            raw,
            eight_clusters(),
            LandingPolicy::FixedCount(2),
            WIDE,
        );
        history(&mut rig, |_| {})
    };
    assert_eq!(run(raw.clone()), run(raw), "two runs agree drain by drain");
}

/// AC 17 (P84): per drain the frame thread submits no more than the landing
/// bound, at least one slice while one is built, never part of a record, at
/// N and 4N clusters.
#[test]
fn each_drain_lands_whole_records_under_the_bound_at_n_and_4n() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream landing bound") else {
        return;
    };
    let bound = SliceBound {
        bytes: 2048,
        copies: 6,
    };
    for clusters in [2u32, 8] {
        let mut rig = Rig::new(
            &device,
            raw.clone(),
            eight_clusters(),
            LandingPolicy::Bounded,
            bound,
        );
        let ready: Vec<u32> = (0..clusters).collect();
        rig.drain(&ready).unwrap();
        let mut drains = 0;
        while rig.f.state.stream_out() > 0 {
            rig.wait_idle();
            let before = rig.log().len();
            rig.drain(&[]).unwrap();
            drains += 1;
            assert!(rig.log().len() > before, "a built slice lands every drain");
        }
        let log = rig.log();
        for drain in log.iter().map(|slice| slice.drain).collect::<BTreeSet<_>>() {
            let slices: Vec<&SliceLog> = log.iter().filter(|slice| slice.drain == drain).collect();
            let bytes: u64 = slices.iter().map(|slice| slice.bytes).sum();
            let copies: u32 = slices.iter().map(|slice| slice.copies).sum();
            assert!(
                slices.len() == 1 || (bytes <= bound.bytes && copies <= bound.copies),
                "{clusters}: drain {drain} lands {bytes} B, {copies} copies in {} slices",
                slices.len()
            );
        }
        for pair in log.windows(2) {
            if pair[0].ticket == pair[1].ticket {
                assert_eq!(pair[1].records.start, pair[0].records.end);
            } else {
                assert!(
                    pair[0].last && pair[1].index == 0,
                    "batches whole, in order"
                );
            }
        }
        rig.compose_if_dirty();
        rig.wait_idle();
        rig.drain(&[]).unwrap();
        rig.land_everything();
        assert_eq!(rig.f.state.sampleable.len(), clusters as usize);
        rig.assert_gpu_matches_mirror();
        eprintln!(
            "[ShStreamProof] {clusters} clusters landed over {drains} bounded drains ({} slices); GPU",
            log.len()
        );
    }
}

// AC 66 over real slices: while the controller names a mandatory wait past
// the trigger, each drain lands up to the landing bound the waiting budget
// raised in proportion to its time budget, more than the base bound, and
// never past the landing cap; once the wait clears, the bound steps back.
#[test]
fn a_raised_budget_lands_more_a_drain_up_to_the_landing_cap() {
    use crate::render::sh_streaming::drain_limits::{
        DrainCeilings, DrainLimits, SH_DRAIN_TIME_BUDGET,
    };
    use crate::render::sh_streaming::waiting_budget::{WaitingBudget, WaitingBudgetConfig};
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH raised landing bound") else {
        return;
    };
    let base = SliceBound {
        bytes: 2048,
        copies: 6,
    };
    let cap = SliceBound {
        bytes: 3 * 2048,
        copies: 18,
    };
    let mut rig = Rig::new(
        &device,
        raw.clone(),
        eight_clusters(),
        LandingPolicy::Bounded,
        base,
    );
    // Both caps at three times base, a 0.4 ms step to reach them in three.
    rig.f.state.waiting_budget = WaitingBudget::with_config(WaitingBudgetConfig {
        step: Duration::from_micros(400),
        cap: Duration::from_micros(1_800),
        landing_cap: cap,
        ..WaitingBudgetConfig::PLAY
    });
    // Placed unlimited, every batch built before the bounded drains begin.
    let all: Vec<u32> = (0..8).collect();
    assert_eq!(rig.drain(&all).unwrap().placed, all);
    rig.wait_idle();
    rig.f.state.limits = DrainLimits {
        ceilings: DrainCeilings::UNLIMITED,
        time: Some(SH_DRAIN_TIME_BUDGET),
        clock: Default::default(),
    };
    let waiting = |waiting| ShDrainBatch {
        mandatory_wait_past_trigger: waiting,
        ..ShDrainBatch::default()
    };
    // 1.0, 1.4 and 1.8 ms, then the cap.
    let expected = [3413u64, 4778, 6144];
    let mut raised_past_base = false;
    let mut drains = 0;
    while rig.f.state.stream_out() > 0 {
        assert!(drains < 512, "the batches land");
        let before = rig.log().len();
        rig.drain_batch(waiting(true), &[]).unwrap();
        let bound = rig.f.state.meter.counters().budget.expect("a play drain");
        assert_eq!(
            bound.landing_bytes,
            expected[drains.min(2)],
            "drain {drains}"
        );
        let copies = u32::try_from(u64::from(base.copies) * bound.time_ns / 600_000)
            .unwrap()
            .min(cap.copies);
        let log = rig.log();
        let slices = &log[before..];
        let bytes: u64 = slices.iter().map(|slice| slice.bytes).sum();
        let landed_copies: u32 = slices.iter().map(|slice| slice.copies).sum();
        assert!(
            slices.len() <= 1 || (bytes <= bound.landing_bytes && landed_copies <= copies),
            "drain {drains} lands {bytes} B, {landed_copies} copies in {} slices",
            slices.len()
        );
        assert!(
            bytes <= cap.bytes || slices.len() == 1,
            "the landing cap holds"
        );
        raised_past_base |= bytes > base.bytes || landed_copies > base.copies;
        drains += 1;
    }
    assert!(
        raised_past_base,
        "a raised drain landed more than the base bound"
    );
    for _ in 0..3 {
        rig.drain_batch(waiting(true), &[]).unwrap();
    }
    // The wait clears: back a step a drain from the cap.
    for expected in [4778u64, 3413, 2048, 2048] {
        rig.drain_batch(waiting(false), &[]).unwrap();
        let bound = rig.f.state.meter.counters().budget.unwrap();
        assert_eq!(bound.landing_bytes, expected);
    }
}

// Regression: each row-pair clear was a record of its own, so adjacent
// clears an eviction cohort freed no longer merged into one write. With the
// span fill, adjacent clears are one list entry of one fill; on the copy
// path (the reference) they are one copy, cut at the record cap.
#[test]
fn adjacent_row_clears_in_a_word_request_stage_one_write() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH row-clear runs") else {
        return;
    };
    let mut f = UploadOrderSh::with_map(&device, &raw, 128, eight_clusters());
    let pools = f.state.gpu.as_ref().expect("GPU pools");
    let targets = pools.stream_targets(&f.sh.mover_channel, f.state.grid_dimensions);
    // The id-27 family's last three row pairs, out of order and repeated.
    let rows = (pools.row_pair_target(27, 0).unwrap().size() / 8) as u32;
    assert!(rows >= 3, "the fixture has {rows} row pairs");
    let request = crate::render::sh_streaming::requests::WordRequest {
        row_clears: vec![
            (27, rows - 1),
            (27, rows - 3),
            (27, rows - 2),
            (27, rows - 2),
        ],
        ..Default::default()
    };
    // One fill: its value header and one entry of six words.
    let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
    super::stream_job::write_word_request(&mut uploads, &request, &targets, WIDE)
        .expect("the rows are in the row-pair buffer");
    assert_eq!(
        (
            uploads.copy_count(),
            uploads.fill_count(),
            uploads.byte_len()
        ),
        (1, 1, 16)
    );

    f.state.gpu.as_mut().unwrap().zero_with_copies();
    let pools = f.state.gpu.as_ref().unwrap();
    let targets = pools.stream_targets(&f.sh.mover_channel, f.state.grid_dimensions);
    let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
    super::stream_job::write_word_request(&mut uploads, &request, &targets, WIDE).unwrap();
    assert_eq!((uploads.copy_count(), uploads.byte_len()), (1, 24));

    // A record cap of two row pairs cuts the run.
    let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
    let cap = SliceBound {
        bytes: 16,
        copies: 1,
    };
    super::stream_job::write_word_request(&mut uploads, &request, &targets, cap).unwrap();
    assert_eq!((uploads.copy_count(), uploads.byte_len()), (2, 24));
}

/// AC 23 (bound half, P91): a Settling drain lands everything built with no
/// landing bound; the next play drain is bounded again.
#[test]
fn a_settling_drain_lands_everything_built() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream settling") else {
        return;
    };
    let bound = SliceBound {
        bytes: 1024,
        copies: 2,
    };
    let mut rig = Rig::new(
        &device,
        raw,
        eight_clusters(),
        LandingPolicy::Bounded,
        bound,
    );
    rig.drain(&[0, 1, 2, 3]).unwrap();
    rig.wait_idle();
    let before = rig.log().len();
    rig.drain_batch(
        ShDrainBatch {
            settling: true,
            ..ShDrainBatch::default()
        },
        &[],
    )
    .unwrap();
    assert_eq!(rig.f.state.stream_out(), 0, "everything built landed");
    assert!(rig.log().len() - before > 1, "past the bound");

    rig.compose_if_dirty();
    rig.drain(&[4, 5, 6, 7]).unwrap();
    rig.wait_idle();
    let before = rig.log().len();
    rig.drain(&[]).unwrap();
    let landed = &rig.log()[before..];
    let bytes: u64 = landed.iter().map(|slice| slice.bytes).sum();
    let copies: u32 = landed.iter().map(|slice| slice.copies).sum();
    assert!(landed.len() == 1 || (bytes <= bound.bytes && copies <= bound.copies));
    assert!(rig.f.state.stream_out() > 0, "play is bounded again");
    rig.land_everything();
}

/// AC 20 (P15): a generation reset drops every request out and waits on
/// none of it; nothing of the old session lands. Unload drops the rest off
/// the frame thread without waiting.
#[test]
fn session_end_drops_every_request_out_and_waits_on_nothing() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream session end") else {
        return;
    };
    let mut rig = Rig::new(
        &device,
        raw.clone(),
        eight_clusters(),
        LandingPolicy::Bounded,
        WIDE,
    );
    rig.install_and_promote(&[0]);
    let release = rig.park();
    rig.evict(&[0]);
    rig.f.state.targets.insert(1);
    rig.drain(&[1]).unwrap();
    let floor = rig.f.state.stream_next_ticket();
    assert!(
        rig.f.state.stream_out() >= 2,
        "a zeroing and an install out"
    );

    let generation = rig.f.state.generation + 1;
    let content_tag = rig.f.state.content_tag;
    let (reset, waited) = without_waiting(release, || {
        let Rig {
            f, device, queue, ..
        } = &mut rig;
        f.state.drain(
            device,
            queue,
            &mut f.sh,
            &f.weights,
            ShDrainBatch {
                generation,
                content_tag,
                target_reset: Some(vec![0b1]),
                ..ShDrainBatch::default()
            },
        )
    });
    reset.expect("reset drain");
    assert!(!waited, "the reset drain waited on the parked thread");
    assert_eq!(rig.f.state.stream_out(), 1, "only the new session's clear");
    let logged = rig.log().len();
    rig.land_everything();
    assert!(
        rig.log()[logged..]
            .iter()
            .all(|slice| slice.ticket >= floor),
        "nothing of the old session lands"
    );
    rig.assert_gpu_matches_mirror();
    rig.install_and_promote(&[0]);
    rig.assert_gpu_matches_mirror();

    // Unload with requests out: the state drops without waiting, and the
    // thread drops what was out once it runs again.
    let release = rig.park();
    rig.drain(&[2]).unwrap();
    let Rig {
        f, thread, queue, ..
    } = rig;
    let ((), waited) = without_waiting(release, move || drop(f));
    assert!(!waited, "unload waited on the parked thread");
    let (send, receive) = mpsc::channel();
    thread.run_on_thread(move || send.send(()).unwrap());
    receive.recv().expect("the thread ran the close");
    drop(queue);
    eprintln!("[ShStreamProof] reset and unload dropped requests out; GPU");
}

/// AC 21 (P87): a failed build, and a gone stream thread, are fatal drain
/// errors, and nothing lands after them.
#[test]
fn a_failed_build_or_a_gone_thread_fails_the_drain() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream failure") else {
        return;
    };
    let mut rig = Rig::new(
        &device,
        raw.clone(),
        eight_clusters(),
        LandingPolicy::Bounded,
        WIDE,
    );
    rig.install_and_promote(&[0]);
    let release = rig.park();
    rig.f
        .state
        .send_failing_build(&rig.device, &rig.queue)
        .unwrap();
    rig.drain(&[1]).unwrap();
    release.send(()).unwrap();
    rig.wait_idle();
    let logged = rig.log().len();
    let failed = rig.drain(&[]);
    assert!(
        matches!(failed, Err(ShResidencyDrainError::StreamFailed(_))),
        "{failed:?}"
    );
    assert!(matches!(
        rig.drain(&[]),
        Err(ShResidencyDrainError::StreamFailed(_))
    ));
    assert_eq!(rig.log().len(), logged, "nothing lands after the failure");

    // A gone thread: the synchronous landing waits on a lane whose thread
    // exits before it builds.
    let mut rig = Rig::new(
        &device,
        raw,
        eight_clusters(),
        LandingPolicy::Synchronous,
        WIDE,
    );
    rig.thread.exit();
    let failed = rig.drain(&[0]);
    assert!(
        matches!(failed, Err(ShResidencyDrainError::StreamFailed(_))),
        "{failed:?}"
    );
    assert!(matches!(
        rig.drain(&[]),
        Err(ShResidencyDrainError::StreamFailed(_))
    ));
}

#[path = "install_stream_tests.rs"]
mod install_stream_tests;
