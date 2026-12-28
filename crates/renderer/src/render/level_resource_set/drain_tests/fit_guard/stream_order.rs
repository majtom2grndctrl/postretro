//! Whose requests the stream thread builds first with two levels loaded: the
//! running level's, but for the resize step of the other's it waits on.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two
//! loads; Seam windows)

use super::awaited::{IDLE, raised_requests, regrow_beside_a_need};
use super::*;
use crate::render::stream_thread::StreamLane;
use crate::render::uploads::{SliceBound, StagingPool};

/// A lane at `set`'s rank with nothing to build.
pub(super) fn idle_lane(play: &Play, set: LevelSetId) -> StreamLane {
    let renderer = &play.sets.renderer;
    renderer.full().stream_thread.open_lane(
        StagingPool::new(&renderer.device),
        SliceBound {
            bytes: 0,
            copies: 0,
        },
        "awaited step proof",
        postretro_memory::HostRow::new("awaited step proof", "lane scratch"),
        &renderer.level_set(set).unwrap().lane_rank,
    )
}

/// Queue work on `lane` that says when it is reached, then holds the thread
/// until the sender drops.
pub(super) fn gate(lane: &StreamLane) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (reached, at_gate) = mpsc::channel();
    let (open, opened) = mpsc::channel::<()>();
    lane.run(Box::new(move || {
        let _ = reached.send(());
        let _ = opened.recv();
    }))
    .unwrap();
    (at_gate, open)
}

pub(super) fn wait_at(gate: &mpsc::Receiver<()>) {
    gate.recv_timeout(Duration::from_secs(60))
        .expect("the thread reaches the gate");
}

/// Weigh and drain both levels, with nothing that waits on the stream thread.
pub(super) fn frame_with_the_thread_held(play: &mut Play) {
    let renderer = &mut play.sets.renderer;
    renderer.begin_streaming_drains();
    renderer.weigh_residency_changes(false);
    play.ended.extend(renderer.take_weighed_change());
    for set in play.sets() {
        play.drain(set);
    }
    play.sets.renderer.advance_awaited_resize().unwrap();
}

// The running level's work was queued first. The thread takes the step's slice
// behind it until a growth waits on that step, and then ahead of it; the level
// beside's other lanes stay behind either way.
#[test]
fn only_an_awaited_steps_slice_passes_the_running_levels_queued_work() {
    let test = "only_an_awaited_steps_slice_passes_the_running_levels_queued_work";
    let Some(mut play) = regrow_beside_a_need(test, GuardedChange::lightmap) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.sets.renderer.script_streaming_spend(IDLE);
    let (a, b_other) = (idle_lane(&play, running), idle_lane(&play, beside));
    let (held, release) = gate(&a);
    wait_at(&held);
    let (reached, others) = mpsc::channel();
    b_other
        .run(Box::new(move || reached.send(()).unwrap()))
        .unwrap();
    let (first, open_first) = gate(&a);
    let (second, open_second) = gate(&a);

    let requests = |play: &Play| raised_requests(play, GuardedChange::lightmap(beside));
    let copied = |play: &Play| {
        let counters = play.sets.renderer.lightmap_stream_counters(beside);
        counters.unwrap().growth_layers_copied[KIND]
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while requests(&play).is_empty() {
        assert!(Instant::now() < deadline, "the regrow asks for no slice");
        frame_with_the_thread_held(&mut play);
    }
    drop(release);
    wait_at(&first);
    for _ in 0..4 {
        frame_with_the_thread_held(&mut play);
    }
    assert_eq!(requests(&play), [(true, false)], "nothing waits on it");
    assert_eq!(copied(&play), 0, "it stayed behind the running level's");

    play.lightmap_wants.push((running, 1));
    while requests(&play) != [(true, true)] {
        assert!(Instant::now() < deadline, "the growth never waits on it");
        frame_with_the_thread_held(&mut play);
    }
    drop(open_first);
    wait_at(&second);
    assert!(others.try_recv().is_err(), "the other lane stayed behind");
    frame_with_the_thread_held(&mut play);
    assert!(copied(&play) > 0, "it went ahead of the running level's");

    drop(open_second);
    play.until("the growth lands", |play| play.lightmap_wants.is_empty());
    others.recv_timeout(Duration::from_secs(60)).unwrap();
}

// Queued before the publish, by the level it takes over from, then by it.
#[test]
fn a_publish_puts_the_new_running_levels_queued_requests_first() {
    let test = "a_publish_puts_the_new_running_levels_queued_requests_first";
    let Some(mut play) = Play::new(test) else {
        return;
    };
    let (before, after) = (play.sets.published, play.sets.unpublished);
    let (old, new) = (idle_lane(&play, before), idle_lane(&play, after));
    for (publishes, order) in [(false, ["old", "new"]), (true, ["new", "old"])] {
        let (held, release) = gate(&old);
        wait_at(&held);
        let (reached, built) = mpsc::channel();
        for (lane, name) in [(&old, "old"), (&new, "new")] {
            let reached = reached.clone();
            lane.run(Box::new(move || reached.send(name).unwrap()))
                .unwrap();
        }
        if publishes {
            let renderer = &mut play.sets.renderer;
            renderer.publish_level_set(after, PreviousLevelSet::KeepResident);
        }
        drop((release, reached));
        assert_eq!(built.iter().collect::<Vec<_>>(), order);
    }
}
