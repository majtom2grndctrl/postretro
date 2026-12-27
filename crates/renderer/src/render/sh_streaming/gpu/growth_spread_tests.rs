//! GPU proofs of a growth across drains: the sizing hold, the size on the
//! stream thread, the generation created and zeroed on the upload thread,
//! slices on the write stream, dual writes from arrival, the swap, and every
//! generation dropped off the frame thread. Fixed counts and handshakes
//! order them; no test sleeps.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeSet;

use super::limit_tests::finish_retirement;
use super::pool_admission_tests::{admit, fixture};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::level_pool_zeroing_tests::{
    assert_buffer_zeroed, assert_layers_zeroed, take_zeroed,
};
use crate::render::sh_streaming::growth::ledger::{CreationHold, GenerationEvent};
use crate::render::sh_streaming::install_tests::SyntheticMap;
use crate::render::uploads::stream_landing::LandingPolicy;

const ALL: [u32; 5] = [0, 1, 2, 3, 4];
/// A model test's fixed count: batches, the size and the generation each
/// come back this many drains after their request.
const COUNT: u32 = 2;

/// Five one-brick clusters with direct and animated compose and a sparse row
/// each, over a pool of two one-brick layers, the first two resident; then
/// the stream lands at the fixed count.
fn spread_fixture(device: &GpuDevice, raw: &wgpu::Queue, queue: &UploadQueue) -> UploadOrderSh {
    spread_fixture_of(device, raw, queue, 5)
}

fn spread_fixture_of(
    device: &GpuDevice,
    raw: &wgpu::Queue,
    queue: &UploadQueue,
    clusters: u32,
) -> UploadOrderSh {
    let mut f = fixture(
        device,
        raw,
        SyntheticMap::new([4 * clusters, 4, 4], [1, 1, 1]),
        2,
    );
    // Capture's synchronous landing places them, growing the sparse pools
    // whole if they must: an earlier frame's work.
    let outcome = f.drain_many(device, queue, &[0, 1]).unwrap();
    assert_eq!(outcome.placed, [0, 1]);
    f.compose(device, queue);
    f.drain_batch(device, queue, ShDrainBatch::default(), &[])
        .unwrap();
    // A growth then waits behind no retiring generation.
    finish_retirement(&mut f, device);
    f.state.set_landing_policy(LandingPolicy::FixedCount(COUNT));
    f
}

fn ids(prepared: &[postretro_level_loader::PreparedShCluster]) -> Vec<u32> {
    let mut ids: Vec<u32> = prepared
        .iter()
        .map(|ready| ready.chunk.cluster_id)
        .collect();
    ids.sort_unstable();
    ids
}

/// Every byte of `layers` array layers of `texture`, block rows padded out.
fn texture_layers(
    device: &GpuDevice,
    queue: &UploadQueue,
    texture: &wgpu::Texture,
    layers: u32,
) -> Vec<u8> {
    let format = texture.format();
    let (block_width, block_height) = format.block_dimensions();
    let block_bytes = format.block_copy_size(None).unwrap();
    let size = texture.size();
    let row_bytes = size.width.div_ceil(block_width) * block_bytes;
    let padded = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let rows = size.height.div_ceil(block_height);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("SH growth readback"),
        size: u64::from(padded * rows * layers),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(rows),
            },
        },
        wgpu::Extent3d {
            depth_or_array_layers: layers,
            ..size
        },
    );
    queue.submit([encoder.finish()]);
    map_bytes(device, &buffer)
}

fn buffer_range(
    device: &GpuDevice,
    queue: &UploadQueue,
    source: &wgpu::Buffer,
    offset: u64,
    size: u64,
) -> Vec<u8> {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("SH growth buffer readback"),
        size: size.max(4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, offset, &buffer, 0, size);
    queue.submit([encoder.finish()]);
    map_bytes(device, &buffer)
}

fn map_bytes(device: &GpuDevice, buffer: &wgpu::Buffer) -> Vec<u8> {
    let (send, receive) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap()
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    receive.recv().unwrap().unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    bytes
}

/// Drain until the swap, composing every frame with the animated light, each
/// drain's outcome checked: the waiters wait and nothing places.
fn drain_to_swap(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    ready: &[u32],
) -> postretro_level_loader::ShDrainOutcome {
    for _ in 0..64 {
        let outcome = admit(f, device, queue, &ALL, &[], ready);
        assert!(
            outcome.placed.is_empty(),
            "no waiter places before the drain after the swap"
        );
        assert!(!outcome.pool_held);
        f.compose_frame(device, queue, false);
        if !outcome.growth_waiters.is_empty() {
            return outcome;
        }
        assert_eq!(
            ids(&outcome.waiting),
            ready,
            "every waiter waits for the swap"
        );
    }
    panic!("the growth never swapped");
}

