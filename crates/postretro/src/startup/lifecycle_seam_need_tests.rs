//! A growth the local eye needs with a level held beside: grown where it fits,
//! the held level released where it does not, neither with a swap queued.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use super::*;

#[test]
fn a_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size() {
    let test = "a_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let target = tight(&pair);
    pair.set_target(target);
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.sizes.clear();

    let capture = LogCapture::start();
    // Too little for any growth beside the held level.
    let full = pair.held_bytes() + LAYER_BYTES;
    pair.set_target(full);
    pair.eye = CROWDED;
    pair.until("the held level released", |pair| !pair.loading());
    pair.until("the growth", |pair| pair.need_growths() == 1);
    let grown = pair.layers();
    assert!(grown > EXIT);
    let (release, growth) = release_and_growth_warnings(&capture);
    assert_eq!(release.len(), 1, "{release:?}");
    let map = entered.map.display().to_string();
    assert!(release[0].contains(&map) && release[0].contains("lightmap pools"));
    assert!(release[0].contains("bytes"), "{release:?}");
    assert_eq!(growth.len(), 1, "the net's own, its eye in the window");
    assert!(
        growth[0].contains("The lightmap pool grew to"),
        "{growth:?}"
    );

    // Held again, the shrink stops where the need took it.
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.set_target(u64::MAX);
    pair.eye = REGION;
    let again = entry_case();
    assert!(pair.begin(&again));
    pair.until("the next held bundle", |pair| held(&pair.app));
    pair.until("the size the need left", |pair| pair.layers() == grown);
    pair.frames(20);
    assert_eq!(pair.layers(), grown);
    assert_eq!(release_and_growth_warnings(&capture).0.len(), 1);

    // The window rule ends it.
    pair.eye = OUTSIDE;
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.until("the last level gone", |pair| {
        !pair.renderer().guards_residency()
    });
    pair.eye = REGION;
    assert!(pair.begin(&again));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
}

#[test]
fn a_need_past_the_window_grows_beside_a_held_level_that_is_kept_without_a_warning() {
    let test = "a_need_past_the_window_grows_beside_a_held_level_that_is_kept_without_a_warning";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.until("its window's size", |pair| pair.layers() == EXIT);
    pair.causes();
    // Room for what the need takes, and not for the regrow that would take it
    // in.
    let growth_only = pair.target_with_room_for(6 * LAYER_BYTES + LAYER_BYTES / 2);
    pair.set_target(growth_only);
    let capture = LogCapture::start();
    // Someone else keeps it: here a crossing that waits.
    pair.app.seam_pools.set_crossing(Crossing {
        wait_open: true,
        swap_queued: false,
    });
    pair.eye = OUTSIDE;
    pair.until("the growth", |pair| pair.need_growths() == 1);
    pair.frames(10);
    assert!(held(&pair.app));
    pair.set_target(u64::MAX);
    pair.until("its whole map's size", |pair| pair.layers() == WHOLE);
    pair.frames(4);
    assert!(held(&pair.app));
    assert_eq!(
        pair.causes(),
        [ChangeCause::RunningNeed, ChangeCause::Regrow]
    );
    assert_eq!(warnings(&capture), [""; 0]);
}

// The local eye is past the window, and a joined player still in it or a
// crossing that waits keeps the level: neither outranks what the eye draws, and
// the growth, expected there, warns of nothing once the level is gone.
#[test]
fn a_need_past_the_window_that_does_not_fit_releases_a_level_kept_for_another_reason() {
    let test = "a_need_past_the_window_that_does_not_fit_releases_a_level_kept_for_another_reason";
    let (left, entered) = (exit_case(), entry_case());
    for wait_open in [false, true] {
        let Some(mut pair) = Pair::start(test, &left) else {
            return;
        };
        let target = tight(&pair);
        pair.set_target(target);
        assert!(pair.begin(&entered));
        pair.until("the held bundle", |pair| held(&pair.app));
        if wait_open {
            pair.app.seam_pools.set_crossing(Crossing {
                wait_open,
                swap_queued: false,
            });
        } else {
            joined_player_at(&mut pair.app, REGION as f32 + 0.5);
        }
        // Too little for any growth beside the held level.
        let full = pair.held_bytes() + LAYER_BYTES;
        pair.set_target(full);
        pair.causes();
        let capture = LogCapture::start();
        pair.eye = OUTSIDE;
        pair.frame();
        assert!(held(&pair.app), "no eye's place lets it go");
        pair.until("the held level released", |pair| !pair.loading());
        let deadline = Instant::now() + PATIENCE;
        while pair.layers() != WHOLE || !pair.resident() {
            assert!(Instant::now() < deadline, "at {:?}", pair.sizes);
            assert!(
                pair.layers() == EXIT || !pair.renderer().guards_residency(),
                "it grew beside a level still leaving"
            );
            pair.frame();
        }
        assert!(pair.causes().is_empty(), "nothing was let start beside it");
        let (release, rest) = release_and_growth_warnings(&capture);
        assert_eq!(release.len(), 1, "{release:?}");
        let map = entered.map.display().to_string();
        assert!(release[0].contains(&map), "{release:?}");
        assert_eq!(rest, [""; 0]);
    }
}

