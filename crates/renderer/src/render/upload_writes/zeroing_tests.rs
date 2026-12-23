// Zeroing through the upload thread's writer: in order with the writes around it, a bounded share a submit, no staging block taken, and unsubmitted until its submit.
// See: context/lib/testing_guide.md §3 (GPU tests)

use super::*;

impl ChunkedWrites {
    /// Each submit's zeroed bytes so far, emptied.
    fn take_zero_submits(&self) -> Vec<u64> {
        std::mem::take(&mut self.batch.borrow_mut().zeroing.submits)
    }
}

// The queue's own writes run ahead of an encoder's commands in the submit
// that carries both, so a clear and a later write may not share one.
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
    let readback = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("zeroed then written readback"),
        size: 16,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&buffer, 0, &readback, 0, 16);
    assert_eq!(
        read_buffer(&ctx, encoder, &readback),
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
    assert_eq!(writes.take_zero_submits(), [16 * MIB, 16 * MIB, 8 * MIB]);
    // A buffer past the share is a submit of its own.
    let large = buffer(24);
    writes.zero_new_buffer(&large, 0..large.size());
    let small = buffer(1);
    writes.zero_new_buffer(&small, 0..small.size());
    writes.flush();
    assert_eq!(writes.take_zero_submits(), [24 * MIB, MIB]);
    assert_eq!(writes.staging_created(), 0, "zeroing took no staging block");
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
