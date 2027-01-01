//! A held bundle's streamed SH, on a real offscreen renderer: the running
//! level's frames compose it, it settles once they have, and the first frame
//! that draws it after the commit has no row of it left to compose.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency) · context/lib/boot_sequence.md §9

use postretro_renderer::HELD_ROW_PASSES_BESIDE;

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

/// Have `set`'s streamed SH compose fail on every frame, or no longer.
pub(super) fn fail_compose(app: &mut App, set: LevelSetId, failing: bool) {
    let renderer = app.renderer.as_mut().unwrap();
    renderer.fail_streamed_sh_compose(set, failing);
}

/// The last planned frame composed no row of `set` for the first time and
/// left none waiting.
pub(super) fn assert_nothing_left_to_compose(app: &App, set: LevelSetId, what: &str) {
    let renderer = app.renderer.as_ref().unwrap();
    let sh = renderer.sh_residency_snapshot(set).expect("its SH streams");
    assert_eq!(sh.first_time_row_passes, 0, "{what}");
    assert_eq!(sh.rows_left_waiting, 0, "{what}");
}

/// The indirect rows `set`'s last planned compose covered.
pub(super) fn rows_composed(app: &App, set: LevelSetId) -> u64 {
    let renderer = app.renderer.as_ref().unwrap();
    let sh = renderer.sh_residency_snapshot(set).expect("its SH streams");
    sh.indirect_compose.rows_composed
}

fn cell_0() -> VisibleCells {
    VisibleCells::Culled(vec![0])
}

fn settled(app: &App, set: LevelSetId) -> bool {
    let session = app.session.as_ref().unwrap();
    let load = session.streaming.load(set).expect("the level streams");
    load.settle_report()[StreamResource::Sh] == ResourceSettle::Settled
}

/// Load `beside`, one cluster in one cell, until its bundle is held: its set.
fn hold_beside(app: &mut App, exit: &TestExit, beside: &CommitCase) -> LevelSetId {
    begin_beside(app, beside, |_| {});
    run_running_until(app, exit, "the held bundle", held, |_, _| {});
    held_set(app)
}

/// Frames beside the held bundle until `done`.
fn beside_until(app: &mut App, exit: &TestExit, what: &str, done: impl Fn(&App) -> bool) {
    let started = Instant::now();
    running_frame_beside(app, exit, Some(&cell_0())).expect("Running");
    while !done(app) {
        assert!(started.elapsed() < SETTLE_TIMEOUT / 2, "{what}: never");
        running_frame_beside(app, exit, Some(&cell_0())).expect("Running");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// [`hold_beside`], then frames until its SH settled: its set.
pub(super) fn settle_beside(app: &mut App, exit: &TestExit, beside: &CommitCase) -> LevelSetId {
    let set = hold_beside(app, exit, beside);
    beside_until(app, exit, "its SH settled", |app| settled(app, set));
    assert_eq!(sh_state(app, set).sampleable_clusters, 1);
    set
}

#[test]
fn sh_settled_beside_leaves_the_first_frame_that_draws_it_nothing_to_compose() {
    let test = "sh_settled_beside_leaves_the_first_frame_that_draws_it_nothing_to_compose";
    let Some((mut app, exit)) = running_level(test, &sh_case()) else {
        return;
    };
    let set = settle_beside(&mut app, &exit, &sh_case());
    commit_held(&mut app);
    let frame = running_frame(&mut app, &exit).expect("Running");
    assert!(frame.composed);
    assert_nothing_left_to_compose(&app, set, "the commit frame");
    assert_eq!(rows_composed(&app, set), 0, "no light changed either");
    let state = sh_state(&app, set);
    assert_eq!(state.sampleable_clusters, 1);
    assert_eq!(state.counters.last_frame_drawn_not_resident, 0);
    assert_eq!(state.counters.miss_buckets.awaiting_compose, 0);
}

// P69 beside a running level: the cluster lands and waits, its settle open,
// until a frame's compose covers it.
#[test]
fn a_held_compose_that_fails_keeps_the_settle_open_until_one_covers_it() {
    let test = "a_held_compose_that_fails_keeps_the_settle_open_until_one_covers_it";
    let Some((mut app, exit)) = running_level(test, &sh_case()) else {
        return;
    };
    let set = hold_beside(&mut app, &exit, &sh_case());
    fail_compose(&mut app, set, true);
    let landed = |app: &App| sh_state(app, set).installed_uncomposed_clusters == 1;
    beside_until(&mut app, &exit, "its cluster landed", landed);
    for _ in 0..4 {
        running_frame_beside(&mut app, &exit, Some(&cell_0())).expect("Running");
        assert!(landed(&app) && !settled(&app, set));
    }
    fail_compose(&mut app, set, false);
    beside_until(&mut app, &exit, "its SH settled", |app| settled(app, set));
    commit_held(&mut app);
    running_frame(&mut app, &exit).expect("Running");
    assert_nothing_left_to_compose(&app, set, "the commit frame");
    let state = sh_state(&app, set);
    assert_eq!(state.counters.last_frame_drawn_not_resident, 0);
}

// P110: committed with its cluster landed and uncomposed, the first frame
// draws it as a miss and composes none of it; a later one does.
#[test]
fn sh_committed_uncomposed_is_a_miss_until_a_later_frame_composes_it() {
    let test = "sh_committed_uncomposed_is_a_miss_until_a_later_frame_composes_it";
    let Some((mut app, exit)) = running_level(test, &sh_case()) else {
        return;
    };
    let set = hold_beside(&mut app, &exit, &sh_case());
    fail_compose(&mut app, set, true);
    beside_until(&mut app, &exit, "its cluster landed", |app| {
        sh_state(app, set).installed_uncomposed_clusters == 1
    });
    fail_compose(&mut app, set, false);
    commit_held(&mut app);
    assert_left_over_rows_compose_after_the_commit_frame(&mut app, &exit, set);
}

/// The next frame is `set`'s commit frame, its one cluster landed and
/// uncomposed: a miss there, composed by the next, and drawn soon after.
pub(super) fn assert_left_over_rows_compose_after_the_commit_frame(
    app: &mut App,
    exit: &TestExit,
    set: LevelSetId,
) {
    let snapshot = |app: &App| {
        let renderer = app.renderer.as_ref().unwrap();
        renderer.sh_residency_snapshot(set).expect("its SH streams")
    };
    running_frame(app, exit).expect("Running");
    let first = snapshot(app);
    assert_eq!(first.first_time_row_passes, 0, "the commit frame");
    assert!(first.rows_left_waiting > 0);
    let counters = sh_state(app, set).counters;
    assert_eq!(counters.last_frame_drawn_not_resident, 1);
    assert_eq!(counters.miss_buckets.awaiting_compose, 1);
    running_frame(app, exit).expect("Running");
    let next = snapshot(app);
    assert!(next.first_time_row_passes > 0);
    assert!(next.first_time_row_passes <= HELD_ROW_PASSES_BESIDE as u64);
    run_running_until(
        app,
        exit,
        "its promotion after a compose",
        |app| sh_state(app, set).sampleable_clusters == 1,
        |_, _| {},
    );
    running_frame(app, exit).expect("Running");
    let counters = sh_state(app, set).counters;
    assert_eq!(counters.last_frame_drawn_not_resident, 0);
}
