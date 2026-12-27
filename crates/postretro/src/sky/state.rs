// What script last told each of a level's sky controls, and what this peer draws of it each frame.
// See: context/lib/scripting.md §10.4 · context/lib/networking.md §Current contract

use postretro_foundation::{SkyControlMove, SkyControlPath, SkyControlPlay, SkyControlSet};
use postretro_level_format::sky::SkySection;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::flash_clamp::{SkyControlClamp, SkyControlInput, SkyPlay};
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;
use postretro_render_cpu::sky::DrawnControls;

/// One call script made, waiting for the host's next tick.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SkyControlCall {
    Set(SkyControlSet),
    Play(SkyControlPlay),
}

impl From<SkyControlSet> for SkyControlCall {
    fn from(set: SkyControlSet) -> Self {
        Self::Set(set)
    }
}

impl From<SkyControlPlay> for SkyControlCall {
    fn from(play: SkyControlPlay) -> Self {
        Self::Play(play)
    }
}

/// One control some sky of the level uses.
#[derive(Debug, Clone)]
pub(super) struct Control {
    pub(super) name: String,
    /// Where it stands until a call moves it.
    pub(super) start: f32,
    /// The last call, on this peer's script clock.
    pub(super) moved: Option<SkyControlMove>,
    /// Which of a streak's maps the last play shows, counted round them.
    pub(super) map: u32,
    /// Counts the calls, so the limiter tells a new play from the last one.
    pub(super) calls: u32,
    /// On a client, its entry in the host's newest record, on the host's clock.
    pub(super) heard: Option<SkyControlMove>,
    /// That entry waits for the host's clock to be known.
    pub(super) waiting: bool,
}

impl Control {
    pub(super) fn new(name: &str, start: f32) -> Self {
        Self {
            name: name.to_owned(),
            start,
            moved: None,
            map: 0,
            calls: 0,
            heard: None,
            waiting: false,
        }
    }

    pub(super) fn value_at(&self, time: f64) -> f32 {
        self.moved.map_or(self.start, |moved| moved.value_at(time))
    }

    pub(super) fn take(&mut self, moved: Option<SkyControlMove>, map: u32) {
        self.moved = moved;
        self.map = map;
        self.calls = self.calls.wrapping_add(1);
    }

    fn input(&self, time: f64) -> SkyControlInput {
        let play = self
            .moved
            .filter(|moved| moved.path == SkyControlPath::Play)
            .map(|play| SkyPlay {
                map: self.map,
                seconds: play.period_ms / 1000.0,
                running: play.travelled(time).is_some(),
            });
        SkyControlInput {
            value: self.value_at(time),
            call: self.calls,
            play,
        }
    }
}

/// A level's sky controls on this peer. Empty where it has no sky.
#[derive(Debug, Clone, Default)]
pub(crate) struct SkyControls {
    /// In the order the level's Sky section lists them, which is the order its
    /// sky draws them in.
    pub(super) controls: Vec<Control>,
    /// Calls script has made since the last tick, in order.
    pub(super) pending: Vec<SkyControlCall>,
    /// The controls a call has moved: what every snapshot carries.
    record: Vec<(String, SkyControlMove)>,
    /// A client has heard from its host since it joined or loaded.
    pub(super) has_heard: bool,
    /// The level has drawn a frame.
    opened: bool,
    pub(super) clamp: SkyControlClamp,
    inputs: Vec<SkyControlInput>,
    drawn: DrawnControls,
}

impl SkyControls {
    /// The controls of an installed level, at their start values.
    pub(crate) fn of(level: &LevelWorld) -> Self {
        level.sky.as_ref().map(Self::for_level).unwrap_or_default()
    }

    pub(crate) fn for_level(section: &SkySection) -> Self {
        Self {
            controls: section
                .controls
                .iter()
                .map(|control| Control::new(&control.name, control.start))
                .collect(),
            clamp: SkyControlClamp::for_level(section),
            ..Self::default()
        }
    }

    /// Holds the flash limiter to a previewed sky, whose layers may switch
    /// other texels. Every control keeps its value, its calls and what the
    /// limiter has shown of it. `section` lists this level's controls first.
    #[cfg(all(debug_assertions, feature = "dev-tools"))]
    pub(super) fn follow_sky(&mut self, section: &SkySection) {
        let from: Vec<_> = (0..self.controls.len()).map(Some).collect();
        self.clamp = SkyControlClamp::for_level(section).carrying(&self.clamp, &from);
    }

    pub(crate) fn queue(&mut self, call: SkyControlCall) {
        self.pending.push(call);
    }

    /// Applies the queued calls at script time `time`, in order. Each starts
    /// from what the one before it left. One on a control no sky here uses does
    /// nothing.
    pub(crate) fn apply_pending(&mut self, time: f64) {
        if self.pending.is_empty() {
            return;
        }
        for call in self.pending.drain(..) {
            let (name, period_ms) = match &call {
                SkyControlCall::Set(set) => (&set.control, set.period_ms),
                SkyControlCall::Play(play) => (&play.control, play.period_ms),
            };
            let Some(control) = self
                .controls
                .iter_mut()
                .find(|control| control.name == *name)
            else {
                continue;
            };
            let (path, map) = match &call {
                SkyControlCall::Set(set) => {
                    let from = control.value_at(time);
                    (
                        SkyControlPath::Set {
                            from,
                            to: set.value,
                        },
                        0,
                    )
                }
                SkyControlCall::Play(_) => (SkyControlPath::Play, map_of_play(time)),
            };
            let moved = SkyControlMove {
                path,
                start_time: time,
                period_ms,
            };
            control.take(Some(moved), map);
        }
        self.write_record();
    }

    pub(super) fn write_record(&mut self) {
        self.record.clear();
        self.record.extend(
            self.controls
                .iter()
                .filter_map(|control| Some((control.name.clone(), control.moved?))),
        );
    }

    /// Every control a call has moved, on the host's script clock: enough for
    /// a peer that joins now to draw what the host draws from here on.
    pub(crate) fn record(&self) -> &[(String, SkyControlMove)] {
        &self.record
    }

    /// What this frame draws, held to the flash limiter's bounds; `None` in a
    /// level with no sky control. Calls `levelLoad` made land before the
    /// level's first drawn frame, which no tick comes before.
    pub(crate) fn present(
        &mut self,
        time: f64,
        limiter: &LimiterFrameUniform,
    ) -> Option<&DrawnControls> {
        if self.controls.is_empty() {
            return None;
        }
        if !self.opened {
            self.opened = true;
            self.apply_pending(time);
        }
        self.inputs.clear();
        self.inputs
            .extend(self.controls.iter().map(|control| control.input(time)));
        self.clamp.limit(&self.inputs, limiter, &mut self.drawn);
        Some(&self.drawn)
    }

    pub(crate) fn finish_presentation(&mut self, presented: bool) {
        self.clamp.finish_presentation(presented);
    }
}

/// Which of a streak's maps the play that starts at `start_time` on the host's
/// clock shows, counted round them. Every peer works it out from that time
/// alone, so all draw one map. The time's bits are stirred together because
/// plays at even spaces would otherwise keep landing on one map. This picks
/// which whole painted map a play shows: rule S4 bars it from any texel rule.
pub(super) fn map_of_play(start_time: f64) -> u32 {
    let mut bits = start_time.to_bits();
    for odd in [0xff51_afd7_ed55_8ccd, 0xc4ce_b9fe_1a85_ec53] {
        bits = (bits ^ (bits >> 33)).wrapping_mul(odd);
    }
    (bits >> 33) as u32
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
