// Client lead control: the host's input-playout records into the fixed-tick time scale.
// See: context/lib/networking.md §Host input command queue (Lead control)

use std::time::Duration;

/// Half-width of the time-scale band: the scale stays within 1 ± this.
pub const SCALE_BAND: f64 = 0.05;

/// The slowest scale the controller emits.
pub const MIN_TIME_SCALE: f64 = 1.0 - SCALE_BAND;

/// The fastest scale the controller emits.
pub const MAX_TIME_SCALE: f64 = 1.0 + SCALE_BAND;

/// Proportional gain: scale change per tick of depth error. The loop delay is
/// about the round trip plus the depth, at most ~20 ticks at 150 ms, so
/// gain × delay stays under 1/e and the loop does not overshoot.
pub const GAIN_PER_TICK: f64 = 0.01;

/// Wall time without a newer record after which the scale returns to 1 and the
/// controller forgets what it held. Snapshot gaps on the supported link profile
/// never reach 500 ms; only a downlink outage does, and a stale report must not
/// hold the client off scale 1.
pub const STALE_RECORD_WINDOW: Duration = Duration::from_millis(500);

/// The time scale for one record: `1 + clamp(K·(target − depth), −band, +band)`.
/// Depth below the target speeds the client up, so more commands reach the
/// host per host tick; depth above slows it down.
#[must_use]
pub fn scale_for_record(depth_ticks: f32, target: u8) -> f64 {
    let error = f64::from(target) - f64::from(depth_ticks);
    1.0 + (GAIN_PER_TICK * error).clamp(-SCALE_BAND, SCALE_BAND)
}

/// Turns the input-playout records the client's snapshots carry into the scale
/// its `FrameTiming` applies. Pure: no I/O, no allocation. Only a record from a
/// snapshot newer than every one fed before moves it, and it holds that record's
/// scale until a newer one arrives or the stale window passes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LeadController {
    /// The newest snapshot sequence fed. Kept across [`Self::reset`], so a
    /// snapshot from before a participation exit never moves the scale after it.
    newest_sequence: Option<u32>,
    held: Option<HeldScale>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct HeldScale {
    scale: f64,
    /// Monotonic wall time the record was accepted at.
    accepted_at: Duration,
}

impl LeadController {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            newest_sequence: None,
            held: None,
        }
    }

    /// Feed the record one applied snapshot carried. `sequence` is the
    /// snapshot's sequence; one no newer than every sequence fed before is a
    /// reorder or duplicate and changes nothing: an overtaken snapshot never feeds
    /// the controller.
    /// `record` is its depth in ticks and the host's target, or `None` when the
    /// snapshot carries no record (no owned pawn, or no resolved stream), which
    /// returns the scale to 1. A non-finite depth is ignored. `now` is monotonic
    /// wall time, on the clock [`Self::tick`] reads.
    pub fn on_record(&mut self, sequence: u32, record: Option<(f32, u8)>, now: Duration) {
        if self
            .newest_sequence
            .is_some_and(|newest| sequence <= newest)
        {
            return;
        }
        let held = match record {
            None => None,
            Some((depth_ticks, _)) if !depth_ticks.is_finite() => return,
            Some((depth_ticks, target)) => Some(HeldScale {
                scale: scale_for_record(depth_ticks, target),
                accepted_at: now,
            }),
        };
        self.newest_sequence = Some(sequence);
        self.held = held;
    }

    /// The scale to apply this frame. Past the stale window since the last
    /// accepted record, it forgets that record and returns 1; the next newer
    /// record moves it again.
    pub fn tick(&mut self, now: Duration) -> f64 {
        if let Some(held) = self.held
            && now.saturating_sub(held.accepted_at) > STALE_RECORD_WINDOW
        {
            self.held = None;
        }
        self.scale()
    }

    /// The held scale, 1 with no record. Frames read it through [`Self::tick`],
    /// which also applies the stale window.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.held.map_or(1.0, |held| held.scale)
    }

    /// Return to scale 1 and forget the held record: at every participation
    /// exit, at session end and on a relevel's reveal frame, so a host seat or a new
    /// stream never inherits the previous stream's scale. The sequence cursor survives, so no snapshot from before the
    /// reset moves the scale after it; the next newer one does.
    pub fn reset(&mut self) {
        self.held = None;
    }

    /// [`Self::reset`] that also forgets the sequence cursor, for a new connection,
    /// which numbers its snapshots afresh. Production gets this from a fresh
    /// `ClientPrediction` (`Default`) per endpoint; only tests call it.
    #[cfg(test)]
    pub(crate) fn reset_for_connection(&mut self) {
        *self = Self::new();
    }
}

#[cfg(test)]
#[path = "lead_control_tests.rs"]
mod tests;
