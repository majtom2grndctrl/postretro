// How a limited sky control travels: its rate, and what each stretch one way may switch on any one texel.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::sky_control_load::{Load, STUTTER_SWITCHES};
use super::value::{FLASH_MAX_TRANSITIONS, FLASH_WINDOW_SECONDS, INTENSITY_RATE_PER_SECOND};
use crate::flash_limiter::LimiterFrameUniform;

/// `at` moved toward `goal` by a frame's travel at `rate` a second.
pub(super) fn moved(at: f32, goal: f32, rate: f32, frame: &LimiterFrameUniform) -> f32 {
    let step = rate.min(INTENSITY_RATE_PER_SECOND) * frame.dt_rate;
    if (goal - at).abs() <= step {
        goal
    } else {
        at + (goal - at).signum() * step
    }
}

/// One stretch of travel in one direction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pass {
    /// Seconds since it last moved.
    age: f32,
    /// The most it switched any one texel, where it stutters.
    switches: u32,
}

/// Every pass that moved in the last second. A control's streaks are counted
/// alike.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Passes {
    held: [Pass; FLASH_MAX_TRANSITIONS],
    count: usize,
}

impl Passes {
    pub(super) fn age(&mut self, seconds: f32) {
        let mut kept = 0;
        for index in 0..self.count {
            let mut pass = self.held[index];
            pass.age += seconds;
            if pass.age <= FLASH_WINDOW_SECONDS {
                self.held[kept] = pass;
                kept += 1;
            }
        }
        self.count = kept;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub(super) fn count(&self) -> u32 {
        self.count as u32
    }

    /// What the last second has switched where the passes stutter.
    pub(super) fn spent(&self) -> u32 {
        self.held[..self.count]
            .iter()
            .map(|pass| pass.switches)
            .sum()
    }

    /// Holds one more pass. Every control has a budget that never takes more
    /// than there are places for.
    pub(super) fn push(&mut self, switches: u32) {
        self.held[self.count] = Pass { age: 0.0, switches };
        self.count += 1;
    }

    fn newest(&mut self) -> Option<&mut Pass> {
        self.held[..self.count].last_mut()
    }

    /// The newest pass moved this frame.
    pub(super) fn touch(&mut self) {
        if let Some(pass) = self.newest() {
            pass.age = 0.0;
        }
    }
}

/// What everything but a streak reads of one control.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Travel {
    pub(super) at: f32,
    /// The way of the newest pass: 1, -1, or 0 before any.
    way: f32,
    /// Its stutters switch as cuts do, until it has rested for a second.
    pub(super) cut: bool,
    pub(super) passes: Passes,
}

impl Travel {
    pub(super) fn standing_at(value: f32) -> Self {
        Self {
            at: value,
            ..Self::default()
        }
    }

    /// Moves toward `value`, or holds where a turn would flash some texel a
    /// fourth time in a second. `streaks` is what the control's streaks have
    /// spent of that second.
    pub(super) fn follow(
        &mut self,
        value: f32,
        load: &Load,
        streaks: u32,
        frame: &LimiterFrameUniform,
    ) {
        if self.at == value {
            return;
        }
        let way = (value - self.at).signum();
        let same_pass = way == self.way && !self.passes.is_empty();
        if !same_pass && !self.starts_pass(load, streaks) {
            return;
        }
        self.way = way;
        self.passes.touch();
        self.at = moved(self.at, value, INTENSITY_RATE_PER_SECOND, frame);
    }

    /// Whether the last second has room for one more pass.
    fn starts_pass(&mut self, load: &Load, streaks: u32) -> bool {
        if self.passes.is_empty() {
            // Texels the cut left off part way may light as the stutter returns.
            let part_way = self.cut && self.at > 0.0 && self.at < 1.0;
            self.cut = false;
            let switches = if load.stutters() {
                STUTTER_SWITCHES + u32::from(part_way)
            } else {
                1
            };
            return self.takes(load, switches, streaks);
        }
        if !load.stutters() || self.cut {
            return self.takes(load, 1, streaks);
        }
        // The turn drops the stutter, and that switches off any texel it had
        // lit: one that is lit has a switch of the stutter's still to come.
        let before = self.passes;
        if let Some(pass) = self.passes.newest() {
            pass.switches -= 1;
        }
        self.cut = self.takes(load, 2, streaks);
        if !self.cut {
            self.passes = before;
        }
        self.cut
    }

    fn takes(&mut self, load: &Load, switches: u32, streaks: u32) -> bool {
        let has_room = load.takes_pass(&self.passes, switches, streaks);
        if has_room {
            self.passes.push(switches);
        }
        has_room
    }

    /// The same travel over another level's texels, whose stutters the passes
    /// so far have not counted.
    pub(super) fn carried(mut self, old: &Load, new: &Load) -> Self {
        self.cut |= new.stutters() && !old.stutters() && !self.passes.is_empty();
        self
    }
}
