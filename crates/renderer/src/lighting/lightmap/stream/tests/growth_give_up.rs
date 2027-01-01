// GPU proof of a growth given up: its creation fails past its retries, the first failure and the give-up are logged once each, the generation drops, the hold ends, and the pool grows no further until its gate lifts.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use super::super::growth::GROWTH_RETRIES;
use super::growth_spread::{CREATED, DROPPED, ask_for_growth, full_pool, lightmap_events};
use super::*;

// Each creation job fails, as a device out of memory would. The growth
// retries a bounded number of times, then the drain after its last failure
// drops it as a reset would: the pool back at its live layers, the pair's
// held room returned, the pool gated, and the level unheld. The pair comes
// back and waits, the pool asking for no growth, until a resident mandatory
// block leaves; then it seats.
#[test]
fn a_growth_whose_creation_keeps_failing_is_given_up_and_the_hold_ends() {
    const LIVE: u32 = 4;
    let test = "a_growth_whose_creation_keeps_failing_is_given_up_and_the_hold_ends";
    let Some(mut stream) = Stream::new(test, &[(WIDE, 1100); 2 * LIVE as usize], LIVE) else {
        return;
    };
    let blocks: Vec<u32> = (0..LIVE).collect();
    let ready = blocks.iter().map(|&block| stream.prepared(block)).collect();
    stream.drain(stream.reset(blocks.iter().map(|&b| mandatory(b)).collect(), ready));
    let capture = LogCapture::start();
    stream.state.growth.fail_creations = u32::MAX;
    let asked =
        stream.drain(stream.delta(vec![mandatory(LIVE)], vec![], vec![stream.prepared(LIVE)]));
    assert!(asked.held);
    assert!(stream.state.model().growing(PoolKind::Lightmap).is_some());

    // Each held drain sends the next try once the last one's failure is in.
    let mut drains = 0;
    let given_up = loop {
        stream.state.settle_plan();
        stream.end_frame();
        let outcome = stream.drain(stream.delta(vec![], vec![], vec![]));
        drains += 1;
        assert!(drains <= GROWTH_RETRIES + 1, "the retries are bounded");
        if !outcome.held {
            break outcome;
        }
        assert!(!outcome.pool.lightmap.grew);
    };
    assert_eq!(drains, GROWTH_RETRIES + 1, "the first try and its retries");
    assert!(
        given_up.room_returned.lightmap.contains(&LIVE),
        "{given_up:?}"
    );
    assert_eq!(given_up.pool.lightmap.layers, LIVE);
    let model = stream.state.model();
    assert_eq!(
        model.pool(PoolKind::Lightmap).layers(),
        LIVE,
        "back to the live layers"
    );
    assert!(model.growing(PoolKind::Lightmap).is_none());
    assert!(model.growth_abandoned(PoolKind::Lightmap));
    assert!(model.gated_at_device_limit(PoolKind::Lightmap));
    assert!(
        stream.state.past_device_limit(),
        "capture must see blocks that will never land"
    );
    assert!(!model.level_held());
    assert_eq!(stream.state.counters().growing_pool_bytes.total(), 0);
    assert_eq!(stream.state.counters().growths.lightmap, 0);
    capture.assert_logged_once(Level::Warn, "growth job failed");
    capture.assert_logged_once(Level::Warn, "is abandoned");
    stream.assert_samples_own_texels();

    // The pair comes back: no growth and no hold, drain after drain.
    stream.state.growth.fail_creations = 0;
    let back = stream.drain(stream.waiters(&[LIVE]));
    assert!(!back.held && back.installed.is_empty(), "{back:?}");
    assert!(
        stream
            .state
            .model()
            .plan()
            .pools
            .lightmap
            .growth_request
            .is_none()
    );
    for _ in 0..2 {
        let again = stream.drain(stream.delta(vec![], vec![], vec![stream.prepared(LIVE)]));
        assert!(!again.held && again.installed.is_empty(), "{again:?}");
        assert!(
            stream
                .state
                .model()
                .plan()
                .pools
                .lightmap
                .growth_request
                .is_none()
        );
    }

    // A resident mandatory block leaves: the gate lifts, and the pair seats
    // in its layer. The next drain lets the pool grow again.
    let freed = stream.drain(stream.delta(vec![], vec![0], vec![stream.prepared(LIVE)]));
    assert_eq!(freed.evicted, vec![0]);
    assert_eq!(freed.installed, vec![LIVE]);
    assert!(
        !stream
            .state
            .model()
            .gated_at_device_limit(PoolKind::Lightmap)
    );
    assert!(!stream.state.past_device_limit(), "there is room again");
    stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(!stream.state.model().growth_abandoned(PoolKind::Lightmap));
    stream.assert_samples_own_texels();
}

// The GPU holds what a failed creation made until its work is done. Until that
// leaves the ledger the growth neither tries again nor is given up, so nothing
// is made beside it: never the live, the failed and a new generation at once.
#[test]
fn a_failed_creation_leaves_the_ledger_before_the_retry_and_before_the_give_up() {
    const LIVE: u32 = 4;
    let test = "a_failed_creation_leaves_the_ledger_before_the_retry_and_before_the_give_up";
    let Some(mut stream) = full_pool(test, LIVE) else {
        return;
    };
    let tries = GROWTH_RETRIES as usize + 1;
    *stream.state.built_creations_to_fail() = u32::MAX;
    ask_for_growth(&mut stream, LIVE);
    for tried in 1..=tries {
        for _ in 0..3 {
            stream.state.settle_plan();
            let outcome = stream.drain(stream.delta(vec![], vec![], vec![]));
            assert!(outcome.held, "over before try {tried} left");
        }
        assert_eq!(
            lightmap_events(&stream.state.growth.ledger),
            [CREATED, DROPPED].repeat(tried),
            "made beside try {tried}"
        );
        stream.end_frame();
        let outcome = stream.drain(stream.delta(vec![], vec![], vec![]));
        assert_eq!(outcome.held, tried < tries, "after try {tried}");
    }
    assert!(stream.state.model().growth_abandoned(PoolKind::Lightmap));
    stream.assert_samples_own_texels();
}
