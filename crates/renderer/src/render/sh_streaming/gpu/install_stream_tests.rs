//! GPU proofs for the install split: placement on the frame thread records
//! only, the stream thread parses, packs and stages, and the cluster is
//! installed in the drain its batch lands. Each test orders the stream
//! thread against the drains by handshake, as `stream_tests` does.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use postretro_memory::Family;

use super::super::limit_tests::replace_shape;
use super::*;

/// AC 4 (install half, P9): over drains that place installs, land them and
/// promote, the frame thread reads no payload body, stages no byte, creates
/// no staging buffer, records no copy and finishes no encoder, with sparse
/// rows of N and 4N bytes (one and four entries) at equal node, patch and row
/// counts; its counted work is equal for both. The stream thread reads the
/// bodies, four times the bytes at 4N.
#[test]
fn install_drains_do_no_byte_work_on_the_frame_thread_at_n_and_4n() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH install frame-thread work") else {
        return;
    };
    let mut frame = Vec::new();
    let mut read = Vec::new();
    for entries in [1u32, 4] {
        let map = eight_clusters().with_entries_per_row(entries);
        let mut rig = Rig::new(&device, raw.clone(), map, LandingPolicy::Bounded, WIDE);
        rig.wait_idle();
        let _ = work_counters::take();
        let _ = rig.stream_work();
        let clusters: Vec<u32> = (0..4).collect();
        assert_eq!(rig.drain(&clusters).unwrap().placed, clusters);
        rig.land_everything();
        rig.compose_if_dirty();
        rig.wait_idle();
        rig.drain(&[]).unwrap();
        rig.land_everything();
        assert_eq!(rig.f.state.sampleable.len(), 4);

        frame.push(work_counters::take());
        let stream = rig.stream_work();
        assert!(
            stream.staged_bytes > 0 && stream.copies_recorded > 0 && stream.encoders_finished > 0,
            "{entries}: the stream thread did the byte work: {stream:?}"
        );
        read.push(stream.payload_bytes_read);
        rig.assert_gpu_matches_mirror();
    }
    assert_eq!(frame[0], StreamWork::default(), "no frame byte work at N");
    assert_eq!(frame[0], frame[1], "equal frame work at N and 4N");
    assert!(read[0] > 0);
    assert_eq!(
        read[1],
        4 * read[0],
        "the stream read four times the bodies"
    );
    eprintln!("[ShInstallProof] install byte work ran on the stream thread at N and 4N; GPU");
}

/// AC 7 (P79) and AC 15 (P83): the drain that places an install submits
/// none of its writes, and no compose plan names its rows until the drain
/// its batch lands, which reports it installed. It is sampleable in the
/// drain that lands its promotion, never the drain that asks for it, and
/// never before the compose that covered it.
#[test]
fn a_placement_drain_submits_nothing_and_the_landing_drain_installs() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH install landing") else {
        return;
    };
    let mut rig = Rig::new(&device, raw, eight_clusters(), LandingPolicy::Bounded, WIDE);
    rig.wait_idle();
    rig.f.state.compose_membership_touched.clear();
    let first_ticket = rig.f.state.stream_next_ticket();
    let outcome = rig.drain(&[0]).unwrap();
    assert_eq!(outcome.placed, [0]);
    assert!(outcome.installed.is_empty());
    assert!(
        rig.log().iter().all(|slice| slice.ticket < first_ticket),
        "the placing drain submitted none of its writes"
    );
    assert!(!rig.f.state.installed[&0].landed);
    assert!(rig.f.state.indirect_dirty_rows.is_empty());
    assert!(rig.f.state.compose_membership_touched.rows().is_empty());
    assert!(!rig.f.state.pending_promotion.contains(&0));

    // Built, then landed: installed in that drain, in compose from there.
    rig.wait_idle();
    let outcome = rig.drain(&[]).unwrap();
    assert_eq!(outcome.installed, [0]);
    assert!(rig.f.state.installed[&0].landed);
    assert!(!rig.f.state.indirect_dirty_rows.is_empty());
    assert!(!rig.f.state.compose_membership_touched.rows().is_empty());

    assert!(outcome.sampleable.is_empty());

    // No compose yet: no promotion.
    rig.wait_idle();
    assert!(rig.drain(&[]).unwrap().sampleable.is_empty());
    rig.wait_idle();
    assert!(rig.drain(&[]).unwrap().sampleable.is_empty());
    assert!(!rig.f.state.sampleable.contains(&0));
    assert!(rig.f.state.pending_promotion.contains(&0));

    // The drain after compose asks; the one that lands its request makes
    // it sampleable, and its outcome tells the controller so, once.
    rig.f.compose(&rig.device, &rig.queue);
    let asking = rig.drain(&[]).unwrap();
    assert!(!rig.f.state.pending_promotion.contains(&0), "promoted");
    assert!(
        !rig.f.state.sampleable.contains(&0) && asking.sampleable.is_empty(),
        "not in the drain that asks"
    );
    rig.wait_idle();
    let landing = rig.drain(&[]).unwrap();
    assert!(rig.f.state.sampleable.contains(&0));
    assert_eq!(landing.sampleable, [0], "the drain that lands it names it");
    rig.wait_idle();
    assert!(rig.drain(&[]).unwrap().sampleable.is_empty(), "named once");
    rig.assert_gpu_matches_mirror();
    eprintln!("[ShInstallProof] placed, landed, then promoted at its landing; GPU");
}