/// AC 41, 43, 45, 46, 48, 49, 53, 56: the drain that asks creates and sizes
/// nothing, and nothing places or evicts after the ask; the stream thread
/// sizes it and the hold lasts to the size's drain, at the fixed count; the
/// upload thread creates and zeroes every layer and buffer range before the
/// generation arrives; slices of whole records copy the rest; a mandatory
/// install past the old size waits; the swap drain places none of the
/// waiters; and at the swap the new generation holds what the old held,
/// composed words an animated light rewrote every frame included.
#[test]
fn a_growth_holds_sizes_off_frame_spreads_and_swaps_equal() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth across drains") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw, true);
    let mut f = spread_fixture(&device, &raw_queue(&queue), &queue);
    // A node or row a slice, and small zeroing jobs, so both pace.
    f.state.growth.slice_bound = (1, 1, 4096);
    f.state.growth.lane.set_zero_bound(4 << 10);
    let ledger = f.state.growth.lane.ledger();

    // The ask: what fits places, the first that does not asks, and every
    // later one waits behind it.
    let sized_here = f.state.growth.frame_sizings;
    let outcome = admit(&mut f, &device, &queue, &ALL, &[], &[2, 3, 4]);
    let waiters = ids(&outcome.waiting);
    assert!(
        !waiters.is_empty(),
        "the pool runs short: {:?}",
        outcome.placed
    );
    assert!(outcome.evicted.is_empty());
    assert!(outcome.pool_held, "the hold runs from the ask");
    assert!(
        ledger.lock().unwrap().events.is_empty(),
        "the asking drain creates nothing"
    );
    assert_eq!(
        f.state.growth.frame_sizings, sized_here,
        "and sizes nothing on the frame thread"
    );
    let slots = f.state.dense_slots.clone();
    let rows = f.state.sparse_pools.clone();
    // Held: a departure does not leave, the waiters wait, and no allocator
    // changes; the stream lands and compose goes on.
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                mandatory: ALL.to_vec(),
                target_remove: vec![1],
                evictions: vec![1],
                ..ShDrainBatch::default()
            },
            &waiters,
        )
        .unwrap();
    assert!(outcome.pool_held && outcome.evicted.is_empty() && outcome.placed.is_empty());
    assert_eq!(ids(&outcome.waiting), waiters);
    assert_eq!(
        outcome.waiting_blocked, waiters,
        "the hold keeps every waiter from trying"
    );
    assert_eq!(f.state.dense_slots, slots, "the hold freezes the pool");
    assert_eq!(f.state.sparse_pools, rows);
    f.compose_frame(&device, &queue, false);
    // The size's drain ends the hold.
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                mandatory: ALL.to_vec(),
                target_add: vec![1],
                ..ShDrainBatch::default()
            },
            &[],
        )
        .unwrap();
    assert!(!outcome.pool_held, "the hold ends in the size's drain");
    let size = f.state.growth.last_size.clone().expect("the size returned");
    assert_eq!(size.sized_on.as_deref(), Some("render-stream"));
    assert_eq!(f.state.growth.frame_sizings, sized_here);
    assert!(f.state.growth.is_creating());

    let old_layers = f.state.gpu.as_ref().unwrap().shape.layers;
    let outcome = drain_to_swap(&mut f, &device, &queue, &waiters);
    assert_eq!(outcome.growth_waiters, waiters);
    assert_eq!(
        ids(&outcome.waiting),
        waiters,
        "none placed in the swap drain"
    );

    // The swap: the new generation holds what the old held.
    let pools = f.state.gpu.as_ref().unwrap();
    assert!(pools.shape.layers > old_layers);
    let retired = &pools
        .retiring_dense
        .as_ref()
        .expect("the old generation retires")
        .dense;
    let mut pairs = vec![(&retired.base, &pools.base), (&retired.total, &pools.total)];
    for (old, new) in [
        (&retired.direct_atlas, &pools.direct_atlas),
        (&retired.direct_handoff, &pools.direct_handoff),
        (&retired.direct_intermediate, &pools.direct_intermediate),
    ] {
        if let (Some(old), Some(new)) = (old, new) {
            pairs.push((&old.texture, &new.texture));
        }
    }
    assert!(
        pairs.len() >= 4,
        "the direct and animated atlases spread too"
    );
    for (old, new) in pairs {
        assert_eq!(
            texture_layers(&device, &queue, old, old_layers),
            texture_layers(&device, &queue, new, old_layers),
            "{:?}",
            new.format()
        );
    }

    // Each sparse family that grew: its row pairs whole, and each live row's
    // entries, entry offsets and tiles.
    let sparse = pools.retired_sparse_pairs();
    for (section_id, old, new) in &sparse {
        let size = old.row_pairs.size();
        assert_eq!(
            buffer_range(&device, &queue, &old.row_pairs, 0, size),
            buffer_range(&device, &queue, &new.row_pairs, 0, size),
            "id-{section_id} row pairs"
        );
        for (row, entries, tiles) in f.state.sparse_pools[section_id].live_rows_from(0) {
            let read = |family: &SparseFamilyBuffers| {
                let offsets = (u64::from(family.compaction_entry_offset_words)
                    + u64::from(entries.start))
                    * 4;
                [
                    buffer_range(
                        &device,
                        &queue,
                        &family.lights,
                        u64::from(entries.start) * 4,
                        u64::from(entries.len) * 4,
                    ),
                    buffer_range(
                        &device,
                        &queue,
                        &family.compaction_metadata,
                        offsets,
                        u64::from(entries.len) * 4,
                    ),
                    buffer_range(
                        &device,
                        &queue,
                        &family.tiles,
                        u64::from(tiles.start) * 2,
                        u64::from(tiles.len) * 2,
                    ),
                ]
            };
            assert_eq!(read(old), read(new), "id-{section_id} row {row}");
        }
    }
    eprintln!("[ShGrowth] {} sparse families grew", sparse.len());

    // Zeroing: on the upload thread, every dense layer, under its bound,
    // before the arrival; the slices took one whole record each.
    let events = ledger.lock().unwrap().events.clone();
    let arrived = events
        .iter()
        .position(|event| matches!(event, GenerationEvent::Arrived { .. }))
        .expect("the generation arrived");
    let mut layers_zeroed = 0;
    for event in &events {
        match *event {
            GenerationEvent::Created {
                on_upload_thread, ..
            } => assert!(on_upload_thread),
            GenerationEvent::Zeroed {
                bytes,
                items,
                on_upload_thread,
                ..
            } => {
                assert!(on_upload_thread);
                assert!(
                    items == 1 || bytes <= 4 << 10,
                    "{bytes} bytes in {items} items"
                );
                layers_zeroed += items;
            }
            _ => {}
        }
    }
    assert!(
        events[..arrived]
            .iter()
            .all(|event| !matches!(event, GenerationEvent::Retired { .. }))
    );
    assert!(
        events[arrived..]
            .iter()
            .all(|event| !matches!(event, GenerationEvent::Zeroed { .. })),
        "every zeroing lands before the arrival"
    );
    let pools = f.state.gpu.as_ref().unwrap();
    let dense_layers: usize = pools
        .live_atlases()
        .iter()
        .map(|texture| texture.depth_or_array_layers() as usize)
        .sum();
    assert!(
        layers_zeroed >= dense_layers,
        "every dense layer zeroed whole"
    );
    let log = &f.state.growth.slice_log;
    assert!(log.len() > 1 && log.last().unwrap().last);
    assert!(
        log.iter().all(|slice| slice.nodes + slice.rows <= 1),
        "{log:?}"
    );

    // From the next drain the waiters place, and the retired generation
    // drops off the frame thread.
    let outcome = admit(&mut f, &device, &queue, &ALL, &[], &waiters);
    assert_eq!(outcome.placed, waiters);
    finish_retirement(&mut f, &device);
    let _ = f.state.growth.lane.settle();
    let events = ledger.lock().unwrap().events.clone();
    assert!(events.contains(&GenerationEvent::Retired {
        on_upload_thread: true
    }));
    assert!(events.iter().all(|event| !matches!(
        event,
        GenerationEvent::Retired {
            on_upload_thread: false
        }
    )));
    eprintln!("[ShGrowth] held, sized off frame, spread and swapped equal; ran on GPU");
}

fn raw_queue(queue: &UploadQueue) -> wgpu::Queue {
    queue.raw().clone()
}

/// An upload thread the test holds, so it can wait for every in-play job
/// queued before: a handshake, never a clock.
fn attached_uploads(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    raw: &wgpu::Queue,
) -> crate::render::UploadThread {
    let thread = crate::render::UploadThread::spawn(device.clone(), raw.clone()).unwrap();
    f.state.attach_growth_uploads(thread.submitter().unwrap());
    thread
}

fn upload_fence(thread: &crate::render::UploadThread) {
    let (send, receive) = std::sync::mpsc::channel();
    assert!(thread.submitter().unwrap().submit_in_play(
        |_: &crate::render::UploadContext| Ok(()),
        move |_: Result<(), crate::render::UploadError>| send.send(()).unwrap(),
    ));
    receive.recv().unwrap();
}

