//! A resize step of the level beside that a needed growth waits on, through
//! frames that leave that level's drain no room; and the frame's one zeroing.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use postretro_level_loader::{DrainBounds, ShLeft};
use postretro_render_cpu::streaming_ledger::{DrainSpend, ScriptedSpend, StreamedDrain};

use super::*;
use crate::render::ShPoolStepStage;

/// Every drain counts as free, however loaded the machine is.
pub(super) const IDLE: Option<ScriptedSpend> = Some(ScriptedSpend {
    running: [NOTHING; StreamedDrain::COUNT],
    beside: [NOTHING; StreamedDrain::COUNT],
});
const NOTHING: DrainSpend = DrainSpend {
    total: Duration::ZERO,
    budgeted: Duration::ZERO,
};

/// The level beside regrows its pools of `change`, and the running level needs
/// a growth behind it.
pub(super) fn regrow_beside_a_need(
    test: &str,
    change: fn(LevelSetId) -> GuardedChange,
) -> Option<Play> {
    let mut play = Play::guarded(test)?;
    let beside = play.sets.unpublished;
    let change = change(beside);
    if change == GuardedChange::lightmap(beside) {
        play.ask_lightmap(beside, LightmapPoolResize::Regrow(4));
    } else {
        let whole = play.whole_sh(beside);
        let ask = ShPoolResize::Regrow(whole);
        play.sets.renderer.ask_sh_pool_resize(beside, ask).unwrap();
    }
    play.until("the regrow begins", |play| play.changing() == [change]);
    Some(play)
}

/// The requests out for `change`'s pools, oldest first: whether each is a size
/// change's own, and whether it is built before the running level's.
pub(super) fn raised_requests(play: &Play, change: GuardedChange) -> Vec<(bool, bool)> {
    let level = play.sets.renderer.level_set(change.set).unwrap();
    if change.pools == GuardedPools::Sh {
        return level.sh_streaming.as_ref().unwrap().raised_requests();
    }
    let stream = level.lightmap_resources.resizable_stream();
    stream.unwrap().raised_requests()
}

/// A frame whose running level spends everything: beside drains nothing.
fn spent_frame(play: &mut Play, advance: bool) {
    let renderer = &mut play.sets.renderer;
    renderer.begin_streaming_drains();
    let release = renderer.weigh_residency_changes(false);
    play.releases.extend(release);
    play.ended.extend(renderer.take_weighed_change());
    let running = play.sets.published;
    play.drain(running);
    if advance {
        play.sets.renderer.advance_awaited_resize().unwrap();
        let beside = play.sets.unpublished;
        play.sets.renderer.settle_lightmap_plan(beside).unwrap();
    }
    play.sets.settled_ledger();
    play.assert_one_change();
}

fn a_step_moves_on(test: &str, change: fn(LevelSetId) -> GuardedChange) {
    let Some(mut play) = regrow_beside_a_need(test, change) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    let change = change(beside);
    // Nothing waits on it: it keeps for a frame with room.
    for _ in 0..12 {
        spent_frame(&mut play, true);
    }
    assert_eq!(play.changing(), [change]);

    play.lightmap_wants.push((running, 1));
    // With its entry left out it would never end.
    for _ in 0..24 {
        spent_frame(&mut play, false);
    }
    assert_eq!(play.changing(), [change]);
    let holds = |play: &Play| {
        let renderer = &play.sets.renderer;
        (
            renderer.sh_pool_held(beside).unwrap(),
            renderer.lightmap_stream_counters(beside).unwrap().installs,
        )
    };
    let before = holds(&play);
    let other = match change.pools {
        GuardedPools::Sh => GuardedChange::lightmap(beside),
        _ => GuardedChange::sh(beside),
    };
    let mut rose = false;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !play.lightmap_wants.is_empty() {
        assert!(Instant::now() < deadline, "{:?}", play.changing());
        spent_frame(&mut play, true);
        let out = raised_requests(&play, change);
        rose |= out.contains(&(true, true));
        assert!(
            out.iter().all(|&request| request == (true, rose)),
            "{out:?}"
        );
        let other = raised_requests(&play, other);
        assert!(other.iter().all(|(_, raised)| !raised), "{other:?}");
    }
    assert!(rose, "each slice as soon as it is asked for");
    let ended: Vec<_> = play.ended.iter().map(|over| over.change).collect();
    assert_eq!(
        ended[..],
        [change, GuardedChange::lightmap(running)][..ended.len()]
    );
    assert_eq!(play.ended[0].change, change);
    assert_eq!(holds(&play), before, "nothing else of that level's moved");
    assert!(play.releases.is_empty());

    // It streams on from there with its own drains.
    play.lightmap_wants.push((beside, 1));
    play.sh_wants.push((beside, 1));
    play.until("the level beside goes on", |play| {
        play.lightmap_wants.is_empty() && play.sh_wants.is_empty()
    });
}

