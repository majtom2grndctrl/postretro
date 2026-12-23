//! Measurement helper: what 40 letters no cache has seen add to their first
//! frame when they carry the default shadow, at 3840x2160 and 4K HUD size.
//! Drives the real `UiPass::encode`, shadow on and shadow off, interleaved.
//! Every frame nudges the font size, so neither glyphon nor the shadow atlas
//! has seen a letter; a fresh pass every few rounds keeps the shadow atlas
//! from filling, and warms its pipelines before it is sampled.
//!
//! CPU time is `encode` alone, then `encode` plus finish and submit, where the
//! staged uploads flush. GPU time comes from pass timestamps when the adapter
//! has them, otherwise from the wall time of submit plus `poll(Wait)` less an
//! empty submit's, which is an upper bound. Each frame waits for the GPU, so
//! it idles between frames and may run at a low clock.
//!
//! Run: cargo test --release -p postretro-renderer --lib text_shadow_checkpoint \
//!        -- --ignored --nocapture --test-threads=1
//! See: context/lib/rendering_pipeline.md §12

use std::time::{Duration, Instant};

use glyphon::{CacheKey, SubpixelBin, SwashCache};
use postretro_ui::UiTextShadow;
use postretro_ui::text::FontSystem;

use super::text::shape_span;
use super::text_prepare_gate_test::{Item, layer, text};
use super::{UiComposition, UiPass, UiPassTimestamps, UiText};
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip, try_init_gpu_with_features};
use crate::render::uploads::UploadQueue;

const VIEWPORT: [u32; 2] = [3840, 2160];
const LETTERS: [&str; 4] = ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZabde", "0123456789"];
const LETTER_COUNT: u32 = 40;
/// 18 logical px at 4K's UI scale of 3, as is the shadow.
const HUD_SIZE: f32 = 54.0;
const SIZE_NUDGE: f32 = 0.005;
const SHADOW: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 3.0,
    blur: 12.0,
    offset: [0.0, 0.0],
    strength: 1.6,
};
const PASSES: usize = 6;
const WARMUP_ROUNDS: usize = 3;
const ROUNDS_PER_PASS: usize = 10;

#[derive(Clone, Copy, Default)]
struct Sample {
    encode: Duration,
    finish_and_submit: Duration,
    /// Mask passes and the UI pass, or submit until idle without timestamps.
    masks: Duration,
    ui: Duration,
}

struct Timestamps {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    ns_per_tick: f64,
}

impl Timestamps {
    /// Query slots: mask begin and end, then UI begin and end.
    const BYTES: u64 = 32;

    fn new(ctx: &GpuCtx) -> Self {
        let buffer = |label, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: Self::BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            set: ctx.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Shadow checkpoint timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: 4,
            }),
            resolve: buffer(
                "Shadow checkpoint timestamp resolve",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            readback: buffer(
                "Shadow checkpoint timestamp readback",
                wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ),
            ns_per_tick: f64::from(ctx.queue.get_timestamp_period()),
        }
    }

    fn writes(&self, first: u32) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        }
    }

    fn resolve(&self, encoder: &mut wgpu::CommandEncoder, masks_built: bool) {
        if masks_built {
            encoder.resolve_query_set(&self.set, 0..4, &self.resolve, 0);
        } else {
            // No pass wrote the mask slots.
            encoder.resolve_query_set(&self.set, 2..4, &self.resolve, 0);
        }
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, Self::BYTES);
    }

    /// `(mask passes, UI pass)`, after the submit has completed.
    fn read(&self, ctx: &GpuCtx, masks_built: bool) -> (Duration, Duration) {
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| {
                result.expect("readback maps");
            });
        wait_idle(ctx);
        let ticks: Vec<u64> = {
            let bytes = self
                .readback
                .slice(..)
                .get_mapped_range()
                .expect("mapped readback");
            bytes
                .as_chunks::<8>()
                .0
                .iter()
                .map(|tick| u64::from_le_bytes(*tick))
                .collect()
        };
        self.readback.unmap();
        let span = |begin: usize| {
            let ticks = ticks[begin + 1].saturating_sub(ticks[begin]);
            Duration::from_nanos((ticks as f64 * self.ns_per_tick) as u64)
        };
        if masks_built {
            (span(0), span(2))
        } else {
            (Duration::ZERO, span(0))
        }
    }
}

