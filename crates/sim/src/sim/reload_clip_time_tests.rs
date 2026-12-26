// Weapon clips are fitted to this countdown, so clip time is proved on its own
// arithmetic: ticks that miss a whole millisecond, and shells that carry a fraction.

use postretro_foundation::TICK_DURATION;
use postretro_model::clip_events::ClipEvent;
use postretro_model::clip_playback::{ClipEventCursor, ClipTime, elapsed_over_ticks_ms, ran_out};
use proptest::prelude::*;

use super::*;
use crate::alloc_probe::AllocSnapshot;

const TICK_30: f32 = 1.0 / 30.0;
const TICK_240: f32 = 1.0 / 240.0;

fn tick_60() -> f32 {
    TICK_DURATION.as_secs_f32()
}

struct Countdown {
    total_ms: u32,
    remaining_ms: u32,
    sub_ms: f64,
}

impl Countdown {
    /// A step that starts `carry_ms` in, as a shell starts with what the last one
    /// ran over. The carry must be shorter than the step.
    fn begin(total_ms: u32, carry_ms: f64) -> Self {
        Self {
            total_ms,
            remaining_ms: total_ms - carry_ms.floor() as u32,
            sub_ms: carry_ms.fract(),
        }
    }

    /// Run one tick: what it ran over by, once the step has ended.
    fn advance(&mut self, tick_dt: f32) -> Option<f64> {
        advance_countdown(&mut self.remaining_ms, &mut self.sub_ms, tick_dt)
    }

    fn elapsed_ms(&self) -> f64 {
        f64::from(self.total_ms - self.remaining_ms) + self.sub_ms
    }
}

/// Ticks from the one a reload's step begins on to the one it ends on. The first
/// step counts the tick it begins on; the next begins on the tick the last ended.
fn ticks_begin_to_end(step: usize, ticks_run: u32) -> u32 {
    if step == 0 { ticks_run - 1 } else { ticks_run }
}

proptest! {
    #[test]
    fn fitted_clip_time_ends_with_its_state(
        tick_dt in prop::sample::select(vec![TICK_30, tick_60(), TICK_240]),
        totals_ms in prop::collection::vec(40u32..3_000, 1..4),
        length in 0.1f32..6.0,
        frame_alpha in 0.0f32..1.0,
    ) {
        let mut carry_ms = 0.0;
        for (step, total_ms) in totals_ms.into_iter().enumerate() {
            let mut countdown = Countdown::begin(total_ms, carry_ms);
            let mut ticks_run = 0;
            // As the engine times it: in ticks from the one it begins on, which had
            // already left this much on the timer besides itself.
            let mut lead_ms = 0.0;
            let mut last = 0.0f32;
            carry_ms = loop {
                ticks_run += 1;
                if let Some(over_ms) = countdown.advance(tick_dt) {
                    break over_ms;
                }
                if ticks_run == 1 {
                    lead_ms = countdown.elapsed_ms() - tick_ms(tick_dt);
                }
                for alpha in [0.0, frame_alpha, 1.0] {
                    let ticks = f64::from(ticks_run - 1) + f64::from(alpha);
                    let shown_ms = elapsed_over_ticks_ms(ticks, tick_dt) + lead_ms;
                    let shown = ClipTime::fitted(length, total_ms, shown_ms).unwrap();
                    prop_assert!(!shown.is_finished(), "the state still runs: {shown:?}");
                    prop_assert!(shown.seconds() >= last, "{last} s, then {shown:?}");
                    last = shown.seconds();
                }
            };

            // The state zeroes its timer as it ends, so the ticks it spanned speak
            // for it.
            let ticks = f64::from(ticks_begin_to_end(step, ticks_run));
            let elapsed_ms = elapsed_over_ticks_ms(ticks, tick_dt);
            let end = ClipTime::fitted_end(length, total_ms, elapsed_ms, tick_dt).unwrap();
            prop_assert!(end.is_finished());
            prop_assert_eq!(end.seconds(), length);
            if ticks_run > 1 {
                let one_tick = f64::from(length) * tick_ms(tick_dt) / f64::from(total_ms);
                let last_step = f64::from(end.seconds() - last);
                prop_assert!(
                    last_step <= one_tick + 1.0e-4,
                    "the last tick moves the clip {last_step} s, over {one_tick} s"
                );
            }
        }
    }
}

#[test]
fn every_finished_shell_counts_as_run_out_though_its_ticks_vary() {
    for (tick_dt, expected) in [
        (TICK_30, [9u32, 10, 9, 10, 9, 10, 10, 9]),
        (tick_60(), [19, 19, 19, 19, 19, 20, 19, 19]),
        (TICK_240, [76, 77, 77, 77, 76, 77, 77, 77]),
    ] {
        const SHELL_MS: u32 = 320;
        let mut carry_ms = 0.0;
        let mut spans = Vec::new();
        for step in 0..expected.len() {
            let mut shell = Countdown::begin(SHELL_MS, carry_ms);
            let mut ticks_run = 0;
            carry_ms = loop {
                ticks_run += 1;
                if let Some(over_ms) = shell.advance(tick_dt) {
                    break over_ms;
                }
            };
            spans.push(ticks_begin_to_end(step, ticks_run));
        }
        assert_eq!(spans, expected, "at {tick_dt} s ticks");

        for span in spans {
            let ended_after = |ticks: u32| {
                let elapsed_ms = elapsed_over_ticks_ms(f64::from(ticks), tick_dt);
                ran_out(SHELL_MS, elapsed_ms, tick_dt)
            };
            assert!(ended_after(span), "a shell that ran {span} ticks finished");
            assert!(!ended_after(span - 3), "one cut three ticks sooner did not");
        }
    }
}

#[test]
fn evaluating_a_clips_events_allocates_nothing() {
    let event = |name: &str, time| ClipEvent {
        name: name.to_string(),
        time,
        end: None,
    };
    let events = [event("late", 0.4), event("start", 0.0), event("end", 0.5)];
    let mut cursor = ClipEventCursor::from_start();
    let mut fired = 0;

    let probe = AllocSnapshot::arm();
    for tick in 0..120 {
        let elapsed_ms = elapsed_over_ticks_ms(f64::from(tick), tick_60());
        cursor.advance(&events, ClipTime::looped(0.5, elapsed_ms), |_| fired += 1);
    }
    assert_eq!(probe.allocs_since(), 0);
    assert!(fired >= 9, "the loop's events fired, {fired} times");
}
