//! A held bundle's streamed SH, on a real offscreen renderer: it settles
//! beside the running level before any frame composes it, and the first frame
//! that draws it after the commit composes it first.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency) · context/lib/boot_sequence.md §9

use super::*;
use crate::sh_streaming::controller::ShResidencyControllerSnapshot;
use crate::startup::settle_decision::SETTLE_TIMEOUT;

/// The one-cluster level whose SH streams, its cell drawn, so its cluster is
/// a settle target from cell 0.
pub(super) fn sh_case() -> CommitCase {
    let mut case = CommitCase::streamed_sh();
    case.edit_world = Some(|world| world.cells[0].is_drawable = true);
    case
}

pub(super) fn sh_state(app: &App, set: LevelSetId) -> ShResidencyControllerSnapshot {
    let session = app.session.as_ref().expect("a session");
    let load = session.streaming.load(set).expect("the level streams");
    load.sh()
        .expect("its SH streams")
        .controller()
        .report_snapshot()
}

/// The indirect rows `set`'s last recorded compose covered.
pub(super) fn rows_composed(app: &App, set: LevelSetId) -> u64 {
    let renderer = app.renderer.as_ref().unwrap();
    let sh = renderer.sh_residency_snapshot(set).expect("its SH streams");
    sh.indirect_compose.rows_composed
}

fn cell_0() -> VisibleCells {
    VisibleCells::Culled(vec![0])
}

/// Load `beside`, one cluster in one cell, and settle it there with no frame
/// having composed it: its set.
pub(super) fn settle_beside(app: &mut App, exit: &TestExit, beside: &CommitCase) -> LevelSetId {
    begin_beside(app, beside, |_| {});
    run_running_until(app, exit, "the held bundle", held, |_, _| {});
    let set = held_set(app);
    let started = Instant::now();
    let settled = |app: &App| {
        let session = app.session.as_ref().unwrap();
        let load = session.streaming.load(set).expect("the level streams");
        load.settle_report()[StreamResource::Sh] == ResourceSettle::Settled
    };
    running_frame_beside(app, exit, Some(&cell_0())).expect("Running");
    while !settled(app) {
        assert!(
            started.elapsed() < SETTLE_TIMEOUT / 2,
            "its SH never settled: {:?}",
            sh_state(app, set)
        );
        running_frame_beside(app, exit, Some(&cell_0())).expect("Running");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(sh_state(app, set).sampleable_clusters, 1);
    assert_eq!(rows_composed(app, set), 0, "no frame composed it");
    set
}

/// A level of [`sh_case`] running, another settled beside it, then committed:
/// the published set.
fn settled_beside_then_committed(test: &str) -> Option<(App, TestExit, LevelSetId)> {
    let (mut app, exit) = running_level(test, &sh_case())?;
    let beside = sh_case();
    let set = settle_beside(&mut app, &exit, &beside);
    commit_held(&mut app);
    Some((app, exit, set))
}

#[test]
fn sh_settled_beside_is_composed_on_the_first_frame_that_draws_it() {
    let test = "sh_settled_beside_is_composed_on_the_first_frame_that_draws_it";
    let Some((mut app, exit, set)) = settled_beside_then_committed(test) else {
        return;
    };
    let frame = running_frame(&mut app, &exit).expect("Running");
    assert!(frame.composed);
    assert!(rows_composed(&app, set) > 0);
    let state = sh_state(&app, set);
    assert_eq!(state.sampleable_clusters, 1);
    assert_eq!(state.counters.last_frame_drawn_not_resident, 0);
    assert_eq!(state.counters.miss_buckets.awaiting_compose, 0);
}

// P69 through the app: the level draws on, its cluster that frame's miss,
// until a compose covers it.
#[test]
fn a_failed_first_compose_is_a_miss_until_one_covers_it() {
    let test = "a_failed_first_compose_is_a_miss_until_one_covers_it";
    let Some((mut app, exit, set)) = settled_beside_then_committed(test) else {
        return;
    };
    let fail = |app: &mut App, failing| {
        let renderer = app.renderer.as_mut().unwrap();
        renderer.fail_streamed_sh_compose(failing);
    };
    fail(&mut app, true);
    for _ in 0..2 {
        running_frame(&mut app, &exit).expect("Running");
        let state = sh_state(&app, set);
        assert_eq!(state.installed_uncomposed_clusters, 1);
        assert_eq!(state.counters.last_frame_drawn_not_resident, 1);
        assert_eq!(state.counters.miss_buckets.awaiting_compose, 1);
    }
    fail(&mut app, false);
    run_running_until(
        &mut app,
        &exit,
        "its promotion after a compose",
        |app| sh_state(app, set).sampleable_clusters == 1,
        |_, _| {},
    );
    running_frame(&mut app, &exit).expect("Running");
    let state = sh_state(&app, set);
    assert_eq!(state.counters.last_frame_drawn_not_resident, 0);
}
