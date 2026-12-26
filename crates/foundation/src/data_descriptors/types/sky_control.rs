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
