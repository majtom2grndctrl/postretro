//! A seam between two streaming levels that gives up and crosses behind a
//! loading screen, on a real offscreen renderer: the load ahead of it goes on
//! with all it has, and the pools it lacks or that must grow come once those of
//! the level left are gone.
//! See: context/lib/boot_sequence.md §4 (Commit orders) · context/lib/rendering_pipeline.md §4 (Fit guard)

use postretro_render_cpu::seam_window::SeamWindow;

use super::super::super::super::super::seam_prefetch_test_fixtures::seat_guest;
use super::super::super::super::super::seam_test_fixtures::{
    place_spawn_points, spawn_points, trigger_tick,
};
use super::level::{CELLS, Weight};
use super::prefetch::settled;
use super::through::{closed, in_the_seam_of, seat_the_host, shut_off};
use super::*;
use crate::startup::level_loads::ActivePhase;
use crate::startup::settle_decision::SETTLE_TIMEOUT;

/// The next level's dense cell, in no seam's window.
const LAST: u32 = CELLS - 1;

/// The level at one side of the seam running with its host in the seam, the
/// level beyond picked by the eye. The running one has played for five minutes.
fn at_the_seam(test: &str) -> Option<Walk> {
    let left = shut_off(left_case_at(REGION));
    let mut walk = Walk::start(test, &left, OUTSIDE)?;
    let app = &mut walk.pair.app;
    app.presentation.script_time = 300.0;
    app.session.as_mut().unwrap().streaming.set_clock(300.0);
    seat_the_host(app, in_the_seam_of(REGION));
    walk.look_from(REGION);
    walk.until("what the region needs", Walk::resident);
    // Its seam led to no level until now.
    walk.pair.app.seam_transition = Default::default();
    Some(walk)
}

fn streaming_clock(walk: &Walk) -> f64 {
    let session = walk.pair.app.session.as_ref().unwrap();
    session.streaming.clock_seconds()
}

impl Walk {
    /// The next redraw crosses the seam with the load beside, whatever it does.
    fn ask_for_a_loading_screen(&mut self) {
        let app = &mut self.pair.app;
        let load = app.level_loads.active().expect("a load beside the level");
        let generation = load.generation;
        app.request_seam_change(0, Some(generation));
    }

