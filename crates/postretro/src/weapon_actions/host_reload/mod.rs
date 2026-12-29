// The reload the host runs of a connected client's weapon, in its first-person view.
// See: context/lib/networking.md §Combat authority · context/lib/entity_model.md §7b

//! The view's track runs on this client's own ticks, which predict. The record of the
//! reload runs on the host's, along the clock the HUD's reload meter reads. So the clip
//! is moved with that clock every frame, and the clip, the dip and the meter end on one
//! frame, that on which the clock reaches the record's end.
//!
//! What this client predicts outranks the record ([`cuts`]). A record that is uncovered
//! while its reload runs shows from its current phase, and pays only what lies ahead.

use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::ActivationToken;
use postretro_net::wire::{WireWeaponAction, WireWeaponActionKind};

use super::archetype;
use super::local::LocalWeapon;
use super::peers::stood_still;
use super::track::{ActionFact, ActionTrack, Arrival, FittedAction, FittedBegin};
use crate::netcode::{PawnWeaponState, PresentedPawnWeapon};
use crate::sound_events::ReloadReading;
use crate::viewmodel::motion::FrameClock;
use crate::viewmodel::motion::signals::{ReloadCycle, WeaponInHand};

mod cuts;

pub(crate) use cuts::HostAnswers;
use cuts::{CutBy, ReloadCuts};

/// What a connected client's frame gives its view beside its own prediction.
#[derive(Clone, Copy)]
pub(crate) struct HostView<'a> {
    /// The client's own pawn as the host records it, at the tick it is drawn at.
    pub(crate) own: Option<PresentedPawnWeapon<'a>>,
    /// Which weapon the host's own-weapon slots describe. The record names an archetype,
    /// of which the pawn may carry two.
    pub(crate) reading: ReloadReading,
    pub(crate) answers: HostAnswers<'a>,
}

/// When this client's own prediction last changed what its view plays, since the frame
/// before.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ViewChanges {
    first: Option<f64>,
    last: Option<f64>,
}

