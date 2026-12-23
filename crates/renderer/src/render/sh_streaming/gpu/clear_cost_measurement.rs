//! Measurement helper: the cost of zeroing an eviction cohort's probe-word
//! spans on the GPU, three ways. (a) `clear_buffer` per span; (b) zero bytes
//! staged per span (`StagedUploads::write_buffer_fill`) and one
//! `copy_buffer_to_buffer` each, the path before span fills; (c) the span
//! fill an eviction zeroes with now (`StagedUploads::write_span_fill`): the
//! span list staged and copied into the list buffer, then one compute
//! dispatch per list. Checks each zeroes exactly its spans, then prints
//! per-command GPU and encoding CPU cost. GPU time comes from timestamp
//! queries when the adapter has them, otherwise from the wall time of submit
//! plus `poll(Wait)` less an empty submit's.
//!
//! Then the shapes that set the fill's landing charge (`fill_charge`) and
//! split (`SPAN_FILL_MAX_WORDS`): one-word spans, long runs at several
//! splits, one small batch of 1–256 spans per submit as one fill or three,
//! and 256 small fills in one encoder, each against a copy per span.
//!
//! Run: POSTRETRO_REQUIRE_GPU=1 cargo test --release -p postretro-renderer \
//!        --features dev-tools --lib sh_eviction_clear_cost \
//!        -- --ignored --nocapture --test-threads=1
//!
//! Spans are synthetic, shaped like the burst route's cohort: 31,000 runs of
//! 4–31 words (about 543k words) with 1–64 untouched words between them, in
//! one storage buffer with the SH indirection buffers' usages. Each submit
//! waits for the GPU, so it idles between runs at a low clock: figures are
//! upper bounds, read as a ratio between the two forms.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency), §12

use std::time::{Duration, Instant};

use crate::render::gpu_create::GpuCreate;
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip, try_init_gpu_with_features};
use crate::render::uploads::span_fill::{FillSpans, SPAN_FILL_MAX_WORDS, SpanFill, SpanFillKernel};
use crate::render::uploads::staged_uploads::StagedUploads;
use crate::render::uploads::staging_pool::StagingPool;
use crate::render::{GpuBuffer, GpuDevice};

const SPANS: usize = 31_000;
const SPAN_WORDS: std::ops::RangeInclusive<u64> = 4..=31;
const GAP_WORDS: std::ops::RangeInclusive<u64> = 1..=64;
const WARMUP: usize = 3;
const RUNS: usize = 15;
const WORD: u64 = 4;
const FILLED: u32 = 0xA5A5_A5A5;

/// `(byte offset, byte size)` per span, ascending and disjoint, and the
/// buffer size that holds them with a trailing gap.
fn cohort_spans() -> (Vec<(u64, u64)>, u64) {
    spans_of(SPANS, SPAN_WORDS, GAP_WORDS)
}

/// `count` spans of `words` words each, `gap` words apart, from a fixed LCG.
fn spans_of(
    count: usize,
    words: std::ops::RangeInclusive<u64>,
    gap: std::ops::RangeInclusive<u64>,
) -> (Vec<(u64, u64)>, u64) {
    // A fixed LCG: the same spans on every machine.
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut draw = |range: &std::ops::RangeInclusive<u64>| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        range.start() + (state >> 33) % (range.end() - range.start() + 1)
    };
    let mut spans = Vec::with_capacity(count);
    let mut word = draw(&gap);
    for _ in 0..count {
        let len = draw(&words);
        spans.push((word * WORD, len * WORD));
        word += len + draw(&gap);
    }
    (spans, word * WORD)
}

#[derive(Clone, Copy)]
enum Form {
    ClearBuffer,
    StagedZeros,
    /// The span fill, its runs split at `max_words` and its spans cut into
    /// fills of `batch` spans each (`usize::MAX`: as many as a list holds).
    SpanFill {
        max_words: u32,
        batch: usize,
    },
}

impl Form {
    fn label(self) -> String {
        match self {
            Self::ClearBuffer => "clear_buffer".to_owned(),
            Self::StagedZeros => "staged_zero_copies".to_owned(),
            Self::SpanFill { max_words, batch } if batch == usize::MAX => {
                format!("span_fill(split {max_words})")
            }
            Self::SpanFill { max_words, batch } => {
                format!("span_fill(split {max_words}, one fill per {batch} spans)")
            }
        }
    }

    const FILL: Form = Form::SpanFill {
        max_words: SPAN_FILL_MAX_WORDS,
        batch: usize::MAX,
    };
}