/// AC 6 (P10): an install that fits only in the range an out eviction
/// released is placed in that drain: no wait, no further victim, no growth.
#[test]
fn an_install_into_a_range_whose_zeroing_is_out_is_placed_that_drain() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH install behind a zeroing") else {
        return;
    };
    let map = SyntheticMap::new([16, 4, 4], [1, 1, 1])
        .direct_base_only()
        .with_empty_rows(27, &[0, 1, 2, 3]);
    let mut f = UploadOrderSh::with_map(&device, &raw, 128, map);
    // Two one-brick layers: two residents fill it.
    replace_shape(
        &mut f,
        &device,
        &raw,
        &device.limits(),
        AtlasShape {
            tiles_per_row: 8,
            tiles_per_layer: 64,
            layers: 2,
            slots: 128,
        },
    );
    f.state.set_landing_bound(WIDE);
    f.state.set_landing_policy(LandingPolicy::Synchronous);
    let thread = StreamThread::spawn(device.clone()).expect("spawn the stream thread");
    f.state.attach_stream(&thread, &Default::default());
    let mut rig = Rig {
        f,
        thread,
        queue: UploadQueue::new(&device, raw, true),
        device: device.clone(),
        warm_log: 0,
    };
    rig.install_and_promote(&[0, 1]);
    rig.f.state.set_landing_policy(LandingPolicy::Bounded);
    let growths = rig.f.growth_events();

    let release = rig.park();
    rig.f.state.targets.remove(&0);
    let (outcome, waited) = without_waiting(release.clone(), || {
        rig.drain_batch(
            ShDrainBatch {
                evictions: vec![0],
                mandatory: vec![2],
                ..ShDrainBatch::default()
            },
            &[2],
        )
    });
    let outcome = outcome.unwrap();
    assert!(!waited, "the drain waited on the parked thread");
    assert_eq!(outcome.evicted, [0]);
    assert_eq!(outcome.placed, [2], "placed behind the zeroing");
    assert!(outcome.pool_refused.is_empty() && outcome.refused.is_empty());
    assert_eq!(rig.f.growth_events(), growths, "no growth");
    assert_eq!(rig.f.state.gpu.as_ref().unwrap().shape.layers, 2);
    drop(release);
    rig.land_everything();
    rig.compose_if_dirty();
    rig.wait_idle();
    rig.drain(&[]).unwrap();
    rig.land_everything();
    assert!(rig.f.state.sampleable.contains(&2));
    rig.assert_gpu_matches_mirror();
    eprintln!("[ShInstallProof] placed into a range whose zeroing was out; GPU");
}

/// AC 9 (P81), the renderer's half: a placed cluster that leaves the targets
/// while its batch is out is not evicted then; it lands, is installed, and
/// then departs by eviction with its references released once.
#[test]
fn a_placed_cluster_that_leaves_lands_installs_and_departs() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH placed departure") else {
        return;
    };
    let mut rig = Rig::new(&device, raw, eight_clusters(), LandingPolicy::Bounded, WIDE);
    let release = rig.park();
    assert_eq!(rig.drain(&[0]).unwrap().placed, [0]);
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
    assert!(outcome.evicted.is_empty(), "not confirmed while out");
    assert!(rig.f.state.installed.contains_key(&0));
    release.send(()).unwrap();
    rig.wait_idle();
    let outcome = rig.drain(&[]).unwrap();
    assert_eq!(outcome.installed, [0], "landed and installed");
    rig.evict(&[0]);
    rig.land_everything();
    assert!(rig.f.state.installed.is_empty());
    assert!(
        rig.f.state.storage_refs.is_empty(),
        "references released once"
    );
    assert!(rig.f.state.node_slots.is_empty());
    rig.assert_gpu_matches_mirror();
    eprintln!("[ShInstallProof] placed cluster left, landed, then departed; GPU");
}

