//! Two levels of a seam that stream SH and lightmap both, against a memory
//! target only their windows fit: what each step of a crossing leaves in the
//! ledger, from the running level at its whole map's size back to it.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_memory::Family;
use postretro_render_cpu::fit_guard::ChangeCause;

use super::*;
use crate::render::LightmapPoolResize;
use crate::session::level_streaming::settle::ResourceSettle;
use crate::streaming::request::StreamResource;

#[path = "lifecycle_seam_fallback_tests.rs"]
mod fallback;
#[path = "lifecycle_seam_level_test_fixture.rs"]
mod level;
#[path = "lifecycle_seam_prefetch_tests.rs"]
mod prefetch;
#[path = "lifecycle_seam_promotion_tests.rs"]
mod promotion;
#[path = "lifecycle_seam_sh_tests.rs"]
mod sh_pools;
#[path = "lifecycle_seam_stress_pair_tests.rs"]
mod stress_pair;
#[path = "lifecycle_seam_through_tests.rs"]
mod through;
#[path = "lifecycle_seam_turnaround_tests.rs"]
mod turnaround;
#[path = "lifecycle_seam_walk_test_fixture.rs"]
mod walk;

use walk::{
    ENTRY_HOP_RING, ENTRY_REGION, HOP_RING, LONG_WAIT, OUTSIDE, REGION, STEP, SeamSizes, Walk,
    entered_case, left_case, left_case_at, whole_map, window, windowed,
};

const NONE: [&str; 0] = [];

/// More than [`least_target`] is above what the pools it was found for need.
const PAST_THE_LEAST: u64 = 2 * (STEP + CAPTURE_BYTES);

/// Both shrinks of the level left, then the pools of the one entered.
const ENTRY: [ChangeCause; 3] = [
    ChangeCause::Shrink,
    ChangeCause::Shrink,
    ChangeCause::FirstAllocation,
];

/// From one size to another, the lightmap's pools first or the SH's.
fn lightmap_first(from: (u32, u32), to: (u32, u32)) -> [(u32, u32); 3] {
    [from, (to.0, from.1), to]
}

fn sh_first(from: (u32, u32), to: (u32, u32)) -> [(u32, u32); 3] {
    [from, (from.0, to.1), to]
}

/// The load beside held, from too little of a target for any change up, and the
/// least at which its pools fit beside both families' window size.
fn least_target(walk: &mut Walk, beside: &CommitCase) -> u64 {
    let sizes = SeamSizes::left(walk.world(), SEAM);
    walk.look_from(REGION);
    walk.until("what the region needs", Walk::resident);
    walk.set_target(0);
    assert!(walk.pair.begin(beside));
    walk.until_beside_waits_for_its_pools();
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes_now(), sizes.whole, "no change fits");

    let held_bytes = walk.held_bytes();
    walk.set_target(held_bytes);
    let running = walk.pair.running();
    walk.raise_target_until("the first shrink", |walk| walk.changing(running) > 0);
    walk.until("the lightmap's window size", |walk| {
        walk.sizes_now().0 == sizes.window.0 && walk.changing(running) == 0
    });
    let whole_sh = walk.bytes(running, Family::Sh);
    walk.until("the window's size", |walk| {
        walk.sizes_now() == sizes.window && walk.changing(running) == 0
    });
    let sh_let_go = whole_sh - walk.bytes(running, Family::Sh);
    walk.frames(LONG_WAIT);
    let beside = walk.beside().expect("the load beside");
    assert_eq!(walk.pool_bytes(beside), 0, "they do not fit yet");
    walk.raise_target_until("its pools", |walk| walk.pool_bytes(beside) > 0);
    let target = walk.target() + CAPTURE_BYTES;
    walk.until("the held level", |walk| held(&walk.pair.app));
    // With the SH still whole they would not fit there.
    assert!(sh_let_go > PAST_THE_LEAST, "{sh_let_go}");
    target
}

