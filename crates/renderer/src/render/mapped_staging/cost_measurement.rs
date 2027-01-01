//! Measurement helper: what one hold of wgpu's lock costs off the frame
//! thread. First the zero fill of a new 4 MiB staging buffer, at once and a
//! piece at a time: the longest hold, and the whole creation. Then the finish
//! of an encoder by the copies it holds, and what a submit of 512 copies costs
//! the submitting thread by the encoders they lie in. `FIRST_FILL_BYTES` and
//! `ENCODER_COPIES` rest on these figures.
//!
//! Run: POSTRETRO_REQUIRE_GPU=1 cargo test --release -p postretro-renderer \
//!        --features dev-tools --lib background_lock_cost \
//!        -- --ignored --nocapture --test-threads=1
//! See: context/lib/rendering_pipeline.md §1 (Per-frame uploads), §12

use std::time::{Duration, Instant};

use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};

const MIB: u64 = 1024 * 1024;
const BLOCK: u64 = 4 * MIB;
const RUNS: usize = 40;

/// Median, 99th percentile and longest, in milliseconds.
fn spread(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let at = |share: f64| times[((times.len() - 1) as f64 * share).round() as usize];
    let ms = |time: Duration| time.as_secs_f64() * 1e3;
    format!(
        "median {:.3} p99 {:.3} max {:.3} ms",
        ms(at(0.5)),
        ms(at(0.99)),
        ms(at(1.0))
    )
}

fn staging(device: &GpuDevice, mapped_at_creation: bool) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lock cost staging"),
        size: BLOCK,
        usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation,
    })
}

fn fills(ctx: &GpuCtx) {
    // Held to the end: freed memory handed out again is not first touched.
    let mut held = Vec::new();
    let mut whole = Vec::new();
    for _ in 0..RUNS {
        let start = Instant::now();
        held.push(staging(&ctx.device, true));
        whole.push(start.elapsed());
    }
    println!("fill 4 MiB at once: {}", spread(whole));
    for piece in [64, 128, 256, 512].map(|kib| kib * 1024u64) {
        let (mut holds, mut last, mut whole) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..RUNS {
            let start = Instant::now();
            let buffer = staging(&ctx.device, false);
            for from in (0..BLOCK).step_by(piece as usize) {
                buffer.map_async(wgpu::MapMode::Write, from..from + piece, |result| {
                    result.unwrap()
                });
                let hold = Instant::now();
                ctx.device.poll(wgpu::PollType::Poll).unwrap();
                holds.push(hold.elapsed());
                buffer.unmap();
            }
            buffer.map_async(wgpu::MapMode::Write, .., |result| result.unwrap());
            let hold = Instant::now();
            ctx.device.poll(wgpu::PollType::Poll).unwrap();
            last.push(hold.elapsed());
            whole.push(start.elapsed());
            held.push(buffer);
        }
        println!("fill by {} KiB, one hold: {}", piece / 1024, spread(holds));
        println!("    the last map, whole: {}", spread(last));
        println!("    the creation: {}", spread(whole));
    }
}

/// `count` one-row copies to layers of `texture`, or as many small spans of
/// `buffer`.
fn record(encoder: &mut wgpu::CommandEncoder, staging: &wgpu::Buffer, target: &Target, count: u32) {
    for index in 0..count {
        match target {
            Target::Texture(texture) => encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: u64::from(index) * 1024,
                        bytes_per_row: Some(1024),
                        rows_per_image: Some(1),
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: index % 256,
                        z: index % 64,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: 256,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            ),
            Target::Buffer(buffer) => encoder.copy_buffer_to_buffer(
                staging,
                u64::from(index) * 1024,
                buffer,
                u64::from(index) * 2048,
                256,
            ),
        }
    }
}

enum Target {
    Texture(wgpu::Texture),
    Buffer(wgpu::Buffer),
}

fn encoders(ctx: &GpuCtx) {
    let source = staging(&ctx.device, true);
    source.unmap();
    let texture = ctx.device.new_texture(&wgpu::TextureDescriptor {
        label: Some("lock cost texture"),
        size: wgpu::Extent3d {
            width: 256,
            height: 256,
            depth_or_array_layers: 64,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let buffer = ctx.device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("lock cost buffer"),
        size: BLOCK,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let encoder = || ctx.device.create_command_encoder(&Default::default());
    let wait = || {
        let done = wgpu::PollType::wait_indefinitely();
        ctx.device.poll(done).unwrap();
    };
    for (name, target) in [
        ("texture", Target::Texture((*texture).clone())),
        ("buffer", Target::Buffer((*buffer).clone())),
    ] {
        for copies in [16, 32, 64, 128, 256, 512] {
            let (mut finishes, mut submits) = (Vec::new(), Vec::new());
            for run in 0..RUNS + 3 {
                let mut commands = Vec::new();
                for _ in 0..512 / copies {
                    let mut encoder = encoder();
                    record(&mut encoder, &source, &target, copies);
                    let start = Instant::now();
                    commands.push(encoder.finish());
                    if run >= 3 {
                        finishes.push(start.elapsed());
                    }
                }
                let start = Instant::now();
                ctx.queue.submit(commands);
                if run >= 3 {
                    submits.push(start.elapsed());
                }
                wait();
            }
            println!("{name}, {copies} an encoder, finish: {}", spread(finishes));
            println!("    a submit of 512: {}", spread(submits));
        }
    }
}

#[test]
#[ignore = "measurement"]
fn background_lock_cost() {
    let Some(ctx) = gpu_or_skip("background_lock_cost") else {
        return;
    };
    fills(&ctx);
    encoders(&ctx);
}
