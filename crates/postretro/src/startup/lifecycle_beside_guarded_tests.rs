//! A parked load beside the running level under the renderer's fit guard: its
//! pools wait for room while the running level plays on, and the guard goes
//! with the level that leaves.
//! See: context/lib/boot_sequence.md §4 · context/lib/rendering_pipeline.md §4 (Seam windows)

use postretro_renderer::LoadBytes;

use super::*;

/// More than any fixture level holds.
const PRICE: LoadBytes = LoadBytes {
    total: 64 << 20,
    parked: 0,
};

/// One Running frame with the guard's weighing ahead of its drains.
fn guarded_frame(app: &mut App, exit: &TestExit) -> RunningFrame {
    let release = app
        .renderer
        .as_mut()
        .unwrap()
        .weigh_residency_changes(false);
    assert!(release.is_none(), "nothing the running level needs waits");
    let frame = running_frame(app, exit).expect("Running");
    std::thread::sleep(Duration::from_millis(1));
    frame
}

fn guarded_until(app: &mut App, exit: &TestExit, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + APP_LOAD_TIMEOUT;
    while !done(app) {
        assert!(Instant::now() < deadline, "{what}: {:?}", app.level_loads);
        guarded_frame(app, exit);
    }
}

fn guards(app: &App) -> bool {
    app.renderer.as_ref().unwrap().guards_residency()
}

/// Begin `case` parked beside the running level, guarded in the same frame.
fn begin_guarded(app: &mut App, case: &CommitCase) {
    begin_beside_building(app, case, SetBuild::Parked, |_| {});
    let stages = app.level_loads.staged().expect("it dispatched");
    let set = stages.building_set().expect("its build has begun");
    let renderer = app.renderer.as_mut().unwrap();
    renderer.guard_load_beside(set);
    renderer.price_load_beside(set, PRICE);
}

#[test]
fn a_guarded_load_waits_for_room_and_its_guard_ends_with_the_level_that_leaves() {
    let test = "a_guarded_load_waits_for_room_and_its_guard_ends_with_the_level_that_leaves";
    let running = CommitCase::textured();
    // Its level file goes with it, and each load reads that file later.
    let beside = CommitCase::streamed_sh();
    let Some((mut app, exit)) = running_level(test, &running) else {
        return;
    };
    assert!(!guards(&app));
    let alone = settled_hash(&mut app, &exit);

    // Short of its price it stays parked, and the running level plays on.
    let capture = LogCapture::start();
    begin_guarded(&mut app, &beside);
    app.renderer.as_mut().unwrap().set_fit_guard_target(0);
    for _ in 0..60 {
        let frame = guarded_frame(&mut app, &exit);
        let errors = loader_errors(&capture);
        assert_eq!(frame.step, BesideLoadStep::Running, "{errors:?}");
        assert_eq!(frame.hash, alone);
    }
    assert!(guards(&app) && resident_sets(&app).is_empty());

    // Cancelled, it takes the guard with it.
    assert!(app.cancel_beside_level_load());
    guarded_until(&mut app, &exit, "the cancelled load leaves", |app| {
        !guards(app)
    });
    retire_on_running_frames(&mut app, &exit, |_, _| {});

    // The guard, not the verb, releases the build once it fits.
    begin_guarded(&mut app, &beside);
    let renderer = app.renderer.as_mut().unwrap();
    renderer.set_fit_guard_target(u64::MAX);
    guarded_until(&mut app, &exit, "the held bundle", held);
    assert!(guards(&app), "two levels are here");

    // The level it replaces leaves, and the one left is weighed no more.
    let (_, committed) = commit_held(&mut app);
    guarded_until(&mut app, &exit, "one level is left", |app| !guards(app));
    assert_eq!(active_set(&app), Some(committed));
    assert!(resident_sets(&app).is_empty());
}
