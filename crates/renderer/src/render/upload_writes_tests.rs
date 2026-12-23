// The upload thread's writer: staged texture and buffer contents match the queue's own, the staging set stays bounded, waits end, the set is freed on the thread that used it, and writes land in call order.
// See: context/lib/testing_guide.md §3 (GPU tests)

use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::staging_blocks::{BlockFault, STAGING_BLOCKS};
use super::*;
use crate::render::gpu_create::GpuCreate;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip, gpu_or_skip};
use crate::render::texture_bytes::texture_bytes;
use crate::render::upload_thread::tests::wait_for;
use crate::render::{GpuBuffer, UploadContext, UploadError, UploadThread};

const KIB: u32 = 1024;
const MIB: u64 = 1024 * 1024;
const RGBA8: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub(in crate::render) fn writer(device: &GpuDevice, queue: &wgpu::Queue) -> ChunkedWrites {
    ChunkedWrites::new(
        device.clone(),
        queue.clone(),
        #[cfg(feature = "test-seams")]
        Default::default(),
    )
}

fn extent(width: u32, height: u32, depth_or_array_layers: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers,
    }
}

fn descriptor(
    format: wgpu::TextureFormat,
    size: wgpu::Extent3d,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("upload writes proof"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    }
}

/// Bytes that differ between neighbouring rows, layers and blocks.
fn pattern(len: usize) -> Vec<u8> {
    (0..len as u32)
        .map(|index| (index.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

fn read_buffer(ctx: &GpuCtx, encoder: wgpu::CommandEncoder, buffer: &wgpu::Buffer) -> Vec<u8> {
    ctx.queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.expect("readback maps"));
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the readback completes");
    slice.get_mapped_range().expect("mapped above").to_vec()
}

/// A buffer writes land in and [`contents`] reads.
fn copy_target(device: &GpuDevice, size: u64) -> GpuBuffer {
    device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("upload writes target"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// All of `buffer`, which allows `COPY_SRC`.
fn contents(ctx: &GpuCtx, buffer: &wgpu::Buffer) -> Vec<u8> {
    let readback = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("upload writes buffer readback"),
        size: buffer.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &readback, 0, buffer.size());
    read_buffer(ctx, encoder, &readback)
}

/// Every texel of `mip`, all layers or slices, rows tight.
fn texels(ctx: &GpuCtx, texture: &wgpu::Texture, mip: u32) -> Vec<u8> {
    let format = texture.format();
    let mut size = texture.size().mip_level_size(mip, texture.dimension());
    if texture.dimension() != wgpu::TextureDimension::D3 {
        size.depth_or_array_layers = texture.depth_or_array_layers();
    }
    let size = size.physical_size(format);
    let (block_width, block_height) = format.block_dimensions();
    let row = size.width / block_width * format.block_copy_size(None).unwrap();
    let rows = size.height / block_height;
    let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("upload writes readback"),
        size: u64::from(pitch) * u64::from(rows) * u64::from(size.depth_or_array_layers),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: mip,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(rows),
            },
        },
        size,
    );
    read_buffer(ctx, encoder, &buffer)
        .chunks_exact(pitch as usize)
        .flat_map(|padded| padded[..row as usize].iter().copied())
        .collect()
}

/// One texture write of a case, `source` bytes of pattern.
struct Case {
    name: &'static str,
    descriptor: wgpu::TextureDescriptor<'static>,
    origin: wgpu::Origin3d,
    size: wgpu::Extent3d,
    layout: wgpu::TexelCopyBufferLayout,
    source: usize,
    /// The staged batch's bytes: how the write padded.
    staged: u64,
    /// Blocks the write needs: how it split.
    blocks: usize,
}