/// AC 10 (P82): a cluster sharing storage an unlanded install first writes
/// is installed no earlier than that install, and sampleable no earlier
/// than the compose that covers the shared storage.
#[test]
fn a_cluster_sharing_an_unlanded_installs_storage_never_gets_ahead_of_it() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shared unlanded install") else {
        return;
    };
    // Cluster 1 also names cluster 0's brick: its node, words and rows.
    let map = eight_clusters().with_halo_brick(1, 0);
    let mut rig = Rig::new(&device, raw, map, LandingPolicy::Bounded, WIDE);
    let release = rig.park();
    assert_eq!(rig.drain(&[0]).unwrap().placed, [0]);
    assert_eq!(rig.drain(&[1]).unwrap().placed, [1]);
    drop(release);
    let ahead = |rig: &Rig, of: &dyn Fn(&ShResidencyState, u32) -> bool| {
        of(&rig.f.state, 1) && !of(&rig.f.state, 0)
    };
    let landed = |state: &ShResidencyState, id: u32| state.installed[&id].landed;
    let sampleable = |state: &ShResidencyState, id: u32| state.sampleable.contains(&id);
    for _ in 0..16 {
        rig.wait_idle();
        rig.drain(&[]).unwrap();
        assert!(!ahead(&rig, &landed), "installed ahead of its writer");
        assert!(!ahead(&rig, &sampleable), "sampleable ahead of its writer");
        if landed(&rig.f.state, 1) {
            let installed = &rig.f.state.installed;
            assert!(
                installed[&1].required_indirect_epoch >= installed[&0].required_indirect_epoch,
                "waits for the compose that covers the shared storage"
            );
        }
        if rig.f.state.sampleable.len() == 2 {
            break;
        }
        rig.compose_if_dirty();
    }
    assert_eq!(rig.f.state.sampleable.len(), 2);
    rig.assert_gpu_matches_mirror();
    eprintln!("[ShInstallProof] shared storage behind an unlanded install; GPU");
}

/// AC 19 (P86), the renderer's half: with builds held back at N and 4N
/// payload bytes, the stream's payload row holds exactly the placed payloads
/// and the ledger's staging bytes do not move. Once every batch has landed
/// and its staging is recycled, the payload row is back where it began and
/// the staging batches hold, ledger bytes less the lane's recycled ones, is
/// too; what the pool keeps for reuse stays under its retention cap.
#[test]
fn held_builds_keep_payload_and_staging_bytes_bounded_and_return() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH stream held bytes") else {
        return;
    };
    for entries in [1u32, 4] {
        let map = eight_clusters().with_entries_per_row(entries);
        let mut rig = Rig::new(&device, raw.clone(), map, LandingPolicy::Bounded, WIDE);
        rig.wait_idle();
        let settle = |rig: &Rig| {
            rig.wait_idle();
            rig.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            rig.wait_idle();
        };
        let ledger = |rig: &Rig| {
            rig.device
                .ledger()
                .snapshot()
                .family_bytes()
                .into_iter()
                .find(|(family, _)| *family == Family::Staging)
                .map_or(0, |(_, bytes)| bytes)
        };
        let held = |rig: &Rig| ledger(rig) - rig.f.state.stream_staging_free_bytes();
        settle(&rig);
        let start = (rig.f.state.stream_payload_bytes(), ledger(&rig), held(&rig));
        let clusters: Vec<u32> = (0..4).collect();
        let bound: u64 = clusters
            .iter()
            .map(|&id| rig.f.prepared(id).chunk.bytes.len() as u64)
            .sum();

        let release = rig.park();
        assert_eq!(rig.drain(&clusters).unwrap().placed, clusters);
        assert_eq!(
            rig.f.state.stream_payload_bytes(),
            start.0 + bound,
            "{entries}: the row holds the placed payloads, no more"
        );
        assert_eq!(ledger(&rig), start.1, "{entries}: no build, no staging");
        release.send(()).unwrap();
        rig.land_everything();
        settle(&rig);
        assert_eq!(rig.f.state.stream_payload_bytes(), start.0);
        assert_eq!(
            held(&rig),
            start.2,
            "{entries}: every batch's staging came back"
        );
        assert!(
            ledger(&rig) - start.1
                <= crate::render::uploads::staging_pool::MAX_POOLED_STAGING_BYTES,
            "{entries}: the pool keeps no more than its cap"
        );
    }
    eprintln!("[ShInstallProof] held builds: payload and staging bytes bounded; GPU");
}
