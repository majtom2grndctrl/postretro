use super::*;
use crate::clip_playback::elapsed_over_ticks_ms;
use crate::clip_playback::test_fixtures::{TestRng, events};

const TICK: f32 = 0.016_667;

fn advance<'a>(
    cursor: &mut ClipEventCursor,
    events: &'a [ClipEvent],
    now: ClipTime,
) -> Vec<&'a str> {
    let mut fired = Vec::new();
    cursor.advance(events, now, |event| fired.push(event.name.as_str()));
    fired
}

/// A fitted reload with an event at each end and two between, listed out of order.
fn reload_events() -> Vec<ClipEvent> {
    events(&[
        ("mag_in", 1.1),
        ("seated", 1.5),
        ("grab", 0.0),
        ("mag_out", 0.3),
    ])
}
const RELOAD_LENGTH: f32 = 1.5;
const RELOAD_MS: u32 = 500;

fn reload_at(elapsed_ms: f64) -> ClipTime {
    ClipTime::fitted(RELOAD_LENGTH, RELOAD_MS, elapsed_ms).unwrap()
}

fn reload_ended_after(ticks: f64) -> ClipTime {
    let elapsed_ms = elapsed_over_ticks_ms(ticks, TICK);
    ClipTime::fitted_end(RELOAD_LENGTH, RELOAD_MS, elapsed_ms, TICK).unwrap()
}

#[test]
fn events_fire_once_in_order_across_any_step() {
    let mut rng = TestRng::new(0x51ab_0001);
    for case in 0..2_000 {
        let length = rng.range(0.1, 4.0);
        let total_ms = rng.range(1.0, 3_000.0) as u32;
        // Ends, ties and a hair past the clip come up as often as a plain time.
        let mut times = Vec::new();
        for _ in 0..1 + rng.pick(6) {
            let time = match rng.pick(5) {
                0 => 0.0,
                1 => length,
                2 => length + 5.0e-5,
                3 => times.last().copied().unwrap_or(0.0),
                _ => rng.range(0.0, length),
            };
            times.push(time);
        }
        let names: Vec<String> = (0..times.len()).map(|index| format!("e{index}")).collect();
        let authored: Vec<(&str, f32)> = names
            .iter()
            .map(String::as_str)
            .zip(times.iter().copied())
            .collect();
        let clip_events = events(&authored);
        let mut in_order = authored.clone();
        in_order.sort_by(|a, b| a.1.total_cmp(&b.1));

        let mut cursor = ClipEventCursor::from_start();
        let mut fired = Vec::new();
        let mut elapsed_ms = 0.0f64;
        let mut furthest = 0.0f32;
        loop {
            let now = ClipTime::fitted(length, total_ms, elapsed_ms).unwrap();
            fired.extend(advance(&mut cursor, &clip_events, now));
            furthest = furthest.max(now.seconds());
            let expected: Vec<&str> = in_order
                .iter()
                .filter(|(_, time)| now.is_finished() || (*time <= furthest && *time < length))
                .map(|(name, _)| *name)
                .collect();
            assert_eq!(fired, expected, "case {case} at {now:?}, times {times:?}");
            if now.is_finished() {
                break;
            }
            // Mostly forward, by anything from a sliver to past the end, and now
            // and then back.
            let step = f64::from(rng.range(0.0, 0.6)) * f64::from(total_ms);
            elapsed_ms += if rng.pick(6) == 0 { -step } else { step };
        }
    }
}

#[test]
fn a_loop_fires_each_event_once_per_pass() {
    let idle = events(&[
        ("late", 0.75),
        ("end", 1.0),
        ("early", 0.25),
        ("start", 0.0),
    ]);
    let mut cursor = ClipEventCursor::from_start();
    let mut step = |elapsed_ms| advance(&mut cursor, &idle, ClipTime::looped(1.0, elapsed_ms));

    assert_eq!(step(500.0), ["start", "early"]);
    assert_eq!(
        step(1_100.0),
        ["late", "end", "start"],
        "both sides of a wrap"
    );
    assert_eq!(
        step(3_300.0),
        [
            "early", "late", "end", "start", "early", "late", "end", "start", "early"
        ],
        "a step over several wraps"
    );

    // However the frames fall, a run fires what one step over it would.
    let mut rng = TestRng::new(0x51ab_0002);
    let mut stepped = ClipEventCursor::from_start();
    let mut fired = Vec::new();
    let mut elapsed_ms = 0.0f64;
    for _ in 0..500 {
        let now = ClipTime::looped(1.0, elapsed_ms);
        fired.extend(advance(&mut stepped, &idle, now));
        elapsed_ms += f64::from(rng.range(0.0, 700.0));
    }
    let last = ClipTime::looped(1.0, elapsed_ms);
    fired.extend(advance(&mut stepped, &idle, last));
    let whole = advance(&mut ClipEventCursor::from_start(), &idle, last);
    assert_eq!(fired, whole);
}

#[test]
fn an_event_at_the_clips_end_waits_for_the_evaluation_that_completes_it() {
    // One at the clip's length and one a hair past it.
    let ends = events(&[("past", 0.700_05), ("end", 0.7)]);
    let mut cursor = ClipEventCursor::from_start();
    let at = |elapsed_ms| ClipTime::fitted(0.7, 10_000, elapsed_ms).unwrap();

    assert!(advance(&mut cursor, &ends, at(9_999.99)).is_empty());
    assert_eq!(advance(&mut cursor, &ends, at(10_000.0)), ["end", "past"]);
    assert!(advance(&mut cursor, &ends, at(10_016.667)).is_empty());
}

