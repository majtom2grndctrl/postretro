// GPU proofs of what a growth pairs needed leaves behind: the layers it reached, told once, and the shrinks that go no lower while its caller keeps them.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use super::super::{LightmapPoolResize, LightmapPoolResizeEnd};
use super::growth_spread::{ask_for_growth, full_pool};
use super::*;

const KIND: PoolKind = PoolKind::Lightmap;
const LIVE: u32 = 2;

fn layers(stream: &Stream) -> u32 {
    stream.state.model().live_layers(KIND)
}

/// Drain until the shrink to a bound of one layer ends.
fn shrink(stream: &mut Stream) -> LightmapPoolResizeEnd {
    assert!(stream.state.ask_resize(KIND, LightmapPoolResize::Shrink(1)));
    for _ in 0..64 {
        stream.drain(stream.empty());
        stream.drain_out_hold();
        if let Some(end) = stream.state.take_resize_end(KIND) {
            return end;
        }
    }
    panic!(
        "the shrink never ended: {} layers, {:?}",
        layers(stream),
        stream.state.model().asked_resize(KIND),
    );
}

#[test]
fn a_shrink_goes_no_lower_than_a_need_took_the_pool_while_its_caller_keeps_that() {
    let test = "a_shrink_goes_no_lower_than_a_need_took_the_pool_while_its_caller_keeps_that";
    let Some(mut stream) = full_pool(test, LIVE) else {
        return;
    };
    assert_eq!(stream.state.take_need_growth(), PerPool::default());
    ask_for_growth(&mut stream, LIVE);
    stream.drain_out_hold();
    stream.state.model.plan_off_thread();
    let reached = layers(&stream);
    assert!(reached > LIVE);
    let told = PerPool {
        lightmap: Some(reached),
        mask: None,
    };
    assert_eq!(stream.state.take_need_growth(), told);
    assert_eq!(stream.state.take_need_growth(), PerPool::default(), "once");

    // What needed it is gone, so the shrink would fit.
    let gone = (1..=LIVE).collect();
    stream.drain(stream.delta(vec![], gone, vec![]));
    stream.drain_out_retiring();
    stream
        .state
        .shrink_no_lower_than(told.map(|layers| layers.unwrap_or(0)));
    assert_eq!(shrink(&mut stream), LightmapPoolResizeEnd::Done);
    assert_eq!(layers(&stream), reached);

    stream.state.shrink_no_lower_than(PerPool::default());
    assert_eq!(shrink(&mut stream), LightmapPoolResizeEnd::Done);
    let window = layers(&stream);
    assert!(window < reached);

    // Back up, as its caller asks: no need took it there.
    stream.drain_out_retiring();
    let regrow = LightmapPoolResize::Regrow(reached);
    assert!(stream.state.ask_resize(KIND, regrow));
    while layers(&stream) < reached {
        stream.drain(stream.empty());
        stream.drain_out_hold();
    }
    assert_eq!(stream.state.take_need_growth(), PerPool::default());
}