/// Ask a growth with `ready` and return the clusters waiting on it.
fn ask(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    mandatory: &[u32],
    ready: &[u32],
) -> Vec<u32> {
    let outcome = admit(f, device, queue, mandatory, &[], ready);
    assert!(
        outcome.pool_held,
        "placed {:?} waiting {:?} refused {:?} {:?} {:?} deferred {:?}",
        outcome.placed,
        ids(&outcome.waiting),
        outcome.refused,
        outcome.whole_map_refused,
        outcome.pool_refused,
        outcome.deferred.len()
    );
    ids(&outcome.waiting)
}

fn reset_generation(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    clusters: u32,
) -> postretro_level_loader::ShDrainOutcome {
    let generation = f.state.generation + 1;
    f.state
        .drain(
            device,
            queue,
            &mut f.sh,
            &f.weights,
            ShDrainBatch {
                generation,
                content_tag: f.state.content_tag,
                target_reset: Some(vec![(1u64 << clusters) - 1]),
                ..ShDrainBatch::default()
            },
        )
        .unwrap()
}

fn created(events: &[GenerationEvent]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, GenerationEvent::Created { .. }))
        .count()
}

fn dropped_off_frame(events: &[GenerationEvent]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            GenerationEvent::Retired {
                on_upload_thread: true
            } | GenerationEvent::Dropped {
                on_upload_thread: true,
                ..
            }
        )
    }) && !events.iter().any(|event| {
        matches!(
            event,
            GenerationEvent::Retired {
                on_upload_thread: false
            } | GenerationEvent::Dropped {
                on_upload_thread: false,
                ..
            }
        )
    })
}

/// AC 50 (P24, P35) and AC 45 (P54): unload mid-spread, a generation reset
/// before arrival, and a reset while the stream thread sizes each wait on
/// nothing and drop what the growth made off the frame thread; nothing of it
/// binds in the next session, and a size back after a reset creates nothing.
#[test]
fn session_end_drops_the_generation_off_the_frame_thread() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth session end") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);

    // Unload mid-spread.
    let mut f = spread_fixture(&device, &raw, &queue);
    let uploads = attached_uploads(&mut f, &device, &raw);
    f.state.growth.slice_bound = (1, 1, 4096);
    let ledger = f.state.growth.lane.ledger();
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    for _ in 0..32 {
        if f.state.growth.is_spreading() {
            break;
        }
        admit(&mut f, &device, &queue, &ALL, &[], &waiters);
    }
    assert!(f.state.growth.is_spreading());
    drop(f);
    upload_fence(&uploads);
    let events = ledger.lock().unwrap().events.clone();
    assert_eq!(created(&events), 1);
    assert!(dropped_off_frame(&events), "{events:?}");

    // A generation reset before the arrival: the creation is built and held
    // past its cancel check.
    let mut f = spread_fixture(&device, &raw, &queue);
    let uploads = attached_uploads(&mut f, &device, &raw);
    let ledger = f.state.growth.lane.ledger();
    let (hold, reached, release) = CreationHold::new();
    f.state.growth.lane.hold_next_creation = Some(hold);
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    for _ in 0..8 {
        if reached.try_recv().is_ok() {
            break;
        }
        admit(&mut f, &device, &queue, &ALL, &[], &waiters);
        if f.state.growth.is_creating() && f.state.growth.lane.has_out() {
            reached.recv().unwrap();
            break;
        }
    }
    let outcome = reset_generation(&mut f, &device, &queue, 5);
    assert!(!outcome.pool_held);
    assert!(!f.state.growth.is_creating() && f.state.gpu.as_ref().unwrap().spread.is_none());
    release.send(()).unwrap();
    upload_fence(&uploads);
    let _ = reset_generation(&mut f, &device, &queue, 5);
    upload_fence(&uploads);
    let events = ledger.lock().unwrap().events.clone();
    assert_eq!(created(&events), 1);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, GenerationEvent::Arrived { .. }))
    );
    assert!(dropped_off_frame(&events), "{events:?}");
    assert!(
        f.state.gpu.as_ref().unwrap().spread.is_none(),
        "no pool of the next session binds it"
    );

    // A reset while the stream thread sizes: the hold ends in that drain and
    // the size is dropped, nothing created.
    let mut f = spread_fixture(&device, &raw, &queue);
    let uploads = attached_uploads(&mut f, &device, &raw);
    let ledger = f.state.growth.lane.ledger();
    ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    let outcome = reset_generation(&mut f, &device, &queue, 5);
    assert!(!outcome.pool_held, "the hold ends in the reset's drain");
    for _ in 0..4 {
        let _ = reset_generation(&mut f, &device, &queue, 5);
    }
    upload_fence(&uploads);
    assert_eq!(created(&ledger.lock().unwrap().events), 0);
    eprintln!("[ShGrowth] session ends dropped every generation off the frame thread; ran on GPU");
}

/// AC 45 (P60) and AC 54 (P64, P75): a size past the whole map refuses the
/// clusters that waited on it, there, with nothing created; a size no asker
/// still waits on is dropped and the hold ends; askers gone after the size
/// leave the growth to run to its swap, with no waiter named.
#[test]
fn refused_and_unasked_sizes_create_nothing() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth refusal") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);

    // Whole map: the pool is the map.
    let mut f = spread_fixture(&device, &raw, &queue);
    let pools = f.state.gpu.as_mut().unwrap();
    pools.whole_map.dense_slots = pools.shape.slots;
    let ledger = f.state.growth.lane.ledger();
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    let mut refused: Vec<u32> = Vec::new();
    for _ in 0..4 {
        let outcome = admit(&mut f, &device, &queue, &ALL, &[], &[]);
        refused.extend(
            outcome
                .growth_whole_map_refused
                .iter()
                .chain(&outcome.growth_refused),
        );
        if !refused.is_empty() {
            assert!(!outcome.pool_held, "the hold ends in the refusal's drain");
            break;
        }
    }
    // The asker: the clusters the hold kept waiting never asked, and ask
    // their own as they fail.
    assert_eq!(refused, waiters[..1]);
    assert_eq!(created(&ledger.lock().unwrap().events), 0);

    // Every asker left the targets while sizing: the size is dropped.
    let mut f = spread_fixture(&device, &raw, &queue);
    let ledger = f.state.growth.lane.ledger();
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    let kept: Vec<u32> = ALL
        .iter()
        .copied()
        .filter(|id| !waiters.contains(id))
        .collect();
    f.drain_batch(
        &device,
        &queue,
        ShDrainBatch {
            mandatory: kept.clone(),
            target_remove: waiters.clone(),
            ..ShDrainBatch::default()
        },
        &[],
    )
    .unwrap();
    for _ in 0..4 {
        let outcome = admit(&mut f, &device, &queue, &kept, &[], &[]);
        assert!(outcome.growth_waiters.is_empty());
    }
    assert!(!f.state.growth.holds_pool() && !f.state.growth.is_creating());
    assert_eq!(created(&ledger.lock().unwrap().events), 0);

    // Askers gone after the size: it runs to its swap, naming no waiter.
    let mut f = spread_fixture(&device, &raw, &queue);
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    for _ in 0..8 {
        if f.state.growth.is_creating() {
            break;
        }
        admit(&mut f, &device, &queue, &ALL, &[], &[]);
    }
    assert!(f.state.growth.is_creating());
    f.drain_batch(
        &device,
        &queue,
        ShDrainBatch {
            mandatory: kept.clone(),
            target_remove: waiters.clone(),
            ..ShDrainBatch::default()
        },
        &[],
    )
    .unwrap();
    let mut swapped = false;
    for _ in 0..64 {
        let before = f.state.growth.counters.swapped;
        let outcome = admit(&mut f, &device, &queue, &kept, &[], &[]);
        assert!(outcome.growth_waiters.is_empty());
        if f.state.growth.counters.swapped > before {
            swapped = true;
            break;
        }
    }
    assert!(swapped, "the growth ran to its swap");
    eprintln!("[ShGrowth] refused and unasked sizes created nothing; ran on GPU");
}

