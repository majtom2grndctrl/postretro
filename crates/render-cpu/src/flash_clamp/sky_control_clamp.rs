// Sky control clamp: the photosensitivity limiter on what each control of a level's skies draws.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

//! Each control is limited alone, on its value and its streaks' starts and
//! nothing a frame has drawn. Its value crosses its range in 250 ms at the
//! fastest, no texel it drives flashes more than three times in a second, and
//! at most three of its streaks start in one. All it drives spends from one
//! budget, and from one on each layer it touches. The value is served first:
//! it is what the level shows, where a streak missed is one flash fewer. What
//! script asked for is read and never written.

use postretro_level_format::sky::SkySection;

use super::sky_control_load::Load;
use super::sky_control_streaks::{Room, Streaks};
use super::sky_control_travel::Travel;
use crate::flash_limiter::{LimiterFrameInput, LimiterFrameUniform, pack_limiter_frame};
use crate::sky::DrawnControls;

/// Where script has one control this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyControlInput {
    pub value: f32,
    /// Counts the calls script has made on it. Of several in one frame only
    /// the last is seen.
    pub call: u32,
    /// The last call, where it is a `play`.
    pub play: Option<SkyPlay>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyPlay {
    /// Which of a streak's maps it shows, counted round them.
    pub map: u32,
    pub seconds: f32,
    /// Its period is not over.
    pub running: bool,
}

/// One control's limiter, from the frame it first draws on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ControlClamp {
    call: u32,
    travel: Travel,
    streaks: Streaks,
}

impl ControlClamp {
    fn opening(input: &SkyControlInput, load: &Load) -> Self {
        Self {
            call: input.call,
            travel: Travel::standing_at(input.value),
            streaks: Streaks::opening(input, load),
        }
    }

    fn follow(&mut self, input: &SkyControlInput, load: &Load, frame: &LimiterFrameUniform) {
        self.travel.passes.age(frame.dt_window);
        self.streaks.passes.age(frame.dt_window);
        let streaks = self.streaks.passes.spent();
        self.travel.follow(input.value, load, streaks, frame);
        let room = Room {
            load,
            passes: &self.travel.passes,
        };
        let new_call = input.call != self.call;
        self.streaks.follow(input, new_call, room, frame);
        self.call = input.call;
    }

    fn carried(self, old: &Load, new: &Load) -> Self {
        Self {
            travel: self.travel.carried(old, new),
            streaks: self.streaks.carried(new),
            ..self
        }
    }
}

/// Each frame: [`Self::limit`], then [`Self::finish_presentation`] once the
/// renderer knows whether the frame presented.
#[derive(Clone, Debug, Default)]
pub struct SkyControlClamp {
    /// Per control: what it may switch.
    loads: Vec<Load>,
    /// Per control: `None` until the limiter first runs on it, and again once
    /// it is turned off.
    controls: Vec<Option<ControlClamp>>,
    /// `controls` as the unsettled frame began, restored if it never presents.
    frame_start: Vec<Option<ControlClamp>>,
    /// The presented time of the frame limited and not yet settled.
    unsettled: Option<LimiterFrameInput>,
    /// That of frames that never presented, which the next takes on.
    unconsumed: Option<LimiterFrameInput>,
}

impl SkyControlClamp {
    /// Fresh for a level's controls, in the order its section lists them.
    pub fn for_level(section: &SkySection) -> Self {
        let loads = Load::of_level(section);
        Self {
            controls: vec![None; loads.len()],
            frame_start: vec![None; loads.len()],
            loads,
            unsettled: None,
            unconsumed: None,
        }
    }

    /// This clamp for the next level, each control going on from the one of
    /// `old` that `from` names, or fresh.
    #[must_use]
    pub fn carrying(mut self, old: &Self, from: &[Option<usize>]) -> Self {
        for ((control, new), from) in self.controls.iter_mut().zip(&self.loads).zip(from) {
            let Some(from) = *from else {
                continue;
            };
            let before = old.controls.get(from).copied().flatten();
            *control = before.map(|clamp| clamp.carried(&old.loads[from], new));
        }
        self.unconsumed = old.unconsumed;
        self
    }

    /// What this frame draws of `inputs`, one a control of the level.
    pub fn limit(
        &mut self,
        inputs: &[SkyControlInput],
        frame: &LimiterFrameUniform,
        drawn: &mut DrawnControls,
    ) {
        let mut elapsed = LimiterFrameInput {
            elapsed_seconds: frame.dt_window,
        };
        if let Some(unconsumed) = self.unconsumed.take() {
            elapsed = unconsumed.merge(elapsed);
        }
        self.unsettled = Some(elapsed);
        self.frame_start.clone_from(&self.controls);
        let frame = pack_limiter_frame(elapsed, frame.enabled, frame.init);

        drawn.values.clear();
        drawn.streaks.clear();
        drawn.plays.clear();
        drawn.cut.clear();
        drawn.unlit.clear();
        drawn.limited = frame.enabled;
        for ((control, load), input) in self.controls.iter_mut().zip(&self.loads).zip(inputs) {
            if !frame.enabled {
                *control = None;
                drawn.values.push(input.value);
                drawn.streaks.push(input.value);
                drawn.plays.push(input.play.map_or(0, |play| play.map));
                drawn.cut.push(false);
                drawn.unlit.push(false);
                continue;
            }
            // The first frame has nothing to fade from: it draws as asked.
            let clamp = match control {
                Some(clamp) if !frame.init => {
                    clamp.follow(input, load, &frame);
                    clamp
                }
                _ => control.insert(ControlClamp::opening(input, load)),
            };
            let run = clamp.streaks.run;
            drawn.values.push(clamp.travel.at);
            drawn.streaks.push(run.map_or(0.0, |run| run.at));
            drawn.plays.push(run.map_or(0, |run| run.map));
            drawn.cut.push(clamp.travel.cut || load.cuts);
            drawn.unlit.push(run.is_some_and(|run| !run.lit));
        }
    }

    /// A frame whose surface acquire failed never consumes its presented time:
    /// every control returns to where the frame began, and the next frame
    /// takes the time on.
    pub fn finish_presentation(&mut self, presented: bool) {
        let Some(elapsed) = self.unsettled.take() else {
            return;
        };
        if !presented {
            std::mem::swap(&mut self.controls, &mut self.frame_start);
            self.unconsumed = Some(elapsed);
        }
    }
}

#[cfg(test)]
#[path = "sky_control_clamp_tests.rs"]
mod tests;