impl Case {
    /// A write of the whole texture, rows tight.
    fn whole(
        name: &'static str,
        descriptor: wgpu::TextureDescriptor<'static>,
        staged: u64,
        blocks: usize,
    ) -> Self {
        let size = descriptor.size;
        let (block_width, block_height) = descriptor.format.block_dimensions();
        let row =
            size.width.div_ceil(block_width) * descriptor.format.block_copy_size(None).unwrap();
        let rows = size.height.div_ceil(block_height);
        Self {
            name,
            descriptor,
            origin: wgpu::Origin3d::ZERO,
            size,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(rows),
            },
            source: row as usize * rows as usize * size.depth_or_array_layers as usize,
            staged,
            blocks,
        }
    }

    fn write(&self, writes: &dyn QueueWrites, texture: &wgpu::Texture, data: &[u8]) {
        writes.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: self.origin,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            self.layout,
            self.size,
        );
    }

    /// Write it through the queue and through the staging blocks, and read
    /// both textures back.
    fn assert_matches_the_queue(&self, ctx: &GpuCtx) {
        let data = pattern(self.source);
        let direct = ctx.device.create_texture(&self.descriptor);
        self.write(&ctx.queue, &direct, &data);
        let staged = ctx.device.create_texture(&self.descriptor);
        let writes = writer(&ctx.device, &ctx.queue);
        self.write(&writes, &staged, &data);
        writes.flush();
        let name = self.name;
        assert_eq!(writes.take_failure(), None, "{name}");
        assert_eq!(writes.take_batches(), [self.staged], "{name}: staged bytes");
        assert_eq!(writes.staging_created(), self.blocks, "{name}: blocks");
        let expected = texels(ctx, &direct, 0);
        assert!(expected.iter().any(|&byte| byte != 0), "{name}: no data");
        assert!(texels(ctx, &staged, 0) == expected, "{name}: texels differ");
    }
}

impl ChunkedWrites {
    fn staging_created(&self) -> usize {
        self.batch.borrow().blocks.created
    }

    fn most_blocks_held(&self) -> usize {
        self.batch.borrow().blocks.most_held
    }

    fn fault_next_submit(&self, fault: BlockFault) {
        self.batch.borrow_mut().blocks.fault = Some(fault);
    }
}

#[test]
fn staged_texture_writes_match_the_queues_own() {
    let Some(ctx) = gpu_or_skip("staged_texture_writes_match_the_queues_own") else {
        return;
    };
    let volume = |size| wgpu::TextureDescriptor {
        dimension: wgpu::TextureDimension::D3,
        ..descriptor(RGBA8, size)
    };
    let block = STAGING_BLOCK_BYTES;
    let mut strided = Case::whole(
        "a padded source, its rows and images apart",
        descriptor(RGBA8, extent(5, 7, 3)),
        256 * 7 * 3,
        1,
    );
    strided.layout = wgpu::TexelCopyBufferLayout {
        offset: 12,
        bytes_per_row: Some(32),
        rows_per_image: Some(9),
    };
    strided.source = 12 + 32 * 9 * 3;
    let mut partial = Case::whole(
        "a partial region",
        descriptor(RGBA8, extent(32, 32, 4)),
        256 * 9 * 2,
        1,
    );
    partial.origin = wgpu::Origin3d { x: 3, y: 11, z: 1 };
    partial.size = extent(17, 9, 2);
    partial.layout.bytes_per_row = Some(17 * 4);
    partial.layout.rows_per_image = Some(9);
    let cases = [
        Case::whole("tight rows", descriptor(RGBA8, extent(64, 8, 1)), 2048, 1),
        Case::whole("padded rows", descriptor(RGBA8, extent(5, 7, 1)), 1792, 1),
        strided,
        partial,
        Case::whole(
            "array layers",
            descriptor(RGBA8, extent(16, 16, 6)),
            256 * 16 * 6,
            1,
        ),
        Case::whole("a 3D texture", volume(extent(9, 6, 5)), 256 * 6 * 5, 1),
        Case::whole("a split by slices", volume(extent(512, 512, 9)), 9 * MIB, 3),
        Case::whole(
            "exactly one block",
            descriptor(RGBA8, extent(KIB, KIB, 1)),
            block,
            1,
        ),
        Case::whole(
            "one row past a block",
            descriptor(RGBA8, extent(KIB, KIB + 1, 1)),
            block + 4096,
            2,
        ),
        Case::whole(
            "each layer split by rows",
            descriptor(RGBA8, extent(KIB, KIB + 512, 2)),
            3 * block,
            4,
        ),
    ];
    for case in &cases {
        case.assert_matches_the_queue(&ctx);
    }
}

#[test]
fn staged_block_compressed_writes_match_the_queues_own() {
    let test = "staged_block_compressed_writes_match_the_queues_own";
    let Some(ctx) = bc_gpu_or_skip(test) else {
        return;
    };
    let bc6h = wgpu::TextureFormat::Bc6hRgbUfloat;
    let mut partial = Case::whole(
        "a BC6h partial region",
        descriptor(bc6h, extent(64, 64, 2)),
        256 * 5,
        1,
    );
    partial.origin = wgpu::Origin3d { x: 8, y: 20, z: 1 };
    partial.size = extent(12, 20, 1);
    partial.layout.bytes_per_row = Some(3 * 16);
    partial.layout.rows_per_image = Some(5);
    let cases = [
        Case::whole(
            "BC5 layers",
            descriptor(wgpu::TextureFormat::Bc5RgUnorm, extent(20, 12, 3)),
            256 * 3 * 3,
            1,
        ),
        partial,
        Case::whole(
            "a BC6h layer split by block rows",
            descriptor(bc6h, extent(2048, 2560, 1)),
            8192 * 640,
            2,
        ),
    ];
    for case in &cases {
        case.assert_matches_the_queue(&ctx);
    }
}