#[test]
fn a_lightmap_resize_a_needed_growth_waits_on_moves_through_spent_frames() {
    let test = "a_lightmap_resize_a_needed_growth_waits_on_moves_through_spent_frames";
    a_step_moves_on(test, GuardedChange::lightmap);
}

#[test]
fn an_sh_resize_a_needed_growth_waits_on_moves_through_spent_frames() {
    let test = "an_sh_resize_a_needed_growth_waits_on_moves_through_spent_frames";
    a_step_moves_on(test, GuardedChange::sh);
}

// The level beside has no room to begin what it was let start: its turn ends,
// and the running level's goes.
#[test]
fn a_change_let_start_that_no_drain_begins_gives_up_its_turn() {
    let test = "a_change_let_start_that_no_drain_begins_gives_up_its_turn";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.ask_lightmap(beside, LightmapPoolResize::Regrow(4));
    spent_frame(&mut play, true);
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    let deadline = Instant::now() + Duration::from_secs(60);
    while play.ended.is_empty() {
        assert!(Instant::now() < deadline, "{:?}", play.changing());
        spent_frame(&mut play, true);
    }
    assert_eq!(play.ended[0].change, GuardedChange::lightmap(running));
    assert!(play.waiting(GuardedChange::lightmap(beside)).is_some());
}

// Nor does the running level's need wait for that turn to end.
#[test]
fn a_needed_growth_takes_the_turn_of_a_change_that_has_not_begun() {
    let test = "a_needed_growth_takes_the_turn_of_a_change_that_has_not_begun";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    let growth = GuardedChange::lightmap(running);
    play.lightmap_wants.push((running, 1));
    play.drain(running);
    play.ask_lightmap(beside, LightmapPoolResize::Regrow(4));
    spent_frame(&mut play, true);
    assert!(play.waiting(growth).is_some(), "sized");
    spent_frame(&mut play, true);
    assert_eq!(play.changing(), [growth]);
}

/// The level beside's SH drain on a clock with nothing left.
fn drain_beside_sh_out_of_time(play: &mut Play, landed: (u64, u64)) {
    let beside = play.sets.unpublished;
    let left = ShLeft {
        time: Duration::ZERO,
        landed_bytes: landed.0,
        landed_copies: landed.1,
        zeroes: true,
    };
    let batch = ShDrainBatch {
        bounds: DrainBounds::Left(left),
        ..play.sets.sh_batch(beside, &[])
    };
    let renderer = &mut play.sets.renderer;
    renderer.drain_sh_residency(beside, batch).unwrap();
}

// Cluster 8 lies past the smaller pool's end once 0 has gone, so the shrink
// has a record to move before it makes anything.
#[test]
fn an_sh_shrink_a_needed_growth_waits_on_clears_through_spent_frames() {
    let test = "an_sh_shrink_a_needed_growth_waits_on_clears_through_spent_frames";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    let small = play.sets.renderer.sh_pool_held(beside).unwrap();
    play.sh_wants.push((beside, 8));
    play.until("the cluster lands", |play| play.sh_wants.is_empty());
    let gone = ShDrainBatch {
        target_remove: vec![0],
        evictions: vec![0],
        ..play.sets.sh_batch(beside, &[])
    };
    let renderer = &mut play.sets.renderer;
    renderer.drain_sh_residency(beside, gone).unwrap();
    play.until("the growth is over", |play| !play.ended.is_empty());
    play.ended.clear();

    let ask = ShPoolResize::Shrink(small.clone());
    play.sets.renderer.ask_sh_pool_resize(beside, ask).unwrap();
    spent_frame(&mut play, false);
    drain_beside_sh_out_of_time(&mut play, (0, 0));
    let clears = |play: &Play| {
        let step = play.sets.renderer.sh_pool_step(beside).unwrap();
        step.is_some_and(|step| step.stage == ShPoolStepStage::Clearing)
    };
    for _ in 0..4 {
        spent_frame(&mut play, true);
    }
    assert!(clears(&play), "nothing waits on it");
    play.lightmap_wants.push((running, 1));
    let deadline = Instant::now() + Duration::from_secs(60);
    while !play.lightmap_wants.is_empty() {
        assert!(Instant::now() < deadline, "clears {}", clears(&play));
        spent_frame(&mut play, true);
    }
    assert_eq!(play.ended[0].change, GuardedChange::sh(beside));
    assert_eq!(play.sets.renderer.sh_pool_held(beside), Ok(small));
}

