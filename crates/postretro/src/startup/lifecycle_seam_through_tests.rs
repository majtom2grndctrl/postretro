//! A player walks through a seam between two streaming levels and back, on a
//! real offscreen renderer: every step from the region that loads the level
//! beyond to the frame it draws goes the way play does, and no loading screen
//! stands between the two.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use glam::Vec3;
use postretro_foundation::Seat;
use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_level_loader::LevelWorld;
use postretro_telemetry::Kind;

use super::super::super::super::super::lifecycle_test_fixtures::{
    lifecycle_events, payload_generation, telemetry_hub,
};
use super::super::super::super::super::seam_test_fixtures::{
    descriptors, local_pawn, place, place_spawn_points, spawn_points, spawn_seat_pawn, transform,
    trigger_tick,
};
use super::level::middle_of;
use super::prefetch::settled;
use super::walk::lit;
use super::*;
use crate::seam_transition::Holder;

/// Each seam's cell is a closed room: no eye in it sees past it.
pub(super) fn closed(world: &mut LevelWorld) {
    lit(world);
    place_spawn_points(world, &spawn_points(1));
    let windows = world.seam_windows.as_ref().expect("it has windows");
    let seams = windows.records.iter().flat_map(|record| &record.seam_cells);
    for &cell in seams {
        world.cells[cell as usize].portal_ref_count = 0;
    }
}

pub(super) fn shut_off(case: CommitCase) -> CommitCase {
    CommitCase {
        edit_world: Some(closed),
        ..case
    }
}

/// A body that stands in the seam of `cell`.
pub(super) fn in_the_seam_of(cell: u32) -> Vec3 {
    Vec3::new(middle_of(cell), 1.2, 0.5)
}

impl Walk {
    fn app(&mut self) -> &mut App {
        &mut self.pair.app
    }

    /// The local player's pawn, their eye still where the walk looks from.
    pub(super) fn stand_host(&mut self, position: Vec3) {
        let app = &self.pair.app;
        place(app, local_pawn(app), position, 0.0, Vec3::ZERO);
    }

    /// A tick sets off what the host walked into, and a frame plays.
    fn step(&mut self) {
        trigger_tick(self.app());
        self.frame();
        assert_eq!(self.pair.app.boot_state, BootState::Running);
        assert!(self.pair.app.loading_screen_progress().is_none());
        assert!(self.pair.app.level_requests.is_empty());
    }

    fn swap_queued(&self) -> bool {
        self.pair.app.seam_transition.swap_queued()
    }
}

/// Players spawn as `player`, the host's pawn at `position`.
pub(super) fn seat_the_host(app: &mut App, position: Vec3) {
    let ctx = script_ctx(app);
    ctx.data_registry.borrow_mut().entities = descriptors();
    let session = app.session.as_mut().unwrap();
    session.seat_table = Some(crate::netcode::SeatTable::local_only());
    let pawn = spawn_seat_pawn(app, Seat(0), position, 0.0);
    let mut registry = ctx.registry.borrow_mut();
    registry.mark_local_player_pawn(pawn).unwrap();
}