// Mips down to 1x1 of a compressed chain are written at one block's size.
#[test]
fn initial_data_staged_a_mip_at_a_time_matches_the_queues_own() {
    use wgpu::util::{DeviceExt, TextureDataOrder};
    let test = "initial_data_staged_a_mip_at_a_time_matches_the_queues_own";
    let Some(ctx) = bc_gpu_or_skip(test) else {
        return;
    };
    let volume = wgpu::TextureDescriptor {
        dimension: wgpu::TextureDimension::D3,
        mip_level_count: 3,
        ..descriptor(RGBA8, extent(6, 5, 4))
    };
    let bc = |format| wgpu::TextureDescriptor {
        mip_level_count: 4,
        // Creation adds the copy target.
        usage: wgpu::TextureUsages::COPY_SRC,
        ..descriptor(format, extent(8, 8, 3))
    };
    for desc in [
        bc(wgpu::TextureFormat::Bc5RgUnorm),
        bc(wgpu::TextureFormat::Bc6hRgbUfloat),
        volume,
    ] {
        for order in [TextureDataOrder::LayerMajor, TextureDataOrder::MipMajor] {
            let data = pattern(texture_bytes(&desc).bytes as usize);
            let direct = ctx
                .device
                .create_texture_with_data(&ctx.queue, &desc, order, &data);
            let writes = writer(&ctx.device, &ctx.queue);
            let staged = ctx
                .device
                .new_texture_with_data(&writes, &desc, order, &data);
            writes.flush();
            assert_eq!(writes.take_failure(), None);
            assert!(writes.staging_created() > 0, "the data was staged");
            for mip in 0..desc.mip_level_count {
                assert_eq!(
                    texels(&ctx, &staged, mip),
                    texels(&ctx, &direct, mip),
                    "{:?} {:?} mip {mip}",
                    desc.format,
                    desc.dimension
                );
            }
        }
    }
}

// Lengths off the copy alignment, at a block's edge and past it, each beside a
// texture write, whose copies hold stricter offsets.
#[test]
fn staged_buffer_contents_match_wgpus_own() {
    use wgpu::util::DeviceExt;
    let test = "staged_buffer_contents_match_wgpus_own";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let block = STAGING_BLOCK_BYTES as usize;
    let case = Case::whole("", descriptor(RGBA8, extent(64, 2, 1)), 0, 0);
    // Every block used once and back, so the padding below lands on old bytes.
    let _thread_writes = writes.install_on_thread();
    let full = vec![0xFF; block * STAGING_BLOCKS];
    fn with(contents: &[u8]) -> wgpu::util::BufferInitDescriptor<'_> {
        wgpu::util::BufferInitDescriptor {
            label: Some("staged contents proof"),
            contents,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        }
    }
    ctx.device.new_buffer_init(&with(&full));
    writes.flush();
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the blocks come back");
    let _ = writes.take_batches();
    for len in [0, 1, 4, 5, 257, block - 1, block, block + 3, 3 * block + 8] {
        let data = pattern(len);
        let direct = ctx.device.create_buffer_init(&with(&data));
        let staged = ctx.device.new_buffer_init(&with(&data));
        let texture = ctx.device.create_texture(&case.descriptor);
        let texel_bytes = pattern(case.source);
        case.write(&writes, &texture, &texel_bytes);
        writes.flush();
        assert_eq!(writes.take_failure(), None, "{len} bytes");
        assert_eq!(staged.size(), direct.size(), "{len} bytes");
        assert_eq!(
            writes.take_batches().iter().sum::<u64>(),
            direct.size() + 512,
            "{len} bytes: the contents staged beside the texture"
        );
        if len > 0 {
            assert!(
                contents(&ctx, &staged) == contents(&ctx, &direct),
                "{len} bytes: contents differ"
            );
        }
        assert_eq!(texels(&ctx, &texture, 0), texel_bytes, "{len} bytes");
    }
    assert_eq!(writes.staging_created(), STAGING_BLOCKS);
}

