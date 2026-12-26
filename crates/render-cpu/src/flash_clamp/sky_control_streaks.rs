// The streak a limited sky control draws: at most three start in a second, and one refused stays dark.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::sky_control_clamp::{SkyControlInput, SkyPlay};
use super::sky_control_travel::{Passes, moved};
use super::value::INTENSITY_RATE_PER_SECOND;
use crate::flash_limiter::LimiterFrameUniform;

/// A streak lights a texel once and puts it out.
const STREAK_SWITCHES: u32 = 2;

/// A streak on its way across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Run {
    pub(super) at: f32,
    /// 1, -1, or 0 while it has only stood.
    way: f32,
    /// Which of the streak's maps, counted round them; 0 for a `set`'s.
    pub(super) map: u32,
    /// Travel a second, once no call drives it.
    rate: f32,
    /// The last call drives it. One whose place a refused play took ends on
    /// its own.
    driven: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Streaks {
    pub(super) run: Option<Run>,
    /// The end the control last rested at: where a `set` lights a streak from.
    rest: f32,
    /// The `set` under way was refused, and lights nothing until it lands.
    refused: bool,
    passes: Passes,
}

fn is_between(value: f32) -> bool {
    value > 0.0 && value < 1.0
}

impl Streaks {
    /// Drawn as asked, with nothing before it to count.
    pub(super) fn opening(input: &SkyControlInput) -> Self {
        let mut opening = Self::default();
        let playing = input.play.filter(|play| play.running);
        if playing.is_some() || is_between(input.value) {
            opening.passes.admit(STREAK_SWITCHES);
            opening.run = Some(match playing {
                Some(play) => Run {
                    at: input.value,
                    ..Run::of(play)
                },
                None => Run::set_from(input.value, 0.0),
            });
        } else {
            opening.rest = input.value;
        }
        opening
    }

    pub(super) fn follow(
        &mut self,
        input: &SkyControlInput,
        new_call: bool,
        frame: &LimiterFrameUniform,
    ) {
        self.passes.age(frame.dt_window);
        if new_call {
            self.refused = false;
            self.take_call(input.play);
        }
        match input.play {
            Some(play) => self.follow_play(input.value, play, frame),
            None => self.follow_set(input.value, frame),
        }
        if self.run.is_none() && !is_between(input.value) {
            self.rest = input.value;
            self.refused = false;
        }
    }

    fn take_call(&mut self, play: Option<SkyPlay>) {
        let Some(play) = play else {
            return;
        };
        if !play.running {
            self.goes_dark();
        } else if self.starts() {
            self.run = Some(Run::of(play));
        } else if let Some(run) = &mut self.run {
            run.driven = false;
        }
    }

    /// Whether one more may start. The streak it would replace goes dark now,
    /// however long it has stood.
    fn starts(&mut self) -> bool {
        if self.run.is_some() {
            self.moved_now();
        }
        self.passes.admit(STREAK_SWITCHES)
    }

    fn goes_dark(&mut self) {
        if self.run.take().is_some() {
            self.moved_now();
        }
    }

    /// Counts what the streak under way switches this frame.
    fn moved_now(&mut self) {
        if self.passes.is_empty() {
            self.passes.admit(STREAK_SWITCHES);
        }
        self.passes.touch();
    }

    /// Forward only: a play the script has ended, or one that fell behind it,
    /// goes on to its end and then dark.
    fn follow_play(&mut self, value: f32, play: SkyPlay, frame: &LimiterFrameUniform) {
        let Some(run) = self.run else {
            return;
        };
        if !run.driven {
            return self.ends(run, run.rate, frame);
        }
        if play.running {
            return self.moves(run, value.max(run.at), INTENSITY_RATE_PER_SECOND, frame);
        }
        self.ends(run, INTENSITY_RATE_PER_SECOND, frame);
    }

    fn follow_set(&mut self, value: f32, frame: &LimiterFrameUniform) {
        let run = match self.run {
            Some(run) => run,
            None if self.refused || !is_between(value) => return,
            None => {
                if !self.starts() {
                    self.refused = true;
                    return;
                }
                Run::set_from(self.rest, (value - self.rest).signum())
            }
        };
        let way = if run.at == value {
            run.way
        } else {
            (value - run.at).signum()
        };
        if !is_between(value) {
            // Landed: the way it was going, it runs out; any other way it is
            // over, and never runs back.
            if way == run.way && run.at != value {
                return self.moves(run, value, INTENSITY_RATE_PER_SECOND, frame);
            }
            return self.goes_dark();
        }
        let turned = way * run.way < 0.0;
        if (turned || run.map != 0) && !self.starts() {
            self.refused = true;
            self.run = None;
            return;
        }
        let run = Run::set_from(run.at, way);
        self.moves(run, value, INTENSITY_RATE_PER_SECOND, frame);
    }

    fn ends(&mut self, run: Run, rate: f32, frame: &LimiterFrameUniform) {
        let end = if run.way < 0.0 { 0.0 } else { 1.0 };
        self.moves(run, end, rate, frame);
    }

    fn moves(&mut self, mut run: Run, goal: f32, rate: f32, frame: &LimiterFrameUniform) {
        let from = run.at;
        run.at = moved(from, goal, rate, frame);
        if run.at != from {
            self.moved_now();
        }
        let ended = if run.way < 0.0 {
            run.at <= 0.0
        } else {
            run.at >= 1.0
        };
        self.run = (!ended).then_some(run);
    }
}

impl Run {
    fn of(play: SkyPlay) -> Self {
        Self {
            at: 0.0,
            way: 1.0,
            map: play.map,
            rate: play.seconds.recip(),
            driven: true,
        }
    }

    fn set_from(at: f32, way: f32) -> Self {
        Self {
            at,
            way,
            map: 0,
            rate: INTENSITY_RATE_PER_SECOND,
            driven: true,
        }
    }
}
