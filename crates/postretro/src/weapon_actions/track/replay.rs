// One playback of one action's clip, and the pass over a track's playbacks that
// moves them and fires their events.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_entities::components::mesh::ActionClip;
use postretro_model::{ClipEventCursor, ClipTime, elapsed_over_ticks_ms, ran_out};

use super::{ActionEntry, FiredEvent, Plays, WeaponKey};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Pace {
    Fitted { total_ms: u32, lead_ms: f64 },
    Once,
    Looped,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Playback {
    pub(super) id: u64,
    pub(super) weapon: WeaponKey,
    pub(super) action: Plays,
    pub(super) start: f64,
    pub(super) pace: Pace,
    /// Events up to here have fired or never will; `None` owes them from the clip's
    /// start. Kept as a time rather than a place in a clip, so it still holds when
    /// the clip is replaced.
    pub(super) paid_through: Option<f64>,
}

impl Playback {
    fn clip_time(&self, length: f32, at: f64, tick_dt: f32) -> Option<ClipTime> {
        let elapsed_ms = elapsed_over_ticks_ms(at - self.start, tick_dt);
        match self.pace {
            Pace::Fitted { total_ms, lead_ms } => {
                ClipTime::fitted(length, total_ms, elapsed_ms + lead_ms)
            }
            Pace::Once => Some(ClipTime::once(length, elapsed_ms)),
            Pace::Looped => Some(ClipTime::looped(length, elapsed_ms)),
        }
    }

    /// The clip's last frame, whatever time it is reached. `None` for a loop.
    fn clip_end(&self, length: f32) -> Option<ClipTime> {
        match self.pace {
            Pace::Fitted { total_ms, .. } => {
                ClipTime::fitted(length, total_ms, f64::from(total_ms))
            }
            // Past the end by more than the conversion can round away.
            Pace::Once => Some(ClipTime::once(length, f64::from(length) * 1000.0 + 1.0)),
            Pace::Looped => None,
        }
    }

    pub(super) fn is_swing(&self) -> bool {
        matches!(self.action, Plays::Strike(_))
    }

    /// The share of a fitted action's time gone by `at`, and that time in seconds.
    pub(super) fn span(&self, at: f64, tick_dt: f32) -> Option<(f32, f32)> {
        let Pace::Fitted { total_ms, lead_ms } = self.pace else {
            return None;
        };
        let elapsed_ms = elapsed_over_ticks_ms(at - self.start, tick_dt) + lead_ms;
        let progress = (elapsed_ms / f64::from(total_ms)).clamp(0.0, 1.0);
        Some((progress as f32, total_ms as f32 / 1000.0))
    }

    pub(super) fn ran_out_by(&self, at: f64, tick_dt: f32) -> bool {
        let Pace::Fitted { total_ms, .. } = self.pace else {
            return false;
        };
        let elapsed_ms = elapsed_over_ticks_ms(at - self.start, tick_dt);
        ran_out(total_ms, elapsed_ms, tick_dt)
    }
}

/// One evaluation's view of the weapon's entries, and where its events go.
pub(super) struct Replay<'r, 'a> {
    pub(super) tick_dt: f32,
    pub(super) entry: &'r dyn Fn(WeaponKey, Plays) -> Option<ActionEntry<'a>>,
    pub(super) fired: &'r mut dyn FnMut(FiredEvent<'a>),
}

impl<'a> Replay<'_, 'a> {
    pub(super) fn entry(&self, playback: &Playback) -> Option<ActionEntry<'a>> {
        (self.entry)(playback.weapon, playback.action)
    }

    /// Move `playback` to `at`, firing what it passes, and return its pose there. An
    /// action with no clip only marks the time as passed.
    pub(super) fn advance(&mut self, playback: &mut Playback, at: f64) -> Option<ActionClip> {
        let entry = self.entry(playback);
        let time = entry.and_then(|entry| playback.clip_time(entry.length, at, self.tick_dt));
        self.pass(playback, entry.zip(time));
        playback.paid_through = Some(playback.paid_through.map_or(at, |paid| paid.max(at)));
        Some(pose(&entry?, time?))
    }

    /// [`advance`](Self::advance) to where `playback` is cut. One cut on the tick it
    /// began on never showed, so it fires nothing.
    pub(super) fn cut(&mut self, playback: &mut Playback, at: f64) -> Option<ActionClip> {
        if at > playback.start {
            return self.advance(playback, at);
        }
        let entry = self.entry(playback)?;
        let time = playback.clip_time(entry.length, at, self.tick_dt)?;
        Some(pose(&entry, time))
    }

    /// Run `playback` out, firing everything it still owes.
    pub(super) fn finish(&mut self, playback: &mut Playback) -> Option<ActionClip> {
        let entry = self.entry(playback)?;
        let time = playback.clip_end(entry.length)?;
        self.pass(playback, Some((entry, time)));
        Some(pose(&entry, time))
    }

    /// The tick `playback` is over on by itself. `None` for a loop.
    pub(super) fn end_of(&self, playback: &Playback) -> Option<f64> {
        let entry = self.entry(playback)?;
        let length_ms = match playback.pace {
            Pace::Fitted { total_ms, .. } => f64::from(total_ms),
            Pace::Once => f64::from(entry.length) * 1000.0,
            Pace::Looped => return None,
        };
        let tick_ms = elapsed_over_ticks_ms(1.0, self.tick_dt);
        (tick_ms > 0.0).then_some(playback.start + length_ms / tick_ms)
    }

    /// The fade `playback` brings, no longer than it runs itself.
    pub(super) fn fade_ms(&self, playback: &Playback) -> f32 {
        let Some(entry) = self.entry(playback) else {
            return 0.0;
        };
        match playback.pace {
            Pace::Fitted { total_ms, .. } => entry.crossfade_ms.min(total_ms as f32),
            Pace::Once => entry.crossfade_ms.min(entry.length * 1000.0),
            Pace::Looped => entry.crossfade_ms,
        }
    }

    fn pass(&mut self, playback: &Playback, to: Option<(ActionEntry<'a>, ClipTime)>) {
        let Some((entry, time)) = to else {
            return;
        };
        let paid = playback
            .paid_through
            .and_then(|paid| playback.clip_time(entry.length, paid, self.tick_dt));
        let mut cursor = paid.map_or_else(ClipEventCursor::from_start, ClipEventCursor::joined_at);
        cursor.advance(entry.events, time, |event| {
            (self.fired)(FiredEvent {
                weapon: playback.weapon,
                action: playback.action,
                event: &event.name,
            });
        });
    }
}

/// Clip times are already inside the clip, a loop's wrap taken, so none repeats.
fn pose(entry: &ActionEntry<'_>, time: ClipTime) -> ActionClip {
    ActionClip {
        clip_index: entry.clip_index,
        time: time.seconds(),
        looping: false,
    }
}