// A write through the queue would run ahead of the staged contents in the
// submit that carries both, and the contents would erase it.
#[test]
fn a_write_over_a_new_buffers_contents_lands_after_them() {
    let test = "a_write_over_a_new_buffers_contents_lands_after_them";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let _thread_writes = writes.install_on_thread();
    let buffer = ctx
        .device
        .new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("written over"),
            contents: &[1; 12],
            usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::STORAGE,
        });
    writes.write_buffer(&buffer, 4, &[2; 4]);
    writes.flush();
    assert_eq!(writes.take_batches(), [16], "one batch carried both");
    assert_eq!(
        contents(&ctx, &buffer),
        [1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1]
    );
}

#[test]
fn a_buffer_write_split_past_an_offset_lands_whole() {
    let test = "a_buffer_write_split_past_an_offset_lands_whole";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let data = pattern(2 * STAGING_BLOCK_BYTES as usize + 12);
    let buffer = copy_target(&ctx.device, data.len() as u64 + 16);
    writes.write_buffer(&buffer, 8, &data);
    writes.flush();
    assert_eq!(writes.take_failure(), None);
    let mut expected = vec![0; 8];
    expected.extend_from_slice(&data);
    expected.extend_from_slice(&[0; 8]);
    assert!(contents(&ctx, &buffer) == expected, "bytes differ");
}

// Regression: only bytes bounded a submit, so a level's thousands of tiny
// spans encoded in one go, under a lock a frame's present waits for.
#[test]
fn tiny_writes_submit_at_the_copy_bound() {
    let Some(ctx) = gpu_or_skip("tiny_writes_submit_at_the_copy_bound") else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let bound = u64::from(UPLOAD_SUBMIT_COPIES);
    let count = 2 * bound + 3;
    let data = pattern(count as usize * 4);
    let buffer = copy_target(&ctx.device, data.len() as u64);
    for (index, word) in data.as_chunks::<4>().0.iter().enumerate() {
        writes.write_buffer(&buffer, index as u64 * 4, word);
    }
    writes.flush();
    assert_eq!(writes.take_batches(), [bound * 4, bound * 4, 12]);
    assert!(contents(&ctx, &buffer) == data, "bytes differ");
    // A layer's zeroing and a texture's copy count too: a batch they fill
    // has no room for one more write.
    let case = Case::whole("", descriptor(RGBA8, extent(4, 1, 1)), 0, 0);
    let texture = ctx.device.create_texture(&case.descriptor);
    for _ in 0..bound - 2 {
        writes.write_buffer(&buffer, 0, &[0; 4]);
    }
    writes.zero_new_layers(&texture, 0..1);
    case.write(&writes, &texture, &[1; 16]);
    assert!(writes.take_batches().is_empty(), "still within the bound");
    writes.write_buffer(&buffer, 0, &[0; 4]);
    assert_eq!(writes.take_batches(), [(bound - 2) * 4 + 256]);
    writes.flush();
    assert_eq!(writes.take_failure(), None);
}

#[test]
fn a_buffer_write_off_the_copy_alignment_fails_the_job() {
    let test = "a_buffer_write_off_the_copy_alignment_fails_the_job";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let buffer = copy_target(&ctx.device, 8);
    writes.write_buffer(&buffer, 0, &[0; 4]);
    assert_eq!(writes.take_failure(), None);
    writes.write_buffer(&buffer, 0, &[0; 5]);
    assert!(writes.take_failure().unwrap().contains("copy alignment"));
    writes.flush();
}

