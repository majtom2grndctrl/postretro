//! A load beside the running level with its set build parked: it reads, preps
//! and uploads the rest while the running level plays on, gets ready only once
//! released, and leaves nothing when it is cancelled first.
//! See: context/lib/boot_sequence.md §4

use super::*;

/// The level loads its textures, and its geometry is prepped and parked.
pub(super) fn parked(app: &App) -> bool {
    app.level_loads.staged().is_some_and(|stages| {
        let probe = stages.probe();
        probe.state().settled
            && probe
                .upload_parts_done()
                .contains(&LevelBuildPart::Textures)
    })
}

fn begin_parked(app: &mut App, case: &CommitCase) -> u64 {
    begin_beside_building(app, case, SetBuild::Parked, |_| {})
}

/// Play on beside the parked build: it neither builds nor ends.
fn assert_stays_parked(app: &mut App, exit: &TestExit) {
    for _ in 0..30 {
        let frame = running_frame(app, exit).expect("Running");
        assert_eq!(frame.step, BesideLoadStep::Running);
        std::thread::sleep(Duration::from_millis(1));
    }
    let parts = app.level_loads.staged().unwrap().probe();
    let parts = parts.upload_parts_done();
    assert!(
        !parts.contains(&LevelBuildPart::Geometry) && !parts.contains(&LevelBuildPart::Finish),
        "{parts:?}"
    );
}

#[test]
fn a_parked_beside_load_gets_ready_only_once_released_with_the_same_set() {
    let test = "a_parked_beside_load_gets_ready_only_once_released_with_the_same_set";
    let running = CommitCase::textured();
    let beside = CommitCase::streamed_sh();
    let Some((mut app, exit)) = running_level(test, &running) else {
        return;
    };
    begin_beside(&mut app, &beside, |_| {});
    run_running_until(&mut app, &exit, "the unparked bundle", held, |_, _| {});
    let unparked = set_summary(&app, held_set(&app));
    assert!(app.cancel_beside_level_load());
    retire_on_running_frames(&mut app, &exit, |_, _| {});

    begin_parked(&mut app, &beside);
    run_running_until(&mut app, &exit, "the parked build", parked, |_, _| {});
    assert_stays_parked(&mut app, &exit);
    app.release_beside_level_build();
    run_running_until(&mut app, &exit, "the released bundle", held, |_, _| {});
    assert_eq!(set_summary(&app, held_set(&app)), unparked);
    app.release_beside_level_build();
    assert!(held(&app), "a second release changes nothing");
    retire_all(&mut app);
}

// A cancelled parked load retires as any beside load does, which needs every
// builder and queued part gone, and reports nothing. A load still queued
// behind that retirement takes its release before it dispatches.
#[test]
fn a_cancelled_parked_load_retires_silently_and_a_queued_one_can_be_released() {
    let test = "a_cancelled_parked_load_retires_silently_and_a_queued_one_can_be_released";
    let running = CommitCase::textured();
    let beside = CommitCase::streamed_sh();
    let Some((mut app, exit)) = running_level(test, &running) else {
        return;
    };
    let capture = LogCapture::start();
    let cancelled = begin_parked(&mut app, &beside);
    run_running_until(&mut app, &exit, "the parked build", parked, |_, _| {});
    let stages = app.level_loads.staged().expect("a parked load is staged");
    let cancelled_set = stages.building_set().expect("its set is still to come");
    assert!(app.cancel_beside_level_load());
    app.release_beside_level_build();
    assert!(!app.level_load_in_flight());
    assert_eq!(app.stage_retirements.retiring_loads(), [cancelled]);

    begin_parked(&mut app, &beside);
    assert!(!app.level_loads.is_staged(), "the cancelled load retires");
    app.release_beside_level_build();
    retire_on_running_frames(&mut app, &exit, |_, _| {});
    // The frame that retired it dispatched the queued load, whose own set can be
    // resident by now.
    assert!(!resident_sets(&app).contains(&cancelled_set));
    run_running_until(&mut app, &exit, "the released bundle", held, |_, _| {});
    assert_eq!(resident_sets(&app), [held_set(&app)]);
    assert!(app.cancel_beside_level_load());
    retire_on_running_frames(&mut app, &exit, |_, _| {});
    assert!(resident_sets(&app).is_empty(), "neither load left a set");
    assert!(loader_errors(&capture).is_empty(), "nothing is reported");

    // The engine can go with a build parked: nothing waits for its release.
    begin_parked(&mut app, &beside);
    run_running_until(&mut app, &exit, "the parked build", parked, |_, _| {});
    drop(app);
}
