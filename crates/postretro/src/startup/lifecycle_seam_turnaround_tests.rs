//! The running level's eye turning round while its pools are on their way to
//! another size, and demands past the size they stand at: what has begun
//! finishes and goes back, nothing else moves, and what the eye lacks
//! meanwhile is counted and warned of only where no window allows for it.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use super::level::CELLS;
use super::walk::{
    CROWDED_HOP_RING, CROWDED_REGION, Sizes, left_case_short_of_lightmap, left_case_short_of_sh,
};
use super::*;
use crate::render::{GuardedPools, ShPoolStepKind, ShPoolStepStage};

/// The dense cell, out of reach of all that either window's demand streams.
const FAR: u32 = CELLS - 1;

#[test]
fn a_shrink_begun_as_the_eye_leaves_the_region_finishes_goes_back_and_starts_no_other() {
    let test = "a_shrink_begun_as_the_eye_leaves_the_region_finishes_goes_back_and_starts_no_other";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let SeamSizes { whole, window } = SeamSizes::left(walk.world(), SEAM);
    let capture = LogCapture::start();
    walk.sizes.clear();
    assert!(walk.pair.begin(&entered));
    walk.until("the lightmap's shrink begun", Walk::lightmap_resize_begun);
    walk.look_from(HOP_RING);
    walk.until_at_moving_only(GuardedPools::Lightmap, whole);
    assert_eq!(walk.sizes, [whole, (window.0, whole.1), whole]);
    walk.until("the held level", |walk| held(&walk.pair.app));

    // The family that moved last goes last, so the SH's turn comes first now.
    walk.sizes.clear();
    walk.look_from(REGION);
    walk.until("the SH shrink begun", Walk::sh_resize_begun);
    walk.look_from(HOP_RING);
    walk.until_at_moving_only(GuardedPools::Sh, whole);
    assert_eq!(walk.sizes, [whole, (whole.0, window.1), whole]);
    assert!(held(&walk.pair.app));
    assert_eq!(walk.pair.need_growths(), 0);
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_family_whose_turn_has_not_come_stays_as_it_stands_when_the_eye_turns_round() {
    let test = "a_family_whose_turn_has_not_come_stays_as_it_stands_when_the_eye_turns_round";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let SeamSizes { whole, window } = SeamSizes::left(walk.world(), SEAM);
    let capture = LogCapture::start();
    walk.enter(SEAM, &entered, window);

    // Back in the region with the first regrow begun.
    walk.look_from(HOP_RING);
    walk.until("the lightmap's regrow begun", Walk::lightmap_resize_begun);
    walk.look_from(REGION);
    walk.until_at_moving_only(GuardedPools::Lightmap, window);
    assert_eq!(walk.sizes, [window, (whole.0, window.1), window]);

    // Gone from the window between the two shrinks, of which the SH's comes
    // first: the lightmap moved last each time.
    walk.look_from(HOP_RING);
    walk.until_at(whole);
    walk.look_from(REGION);
    let between = (whole.0, window.1);
    walk.until("the first of two shrinks", |walk| {
        walk.sizes_now() == between
    });
    walk.sizes.clear();
    let beside = walk.beside().unwrap();
    assert!(walk.pool_bytes(beside) > 0);
    walk.look_from(OUTSIDE);
    walk.frame();
    assert!(!walk.pair.loading(), "no eye is left in the window");
    let running = walk.pair.running();
    let deadline = Instant::now() + PATIENCE;
    while walk.pair.renderer().guards_residency() {
        assert!(Instant::now() < deadline, "the level beside never left");
        assert_eq!(walk.sizes_now(), between, "beside pools leaving");
        let renderer = walk.pair.renderer();
        let lightmap = renderer.asked_lightmap_pool_resize(running, PoolKind::Lightmap);
        assert_eq!(lightmap, Ok(None), "asked beside pools leaving");
        assert_eq!(renderer.asked_sh_pool_resize(running), Ok(None));
        walk.frame();
    }
    assert_eq!(walk.pool_bytes(beside), 0);
    walk.until_at_moving_only(GuardedPools::Sh, whole);
    walk.until("what the eye needs", Walk::resident);
    walk.assert_only_grew(between, whole);
    assert!(walk.sizes.iter().all(|size| size.0 == whole.0));
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn an_sh_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size() {
    let test =
        "an_sh_need_in_the_window_releases_the_held_level_once_and_later_shrinks_keep_its_size";
    let left = left_case_short_of_sh();
    let (entered, again) = (entered_case(OTHER_SEAM), entered_case(OTHER_SEAM));
    let Some(mut walk) = Walk::start(test, &left, HOP_RING) else {
        return;
    };
    let SeamSizes { whole, window } = SeamSizes::left(walk.world(), OTHER_SEAM);
    walk.enter(OTHER_SEAM, &entered, window);

    let capture = LogCapture::start();
    walk.leave_no_room();
    // Past the region and in the window, whose SH bound leaves this cell out.
    walk.look_from(OUTSIDE);
    walk.until("the held level released", |walk| !walk.pair.loading());
    walk.until_at(whole);
    assert_eq!(walk.pair.need_growths(), 0, "the lightmap's bound holds it");
    let mut slots = walk.sizes.iter().map(|size| size.1);
    let grown = slots.find(|&slots| slots > window.1).unwrap();
    assert!(grown < whole.1, "nothing tells it from the whole map's");
    let (release, growth) = release_and_growth_warnings(&capture);
    assert_eq!(release.len(), 1, "{release:?}");
    let map = entered.map.display().to_string();
    assert!(release[0].contains(&map) && release[0].contains("SH pools"));
    // The net's own, its eye in the window: a line for each pool that grew.
    assert!(!growth.is_empty());
    assert!(
        growth
            .iter()
            .all(|line| line.contains("mandatory demand outgrew the SH")),
        "{growth:?}"
    );
    let warned = release.len() + growth.len();

    // Held again, the shrink stops where the need took it.
    walk.set_target(u64::MAX);
    walk.look_from(HOP_RING);
    assert!(walk.pair.begin_through(OTHER_SEAM, &again));
    walk.until("the next held level", |walk| held(&walk.pair.app));
    let running = walk.pair.running();
    walk.until("both shrinks", |walk| {
        let (layers, slots) = walk.sizes_now();
        layers == window.0 && slots < whole.1 && walk.changing(running) == 0
    });
    assert_eq!(walk.sizes_now(), (window.0, grown));

    // The same demand again finds its room there, and asks for nothing more.
    walk.leave_no_room();
    walk.look_from(OUTSIDE);
    walk.until("what the eye needs", Walk::resident);
    walk.frames(LONG_WAIT);
    assert!(held(&walk.pair.app));
    assert_eq!(walk.sizes_now(), (window.0, grown));
    assert_eq!(warnings(&capture).len(), warned);
}

#[test]
fn an_eye_gone_from_the_window_counts_its_misses_and_warns_of_nothing_until_the_regrow() {
    let test =
        "an_eye_gone_from_the_window_counts_its_misses_and_warns_of_nothing_until_the_regrow";
    let (left, entered) = (left_case(), entered_case(SEAM));
    // From the hop ring, where a regrow waits already, and from the region.
    for from in [HOP_RING, REGION] {
        let Some(mut walk) = Walk::start(test, &left, REGION) else {
            return;
        };
        let SeamSizes { whole, window } = SeamSizes::left(walk.world(), SEAM);
        walk.enter(SEAM, &entered, window);
        walk.leave_no_room();
        walk.look_from(from);
        walk.frames(LONG_WAIT);
        assert_eq!(walk.sizes, [window]);
        assert!(held(&walk.pair.app));

        walk.pair.causes();
        let capture = LogCapture::start();
        walk.look_from(FAR);
        walk.frame();
        assert!(!walk.pair.loading(), "no eye is left in the window");
        walk.regrows_as_the_demand_streams(whole);
        assert!(walk.pair.causes().is_empty(), "nothing was weighed");
        assert_eq!(warnings(&capture), NONE);
    }
}

#[test]
fn a_held_level_settling_past_its_window_grows_in_its_own_turn_and_warns_of_nothing() {
    let test = "a_held_level_settling_past_its_window_grows_in_its_own_turn_and_warns_of_nothing";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let window = SeamSizes::left(walk.world(), SEAM).window;
    walk.enter(SEAM, &entered, window);
    let beside = walk.beside().unwrap();
    let small = walk.sizes_of(beside);
    walk.pair.causes();
    let capture = LogCapture::start();
    walk.leave_no_room();
    walk.pair.settled_on = Some(FAR);
    // Its lightmap pool as first made has room for that cell; its SH does not.
    walk.until("its SH growth waits", |walk| {
        let step = walk.pair.renderer().sh_pool_step(beside);
        step.unwrap().is_some_and(|step| {
            step.kind == ShPoolStepKind::Need && step.stage == ShPoolStepStage::Waiting
        })
    });
    walk.frames(LONG_WAIT);
    assert!(held(&walk.pair.app));
    assert_eq!((walk.sizes_of(beside), walk.changing(beside)), (small, 0));
    assert!(walk.pair.causes().is_empty());
    assert_eq!(warnings(&capture), NONE);

    walk.set_target(u64::MAX);
    walk.until("the level beside settled", Walk::beside_settled);
    walk.until("its last change over", |walk| walk.changing(beside) == 0);
    walk.frame();
    let grown = walk.sizes_of(beside);
    assert!(grown.0 == small.0 && grown.1 > small.1, "{grown:?}");
    let causes = walk.pair.causes();
    let own = |cause: &ChangeCause| *cause == ChangeCause::BesideNeed;
    assert!(!causes.is_empty() && causes.iter().all(own), "{causes:?}");
    assert_eq!(walk.sizes, [window], "the running level's never moved");
    assert_eq!(warnings(&capture), NONE);
}

// The lightmap's demand did not fit its window once, and is as large each time
// the eye is back. Asked before the SH, the lightmap ends its turn at once, and
// is not asked again while the eye stays.
#[test]
fn a_lightmap_that_cannot_shrink_leaves_the_sh_its_turn_each_time_the_eye_is_back() {
    let test = "a_lightmap_that_cannot_shrink_leaves_the_sh_its_turn_each_time_the_eye_is_back";
    let (left, entered) = (left_case_short_of_lightmap(), entered_case(SEAM));
    let Some(mut walk) = Walk::start_heavier(test, &left, CROWDED_REGION) else {
        return;
    };
    let SeamSizes { whole, window } = SeamSizes::left(walk.world(), SEAM);
    let sh_alone = (whole.0, window.1);
    let running = walk.pair.running();
    let kind = PoolKind::Lightmap;
    walk.enter(SEAM, &entered, sh_alone);
    let may_fit = walk.pair.renderer().lightmap_shrink_may_fit(running, kind);
    assert_eq!(may_fit, Ok(false), "it was tried");

    // Of two families that both stand whole, the one that moved last goes last.
    walk.look_from(CROWDED_HOP_RING);
    walk.until_at(whole);
    walk.frames(LONG_WAIT);
    walk.look_from(CROWDED_REGION);
    walk.until("the SH shrink begun", Walk::sh_resize_begun);
    walk.look_from(CROWDED_HOP_RING);
    walk.until_at(whole);
    walk.frames(LONG_WAIT);

    walk.look_from(CROWDED_REGION);
    walk.frame();
    let asked = |walk: &Walk| {
        let renderer = walk.pair.renderer();
        let lightmap = renderer.asked_lightmap_pool_resize(running, kind).unwrap();
        let sh = renderer.asked_sh_pool_resize(running).unwrap();
        (lightmap.is_some(), sh.is_some())
    };
    assert_eq!(asked(&walk), (true, false), "the lightmap goes first");
    walk.until("the SH's turn", |walk| asked(walk) == (false, true));
    walk.until_at(sh_alone);
    walk.frame();
    for _ in 0..LONG_WAIT {
        walk.frame();
        assert_eq!(asked(&walk), (false, false), "asked again");
    }
    assert_eq!(walk.sizes_now(), sh_alone);
}

impl Walk {
    /// `beside` held for `seam`, from its region, with both of the running
    /// level's families at `window` and nothing under way.
    fn enter(&mut self, seam: &str, beside: &CommitCase, window: Sizes) {
        assert!(self.pair.begin_through(seam, beside));
        self.until("the held level", |walk| held(&walk.pair.app));
        self.until_at(window);
        self.sizes.clear();
        self.frame();
    }

    /// No room for any change from here on.
    pub(super) fn leave_no_room(&mut self) {
        let held = self.held_bytes();
        self.set_target(held);
    }

    fn until_at(&mut self, sizes: Sizes) {
        let running = self.pair.running();
        self.until("the size wanted, and nothing under way", |walk| {
            walk.sizes_now() == sizes && walk.changing(running) == 0
        });
    }

    /// [`Self::until_at`], with no resize asked of the other family's pools.
    fn until_at_moving_only(&mut self, pools: GuardedPools, sizes: Sizes) {
        let running = self.pair.running();
        let deadline = Instant::now() + PATIENCE;
        while self.sizes_now() != sizes || self.changing(running) > 0 {
            assert!(Instant::now() < deadline, "at {:?}", self.sizes);
            self.frame();
            let renderer = self.pair.renderer();
            let other_stands = match pools {
                GuardedPools::Lightmap => renderer.asked_sh_pool_resize(running) == Ok(None),
                GuardedPools::Sh => {
                    let kind = PoolKind::Lightmap;
                    renderer.asked_lightmap_pool_resize(running, kind) == Ok(None)
                }
                GuardedPools::First => unreachable!("no family's pools"),
            };
            assert!(other_stands, "asked at {:?}", self.sizes);
        }
    }

    /// Whether the resize asked of the running level's lightmap is past being
    /// taken back: a step still to begin, or one being laid out, is not.
    fn lightmap_resize_begun(&self) -> bool {
        let (renderer, set) = (self.pair.renderer(), self.pair.running());
        let kind = PoolKind::Lightmap;
        renderer.asked_lightmap_pool_resize(set, kind) != Ok(None)
            && renderer.lightmap_pools_change(set) == Ok(true)
            && renderer.lightmap_pool_step(set, kind) == Ok(None)
    }

    /// The same of its SH, whose clearing can be taken back too.
    fn sh_resize_begun(&self) -> bool {
        let step = self.pair.renderer().sh_pool_step(self.pair.running());
        step.unwrap().is_some_and(|step| {
            step.kind != ShPoolStepKind::Need && step.stage == ShPoolStepStage::Copying
        })
    }

    /// Alone at its window's size, the running level goes back to `whole`, the
    /// lightmap's planned regrow before the SH's. What the eye draws meanwhile
    /// is missing for a while in both families, and counted.
    fn regrows_as_the_demand_streams(&mut self, whole: Sizes) {
        let running = self.pair.running();
        let window = *self.sizes.first().expect("where it stood");
        let mut missing = [0; 2];
        let deadline = Instant::now() + PATIENCE;
        while self.sizes_now() != whole || self.changing(running) > 0 || !self.resident() {
            assert!(Instant::now() < deadline, "at {:?}", self.sizes);
            let lightmap = self.pair.controller().counters();
            let sh = self.sh_counters();
            missing[0] += u32::from(lightmap.last_frame_drawn_not_resident > 0);
            missing[1] += u32::from(sh.last_frame_drawn_not_resident > 0);
            let renderer = self.pair.renderer();
            if renderer.asked_sh_pool_resize(running) != Ok(None) {
                assert_eq!(self.sizes_now().0, whole.0, "the SH's regrow came first");
            }
            self.frame();
        }
        assert!(missing.iter().all(|&frames| frames > 0), "{missing:?}");
        self.assert_only_grew(window, whole);
    }

    /// The pools went from `from` to `to`, and no family ever shrank.
    fn assert_only_grew(&self, from: Sizes, to: Sizes) {
        let sizes = &self.sizes;
        assert_eq!((sizes.first(), sizes.last()), (Some(&from), Some(&to)));
        let grew = |pair: &[Sizes]| pair[0].0 <= pair[1].0 && pair[0].1 <= pair[1].1;
        assert!(sizes.windows(2).all(grew), "{sizes:?}");
    }
}
