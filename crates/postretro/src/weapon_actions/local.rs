// The local pawn's weapon as a track's facts, read off its own weapon machine once a
// tick.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_entities::{Emitter, EntityId, EntityRegistry, WeaponEmission};
use postretro_model::elapsed_over_ticks_ms;

use super::track::{ActionFact, ActionTrack, Arrival, FittedAction, FittedBegin, WeaponKey};
use crate::sim::{ReloadDelivery, ReloadOutcome};
use crate::viewmodel::motion::signals::{EquipPhase, StateTimer, WeaponInHand, weapon_in_hand};

/// The latched time given to a reload step that began and ended inside one tick.
/// Its own is gone by then, and any this short counts as run out.
const INSIDE_ONE_TICK_MS: u32 = 1;

/// What the weapon machine did for one pawn this tick.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TickOutcome<'a> {
    /// Every pawn's, as the tick raised them.
    pub(crate) weapon_events: &'a [WeaponEmission],
    pub(crate) reloads: &'a [ReloadDelivery],
}

/// Watches the weapon in one pawn's hand from tick to tick, and says what changed.
///
/// A state's timer is zeroed when it ends, and several reload steps can end in one
/// tick, so neither one reading nor a frame's worth of them would do.
#[derive(Debug, Default)]
pub(super) struct LocalWeapon {
    /// Ticks watched. No other clock counts every tick on every kind of peer.
    tick: u32,
    pawn: Option<EntityId>,
    hand: Option<WeaponInHand>,
}

impl LocalWeapon {
    /// The latest tick watched, on the track's timeline.
    pub(super) fn latest_tick(&self) -> f64 {
        f64::from(self.tick)
    }

    /// Watch no pawn. The next one seen starts afresh.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Push what this tick did to `track`. `key_of` names a weapon entity's
    /// archetype, and is asked once for each weapon taken in hand.
    pub(super) fn observe_tick(
        &mut self,
        registry: &EntityRegistry,
        pawn: Option<EntityId>,
        tick_dt: f32,
        outcome: TickOutcome<'_>,
        key_of: impl FnOnce(EntityId) -> Option<WeaponKey>,
        track: &mut ActionTrack,
    ) {
        if self.pawn != pawn {
            self.reset();
            track.reset();
            self.pawn = pawn;
        }
        let Some(pawn) = pawn else {
            return;
        };
        self.tick += 1;
        let hand = weapon_in_hand(registry, pawn);
        let was = std::mem::replace(&mut self.hand, hand);
        let mut tick = TickFacts {
            at: self.latest_tick(),
            tick_dt,
            pawn,
            outcome,
            track,
        };
        let same_weapon = was.zip(hand).filter(|(was, now)| was.weapon == now.weapon);
        if let Some((was, now)) = same_weapon {
            tick.weapon_kept(&was, &now);
            return;
        }
        if let Some(was) = was {
            tick.weapon_left(&was);
        }
        if was.is_some() || hand.is_some() {
            let key = hand.and_then(|hand| key_of(hand.weapon));
            tick.push(ActionFact::Weapon(key));
        }
        if was.is_none() {
            // A weapon switched to fires on no tick it arrives, but one the pawn
            // starts out with may.
            tick.shots();
        }
        if let Some(now) = hand {
            tick.weapon_taken(&now);
        }
    }
}

/// One tick's facts, in the order they take hold: what ended, then the shots, then
/// what began.
struct TickFacts<'a> {
    at: f64,
    tick_dt: f32,
    pawn: EntityId,
    outcome: TickOutcome<'a>,
    track: &'a mut ActionTrack,
}

/// What the reload steps of a tick left running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReloadStep {
    None,
    /// The one that ran before the tick.
    Earlier,
    /// One begun this tick, not pushed yet.
    Fresh,
}

