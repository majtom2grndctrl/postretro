// Memory ledger on a real device: coverage, liveness by work-done epochs, query sets, threads.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting); testing_guide.md §3 (GPU tests)

use super::*;
use crate::render::gpu_create::GpuCreate;
use crate::render::gpu_create::{GpuCreationCounts, gpu_creation_counts};
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
use crate::render::upload_thread::tests::wait_for;
use crate::render::upload_thread::{UploadContext, UploadThread};
use crate::render::{GpuBuffer, UploadQueue};
use postretro_memory::{Family, Lifetime, ResourceKind, RowState, SnapshotRow};
use postretro_sim::alloc_probe::AllocSnapshot;

fn buffer(ctx: &GpuCtx, label: &str, size: u64, usage: wgpu::BufferUsages) -> GpuBuffer {
    ctx.device.new_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}

fn row(ledger: &Ledger, label: &str) -> Option<SnapshotRow> {
    ledger
        .snapshot()
        .rows
        .into_iter()
        .find(|row| row.row.label.as_deref() == Some(label))
}

fn wait(ctx: &GpuCtx) {
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

// Pin M9: a dropped resource leaves only once the work submitted before its
// drop completes, and live bytes return to their earlier value.
#[test]
fn ledger_holds_dropped_resource_until_work_done() {
    const BYTES: u64 = 1 << 20;
    let Some(ctx) = gpu_or_skip("ledger_holds_dropped_resource_until_work_done") else {
        return;
    };
    let ledger = Arc::clone(ctx.device.ledger());
    let before = ledger.snapshot().bytes();
    let source = buffer(
        &ctx,
        "M9 source",
        BYTES,
        wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );
    let target = buffer(&ctx, "M9 target", BYTES, wgpu::BufferUsages::COPY_DST);
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&source, 0, &target, 0, BYTES);
    ctx.queue.submit([encoder.finish()]);
    drop(source);

    let dropped = row(&ledger, "M9 source").expect("a dropped resource stays in the ledger");
    assert_eq!(dropped.state, RowState::PendingFree);
    assert_eq!(dropped.row.bytes, BYTES);
    assert_eq!(ledger.snapshot().bytes(), before + 2 * BYTES);

    // The work finishing is not enough: no completion covers the drop's
    // epoch until the owner closes it after a submit.
    wait(&ctx);
    assert_eq!(
        row(&ledger, "M9 source").map(|row| row.state),
        Some(RowState::PendingFree)
    );

    close_memory_epoch(&ledger, &ctx.queue);
    wait(&ctx);
    assert_eq!(
        row(&ledger, "M9 source"),
        None,
        "completed work frees the row"
    );
    assert_eq!(ledger.snapshot().bytes(), before + BYTES);

    drop(target);
    close_memory_epoch(&ledger, &ctx.queue);
    wait(&ctx);
    assert_eq!(ledger.snapshot().bytes(), before, "live bytes return");
    assert_eq!(ledger.pending_free_count(), 0);
}

// Pin M9 for the upload path: a job drops a resource its recorded commands
// use before submitting them. A main-thread epoch closed and completed in
// between must not free the row; only the epoch after the job's submit does.
#[test]
fn upload_drop_before_submit_held_until_work_done() {
    const BYTES: u64 = 1 << 20;
    let Some(ctx) = gpu_or_skip("upload_drop_before_submit_held_until_work_done") else {
        return;
    };
    let ledger = Arc::clone(ctx.device.ledger());
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let (dropped_tx, dropped_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();
    let queue = ctx.queue.clone();
    let job = thread.submit(move |context: &UploadContext| {
        let source = context.device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("upload drop source"),
            size: BYTES,
            usage: wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let target = context.device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("upload drop target"),
            size: BYTES,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = context.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&source, 0, &target, 0, BYTES);
        let commands = encoder.finish();
        drop(source);
        dropped_tx.send(()).unwrap();
        resume_rx.recv().unwrap();
        queue.submit([commands]);
        Ok(target)
    });

    dropped_rx.recv().unwrap();
    assert_eq!(
        row(&ledger, "upload drop source").map(|row| row.state),
        Some(RowState::PendingFree)
    );
    // The main thread closes an epoch with a release of its own, and the
    // work-done callback for it runs while the upload commands are unsent.
    drop(buffer(
        &ctx,
        "main thread drop",
        64,
        wgpu::BufferUsages::COPY_DST,
    ));
    close_memory_epoch(&ledger, &ctx.queue);
    wait(&ctx);
    assert_eq!(row(&ledger, "main thread drop"), None, "the completion ran");
    assert_eq!(
        row(&ledger, "upload drop source").map(|row| row.state),
        Some(RowState::PendingFree),
        "a completion before the upload submit leaves the dropped row"
    );

    resume_tx.send(()).unwrap();
    let target = wait_for(job).expect("the upload job reports");
    wait(&ctx);
    assert_eq!(
        row(&ledger, "upload drop source").map(|row| row.state),
        Some(RowState::PendingFree),
        "finished work alone frees nothing until an epoch closes over it"
    );
    close_memory_epoch(&ledger, &ctx.queue);
    wait(&ctx);
    assert_eq!(
        row(&ledger, "upload drop source"),
        None,
        "the epoch closed after the upload submit frees the row"
    );
    drop(target);
}

