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
//! `text_shadow_scenarios` adds the brief's finished-cost screens, settled frames
//! and moving damage numbers. `text_shadow_stages` splits what a shadow adds to
//! the frame thread by stage, with the raster worker and without it, on an idle
//! machine and beside busy threads. It also times text without shadows, with the
//! letter atlas starting large and starting as glyphon makes it.
//!
//! `text_shadow_limit_checkpoint` holds a fourth, a screen near the shadow
//! atlas's limit.
//!
//! Run all four: cargo test --release -p postretro-renderer --lib text_shadow_ \
//!        -- --ignored --nocapture --test-threads=1
//! Filter on `text_shadow_checkpoint::text_shadow_checkpoint` to run the
//! checkpoint alone.
//!
//! See: context/lib/rendering_pipeline.md §12

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use glyphon::{CacheKey, SubpixelBin, SwashCache};
use postretro_ui::UiTextShadow;
use postretro_ui::text::FontSystem;

use super::text::shape_span;
use super::text_prepare_gate_test::{Item, layer, text};
use super::text_shadow::Stage;
use super::tree::UiDrawData;
use super::{UiComposition, UiPass, UiPassTimestamps, UiText};
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip, try_init_gpu_with_features};
use crate::render::uploads::UploadQueue;

pub(super) const VIEWPORT: [u32; 2] = [3840, 2160];
pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const LETTERS: [&str; 4] = ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZabde", "0123456789"];
const LETTER_COUNT: u32 = 40;
/// 18 logical px at 4K's UI scale of 3, as is the shadow.
pub(super) const HUD_SIZE: f32 = 54.0;
/// The checkpoint's limit on each of CPU and GPU time.
const LIMIT_MS: f64 = 1.0;
const SIZE_NUDGE: f32 = 0.005;
pub(super) const SHADOW: UiTextShadow = UiTextShadow {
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
pub(super) struct Sample {
    encode: Duration,
    finish: Duration,
    submit: Duration,
    /// Mask passes and the UI pass, or submit until idle without timestamps.
    masks: Duration,
    ui: Duration,
}

impl Sample {
    pub(super) fn frame_thread(&self) -> Duration {
        self.encode + self.finish + self.submit
    }

    fn gpu(&self) -> Duration {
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

pub(super) struct Bench {
    pub(super) ctx: GpuCtx,
    /// Kept across frames, as the engine's is, so its staging buffers recycle.
    uploads: UploadQueue,
    timestamps: Option<Timestamps>,
    view: wgpu::TextureView,
    font_system: FontSystem,
    font_size: f32,
}

impl Bench {
    /// `None` when no adapter opens. GPU times need one with timestamps.
    pub(super) fn new(test: &str) -> Option<Self> {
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

    fn frame(&mut self, pass: &mut UiPass, shadow: Option<UiTextShadow>) -> Sample {
        let texts = self.unseen_letters(shadow);
        let (sample, built, _) = self.draw(pass, texts);
        let expected = if shadow.is_some() { LETTER_COUNT } else { 0 };
        assert_eq!(built, expected, "masks this frame");
        sample
    }

    /// One frame through the real encode: its cost, masks built, and text
    /// spans prepared.
    fn draw(&mut self, pass: &mut UiPass, texts: Vec<UiText>) -> (Sample, u32, u32) {
        let layers = [layer(texts.into_iter().map(Item::Text).collect())];
        self.draw_layers(pass, &layers)
    }

    pub(super) fn draw_layers(
        &mut self,
        pass: &mut UiPass,
        layers: &[UiDrawData],
    ) -> (Sample, u32, u32) {
        let white = pass.white_bind_group().clone();
        let images = super::UiImageRegistry::default();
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

    fn report_gpu(&self, on: &[Sample], off: &[Sample]) {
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
    fn verdict(&self, cpu: f64, gpu: f64) {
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

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |cores| cores.get())
}

/// Median of what `cost` gains from `off` to `on`.
fn median_added(on: &[Sample], off: &[Sample], cost: impl Fn(&Sample) -> Duration) -> f64 {
    let costs = |samples: &[Sample]| samples.iter().map(|s| ms(cost(s))).collect::<Vec<_>>();
    added(&costs(on), &costs(off))[1]
}

pub(super) fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1e3
}

/// `values` at the 10th, 50th and 90th percentiles.
pub(super) fn spread(mut values: Vec<f64>) -> [f64; 3] {
    values.sort_unstable_by(f64::total_cmp);
    [1, 5, 9].map(|tenth| values[values.len() * tenth / 10])
}

/// Median and spread of `on` less `off`, taken round by round.
fn added(on: &[f64], off: &[f64]) -> [f64; 3] {
    spread(on.iter().zip(off).map(|(on, off)| on - off).collect())
}

/// One line: each arm's median, then the median and spread of on minus off,
/// taken round by round.
fn report(what: &str, on: &[Sample], off: &[Sample], cost: impl Fn(&Sample) -> f64) {
    let costs = |samples: &[Sample]| samples.iter().map(&cost).collect::<Vec<_>>();
    let median = |samples: &[Sample]| spread(costs(samples))[1];
    let [low, added, high] = added(&costs(on), &costs(off));
    println!(
        "  {what:<38} on {:7.3} ms | off {:7.3} ms | ADDED {added:7.3} ms (p10 {low:.3}, p90 {high:.3})",
        median(on),
        median(off),
    );
}

#[test]
#[ignore = "measurement: prints the first-frame cost of 40 new shadowed letters at 4K"]
fn text_shadow_checkpoint() {
    let Some(mut bench) = Bench::new("text_shadow_checkpoint") else {
        return;
    };
    let (mut on, mut off) = (Vec::new(), Vec::new());
    let mut raster = Vec::new();
    let mut raster_cache = SwashCache::new();
    bench.letter_raster(&mut raster_cache);
    for _ in 0..PASSES {
        let mut pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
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
            }
        }
    }

    println!("  40 letters never drawn before, 3840x2160, 54 px");
    println!(
        "  samples: {} per arm, interleaved; masks built per frame: {LETTER_COUNT} on, 0 off",
        on.len()
    );
    report("CPU encode", &on, &off, |s| ms(s.encode));
    let [low, letters, high] = spread(raster);
    println!(
        "    rasterizing the letters on one thread {letters:7.3} ms (p10 {low:.3}, p90 {high:.3}), timed apart"
    );
    report("CPU encode + finish + submit", &on, &off, |s| {
        ms(s.frame_thread())
    });
    bench.report_gpu(&on, &off);
    bench.verdict(
        median_added(&on, &off, Sample::frame_thread),
        median_added(&on, &off, Sample::gpu),
    );
}

// ---- Scenarios beyond the checkpoint (the brief's finished-cost screens) ----

/// The widest style the limits allow, at 4K's UI scale of 3.
pub(super) const WIDEST: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 24.0,
    blur: 96.0,
    offset: [0.0, 0.0],
    strength: 4.0,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Screen {
    /// The 40-letter HUD screen.
    Hud40,
    /// 1,000 letters in 20 rows of 50, a long mission tracker.
    Tracker1000,
    /// 300 different letter-and-size pairs, so none shares a mask.
    Distinct300,
    /// 30 damage numbers drifting upward, five changing value each frame.
    Damage,
}

impl Screen {
    pub(super) fn texts(
        self,
        size_base: f32,
        step: u32,
        shadow: Option<UiTextShadow>,
    ) -> Vec<UiText> {
        let line = |content: String, x: f32, y: f32, size: f32| UiText {
            shadow,
            ..text(&content, [x, y], size)
        };
        let printable: Vec<char> = ('!'..='~').collect();
        match self {
            Screen::Hud40 => LETTERS
                .iter()
                .enumerate()
                .map(|(row, s)| line((*s).into(), 120.0, 120.0 + 90.0 * row as f32, size_base))
                .collect(),
            Screen::Tracker1000 => (0..20)
                .map(|row| {
                    let s: String = (0..50)
                        .map(|c| printable[(row * 50 + c) % printable.len()])
                        .collect();
                    line(s, 120.0, 60.0 + 100.0 * row as f32, size_base)
                })
                .collect(),
            Screen::Distinct300 => (0..6)
                .map(|row| {
                    let s: String = printable.iter().skip(row % 2 * 40).take(50).collect();
                    line(
                        s,
                        60.0,
                        100.0 + 300.0 * row as f32,
                        size_base + 4.0 * row as f32,
                    )
                })
                .collect(),
            Screen::Damage => (0..30u32)
                .map(|i| {
                    let value = if i < 5 {
                        100 + (step * 7 + i * 13) % 900
                    } else {
                        100 + i * 29
                    };
                    let x = 200.0 + 340.0 * (i % 10) as f32;
                    let y = 1500.0 - 400.0 * (i / 10) as f32 - (step % 60) as f32 * 3.25;
                    line(value.to_string(), x, y, size_base)
                })
                .collect(),
        }
    }
}

fn line_out(bench: &Bench, name: &str, on: &[Sample], off: &[Sample], built: &[u32]) {
    let mut built = built.to_vec();
    built.sort_unstable();
    println!(
        "== {name}: {} samples per arm, masks built per frame {}..{}",
        on.len(),
        built[0],
        built[built.len() - 1]
    );
    report(
        "CPU encode+finish+submit",
        on,
        off,
        |s| ms(s.frame_thread()),
    );
    bench.report_gpu(on, off);
}

#[test]
#[ignore = "measurement: finished-screen shadow costs, on against off"]
fn text_shadow_scenarios() {
    let Some(mut bench) = Bench::new("text_shadow_scenarios") else {
        return;
    };
    let mut verdict = (0.0, 0.0);
    // First frame: every letter new.
    let first = [
        ("first frame, 40 letters, default", Screen::Hud40, SHADOW),
        (
            "first frame, 1000 letters, default",
            Screen::Tracker1000,
            SHADOW,
        ),
        (
            "first frame, 300 distinct, default",
            Screen::Distinct300,
            SHADOW,
        ),
        (
            "first frame, 300 distinct, widest",
            Screen::Distinct300,
            WIDEST,
        ),
    ];
    for (name, screen, style) in first {
        let (mut on, mut off, mut built) = (Vec::new(), Vec::new(), Vec::new());
        let mut size = HUD_SIZE;
        // A screen of 300 distinct letters fills the atlas in a few frames, so
        // each of its samples takes a fresh pass, warmed by the 40-letter screen.
        let fresh = matches!(screen, Screen::Distinct300);
        let (passes, rounds, warmup) = if fresh {
            (30, 1, 0)
        } else {
            (PASSES, WARMUP_ROUNDS + 5, WARMUP_ROUNDS)
        };
        for index in 0..passes {
            let mut pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
            for round in 0..rounds {
                let mut arm = |bench: &mut Bench, shadow: Option<UiTextShadow>| {
                    size += SIZE_NUDGE;
                    if fresh {
                        pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
                        size += SIZE_NUDGE;
                        bench.draw(&mut pass, Screen::Hud40.texts(size + 40.0, 0, shadow));
                    }
                    bench.draw(&mut pass, screen.texts(size, 0, shadow))
                };
                let (a, b) = if (round + index) % 2 == 0 {
                    let a = arm(&mut bench, Some(style));
                    (a, arm(&mut bench, None))
                } else {
                    let b = arm(&mut bench, None);
                    (arm(&mut bench, Some(style)), b)
                };
                if round >= warmup {
                    on.push(a.0);
                    built.push(a.1);
                    off.push(b.0);
                }
            }
        }
        line_out(&bench, name, &on, &off, &built);
        if screen == Screen::Hud40 {
            verdict = (
                median_added(&on, &off, Sample::frame_thread),
                median_added(&on, &off, Sample::gpu),
            );
        }
    }

    // Settled and moving screens: one pass per arm, so each keeps its cache.
    let running = [
        ("settled, 40 letters", Screen::Hud40, false),
        ("settled, 1000 letters", Screen::Tracker1000, false),
        ("damage numbers moving", Screen::Damage, true),
    ];
    for (name, screen, moves) in running {
        let mut with = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
        let mut without = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
        let (mut on, mut off, mut built, mut spans) = (Vec::new(), Vec::new(), Vec::new(), 0u32);
        for frame in 0..320u32 {
            let step = if moves { frame } else { 0 };
            let a = bench.draw(&mut with, screen.texts(HUD_SIZE, step, Some(SHADOW)));
            let b = bench.draw(&mut without, screen.texts(HUD_SIZE, step, None));
            if frame >= 20 {
                on.push(a.0);
                off.push(b.0);
                built.push(a.1);
                spans += a.2;
            }
        }
        line_out(&bench, name, &on, &off, &built);
        println!(
            "  text spans prepared per frame          {:.2}",
            f64::from(spans) / on.len() as f64
        );
    }
    bench.verdict(verdict.0, verdict.1);
}

// ---- Where the frame thread's time goes, with and without the worker ----

/// One frame by stage, in ms of the frame thread's wall time.
struct StagedFrame {
    total: f64,
    gpu: f64,
    stages: Vec<f64>,
    worker_busy: f64,
    by_worker: usize,
    by_frame: usize,
}

const STAGES: [(&str, Stage); 7] = [
    ("shape", Stage::Shape),
    ("gather and hand over", Stage::Gather),
    ("glyphon prepare", Stage::Prepare),
    ("join: letters drawn here", Stage::Join),
    ("place: atlas and instances", Stage::Place),
    ("pages: copy coverage", Stage::Pages),
    ("record passes and uploads", Stage::Record),
];
/// The parts of a frame outside the probe's reach.
const REST: [&str; 3] = ["rest of encode", "finish", "submit"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Arm {
    NoShadow,
    Worker,
    NoWorker,
}

impl Bench {
    /// `screen` on its first frame, every letter new, once the raster worker
    /// has parked as it does between frames.
    fn staged_first_frame(&mut self, screen: Screen, arm: Arm) -> StagedFrame {
        let shadow = (arm != Arm::NoShadow).then_some(SHADOW);
        let mut pass = UiPass::new(&self.ctx.device, &self.ctx.queue, FORMAT);
        pass.text_for_test()
            .shadows_for_test()
            .use_worker_for_test(arm == Arm::Worker);
        // Warm the pipelines, the retained buffers and the worker's fonts.
        for _ in 0..2 {
            self.font_size += SIZE_NUDGE;
            self.draw(
                &mut pass,
                Screen::Hud40.texts(self.font_size + 40.0, 0, shadow),
            );
        }
        if arm == Arm::Worker {
            let shadows = pass.text_for_test().shadows_for_test();
            shadows.wait_until_worker_idle_for_test();
        }
        std::thread::sleep(Duration::from_millis(5));

        self.font_size += SIZE_NUDGE;
        let texts = screen.texts(self.font_size, 0, shadow);
        let (sample, _, _) = self.draw(&mut pass, texts);
        let shadows = pass.text_for_test().shadows_for_test();
        if arm == Arm::Worker {
            shadows.wait_until_worker_idle_for_test();
        }
        let mut stages = STAGES
            .map(|(_, stage)| ms(shadows.probe.spent(stage)))
            .to_vec();
        let rest = ms(sample.encode) - stages.iter().sum::<f64>();
        stages.extend([rest, ms(sample.finish), ms(sample.submit)]);
        let tally = shadows.tally_for_test();
        StagedFrame {
            total: ms(sample.frame_thread()),
            gpu: ms(sample.gpu()),
            stages,
            worker_busy: ms(tally.worker_busy()),
            by_worker: tally.by_worker,
            by_frame: tally.by_frame,
        }
    }

    /// Prints the table and returns the median CPU and GPU time a shadow adds
    /// with the worker.
    fn report_stages(&mut self, name: &str, screen: Screen, rounds: usize) -> (f64, f64) {
        const ARMS: [Arm; 3] = [Arm::NoShadow, Arm::Worker, Arm::NoWorker];
        let mut frames: [Vec<StagedFrame>; 3] = Default::default();
        for round in 0..rounds {
            // Rotate which arm goes first.
            for turn in 0..ARMS.len() {
                let arm = (round + turn) % ARMS.len();
                frames[arm].push(self.staged_first_frame(screen, ARMS[arm]));
            }
        }
        let [plain, worker, inline] = &frames;
        let column = |frames: &[StagedFrame], cost: &dyn Fn(&StagedFrame) -> f64| {
            let costs = |frames: &[StagedFrame]| frames.iter().map(cost).collect::<Vec<_>>();
            added(&costs(frames), &costs(plain))
        };
        println!("== {name}: {rounds} samples per arm");
        println!("  {:<44}{:<28}WITHOUT IT", "", "WITH THE WORKER");
        let row = |what: &str, cost: &dyn Fn(&StagedFrame) -> f64| {
            let cell = |[low, mid, high]: [f64; 3]| format!("{mid:7.3} ({low:.3} to {high:.3})");
            println!(
                "  {what:<44}{:<28}{}",
                cell(column(worker, cost)),
                cell(column(inline, cost))
            );
        };
        row("FRAME THREAD, TIME ADDED (limit 1 ms)", &|f| f.total);
        let labels = STAGES.iter().map(|(label, _)| label).chain(&REST);
        for (index, label) in labels.enumerate() {
            row(&format!("  {label}"), &|f| f.stages[index]);
        }
        row("GPU TIME ADDED (limit 1 ms)", &|f| f.gpu);
        let median = |cost: &dyn Fn(&StagedFrame) -> f64| spread(worker.iter().map(cost).collect());
        let [low, busy, high] = median(&|f| f.worker_busy);
        println!("  worker thread, busy: {busy:.3} ms ({low:.3} to {high:.3})");
        println!(
            "  letters drawn by the worker {}, by the frame thread {}; without it {}",
            median(&|f| f.by_worker as f64)[1],
            median(&|f| f.by_frame as f64)[1],
            inline[0].by_frame,
        );
        let median_added = |cost: &dyn Fn(&StagedFrame) -> f64| column(worker, cost)[1];
        (median_added(&|f| f.total), median_added(&|f| f.gpu))
    }

    /// `screen` without shadows on its first frame, in a pass whose letter
    /// atlas holds next to nothing. Returns the frame thread's time, and
    /// glyphon's share of it.
    fn first_text_frame(&mut self, screen: Screen, small_atlas: bool) -> [f64; 2] {
        let mut pass = UiPass::new(&self.ctx.device, &self.ctx.queue, FORMAT);
        if small_atlas {
            pass.text_for_test().start_letter_atlas_small_for_test(
                &self.ctx.device,
                &self.ctx.queue,
                FORMAT,
            );
        }
        // Warm the pipelines and buffers on one letter.
        for _ in 0..2 {
            self.font_size += SIZE_NUDGE;
            self.draw(&mut pass, vec![text("A", [120.0, 120.0], self.font_size)]);
        }
        std::thread::sleep(Duration::from_millis(5));
        self.font_size += SIZE_NUDGE;
        let texts = screen.texts(self.font_size, 0, None);
        let (sample, _, _) = self.draw(&mut pass, texts);
        let shadows = pass.text_for_test().shadows_for_test();
        [
            ms(sample.frame_thread()),
            ms(shadows.probe.spent(Stage::Prepare)),
        ]
    }

    fn report_first_text(&mut self, name: &str, screen: Screen, rounds: usize) {
        let (mut small, mut large) = (Vec::new(), Vec::new());
        for round in 0..rounds {
            let small_first = round % 2 == 0;
            for small_atlas in [small_first, !small_first] {
                let frame = self.first_text_frame(screen, small_atlas);
                if small_atlas { &mut small } else { &mut large }.push(frame);
            }
        }
        println!("== {name}, no shadow, idle machine: {rounds} samples per arm");
        println!("  {:<44}{:<28}ATLAS STARTS LARGE", "", "ATLAS STARTS SMALL");
        for (index, label) in ["frame thread, whole text frame", "  glyphon prepare"]
            .into_iter()
            .enumerate()
        {
            let cell = |frames: &[[f64; 2]]| {
                let [low, mid, high] = spread(frames.iter().map(|f| f[index]).collect());
                format!("{mid:7.3} ({low:.3} to {high:.3})")
            };
            println!("  {label:<44}{:<28}{}", cell(&small), cell(&large));
        }
    }
}

/// Run `body` beside `count` threads that never yield.
fn beside_busy_threads(count: usize, body: impl FnOnce()) {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..count {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        body();
        stop.store(true, Ordering::Relaxed);
    });
}

#[test]
#[ignore = "measurement: the frame thread's shadow cost by stage, with and without the raster worker"]
fn text_shadow_stages() {
    let Some(mut bench) = Bench::new("text_shadow_stages") else {
        return;
    };
    println!("  ms added over the same screen without shadows, unless a table says otherwise");
    println!(
        "  median (p10 to p90); a first frame of letters never drawn before; the worker parks"
    );
    println!("  between frames; time is wall time, so beside busy threads it includes preemption");
    let screens = [
        ("40 letters", Screen::Hud40, 40),
        ("300 distinct letters", Screen::Distinct300, 30),
    ];
    let mut verdict = (0.0, 0.0);
    for (name, screen, rounds) in screens {
        let idle = bench.report_stages(&format!("{name}, idle machine"), screen, rounds);
        if screen == Screen::Hud40 {
            verdict = idle;
        }
        let busy = cores() - 1;
        beside_busy_threads(busy, || {
            bench.report_stages(&format!("{name}, {busy} busy threads"), screen, rounds);
        });
        bench.report_first_text(name, screen, rounds);
    }
    bench.verdict(verdict.0, verdict.1);
}