// The SH half of the test below: that drain itself lands a slice.
#[test]
fn an_awaited_sh_slice_lands_past_a_landing_the_running_level_took() {
    let test = "an_awaited_sh_slice_lands_past_a_landing_the_running_level_took";
    let Some(mut play) = regrow_beside_a_need(test, GuardedChange::sh) else {
        return;
    };
    let running = play.sets.published;
    let filled = (1 << 30, 1 << 20);
    for _ in 0..12 {
        spent_frame(&mut play, false);
        drain_beside_sh_out_of_time(&mut play, filled);
    }
    assert!(play.ended.is_empty(), "nothing waits on it");
    play.lightmap_wants.push((running, 1));
    let deadline = Instant::now() + Duration::from_secs(60);
    while play.ended.is_empty() {
        assert!(Instant::now() < deadline, "{:?}", play.changing());
        spent_frame(&mut play, false);
        drain_beside_sh_out_of_time(&mut play, filled);
    }
    assert_eq!(
        play.ended[0].change,
        GuardedChange::sh(play.sets.unpublished)
    );
}

// Both levels zero a new pool: a frame asks for one job, the running level's
// first, and the other level's goes in the frames that one leaves free.
#[test]
fn two_levels_growing_zero_no_more_a_frame_than_one() {
    let test = "two_levels_growing_zero_no_more_a_frame_than_one";
    let Some(mut play) = Play::new(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    for set in [running, beside] {
        let whole = play.whole_sh(set);
        let ask = ShPoolResize::Regrow(whole);
        play.sets.renderer.ask_sh_pool_resize(set, ask).unwrap();
    }
    play.sets.renderer.script_streaming_spend(IDLE);
    let zeroes = |play: &Play, set| {
        let level = play.sets.renderer.level_set(set).unwrap();
        level.sh_streaming.as_ref().unwrap().growth_asked_zeroing()
    };
    let (mut asked, mut both_wanted) = ([0; 2], false);
    let mut over = [false; 2];
    let deadline = Instant::now() + Duration::from_secs(60);
    while over != [true; 2] {
        assert!(Instant::now() < deadline, "the regrows never end");
        play.sets.renderer.begin_streaming_drains();
        play.sets.drain_sh(running, false, &[]);
        let left = play.sets.renderer.sh_drain_left(beside);
        let mut left = left.expect("an idle frame has room");
        left.time = Duration::from_millis(1);
        both_wanted |= !left.zeroes;
        let batch = ShDrainBatch {
            bounds: DrainBounds::Left(left),
            ..play.sets.sh_batch(beside, &[])
        };
        play.sets
            .renderer
            .drain_sh_residency(beside, batch)
            .unwrap();
        let frame = [zeroes(&play, running), zeroes(&play, beside)];
        assert_ne!(frame, [true; 2], "two jobs in one frame");
        for at in 0..2 {
            asked[at] += u32::from(frame[at]);
            let set = [running, beside][at];
            let end = play.sets.renderer.take_sh_pool_resize_end(set).unwrap();
            over[at] |= end == Some(ShPoolResizeEnd::Done);
        }
        play.sets.settled_ledger();
    }
    assert!(
        both_wanted && asked.iter().all(|jobs| *jobs > 0),
        "{asked:?}"
    );
}

// Beside's drain ran and found the running level's batch landed: the entry
// lands what that drain could not, and asks for nothing more.
#[test]
fn a_step_lands_past_a_landing_the_running_level_took() {
    let test = "a_step_lands_past_a_landing_the_running_level_took";
    let Some(mut play) = regrow_beside_a_need(test, GuardedChange::lightmap) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.sets.renderer.script_streaming_spend(IDLE);
    play.lightmap_wants.push((running, 1));
    let deadline = Instant::now() + Duration::from_secs(60);
    while play.ended.is_empty() {
        assert!(Instant::now() < deadline, "{:?}", play.changing());
        let renderer = &mut play.sets.renderer;
        renderer.begin_streaming_drains();
        play.releases
            .extend(renderer.weigh_residency_changes(false));
        play.ended.extend(renderer.take_weighed_change());
        play.drain(running);
        // As a frame whose running level landed a batch.
        play.sets
            .renderer
            .streaming_spend
            .record_lightmap_gpu(true, 0, PerPool::both(0));
        let left = play.sets.renderer.lightmap_drain_left(beside).unwrap();
        assert!(!left.lands);
        let batch = LightmapDrainBatch {
            generation: UNPUBLISHED_GENERATION,
            content_tag: TAG,
            bounds: DrainBounds::Left(left),
            ..LightmapDrainBatch::default()
        };
        play.sets
            .renderer
            .drain_lightmap_residency(beside, batch)
            .unwrap();
        assert!(
            play.sets
                .renderer
                .streaming_spend
                .ran_beside(StreamedDrain::Lightmap)
        );
        play.sets.renderer.advance_awaited_resize().unwrap();
        play.sets.renderer.settle_lightmap_plan(beside).unwrap();
        play.sets.settled_ledger();
        play.assert_one_change();
    }
    assert_eq!(play.ended[0].change, GuardedChange::lightmap(beside));
}