#[test]
fn ledger_unclaimed_rows_hold_unscoped_buffer_and_texture() {
    let Some(ctx) = gpu_or_skip("ledger_unclaimed_rows_hold_unscoped_buffer_and_texture") else {
        return;
    };
    let _buffer = buffer(&ctx, "loose buffer", 1000, wgpu::BufferUsages::UNIFORM);
    let _texture = ctx.device.new_texture(&wgpu::TextureDescriptor {
        label: Some("loose texture"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 3,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let texture_bytes = (64 * 64 + 32 * 32 + 16 * 16) * 4;

    // A fresh device: these two are its only rows.
    let snapshot = ctx.device.ledger().snapshot();
    assert_eq!(snapshot.rows.len(), 2, "{snapshot:?}");
    let [buffer_row, texture_row] = [&snapshot.rows[0].row, &snapshot.rows[1].row];
    assert_eq!(buffer_row.family, Family::Unclaimed);
    assert_eq!(buffer_row.kind, ResourceKind::Buffer);
    assert_eq!(buffer_row.bytes, 1000);
    assert_eq!(texture_row.family, Family::Unclaimed);
    assert_eq!(texture_row.kind, ResourceKind::Texture);
    assert_eq!(texture_row.bytes, texture_bytes);
    assert!(!texture_row.bytes_assumed);
    assert!(
        snapshot
            .family_bytes()
            .contains(&(Family::Unclaimed, 1000 + texture_bytes))
    );
}

#[test]
fn ledger_rows_hold_query_sets() {
    let Some(ctx) = gpu_or_skip("ledger_rows_hold_query_sets") else {
        return;
    };
    let counts_before = gpu_creation_counts();
    // Query sets keep their own family whatever scope is open.
    let _fog = postretro_memory::scope(Family::Fog, Lifetime::Device);
    let query_set = ctx.device.new_query_set(&wgpu::QuerySetDescriptor {
        label: Some("ledger occlusion queries"),
        ty: wgpu::QueryType::Occlusion,
        count: 4,
    });
    let found = row(ctx.device.ledger(), "ledger occlusion queries").expect("query set row");
    assert_eq!(found.row.family, Family::QuerySets);
    assert_eq!(found.row.lifetime, Lifetime::Device);
    assert_eq!(found.row.kind, ResourceKind::QuerySet);
    assert_eq!(found.row.bytes, 4 * 8);
    assert_eq!(found.state, RowState::Live);
    assert_eq!(
        gpu_creation_counts(),
        counts_before,
        "query sets are ledger rows only, not creation counts"
    );
    drop(query_set);
}

#[test]
fn ledger_merges_upload_and_main_thread_creations() {
    let Some(ctx) = gpu_or_skip("ledger_merges_upload_and_main_thread_creations") else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let main_before = gpu_creation_counts();
    let main = buffer(
        &ctx,
        "main thread buffer",
        256,
        wgpu::BufferUsages::COPY_DST,
    );
    let job = thread.submit(|context: &UploadContext| {
        let before = gpu_creation_counts();
        let buffer = context.device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("upload thread buffer"),
            size: 512,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok((buffer, gpu_creation_counts().since(before)))
    });
    let (upload, upload_counts) = wait_for(job).expect("the upload job reports");

    let one_buffer = GpuCreationCounts {
        buffers: 1,
        ..Default::default()
    };
    assert_eq!(
        upload_counts, one_buffer,
        "the upload thread counts its own"
    );
    assert_eq!(
        gpu_creation_counts().since(main_before),
        one_buffer,
        "the main thread counts only its own"
    );

    let ledger = Arc::clone(ctx.device.ledger());
    let main_row = row(&ledger, "main thread buffer").expect("main-thread row");
    let upload_row = row(&ledger, "upload thread buffer").expect("upload-thread row");
    assert_eq!((main_row.row.bytes, main_row.state), (256, RowState::Live));
    assert_eq!(
        (upload_row.row.bytes, upload_row.state),
        (512, RowState::Live)
    );
    drop((main, upload));
}

#[test]
fn ledger_rows_stay_with_their_device() {
    let Some(first) = gpu_or_skip("ledger_rows_stay_with_their_device") else {
        return;
    };
    let Some(second) = gpu_or_skip("ledger_rows_stay_with_their_device") else {
        return;
    };
    let _a = buffer(
        &first,
        "first device buffer",
        64,
        wgpu::BufferUsages::COPY_DST,
    );
    let _b = buffer(
        &second,
        "second device buffer",
        128,
        wgpu::BufferUsages::COPY_DST,
    );
    let first_ledger = first.device.ledger();
    assert!(Arc::ptr_eq(first_ledger, first.device.clone().ledger()));
    assert!(!Arc::ptr_eq(first_ledger, second.device.ledger()));
    assert!(row(first_ledger, "first device buffer").is_some());
    assert!(row(first_ledger, "second device buffer").is_none());
    assert_eq!(second.device.ledger().snapshot().bytes(), 128);
}

#[test]
fn completed_frame_with_nothing_released_allocates_nothing_for_the_ledger() {
    let Some(ctx) =
        gpu_or_skip("completed_frame_with_nothing_released_allocates_nothing_for_the_ledger")
    else {
        return;
    };
    let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    let held = buffer(&ctx, "held across frames", 64, wgpu::BufferUsages::COPY_DST);
    queue.complete_frame();

    let probe = AllocSnapshot::arm();
    for _ in 0..8 {
        queue.complete_frame();
    }
    assert_eq!(
        probe.allocs_since(),
        0,
        "an epoch with no release registers no work-done callback"
    );

    // Positive control: a release makes the next close register one.
    drop(held);
    let probe = AllocSnapshot::arm();
    queue.complete_frame();
    assert!(probe.allocs_since() > 0, "the boxed callback is counted");
    wait(&ctx);
    assert_eq!(queue.memory_ledger().pending_free_count(), 0);
}