/// Drain with `ready` until the open growth swaps; returns its waiters.
fn grow_to_swap(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    mandatory: &[u32],
    ready: &[u32],
) -> Vec<u32> {
    let waiters = ask(f, device, queue, mandatory, ready);
    for _ in 0..256 {
        let outcome = admit(f, device, queue, mandatory, &[], &waiters);
        if !outcome.growth_waiters.is_empty() {
            return outcome.growth_waiters;
        }
    }
    panic!("the growth never swapped");
}

/// The slices copy live slots and rows alone, so the upload thread zeroes the
/// generation whole before it arrives, or wgpu clears it in a frame's submit.
#[test]
fn a_grown_generation_is_zeroed_whole_on_the_upload_thread() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth zeroing") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture(&device, &raw, &queue);
    let uploads = attached_uploads(&mut f, &device, &raw);
    let sparse = |f: &UploadOrderSh| {
        let pools = f.state.gpu.as_ref().unwrap();
        [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
            .into_iter()
            .filter_map(|section| pools.live_sparse_family(section))
            .flat_map(|family| [family.row_pairs, family.lights, family.tiles])
            .collect::<Vec<_>>()
    };
    let before = sparse(&f);
    let _ = take_zeroed(&uploads);
    grow_to_swap(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    let zeroed = take_zeroed(&uploads);
    for texture in f.state.gpu.as_ref().unwrap().live_atlases() {
        assert_layers_zeroed(&zeroed, &texture);
    }
    let mut grown = 0;
    for buffer in sparse(&f).iter().filter(|buffer| !before.contains(buffer)) {
        assert_buffer_zeroed(&zeroed, buffer);
        grown += 1;
    }
    assert!(grown > 0, "a sparse family grew");
}

/// AC 48 and AC 56: at pool sizes N and 4N, each drain's slice walks and
/// copies under its bound, a record larger than it alone and none split,
/// and each zeroing job covers under its own, a layer larger alone. AC 57's
/// growth facts: the drain meter counts every slot and row the slices
/// copied, every byte the upload thread zeroed, and the one ask and swap.
#[test]
fn slices_and_zeroing_stay_under_their_bounds_at_n_and_4n() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth bounds") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    const SLOTS: u32 = 64;
    const ROW_BYTES: u64 = 256;
    const WALK: u32 = 8;
    const ZERO: u64 = 16 << 10;
    let mut walked = Vec::new();
    for clusters in [5u32, 20] {
        let mut f = spread_fixture_of(&device, &raw, &queue, clusters);
        f.state.growth.slice_bound = (SLOTS, ROW_BYTES, WALK);
        f.state.growth.lane.set_zero_bound(ZERO);
        let ledger = f.state.growth.lane.ledger();
        let all: Vec<u32> = (0..clusters).collect();
        let ready: Vec<u32> = (2..clusters).collect();
        let before = f.state.meter.counters();
        grow_to_swap(&mut f, &device, &queue, &all, &ready);
        let grown = f.state.meter.counters().since(before);
        let log = f.state.growth.slice_log.clone();
        let zeroed: u64 = ledger
            .lock()
            .unwrap()
            .events
            .iter()
            .map(|event| match *event {
                GenerationEvent::Zeroed { bytes, .. } => bytes,
                _ => 0,
            })
            .sum();
        assert_eq!(
            (
                grown.growths_asked,
                grown.growths_swapped,
                grown.growth_slots_copied,
                grown.growth_rows_copied,
                grown.growth_zeroed_bytes
            ),
            (
                1,
                1,
                log.iter().map(|slice| u64::from(slice.slots)).sum(),
                log.iter().map(|slice| u64::from(slice.rows)).sum(),
                zeroed
            ),
            "the row's growth facts: every slice landed by the swap, every zeroing job"
        );
        assert!(grown.growth_slots_copied > 0 && grown.growth_rows_copied > 0 && zeroed > 0);
        for slice in &log {
            assert!(slice.walked <= WALK, "{slice:?}");
            assert!(
                slice.nodes == 0 || slice.rows == 0,
                "a slice ends where the dense walk does: {slice:?}"
            );
            assert!(
                slice.nodes + slice.rows == 1
                    || (slice.slots <= SLOTS && slice.row_bytes <= ROW_BYTES),
                "{slice:?}"
            );
        }
        for event in ledger.lock().unwrap().events.iter() {
            if let GenerationEvent::Zeroed { bytes, items, .. } = *event {
                assert!(
                    items == 1 || bytes <= ZERO,
                    "{bytes} bytes in {items} items"
                );
            }
        }
        assert_eq!(
            f.state.growth.most_slices_out, 1,
            "a slice waits for the last one's landing: none queues ahead"
        );
        walked.push((log.len(), f.state.growth.counters.max_walked_per_drain));
    }
    assert!(walked.iter().all(|&(_, max)| max <= u64::from(WALK)));
    assert!(
        walked[1].0 > walked[0].0,
        "4N takes more drains, each under the same bound: {walked:?}"
    );
    eprintln!("[ShGrowth] slices and zeroing bounded at N and 4N: {walked:?}; ran on GPU");
}

/// Each slice stops at a record boundary once its copy commands reach the
/// base landing bound's, dense and sparse alike, so a slice lands in about
/// one drain and holds no later request behind a backlog of its own; a
/// record larger than that goes alone. At N and 4N clusters.
#[test]
fn a_slices_copies_stay_under_the_landing_bound() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth slice copies") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    // Small enough that copies, not slots, rows or the walk, cut slices.
    const COPIES: u32 = 6;
    for clusters in [5u32, 20] {
        let mut f = spread_fixture_of(&device, &raw, &queue, clusters);
        f.state.growth.slice_bound = (4096, 1 << 30, 4096);
        f.state.growth.slice_copies = Some(COPIES);
        let all: Vec<u32> = (0..clusters).collect();
        let ready: Vec<u32> = (2..clusters).collect();
        grow_to_swap(&mut f, &device, &queue, &all, &ready);
        let log = f.state.growth.slice_log.clone();
        assert!(log.last().is_some_and(|slice| slice.last), "{log:?}");
        assert!(
            log.iter().any(|slice| slice.nodes > 0 && slice.copies > 0)
                && log.iter().any(|slice| slice.rows > 0 && slice.copies > 0),
            "dense and sparse slices both counted: {log:?}"
        );
        for slice in &log {
            assert!(
                slice.copies <= COPIES || slice.nodes + slice.rows == 1,
                "{clusters}: a slice passed the copy bound with more than one record: {slice:?}"
            );
        }
        assert!(
            log.iter()
                .filter(|slice| !slice.last)
                .any(|slice| slice.copies > COPIES / 2),
            "{clusters}: the copy bound, not another, cut the slices: {log:?}"
        );
    }
    eprintln!("[ShGrowth] each slice's copies within the landing bound at N and 4N; ran on GPU");
}

