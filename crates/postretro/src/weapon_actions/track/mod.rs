// The action track: which of a weapon's clips one drawn thing shows, at what time,
// and which of their events have passed.
// See: context/lib/entity_model.md §Components (Weapon clips)

//! One track per drawn thing: a pawn's body, or the first-person weapon. Its owner
//! says what the weapon did and when ([`ActionTrack::push`]), and asks once a frame
//! what to show ([`ActionTrack::evaluate`]).
//!
//! **Time** is in game ticks, on the owner's own timeline. What a tick did takes
//! hold at that tick, and a frame after it shows `tick + alpha`. A fact stamped
//! later than the evaluated time waits for it.
//!
//! **What shows.** The running fitted action if the weapon has a clip for it, else
//! `fire` until its clip ends, else `idle`, else nothing. A fitted action a clock has
//! stepped back to before the start of does not show until its start comes round.
//!
//! **Events** depend on the facts and the evaluated times alone, never on how many
//! evaluations there were or on whether anything was drawn. An action pays what it
//! owes before the next one's first event.

use std::collections::VecDeque;

use postretro_entities::components::mesh::ActionLayer;
use postretro_foundation::WeaponClipAction;
use postretro_model::clip_events::ClipEvent;

use fade::{FadingLayer, Shown};
use replay::{Pace, Playback, Replay};

mod fade;
mod replay;
#[cfg(test)]
mod tests;

pub(crate) use fade::FadePolicy;

/// One weapon archetype, as the owner of the entries names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct WeaponKey(pub(in crate::weapon_actions) u32);

/// An action whose clip is stretched to the time the weapon latched for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FittedAction {
    PutAway,
    Draw,
    Reload,
}

impl From<FittedAction> for WeaponClipAction {
    fn from(action: FittedAction) -> Self {
        match action {
            FittedAction::PutAway => Self::PutAway,
            FittedAction::Draw => Self::Draw,
            FittedAction::Reload => Self::Reload,
        }
    }
}

/// Which events an action owes when it is already under way as its fact takes hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Arrival {
    /// All of them, those it has passed included: news that came late to someone
    /// already watching. An action that begins as it takes hold is this too.
    PaysPassed,
    /// Only those still ahead: a body first seen mid-action, or an action a refused
    /// cut uncovers.
    SkipsPassed,
    /// Only those after this time, which may be ahead of the evaluated one: a body
    /// first seen in news of a tick that is not drawn yet.
    SkipsThrough(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FittedBegin {
    pub(crate) action: FittedAction,
    /// The tick the action began on.
    pub(crate) start: f64,
    /// The time the weapon latched for it. 0 shows nothing.
    pub(crate) total_ms: u32,
    /// How far in the clip already is at `start`: the fraction a shell carries over
    /// from the last, or a negative wait. It moves the clip only. Whether the action
    /// ran out is counted from its ticks, as every peer can count it.
    pub(crate) lead_ms: f64,
    pub(crate) arrival: Arrival,
}

/// Something the weapon did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ActionFact {
    /// Another weapon is in hand, or none. Ends whatever was playing.
    Weapon(Option<WeaponKey>),
    /// A fitted action begins, in place of any that was running.
    Begin(FittedBegin),
    /// The running fitted action ended. The track tells one that ran out from one
    /// cut short.
    End,
    /// [`End`](Self::End) learned out of its time: the action really ended at this
    /// tick, before or after the one the fact takes hold on.
    EndedAt(f64),
    /// The running fitted action's timer stood still for this many ticks, so all of
    /// it comes that much later. Fewer than none where it ran ahead of the track.
    Paused(f64),
    /// A shot left the weapon. Shows nothing while a fitted action runs, so a shot
    /// that ends one is pushed after its [`End`](Self::End).
    Shot,
}

/// What one action plays, as the caller resolves it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ActionEntry<'a> {
    pub(crate) clip_index: usize,
    /// The clip's length, seconds.
    pub(crate) length: f32,
    pub(crate) crossfade_ms: f32,
    pub(crate) events: &'a [ClipEvent],
}

/// A clip event one evaluation passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FiredEvent<'a> {
    pub(crate) weapon: WeaponKey,
    pub(crate) action: WeaponClipAction,
    pub(crate) event: &'a str,
}