#[test]
fn a_crossing_shrinks_a_family_at_a_time_and_both_levels_stay_within_the_target() {
    let test = "a_crossing_shrinks_a_family_at_a_time_and_both_levels_stay_within_the_target";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    assert_eq!(walk.sizes_now(), sizes.whole);
    let capture = LogCapture::start();
    let target = least_target(&mut walk, &entered);
    assert_eq!(walk.pair.causes(), ENTRY);
    walk.set_target(u64::MAX);
    walk.look_from(HOP_RING);
    walk.until("its whole map's size", |walk| {
        walk.sizes_now() == sizes.whole
    });
    walk.look_from(OUTSIDE);
    walk.until("the level beside gone", |walk| {
        !walk.pair.renderer().guards_residency()
    });

    // At that target throughout.
    walk.look_from(REGION);
    walk.until("what the region needs", Walk::resident);
    walk.pair.causes();
    walk.sizes.clear();
    walk.set_target(target);
    walk.pair.settled_on = Some(ENTRY_REGION);
    assert!(walk.pair.begin(&entered));
    walk.until("the held level", |walk| held(&walk.pair.app));
    assert_eq!(walk.pair.causes(), ENTRY);
    assert_eq!(walk.sizes, lightmap_first(sizes.whole, sizes.window));
    let beside = walk.beside().unwrap();
    walk.until("the level beside settled", Walk::beside_settled);
    let entry = {
        let bundle = walk.pair.app.level_loads.held_bundle().unwrap();
        // Its players would arrive in the cell its window lists for the seam.
        let arrival = bundle.arrival_cells().expect("it came through a seam");
        let placed: Vec<u32> = (0..bundle.world.cells.len() as u32)
            .filter(|&cell| arrival.hold(Some(cell)))
            .collect();
        assert_eq!(placed, [ENTRY_REGION]);
        SeamSizes::entered(&bundle.world, SEAM)
    };
    assert_ne!(entry.window, entry.whole);
    assert_eq!(walk.sizes_of(beside), entry.window);

    // Past the region the regrow is wanted, does not fit, and waits.
    walk.look_from(HOP_RING);
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes_now(), sizes.window);
    assert!(held(&walk.pair.app));
    walk.sizes.clear();
    walk.set_target(u64::MAX);
    walk.until("its whole map's size", |walk| {
        walk.sizes_now() == sizes.whole
    });
    walk.until("the last pool replaced gone", |walk| {
        walk.changing(walk.pair.running()) == 0
    });
    assert_eq!(walk.sizes, lightmap_first(sizes.window, sizes.whole));
    assert_eq!(walk.sizes_of(beside), entry.window);

    walk.pair.settled_on = None;
    walk.look_from(OUTSIDE);
    walk.until("the level beside gone", |walk| {
        !walk.pair.renderer().guards_residency()
    });
    assert_eq!(walk.pool_bytes(beside), 0);
    assert!(!walk.pair.loading());
    walk.until("what the eye needs", Walk::resident);
    assert_eq!(
        walk.pair.causes(),
        [ChangeCause::Regrow, ChangeCause::Regrow]
    );
    assert_eq!(walk.sizes_now(), sizes.whole);
    assert_eq!(walk.pair.need_growths(), 0);
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn the_level_entered_regrows_both_families_once_the_level_left_has_let_go() {
    let test = "the_level_entered_regrows_both_families_once_the_level_left_has_let_go";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let capture = LogCapture::start();
    walk.pair.settled_on = Some(ENTRY_REGION);
    assert!(walk.pair.begin(&entered));
    walk.until("the held level", |walk| held(&walk.pair.app));
    walk.until("the level beside settled", Walk::beside_settled);
    let gone = walk.pair.running();
    walk.commit();
    let sizes = SeamSizes::entered(walk.world(), SEAM);
    // The eye goes on before the level left has let go of anything.
    walk.look_from(ENTRY_HOP_RING);
    assert!(walk.pool_bytes(gone) > 0);
    let running = walk.pair.running();
    let deadline = Instant::now() + PATIENCE;
    while walk.sizes_now() != sizes.whole {
        assert!(
            Instant::now() < deadline,
            "it never regrew: {:?}",
            walk.sizes
        );
        walk.frame();
        if walk.pool_bytes(gone) > 0 {
            assert_eq!(walk.sizes_now(), sizes.window);
            assert_eq!(walk.changing(running), 0, "a change beside pools leaving");
        }
        let renderer = walk.pair.renderer();
        if renderer.guards_residency() {
            let lightmap = renderer.asked_lightmap_pool_resize(running, PoolKind::Lightmap);
            assert_eq!(lightmap, Ok(None), "asked beside pools leaving");
            assert_eq!(renderer.asked_sh_pool_resize(running), Ok(None));
        }
    }
    walk.until("the last pool replaced gone", |walk| {
        walk.changing(running) == 0
    });
    walk.until("what the eye needs", Walk::resident);
    assert_eq!(walk.sizes, lightmap_first(sizes.window, sizes.whole));
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_level_entered_keeps_its_windows_size_while_the_eye_stays_in_its_region() {
    let test = "a_level_entered_keeps_its_windows_size_while_the_eye_stays_in_its_region";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    assert!(walk.pair.begin(&entered));
    walk.until("the held level", |walk| held(&walk.pair.app));
    walk.commit();
    walk.look_from(ENTRY_REGION);
    let sizes = SeamSizes::entered(walk.world(), SEAM);
    walk.until("the level left gone", |walk| {
        !walk.pair.renderer().guards_residency()
    });
    walk.until("what the region needs", Walk::resident);
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes, [sizes.window]);
}

