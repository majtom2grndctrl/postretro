// Zeroing through the upload thread's writer: in order with the writes around it, a bounded share a submit, no staging block taken, and unsubmitted until its submit.
// See: context/lib/testing_guide.md §3 (GPU tests)

use super::*;

impl ChunkedWrites {
    /// Each zeroing submit's zeroed bytes and copies so far, emptied.
    fn take_zero_submits(&self) -> Vec<(u64, u32)> {
        std::mem::take(&mut self.batch.borrow_mut().zeroing.submits)
    }
}

// A write through the queue would run ahead of the clear in the submit that
// carries both, and the clear would erase it.
#[test]
fn a_buffer_zeroed_then_written_keeps_the_write() {
    let test = "a_buffer_zeroed_then_written_keeps_the_write";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("zeroed then written"),
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    // Prefilled, so the zeroing itself shows.
    ctx.queue.write_buffer(&buffer, 0, &[0xFF; 16]);
    ctx.queue.submit([]);
    writes.zero_new_buffer(&buffer, 0..8);
    writes.zero_new_buffer(&buffer, 8..16);
    writes.write_buffer(&buffer, 4, &[7; 8]);
    writes.flush();
    assert_eq!(writes.take_batches().len(), 1, "one submit carried both");
    assert_eq!(
        contents(&ctx, &buffer),
        [0, 0, 0, 0, 7, 7, 7, 7, 7, 7, 7, 7, 0, 0, 0, 0]
    );
}

#[test]
fn new_layers_read_zero_beside_what_a_later_write_put_there() {
    let test = "new_layers_read_zero_beside_what_a_later_write_put_there";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let mut case = Case::whole("", descriptor(RGBA8, extent(8, 8, 3)), 0, 0);
    let texture = ctx.device.create_texture(&case.descriptor);
    writes.zero_new_layers(&texture, 0..3);
    case.origin = wgpu::Origin3d { x: 0, y: 0, z: 1 };
    case.size = extent(8, 1, 1);
    case.write(&writes, &texture, &[9; 32]);
    writes.flush();
    let mut expected = vec![0; 8 * 8 * 4 * 3];
    expected[256..288].fill(9);
    assert_eq!(texels(&ctx, &texture, 0), expected);
    assert_eq!(writes.take_zeroed().len(), 3);
}

// wgpu runs a new layer's clear inside the submit, which holds off the
// frame's own: each carries a bounded share, or one layer larger than it.
#[test]
fn zeroing_spreads_over_submits_of_a_bounded_share() {
    let test = "zeroing_spreads_over_submits_of_a_bounded_share";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let buffer = |mib: u64| {
        ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zeroing share"),
            size: mib * MIB,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    // 8 MiB a layer: two a submit.
    let pool = ctx
        .device
        .create_texture(&descriptor(RGBA8, extent(2048, KIB, 5)));
    writes.zero_new_layers(&pool, 0..5);
    writes.flush();
    assert_eq!(
        writes.take_zero_submits(),
        [(16 * MIB, 2), (16 * MIB, 2), (8 * MIB, 1)]
    );
    assert_eq!(writes.staging_created(), 0, "zeroing took no staging block");
    // A buffer past the share shares its submit with nothing, neither a
    // write staged before it nor zeroing on either side.
    let large = buffer(24);
    let small = buffer(1);
    writes.write_buffer(&small, 0, &[1; 4]);
    writes.zero_new_buffer(&large, 0..large.size());
    assert_eq!(writes.take_batches(), [4]);
    assert_eq!(writes.take_zero_submits(), [(24 * MIB, 1)]);
    assert_eq!(unsubmitted_bytes_on_this_thread(), 0, "sent at once");
    writes.zero_new_buffer(&small, 0..small.size());
    writes.flush();
    assert_eq!(writes.take_zero_submits(), [(MIB, 1)]);
}

// Regression: a level's pools were zeroed as fast as this thread could submit,
// and the whole of it ran ahead of one frame's draw.
#[test]
fn zeroing_waits_for_the_gpu_and_a_gpu_that_never_answers_fails_one_job() {
    let test = "zeroing_waits_for_the_gpu_and_a_gpu_that_never_answers_fails_one_job";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    // 16 MiB a layer: a submit each.
    let pool = ctx
        .device
        .create_texture(&descriptor(RGBA8, extent(2048, 2048, 8)));
    writes.zero_new_layers(&pool, 0..8);
    writes.flush();
    assert_eq!(writes.take_zero_submits(), [(16 * MIB, 1); 8]);
    assert_eq!(writes.batch.borrow().zeroing.most_in_flight, 2);
    assert_eq!(writes.take_failure(), None);

    let limit = std::time::Duration::from_millis(20);
    writes.batch.borrow_mut().zeroing.strand(limit);
    let zero_a_layer = |layer: u32| {
        writes.zero_new_layers(&pool, layer..layer + 1);
        writes.flush();
        writes.take_failure()
    };
    let failure = zero_a_layer(0).expect("nothing came back");
    assert!(failure.contains("no zeroing submit came back"), "{failure}");
    assert_eq!(zero_a_layer(1), None, "the next job waits for none of it");
    assert_eq!(writes.take_zero_submits().len(), 2, "sent all the same");
}

// Regression: a source that failed to allocate stayed, so every retry of the
// job copied from a buffer wgpu refuses.
#[test]
fn a_zero_source_that_failed_goes_with_its_job() {
    let test = "a_zero_source_that_failed_goes_with_its_job";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let zero = |context: &UploadContext| {
        let texture = context
            .device
            .new_texture(&descriptor(RGBA8, extent(4, 4, 1)));
        context.writes.zero_new_layers(&texture, 0..1);
        Ok(())
    };
    let failed = wait_for(thread.submit(move |context: &UploadContext| {
        // Refused, as an allocation out of memory is.
        let refused = context.device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("refused zero source"),
            size: 256,
            usage: wgpu::BufferUsages::empty(),
            mapped_at_creation: false,
        });
        context.writes.batch.borrow_mut().zeroing.source = Some(refused);
        zero(context)
    }));
    assert!(matches!(failed, Err(UploadError::Wgpu(_))), "{failed:?}");
    wait_for(thread.submit(zero)).expect("the retry makes its own source");
}