#[derive(Debug, Clone)]
pub(crate) struct ActionTrack {
    /// What has not taken hold yet, by time and then as pushed.
    facts: VecDeque<(f64, ActionFact)>,
    weapon: Option<WeaponKey>,
    /// Counts weapon changes, so two of one archetype are still two weapons.
    hand: u64,
    /// Runs whether or not the weapon has a clip for it. The other two exist only
    /// while they show.
    fitted: Option<Playback>,
    fire: Option<Playback>,
    idle: Option<Playback>,
    shown: Option<u64>,
    /// When `shown` became what it is.
    shown_since: f64,
    /// The latest time evaluated.
    evaluated: Option<f64>,
    /// The time being evaluated.
    now: f64,
    layer: FadingLayer,
    /// Names playbacks and interrupted fades. It survives a reset, so a pose
    /// captured before one never answers for a fade after it.
    last_id: u64,
}

impl ActionTrack {
    pub(crate) fn new(fades: FadePolicy) -> Self {
        Self {
            facts: VecDeque::new(),
            weapon: None,
            hand: 0,
            fitted: None,
            fire: None,
            idle: None,
            shown: None,
            shown_since: 0.0,
            evaluated: None,
            now: 0.0,
            layer: FadingLayer::new(fades),
            last_id: 0,
        }
    }

    /// Forget everything, firing nothing: another level, or another pawn. The next
    /// evaluation shows its pose with no fade. A weapon that is dropped is no
    /// reset but [`ActionFact::Weapon`], since the body it leaves goes on drawing.
    pub(crate) fn reset(&mut self) {
        let mut fresh = Self::new(self.layer.policy());
        fresh.facts = std::mem::take(&mut self.facts);
        fresh.facts.clear();
        fresh.last_id = self.last_id;
        *self = fresh;
    }

    /// Queue what the weapon did at tick `at`. Facts of one tick take hold in the
    /// order pushed.
    pub(crate) fn push(&mut self, at: f64, fact: ActionFact) {
        debug_assert!(at.is_finite());
        let later = self.facts.iter().rev().take_while(|(when, _)| *when > at);
        let index = self.facts.len() - later.count();
        self.facts.insert(index, (at, fact));
    }

    /// Move to `now` and return what to draw there, passing each event on the way to
    /// `fired` in order.
    ///
    /// `entry` is asked again on every evaluation, so a clip replaced under a
    /// running action goes on at the same progress, and one that is gone ends at
    /// once. `now` may step back: the clip follows it, and no event fires twice.
    pub(crate) fn evaluate<'a>(
        &mut self,
        now: f64,
        tick_dt: f32,
        entry: impl Fn(WeaponKey, WeaponClipAction) -> Option<ActionEntry<'a>>,
        mut fired: impl FnMut(FiredEvent<'a>),
    ) -> ActionLayer {
        let mut replay = Replay {
            tick_dt,
            entry: &entry,
            fired: &mut fired,
        };
        self.now = now;
        if let Some(evaluated) = self.evaluated {
            self.settle(evaluated.min(now), &mut replay);
        }
        while let Some(&(at, fact)) = self.facts.front().filter(|(at, _)| *at <= now) {
            self.facts.pop_front();
            self.let_fire_run_out(at, &mut replay);
            self.apply(at, fact, &mut replay);
        }
        self.let_fire_run_out(now, &mut replay);

        let mut shown = None;
        let fitted = self.fitted.as_mut().filter(|fitted| fitted.start <= now);
        let playing = [fitted, self.fire.as_mut(), self.idle.as_mut()];
        for playback in playing.into_iter().flatten() {
            let clip = replay.advance(playback, now);
            shown = shown.or(clip.map(|clip| Shown {
                id: playback.id,
                clip,
                fade_ms: replay.fade_ms(playback),
            }));
        }
        self.evaluated = Some(self.evaluated.map_or(now, |last| last.max(now)));
        self.layer
            .draw(shown, self.shown_since, self.hand, now, tick_dt, || {
                self.last_id += 1;
                self.last_id
            })
    }

