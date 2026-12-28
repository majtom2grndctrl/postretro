//! Whose seam window sizes the pools: none where a seam or a level has none or
//! the eye is another player's, the next seam's once its level is held.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use super::*;

#[test]
fn a_level_without_a_window_at_the_seam_is_dropped_with_one_warning_and_makes_no_pool() {
    let test = "a_level_without_a_window_at_the_seam_is_dropped_with_one_warning_and_makes_no_pool";
    let (left, entered) = (exit_case(), case("windowless", add_seam));
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let before = pair.held_bytes();
    let capture = LogCapture::start();
    assert!(pair.begin(&entered));
    let mut most = before;
    let deadline = Instant::now() + PATIENCE;
    while pair.loading() {
        assert!(Instant::now() < deadline, "it was never dropped");
        pair.frame();
        most = most.max(pair.held_bytes());
    }
    pair.until("nothing of it is left", |pair| {
        !pair.renderer().guards_residency()
    });
    pair.frames(10);
    assert!(most < before + LAYER_BYTES, "it made its pools");
    assert_eq!(pair.sizes, [WHOLE], "nothing shrank for it");
    let warned = warnings(&capture);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains(&entered.map.display().to_string()));
    assert!(warned[0].contains("`gate`"), "{warned:?}");
    assert!(!pair.loading(), "nothing retries");
}

