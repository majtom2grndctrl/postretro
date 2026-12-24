//! The bench rig the shadow measurements share: one frame through the real
//! `UiPass::encode`, timed, and the sample statistics.
//!
//! CPU time is `encode` alone, then `encode` plus finish and submit, where the
//! staged uploads flush. GPU time comes from pass timestamps when the adapter
//! has them, otherwise from the wall time of submit plus `poll(Wait)` less an
//! empty submit's, which is an upper bound. Each frame waits for the GPU, so
//! it idles between frames and may run at a low clock.
//!
//! See: context/lib/rendering_pipeline.md §12

use std::time::{Duration, Instant};

use glyphon::{CacheKey, SubpixelBin, SwashCache};
use postretro_ui::UiTextShadow;
use postretro_ui::text::FontSystem;

use super::screens::{HUD_SIZE, LETTER_COUNT, LETTERS, SIZE_NUDGE, VIEWPORT};
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip, try_init_gpu_with_features};
use crate::render::ui::text::shape_span;
use crate::render::ui::text_prepare_gate_test::{Item, layer, text};
use crate::render::ui::tree::UiDrawData;
use crate::render::ui::{UiComposition, UiImageRegistry, UiPass, UiPassTimestamps, UiText};
use crate::render::uploads::UploadQueue;

pub(in crate::render::ui) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The checkpoint's limit on each of CPU and GPU time.
const LIMIT_MS: f64 = 1.0;

#[derive(Clone, Copy, Default)]
pub(in crate::render::ui) struct Sample {
    pub(super) encode: Duration,
    pub(super) finish: Duration,
    pub(super) submit: Duration,
    /// Mask passes and the UI pass, or submit until idle without timestamps.
    masks: Duration,
    ui: Duration,
}

impl Sample {
    pub(in crate::render::ui) fn frame_thread(&self) -> Duration {
        self.encode + self.finish + self.submit
    }

    pub(super) fn gpu(&self) -> Duration {
        self.masks + self.ui
    }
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

pub(in crate::render::ui) struct Bench {
    pub(in crate::render::ui) ctx: GpuCtx,
    /// Kept across frames, as the engine's is, so its staging buffers recycle.
    uploads: UploadQueue,
    timestamps: Option<Timestamps>,
    view: wgpu::TextureView,
    font_system: FontSystem,
    pub(super) font_size: f32,
}

impl Bench {
    /// `None` when no adapter opens. GPU times need one with timestamps.
    pub(in crate::render::ui) fn new(test: &str) -> Option<Self> {
        let (ctx, has_timestamps) =
            match try_init_gpu_with_features(wgpu::Features::TIMESTAMP_QUERY) {
                Some(ctx) => (ctx, true),
                None => (gpu_or_skip(test)?, false),
            };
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
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let bench = Self {
            uploads: UploadQueue::new(&ctx.device, ctx.queue.clone(), true),
            timestamps: has_timestamps.then(|| Timestamps::new(&ctx)),
            view: target.create_view(&Default::default()),
            ctx,
            font_system: postretro_ui::text::build_font_system(),
            font_size: HUD_SIZE,
        };
        bench.print_machine(test);
        Some(bench)
    }

    fn print_machine(&self, test: &str) {
        let adapter = self.ctx.device.adapter_info();
        println!("\n######## {test}");
        println!(
            "  adapter: {} ({:?}, {:?}), driver: {} {}",
            adapter.name, adapter.backend, adapter.device_type, adapter.driver, adapter.driver_info
        );
        println!(
            "  machine: {} {}, {} cores",
            std::env::consts::OS,
            std::env::consts::ARCH,
            cores()
        );
        let source = if self.timestamps.is_some() {
            "pass timestamps"
        } else {
            "submit until idle. NOT a timestamp: an UPPER BOUND with driver and queue time"
        };
        println!("  GPU time: {source}");
    }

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

    pub(super) fn frame(&mut self, pass: &mut UiPass, shadow: Option<UiTextShadow>) -> Sample {
        let texts = self.unseen_letters(shadow);
        let (sample, built, _) = self.draw(pass, texts);
        let expected = if shadow.is_some() { LETTER_COUNT } else { 0 };
        assert_eq!(built, expected, "masks this frame");
        sample
    }

    /// One frame through the real encode: its cost, masks built, and text
    /// spans prepared.
    pub(super) fn draw(&mut self, pass: &mut UiPass, texts: Vec<UiText>) -> (Sample, u32, u32) {
        let layers = [layer(texts.into_iter().map(Item::Text).collect())];
        self.draw_layers(pass, &layers)
    }