// The frame thread submits and polls nothing here: this test only waits on a
// channel, so every block that comes back is the upload thread's own doing.
#[test]
fn a_batch_larger_than_the_whole_set_completes_within_it() {
    let test = "a_batch_larger_than_the_whole_set_completes_within_it";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    const LAYERS: u32 = 7;
    let desc = descriptor(RGBA8, extent(2048, 2048, LAYERS));
    let data = pattern((LAYERS as usize) * 16 * MIB as usize);
    let source = data.clone();
    let (texture, most_held, created, batches) =
        wait_for(thread.submit(move |context: &UploadContext| {
            let texture = context.device.new_texture(&desc);
            let whole = Case::whole("", desc, 0, 0);
            whole.write(&context.writes, &texture, &source);
            context.writes.flush();
            Ok((
                texture,
                context.writes.most_blocks_held(),
                context.writes.staging_created(),
                context.writes.take_batches(),
            ))
        }))
        .expect("the write completes");
    assert_eq!(most_held, STAGING_BLOCKS, "it needed every block");
    assert_eq!(created, STAGING_BLOCKS, "and reused them");
    assert_eq!(STAGING_BLOCKS as u64 * STAGING_BLOCK_BYTES, 32 * MIB);
    assert!(
        batches
            .iter()
            .all(|&bytes| bytes <= UPLOAD_SUBMIT_CHUNK_BYTES)
    );
    assert_eq!(batches.iter().sum::<u64>(), u64::from(LAYERS) * 16 * MIB);
    let peak = ctx.device.ledger().summary().peaks;
    assert_eq!(
        peak.family_bytes(postretro_memory::Family::Staging),
        32 * MIB,
        "the memory ledger counts the set, and never more"
    );
    assert!(texels(&ctx, &texture, 0) == data, "texels differ");
}

/// Write `mib` MiB of new textures through `context`'s writer.
fn write_textures(context: &UploadContext, mib: u32) {
    let desc = descriptor(RGBA8, extent(KIB, 256, 1));
    let case = Case::whole("", desc.clone(), 0, 0);
    let data = vec![0x5A; case.source];
    for _ in 0..mib {
        let texture = context.device.new_texture(&desc);
        case.write(&context.writes, &texture, &data);
    }
}

#[test]
fn a_block_that_fails_to_map_fails_its_job_and_the_next_stages_again() {
    let test = "a_block_that_fails_to_map_fails_its_job_and_the_next_stages_again";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    // Inside the job, with more to write, and at its last flush.
    for mib in [40, 1] {
        let failed = thread.submit(move |context: &UploadContext| {
            context.writes.fault_next_submit(BlockFault::FailToMap);
            write_textures(context, mib);
            context.writes.flush();
            let failure = context.writes.batch.borrow().failure.clone();
            assert!(failure.unwrap().contains("failed to map"));
            Ok(())
        });
        // The broken block raises a wgpu error too, which reports first.
        match wait_for(failed) {
            Err(UploadError::Wgpu(error)) => assert!(error.contains("map_async"), "{error}"),
            other => panic!("{mib} MiB: a failed map must fail its job, got {other:?}"),
        }
        let next = thread.submit(|context: &UploadContext| {
            write_textures(context, 40);
            Ok(())
        });
        wait_for(next).expect("the failure stays with its job");
    }
}

#[test]
fn a_wait_for_a_block_that_never_returns_fails_the_job() {
    let test = "a_wait_for_a_block_that_never_returns_fails_the_job";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let stranded = thread.submit(|context: &UploadContext| {
        let limit = Duration::from_millis(1);
        context
            .writes
            .fault_next_submit(BlockFault::NeverReturn(limit));
        write_textures(context, 40);
        Ok(())
    });
    match wait_for(stranded) {
        Err(UploadError::Staging(error)) => assert!(error.contains("came back"), "{error}"),
        other => panic!("a GPU that stopped answering must fail the job, got {other:?}"),
    }
    wait_for(thread.submit(|_: &UploadContext| Ok(()))).expect("the thread serves on");
}

#[test]
fn a_device_lost_while_staging_fails_the_job_and_hangs_nothing() {
    let test = "a_device_lost_while_staging_fails_the_job_and_hangs_nothing";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let releases = release_log(&thread);
    let lost = thread.submit(|context: &UploadContext| {
        write_textures(context, 12);
        context.device.destroy();
        write_textures(context, 40);
        Ok(())
    });
    let outcome = wait_for(lost);
    assert!(outcome.is_err(), "the job cannot have uploaded");
    let after = thread.submit(|context: &UploadContext| {
        write_textures(context, 1);
        Ok(())
    });
    assert!(wait_for(after).is_err(), "nor can one after it");
    // The lost device's refused maps drop their blocks at once; any other is
    // the idle release's.
    let held =
        wait_for(thread.submit(|context: &UploadContext| Ok(context.writes.holds_staging())))
            .expect("the thread serves on");
    if held {
        wait_for_release(&releases);
    }
}

fn release_log(thread: &UploadThread) -> Releases {
    wait_for(thread.submit(|context: &UploadContext| Ok(context.writes.releases.clone())))
        .expect("the log is handed out")
}