/// A request sent after the last slice, before the swap, still names the
/// old generation: it lands after the swap, and the old generation's fence
/// is armed only in the drain it lands, so the old generation never retires
/// ahead of it.
#[test]
fn the_old_generation_retires_only_after_requests_sent_before_the_swap_land() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth retirement fence") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture(&device, &raw, &queue);
    f.state.growth.slice_bound = (1, 1, 4096);
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    // Drain until the last slice is out.
    for _ in 0..256 {
        if f.state.growth.is_swapping() {
            break;
        }
        let outcome = admit(&mut f, &device, &queue, &ALL, &[], &waiters);
        assert!(
            outcome.growth_waiters.is_empty(),
            "no swap before the last slice"
        );
    }
    assert!(f.state.growth.is_swapping(), "the last slice went out");
    // A departure's zeroing, sent after the last slice: it names the live
    // generation, which the next drain's swap displaces.
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                mandatory: ALL.to_vec(),
                target_remove: vec![1],
                evictions: vec![1],
                ..ShDrainBatch::default()
            },
            &waiters,
        )
        .unwrap();
    assert_eq!(outcome.evicted, [1], "the eviction request went out");
    assert!(outcome.growth_waiters.is_empty());
    let out_before_swap = f.state.stream_out();
    assert!(
        out_before_swap >= 2,
        "the last slice and the eviction are out"
    );
    // The swap: the last slice lands, the eviction does not.
    let outcome = admit(&mut f, &device, &queue, &ALL, &[], &waiters);
    assert!(!outcome.growth_waiters.is_empty(), "the swap's drain");
    assert!(f.state.stream_out() >= 1, "the eviction is still out");
    assert!(
        f.state.growth.retirement_pending(),
        "the fence waits for the eviction's landing"
    );
    finish_retirement(&mut f, &device);
    assert!(
        f.state.gpu.as_ref().unwrap().retiring_dense.is_some(),
        "the old generation outlives the request that names it"
    );
    // The eviction lands: the fence is armed after its submit, and the old
    // generation retires once that completes.
    let rest: Vec<u32> = outcome.growth_waiters.clone();
    admit(&mut f, &device, &queue, &ALL, &[], &rest);
    assert!(
        !f.state.growth.retirement_pending(),
        "armed in the landing drain"
    );
    finish_retirement(&mut f, &device);
    assert!(
        f.state.gpu.as_ref().unwrap().retiring_dense.is_none(),
        "retired once the eviction's submission completed"
    );
    eprintln!("[ShGrowth] the retirement fence follows the last request sent before the swap; GPU");
}

/// Six clusters, three of them waiting on a growth; drained to its swap,
/// where cluster 5 runs short and is deferred, blocked. Returns the swap's
/// waiters and the growth asks counted so far.
fn swap_with_a_deferred_asker(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    mandatory: &[u32],
) -> (Vec<u32>, u64) {
    f.state.growth.slice_bound = (1, 1, 4096);
    let waiters = ask(f, device, queue, mandatory, &[2, 3, 4]);
    for _ in 0..256 {
        if f.state.growth.is_swapping() {
            break;
        }
        let outcome = admit(f, device, queue, mandatory, &[], &waiters);
        assert!(
            outcome.growth_waiters.is_empty(),
            "no swap before the last slice"
        );
    }
    assert!(f.state.growth.is_swapping(), "the last slice went out");
    // The last slice lands `COUNT` drains after the drain that sent it.
    for _ in 1..COUNT {
        let outcome = admit(f, device, queue, mandatory, &[], &waiters);
        assert!(outcome.growth_waiters.is_empty(), "the last slice is out");
    }

    // The swap's drain: cluster 5 runs short there.
    f.state.growth.short.insert(5);
    let asked = f.state.growth.counters.asked;
    let mut ready = waiters.clone();
    ready.push(5);
    let outcome = admit(f, device, queue, mandatory, &[], &ready);
    assert_eq!(outcome.growth_waiters, waiters, "the swap's drain");
    assert_eq!(
        ids(&outcome.waiting),
        ready,
        "none places in the swap's drain"
    );
    assert!(
        outcome.waiting_blocked.contains(&5),
        "the late asker returns blocked: {:?}",
        outcome.waiting_blocked
    );
    assert!(
        !outcome.pool_held,
        "no hold keeps the waiters out of the next hand-off"
    );
    assert_eq!(
        f.state.growth.counters.asked, asked,
        "no ask in the swap's drain"
    );
    assert!(!f.state.growth.is_waiter(5), "5 waits on no growth");
    (waiters, asked)
}

/// A cluster that runs short in a swap's drain does not ask there: it
/// returns blocked, holding nothing, and the drain holds no pool, so the
/// controller offers and charges the swap's waiters in the next drain.
/// There they try first, ahead of the asker riding the hand-off, and
/// place; the asker asks after them, and the new growth is sized from that
/// drain's end.
#[test]
fn an_ask_in_the_swap_drain_waits_for_the_waiters_charged_drain() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth ask in the swap drain")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture_of(&device, &raw, &queue, 6);
    let mandatory: Vec<u32> = (0..6).collect();
    let (waiters, asked) = swap_with_a_deferred_asker(&mut f, &device, &queue, &mandatory);

    // The charged drain: the asker rides ahead, as the controller hands it
    // off; the swap's waiters still try first and place, then 5 asks.
    let mut ready = vec![5];
    ready.extend(&waiters);
    let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &ready);
    assert_eq!(outcome.placed, waiters, "the swap's waiters place first");
    assert_eq!(ids(&outcome.waiting), [5]);
    assert!(outcome.pool_held, "5 asked after them");
    assert_eq!(f.state.growth.counters.asked, asked + 1);

    // The new growth is sized on the stream thread from that drain's end.
    f.state.growth.short.clear();
    f.state.growth.last_size = None;
    for _ in 0..8 {
        let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &[]);
        if !outcome.pool_held {
            break;
        }
    }
    let size = f
        .state
        .growth
        .last_size
        .clone()
        .expect("the new growth was sized");
    assert_eq!(size.sized_on.as_deref(), Some("render-stream"));
    eprintln!("[ShGrowth] an ask in the swap's drain waits for the waiters' charged drain; GPU");
}