/// One run's CPU phases and GPU time.
#[derive(Clone, Copy, Default)]
struct Sample {
    /// (b) only: zero bytes staged per span.
    stage: Duration,
    /// Commands recorded: (a) every `clear_buffer`; (b) the staging map,
    /// copy and unmap, and every copy recorded.
    record: Duration,
    finish: Duration,
    /// Submit until `poll(Wait)` returns.
    submit_to_idle: Duration,
    /// Between the bracketing timestamps, when the adapter has them.
    gpu: Option<Duration>,
}

struct Timestamps {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    ns_per_tick: f64,
}

impl Timestamps {
    fn new(ctx: &GpuCtx) -> Self {
        let set = ctx.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("SH clear-cost timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let resolve = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SH clear-cost timestamp resolve"),
            size: 16,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SH clear-cost timestamp readback"),
            size: 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            set,
            resolve,
            readback,
            ns_per_tick: f64::from(ctx.queue.get_timestamp_period()),
        }
    }

    fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.write_timestamp(&self.set, 1);
        encoder.resolve_query_set(&self.set, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, 16);
    }

    /// After the submit's `poll(Wait)`.
    fn read(&self, device: &GpuDevice) -> Duration {
        let bytes = map_read(device, &self.readback);
        let begin = u64::from_le_bytes(bytes[0..8].try_into().expect("8 bytes"));
        let end = u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"));
        let ticks = end.saturating_sub(begin);
        Duration::from_nanos((ticks as f64 * self.ns_per_tick) as u64)
    }
}

fn map_read(device: &GpuDevice, buffer: &wgpu::Buffer) -> Vec<u8> {
    let (send, receive) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).expect("map callback receiver lives");
        });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll after map");
    receive
        .recv()
        .expect("map callback ran")
        .expect("readback maps");
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("mapped readback")
        .to_vec();
    buffer.unmap();
    bytes
}

struct Rig {
    ctx: GpuCtx,
    target: GpuBuffer,
    spans: Vec<(u64, u64)>,
    pool: StagingPool,
    scratch: Vec<u8>,
    timestamps: Option<Timestamps>,
    fill: SpanFill,
}

impl Rig {
    fn encoder(&self, label: &str) -> wgpu::CommandEncoder {
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(label) });
        if let Some(timestamps) = &self.timestamps {
            encoder.write_timestamp(&timestamps.set, 0);
        }
        encoder
    }

    fn run(&mut self, form: Form) -> Sample {
        let mut sample = Sample::default();
        let mut encoder = self.encoder(&form.label());
        let mut recorded = None;
        match form {
            Form::ClearBuffer => {
                let start = Instant::now();
                for &(offset, size) in &self.spans {
                    encoder.clear_buffer(&self.target, offset, Some(size));
                }
                sample.record = start.elapsed();
            }
            Form::StagedZeros => {
                let start = Instant::now();
                let mut uploads = StagedUploads::from_scratch(std::mem::take(&mut self.scratch), 0);
                for &(offset, size) in &self.spans {
                    uploads
                        .write_buffer_fill(&self.target, offset, &[0; 4], (size / WORD) as usize)
                        .expect("aligned span inside the target");
                }
                sample.stage = start.elapsed();
                let start = Instant::now();
                recorded = Some(uploads.record(&mut self.pool, &self.ctx.device, &mut encoder));
                sample.record = start.elapsed();
            }
            Form::SpanFill { max_words, batch } => {
                let start = Instant::now();
                let mut uploads = StagedUploads::from_scratch(std::mem::take(&mut self.scratch), 0);
                let mut fills = FillSpans::default();
                for group in self.spans.chunks(batch.min(self.spans.len()).max(1)) {
                    fills.clear();
                    for &(offset, size) in group {
                        fills.push_split((offset / WORD) as u32, (size / WORD) as u32, max_words);
                    }
                    uploads
                        .write_span_fill(&self.target, &self.fill, 0, &fills)
                        .expect("spans inside the target");
                }
                sample.stage = start.elapsed();
                let start = Instant::now();
                recorded = Some(uploads.record(&mut self.pool, &self.ctx.device, &mut encoder));
                sample.record = start.elapsed();
            }
        }
        if let Some(timestamps) = &self.timestamps {
            timestamps.end(&mut encoder);
        }
        let start = Instant::now();
        let commands = encoder.finish();
        sample.finish = start.elapsed();
        let start = Instant::now();
        self.ctx.queue.submit([commands]);
        self.ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll after submit");
        sample.submit_to_idle = start.elapsed();
        if let Some(recorded) = recorded {
            self.scratch = recorded.finish(&self.pool);
        }
        sample.gpu = self
            .timestamps
            .as_ref()
            .map(|timestamps| timestamps.read(&self.ctx.device));
        sample
    }

    /// Submit plus `poll(Wait)` of an encoder with nothing but its
    /// timestamps: what every run pays whatever it records.
    fn empty_submit(&self) -> Duration {
        let mut encoder = self.encoder("SH clear-cost empty");
        if let Some(timestamps) = &self.timestamps {
            timestamps.end(&mut encoder);
        }
        let commands = encoder.finish();
        let start = Instant::now();
        self.ctx.queue.submit([commands]);
        self.ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll after submit");
        start.elapsed()
    }

    /// Fill the target, zero the spans by `form`, and check that exactly
    /// the spans read zero.
    fn check(&mut self, form: Form) {
        let words = vec![FILLED; (self.target.size() / WORD) as usize];
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.ctx.queue.write_buffer(&self.target, 0, &bytes);
        self.run(form);
        let readback = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SH clear-cost check readback"),
            size: self.target.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(&self.target, 0, &readback, 0, self.target.size());
        self.ctx.queue.submit([encoder.finish()]);
        let read = map_read(&self.ctx.device, &readback);
        let mut expected = bytes;
        for &(offset, size) in &self.spans {
            expected[offset as usize..(offset + size) as usize].fill(0);
        }
        assert!(
            read == expected,
            "{} zeroed other than exactly its spans",
            form.label()
        );
    }

    /// Median samples of each form, run interleaved, and the empty submit's
    /// median.
    fn measure(&mut self, forms: &[Form]) -> (Vec<Vec<Sample>>, Duration) {
        for &form in forms {
            self.check(form);
        }
        for _ in 0..WARMUP {
            for &form in forms {
                self.run(form);
            }
            self.empty_submit();
        }
        let mut samples = vec![Vec::new(); forms.len()];
        let mut empty = Vec::new();
        for _ in 0..RUNS {
            for (form, samples) in forms.iter().zip(&mut samples) {
                samples.push(self.run(*form));
            }
            empty.push(self.empty_submit());
        }
        (samples, median(empty))
    }
}

