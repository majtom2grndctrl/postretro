//! Measurement helper: what 40 letters no cache has seen add to their first
//! frame when they carry the default shadow, at 3840x2160 and 4K HUD size.
//! Drives the real `UiPass::encode`, shadow on and shadow off, interleaved.
//! Every frame nudges the font size, so neither glyphon nor the shadow atlas
//! has seen a letter; a fresh pass every few rounds keeps the shadow atlas
//! from filling, and warms its pipelines before it is sampled.
//!
//! `rig` times a frame, and `screens` holds what it draws. `scenarios` and
//! `stages` hold two more measurements, and `text_shadow_limit_checkpoint` a
//! fourth, a screen near the shadow atlas's limit.
//!
//! Run all four: cargo test --release -p postretro-renderer --lib text_shadow_ \
//!        -- --ignored --nocapture --test-threads=1
//! Filter on `text_shadow_checkpoint::text_shadow_checkpoint` to run the
//! checkpoint alone.
//!
//! See: context/lib/rendering_pipeline.md §12

mod rig;
mod scenarios;
mod screens;
mod stages;

use glyphon::SwashCache;

use self::rig::{median_added, report};
use self::screens::LETTER_COUNT;
use super::UiPass;

pub(super) use self::rig::{Bench, FORMAT, Sample, ms, spread};
pub(super) use self::screens::{HUD_SIZE, SHADOW, Screen, VIEWPORT, WIDEST};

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