/// A swap's waiter the controller's in-hand cap leaves out of the hand-off
/// stays charged: every ask waits, drain after drain, until it rides and
/// tries, so no sizing hold keeps it out. Then it places and the asker
/// asks.
#[test]
fn a_charged_waiter_left_out_of_the_hand_off_defers_every_ask_until_it_tries() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth charged waiter left out")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture_of(&device, &raw, &queue, 6);
    let mandatory: Vec<u32> = (0..6).collect();
    let (waiters, asked) = swap_with_a_deferred_asker(&mut f, &device, &queue, &mandatory);
    let (left_out, carried) = waiters.split_last().expect("a waiter");

    // Two drains without it: the others place, and 5 never asks.
    let mut ready = vec![5];
    ready.extend(carried);
    for others in [carried, &[][..]] {
        let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &ready);
        assert_eq!(outcome.placed, others);
        assert_eq!(ids(&outcome.waiting), [5]);
        assert!(outcome.waiting_blocked.contains(&5), "5 deferred again");
        assert!(!outcome.pool_held, "no hold");
        assert_eq!(f.state.growth.counters.asked, asked);
        ready = vec![5];
    }

    // It rides: it tries first and places, then 5 asks.
    let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &[5, *left_out]);
    assert_eq!(outcome.placed, [*left_out]);
    assert!(outcome.pool_held, "5 asked after it");
    assert_eq!(f.state.growth.counters.asked, asked + 1);
    eprintln!("[ShGrowth] a charged waiter left out of the hand-off defers every ask; GPU");
}

/// A swap's charged waiter short of room, tried while another waiter has
/// yet to try (the controller's budget left it out), asks a growth the
/// drain defers: it returns blocked with its charge spent (`charge_spent`),
/// and no growth is asked. The others try and place; then it asks.
#[test]
fn a_charged_waiters_deferred_ask_spends_its_charge() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth charged deferred asker")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture_of(&device, &raw, &queue, 6);
    let mandatory: Vec<u32> = (0..6).collect();
    let (waiters, asked) = swap_with_a_deferred_asker(&mut f, &device, &queue, &mandatory);
    let (&asker, rest) = waiters.split_first().expect("a waiter");
    f.state.growth.short.clear();
    f.state.growth.short.insert(asker);

    // Only the asker rides: the others are still to try.
    let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &[asker]);
    assert!(outcome.placed.is_empty());
    assert_eq!(outcome.waiting_blocked, [asker], "deferred, blocked");
    assert_eq!(outcome.charge_spent, [asker], "its charge is spent");
    assert!(!outcome.pool_held, "no growth asked");
    assert_eq!(f.state.growth.counters.asked, asked);

    // The others try and place; the asker, charged no more, asks after.
    let mut ready = rest.to_vec();
    ready.push(asker);
    let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &ready);
    assert_eq!(outcome.placed, rest);
    assert!(outcome.charge_spent.is_empty());
    assert!(outcome.pool_held, "the asker asked");
    assert_eq!(f.state.growth.counters.asked, asked + 1);
    eprintln!("[ShGrowth] a charged waiter's deferred ask spends its charge; GPU");
}

/// Three charged waiters of one class, all short of room, handed together:
/// the first two ask while a later one has yet to try, so each is deferred
/// with its charge spent; the third, the last to try, asks. Once the size
/// returns, the first two join that growth, and no waiter is charged.
#[test]
fn three_short_charged_waiters_ask_once_and_join_the_growth() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth three charged askers")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    // The first growth sized to six of 32 clusters.
    let mut f = spread_fixture_of(&device, &raw, &queue, 32);
    let (waiters, asked) =
        swap_with_a_deferred_asker(&mut f, &device, &queue, &(0..6).collect::<Vec<_>>());
    assert_eq!(waiters.len(), 3);
    let mandatory: Vec<u32> = (0..32).collect();
    f.state.growth.short.clear();
    // Other clusters fill the pool while the waiters have yet to try: those
    // that run short wait, their asks deferred, so the next growth is real.
    let mut rest: Vec<u32> = (5..32).collect();
    for _ in 0..64 {
        let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &rest);
        assert!(!outcome.pool_held, "no ask while the waiters are charged");
        rest.retain(|id| !outcome.placed.contains(id));
        if outcome.placed.is_empty() && outcome.open_placement.is_none() {
            break;
        }
    }
    assert!(!rest.is_empty(), "the pool is full");
    assert_eq!(f.state.growth.counters.asked, asked);
    f.state.growth.short = waiters.iter().copied().collect();

    let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &waiters);
    assert!(outcome.placed.is_empty());
    assert_eq!(outcome.charge_spent, waiters[..2], "the first two spent");
    assert_eq!(outcome.waiting_blocked, waiters[..2]);
    assert!(outcome.pool_held, "the third asked");
    assert_eq!(f.state.growth.counters.asked, asked + 1);
    assert!(f.state.growth.charged_waiters().is_empty());

    // The size returns; then the first two join the growth, each at its
    // try (one an earlier joiner's undo holds back joins a drain later).
    for _ in 0..8 {
        if !admit(&mut f, &device, &queue, &mandatory, &[], &[]).pool_held {
            break;
        }
    }
    assert!(!f.state.growth.holds_pool(), "the size returned");
    for _ in 0..4 {
        if f.state.growth.waiters() == waiters {
            break;
        }
        let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &waiters);
        assert!(outcome.placed.is_empty());
        assert!(outcome.charge_spent.is_empty());
        assert!(
            outcome.waiting_blocked.contains(&waiters[2]),
            "the asker waits"
        );
        assert!(f.state.growth.charged_waiters().is_empty());
    }
    assert_eq!(f.state.growth.waiters(), waiters, "the first two joined");
    assert_eq!(f.state.growth.counters.asked, asked + 1, "one growth");
    eprintln!("[ShGrowth] three short charged waiters ask once and join; GPU");
}

/// A generation reset drops a swap's charged waiters and a deferred ask:
/// once its clear lands, the first cluster short of room asks at once.
#[test]
fn a_reset_drops_charged_waiters_and_a_deferred_ask() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth reset while charged")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture_of(&device, &raw, &queue, 6);
    let mandatory: Vec<u32> = (0..6).collect();
    let (waiters, _) = swap_with_a_deferred_asker(&mut f, &device, &queue, &mandatory);
    assert_eq!(f.state.growth.charged_waiters(), waiters);
    f.state.growth.set_ask_deferred();

    reset_generation(&mut f, &device, &queue, 6);
    assert!(f.state.growth.charged_waiters().is_empty());
    assert!(!f.state.growth.take_ask_deferred());
    for _ in 0..64 {
        if !admit(&mut f, &device, &queue, &mandatory, &[], &[]).clearing {
            break;
        }
    }
    assert!(!f.state.clearing(), "the clear landed");

    let asked = f.state.growth.counters.asked;
    f.state.growth.short = BTreeSet::from([5]);
    let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &[5]);
    assert!(outcome.waiting_blocked.is_empty(), "nothing deferred");
    assert!(outcome.charge_spent.is_empty());
    assert!(outcome.pool_held, "5 asked");
    assert_eq!(f.state.growth.counters.asked, asked + 1);
    eprintln!("[ShGrowth] a reset drops charged waiters and a deferred ask; GPU");
}