impl TickFacts<'_> {
    fn push(&mut self, fact: ActionFact) {
        self.track.push(self.at, fact);
    }

    fn weapon_kept(&mut self, was: &WeaponInHand, now: &WeaponInHand) {
        let equip_goes_on = was.equip.zip(now.equip).is_some_and(|(was, now)| {
            was.phase == now.phase && now.timer.elapsed_ms() >= was.timer.elapsed_ms()
        });
        if was.equip.is_some() && !equip_goes_on {
            self.push(ActionFact::End);
        }
        let step = self.reload_steps(was);
        if step == ReloadStep::Earlier && now.reload.is_none() {
            self.push(ActionFact::End);
        }
        self.shots();
        if let Some(timer) = now.reload.filter(|_| step != ReloadStep::Earlier) {
            self.begin(FittedAction::Reload, timer);
        }
        if !equip_goes_on {
            self.begin_equip(now);
        }
    }

    fn weapon_left(&mut self, was: &WeaponInHand) {
        // The change of weapon ends whatever still runs.
        self.reload_steps(was);
        self.shots();
    }

    fn weapon_taken(&mut self, now: &WeaponInHand) {
        if let Some(timer) = now.reload {
            self.begin(FittedAction::Reload, timer);
        }
        self.begin_equip(now);
    }

    fn begin_equip(&mut self, now: &WeaponInHand) {
        if let Some(equip) = now.equip {
            let action = match equip.phase {
                EquipPhase::Lowering => FittedAction::PutAway,
                EquipPhase::Raising => FittedAction::Draw,
            };
            self.begin(action, equip.timer);
        }
    }

    /// Push each reload step of `was`'s weapon that ended this tick, and say what is
    /// left. Each shell is a step of its own.
    fn reload_steps(&mut self, was: &WeaponInHand) -> ReloadStep {
        let mut step = match was.reload {
            Some(_) => ReloadStep::Earlier,
            None => ReloadStep::None,
        };
        let reloads = self.outcome.reloads.iter();
        let ours =
            |reload: &&ReloadDelivery| reload.pawn() == self.pawn && reload.weapon() == was.weapon;
        for reload in reloads.filter(ours) {
            let ended = match reload.outcome {
                ReloadOutcome::Started => {
                    if step == ReloadStep::Earlier {
                        self.track.push(self.at, ActionFact::End);
                    }
                    step = ReloadStep::Fresh;
                    continue;
                }
                // The next shell begins where this one ends.
                ReloadOutcome::ShellLoaded => true,
                // The last shell has said so already.
                ReloadOutcome::Completed { .. } => step != ReloadStep::None,
                ReloadOutcome::Cancelled { .. } => step == ReloadStep::Earlier,
                ReloadOutcome::BlockedFull | ReloadOutcome::BlockedEmpty => false,
            };
            if !ended {
                continue;
            }
            if step != ReloadStep::Earlier {
                let begin = FittedBegin {
                    action: FittedAction::Reload,
                    start: self.at,
                    total_ms: INSIDE_ONE_TICK_MS,
                    lead_ms: 0.0,
                    arrival: Arrival::PaysPassed,
                };
                self.track.push(self.at, ActionFact::Begin(begin));
            }
            self.track.push(self.at, ActionFact::End);
            step = ReloadStep::None;
        }
        step
    }

    fn shots(&mut self) {
        for event in self.outcome.weapon_events {
            let ours = matches!(event.emitter, Emitter::Entity { id, .. } if id == self.pawn);
            if ours && event.is_shot() {
                self.push(ActionFact::Shot);
            }
        }
    }

    /// Begin `action`, `timer` being what its first tick left. A timer further along
    /// than that was running before this pawn was watched.
    fn begin(&mut self, action: FittedAction, timer: StateTimer) {
        let tick_ms = elapsed_over_ticks_ms(1.0, self.tick_dt);
        // Zero for a state that counts the tick it begins on, a tick short for one
        // that does not, and up to a tick over for a shell carried into.
        let into_ms = timer.elapsed_ms() - tick_ms;
        let earlier_ticks = if tick_ms > 0.0 {
            (into_ms / tick_ms).floor().max(0.0)
        } else {
            0.0
        };
        let begin = FittedBegin {
            action,
            start: self.at - earlier_ticks,
            total_ms: timer.total_ms,
            lead_ms: into_ms - earlier_ticks * tick_ms,
            arrival: if earlier_ticks > 0.0 {
                Arrival::SkipsPassed
            } else {
                Arrival::PaysPassed
            },
        };
        self.push(ActionFact::Begin(begin));
    }
}