#[test]
fn a_seam_the_running_level_has_no_window_at_starts_no_load_beside_it() {
    let test = "a_seam_the_running_level_has_no_window_at_starts_no_load_beside_it";
    let (left, entered) = (case("windowless", add_seam), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let capture = LogCapture::start();
    assert!(!pair.begin(&entered));
    assert!(!pair.loading());
    assert_eq!(warnings(&capture).len(), 1);
}

#[test]
fn a_level_held_for_someone_else_waits_until_the_local_eye_enters_the_region() {
    let test = "a_level_held_for_someone_else_waits_until_the_local_eye_enters_the_region";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    pair.eye = OUTSIDE;
    pair.until("the cell resident", |pair| pair.resident());
    let target = tight(&pair);
    pair.set_target(target);
    let capture = LogCapture::start();
    pair.app.seam_pools.set_crossing(Crossing {
        wait_open: true,
        swap_queued: false,
    });
    assert!(pair.begin(&entered));
    pair.until("its price", |pair| {
        let stages = pair.app.level_loads.staged();
        stages.is_some_and(|stages| stages.seam_load().is_some())
    });
    pair.frames(60);
    assert_eq!(pair.sizes.last(), Some(&WHOLE));
    assert!(pair.causes().is_empty(), "nothing started");
    assert!(pair.loading() && !held(&pair.app));

    pair.eye = REGION;
    pair.until("the held bundle", |pair| held(&pair.app));
    let first = [ChangeCause::Shrink, ChangeCause::FirstAllocation];
    assert_eq!(pair.causes(), first);
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn a_joined_player_in_the_window_keeps_the_held_level_and_the_running_one_whole() {
    let test = "a_joined_player_in_the_window_keeps_the_held_level_and_the_running_one_whole";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    pair.eye = OUTSIDE;
    let player = joined_player_at(&mut pair.app, REGION as f32 + 0.5);
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.frames(10);
    assert!(held(&pair.app));
    assert_eq!(pair.sizes, [WHOLE]);

    let ctx = script_ctx(&pair.app);
    let away = Transform {
        position: Vec3::new(OUTSIDE as f32 + 0.5, 0.0, 0.5),
        ..Transform::default()
    };
    ctx.registry
        .borrow_mut()
        .set_component(player, away)
        .unwrap();
    pair.frame();
    assert!(!pair.loading(), "no eye is left in the window");
}

#[test]
fn a_load_beside_with_no_seam_takes_its_whole_maps_size() {
    let test = "a_load_beside_with_no_seam_takes_its_whole_maps_size";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    begin_beside(&mut pair.app, &entered, |_| {});
    pair.until("the held bundle", |pair| held(&pair.app));
    assert_eq!(pair.layers_of(held_set(&pair.app)), WHOLE);
    pair.eye = OUTSIDE;
    pair.frames(10);
    assert!(held(&pair.app), "no window rules it");
    assert_eq!(pair.sizes, [WHOLE]);
}

#[test]
fn a_level_held_at_the_next_seam_takes_over_without_a_regrow_to_the_whole_map() {
    let test = "a_level_held_at_the_next_seam_takes_over_without_a_regrow_to_the_whole_map";
    let left = case("left", add_two_windows);
    let (first, second) = (
        entry_case(),
        case("second", |world| {
            add_window(world, 3);
            world.seams.seams[0].name = OTHER_SEAM.to_owned();
        }),
    );
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    // Too little for the pools of both levels beside.
    let target = tight(&pair);
    pair.set_target(target);
    let capture = LogCapture::start();
    assert!(pair.begin(&first));
    pair.until("the first held bundle", |pair| held(&pair.app));
    pair.causes();
    pair.sizes.clear();
    let superseded = held_set(&pair.app);

    pair.eye = HOP_RING;
    assert!(pair.begin_through(OTHER_SEAM, &second));
    pair.until("the second held bundle", |pair| held(&pair.app));
    assert_ne!(held_set(&pair.app), superseded);
    assert_eq!(pair.causes(), [ChangeCause::FirstAllocation]);
    pair.set_target(u64::MAX);
    pair.until("the second window's size", |pair| {
        pair.layers() == OTHER_EXIT
    });
    pair.frames(10);
    assert_eq!(pair.sizes, [EXIT, OTHER_EXIT]);
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn a_superseding_level_with_no_window_leaves_the_running_one_regrowing_where_the_eye_is() {
    let test =
        "a_superseding_level_with_no_window_leaves_the_running_one_regrowing_where_the_eye_is";
    let left = case("left", add_two_windows);
    let (first, second) = (entry_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&first));
    pair.until("the first held bundle", |pair| held(&pair.app));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
    let capture = LogCapture::start();
    pair.eye = HOP_RING;
    // Its own seam is the first's: it has none of this name.
    assert!(pair.begin_through(OTHER_SEAM, &second));
    pair.until("it is dropped", |pair| !pair.loading());
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    let warned = warnings(&capture);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("has no window at seam"), "{warned:?}");
}

/// The one-cluster level with a window as large as its map.
fn add_sh_window(world: &mut LevelWorld) {
    world.cells[0].is_drawable = true;
    add_window(world, 0);
    let manifest = world.sh_stream_manifest().expect("its SH streams");
    let sh_bound = manifest.cluster_directory().mandatory_bound.clone();
    window_of(world).sh_bound = sh_bound;
}

fn window_of(world: &mut LevelWorld) -> &mut SeamWindowRecord {
    &mut world.seam_windows.as_mut().unwrap().records[0]
}

#[test]
fn a_level_that_streams_only_sh_moves_that_family_alone() {
    let test = "a_level_that_streams_only_sh_moves_that_family_alone";
    let (mut left, mut entered) = (super::sh::sh_case(), super::sh::sh_case());
    left.edit_world = Some(add_sh_window);
    // Its only cell is outside its region: it regrows once it may.
    entered.edit_world = Some(|world| {
        add_sh_window(world);
        window_of(world).region_cells = vec![9];
    });
    let Some((mut app, exit)) = running_level(test, &left) else {
        return;
    };
    let capture = LogCapture::start();
    let set_build = SetBuild::ThroughSeam(Arc::from(SEAM));
    begin_beside_building(&mut app, &entered, set_build, |_| {});
    run_running_until(&mut app, &exit, "the held bundle", held, |_, _| {});
    let at_window = |app: &App| app.seam_pools.at_window_size();
    // At window size from the ask, and done once the renderer has none.
    let shrunk = |app: &App| {
        let set = active_set(app).expect("a running level");
        let step = app.renderer.as_ref().unwrap().sh_pool_step(set);
        at_window(app) && step.expect("a pool").is_none()
    };
    run_running_until(&mut app, &exit, "its window's size", shrunk, |_, _| {});
    commit_held(&mut app);
    running_frame(&mut app, &exit).expect("Running");
    assert!(at_window(&app), "the level left still holds its pools");
    let whole = |app: &App| !at_window(app);
    run_running_until(&mut app, &exit, "its whole map's size", whole, |_, _| {});
    assert_eq!(warnings(&capture), [""; 0]);
}