/// A swap's waiter that leaves the targets before it tries is charged no
/// more: it defers no ask, so the asker asks in the drain the remaining
/// waiters place.
#[test]
fn a_charged_waiter_gone_from_the_targets_defers_no_ask() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth charged waiter gone")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture_of(&device, &raw, &queue, 6);
    let mandatory: Vec<u32> = (0..6).collect();
    let (waiters, asked) = swap_with_a_deferred_asker(&mut f, &device, &queue, &mandatory);
    let (&gone, carried) = waiters.split_last().expect("a waiter");

    let mut ready = vec![5];
    ready.extend(carried);
    let mandatory: Vec<u32> = mandatory.into_iter().filter(|&id| id != gone).collect();
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                mandatory: mandatory.clone(),
                target_remove: vec![gone],
                ..ShDrainBatch::default()
            },
            &ready,
        )
        .unwrap();
    assert_eq!(outcome.placed, carried);
    assert!(outcome.pool_held, "5 asked: the gone waiter defers nothing");
    assert_eq!(f.state.growth.counters.asked, asked + 1);
    eprintln!("[ShGrowth] a charged waiter gone from the targets defers no ask; GPU");
}

/// A growth's waiter demoted to optional work leaves the growth's waiters:
/// it is no longer held for the swap, and the swap names it among none of
/// the waiters the controller charges.
#[test]
fn a_waiter_demoted_to_optional_leaves_the_growth() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth demoted waiter") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture(&device, &raw, &queue);
    f.state.growth.slice_bound = (1, 1, 4096);
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    let demoted = *waiters.last().expect("a cluster waits");
    for _ in 0..64 {
        if f.state.growth.waiters().contains(&demoted) {
            break;
        }
        admit(&mut f, &device, &queue, &ALL, &[], &waiters);
    }
    assert!(
        f.state.growth.waiters().contains(&demoted),
        "{demoted} joined the growth: {:?}",
        f.state.growth.waiters()
    );
    let mandatory: Vec<u32> = ALL.iter().copied().filter(|&id| id != demoted).collect();
    admit(&mut f, &device, &queue, &mandatory, &[], &waiters);
    assert!(
        !f.state.growth.is_waiter(demoted),
        "demoted, it waits for no swap"
    );
    let rest: Vec<u32> = waiters
        .iter()
        .copied()
        .filter(|&id| id != demoted)
        .collect();
    for _ in 0..256 {
        let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &rest);
        if !outcome.growth_waiters.is_empty() {
            assert!(
                !outcome.growth_waiters.contains(&demoted),
                "the swap charges no demoted waiter: {:?}",
                outcome.growth_waiters
            );
            return;
        }
    }
    panic!("the growth never swapped");
}

/// AC 51 (P36): a growth asked while the last one's retired generation
/// awaits its drop creates nothing until the drop has run, on the upload
/// thread ahead of it; no family holds more than two generations.
#[test]
fn a_growth_behind_a_retired_generation_creates_nothing_until_its_drop() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth two generations") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    // The level's set claims the pool, as a level load does: every
    // generation's rows read in its family from creation.
    let mut f = {
        let _claim = postretro_memory::scope(
            postretro_memory::Family::Sh,
            postretro_memory::Lifetime::LevelSet(1),
        );
        spread_fixture_of(&device, &raw, &queue, 8)
    };
    let uploads = attached_uploads(&mut f, &device, &raw);
    let ledger = f.state.growth.lane.ledger();
    // One generation's rows: each pooled resource's label, as many times
    // as a generation holds it (the direct families share labels).
    let one: std::collections::BTreeMap<String, usize> = sh_rows(&device)
        .into_iter()
        .filter(|(label, _)| label.starts_with("Streamed"))
        .map(|(label, (live, _, _))| (label, live))
        .collect();
    assert!(one.keys().any(|label| label.contains("Atlas Pool")));
    let mut most = 0usize;
    // At no point more than two generations' rows, live plus retiring.
    let mut generations = |device: &GpuDevice| {
        for (label, (live, retiring, _)) in sh_rows(device) {
            let Some(&per) = one.get(&label) else {
                continue;
            };
            assert!(
                live + retiring <= 2 * per,
                "{label}: {live} live + {retiring} retiring of {per}"
            );
            most = most.max((live + retiring).div_ceil(per.max(1)));
        }
        most
    };
    let first: Vec<u32> = (0..5).collect();
    let asked = ask(&mut f, &device, &queue, &first, &[2, 3, 4]);
    let mut waiters = Vec::new();
    for _ in 0..256 {
        let outcome = admit(&mut f, &device, &queue, &first, &[], &asked);
        generations(&device);
        if !outcome.growth_waiters.is_empty() {
            waiters = outcome.growth_waiters;
            break;
        }
    }
    let outcome = admit(&mut f, &device, &queue, &first, &[], &waiters);
    assert_eq!(outcome.placed, waiters);
    generations(&device);
    // The upload thread is busy: the retired generation's drop queues
    // behind a job the test holds.
    let (blocked, release) = std::sync::mpsc::channel::<()>();
    uploads.submitter().unwrap().submit_in_play(
        move |_: &crate::render::UploadContext| {
            let _ = release.recv();
            Ok(())
        },
        |_: Result<(), crate::render::UploadError>| {},
    );
    finish_retirement(&mut f, &device);
    assert!(
        f.state.gpu.as_ref().unwrap().retiring_dense.is_none(),
        "handed to the lane"
    );
    // Bounded from here: a fixed count would wait on the held lane.
    f.state.set_landing_policy(LandingPolicy::Bounded);
    let all: Vec<u32> = (0..8).collect();
    let second = ask(&mut f, &device, &queue, &all, &[5, 6, 7]);
    // The stream thread sizes the growth in its own time.
    for _ in 0..1_000_000 {
        admit(&mut f, &device, &queue, &all, &[], &second);
        generations(&device);
        if f.state.growth.is_creating() {
            break;
        }
    }
    for _ in 0..8 {
        admit(&mut f, &device, &queue, &all, &[], &second);
        generations(&device);
    }
    assert!(
        f.state.growth.is_creating(),
        "its generation waits on the drop"
    );
    assert_eq!(
        created(&ledger.lock().unwrap().events),
        1,
        "nothing created behind the drop"
    );
    blocked.send(()).unwrap();
    for _ in 0..1_000_000 {
        let outcome = admit(&mut f, &device, &queue, &all, &[], &second);
        generations(&device);
        if !outcome.growth_waiters.is_empty() {
            break;
        }
    }
    upload_fence(&uploads);
    assert_eq!(
        generations(&device),
        2,
        "the ledger saw two generations at once"
    );
    let events = ledger.lock().unwrap().events.clone();
    assert_eq!(created(&events), 2);
    let second_created = events
        .iter()
        .rposition(|event| matches!(event, GenerationEvent::Created { .. }))
        .unwrap();
    assert!(
        events[..second_created].contains(&GenerationEvent::Retired {
            on_upload_thread: true
        }),
        "the drop ran ahead of the next creation: {events:?}"
    );
    eprintln!("[ShGrowth] the next creation waited on the drop; ran on GPU");
}