/// The first idle release that left no block, awaited.
fn wait_for_release(releases: &Releases) -> (std::thread::ThreadId, usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let emptied = releases
            .lock()
            .unwrap()
            .iter()
            .find(|(_, held)| *held == 0)
            .copied();
        if let Some(emptied) = emptied {
            return emptied;
        }
        assert!(Instant::now() < deadline, "no release within 30 s");
        std::thread::yield_now();
    }
}

#[test]
fn staging_is_freed_on_the_upload_thread_once_idle_and_a_later_load_recreates_it() {
    let test = "staging_is_freed_on_the_upload_thread_once_idle_and_a_later_load_recreates_it";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let upload_thread =
        wait_for(thread.submit(|_: &UploadContext| Ok(std::thread::current().id()))).unwrap();
    let releases = release_log(&thread);
    for (load, cancelled) in [false, true].into_iter().enumerate() {
        // Two jobs of one load, back to back: the second reuses the set.
        let job = |context: &UploadContext| {
            write_textures(context, 40);
            // Makes the zero source, which must go too.
            let zeroed = context
                .device
                .new_texture(&descriptor(RGBA8, extent(4, 4, 1)));
            context.writes.zero_new_layers(&zeroed, 0..1);
            Ok(context.writes.staging_created())
        };
        let first = thread.submit(job);
        let second = thread.submit(job);
        if cancelled {
            // Nothing takes the results, as when a load is dropped mid-build.
            drop((first, second));
        } else {
            let created = (load + 1) * STAGING_BLOCKS;
            assert_eq!(wait_for(first).unwrap(), created);
            assert_eq!(wait_for(second).unwrap(), created, "no gap freed it");
        }
        assert_eq!(wait_for_release(&releases), (upload_thread, 0));
        // Freed: the next load's set is a new one.
        releases.lock().unwrap().clear();
        let created = wait_for(thread.submit(|context: &UploadContext| {
            assert!(!context.writes.holds_staging());
            Ok(context.writes.staging_created())
        }))
        .unwrap();
        assert_eq!(created, (load + 1) * STAGING_BLOCKS);
    }
}

#[cfg(debug_assertions)]
#[test]
fn the_raw_queue_as_a_level_writer_is_refused_on_the_upload_thread() {
    let test = "the_raw_queue_as_a_level_writer_is_refused_on_the_upload_thread";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    type Write = fn(&dyn QueueWrites, &GpuDevice);
    let texture: Write = |writes, device| {
        let case = Case::whole("", descriptor(RGBA8, extent(4, 4, 1)), 0, 0);
        case.write(writes, &device.new_texture(&case.descriptor), &[1; 64]);
    };
    let buffer: Write = |writes, device| {
        writes.write_buffer(&copy_target(device, 4), 0, &[1; 4]);
    };
    for write in [texture, buffer] {
        let raw = ctx.queue.clone();
        let refused = wait_for(thread.submit(move |context: &UploadContext| {
            write(&raw, &context.device);
            Ok(())
        }));
        match refused {
            Err(UploadError::Panicked(message)) => {
                assert!(message.contains("never the raw queue"), "{message}");
            }
            other => panic!("the raw queue must be refused, got {other:?}"),
        }
        write(&ctx.queue, &ctx.device);
    }
}

#[test]
fn of_two_staged_writes_to_a_texel_the_later_wins() {
    let test = "of_two_staged_writes_to_a_texel_the_later_wins";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let case = Case::whole("", descriptor(RGBA8, extent(4, 4, 1)), 0, 0);
    let texture = ctx.device.create_texture(&case.descriptor);
    case.write(&writes, &texture, &[0x11; 64]);
    case.write(&writes, &texture, &[0x22; 64]);
    writes.flush();
    assert_eq!(writes.take_batches().len(), 1, "one batch carried both");
    assert_eq!(texels(&ctx, &texture, 0), [0x22; 64]);
}

/// The writer's failures are the job's, so a job's end always takes one.
#[test]
fn a_write_past_its_source_fails_the_job() {
    let test = "a_write_past_its_source_fails_the_job";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let (report, reported) = mpsc::channel();
    thread.submit_then(
        |context: &UploadContext| {
            let case = Case::whole("", descriptor(RGBA8, extent(4, 4, 1)), 0, 0);
            let texture = context.device.new_texture(&case.descriptor);
            case.write(&context.writes, &texture, &[0; 63]);
            Ok(())
        },
        move |result| report.send(result).unwrap(),
    );
    let result = reported.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(
        matches!(result, Err(UploadError::Staging(_))),
        "got {result:?}"
    );
}

#[path = "upload_writes/zeroing_tests.rs"]
mod zeroing_tests;
