// Clip time from an action's elapsed game time: fitted to a latched duration, or at
// the clip's own rate. Elapsed time is in milliseconds, as the weapon state's
// countdown keeps it.
// See: context/lib/entity_model.md §Components (Weapon clips)

use crate::clip_events::ClipEvent;

/// How near its duration an action must end to count as having run out, in ticks.
const RAN_OUT_WITHIN_TICKS: f64 = 2.0;

/// The tick is not exactly a sixtieth of a second, so a duration meant as whole
/// ticks misses them by a sliver: 500 ms is 29.9994. This much of a tick is taken
/// for that sliver, so an action cut two whole ticks early still counts as cut.
const WHOLE_TICK_SLACK: f64 = 0.05;

/// Where one evaluation is in its clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipTime {
    length: f32,
    /// Whole passes of a loop before this one.
    pass: u64,
    seconds: f32,
    finished: bool,
}

impl ClipTime {
    /// A clip of `length` seconds stretched over a latched duration. It reaches the
    /// clip's end exactly when `elapsed_ms` reaches `total_ms`, and holds there.
    /// `None` for a duration of 0, which plays no clip and owes no event.
    pub fn fitted(length: f32, total_ms: u32, elapsed_ms: f64) -> Option<Self> {
        if total_ms == 0 {
            return None;
        }
        let elapsed_ms = elapsed_or_start(elapsed_ms);
        if elapsed_ms >= f64::from(total_ms) {
            return Some(Self::end_of(length));
        }
        let length = playable(length);
        let progress = (elapsed_ms / f64::from(total_ms)) as f32;
        Some(Self {
            length,
            pass: 0,
            seconds: length * progress,
            finished: false,
        })
    }

    /// Where a fitted action that ended after `elapsed_ms` leaves its clip: the
    /// clip's end when it had [`ran_out`], else the point it was cut at.
    ///
    /// Advance the action's cursor to this once, then drop it. That pays every
    /// event a finished action still owes, though no evaluation fell on its last
    /// tick, and nothing past a cut.
    pub fn fitted_end(length: f32, total_ms: u32, elapsed_ms: f64, tick_dt: f32) -> Option<Self> {
        let left_at = Self::fitted(length, total_ms, elapsed_ms)?;
        Some(if ran_out(total_ms, elapsed_ms, tick_dt) {
            Self::end_of(length)
        } else {
            left_at
        })
    }

    /// A clip played once at its own rate, then held on its last frame.
    pub fn once(length: f32, elapsed_ms: f64) -> Self {
        let length = playable(length);
        let seconds = elapsed_or_start(elapsed_ms) / 1000.0;
        if seconds >= f64::from(length) {
            return Self::end_of(length);
        }
        Self {
            length,
            pass: 0,
            seconds: seconds as f32,
            finished: false,
        }
    }

    /// A clip looped at its own rate. It never finishes, and one with no length
    /// stays at its start.
    pub fn looped(length: f32, elapsed_ms: f64) -> Self {
        let length = playable(length);
        let at = |pass, seconds| Self {
            length,
            pass,
            seconds,
            finished: false,
        };
        if length == 0.0 {
            return at(0, 0.0);
        }
        let seconds = elapsed_or_start(elapsed_ms) / 1000.0;
        let span = f64::from(length);
        let pass = (seconds / span).floor();
        let into_pass = (seconds - pass * span).max(0.0) as f32;
        if into_pass >= length {
            return at(pass as u64 + 1, 0.0);
        }
        at(pass as u64, into_pass)
    }

    fn end_of(length: f32) -> Self {
        let length = playable(length);
        Self {
            length,
            pass: 0,
            seconds: length,
            finished: true,
        }
    }

    /// Seconds from the clip's start, `0..=length`. A loop's wrap is already taken,
    /// so sample it with [`crate::anim::Loop::Clamp`].
    pub fn seconds(&self) -> f32 {
        self.seconds
    }

    /// Whether the clip has played to its end. Never true of a loop.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub(super) fn pass(&self) -> u64 {
        self.pass
    }

    /// Whether playback that has come this far is past `event` on pass `pass`.
    pub(super) fn has_passed(&self, event: &ClipEvent, pass: u64) -> bool {
        if pass != self.pass {
            return pass < self.pass;
        }
        let waits_for_the_end = event.time > 0.0 && event.time >= self.length;
        self.finished || (event.time <= self.seconds && !waits_for_the_end)
    }

    pub(super) fn is_no_further_than(&self, other: &Self) -> bool {
        (self.pass, self.finished, self.seconds) <= (other.pass, other.finished, other.seconds)
    }
}

/// Whether a fitted action that ended after `elapsed_ms` counts as having run out,
/// and so owes every event to the clip's end, rather than as cut short.
///
/// It does within two ticks of its duration. A completed action can end a tick
/// short of it: some states count the tick they begin on, and a shell starts with
/// the fraction the last one carried over. So an action cut that late counts as run
/// out too.
///
/// Measure `elapsed_ms` from the tick the action began to the tick it ended
/// ([`elapsed_over_ticks_ms`]) on every peer. A state's own timer reads up to a tick
/// apart from that, and peers that measure differently answer differently.
pub fn ran_out(total_ms: u32, elapsed_ms: f64, tick_dt: f32) -> bool {
    let left_ms = f64::from(total_ms) - elapsed_or_start(elapsed_ms);
    left_ms <= 0.0 || left_ms < (RAN_OUT_WITHIN_TICKS - WHOLE_TICK_SLACK) * tick_ms(tick_dt)
}

/// Milliseconds in `ticks` fixed ticks. A presented tick may be fractional.
pub fn elapsed_over_ticks_ms(ticks: f64, tick_dt: f32) -> f64 {
    ticks * tick_ms(tick_dt)
}

/// The elapsed time a frame shows, where the latest tick left `elapsed_ms`. A timer
/// keeps no previous-tick copy, so the frame shows it `1 − alpha` of a tick behind.
/// Negative on a state's first tick; the clip times above read that as its start.
pub fn presented_elapsed_ms(elapsed_ms: f64, tick_dt: f32, alpha: f32) -> f64 {
    elapsed_ms - (1.0 - f64::from(alpha.clamp(0.0, 1.0))) * tick_ms(tick_dt)
}

/// The weapon countdown's own conversion, so the end of one tick and the start of
/// the next are the same instant.
fn tick_ms(tick_dt: f32) -> f64 {
    if tick_dt.is_finite() && tick_dt > 0.0 {
        f64::from(tick_dt) * 1000.0
    } else {
        0.0
    }
}

fn elapsed_or_start(elapsed_ms: f64) -> f64 {
    if elapsed_ms.is_finite() {
        elapsed_ms.max(0.0)
    } else {
        0.0
    }
}

fn playable(length: f32) -> f32 {
    if length.is_finite() {
        length.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
#[path = "time_tests.rs"]
mod tests;
