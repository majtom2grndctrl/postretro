// The streak a limited sky control draws: at most three start in a second, fewer beside its other work.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::sky_control_clamp::{SkyControlInput, SkyPlay};
use super::sky_control_load::{LIT_STREAK_SWITCHES, Load};
use super::sky_control_travel::{Passes, moved};
use super::sky_layer_limits::STREAK_SWITCHES;
use super::value::INTENSITY_RATE_PER_SECOND;
use crate::flash_limiter::LimiterFrameUniform;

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
    /// It lights the cloud round it.
    pub(super) lit: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Streaks {
    pub(super) run: Option<Run>,
    /// The end the control last rested at: where a `set` lights a streak from.
    rest: f32,
    /// The `set` under way was refused, and lights nothing until it lands.
    refused: bool,
    pub(super) passes: Passes,
}

/// What a streak has to fit in: its control's budgets, and what the value has
/// spent of them.
#[derive(Clone, Copy)]
pub(super) struct Room<'a> {
    pub(super) load: &'a Load,
    pub(super) passes: &'a Passes,
}

fn is_between(value: f32) -> bool {
    value > 0.0 && value < 1.0
}

impl Streaks {
    /// Drawn as asked, with nothing before it to count.
    pub(super) fn opening(input: &SkyControlInput, load: &Load) -> Self {
        let mut opening = Self::default();
        let playing = input.play.filter(|play| play.running);
        if playing.is_some() || is_between(input.value) {
            let passes = &Passes::default();
            let Some(lit) = opening.starts(Room { load, passes }) else {
                return opening;
            };
            opening.run = Some(match playing {
                Some(play) => Run {
                    at: input.value,
                    ..Run::of(play, lit)
                },
                None => Run::set_from(input.value, 0.0, lit),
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
        room: Room<'_>,
        frame: &LimiterFrameUniform,
    ) {
        if new_call {
            self.refused = false;
            self.take_call(input.play, room);
        }
        match input.play {
            Some(play) => self.follow_play(input.value, play, room, frame),
            None => self.follow_set(input.value, room, frame),
        }
        if self.run.is_none() && !is_between(input.value) {
            self.rest = input.value;
            self.refused = false;
        }
    }

    fn take_call(&mut self, play: Option<SkyPlay>, room: Room<'_>) {
        let Some(play) = play else {
            return;
        };
        if !play.running {
            return self.goes_dark(room);
        }
        let lit = if self.may_move(room) {
            self.starts(room)
        } else {
            None
        };
        if let Some(lit) = lit {
            self.run = Some(Run::of(play, lit));
        } else if let Some(run) = &mut self.run {
            run.driven = false;
        }
    }

    /// The same streak over another level's texels, dark where that level
    /// never draws it.
    pub(super) fn carried(mut self, new: &Load) -> Self {
        self.run = self.run.filter(|_| new.draws_streaks);
        if let Some(run) = &mut self.run {
            run.lit &= new.lights;
        }
        self
    }

    /// Starts one more where the second has room for it, and says whether it
    /// lights its cloud. One does where none has shown for a second.
    fn starts(&mut self, room: Room<'_>) -> Option<bool> {
        let may_light = room.load.lights && self.passes.is_empty();
        let lit = may_light && self.pays(LIT_STREAK_SWITCHES, room);
        (lit || self.pays(STREAK_SWITCHES, room)).then_some(lit)
    }

    fn pays(&mut self, switches: u32, room: Room<'_>) -> bool {
        let streaks = self.passes.spent() + switches;
        let has_room = room.load.takes_streaks(room.passes, streaks);
        if has_room {
            self.passes.push(switches);
        }
        has_room
    }

    /// Or holds, where even that would flash some texel a fourth time.
    fn goes_dark(&mut self, room: Room<'_>) {
        if self.may_move(room) {
            self.run = None;
        }
    }

    /// Counts what the streak under way, if any, switches this frame. One that
    /// has stood for a second pays again, and holds while it cannot.
    fn may_move(&mut self, room: Room<'_>) -> bool {
        let Some(run) = self.run else {
            return true;
        };
        let again = if run.lit {
            LIT_STREAK_SWITCHES
        } else {
            STREAK_SWITCHES
        };
        if self.passes.is_empty() && !self.pays(again, room) {
            return false;
        }
        self.passes.touch();
        true
    }

    /// Forward only: a play the script has ended, or one that fell behind it,
    /// goes on to its end and then dark.
    fn follow_play(
        &mut self,
        value: f32,
        play: SkyPlay,
        room: Room<'_>,
        frame: &LimiterFrameUniform,
    ) {
        let Some(run) = self.run else {
            return;
        };
        if !run.driven {
            return self.ends(run, run.rate, room, frame);
        }
        if play.running {
            let goal = value.max(run.at);
            return self.moves(run, goal, INTENSITY_RATE_PER_SECOND, room, frame);
        }
        self.ends(run, INTENSITY_RATE_PER_SECOND, room, frame);
    }

    fn follow_set(&mut self, value: f32, room: Room<'_>, frame: &LimiterFrameUniform) {
        let run = match self.run {
            Some(run) => run,
            None if self.refused || !is_between(value) => return,
            None => {
                let Some(lit) = self.starts(room) else {
                    self.refused = true;
                    return;
                };
                Run::set_from(self.rest, (value - self.rest).signum(), lit)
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
                return self.moves(run, value, INTENSITY_RATE_PER_SECOND, room, frame);
            }
            return self.goes_dark(room);
        }
        let mut lit = run.lit;
        let turned = way * run.way < 0.0;
        if turned || run.map != 0 {
            if !self.may_move(room) {
                return;
            }
            let Some(starts_lit) = self.starts(room) else {
                self.refused = true;
                self.run = None;
                return;
            };
            lit = starts_lit;
        }
        let run = Run::set_from(run.at, way, lit);
        self.moves(run, value, INTENSITY_RATE_PER_SECOND, room, frame);
    }

    fn ends(&mut self, run: Run, rate: f32, room: Room<'_>, frame: &LimiterFrameUniform) {
        let end = if run.way < 0.0 { 0.0 } else { 1.0 };
        self.moves(run, end, rate, room, frame);
    }

    fn moves(
        &mut self,
        mut run: Run,
        goal: f32,
        rate: f32,
        room: Room<'_>,
        frame: &LimiterFrameUniform,
    ) {
        let from = run.at;
        run.at = moved(from, goal, rate, frame);
        if run.at != from {
            if !self.may_move(room) {
                return;
            }
            // One that has only stood takes its way from here.
            run.way = (run.at - from).signum();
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
    fn of(play: SkyPlay, lit: bool) -> Self {
        Self {
            at: 0.0,
            way: 1.0,
            map: play.map,
            rate: play.seconds.recip(),
            driven: true,
            lit,
        }
    }

    fn set_from(at: f32, way: f32, lit: bool) -> Self {
        Self {
            at,
            way,
            map: 0,
            rate: INTENSITY_RATE_PER_SECOND,
            driven: true,
            lit,
        }
    }
}