    pub(in crate::render::ui) fn draw_layers(
        &mut self,
        pass: &mut UiPass,
        layers: &[UiDrawData],
    ) -> (Sample, u32, u32) {
        let white = pass.white_bind_group().clone();
        let images = UiImageRegistry::default();
        let composition = UiComposition::from_layer_draws(layers, &white, &images);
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
            &self.uploads,
            &mut encoder,
            &self.view,
            VIEWPORT,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            &composition,
            writes,
        );
        let encode = start.elapsed();

        let masks_built = stats.shadow_masks_built > 0;
        if let Some(timestamps) = timestamps {
            timestamps.resolve(&mut encoder, masks_built);
        }
        let start = Instant::now();
        let commands = encoder.finish();
        let finish = start.elapsed();
        self.uploads.submit([commands]);
        let submit = start.elapsed() - finish;
        wait_idle(&self.ctx);
        let submit_to_idle = start.elapsed();
        pass.mark_submitted();
        let (masks, ui) = match timestamps {
            Some(timestamps) => timestamps.read(&self.ctx, masks_built),
            None => (Duration::ZERO, submit_to_idle),
        };
        let sample = Sample {
            encode,
            finish,
            submit,
            masks,
            ui,
        };
        (sample, stats.shadow_masks_built, stats.spans_prepared)
    }

    /// Rasterizing the masks' letters alone, as the shadow path does.
    pub(super) fn letter_raster(&mut self, swash_cache: &mut SwashCache) -> Duration {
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

    /// The median cost of submitting nothing and waiting for it.
    fn empty_submit(&self) -> f64 {
        let submits = (0..30).map(|_| {
            let encoder = self.ctx.device.create_command_encoder(&Default::default());
            let start = Instant::now();
            self.ctx.queue.submit([encoder.finish()]);
            wait_idle(&self.ctx);
            ms(start.elapsed())
        });
        spread(submits.collect())[1]
    }

    pub(super) fn report_gpu(&self, on: &[Sample], off: &[Sample]) {
        if self.timestamps.is_some() {
            report("GPU mask passes", on, off, |s| ms(s.masks));
            report("GPU UI pass", on, off, |s| ms(s.ui));
            report("GPU mask passes + UI pass", on, off, |s| ms(s.gpu()));
        } else {
            let empty = self.empty_submit();
            report("GPU submit until idle, less empty", on, off, |s| {
                ms(s.gpu()) - empty
            });
        }
    }

    /// The 40-letter answer: the median times a first frame gains, in ms.
    pub(super) fn verdict(&self, cpu: f64, gpu: f64) {
        let against = |added: f64| {
            let word = if added <= LIMIT_MS { "WITHIN" } else { "OVER" };
            format!("+{added:.3} ms, {word} {LIMIT_MS} ms")
        };
        let software = self.ctx.device.adapter_info().device_type == wgpu::DeviceType::Cpu;
        let bound = if software {
            " (software GPU: says nothing about a real one)"
        } else if self.timestamps.is_some() {
            ""
        } else {
            " (upper bound)"
        };
        println!(
            "VERDICT, 40 letters: frame-thread CPU {}; GPU {}{bound}",
            against(cpu),
            against(gpu)
        );
    }
}

pub(super) fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |cores| cores.get())
}

/// Median of what `cost` gains from `off` to `on`.
pub(super) fn median_added(
    on: &[Sample],
    off: &[Sample],
    cost: impl Fn(&Sample) -> Duration,
) -> f64 {
    let costs = |samples: &[Sample]| samples.iter().map(|s| ms(cost(s))).collect::<Vec<_>>();
    added(&costs(on), &costs(off))[1]
}

pub(in crate::render::ui) fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1e3
}

/// `values` at the 10th, 50th and 90th percentiles.
pub(in crate::render::ui) fn spread(mut values: Vec<f64>) -> [f64; 3] {
    values.sort_unstable_by(f64::total_cmp);
    [1, 5, 9].map(|tenth| values[values.len() * tenth / 10])
}

/// Median and spread of `on` less `off`, taken round by round.
pub(super) fn added(on: &[f64], off: &[f64]) -> [f64; 3] {
    spread(on.iter().zip(off).map(|(on, off)| on - off).collect())
}

/// One line: each arm's median, then the median and spread of on minus off,
/// taken round by round.
pub(super) fn report(what: &str, on: &[Sample], off: &[Sample], cost: impl Fn(&Sample) -> f64) {
    let costs = |samples: &[Sample]| samples.iter().map(&cost).collect::<Vec<_>>();
    let median = |samples: &[Sample]| spread(costs(samples))[1];
    let [low, added, high] = added(&costs(on), &costs(off));
    println!(
        "  {what:<38} on {:7.3} ms | off {:7.3} ms | ADDED {added:7.3} ms (p10 {low:.3}, p90 {high:.3})",
        median(on),
        median(off),
    );
}