// Regression: a lost device's poll panicked in a job's last flush and ended
// the thread, so whoever waited for a queued job waited for ever.
#[test]
fn a_poll_that_panics_in_a_jobs_last_flush_fails_that_job_alone() {
    let test = "a_poll_that_panics_in_a_jobs_last_flush_fails_that_job_alone";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let zero = |context: &UploadContext| {
        let texture = context
            .device
            .new_texture(&descriptor(RGBA8, extent(4, 4, 1)));
        context.writes.zero_new_layers(&texture, 0..1);
        Ok(())
    };
    let failed = wait_for(thread.submit(move |context: &UploadContext| {
        // No room for its zeroing, so its last flush waits, and polls.
        let limit = std::time::Duration::from_millis(20);
        context.writes.batch.borrow_mut().zeroing.strand(limit);
        GpuDevice::panic_next_poll();
        zero(context)
    }));
    match failed {
        Err(UploadError::Panicked(message)) => {
            assert!(message.contains("injected poll panic"), "{message}")
        }
        other => panic!("the flush's panic is the job's failure, got {other:?}"),
    }
    let next = thread.submit(move |context: &UploadContext| {
        assert_eq!(unsubmitted_bytes_on_this_thread(), 0);
        zero(context)
    });
    wait_for(next).expect("the thread serves on, with none of the failed batch");
}

// Regression: zeroing counted as no unsubmitted work, so a job delivered
// ahead of its clears passed the P13 checks.
#[test]
fn zeroing_reads_as_unsubmitted_until_its_submit() {
    let test = "zeroing_reads_as_unsubmitted_until_its_submit";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("unsubmitted clear"),
        size: 64,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let texture = ctx
        .device
        .create_texture(&descriptor(RGBA8, extent(4, 4, 1)));
    let zeroings: [&dyn Fn(); 2] = [&|| writes.zero_new_buffer(&buffer, 0..64), &|| {
        writes.zero_new_layers(&texture, 0..1)
    }];
    for zero in zeroings {
        zero();
        assert_eq!(unsubmitted_bytes_on_this_thread(), 64);
        #[cfg(feature = "test-seams")]
        assert_eq!(writes.ledger.read().unsubmitted_bytes(), 64);
        writes.flush();
        assert_eq!(unsubmitted_bytes_on_this_thread(), 0);
        #[cfg(feature = "test-seams")]
        assert_eq!(writes.ledger.read().unsubmitted_bytes(), 0);
    }
}

/// Zero every mip layer of a prefilled `desc`. wgpu tracks those as written
/// and clears none, so only the zero blocks read back zero.
fn assert_a_zero_block_lands(ctx: &GpuCtx, desc: &wgpu::TextureDescriptor<'static>) {
    let writes = writer(&ctx.device, &ctx.queue);
    let data = pattern(texture_bytes(desc).bytes as usize);
    let order = wgpu::util::TextureDataOrder::LayerMajor;
    let texture = ctx
        .device
        .new_texture_with_data(&writes, desc, order, &data);
    writes.flush();
    let before: Vec<_> = (0..desc.mip_level_count)
        .map(|mip| texels(ctx, &texture, mip))
        .collect();
    let layers = match desc.dimension {
        wgpu::TextureDimension::D3 => 1,
        _ => desc.size.depth_or_array_layers,
    };
    writes.zero_new_layers(&texture, 0..layers);
    writes.flush();
    let format = desc.format;
    assert_eq!(writes.take_failure(), None, "{format:?}");
    let block_bytes = format.block_copy_size(None).unwrap() as usize;
    for (mip, mut expected) in before.into_iter().enumerate() {
        let layer_bytes = expected.len() / layers as usize;
        for layer in expected.chunks_exact_mut(layer_bytes) {
            layer[..block_bytes].fill(0);
        }
        assert_eq!(
            texels(ctx, &texture, mip as u32),
            expected,
            "{format:?} mip {mip}"
        );
    }
}

// Every format a zeroed pool takes: the copy's row pitch and extent follow
// the format's block, down to a compressed chain's mips under one block.
#[test]
fn a_zero_block_lands_in_each_mip_layer_of_every_pool_format() {
    let test = "a_zero_block_lands_in_each_mip_layer_of_every_pool_format";
    let Some(ctx) = bc_gpu_or_skip(test) else {
        return;
    };
    for format in [
        wgpu::TextureFormat::Bc5RgUnorm,
        wgpu::TextureFormat::Bc6hRgbUfloat,
        wgpu::TextureFormat::R16Float,
        wgpu::TextureFormat::Rg8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba16Float,
    ] {
        assert_a_zero_block_lands(
            &ctx,
            &wgpu::TextureDescriptor {
                mip_level_count: 3,
                ..descriptor(format, extent(8, 8, 2))
            },
        );
    }
    for format in [
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureFormat::Rgba16Uint,
    ] {
        assert_a_zero_block_lands(
            &ctx,
            &wgpu::TextureDescriptor {
                dimension: wgpu::TextureDimension::D3,
                ..descriptor(format, extent(4, 4, 4))
            },
        );
    }
}