/// A named span layout (spans, buffer bytes) and the forms measured on it.
type Shape = (String, (Vec<(u64, u64)>, u64), Vec<Form>);

/// A form's medians: GPU time, and encoding CPU (stage + record + finish).
struct Medians {
    gpu: Duration,
    wall: Duration,
    wall_min: Duration,
    stage: Duration,
    record: Duration,
    finish: Duration,
}

impl Medians {
    fn of(samples: &[Sample], empty: Duration, has_timestamps: bool) -> Self {
        let pick = |field: fn(&Sample) -> Duration| median(samples.iter().map(field).collect());
        let wall = pick(|sample| sample.submit_to_idle);
        Self {
            gpu: if has_timestamps {
                pick(|sample| sample.gpu.unwrap_or_default())
            } else {
                wall.saturating_sub(empty)
            },
            wall,
            wall_min: samples
                .iter()
                .map(|sample| sample.submit_to_idle)
                .min()
                .unwrap_or_default(),
            stage: pick(|sample| sample.stage),
            record: pick(|sample| sample.record),
            finish: pick(|sample| sample.finish),
        }
    }

    fn encode(&self) -> Duration {
        self.stage + self.record + self.finish
    }
}

fn median(mut values: Vec<Duration>) -> Duration {
    values.sort_unstable();
    values[values.len() / 2]
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1e3
}

fn per_command_ns(duration: Duration, commands: usize) -> f64 {
    duration.as_secs_f64() * 1e9 / commands as f64
}