#[test]
fn an_event_on_an_evaluation_fires_there_and_not_again() {
    let clip_events = events(&[("mark", 0.25)]);
    let mut cursor = ClipEventCursor::from_start();
    let at = |elapsed_ms| ClipTime::once(1.0, elapsed_ms);

    assert_eq!(at(250.0).seconds(), 0.25);
    assert_eq!(advance(&mut cursor, &clip_events, at(250.0)), ["mark"]);
    assert!(advance(&mut cursor, &clip_events, at(250.0)).is_empty());
    assert!(advance(&mut cursor, &clip_events, at(400.0)).is_empty());
}

#[test]
fn a_step_back_fires_nothing_twice() {
    let reload = reload_events();
    let mut cursor = ClipEventCursor::from_start();
    // `mag_out` is at 100 ms of the reload and `mag_in` near 367 ms.
    assert_eq!(
        advance(&mut cursor, &reload, reload_at(150.0)),
        ["grab", "mag_out"]
    );
    assert!(advance(&mut cursor, &reload, reload_at(80.0)).is_empty());
    assert!(advance(&mut cursor, &reload, reload_at(140.0)).is_empty());
    assert_eq!(advance(&mut cursor, &reload, reload_at(400.0)), ["mag_in"]);

    let idle = events(&[("start", 0.0), ("late", 0.75)]);
    let mut cursor = ClipEventCursor::from_start();
    let at = |elapsed_ms| ClipTime::looped(1.0, elapsed_ms);
    assert_eq!(
        advance(&mut cursor, &idle, at(1_100.0)),
        ["start", "late", "start"]
    );
    assert!(
        advance(&mut cursor, &idle, at(900.0)).is_empty(),
        "back over a wrap"
    );
    assert!(advance(&mut cursor, &idle, at(1_200.0)).is_empty());
}

#[test]
fn a_late_start_pays_or_skips_the_events_already_passed() {
    let reload = reload_events();
    let on_arrival = reload_at(150.0);

    let mut shown = ClipEventCursor::from_start();
    assert_eq!(
        advance(&mut shown, &reload, on_arrival),
        ["grab", "mag_out"]
    );

    let mut joined = ClipEventCursor::joined_at(on_arrival);
    assert!(advance(&mut joined, &reload, on_arrival).is_empty());
    // The clock may then name an earlier tick than the snapshot that carried it.
    assert!(advance(&mut joined, &reload, reload_at(60.0)).is_empty());
    assert_eq!(
        advance(&mut joined, &reload, reload_at(500.0)),
        ["mag_in", "seated"]
    );

    let mut joined_at_start = ClipEventCursor::joined_at(reload_at(0.0));
    assert_eq!(
        advance(&mut joined_at_start, &reload, reload_at(150.0)),
        ["mag_out"]
    );
}

#[test]
fn a_finished_action_pays_its_events_first() {
    let reload = reload_events();
    // The last frame before the end fell at 300 ms. One tick short of the
    // duration is as near as a reload that counts its first tick comes.
    for ticks in [29.0, 30.0] {
        let mut cursor = ClipEventCursor::from_start();
        advance(&mut cursor, &reload, reload_at(300.0));
        let mut fired = advance(&mut cursor, &reload, reload_ended_after(ticks));
        let mut next = ClipEventCursor::from_start();
        fired.extend(advance(&mut next, &reload, reload_at(0.0)));
        assert_eq!(fired, ["mag_in", "seated", "grab"], "after {ticks} ticks");
    }

    // One that began and ran out between two frames owes the lot.
    let mut unseen = ClipEventCursor::from_start();
    assert_eq!(
        advance(&mut unseen, &reload, reload_ended_after(29.0)),
        ["grab", "mag_out", "mag_in", "seated"]
    );
}

#[test]
fn a_cut_action_fires_nothing_later() {
    let reload = reload_events();
    // Cut at 200 ms, between the two inner events.
    let mut cursor = ClipEventCursor::from_start();
    assert_eq!(advance(&mut cursor, &reload, reload_at(50.0)), ["grab"]);
    let cut = reload_ended_after(12.0);
    assert!(!cut.is_finished());
    assert_eq!(advance(&mut cursor, &reload, cut), ["mag_out"]);

    // Two whole ticks short of the duration is still a cut.
    let mut cursor = ClipEventCursor::from_start();
    assert_eq!(
        advance(&mut cursor, &reload, reload_ended_after(28.0)),
        ["grab", "mag_out", "mag_in"]
    );
}

#[test]
fn a_mark_keeps_its_share_of_whichever_duration_was_latched() {
    let half = events(&[("half", 0.75)]);
    for total_ms in [500, 1_000, 2_360] {
        let at = |share: f64| {
            ClipTime::fitted(RELOAD_LENGTH, total_ms, f64::from(total_ms) * share).unwrap()
        };
        let mut cursor = ClipEventCursor::from_start();
        assert!(advance(&mut cursor, &half, at(0.499)).is_empty());
        assert_eq!(advance(&mut cursor, &half, at(0.501)), ["half"]);
    }
}

#[test]
fn a_clip_with_no_length_fires_its_start_once() {
    let pose = events(&[("start", 0.0)]);
    let mut looped = ClipEventCursor::from_start();
    assert_eq!(
        advance(&mut looped, &pose, ClipTime::looped(0.0, 0.0)),
        ["start"]
    );
    assert!(advance(&mut looped, &pose, ClipTime::looped(0.0, 5_000.0)).is_empty());

    let mut fitted = ClipEventCursor::from_start();
    let at = |elapsed_ms| ClipTime::fitted(0.0, 500, elapsed_ms).unwrap();
    assert_eq!(advance(&mut fitted, &pose, at(0.0)), ["start"]);
    assert!(advance(&mut fitted, &pose, at(500.0)).is_empty());
}