/// AC 47 (P33, P55, P56): an eviction batch out when the growth starts, and
/// one requested mid-spread beside a slice, each reach the new generation:
/// after the swap it holds the old one's row pairs, and no row they
/// cleared keeps its pair.
#[test]
fn evictions_across_a_growth_reach_both_generations() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth evictions") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = spread_fixture(&device, &raw, &queue);
    f.state.growth.slice_bound = (1, 1, 4096);
    let before: Vec<(u32, Vec<u8>)> = [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
        .into_iter()
        .filter_map(|section| {
            let family = f.state.gpu.as_ref().unwrap().live_sparse_family(section)?;
            Some((
                section,
                buffer_range(
                    &device,
                    &queue,
                    &family.row_pairs,
                    0,
                    family.row_pairs.size(),
                ),
            ))
        })
        .collect();
    let waiters = ask(&mut f, &device, &queue, &ALL, &[2, 3, 4]);
    let mut mandatory: Vec<u32> = ALL.to_vec();
    // The size's drain: the hold ends, and cluster 1's eviction goes out
    // before the generation arrives.
    let mut evicted = Vec::new();
    for _ in 0..8 {
        let leaving = !f.state.growth.holds_pool() || evicted.is_empty();
        let outcome = f
            .drain_batch(
                &device,
                &queue,
                ShDrainBatch {
                    mandatory: mandatory.clone(),
                    target_remove: if evicted.is_empty() { vec![1] } else { vec![] },
                    evictions: if leaving && evicted.is_empty() {
                        vec![1]
                    } else {
                        vec![]
                    },
                    ..ShDrainBatch::default()
                },
                &waiters,
            )
            .unwrap();
        mandatory.retain(|&id| id != 1);
        evicted.extend(outcome.evicted);
        if !evicted.is_empty() {
            break;
        }
    }
    assert_eq!(evicted, [1]);
    assert!(!f.state.growth.is_spreading(), "out before the arrival");
    // Mid-spread: cluster 0 leaves beside a slice.
    for _ in 0..32 {
        if f.state.growth.is_spreading() {
            break;
        }
        admit(&mut f, &device, &queue, &mandatory, &[], &waiters);
    }
    assert!(f.state.growth.is_spreading());
    mandatory.retain(|&id| id != 0);
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                mandatory: mandatory.clone(),
                target_remove: vec![0],
                evictions: vec![0],
                ..ShDrainBatch::default()
            },
            &waiters,
        )
        .unwrap();
    assert_eq!(outcome.evicted, [0]);
    let mut swapped = false;
    for _ in 0..256 {
        let outcome = admit(&mut f, &device, &queue, &mandatory, &[], &waiters);
        if !outcome.growth_waiters.is_empty() {
            swapped = true;
            break;
        }
    }
    assert!(swapped);
    let pools = f.state.gpu.as_ref().unwrap();
    let pairs = pools.retired_sparse_pairs();
    assert!(!pairs.is_empty());
    for (section, old, new) in pairs {
        let size = old.row_pairs.size();
        let new_pairs = buffer_range(&device, &queue, &new.row_pairs, 0, size);
        assert_eq!(
            buffer_range(&device, &queue, &old.row_pairs, 0, size),
            new_pairs
        );
        let (_, earlier) = before.iter().find(|(id, _)| *id == section).unwrap();
        let cleared = earlier
            .chunks(8)
            .zip(new_pairs.chunks(8))
            .filter(|(was, now)| *was != [0; 8] && *now == [0; 8])
            .count();
        assert!(
            cleared > 0,
            "id-{section}: the evictions' clears reached the new generation"
        );
    }
    eprintln!("[ShGrowth] evictions across arrival reached both generations; ran on GPU");
}

/// AC 41 (P38): on the same pool and demand, the stream thread's size,
/// placed on scratch copies of the shared mirrors, equals today's, placed
/// in the state, and leaves the mirrors as they were.
#[test]
fn the_stream_threads_size_equals_todays() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth sizing equivalence") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    for clusters in [5u32, 20] {
        let mut f = spread_fixture_of(&device, &raw, &queue, clusters);
        let all: Vec<u32> = (0..clusters).collect();
        let demand = f.state.mandatory_demand(&[2, 3]).unwrap();
        let (slots, rows) = (f.state.dense_slots.clone(), f.state.sparse_pools.clone());
        let job = f.state.sizing_job(demand.clone(), all.clone());
        let sized = std::thread::spawn(move || job.size().unwrap())
            .join()
            .unwrap();
        assert_eq!(f.state.dense_slots, slots);
        assert_eq!(f.state.sparse_pools, rows);
        let today = f.state.size_growth_here(&demand, &all).unwrap();
        assert_eq!((sized.needed, sized.wanted), (today.needed, today.wanted));
    }
}

/// `--sh-first-generation`: a seeded first dense generation starts at the
/// seed, never past the level's own sizing.
#[test]
fn a_seeded_first_generation_starts_small() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH first generation seed") else {
        return;
    };
    let slots = |seed: Option<u32>| {
        let map = SyntheticMap::new([20, 4, 4], [1, 1, 1])
            .direct_base_only()
            .with_empty_rows(27, &[0, 1, 2, 3, 4]);
        let mut f = UploadOrderSh::with_map(&device, &raw, 128, map);
        f.state.pool_bound.dense_slots = 256;
        f.state.pool_bound.sparse = BTreeMap::from([(27, (0, 0))]);
        f.state.first_generation_dense_slots = seed;
        f.state
            .initialize_gpu_with_limits(
                &device,
                &raw,
                &f.map.base(),
                &f.map.sources(),
                false,
                &mut f.sh,
                &f.pipelines,
                &f.weights,
                &device.limits(),
            )
            .unwrap();
        f.state.gpu.as_ref().unwrap().shape.slots
    };
    let own = slots(None);
    let seeded = slots(Some(1));
    assert!(seeded < own, "{seeded} < {own}");
    assert_eq!(
        slots(Some(u32::MAX)),
        own,
        "never past the level's own sizing"
    );
}

/// The SH family's ledger rows by label: `(live, retiring, pending free)`.
fn sh_rows(device: &GpuDevice) -> std::collections::BTreeMap<String, (usize, usize, usize)> {
    let mut rows = std::collections::BTreeMap::<String, (usize, usize, usize)>::new();
    for row in device.ledger().snapshot().rows {
        if row.row.family != postretro_memory::Family::Sh {
            continue;
        }
        let label = row.row.label.as_deref().unwrap_or("?").to_owned();
        let entry = rows.entry(label).or_default();
        match (row.state, row.row.lifetime) {
            (postretro_memory::RowState::PendingFree, _) => entry.2 += 1,
            (_, postretro_memory::Lifetime::Retiring) => entry.1 += 1,
            _ => entry.0 += 1,
        }
    }
    rows
}