#[test]
#[ignore = "measurement: prints the GPU cost of clear_buffer against staged zero copies"]
fn sh_eviction_clear_cost() {
    let name = "sh_eviction_clear_cost";
    let timed = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let (ctx, has_timestamps) = match try_init_gpu_with_features(timed) {
        Some(ctx) => (ctx, true),
        None => match gpu_or_skip(name) {
            Some(ctx) => (ctx, false),
            None => return,
        },
    };
    let (spans, size) = cohort_spans();
    let words: u64 = spans.iter().map(|&(_, size)| size / WORD).sum();
    // The SH word buffers' usages (`gpu/setup.rs`): `clear_buffer` needs
    // COPY_DST, which they carry, and 4-byte offsets and sizes, which a
    // word span always has.
    let target = ctx.device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("SH clear-cost words"),
        size,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let mut rig = Rig {
        timestamps: has_timestamps.then(|| Timestamps::new(&ctx)),
        fill: SpanFill::new(&ctx.device, &SpanFillKernel::new(&ctx.device)),
        target,
        pool: StagingPool::new(&ctx.device),
        ctx,
        spans,
        scratch: Vec::new(),
    };
    println!(
        "[SH clear cost] spans={SPANS} words={words} buffer_bytes={size} timing={}",
        if has_timestamps {
            "timestamp queries"
        } else {
            "wall time of submit + poll(Wait), less an empty submit's"
        }
    );
    let forms = [Form::ClearBuffer, Form::StagedZeros, Form::FILL];
    let (samples, empty) = rig.measure(&forms);
    println!(
        "[SH clear cost] empty submit + poll(Wait) median {:.3} ms",
        ms(empty)
    );
    let mut copy_ns = 0.0;
    for (form, samples) in forms.into_iter().zip(samples) {
        let m = Medians::of(&samples, empty, has_timestamps);
        let per_span = per_command_ns(m.gpu, SPANS);
        if matches!(form, Form::StagedZeros) {
            copy_ns = per_span;
        }
        println!(
            "[SH clear cost] {}: gpu median {:.3} ms ({:.1} ns/span); submit+wait median {:.3} \
             min {:.3} ms; encode cpu {:.3} ms ({:.1} ns/span) = stage {:.3} + record {:.3} \
             + finish {:.3}",
            form.label(),
            ms(m.gpu),
            per_span,
            ms(m.wall),
            ms(m.wall_min),
            ms(m.encode()),
            per_command_ns(m.encode(), SPANS),
            ms(m.stage),
            ms(m.record),
            ms(m.finish),
        );
        if matches!(form, Form::SpanFill { .. }) && copy_ns > 0.0 {
            println!(
                "[SH clear cost] span_fill: {:.0} copy equivalents for {SPANS} spans, {words} \
                 words ({:.4} copies a span, {:.5} a word)",
                ms(m.gpu) * 1e6 / copy_ns,
                ms(m.gpu) * 1e6 / copy_ns / SPANS as f64,
                ms(m.gpu) * 1e6 / copy_ns / words as f64,
            );
        }
    }

    // The fill's charge and split: one-word spans (per-span cost), long runs
    // at several splits (per-word cost), and small batches against copies.
    let mut shapes: Vec<Shape> = vec![
        (
            "one-word spans".to_owned(),
            spans_of(SPANS, 1..=1, GAP_WORDS),
            vec![Form::StagedZeros, Form::FILL],
        ),
        (
            "long runs (2,000 x 256 words)".to_owned(),
            spans_of(2_000, 256..=256, GAP_WORDS),
            vec![
                Form::StagedZeros,
                Form::SpanFill {
                    max_words: 16,
                    batch: usize::MAX,
                },
                Form::SpanFill {
                    max_words: 64,
                    batch: usize::MAX,
                },
                Form::SpanFill {
                    max_words: 256,
                    batch: usize::MAX,
                },
            ],
        ),
    ];
    // Small batches: one batch of `spans` spans per submit, as one fill and
    // as three (compose, sampled, row pairs), against a copy per span.
    for count in [1usize, 4, 16, 64, 256] {
        shapes.push((
            format!("one small batch ({count} spans)"),
            spans_of(count, SPAN_WORDS, GAP_WORDS),
            vec![
                Form::StagedZeros,
                Form::FILL,
                Form::SpanFill {
                    max_words: SPAN_FILL_MAX_WORDS,
                    batch: count.div_ceil(3),
                },
            ],
        ));
    }
    // 256 small fills of 4 spans in one encoder: consecutive fills record
    // as one pass.
    shapes.push((
        "256 fills of 4 spans, one encoder".to_owned(),
        spans_of(256 * 4, SPAN_WORDS, GAP_WORDS),
        vec![
            Form::StagedZeros,
            Form::SpanFill {
                max_words: SPAN_FILL_MAX_WORDS,
                batch: 4,
            },
        ],
    ));
    for (name, (spans, size), forms) in shapes {
        let words: u64 = spans.iter().map(|&(_, size)| size / WORD).sum();
        let count = spans.len();
        rig.target = rig.ctx.device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("SH clear-cost words"),
            size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        rig.spans = spans;
        let (samples, empty) = rig.measure(&forms);
        println!("[SH clear cost] {name}: spans={count} words={words}");
        let mut copy_ns = 0.0;
        for (form, samples) in forms.into_iter().zip(samples) {
            let m = Medians::of(&samples, empty, has_timestamps);
            let per_span = per_command_ns(m.gpu, count);
            if matches!(form, Form::StagedZeros) {
                copy_ns = per_span;
            }
            println!(
                "[SH clear cost]   {}: gpu median {:.3} ms ({:.1} ns/span, {:.2} ns/word, \
                 {:.0} copy equivalents); encode cpu {:.3} ms",
                form.label(),
                ms(m.gpu),
                per_span,
                ms(m.gpu) * 1e6 / words as f64,
                if copy_ns > 0.0 {
                    ms(m.gpu) * 1e6 / copy_ns
                } else {
                    0.0
                },
                ms(m.encode()),
            );
        }
    }
}
