// GPU proofs of a lightmap drain on what the running level's left of the frame: no landing after its one, no pair on a spent clock, no layer zeroed past its share.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::time::Duration;

use postretro_level_loader::{DrainBounds, LightmapLeft};
use postretro_render_cpu::streaming_gpu_limits::streaming_gpu_limits;

use super::super::{LIGHTMAP_DRAIN_TIME_BUDGET, lightmap_drain_limits};
use super::growth_spread::{ask_for_growth, full_pool};
use super::stream_landing::hold_thread;
use super::*;
use crate::render::uploads::stream_landing::LandingPolicy;

/// Everything of the frame left.
fn whole() -> LightmapLeft {
    let limits = streaming_gpu_limits();
    LightmapLeft {
        time: LIGHTMAP_DRAIN_TIME_BUDGET,
        lands: true,
        repack_copies: limits.repack_copies_per_drain,
        growth_layers: PerPool::both(limits.growth_layers_per_drain),
    }
}

fn on(left: LightmapLeft, batch: LightmapDrainBatch) -> LightmapDrainBatch {
    LightmapDrainBatch {
        bounds: DrainBounds::Left(left),
        ..batch
    }
}

// One drain's requests land a frame, both loads' together: after the running
// level's landing this drain lands none, and its own the frame after.
#[test]
fn a_drain_after_the_frames_one_landing_lands_none() {
    let Some(mut stream) = Stream::new(
        "a_drain_after_the_frames_one_landing_lands_none",
        &[(256, 256); 4],
        1,
    ) else {
        return;
    };
    let thread = hold_thread(&mut stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    stream.drain(stream.reset((0..4).map(mandatory).collect(), stream.pairs(&[0])));
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[1])));
    thread.wait_idle();
    let spent = LightmapLeft {
        lands: false,
        ..whole()
    };
    let outcome = stream.drain(on(spent, stream.empty()));
    assert!(outcome.installed.is_empty());
    assert!(!stream.state.drain_work().landed);
    assert_eq!(stream.drain(on(whole(), stream.empty())).installed, vec![0]);
    assert!(stream.state.drain_work().landed);
}

// With no time left it places nothing: its pairs come back owned and cut, and
// its targets apply.
#[test]
fn a_drain_on_a_spent_clock_places_no_pair() {
    let Some(mut stream) = Stream::new(
        "a_drain_on_a_spent_clock_places_no_pair",
        &[(256, 256); 4],
        1,
    ) else {
        return;
    };
    stream.state.set_drain_limits(Some(lightmap_drain_limits()));
    let spent = LightmapLeft {
        time: Duration::ZERO,
        ..whole()
    };
    let batch = stream.reset((0..4).map(mandatory).collect(), stream.pairs(&[0, 1]));
    let outcome = stream.drain(on(spent, batch));
    assert!(outcome.installed.is_empty() && outcome.placed.is_empty());
    assert_eq!((outcome.cut.len(), outcome.deferred.len()), (2, 2));
    assert_eq!(outcome.target_units_applied, 4);
    let outcome = stream.drain(on(whole(), stream.delta(vec![], vec![], outcome.deferred)));
    assert_eq!(outcome.installed.len(), 2);
}

// The layers a growth zeroes come out of the frame's too: with none left the
// generation is not even asked for, and it goes on once some are.
#[test]
fn a_growth_zeroes_no_layer_the_running_level_did_not_leave() {
    let Some(mut stream) = full_pool(
        "a_growth_zeroes_no_layer_the_running_level_did_not_leave",
        4,
    ) else {
        return;
    };
    ask_for_growth(&mut stream, 4);
    let zeroed = |stream: &mut Stream| {
        stream.state.settle_plan();
        stream.state.counters().growth_layers_zeroed.lightmap
    };
    let first = zeroed(&mut stream);
    let spent = LightmapLeft {
        growth_layers: PerPool::default(),
        ..whole()
    };
    stream.drain(on(spent, stream.empty()));
    assert_eq!(zeroed(&mut stream), first, "no job went");
    assert_eq!(stream.state.drain_work().growth_layers.lightmap, 0);
    stream.drain(on(whole(), stream.empty()));
    let slice = streaming_gpu_limits().growth_layers_per_drain;
    assert_eq!(zeroed(&mut stream), first + u64::from(slice));
    assert_eq!(stream.state.drain_work().growth_layers.lightmap, slice);
}