#[test]
fn a_superseding_level_makes_its_pools_only_once_the_first_ones_are_gone() {
    let test = "a_superseding_level_makes_its_pools_only_once_the_first_ones_are_gone";
    let (left, first, second) = (left_case(), entered_case(SEAM), entered_case(OTHER_SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let near = SeamSizes::left(walk.world(), SEAM);
    let next = SeamSizes::left(walk.world(), OTHER_SEAM);
    let target = least_target(&mut walk, &first);
    walk.set_target(target);
    let capture = LogCapture::start();
    let superseded = walk.beside().unwrap();
    walk.pair.causes();
    walk.sizes.clear();

    walk.look_from(HOP_RING);
    assert!(walk.pair.begin_through(OTHER_SEAM, &second));
    let deadline = Instant::now() + PATIENCE;
    while !held(&walk.pair.app) {
        assert!(Instant::now() < deadline, "the second was never held");
        walk.frame();
        let beside = walk.beside().filter(|&set| set != superseded);
        if beside.is_some_and(|set| walk.pool_bytes(set) > 0) {
            assert_eq!(walk.pool_bytes(superseded), 0);
        }
    }
    // The move to the other window's size waits for the room it takes.
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes, [near.window]);
    let running = walk.pair.running();
    walk.raise_target_until("the other window's size", |walk| {
        walk.sizes_now() == next.window && walk.changing(running) == 0
    });
    assert_eq!(walk.sizes, lightmap_first(near.window, next.window));
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_second_seam_reached_from_the_firsts_hop_ring_starts_no_regrow_to_the_whole_map() {
    let test = "a_second_seam_reached_from_the_firsts_hop_ring_starts_no_regrow_to_the_whole_map";
    let (left, first, second) = (left_case(), entered_case(SEAM), entered_case(OTHER_SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let near = SeamSizes::left(walk.world(), SEAM);
    let next = SeamSizes::left(walk.world(), OTHER_SEAM);
    let capture = LogCapture::start();
    assert!(walk.pair.begin(&first));
    walk.until("the held level", |walk| held(&walk.pair.app));
    walk.until("its window's size", |walk| walk.sizes_now() == near.window);
    walk.until("the last pool replaced gone", |walk| {
        walk.changing(walk.pair.running()) == 0
    });
    let superseded = walk.beside().unwrap();
    walk.sizes.clear();

    // There is room for any size: the eye alone decides.
    walk.look_from(HOP_RING);
    assert!(walk.pair.begin_through(OTHER_SEAM, &second));
    let running = walk.pair.running();
    let regrow = LightmapPoolResize::Regrow(whole_map(walk.world()).0.lightmap);
    let deadline = Instant::now() + PATIENCE;
    while !held(&walk.pair.app) || walk.sizes_now() != next.window {
        assert!(Instant::now() < deadline, "at {:?}", walk.sizes);
        walk.frame();
        let renderer = walk.pair.renderer();
        let asked = renderer.asked_lightmap_pool_resize(running, PoolKind::Lightmap);
        assert_ne!(asked, Ok(Some(regrow)), "asked before its window is read");
    }
    assert_eq!(walk.pool_bytes(superseded), 0);
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes, lightmap_first(near.window, next.window));
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_load_that_reaches_its_pools_during_the_first_shrink_waits_for_both_and_is_held() {
    let test = "a_load_that_reaches_its_pools_during_the_first_shrink_waits_for_both_and_is_held";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let target = least_target(&mut walk, &entered);
    walk.regrow_alone();

    // Too little for the shrink, so the load comes to its pools first.
    walk.set_target(0);
    assert!(walk.pair.begin(&entered));
    walk.until_beside_waits_for_its_pools();
    walk.set_target(target);
    let running = walk.pair.running();
    let beside = walk.beside().unwrap();
    let window = SeamSizes::left(walk.world(), SEAM).window;
    let mut shrinking = 0;
    let deadline = Instant::now() + PATIENCE;
    while !held(&walk.pair.app) {
        assert!(Instant::now() < deadline, "it was never held");
        walk.frame();
        assert!(walk.pair.loading(), "the wait failed the load");
        if walk.sizes_now() != window || walk.changing(running) > 0 {
            assert_eq!(walk.pool_bytes(beside), 0, "beside a family still whole");
            shrinking += walk.changing(running);
        }
    }
    assert!(shrinking > 0);
    assert_eq!(walk.pair.causes(), ENTRY);
}

#[test]
fn an_eye_that_leaves_the_region_first_keeps_the_next_levels_pools_waiting() {
    let test = "an_eye_that_leaves_the_region_first_keeps_the_next_levels_pools_waiting";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let target = least_target(&mut walk, &entered);
    walk.regrow_alone();
    let capture = LogCapture::start();

    walk.set_target(0);
    assert!(walk.pair.begin(&entered));
    walk.until_beside_waits_for_its_pools();
    walk.look_from(HOP_RING);
    walk.frame();
    walk.set_target(target);
    walk.assert_waits_beside_the_whole_map(sizes);
    walk.look_from(REGION);
    walk.assert_enters_at_window_size(sizes);
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_joined_players_dispatch_keeps_the_next_levels_pools_waiting_for_the_local_eye() {
    let test = "a_joined_players_dispatch_keeps_the_next_levels_pools_waiting_for_the_local_eye";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let target = least_target(&mut walk, &entered);
    walk.regrow_alone();
    let capture = LogCapture::start();

    walk.look_from(OUTSIDE);
    walk.until("what the eye needs", Walk::resident);
    joined_player_at(&mut walk.pair.app, 0.5);
    walk.set_target(target);
    assert!(walk.pair.begin(&entered));
    walk.until_beside_waits_for_its_pools();
    walk.assert_waits_beside_the_whole_map(sizes);
    walk.look_from(REGION);
    walk.assert_enters_at_window_size(sizes);
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_release_that_lets_a_waiting_regrow_start_keeps_the_next_levels_pools_waiting() {
    let test = "a_release_that_lets_a_waiting_regrow_start_keeps_the_next_levels_pools_waiting";
    let (left, first, second) = (left_case(), entered_case(SEAM), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let target = least_target(&mut walk, &first);
    walk.set_target(target);
    let capture = LogCapture::start();
    walk.look_from(HOP_RING);
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes_now(), sizes.window, "the regrow waits");

    // The next level's pools would go first if they were ready first, so they
    // do not fit until the regrow is over.
    walk.set_target(target - PAST_THE_LEAST);
    assert!(walk.pair.begin(&second));
    walk.until("the regrow", |walk| walk.sizes_now() == sizes.whole);
    walk.until_beside_waits_for_its_pools();
    walk.set_target(target);
    walk.assert_waits_beside_the_whole_map(sizes);
    walk.look_from(REGION);
    walk.assert_enters_at_window_size(sizes);
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_load_begun_from_the_doorway_waits_until_the_eye_enters_the_region() {
    let test = "a_load_begun_from_the_doorway_waits_until_the_eye_enters_the_region";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let target = least_target(&mut walk, &entered);
    walk.regrow_alone();
    let capture = LogCapture::start();

    walk.look_from(HOP_RING);
    walk.until("what the eye needs", Walk::resident);
    walk.set_target(target);
    assert!(walk.pair.begin(&entered));
    walk.until_beside_waits_for_its_pools();
    walk.assert_waits_beside_the_whole_map(sizes);
    walk.look_from(REGION);
    walk.assert_enters_at_window_size(sizes);
    assert_eq!(warnings(&capture), NONE);
}

// A shrunk level left alone: no guard weighs its two regrows, so only the
// running level's own order keeps them apart.
#[test]
fn a_level_alone_regrows_its_sh_only_once_the_lightmap_pool_replaced_is_gone() {
    let test = "a_level_alone_regrows_its_sh_only_once_the_lightmap_pool_replaced_is_gone";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let running = walk.pair.running();
    assert!(walk.pair.begin(&entered));
    walk.until("the held level", |walk| held(&walk.pair.app));
    walk.until("its window's size", |walk| {
        walk.sizes_now() == sizes.window && walk.changing(running) == 0
    });
    walk.sizes.clear();
    assert!(walk.pair.app.cancel_beside_level_load());
    let mut waited = 0;
    let deadline = Instant::now() + PATIENCE;
    while walk.sizes_now() != sizes.whole {
        assert!(
            Instant::now() < deadline,
            "it never regrew: {:?}",
            walk.sizes
        );
        // The seam's step by itself, ahead of the frame's: an offscreen frame
        // waits for the GPU, so by its end the pool replaced has always left.
        walk.pair.app.step_seams(REGION);
        let renderer = walk.pair.renderer();
        if renderer.lightmap_pools_change(running) == Ok(true) {
            assert_eq!(renderer.asked_sh_pool_resize(running), Ok(None));
            waited += usize::from(walk.sizes_now().0 == sizes.whole.0);
        }
        walk.frame();
    }
    assert!(waited > 0, "no frame saw the pool replaced on its way out");
    assert_eq!(walk.sizes, lightmap_first(sizes.window, sizes.whole));
}

impl Walk {
    /// The level beside released, and the running one whole again.
    fn regrow_alone(&mut self) {
        self.set_target(u64::MAX);
        assert!(self.pair.app.cancel_beside_level_load());
        let whole = SeamSizes::left(self.world(), SEAM).whole;
        let running = self.pair.running();
        self.until("its whole map's size, alone", |walk| {
            walk.sizes_now() == whole
                && walk.changing(running) == 0
                && !walk.pair.renderer().guards_residency()
                && !walk.pair.app.seam_pools.at_window_size()
        });
        self.pair.causes();
        self.sizes.clear();
    }

    /// The running level stays whole, and the load beside waits: nothing
    /// starts, and nothing is given up.
    fn assert_waits_beside_the_whole_map(&mut self, sizes: SeamSizes) {
        self.frames(LONG_WAIT);
        assert_eq!(self.sizes_now(), sizes.whole);
        let beside = self.beside().expect("the load beside goes on");
        assert_eq!(self.pool_bytes(beside), 0);
        assert!(self.pair.loading() && !held(&self.pair.app));
        self.pair.causes();
        self.sizes.clear();
    }

    /// The eye back in the region, both families shrink and the load beside
    /// gets its pools.
    fn assert_enters_at_window_size(&mut self, sizes: SeamSizes) {
        self.until("the held level", |walk| held(&walk.pair.app));
        assert_eq!(self.pair.causes(), ENTRY);
        let moved = &self.sizes;
        assert!(
            *moved == lightmap_first(sizes.whole, sizes.window)
                || *moved == sh_first(sizes.whole, sizes.window),
            "{moved:?}"
        );
    }
}
