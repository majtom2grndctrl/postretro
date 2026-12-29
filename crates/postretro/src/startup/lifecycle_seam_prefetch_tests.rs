//! A level loaded ahead of a seam as play loads one: the eye's region starts it,
//! it settles on its seam beside a level that streams and draws on, and the
//! window left lets it go.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §4 (Seam windows)

use super::level::{Weight, mandatory};
use super::*;
use crate::seam_transition::SettleKey;

/// What the held level must settle on for its players now.
fn settle_key(walk: &Walk) -> Option<SettleKey> {
    let app = &walk.pair.app;
    let (seam, _) = app.seam_transition.prefetch()?;
    Some(app.settle_key(seam, &app.mapped_arrivals(seam)?))
}

fn settled(walk: &Walk) -> bool {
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
    let mut loads = std::collections::BTreeSet::new();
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
