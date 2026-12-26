// Sky control verbs: the checked `setSkyControl` and `playSkyControl` steps.
// See: context/lib/scripting.md §10.4

/// `control.set(value, { periodMs? })`, a target-less system reaction body.
pub const SET_SKY_CONTROL: &str = "setSkyControl";

/// `control.play({ periodMs })`, a target-less system reaction body.
pub const PLAY_SKY_CONTROL: &str = "playSkyControl";

/// One validated `set`: ramp the named control from its current value.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyControlSet {
    pub control: String,
    /// `0..=1`.
    pub value: f32,
    /// Ramp length; 0 lands at once.
    pub period_ms: f32,
}

/// One validated `play`: run the named control from 0 to 1, then rest at 0.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyControlPlay {
    pub control: String,
    /// Length of the run, 0 or more.
    pub period_ms: f32,
}

/// One control as the last call on it left it: all a peer needs to draw it now
/// or later. The script clock `start_time` reads is whoever holds the move's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyControlMove {
    pub path: SkyControlPath,
    pub start_time: f64,
    pub period_ms: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkyControlPath {
    /// From one value to another, then resting there.
    Set { from: f32, to: f32 },
    /// From 0 to 1, then resting at 0.
    Play,
}

impl SkyControlMove {
    /// Where the control stands at script time `time`, `0..=1`.
    pub fn value_at(&self, time: f64) -> f32 {
        match (self.path, self.travelled(time)) {
            (SkyControlPath::Set { from, to }, Some(share)) => {
                (from + (to - from) * share).clamp(0.0, 1.0)
            }
            (SkyControlPath::Set { to, .. }, None) => to,
            (SkyControlPath::Play, share) => share.unwrap_or(0.0),
        }
    }

    /// The share of the period gone at `time`; `None` once it is over. A time
    /// before the start reads as the start.
    pub fn travelled(&self, time: f64) -> Option<f32> {
        let share = (time - self.start_time) * 1000.0 / f64::from(self.period_ms);
        (self.period_ms > 0.0 && share < 1.0).then(|| share.max(0.0) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(from: f32, to: f32, period_ms: f32) -> SkyControlMove {
        SkyControlMove {
            path: SkyControlPath::Set { from, to },
            start_time: 2.0,
            period_ms,
        }
    }

    #[test]
    fn a_set_ramps_to_its_value_and_stays() {
        let set = ramp(1.0, 0.2, 4000.0);
        for (time, value) in [(0.0, 1.0), (2.0, 1.0), (4.0, 0.6), (6.0, 0.2), (900.0, 0.2)] {
            assert!((set.value_at(time) - value).abs() < 1.0e-6, "at {time}");
        }
    }

    #[test]
    fn a_set_with_no_period_has_landed_already() {
        assert_eq!(ramp(1.0, 0.0, 0.0).value_at(2.0), 0.0);
    }

    #[test]
    fn a_play_runs_whole_and_rests_at_0() {
        let play = SkyControlMove {
            path: SkyControlPath::Play,
            start_time: 2.0,
            period_ms: 500.0,
        };
        for (time, value) in [
            (2.0, 0.0),
            (2.125, 0.25),
            (2.375, 0.75),
            (2.5, 0.0),
            (9.0, 0.0),
        ] {
            assert_eq!(play.value_at(time), value, "at {time}");
        }
        assert_eq!(play.travelled(2.5), None);
        let none = SkyControlMove {
            period_ms: 0.0,
            ..play
        };
        assert_eq!(none.value_at(2.0), 0.0);
        assert_eq!(none.travelled(2.0), None);
    }
}