#[test]
fn a_player_walks_through_a_seam_and_back_with_no_loading_screen_between() {
    let test = "a_player_walks_through_a_seam_and_back_with_no_loading_screen_between";
    let left = shut_off(left_case_at(REGION));
    let entered = shut_off(entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    seat_the_host(walk.app(), in_the_seam_of(OUTSIDE));
    let capture = LogCapture::start();
    let (hub, _scope) = telemetry_hub();
    // Which load each build of a level's geometry was told of under.
    let builds_told = || -> Vec<_> {
        let events = lifecycle_events(&hub).into_iter();
        let builds = events.filter(|event| event.kind == Kind::GeometryInstall);
        builds.map(|event| payload_generation(&event)).collect()
    };
    let mut from = (REGION, OUTSIDE);
    for (beyond, to) in [
        (&entered, (ENTRY_REGION, ENTRY_HOP_RING)),
        (&left, (REGION, OUTSIDE)),
    ] {
        walk.pair.play_toward(beyond);
        walk.look_from(from.0);
        let gone = walk.pair.running();
        walk.until("the level beyond settled", settled);
        let checks = walk.pair.app.level_loads.test.commit_checks;
        let held = walk.beside().unwrap();
        let load = walk.pair.app.level_loads.active().unwrap().generation;
        let told = builds_told();
        // Held for as long as nobody goes through.
        for _ in 0..5 {
            walk.step();
            assert!(!walk.swap_queued());
        }
        walk.stand_host(in_the_seam_of(from.0));
        walk.step();
        assert!(walk.swap_queued(), "nothing holds it");
        assert_eq!(walk.pair.running(), gone);
        assert!(walk.pool_bytes(gone) > 0);
        assert_eq!(builds_told(), told, "nothing before it swaps");

        walk.swap(to.0);
        assert_eq!(builds_told(), [told, vec![Some(load)]].concat());
        assert_eq!(walk.pair.running(), held, "the set that settled, as it is");
        assert_eq!(walk.pair.app.boot_state, BootState::Running);
        assert!(walk.resident(), "all its first frame draws from was there");
        assert_eq!(walk.pair.app.level_loads.test.commit_checks, checks);
        let app = &walk.pair.app;
        let body = transform(app, local_pawn(app)).position;
        assert!(body.distance(in_the_seam_of(to.0)) < 1e-3, "{body}");

        // They stand in the door they came by, and walk on.
        while walk.pair.app.swap_under_way().is_some() {
            walk.step();
        }
        let swap = walk.pair.app.level_loads.test.ended_swap.take().unwrap();
        assert_eq!((swap.stopped_by, swap.incomplete_entries), (None, 0));
        for _ in 0..5 {
            walk.step();
            assert!(!walk.swap_queued() && !walk.pair.app.seam_transition.wait_open());
        }
        walk.stand_host(in_the_seam_of(to.1));
        walk.step();
        from = to;
        // The way back loads only now that the test names it.
        walk.pair
            .app
            .end_prefetch(crate::seam_transition::PrefetchEnd::WindowEmpty);
    }
    let swaps = capture.records();
    let swaps = swaps.iter().filter(|line| line.message.contains("[Swap] "));
    assert_eq!(swaps.count(), 2);
    assert_eq!(warnings(&capture), NONE);
}

/// [`entered_case`], its seam four cells long. The third sees into the one on
/// either side of it, and neither of those sees on.
fn entered_by_a_long_seam() -> CommitCase {
    CommitCase {
        edit_world: Some(|world| {
            lit(world);
            place_spawn_points(world, &spawn_points(1));
            for room in [ENTRY_REGION - 1, ENTRY_REGION + 1] {
                world.cells[room as usize].portal_ref_count = 0;
            }
            let record = &mut world.seam_windows.as_mut().unwrap().records[0];
            let seam: Vec<u32> = (0..=ENTRY_REGION + 1).collect();
            record.window_cells = seam.clone();
            (record.region_cells, record.seam_cells) = (seam.clone(), seam);
        }),
        ..entered_case(SEAM)
    }
}

/// What the running level shows the camera, ascending.
fn cells_in_view(app: &App) -> Vec<u32> {
    let seen = crate::render_preparation::VisibleRenderPreparation::for_level(
        app.level.as_ref().unwrap(),
        app.camera.position,
        app.camera.view_projection(),
        &[],
        false,
        &mut Default::default(),
        postretro_visibility::TimingGate::OFF,
    );
    match seen.visible_cells {
        VisibleCells::Culled(cells) => cells,
        VisibleCells::DrawAll => panic!("the level has cells"),
    }
}

// The held level settles on all its seam's cells can see, whichever way a player
// faces as they arrive.
#[test]
fn a_player_who_turns_round_on_the_swap_frame_draws_nothing_that_is_missing() {
    let test = "a_player_who_turns_round_on_the_swap_frame_draws_nothing_that_is_missing";
    let left = shut_off(left_case_at(REGION));
    let entered = entered_by_a_long_seam();
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    seat_the_host(walk.app(), in_the_seam_of(OUTSIDE));
    walk.pair.play_toward(&entered);
    walk.until("the level beyond settled", settled);
    let set = walk.beside().unwrap();
    walk.app().camera.yaw = std::f32::consts::FRAC_PI_2;
    walk.stand_host(in_the_seam_of(REGION));
    walk.step();
    let holders = walk.pair.app.seam_transition.wait_holders();
    assert!(walk.swap_queued(), "{holders:?}");

    let app = walk.app();
    let input = &mut app.session.as_mut().unwrap().input_system;
    input.handle_mouse_delta(1.0, 0.0);
    let a_step = input.drain_look_inputs().yaw_delta(0.0);
    input.handle_mouse_delta(f64::from(std::f32::consts::PI / a_step), 0.0);
    app.change_levels();
    assert_eq!(active_set(app), Some(set), "it swapped");
    // The level left is freed on a later frame, off this thread.
    assert!(app.stage_retirements.holds_a_level_set());
    let ahead = cells_in_view(app);
    assert_eq!(ahead, [ENTRY_REGION - 1, ENTRY_REGION]);
    let look = app
        .session
        .as_mut()
        .unwrap()
        .input_system
        .drain_look_inputs();
    let ctx = script_ctx(app);
    crate::life_state_eye::apply_look(
        &ctx.registry.borrow(),
        &mut app.camera,
        look.yaw_delta(0.0),
        0.0,
    );
    let behind = cells_in_view(app);
    assert_eq!(behind, [ENTRY_REGION, ENTRY_REGION + 1]);

    walk.pair.frame_that_draws(behind);
    let load = walk.pair.app.running_level_streaming().unwrap();
    assert_eq!(load.last_frame_lightmap_misses(), Some(0));
    assert_eq!(load.last_frame_sh_misses(), Some(0));
    let probes = load.probe().expect("its probes stream").controller();
    let counters = probes.counters(ReflectionProbeClass::Water);
    assert_eq!(counters.last_frame_drawn_not_resident, 0);
}

// The body is in the seam and the eye is not in its region: the wait loads the
// level, whose pools wait until the eye gives the running one leave to shrink.
#[test]
fn a_wait_with_its_eye_out_of_the_region_loads_beside_a_level_that_stays_whole() {
    let test = "a_wait_with_its_eye_out_of_the_region_loads_beside_a_level_that_stays_whole";
    let left = shut_off(left_case_at(REGION));
    let entered = shut_off(entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let target = least_target(&mut walk, &entered);
    walk.regrow_alone();
    walk.set_target(target);
    // It was asked for by eye until now.
    walk.pair.app.seam_transition = Default::default();
    walk.sizes.clear();
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let capture = LogCapture::start();
    seat_the_host(walk.app(), in_the_seam_of(OUTSIDE));
    walk.pair.play_toward(&entered);
    walk.look_from(HOP_RING);
    // The wait's clock is another test's: this one's load takes what it takes.
    walk.pair.app.level_loads.test.evaluated_at = Some(Instant::now());
    walk.step();
    assert!(!walk.pair.loading(), "no eye is in the region");
    walk.stand_host(in_the_seam_of(REGION));
    walk.step();
    assert!(walk.pair.app.seam_transition.wait_open());
    walk.until_beside_waits_for_its_pools();
    #[cfg(feature = "observe-live")]
    {
        use crate::observability::HeldPhase;
        let dump = walk.pair.app.transition_dump(Instant::now());
        assert_eq!(dump.held.map(|held| held.phase), Some(HeldPhase::Loading));
    }
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes, [sizes.whole], "it shrinks for no eye out there");
    assert_eq!(
        walk.pair.app.seam_transition.wait_holders(),
        [Holder::NotReady]
    );

    walk.look_from(REGION);
    walk.until("the swap queued", Walk::swap_queued);
    assert_eq!(walk.sizes_now(), sizes.window);
    walk.swap(ENTRY_REGION);
    assert!(walk.resident());
    assert!(walk.pair.app.level_requests.is_empty());
    assert_eq!(warnings(&capture), NONE);
}

// Beside a level that stays at its window's size, wherever the eye goes for a
// while, and on to the level the way back leads to.
#[test]
fn a_regrow_that_waits_for_room_holds_no_swap_and_the_way_back_waits_for_the_level_left() {
    let test =
        "a_regrow_that_waits_for_room_holds_no_swap_and_the_way_back_waits_for_the_level_left";
    let left = shut_off(left_case_at(REGION));
    let entered = shut_off(entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let window = SeamSizes::left(walk.world(), SEAM).window;
    let target = least_target(&mut walk, &entered);
    walk.regrow_alone();
    walk.set_target(target);
    seat_the_host(walk.app(), in_the_seam_of(OUTSIDE));
    let capture = LogCapture::start();
    walk.hold(&entered);
    walk.look_from(HOP_RING);
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes_now(), window, "the regrow does not fit");
    walk.look_from(REGION);
    walk.stand_host(in_the_seam_of(REGION));
    walk.step();
    assert!(walk.swap_queued());

    let gone = walk.pair.running();
    walk.set_target(u64::MAX);
    walk.swap(ENTRY_REGION);
    walk.pair.play_toward(&left);
    // The first frame over there picked the way back already.
    assert!(walk.pool_bytes(gone) > 0);
    walk.until_after(gone, "the way back held", |walk| held(&walk.pair.app));
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_wait_and_its_window_that_empty_on_one_tick_end_in_that_order_with_no_loading_screen() {
    let test =
        "a_wait_and_its_window_that_empty_on_one_tick_end_in_that_order_with_no_loading_screen";
    let left = shut_off(left_case_at(REGION));
    let entered = shut_off(entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let (hub, _scope) = telemetry_hub();
    seat_the_host(walk.app(), in_the_seam_of(OUTSIDE));
    walk.pair.play_toward(&entered);
    walk.stand_host(in_the_seam_of(REGION));
    walk.step();
    assert!(walk.pair.app.seam_transition.wait_open());
    // The body alone in the seam keeps the level beyond.
    walk.look_from(OUTSIDE);
    for _ in 0..10 {
        walk.step();
        assert!(walk.pair.loading() && walk.pair.app.seam_transition.wait_open());
    }
    walk.stand_host(in_the_seam_of(OUTSIDE));
    walk.step();
    assert!(!walk.pair.loading());
    let ends: Vec<_> = lifecycle_events(&hub)
        .into_iter()
        .filter_map(|event| Some((event.kind, event.payload["reason"].as_str()?.to_owned())))
        .collect();
    let expected = [
        (Kind::TransitionWait, "seam_empty".to_owned()),
        (Kind::TransitionPrefetch, "window_empty".to_owned()),
    ];
    assert_eq!(ends, expected);
    for _ in 0..10 {
        walk.step();
    }
}