fn wait_idle(ctx: &GpuCtx) {
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll after submit");
}

struct Bench {
    ctx: GpuCtx,
    timestamps: Option<Timestamps>,
    view: wgpu::TextureView,
    font_system: FontSystem,
    font_size: f32,
}

impl Bench {
    /// The 40 letters, at a size nothing has drawn before.
    fn unseen_letters(&mut self, shadow: Option<UiTextShadow>) -> Vec<UiText> {
        self.font_size += SIZE_NUDGE;
        LETTERS
            .iter()
            .enumerate()
            .map(|(row, letters)| UiText {
                shadow,
                ..text(letters, [120.0, 120.0 + 90.0 * row as f32], self.font_size)
            })
            .collect()
    }

    fn frame(&mut self, pass: &mut UiPass, shadow: Option<UiTextShadow>) -> Sample {
        let texts = self.unseen_letters(shadow);
        let layers = [layer(texts.into_iter().map(Item::Text).collect())];
        let white = pass.white_bind_group().clone();
        let images = super::UiImageRegistry::default();
        let composition = UiComposition::from_layer_draws(&layers, &white, &images);
        let uploads = UploadQueue::new(&self.ctx.device, self.ctx.queue.clone(), true);
        let mut encoder = self.ctx.device.create_command_encoder(&Default::default());
        let timestamps = self.timestamps.as_ref();
        let writes = UiPassTimestamps {
            shadow_masks: timestamps.map(|t| t.writes(0)),
            ui: timestamps.map(|t| t.writes(2)),
        };

        let start = Instant::now();
        let stats = pass.encode(
            &mut self.font_system,
            &self.ctx.device,
            &uploads,
            &mut encoder,
            &self.view,
            VIEWPORT,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            &composition,
            writes,
        );
        let encode = start.elapsed();
        let expected = if shadow.is_some() { LETTER_COUNT } else { 0 };
        assert_eq!(stats.shadow_masks_built, expected, "masks this frame");

        let masks_built = stats.shadow_masks_built > 0;
        if let Some(timestamps) = timestamps {
            timestamps.resolve(&mut encoder, masks_built);
        }
        let start = Instant::now();
        uploads.submit([encoder.finish()]);
        let finish_and_submit = start.elapsed();
        wait_idle(&self.ctx);
        let submit_to_idle = start.elapsed();
        pass.mark_submitted();
        let (masks, ui) = match timestamps {
            Some(timestamps) => timestamps.read(&self.ctx, masks_built),
            None => (Duration::ZERO, submit_to_idle),
        };
        Sample {
            encode,
            finish_and_submit,
            masks,
            ui,
        }
    }

    /// Rasterizing the masks' letters alone, as the shadow path does.
    fn letter_raster(&mut self, swash_cache: &mut SwashCache) -> Duration {
        let texts = self.unseen_letters(None);
        let mut buffers = Vec::new();
        shape_span(&mut self.font_system, &mut buffers, &texts, VIEWPORT);
        let keys: Vec<CacheKey> = buffers
            .iter()
            .flat_map(|buffer| buffer.layout_runs())
            .flat_map(|run| run.glyphs)
            .map(|glyph| CacheKey {
                x_bin: SubpixelBin::Zero,
                y_bin: SubpixelBin::Zero,
                ..glyph.physical((0.0, 0.0), 1.0).cache_key
            })
            .collect();
        assert_eq!(keys.len(), LETTER_COUNT as usize);
        let start = Instant::now();
        for key in keys {
            let image = swash_cache.get_image_uncached(self.font_system.cosmic_mut(), key);
            std::hint::black_box(image);
        }
        start.elapsed()
    }

