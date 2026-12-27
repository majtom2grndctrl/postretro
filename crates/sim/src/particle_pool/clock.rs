// When one layer's particles fall due: its delay, its burst and its rate.
// See: context/lib/entity_model.md §8.

//! Each particle has its own due moment, worked out from the layer's start and
//! never from a frame's, so the same ones leave at every frame rate.

use std::ops::Range;

use postretro_foundation::ParticleLayer;

use super::draws::Draws;

/// Keeps rounding from adding a particle at the very end of a duration.
const COUNT_SLACK: f64 = 1.0e-6;

fn seconds(milliseconds: f32) -> f64 {
    f64::from(milliseconds) / 1000.0
}

/// Particles that fall due in one step, evenly apart.
pub(super) struct Batch {
    /// Their places in the layer, which their draws come from.
    pub(super) numbers: Range<u64>,
    /// Seconds old the first is at the start of the step; negative inside it.
    first_age: f64,
    /// Seconds between one and the next.
    apart: f64,
}

impl Batch {
    const NONE: Self = Self {
        numbers: 0..0,
        first_age: 0.0,
        apart: 0.0,
    };

    /// Seconds old `number` is at the start of the step.
    pub(super) fn age(&self, number: u64) -> f64 {
        self.first_age - (number - self.numbers.start) as f64 * self.apart
    }
}

/// One layer's time. Every moment is in seconds from the layer's beginning.
#[derive(Clone)]
pub(super) struct LayerClock {
    /// The start of the coming step. Negative where the beginning itself lies
    /// inside that step.
    now: f64,
    /// When the delay ends: the burst falls due and the rate begins.
    start: f64,
    /// How many the burst throws; `None` once its moment has passed.
    burst: Option<u32>,
    rate: RateClock,
    /// Whether a rate with a duration has run out. It never runs again.
    rate_over: bool,
}

impl LayerClock {
    /// Draws the delay and the burst, once for the clock's whole run.
    pub(super) fn new(layer: &ParticleLayer, mut draws: Draws, now: f64) -> Self {
        let start = seconds(layer.delay_ms.at(draws.unit()));
        let burst = draws.count(layer.burst);
        Self {
            now,
            start,
            burst: Some(burst),
            rate: RateClock::new(start, u64::from(burst)),
            rate_over: false,
        }
    }

    /// Take up an edited `layer`, `fresh` being its clock as if new. A layer
    /// past its delay keeps all it has done; one still waiting takes the new
    /// delay and burst, counted from its own beginning.
    pub(super) fn adopt(&mut self, layer: &ParticleLayer, fresh: Self) {
        if self.rate_over && layer.duration_ms.is_none() {
            // A rate with no end has not run out, whatever the one before it
            // did. It owes nothing for the time between.
            self.rate_over = false;
            let next = self.rate.first_number + self.rate.thrown;
            self.rate = RateClock::new(self.now, next);
        }
        let Some(burst) = fresh.burst.filter(|_| self.burst.is_some()) else {
            return;
        };
        self.start = fresh.start.max(self.now);
        self.burst = Some(burst);
        self.rate = RateClock::new(self.start, u64::from(burst));
    }

    /// The burst alone, where it is due by the throw itself. A rate with an end
    /// runs from the end of the delay, however late the throw is: what it owes
    /// by now falls due in the coming step, aged.
    pub(super) fn launch(&mut self, layer: &ParticleLayer) -> Batch {
        if layer.duration_ms.is_some() {
            self.rate.set(f64::from(layer.rate), self.start);
        }
        self.burst_by(self.now.max(0.0), self.now - seconds(layer.lifetime_ms.max))
    }

    /// Move on by one step, with the layer's rate scaled by `scale`. Returns
    /// the burst, then the rate's particles. Those a long step outlives are
    /// numbered but left out.
    pub(super) fn advance(&mut self, layer: &ParticleLayer, delta: f32, scale: f32) -> [Batch; 2] {
        let end = self.now + f64::from(delta);
        // Whoever was born by then has ended by the end of the step.
        let ended = end - seconds(layer.lifetime_ms.max);
        let burst = self.burst_by(end, ended);

        self.rate
            .set(f64::from(layer.rate) * f64::from(scale.max(0.0)), self.now);
        let mut rated = Batch::NONE;
        if !self.rate_over {
            let stop = layer
                .duration_ms
                .map(|duration| self.start + seconds(duration));
            rated = self.rate.throw(self.now, end, stop, ended);
            self.rate_over = layer.rate > 0.0 && stop.is_some_and(|stop| end >= stop);
        }
        self.now = end;
        [burst, rated]
    }

    fn burst_by(&mut self, end: f64, ended: f64) -> Batch {
        if end >= self.start
            && let Some(burst) = self.burst.take()
            && self.start > ended
        {
            return Batch {
                numbers: 0..u64::from(burst),
                first_age: self.now - self.start,
                apart: 0.0,
            };
        }
        Batch::NONE
    }

    /// Whether a throw of `layer` has no more to give. Its rate needs an end
    /// to run at all.
    pub(super) fn finished(&self, layer: &ParticleLayer) -> bool {
        let rated = layer.rate > 0.0 && layer.duration_ms.is_some();
        self.burst.is_none() && (self.rate_over || !rated)
    }
}

/// A rate's particles, counted from the last time the rate changed, so no
/// rounding builds up from step to step.
#[derive(Clone)]
struct RateClock {
    per_second: f64,
    since: f64,
    /// Share of a particle still to run at `since` before the next is due. The
    /// layer's first leaves at its start.
    lead: f64,
    thrown: u64,
    /// The place in the layer of the first since then.
    first_number: u64,
}

impl RateClock {
    fn new(start: f64, first_number: u64) -> Self {
        Self {
            per_second: 0.0,
            since: start,
            lead: 0.0,
            thrown: 0,
            first_number,
        }
    }

    /// Change the rate from `now` on, keeping the share already run.
    fn set(&mut self, per_second: f64, now: f64) {
        if per_second == self.per_second {
            return;
        }
        let now = now.max(self.since);
        self.lead = (self.lead + self.thrown as f64 - self.run(now)).max(0.0);
        self.first_number += self.thrown;
        self.thrown = 0;
        self.since = now;
        self.per_second = per_second;
    }

    /// Particles' worth of rate run from the last change to `moment`.
    fn run(&self, moment: f64) -> f64 {
        (moment - self.since) * self.per_second
    }

    /// How many are due by `moment`, itself included.
    fn due_by(&self, moment: f64) -> u64 {
        let run = self.run(moment) - self.lead;
        if self.per_second <= 0.0 || run < 0.0 {
            return 0;
        }
        run as u64 + 1
    }

    /// How many are due before `moment`.
    fn due_before(&self, moment: f64) -> u64 {
        (self.run(moment) - self.lead - COUNT_SLACK).ceil().max(0.0) as u64
    }

    /// Those due from the step's start, `now`, to its `end` and before `stop`,
    /// save any born by `ended`.
    fn throw(&mut self, now: f64, end: f64, stop: Option<f64>, ended: f64) -> Batch {
        let due = stop
            .map_or(u64::MAX, |stop| self.due_before(stop))
            .min(self.due_by(end));
        let first = self.thrown.max(self.due_by(ended));
        self.thrown = self.thrown.max(due);
        if first >= due {
            return Batch::NONE;
        }
        let born = self.since + (self.lead + first as f64) / self.per_second;
        Batch {
            numbers: self.first_number + first..self.first_number + due,
            first_age: now - born,
            apart: 1.0 / self.per_second,
        }
    }
}