impl ViewChanges {
    pub(super) fn note(&mut self, at: f64) {
        self.first = self.first.or(Some(at));
        self.last = Some(at);
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct HostReload {
    pawn: Option<EntityId>,
    cuts: ReloadCuts,
    /// The weapon the host's slots last described.
    described: Option<EntityId>,
    /// The record pushed to the track and not ended since.
    playing: Option<WireWeaponAction>,
    /// The view's time and the record's, as the last frame had them.
    clocks: Option<(f64, f64)>,
    cycle: Option<ReloadCycle>,
}

impl HostReload {
    /// The reload as this frame shows it, for the motion that stands in for its clip.
    pub(super) fn cycle(&self) -> Option<ReloadCycle> {
        self.cycle
    }

    /// Watch `pawn`. Another than before starts afresh, as its track does.
    pub(super) fn watch(&mut self, pawn: Option<EntityId>) {
        if self.pawn != pawn {
            *self = Self {
                pawn,
                ..Self::default()
            };
        }
    }

    /// The press this tick took to put `weapon` away. `declaration` is what the host
    /// answers; a switch it was never told of cuts nothing.
    pub(super) fn cut_by_switch(&mut self, weapon: EntityId, declaration: Option<u32>, at: f64) {
        if let Some(id) = declaration {
            self.cuts.cut(weapon, CutBy::Switch(id), at);
        }
    }

    /// A start that ends the reload `weapon` may be running: a shot over a shell, or
    /// quick melee over either kind.
    pub(super) fn cut_by_shot(&mut self, weapon: EntityId, start: ActivationToken, at: f64) {
        self.cuts.cut(weapon, CutBy::Start(start), at);
    }

    /// Tell `track` what became of the host's reload up to this frame. `local` has
    /// already told it what this client predicts, `changes` being when.
    pub(super) fn follow(
        &mut self,
        track: &mut ActionTrack,
        local: &LocalWeapon,
        changes: ViewChanges,
        registry: &EntityRegistry,
        host: &HostView<'_>,
        clock: FrameClock,
    ) {
        self.cycle = None;
        self.watch(local.pawn());
        let now = local.presented(clock);
        let own = host.own.filter(|own| Some(own.pawn) == self.pawn);
        let Some(own) = own else {
            if self.playing.is_some() {
                track.push(now, ActionFact::End);
            }
            *self = Self {
                pawn: self.pawn,
                ..Self::default()
            };
            return;
        };
        self.cuts.resolve(now, host.answers, registry);
        if let ReloadReading::Sample(sample) = host.reading {
            self.described = Some(sample.weapon);
        }

        let timeline = own.timeline;
        let offset = now - timeline.tick();
        let last = self.clocks.replace((now, timeline.tick()));
        // Nothing is told of a time already drawn.
        let mut told = last.map_or(now, |(drawn, _)| drawn);
        if let Some((drawn, recorded)) = last.filter(|_| self.playing.is_some()) {
            let slip = offset - (drawn - recorded);
            if slip != 0.0 {
                track.push(drawn, ActionFact::Paused(slip));
            }
        }

        let hand = local.hand().filter(|hand| hand.equip.is_none());
        // One whose first news came along with the refusal is uncovered too.
        let uncovered = hand.is_some_and(|hand| self.cuts.gave_back(hand.weapon));
        // Until when the reload that was playing still did.
        let mut displaced = changes.first;
        let mut begins = false;
        for state in timeline.reached() {
            let at = f64::from(state.tick) + offset;
            let shown = self.shown(state, hand, registry);
            if let Some(was) = self.playing.filter(|was| state.action != Some(*was)) {
                let paused = shown
                    .filter(|_| displaced.is_none())
                    .and_then(|now| Some((now, stood_still(&was, &now, state, clock.tick_dt)?)));
                if let Some((action, ticks)) = paused {
                    told = told.max(at);
                    track.push(told, ActionFact::Paused(ticks));
                    self.playing = Some(action);
                    continue;
                }
                if displaced.is_none_or(|displaced| at < displaced) {
                    told = told.max(at);
                    track.push(told, ActionFact::EndedAt(at));
                }
                self.playing = None;
            }
            if let (None, Some(action)) = (self.playing, shown) {
                told = told.max(at).max(changes.last.unwrap_or(at));
                let arrival = if state.first_sight {
                    Arrival::SkipsThrough(now.max(f64::from(state.stamp) + offset))
                } else if state.begins_its_action() && !uncovered {
                    Arrival::PaysPassed
                } else {
                    Arrival::SkipsPassed
                };
                self.begin(track, told, action, offset, arrival);
                displaced = None;
                begins = true;
            }
        }
        if displaced.is_some() {
            self.playing = None;
        }

        told = told.max(now);
        let shown = timeline
            .in_hand()
            .and_then(|state| self.shown(state, hand, registry));
        match (shown, self.playing) {
            (Some(action), None) => {
                self.begin(track, told, action, offset, Arrival::SkipsPassed);
                begins = true;
            }
            (None, Some(_)) => {
                track.push(told, ActionFact::End);
                self.playing = None;
            }
            _ => {}
        }
        self.cycle = shown.and(timeline.reload()).map(|reload| ReloadCycle {
            progress: reload.progress,
            length_s: reload.duration_ms as f32 / 1000.0,
            begins,
        });
    }

    fn begin(
        &mut self,
        track: &mut ActionTrack,
        at: f64,
        action: WireWeaponAction,
        offset: f64,
        arrival: Arrival,
    ) {
        track.push(
            at,
            ActionFact::Begin(FittedBegin {
                action: FittedAction::Reload,
                start: f64::from(action.start_tick) + offset,
                total_ms: action.duration_ms,
                lead_ms: 0.0,
                arrival,
            }),
        );
        self.playing = Some(action);
    }

    /// The reload `state` records, if it is of the weapon in `hand` and nothing this
    /// client did has ended it.
    fn shown(
        &self,
        state: &PawnWeaponState,
        hand: Option<WeaponInHand>,
        registry: &EntityRegistry,
    ) -> Option<WireWeaponAction> {
        let action = state
            .action
            .filter(|action| action.kind == WireWeaponActionKind::Reload)?;
        let weapon = hand?.weapon;
        let name = archetype(registry, weapon)?;
        let of_its_twin = self.described.is_some_and(|described| {
            described != weapon && archetype(registry, described) == Some(name)
        });
        (state.weapon.as_deref() == Some(name)
            && !of_its_twin
            && !self.cuts.ended(weapon, action.start_tick))
        .then_some(action)
    }
}