    fn empty_submit(&self) -> Duration {
        let encoder = self.ctx.device.create_command_encoder(&Default::default());
        let start = Instant::now();
        self.ctx.queue.submit([encoder.finish()]);
        wait_idle(&self.ctx);
        start.elapsed()
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1e3
}

/// `values` at the 10th, 50th and 90th percentiles.
fn spread(mut values: Vec<f64>) -> [f64; 3] {
    values.sort_unstable_by(f64::total_cmp);
    [1, 5, 9].map(|tenth| values[values.len() * tenth / 10])
}

/// One line: each arm's median, then the median and spread of on minus off,
/// taken round by round.
fn report(what: &str, on: &[Sample], off: &[Sample], cost: impl Fn(&Sample) -> f64) {
    let median = |samples: &[Sample]| spread(samples.iter().map(&cost).collect())[1];
    let [low, added, high] = spread(
        on.iter()
            .zip(off)
            .map(|(on, off)| cost(on) - cost(off))
            .collect(),
    );
    println!(
        "  {what:<38} on {:7.3} ms | off {:7.3} ms | ADDED {added:7.3} ms (p10 {low:.3}, p90 {high:.3})",
        median(on),
        median(off),
    );
}

#[test]
#[ignore = "measurement: prints the first-frame cost of 40 new shadowed letters at 4K"]
fn text_shadow_checkpoint() {
    let (ctx, has_timestamps) = match try_init_gpu_with_features(wgpu::Features::TIMESTAMP_QUERY) {
        Some(ctx) => (ctx, true),
        None => match gpu_or_skip("text_shadow_checkpoint") {
            Some(ctx) => (ctx, false),
            None => return,
        },
    };
    let adapter = ctx.device.adapter_info();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Shadow checkpoint target"),
        size: wgpu::Extent3d {
            width: VIEWPORT[0],
            height: VIEWPORT[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut bench = Bench {
        timestamps: has_timestamps.then(|| Timestamps::new(&ctx)),
        view: target.create_view(&Default::default()),
        ctx,
        font_system: postretro_ui::text::build_font_system(),
        font_size: HUD_SIZE,
    };

    let (mut on, mut off) = (Vec::new(), Vec::new());
    let mut raster = Vec::new();
    let mut empty = Vec::new();
    let mut raster_cache = SwashCache::new();
    bench.letter_raster(&mut raster_cache);
    for _ in 0..PASSES {
        let mut pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, format);
        for round in 0..WARMUP_ROUNDS + ROUNDS_PER_PASS {
            // Alternate which arm goes first, so neither always follows an idle
            // GPU.
            let (shadowed, plain) = if round % 2 == 0 {
                let shadowed = bench.frame(&mut pass, Some(SHADOW));
                (shadowed, bench.frame(&mut pass, None))
            } else {
                let plain = bench.frame(&mut pass, None);
                (bench.frame(&mut pass, Some(SHADOW)), plain)
            };
            if round >= WARMUP_ROUNDS {
                on.push(shadowed);
                off.push(plain);
                raster.push(ms(bench.letter_raster(&mut raster_cache)));
                empty.push(ms(bench.empty_submit()));
            }
        }
    }

    println!("text_shadow_checkpoint: 40 letters never drawn before, 3840x2160, 54 px");
    println!(
        "  adapter: {} ({:?}, {:?}), driver: {} {}",
        adapter.name, adapter.backend, adapter.device_type, adapter.driver, adapter.driver_info
    );
    println!(
        "  samples: {} per arm, interleaved; masks built per frame: {LETTER_COUNT} on, 0 off",
        on.len()
    );
    println!("CPU");
    report("encode", &on, &off, |s| ms(s.encode));
    let [low, letters, high] = spread(raster);
    println!(
        "    of which rasterizing the letters     {letters:7.3} ms (p10 {low:.3}, p90 {high:.3}), timed apart"
    );
    report("encode + finish + submit", &on, &off, |s| {
        ms(s.encode + s.finish_and_submit)
    });
    if has_timestamps {
        println!("GPU, source: pass timestamps, read back per frame");
        report("mask passes", &on, &off, |s| ms(s.masks));
        report("UI pass", &on, &off, |s| ms(s.ui));
        report("mask passes + UI pass", &on, &off, |s| ms(s.masks + s.ui));
    } else {
        let [_, idle, _] = spread(empty);
        println!(
            "GPU, source: submit-and-wait wall time less an empty submit's ({idle:.3} ms). \
             NOT a timestamp: an UPPER BOUND that includes driver and queue time"
        );
        report("submit until idle", &on, &off, |s| ms(s.ui) - idle);
    }
}