    /// Loading frames from the fallback asked for to the next level's commit,
    /// its eye then in `eye`. One load goes on, no pool of the level left lands
    /// anything, and no pool of the next begins or changes before they are gone.
    /// Returns the sizes the next level's pools stood at.
    fn fall_back(&mut self, eye: u32) -> Vec<walk::Sizes> {
        assert_eq!(self.pair.app.level_requests.len(), 1);
        let exit = TestExit::default();
        let left = self.pair.running();
        let next = self.beside();
        let mut loads = dispatched(&self.pair.app);
        let load = self.pair.app.level_loads.active().expect("a load beside");
        if matches!(load.phase, ActivePhase::Queued) {
            loads.push(load.generation);
        }
        let clock = streaming_clock(self);
        let under_way = next.map_or(0, |set| self.changing(set));
        let first = next.map(|set| self.pool_bytes(set));
        let mut held_by_left = self.pool_bytes(left);
        let mut sizes = Vec::new();
        let deadline = Instant::now() + PATIENCE;
        loop {
            frame(&mut self.pair.app, &exit);
            self.paint_a_loading_frame(&exit);
            let app = &self.pair.app;
            assert!(
                Instant::now() < deadline,
                "no commit: {:?}",
                app.level_loads
            );
            if app.boot_state == BootState::Running {
                break;
            }
            assert_eq!(app.boot_state, BootState::Loading);
            assert!(app.loading_screen_progress().is_some());
            let load = app.level_loads.active().expect("the load");
            let runs = !matches!(load.phase, ActivePhase::Queued);
            assert_eq!(load.error_capture_armed, runs);
            let bytes = self.pool_bytes(left);
            assert!(bytes <= held_by_left, "the level left made pools");
            held_by_left = bytes;
            if let Some(set) = self.behind_the_loading_screen() {
                if bytes > 0 && under_way == 0 {
                    assert_eq!(self.pool_bytes(set), first.unwrap_or(0));
                }
                let now = held(&self.pair.app).then(|| self.sizes_of(set));
                if now.is_some() && sizes.last() != now.as_ref() {
                    sizes.extend(now);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let app = &self.pair.app;
        assert_eq!(dispatched(app), loads, "one load in all");
        assert_eq!(app.presentation.script_time, 0.0, "the scene's restarts");
        assert!(streaming_clock(self) > clock, "streaming's does not");
        assert_eq!(app.seam_transition.prefetch(), None);
        self.pair.eye = eye;
        self.entered(Weight::Heavier);
        sizes
    }

    /// What a loading screen presents while the load runs: the GPU's finished
    /// work is seen there, so memory let go leaves the ledger.
    fn paint_a_loading_frame(&mut self, exit: &TestExit) {
        let app = &mut self.pair.app;
        if app.boot_state != BootState::Loading || held(app) {
            return;
        }
        app.renderer.as_mut().unwrap().skip_next_surface_acquire();
        let clear = crate::render::SPLASH_CLEAR_COLOR;
        app.present_world_less_frame(exit, Instant::now(), Default::default(), clear, false);
    }

    /// The set of the load behind the loading screen, once it has one.
    fn behind_the_loading_screen(&self) -> Option<LevelSetId> {
        let loads = &self.pair.app.level_loads;
        assert!(!loads.beside_active());
        if held(&self.pair.app) {
            return Some(held_set(&self.pair.app));
        }
        loads.staged().and_then(|stages| stages.set())
    }

    /// The level entered regrows once the eye leaves the region it came in by.
    fn regrows_past_its_region(&mut self) {
        let sizes = SeamSizes::entered(self.world(), SEAM);
        self.frames(LONG_WAIT);
        assert!(self.pair.app.seam_pools.at_window_size());
        assert_eq!(self.sizes, [sizes.window], "the eye is in the region");
        self.look_from(ENTRY_HOP_RING);
        self.until("its whole map's size", |walk| {
            walk.sizes_now() == sizes.whole
        });
        self.until("what the eye needs", Walk::resident);
    }
}

// Its pools never fit beside the level it leaves, so ten seconds go by.
#[test]
fn a_load_still_without_pools_gets_them_behind_the_loading_screen_and_reads_nothing_again() {
    let test =
        "a_load_still_without_pools_gets_them_behind_the_loading_screen_and_reads_nothing_again";
    let Some(mut walk) = at_the_seam(test) else {
        return;
    };
    let entered = shut_off(entered_case(SEAM));
    let capture = LogCapture::start();
    walk.set_target(0);
    let from = Instant::now();
    walk.pair.app.level_loads.test.evaluated_at = Some(from);
    walk.pair.play_toward(&entered);
    trigger_tick(&mut walk.pair.app);
    walk.frame();
    assert!(walk.pair.app.seam_transition.wait_open());
    walk.until_beside_waits_for_its_pools();
    let set = walk.beside().unwrap();
    // The body alone in the seam has held the load since.
    walk.look_from(OUTSIDE);
    walk.pair
        .app
        .seam_transition
        .wait_has_lasted(SETTLE_TIMEOUT);
    trigger_tick(&mut walk.pair.app);
    walk.frame();
    assert!(!walk.pair.app.seam_transition.wait_open());
    capture.assert_logged_once(log::Level::Warn, "crosses behind a loading screen");

    let sizes = walk.fall_back(ENTRY_REGION);
    assert_eq!(walk.pair.running(), set, "the set it was building");
    let entry = SeamSizes::entered(walk.world(), SEAM);
    assert_eq!(sizes, [entry.window], "all it settled on fits there");
    assert!(walk.resident(), "its first frame has all it draws from");
    walk.pair.stop_loading_ahead();
    walk.regrows_past_its_region();
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_shrink_under_way_as_the_seam_gives_up_ends_with_its_level() {
    let test = "a_shrink_under_way_as_the_seam_gives_up_ends_with_its_level";
    let Some(mut walk) = at_the_seam(test) else {
        return;
    };
    let entered = shut_off(entered_case(SEAM));
    let capture = LogCapture::start();
    walk.pair.play_toward(&entered);
    let running = walk.pair.running();
    walk.until("a shrink", |walk| walk.changing(running) > 0);
    assert!(!held(&walk.pair.app));
    walk.ask_for_a_loading_screen();
    walk.fall_back(ENTRY_REGION);
    assert!(walk.resident());
    assert_eq!(warnings(&capture), NONE);
}

// No frame saw its stages tell its window: all of them came between two.
#[test]
fn a_load_first_seen_ready_still_regrows_in_play() {
    let Some(mut walk) = at_the_seam("a_load_first_seen_ready_still_regrows_in_play") else {
        return;
    };
    let entered = shut_off(entered_case(SEAM));
    walk.pair.play_toward(&entered);
    walk.until("the level beyond settled", settled);
    let exit = Arc::new(SeamWindow::of_level(walk.world(), SEAM).unwrap());
    let running = Some(walk.pair.running());
    let app = &mut walk.pair.app;
    let generation = app.level_loads.active().unwrap().generation;
    app.seam_pools.hold(running, generation, exit);
    walk.ask_for_a_loading_screen();
    walk.fall_back(ENTRY_REGION);
    walk.pair.stop_loading_ahead();
    walk.regrows_past_its_region();
}

#[test]
fn a_load_that_never_began_makes_its_pools_for_its_whole_map() {
    let test = "a_load_that_never_began_makes_its_pools_for_its_whole_map";
    let Some(mut walk) = at_the_seam(test) else {
        return;
    };
    let entered = shut_off(entered_case(SEAM));
    walk.pair.play_toward(&entered);
    walk.until("the load begun", |walk| walk.pair.loading());
    // The next waits for the stages of this one to end.
    assert!(walk.pair.begin(&entered));
    let load = walk.pair.app.level_loads.active().expect("the next load");
    assert!(matches!(load.phase, ActivePhase::Queued));
    walk.ask_for_a_loading_screen();
    let sizes = walk.fall_back(ENTRY_REGION);
    let whole = whole_map(walk.world());
    let sized = windowed(walk.world());
    assert_eq!(sizes.len(), 1);
    assert_eq!(
        sizes[0].0,
        sized.lightmap.unwrap().layers_at(whole.0).lightmap
    );
    assert!(!walk.pair.app.seam_pools.at_window_size());
    assert!(walk.resident());
}

/// The level beyond, whose one start is in its dense last cell.
fn started_far_from_the_seam() -> CommitCase {
    CommitCase {
        edit_world: Some(|world| {
            closed(world);
            let mut start = spawn_points(1);
            start[0].origin = in_the_seam_of(LAST);
            place_spawn_points(world, &start);
        }),
        ..entered_case(SEAM)
    }
}

// The host stands outside the seam by then, so the next level's first frame is
// at its start, which its window's pools have no room for.
#[test]
fn a_held_level_grows_for_where_its_players_land_once_the_level_left_is_gone() {
    let test = "a_held_level_grows_for_where_its_players_land_once_the_level_left_is_gone";
    for already_grows in [false, true] {
        let Some(mut walk) = at_the_seam(test) else {
            return;
        };
        let entered = started_far_from_the_seam();
        walk.pair.play_toward(&entered);
        walk.until("the level beyond settled", settled);
        let set = walk.beside().unwrap();
        let window = walk.sizes_of(set);
        walk.stand_host(in_the_seam_of(OUTSIDE));
        if already_grows {
            // Someone else goes through, so the host would take the start.
            seat_guest(&mut walk.pair.app, in_the_seam_of(REGION), 0.0);
            walk.until("a growth beside the level", |walk| walk.changing(set) > 0);
        }
        // One already under way has warned of all it takes past the whole map.
        let capture = LogCapture::start();
        walk.ask_for_a_loading_screen();
        let sizes = walk.fall_back(LAST);
        assert_eq!(walk.pair.running(), set);
        assert!(walk.resident(), "it settled where the eye is");
        assert_eq!(sizes[0], window, "{sizes:?}");
        let grown = *sizes.last().unwrap();
        assert!(grown.1 > window.1, "{sizes:?}");
        assert_eq!(warnings(&capture), NONE);
    }
}
