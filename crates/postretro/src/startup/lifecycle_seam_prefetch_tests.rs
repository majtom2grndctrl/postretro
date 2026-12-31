//! A level loaded ahead of a seam as play loads one: the eye's region starts it,
//! it settles on its seam beside a level that streams and draws on, and the
//! window left lets it go.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §4 (Seam windows)

use std::collections::BTreeSet;

use super::level::{CELLS, Weight, mandatory, middle_of};
use super::walk::{Sizes, entered_case_by_either_seam, left_case_short_of_sh};
use super::*;
use crate::options::ShadowQuality;
use crate::seam_transition::SettleKey;

/// What the held level must settle on for its players now.
fn settle_key(walk: &Walk) -> Option<SettleKey> {
    let app = &walk.pair.app;
    let (seam, _) = app.seam_transition.prefetch()?;
    Some(app.settle_key(seam, &app.mapped_arrivals(seam)?))
}

pub(super) fn settled(walk: &Walk) -> bool {
    settle_key(walk).is_some_and(|key| walk.pair.app.held_settled(&key))
}

#[test]
fn a_level_loads_and_settles_ahead_of_its_seam_while_the_running_one_plays() {
    let test = "a_level_loads_and_settles_ahead_of_its_seam_while_the_running_one_plays";
    let (left, entered) = (left_case_at(REGION), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let capture = LogCapture::start();
    let sizes = SeamSizes::left(walk.world(), SEAM);
    walk.pair.play_toward(&entered);
    for cell in [OUTSIDE, HOP_RING] {
        walk.look_from(cell);
        walk.frames(5);
        assert!(!walk.pair.loading(), "{cell} is in no region");
    }

    // Left again with its reads under way: they end, and the running level's
    // own, which each frame checks, do not.
    walk.look_from(REGION);
    walk.until("the held level", |walk| held(&walk.pair.app));
    walk.frame();
    assert!(!settled(&walk));
    let (_, first) = walk.pair.app.seam_transition.prefetch().unwrap();
    walk.look_from(OUTSIDE);
    walk.until("the level beside gone", |walk| !walk.pair.loading());
    assert_eq!(walk.pair.app.seam_transition.prefetch(), None);
    assert_eq!(walk.pair.app.seam_transition.failed(), [0; 0]);
    walk.until("what the eye needs", Walk::resident);

    walk.look_from(REGION);
    walk.until("the next level settled", settled);
    let (seam, second) = walk.pair.app.seam_transition.prefetch().unwrap();
    assert_eq!(seam, 0);
    assert!(second > first, "a load of its own");
    assert_eq!(walk.sizes_now(), sizes.window, "beside its own window");
    let session = walk.pair.app.session.as_ref().unwrap();
    let load = session.streaming.load(walk.beside().unwrap()).unwrap();
    let controller = load.lightmap().unwrap().controller();
    for block in mandatory(ENTRY_REGION).flat_map(|cell| Weight::Heavier.blocks_of(cell)) {
        assert_eq!(controller.phase(block), BlockPhase::Installed, "{block}");
    }
    // It stays settled.
    for _ in 0..20 {
        walk.frame();
        assert!(settled(&walk));
    }
    // But for its lights' stale rows, which the renderer alone counts.
    let set = walk.beside().unwrap();
    for (too_stale, settles) in [(true, false), (false, true)] {
        let renderer = walk.pair.app.renderer.as_mut().unwrap();
        renderer.set_held_lights_too_stale(set, too_stale);
        walk.frame();
        assert_eq!(settled(&walk), settles, "too stale: {too_stale}");
    }

    walk.look_from(HOP_RING);
    walk.frames(5);
    assert!(settled(&walk), "its window's edge keeps it");
    let prefetch = walk.pair.app.seam_transition.prefetch();
    assert_eq!(prefetch, Some((0, second)), "and no other load began");
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_level_with_no_window_at_the_seam_loads_once_and_makes_no_pool() {
    let test = "a_level_with_no_window_at_the_seam_loads_once_and_makes_no_pool";
    let (left, entered) = (left_case_at(REGION), entered_case(OTHER_SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let whole = SeamSizes::left(walk.world(), SEAM).whole;
    walk.pair.play_toward(&entered);
    walk.sizes.clear();
    let capture = LogCapture::start();
    walk.look_from(REGION);
    let mut pools = 0;
    let mut loads = BTreeSet::new();
    let deadline = Instant::now() + PATIENCE;
    while walk.pair.app.seam_transition.failed().is_empty() {
        assert!(Instant::now() < deadline, "it was never dropped");
        walk.frame();
        let prefetch = walk.pair.app.seam_transition.prefetch();
        loads.extend(prefetch.map(|(_, generation)| generation));
        pools += walk.beside().map_or(0, |set| walk.pool_bytes(set));
    }
    walk.frames(LONG_WAIT);
    assert!(!walk.pair.loading(), "nothing retries");
    assert_eq!(loads.len(), 1);
    assert_eq!(pools, 0);
    assert_eq!(walk.sizes, [whole], "nothing shrank for it");
    assert_eq!(walk.pair.app.seam_transition.failed(), [0]);
    let warned = warnings(&capture);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(
        warned[0].contains("has no window at seam `gate`"),
        "{warned:?}"
    );
}

impl Walk {
    /// [`Self::until`]; until the pools of `gone` leave the ledger, no other
    /// level beside makes any and the running level's stay as they are.
    pub(super) fn until_after(
        &mut self,
        gone: LevelSetId,
        what: &str,
        done: impl Fn(&Self) -> bool,
    ) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(Instant::now() < deadline, "{what}: never happened");
            self.frame();
            if self.pool_bytes(gone) == 0 {
                continue;
            }
            let next = self.beside().filter(|&set| set != gone);
            let made = next.map_or(0, |set| self.pool_bytes(set));
            assert_eq!(made, 0, "a third level's pools");
            let running = self.pair.running();
            assert_eq!(self.changing(running), 0, "beside pools on their way out");
        }
        assert_eq!(self.pool_bytes(gone), 0);
    }

    fn set_shadow_tier(&mut self, tier: ShadowQuality) {
        let session = self.pair.app.session.as_mut().unwrap();
        session.player_options.shadow_quality = tier;
        self.pair.app.configure_player_shadow_quality(tier);
    }

    fn prefetch(&self) -> Option<(u16, u64)> {
        self.pair.app.seam_transition.prefetch()
    }

    /// `beyond` held for the first seam from its region, both levels' pools at
    /// their windows' sizes; the held set.
    pub(super) fn hold(&mut self, beyond: &CommitCase) -> LevelSetId {
        let window = SeamSizes::left(self.world(), SEAM).window;
        self.pair.play_toward(beyond);
        self.look_from(REGION);
        self.until("the level settled", settled);
        let running = self.pair.running();
        self.until("its window's size", |walk| {
            walk.sizes_now() == window && walk.changing(running) == 0
        });
        self.frame();
        self.sizes.clear();
        self.beside().expect("a held level")
    }
}

#[test]
fn another_seams_level_loads_once_the_held_one_has_left_and_starts_no_regrow() {
    let test = "another_seams_level_loads_once_the_held_one_has_left_and_starts_no_regrow";
    let (left, entered) = (left_case(), entered_case_by_either_seam());
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let first = walk.hold(&entered);
    let next = SeamSizes::left(walk.world(), OTHER_SEAM);
    let window = SeamSizes::left(walk.world(), SEAM).window;
    let capture = LogCapture::start();
    walk.pair.causes();
    walk.look_from(HOP_RING);
    walk.until_after(first, "the other seam's level settled", |walk| {
        walk.prefetch().is_some_and(|(seam, _)| seam == 1) && settled(walk)
    });
    let running = walk.pair.running();
    walk.until("the other window's size", |walk| {
        walk.sizes_now() == next.window && walk.changing(running) == 0
    });
    // From one window's size straight to the other's, a family at a time.
    assert_eq!(walk.sizes.first(), Some(&window));
    assert!(walk.sizes.len() <= 3, "{:?}", walk.sizes);
    let between = |size: &Sizes| {
        [window.0, next.window.0].contains(&size.0) && [window.1, next.window.1].contains(&size.1)
    };
    assert!(walk.sizes.iter().all(between), "{:?}", walk.sizes);
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn a_superseding_level_with_no_window_leaves_the_running_one_to_regrow_and_never_retries() {
    let test =
        "a_superseding_level_with_no_window_leaves_the_running_one_to_regrow_and_never_retries";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let first = walk.hold(&entered);
    let whole = SeamSizes::left(walk.world(), SEAM).whole;
    let capture = LogCapture::start();
    walk.look_from(HOP_RING);
    walk.until_after(first, "its failure", |walk| {
        walk.pair.app.seam_transition.failed() == [1]
    });
    let running = walk.pair.running();
    walk.until_after(first, "the whole map's size", |walk| {
        walk.sizes_now() == whole && walk.changing(running) == 0
    });
    walk.frames(LONG_WAIT);
    assert!(!walk.pair.loading(), "it never retries");
    assert_eq!(walk.pair.need_growths(), 0);
    let warned = warnings(&capture);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(
        warned[0].contains("has no window at seam `hatch`"),
        "{warned:?}"
    );
}

#[test]
fn a_shadow_tier_change_loads_the_held_level_again_once_its_pools_have_left() {
    let test = "a_shadow_tier_change_loads_the_held_level_again_once_its_pools_have_left";
    let (left, entered) = (left_case_at(REGION), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let mut held_set = walk.hold(&entered);
    let window = SeamSizes::left(walk.world(), SEAM).window;
    let capture = LogCapture::start();
    for tier in [ShadowQuality::Low, ShadowQuality::Medium] {
        let (_, before) = walk.prefetch().unwrap();
        walk.set_shadow_tier(tier);
        walk.until_after(held_set, "the level at the new tier", |walk| {
            walk.prefetch().is_some_and(|(_, load)| load > before) && settled(walk)
        });
        let bundle = walk.pair.app.level_loads.held_bundle().unwrap();
        assert_eq!(bundle.tiers.shadow_quality, tier);
        held_set = walk.beside().unwrap();
    }
    assert_eq!(walk.sizes, [window], "the running level stands as it stood");
    assert_eq!(warnings(&capture), NONE);
}

// What the need leaves the running level's pools at holds the same demand from
// then on, so the level loaded again is let go of for it no second time: with
// room for it beside, and with room for neither, where it waits.
#[test]
fn a_level_released_for_a_need_loads_again_and_the_same_need_releases_it_no_more() {
    let test = "a_level_released_for_a_need_loads_again_and_the_same_need_releases_it_no_more";
    let (left, entered) = (left_case_short_of_sh(), entered_case(OTHER_SEAM));
    for room_beside in [true, false] {
        let Some(mut walk) = Walk::start(test, &left, HOP_RING) else {
            return;
        };
        let window = SeamSizes::left(walk.world(), OTHER_SEAM).window;
        // A guest stays in the region throughout.
        let guest = joined_player_at(&mut walk.pair.app, middle_of(HOP_RING));
        walk.pair.play_toward(&entered);
        let running = walk.pair.running();
        walk.until("the held level at its window's size", |walk| {
            settled(walk) && walk.sizes_now() == window && walk.changing(running) == 0
        });
        let (_, first) = walk.prefetch().unwrap();
        let capture = LogCapture::start();
        walk.leave_no_room();
        if !room_beside {
            walk.pair.needs_pass_the_target = true;
            walk.set_target(0);
        }
        let mut loads = BTreeSet::from([first]);
        let mut grown = None;
        for cell in [OUTSIDE, HOP_RING, OUTSIDE] {
            walk.look_from(cell);
            let deadline = Instant::now() + PATIENCE;
            let mut stood = 0;
            while stood < LONG_WAIT || !walk.resident() || loads.len() < 2 {
                assert!(Instant::now() < deadline, "at {:?}, {loads:?}", walk.sizes);
                walk.frame();
                stood += 1;
                loads.extend(walk.prefetch().map(|(_, load)| load));
                let slots = walk.sizes_now().1;
                if slots > window.1 {
                    let least = *grown.get_or_insert(slots);
                    assert!(slots >= least, "a shrink undid it: {:?}", walk.sizes);
                }
            }
        }
        assert!(grown.is_some(), "it never grew");
        assert_eq!(loads.len(), 2, "one release: {loads:?}");
        assert_eq!(walk.pair.app.seam_transition.need_released(), Some(1));
        let (release, growth) = release_and_growth_warnings(&capture);
        assert_eq!(release.len(), 1, "{release:?}");
        assert!(
            growth
                .iter()
                .all(|line| line.contains("mandatory demand outgrew the SH")),
            "{growth:?}"
        );

        // No eye left near: the window rule lets it go, and the mark with it.
        let far = Transform {
            position: Vec3::new(middle_of(CELLS - 1), 0.0, 0.5),
            ..Transform::default()
        };
        let ctx = script_ctx(&walk.pair.app);
        ctx.registry.borrow_mut().set_component(guest, far).unwrap();
        walk.set_target(u64::MAX);
        walk.look_from(CELLS - 1);
        walk.until("the level beside gone", |walk| !walk.pair.loading());
        assert_eq!(walk.pair.app.seam_transition.need_released(), None);
        let whole = SeamSizes::left(walk.world(), OTHER_SEAM).whole;
        walk.until("its whole map's size", |walk| walk.sizes_now() == whole);
        // Back in the region, both shrink to the window's size again.
        walk.look_from(HOP_RING);
        walk.until("its window's size again", |walk| walk.sizes_now() == window);
        assert_eq!(release_and_growth_warnings(&capture).0.len(), 1);
    }
}

#[test]
fn a_seams_level_let_go_of_for_a_second_need_in_one_stay_is_told_of_no_more() {
    let test = "a_seams_level_let_go_of_for_a_second_need_in_one_stay_is_told_of_no_more";
    let (left, entered) = (left_case_short_of_sh(), entered_case(OTHER_SEAM));
    let Some(mut walk) = Walk::start(test, &left, HOP_RING) else {
        return;
    };
    joined_player_at(&mut walk.pair.app, middle_of(HOP_RING));
    walk.pair.play_toward(&entered);
    let running = walk.pair.running();
    let window = SeamSizes::left(walk.world(), OTHER_SEAM).window;
    walk.until("the held level at its window's size", |walk| {
        settled(walk) && walk.sizes_now() == window && walk.changing(running) == 0
    });
    let (_, first) = walk.prefetch().unwrap();
    let told = walk.pair.app.seam_transition.gives_way_to_a_need();
    assert!(told, "the stay's first");
    let capture = LogCapture::start();
    walk.leave_no_room();
    walk.look_from(OUTSIDE);
    walk.until("the level let go of", |walk| {
        walk.prefetch().is_none_or(|(_, load)| load != first)
    });
    assert_eq!(release_and_growth_warnings(&capture).0, [""; 0]);
}
