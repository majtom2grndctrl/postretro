// A connected client's clock over a reload the host runs, moving between the
// host's samples and paced by nothing else.
// See: context/lib/movement.md §1 · context/lib/networking.md §Combat authority

use postretro_entities::EntityId;

use super::signals::{EquipPhase, ReloadCycle, WeaponInHand};
use crate::sound_events::ReloadReading;
use crate::view_feel::presented_weight::RESTART_PROGRESS_DROP;

/// Cycles per second assumed before two samples measure it: a two-second
/// reload, on the slow side of ordinary, because a clock that has to speed up
/// reads better than one that has to wait.
const ASSUMED_RATE: f32 = 0.5;

/// How long the rate believed before a cycle counts for against that cycle's
/// own samples, seconds. It keeps two samples that arrive bunched from reading
/// as a reload many times too fast, and is soon outweighed.
const PRIOR_RATE_S: f32 = 0.05;

/// The furthest an assumed rate may carry the clock past the only sample there
/// is, as a share of the cycle.
const MAX_ASSUMED_LEAD: f32 = 0.1;

/// Time a gap to the host's progress takes to close, seconds, where the speed
/// limits allow it.
const CATCH_UP_S: f32 = 0.1;

/// The clock's slowest and fastest, as shares of the measured rate. It never
/// stops for a host that is behind it, and never leaps after one ahead.
const SPEED_LIMITS: [f32; 2] = [0.5, 2.0];

/// Render-side integrator for the host's reload. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct HostReloadClock {
    running: Option<Running>,
}

impl HostReloadClock {
    /// Advance by one frame over the host's replicated reload and return the
    /// cycle it presents for the weapon in hand.
    ///
    /// It starts only on a sample, so never on the local press. A flag that is
    /// up at full progress is a reload already over, echoed, and starts
    /// nothing. A mixed reading says nothing either way, so the clock runs on
    /// while the same weapon stays in hand.
    pub(crate) fn advance(
        &mut self,
        hand: Option<WeaponInHand>,
        reading: ReloadReading,
        frame_dt: f32,
    ) -> Option<ReloadCycle> {
        let last = self.running.take();
        let hand = hand.filter(|hand| {
            hand.equip
                .is_none_or(|equip| equip.phase != EquipPhase::Lowering)
        })?;
        let mut running = last.filter(|last| last.weapon == hand.weapon);
        let mut begins = false;
        match reading {
            ReloadReading::Sample(sample) => {
                if !sample.active || !sample.wielded || sample.weapon != hand.weapon {
                    return None;
                }
                match running.as_mut() {
                    Some(running) => begins = running.advance(Some(sample.progress), frame_dt),
                    None if sample.progress < 1.0 => {
                        running = Some(Running::new(hand.weapon, sample.progress));
                        begins = true;
                    }
                    None => {}
                }
            }
            ReloadReading::Mixed => {
                if let Some(running) = running.as_mut() {
                    running.advance(None, frame_dt);
                }
            }
            ReloadReading::Absent => return None,
        }
        self.running = running;
        running.map(|running| ReloadCycle {
            progress: running.progress,
            length_s: 1.0 / running.rate,
            begins,
        })
    }
}

/// One cycle of the host's reload.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Running {
    weapon: EntityId,
    /// Presented share of the cycle, 0..=1. It never runs backwards.
    progress: f32,
    /// Cycles per second, by the samples so far.
    rate: f32,
    /// The rate believed when the cycle began.
    prior_rate: f32,
    /// Whether any two samples stand behind `rate`.
    measured: bool,
    /// The cycle's first sample, and the time since it arrived.
    first: f32,
    first_age_s: f32,
    /// The newest sample that differed from the one before, and the time since
    /// it arrived.
    newest: f32,
    newest_age_s: f32,
}

impl Running {
    fn new(weapon: EntityId, sample: f32) -> Self {
        Self {
            weapon,
            progress: sample,
            rate: ASSUMED_RATE,
            prior_rate: ASSUMED_RATE,
            measured: false,
            first: sample,
            first_age_s: 0.0,
            newest: sample,
            newest_age_s: 0.0,
        }
    }

    /// The next shell, at the rate the last one measured.
    fn next_cycle(self, sample: f32) -> Self {
        Self {
            rate: self.rate,
            prior_rate: self.rate,
            measured: self.measured,
            ..Self::new(self.weapon, sample)
        }
    }

    /// Advance by one frame. Returns whether the host is on its next cycle.
    fn advance(&mut self, sample: Option<f32>, frame_dt: f32) -> bool {
        let frame_dt = frame_dt.max(0.0);
        self.first_age_s += frame_dt;
        self.newest_age_s += frame_dt;
        if let Some(sample) = sample.filter(|sample| *sample != self.newest) {
            if sample < self.newest - RESTART_PROGRESS_DROP {
                *self = self.next_cycle(sample);
                return true;
            }
            self.measure(sample);
        }

        // The samples arrive late but at the host's own pace, so between them
        // the host is taken to run on at the measured rate, a stalled stream
        // included.
        let host = (self.newest + self.rate * self.newest_age_s).min(1.0);
        let [slowest, fastest] = SPEED_LIMITS.map(|limit| limit * self.rate);
        let catch_up = (host - self.progress) / CATCH_UP_S.max(frame_dt);
        let speed = (self.rate + catch_up).clamp(slowest, fastest);
        let furthest = if self.measured {
            1.0
        } else {
            (self.newest + MAX_ASSUMED_LEAD).min(1.0)
        };
        self.progress = (self.progress + speed * frame_dt)
            .min(furthest)
            .max(self.progress);
        false
    }

    /// Take a sample and the rate it gives over the whole cycle so far: the
    /// longer the baseline, the less one packet's delay or a lost one shows.
    fn measure(&mut self, sample: f32) {
        self.newest = sample;
        self.newest_age_s = 0.0;
        self.measured = true;
        let gained = (sample - self.first).max(0.0);
        self.rate = (self.prior_rate * PRIOR_RATE_S + gained) / (PRIOR_RATE_S + self.first_age_s);
    }
}

#[cfg(test)]
#[path = "host_reload_clock_tests.rs"]
mod tests;
