//! Measurement helper: what 40 letters no glyph atlas has seen add to their first
//! frame when they carry the default shadow, at 3840x2160 and 4K HUD size.
//! Drives the real `UiPass::encode`, shadow on and shadow off, interleaved.
//! Every frame nudges the font size, so neither glyphon nor the shadow atlas
//! has seen a letter; a fresh pass every few rounds keeps the shadow atlas
//! from filling, and warms its pipelines before it is sampled. Shaping is not
//! new: a word's shaped run does not depend on its size, so after its first
//! frame it comes from the font system's cache, as it does after layout.
//!
//! `rig` times a frame. `scenarios` and `stages` hold two more measurements,
//! and `text_shadow_limit_checkpoint` a fourth, a screen near the shadow
//! atlas's limit.
//!
//! Run all four: cargo test --release -p postretro-renderer --lib text_shadow_ \
//!        -- --ignored --nocapture --test-threads=1
//! Filter on `text_shadow_checkpoint::text_shadow_checkpoint` to run the
//! checkpoint alone.
//!
//! See: context/lib/rendering_pipeline.md §12

mod rig;
mod scenarios;
mod stages;

use glyphon::SwashCache;
use postretro_ui::UiTextShadow;

use self::rig::{median_added, report};
use super::UiPass;

pub(super) use self::rig::{Bench, FORMAT, Sample, ms, spread};

pub(super) const VIEWPORT: [u32; 2] = [3840, 2160];
const LETTER_COUNT: u32 = 40;
const SIZE_NUDGE: f32 = 0.005;
/// The default style at 4K's UI scale of 3.
pub(super) const SHADOW: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 3.0,
    blur: 12.0,
    offset: [0.0, 0.0],
    strength: 1.6,
};

/// The widest style the limits allow, at 4K's UI scale of 3.
pub(super) const WIDEST: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 24.0,
    blur: 96.0,
    offset: [0.0, 0.0],
    strength: 4.0,
};

const PASSES: usize = 6;
const WARMUP_ROUNDS: usize = 3;
const ROUNDS_PER_PASS: usize = 10;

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