    fn apply(&mut self, at: f64, fact: ActionFact, replay: &mut Replay<'_, '_>) {
        match fact {
            ActionFact::Weapon(weapon) => {
                self.end_fitted(at, at, replay);
                self.cut_fire(at, replay);
                self.cut_idle(at, replay);
                self.weapon = weapon;
                self.hand += 1;
            }
            ActionFact::Begin(begin) => {
                self.end_fitted(at, at, replay);
                self.cut_fire(at, replay);
                if begin.total_ms > 0 {
                    let pace = Pace::Fitted {
                        total_ms: begin.total_ms,
                        lead_ms: begin.lead_ms,
                    };
                    self.fitted = self.start(begin.action.into(), begin.start, pace);
                    if let Some(fitted) = &mut self.fitted {
                        fitted.paid_through = match begin.arrival {
                            Arrival::PaysPassed => None,
                            Arrival::SkipsPassed => Some(at),
                            Arrival::SkipsThrough(through) => Some(through),
                        };
                    }
                }
            }
            ActionFact::End => self.end_fitted(at, at, replay),
            ActionFact::EndedAt(ended) => self.end_fitted(at, ended, replay),
            ActionFact::Paused(ticks) => {
                if let Some(fitted) = &mut self.fitted {
                    let ran_to = at - ticks;
                    if ran_to > fitted.start {
                        replay.advance(fitted, ran_to);
                    }
                    fitted.start += ticks;
                    fitted.paid_through = fitted.paid_through.map(|paid| paid + ticks);
                }
            }
            ActionFact::Shot if self.started_fitted().is_some() => {}
            ActionFact::Shot => {
                self.cut_fire(at, replay);
                self.fire = self.start(WeaponClipAction::Fire, at, Pace::Once);
            }
        }
        self.settle(at, replay);
    }

    fn start(&mut self, action: WeaponClipAction, start: f64, pace: Pace) -> Option<Playback> {
        let weapon = self.weapon?;
        self.last_id += 1;
        Some(Playback {
            id: self.last_id,
            weapon,
            action,
            start,
            pace,
            paid_through: None,
        })
    }

    /// The running fitted action, unless the clock is back before its start.
    fn started_fitted(&self) -> Option<&Playback> {
        self.fitted
            .as_ref()
            .filter(|fitted| fitted.start <= self.now)
    }

    /// Match what shows to what runs, as of `at`.
    fn settle(&mut self, at: f64, replay: &mut Replay<'_, '_>) {
        self.fire.take_if(|fire| replay.entry(fire).is_none());
        self.idle.take_if(|idle| replay.entry(idle).is_none());
        if self.started_fitted().is_some() {
            // Only a shot from before a start the clock stepped back over is left.
            self.cut_fire(at, replay);
        }
        let acting = self
            .started_fitted()
            .filter(|fitted| replay.entry(fitted).is_some())
            .or(self.fire.as_ref())
            .map(|playback| playback.id);
        if acting.is_some() {
            self.cut_idle(at, replay);
        } else if self.idle.is_none() {
            let idle = self.start(WeaponClipAction::Idle, at, Pace::Looped);
            self.idle = idle.filter(|idle| replay.entry(idle).is_some());
        }
        let shown = acting.or(self.idle.as_ref().map(|idle| idle.id));
        if shown != self.shown {
            self.shown = shown;
            self.shown_since = at;
        }
    }

    /// End a `fire` whose clip is over by `to`, on the instant it was.
    fn let_fire_run_out(&mut self, to: f64, replay: &mut Replay<'_, '_>) {
        let over = |fire: &mut Playback| {
            let ended = replay.end_of(fire);
            to > fire.start && ended.is_some_and(|ended| ended <= to)
        };
        if let Some(mut fire) = self.fire.take_if(over) {
            // A shorter clip that a reload brought may be over before now, but it was
            // still playing at the last frame.
            let drawn_to = fire.paid_through.unwrap_or(f64::NEG_INFINITY);
            let ended = replay.end_of(&fire).unwrap_or(to).max(drawn_to).min(to);
            let left_at = replay.finish(&mut fire);
            self.layer.left_at(fire.id, left_at);
            self.settle(ended, replay);
        }
    }

    /// End the running fitted action, which `ended` on that tick and is told of at
    /// `at`, paying to its clip's end if it ran out.
    fn end_fitted(&mut self, at: f64, ended: f64, replay: &mut Replay<'_, '_>) {
        let Some(mut fitted) = self.fitted.take() else {
            return;
        };
        let left_at = if fitted.ran_out_by(ended, replay.tick_dt) {
            replay.finish(&mut fitted)
        } else {
            // Told late, it leaves from the pose it was last drawn in.
            let drawn_to = self.evaluated.map_or(ended, |drawn| drawn.max(ended));
            replay.cut(&mut fitted, drawn_to.min(at))
        };
        self.layer.left_at(fitted.id, left_at);
    }

    fn cut_fire(&mut self, at: f64, replay: &mut Replay<'_, '_>) {
        if let Some(mut fire) = self.fire.take() {
            self.layer.left_at(fire.id, replay.cut(&mut fire, at));
        }
    }

    fn cut_idle(&mut self, at: f64, replay: &mut Replay<'_, '_>) {
        if let Some(mut idle) = self.idle.take() {
            self.layer.left_at(idle.id, replay.cut(&mut idle, at));
        }
    }
}