#[test]
fn a_need_that_does_not_fit_with_a_swap_queued_releases_nothing() {
    let test = "a_need_that_does_not_fit_with_a_swap_queued_releases_nothing";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    let target = tight(&pair);
    pair.set_target(target);
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    let full = pair.held_bytes() + LAYER_BYTES;
    pair.set_target(full);
    let capture = LogCapture::start();
    pair.app.seam_pools.set_crossing(Crossing {
        wait_open: false,
        swap_queued: true,
    });
    pair.eye = OUTSIDE;
    pair.frames(60);
    assert!(held(&pair.app));
    assert_eq!((pair.layers(), pair.need_growths()), (EXIT, 0));
    let records = capture.records();
    let refused = records
        .iter()
        .filter(|record| record.message.contains("swap queued"));
    assert_eq!(refused.count(), 1);
    let warned = warnings(&capture);
    assert!(
        !warned
            .iter()
            .any(|line| line.contains("released") || line.contains("grew")),
        "{warned:?}"
    );
}

/// Every growth line the net logged.
fn growths_told(capture: &LogCapture) -> usize {
    let lines = warnings(capture);
    lines
        .iter()
        .filter(|line| line.contains("The lightmap pool grew to"))
        .count()
}

// What the held level settles on may be past its window. Its whole map's size is
// what it expects; past even that, something was compiled wrong.
#[test]
fn a_held_levels_growth_warns_only_past_its_whole_maps_size() {
    let test = "a_held_levels_growth_warns_only_past_its_whole_maps_size";
    let left = exit_case();
    let one_layer = |world: &mut LevelWorld| add_window(world, 1);
    let within = case("entered", one_layer);
    let past = case_with("entered, its bound too small", write_least_bound, one_layer);
    for (entered, told) in [(&within, 0), (&past, 1)] {
        let Some(mut pair) = Pair::start(test, &left) else {
            return;
        };
        assert!(pair.begin(entered));
        pair.until("the held bundle", |pair| held(&pair.app));
        let beside = held_set(&pair.app);
        let small = pair.layers_of(beside);
        let capture = LogCapture::start();
        pair.settled_on = Some(CROWDED);
        pair.until("its growth", |pair| pair.layers_of(beside) > small);
        pair.until("the growth over", |pair| pair.changing(beside) == 0);
        pair.frames(4);
        assert!(held(&pair.app));
        assert_eq!(growths_told(&capture), told, "{}", entered.label);
        assert_eq!(warnings(&capture).len(), told, "{}", entered.label);
    }
}

// Once it runs, its eye is in the window it was sized for: a demand past that is
// a surprise again.
#[test]
fn a_level_entered_warns_of_a_growth_in_its_window_however_quiet_it_was_while_held() {
    let test = "a_level_entered_warns_of_a_growth_in_its_window_however_quiet_it_was_while_held";
    let left = exit_case();
    let entered = case("entered", |world| {
        add_window(world, 1);
        let records = &mut world.seam_windows.as_mut().unwrap().records;
        records[0].region_cells = vec![REGION, CROWDED];
    });
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    pair.frames(4);
    commit_held(&mut pair.app);
    pair.until("the region resident", |pair| pair.resident());
    let small = pair.layers();
    let capture = LogCapture::start();
    pair.eye = CROWDED;
    pair.until("its growth", |pair| pair.need_growths() == 1);
    pair.frames(4);
    assert!(pair.layers() > small);
    assert_eq!(growths_told(&capture), 1);
}
