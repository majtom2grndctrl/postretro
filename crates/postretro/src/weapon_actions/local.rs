// The local pawn's weapon as a track's facts, read off its own weapon machine once a
// tick.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{Emitter, EntityId, EntityRegistry, WeaponEmission};
use postretro_foundation::{ActivatedWeapon, ActivationToken, activation_ticks_ms};
use postretro_model::elapsed_over_ticks_ms;

use super::host_reload::ViewChanges;
use super::plays::{ChargeRef, StrikeRef};
use super::quick_view::{KnownWeapon, QuickView};
use super::track::{
    ActionFact, ActionTrack, Arrival, FittedAction, FittedBegin, HeldCharge, Swing, WeaponKey,
};
use crate::seam_carry::Heirs;
use crate::sim::{AcceptedSwitch, ReloadDelivery, ReloadOutcome, TickEvents};
use crate::viewmodel::motion::FrameClock;
use crate::viewmodel::motion::signals::{EquipPhase, StateTimer, WeaponInHand, weapon_in_hand};
use crate::weapon::held_charge::{pawn_drops_charge, running_charge};
use crate::weapon::quick_melee::quick_in_play;
use crate::weapon::shown_swing::quick_swing;

/// The latched time given to a reload step or a lower that began and ended inside
/// one tick. Its own is gone by then, and any this short counts as run out.
const INSIDE_ONE_TICK_MS: u32 = 1;

/// What the weapon machine did for one pawn this tick.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TickOutcome<'a> {
    /// Every pawn's, as the tick raised them.
    pub(crate) weapon_events: &'a [WeaponEmission],
    pub(crate) reloads: &'a [ReloadDelivery],
    /// The switch this pawn's press began or re-targeted.
    pub(crate) accepted_switch: Option<AcceptedSwitch>,
    /// The weapon this pawn's shots left, which on a tick that changes the one in hand
    /// may be either.
    pub(crate) shot_weapon: Option<EntityId>,
    /// Shots a connected client predicts, which raises none of `weapon_events`.
    pub(crate) predicted_shots: usize,
    /// Whether this client's press ends the reload the host may be running.
    pub(crate) ends_reload: bool,
}

impl<'a> TickOutcome<'a> {
    /// What the simulation raised on a tick it ran.
    pub(crate) fn of(tick: &'a TickEvents) -> Self {
        Self {
            weapon_events: &tick.weapon,
            reloads: &tick.reload_deliveries,
            accepted_switch: tick.accepted_switch,
            shot_weapon: tick.local_shot_weapon,
            ..Self::default()
        }
    }
}

/// Everything that shows the local pawn's weapons.
pub(super) struct LocalTracks<'a> {
    /// `None` on a connected client, whose body follows the host.
    pub(super) body: Option<&'a mut ActionTrack>,
    /// The weapon in hand, in its view.
    pub(super) view: &'a mut ActionTrack,
    pub(super) quick: &'a mut QuickView,
    pub(super) view_changes: &'a mut ViewChanges,
}

impl LocalTracks<'_> {
    /// Tell the body and the weapon in hand.
    fn push(&mut self, at: f64, fact: ActionFact) {
        if let Some(body) = &mut self.body {
            body.push(at, fact);
        }
        self.view.push(at, fact);
        // The rest leave a reload that the host runs as it is.
        if !matches!(
            fact,
            ActionFact::Shot | ActionFact::SwingEnd | ActionFact::ChargeEnd | ActionFact::Mode(_)
        ) {
            self.view_changes.note(at);
        }
    }

    /// Begin a swing or a charge. The view draws one of the quick-melee weapon on that
    /// weapon where it draws one of its own, and else on the one in hand.
    fn begin(&mut self, at: f64, Activation { begin, beside }: Activation) {
        let Some(weapon) = beside else {
            self.quick.end(at);
            self.push(at, ActionFact::Begin(begin));
            return;
        };
        if let Some(body) = &mut self.body {
            body.push(at, ActionFact::Begin(begin));
        }
        self.view.push(at, ActionFact::End);
        self.view_changes.note(at);
        self.quick.begin(at, weapon, begin);
    }

    fn reset(&mut self) {
        if let Some(body) = &mut self.body {
            body.reset();
        }
        self.view.reset();
        self.quick.reset();
        *self.view_changes = ViewChanges::default();
    }
}

/// Watches the weapon in one pawn's hand from tick to tick, and says what changed.
///
/// A state's timer is zeroed when it ends, and several reload steps can end in one
/// tick, so neither one reading nor a frame's worth of them would do.
#[derive(Clone, Debug, Default)]
pub(super) struct LocalWeapon {
    /// Ticks watched. No other clock counts every tick on every kind of peer.
    tick: u32,
    pawn: Option<EntityId>,
    hand: Option<WeaponInHand>,
    /// The archetype of the weapon in `hand`.
    key: Option<WeaponKey>,
    /// The swing pushed to the tracks and not ended since, and the charge.
    swing: Option<ActivationToken>,
    charge: Option<ActivationToken>,
    /// The quick-melee weapon, from its latest swing or charge on.
    quick: Option<EntityId>,
}

impl LocalWeapon {
    /// The latest tick watched, on the tracks' timeline.
    pub(super) fn latest_tick(&self) -> f64 {
        f64::from(self.tick)
    }

    /// The instant a frame at `clock` shows, on the tracks' timeline.
    pub(super) fn presented(&self, clock: FrameClock) -> f64 {
        self.latest_tick() + 1.0 - clock.behind_ticks()
    }

    pub(super) fn pawn(&self) -> Option<EntityId> {
        self.pawn
    }

    pub(super) fn hand(&self) -> Option<WeaponInHand> {
        self.hand
    }

    /// The weapon in hand, with the archetype its clips are found by.
    pub(super) fn held(&self) -> Option<(EntityId, WeaponKey)> {
        Some((self.hand?.weapon, self.key?))
    }

    /// The mode the weapon in hand applies.
    pub(super) fn mode(&self) -> Option<u8> {
        self.hand?.mode
    }

    /// The quick-melee weapon that swung or charged last.
    pub(super) fn quick(&self) -> Option<EntityId> {
        self.quick
    }

    /// Watch no pawn. The next one seen starts afresh.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Past a seam: whoever stands in for the pawn is watched on, and its weapons
    /// are the ones they stand in for. False, watching no pawn, where nobody does.
    pub(super) fn pass_to(&mut self, heirs: &Heirs) -> bool {
        let Some(pawn) = heirs.passed(self.pawn) else {
            self.reset();
            return false;
        };
        self.pawn = Some(pawn);
        self.quick = heirs.passed(self.quick);
        self.hand = self.hand.and_then(|hand| {
            Some(WeaponInHand {
                weapon: heirs.of(hand.weapon)?,
                switched_from: heirs.passed(hand.switched_from),
                ..hand
            })
        });
        true
    }

    /// Push what this tick did to `tracks`. `known` finds a weapon entity's
    /// archetype, and is asked once for each weapon taken in hand and each quick swing or
    /// charge.
    pub(super) fn observe_tick(
        &mut self,
        registry: &EntityRegistry,
        pawn: Option<EntityId>,
        tick_dt: f32,
        outcome: TickOutcome<'_>,
        known: impl FnMut(EntityId) -> Option<KnownWeapon>,
        mut tracks: LocalTracks<'_>,
    ) {
        if self.pawn != pawn {
            self.reset();
            tracks.reset();
            self.pawn = pawn;
        }
        let Some(pawn) = pawn else {
            return;
        };
        self.tick += 1;
        let at = self.latest_tick();
        self.read_hand(registry, pawn, at, tick_dt, outcome, known, tracks);
    }

    /// Push what changed outside any tick: a refusal gives the old weapon back on the
    /// frame it arrives, which may run none. `clock` is the frame's.
    pub(super) fn observe_between_ticks(
        &mut self,
        registry: &EntityRegistry,
        clock: FrameClock,
        known: impl FnMut(EntityId) -> Option<KnownWeapon>,
        tracks: LocalTracks<'_>,
    ) {
        if let Some(pawn) = self.pawn {
            let at = self.presented(clock);
            let nothing = TickOutcome::default();
            self.read_hand(registry, pawn, at, clock.tick_dt, nothing, known, tracks);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn read_hand(
        &mut self,
        registry: &EntityRegistry,
        pawn: EntityId,
        at: f64,
        tick_dt: f32,
        outcome: TickOutcome<'_>,
        mut known: impl FnMut(EntityId) -> Option<KnownWeapon>,
        tracks: LocalTracks<'_>,
    ) {
        let hand = weapon_in_hand(registry, pawn);
        let swing = self.read_swing(registry, pawn, hand, &mut known);
        let charge = self.read_charge(registry, pawn, hand, &mut known);
        let was = std::mem::replace(&mut self.hand, hand);
        let mut tick = TickFacts {
            at,
            tick_dt,
            pawn,
            outcome,
            tracks,
            begins: charge.begins.or(swing.begins),
        };
        if swing.ends {
            tick.push(ActionFact::SwingEnd);
        }
        if charge.ends {
            tick.push(ActionFact::ChargeEnd);
        }
        // Either of a swing and a charge that began as it followed through can outlast
        // the other.
        let swings =
            (self.swing).is_some_and(|swing| swing.lane.weapon() == ActivatedWeapon::Quick);
        if tick.begins.is_none() {
            if charge.ends && swings {
                tick.tracks.quick.end_charge(at);
            } else if charge.ends || (swing.ends && self.charge.is_none()) {
                tick.tracks.quick.end(at);
            }
        }
        let same_weapon = was.zip(hand).filter(|(was, now)| was.weapon == now.weapon);
        if let Some((was, now)) = same_weapon {
            tick.weapon_kept(&was, &now);
            return;
        }
        if let Some(was) = was {
            tick.weapon_left(&was, hand.as_ref());
        }
        if was.is_some() || hand.is_some() {
            self.key = hand.and_then(|hand| Some(known(hand.weapon)?.key));
            tick.push(ActionFact::Weapon(
                self.key,
                hand.and_then(|hand| hand.mode),
            ));
        }
        if let Some(now) = hand {
            // One that a drop puts in hand can fire on the tick it arrives. A shot of the
            // old one's would be cut on the tick it began.
            if outcome.shot_weapon == Some(now.weapon) {
                tick.shots();
            }
            tick.weapon_taken(&now);
        } else {
            tick.begin_activation();
        }
    }

    /// The swing that `pawn` shows, of whichever of its weapons, beside the one it last
    /// showed.
    fn read_swing(
        &mut self,
        registry: &EntityRegistry,
        pawn: EntityId,
        hand: Option<WeaponInHand>,
        known: &mut impl FnMut(EntityId) -> Option<KnownWeapon>,
    ) -> ActivationStep {
        let quick = quick_swing(registry, pawn);
        let swinging = quick.and_then(|(_, component)| component.swing_begun());
        let swinging = swinging.or_else(|| {
            let component = registry.get_component::<WeaponComponent>(hand?.weapon);
            component.ok()?.swing_begun()
        });
        let token = swinging.map(|(swing, _)| swing.token);
        let was = std::mem::replace(&mut self.swing, token);
        if was == token {
            return ActivationStep::default();
        }
        let begins = swinging.and_then(|(swing, age)| {
            let strike = StrikeRef {
                action: swing.token.lane.action(),
                mode: swing.mode,
                index: swing.index,
            };
            let action = |quick| FittedAction::Strike(Swing { strike, quick });
            let quick = quick.map(|(weapon, _)| weapon);
            self.activation(action, quick, hand, age, swing.length_ms, known)
        });
        ActivationStep {
            ends: was.is_some() && begins.is_none(),
            begins,
        }
    }

    /// The charge that `pawn` holds, of whichever of its weapons, beside the one it last
    /// held.
    fn read_charge(
        &mut self,
        registry: &EntityRegistry,
        pawn: EntityId,
        hand: Option<WeaponInHand>,
        known: &mut impl FnMut(EntityId) -> Option<KnownWeapon>,
    ) -> ActivationStep {
        let inventory = registry.get_component::<Inventory>(pawn).ok();
        let inventory = inventory.filter(|it| !pawn_drops_charge(registry, pawn, it));
        let held_by = |weapon: Option<EntityId>| {
            inventory?;
            running_charge(registry.get_component::<WeaponComponent>(weapon?).ok()?)
        };
        let quick = inventory.and_then(|inventory| quick_in_play(registry, inventory));
        let quick = quick.map(|quick| quick.weapon);
        let quick = held_by(quick).zip(quick);
        let held = (quick.map(|(held, _)| held)).or_else(|| held_by(hand.map(|hand| hand.weapon)));
        let token = held.map(|held| held.token);
        let was = std::mem::replace(&mut self.charge, token);
        if was == token {
            return ActivationStep::default();
        }
        let begins = held.and_then(|held| {
            let charge = ChargeRef {
                action: held.token.lane.action(),
                mode: held.mode,
            };
            let action = |quick| FittedAction::Charge(HeldCharge { charge, quick });
            let full_ms = activation_ticks_ms(held.full_ticks) as u32;
            let quick = quick.map(|(_, weapon)| weapon);
            self.activation(action, quick, hand, held.elapsed_ticks, full_ms, known)
        });
        ActivationStep {
            ends: was.is_some(),
            begins,
        }
    }

    /// What `action` begins on the tracks, `age` ticks ago. `quick` is the quick-melee
    /// weapon, where that does it. `None` where this machine's content lacks it, and
    /// nothing shows what it does.
    fn activation(
        &mut self,
        action: impl FnOnce(Option<WeaponKey>) -> FittedAction,
        quick: Option<EntityId>,
        hand: Option<WeaponInHand>,
        age: u32,
        total_ms: u32,
        known: &mut impl FnMut(EntityId) -> Option<KnownWeapon>,
    ) -> Option<Activation> {
        let quick = match quick {
            Some(weapon) => {
                self.quick = Some(weapon);
                Some(known(weapon)?)
            }
            None => None,
        };
        let action = action(quick.map(|quick| quick.key));
        let beside = quick.filter(|quick| {
            let hand = hand.and_then(|hand| known(hand.weapon));
            quick.is_beside(hand)
        });
        Some(Activation {
            begin: FittedBegin {
                action,
                start: self.latest_tick() - f64::from(age),
                total_ms,
                lead_ms: 0.0,
                // One further along began before this pawn was watched.
                arrival: match age {
                    0 => Arrival::PaysPassed,
                    _ => Arrival::SkipsPassed,
                },
            },
            beside: beside.map(|quick| quick.key),
        })
    }
}

/// A swing or a charge that begins.
#[derive(Debug, Clone, Copy)]
struct Activation {
    begin: FittedBegin,
    /// The quick-melee weapon, where the view draws that beside the one in hand.
    beside: Option<WeaponKey>,
}

/// What became of the pawn's swing, or of its charge, since it was last read.
#[derive(Debug, Clone, Copy, Default)]
struct ActivationStep {
    ends: bool,
    begins: Option<Activation>,
}

/// One tick's facts, in the order they take hold: what ended, then the shots, then
/// what began.
struct TickFacts<'a> {
    at: f64,
    tick_dt: f32,
    pawn: EntityId,
    outcome: TickOutcome<'a>,
    tracks: LocalTracks<'a>,
    /// The swing or charge that began this tick, not pushed yet.
    begins: Option<Activation>,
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
        self.tracks.push(self.at, fact);
    }

    /// Push an action that began this tick and ran out in it.
    fn ran_inside_the_tick(&mut self, action: FittedAction) {
        self.push(ActionFact::Begin(FittedBegin {
            action,
            start: self.at,
            total_ms: INSIDE_ONE_TICK_MS,
            lead_ms: 0.0,
            arrival: Arrival::PaysPassed,
        }));
        self.push(ActionFact::End);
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
        if was.mode != now.mode {
            self.push(ActionFact::Mode(now.mode));
        }
        self.shots();
        self.begin_activation();
        if let Some(timer) = now.reload.filter(|_| step != ReloadStep::Earlier) {
            self.begin(FittedAction::Reload, timer);
        }
        if !equip_goes_on {
            self.begin_equip(now);
        }
    }

    fn weapon_left(&mut self, was: &WeaponInHand, now: Option<&WeaponInHand>) {
        // The change of weapon ends whatever still runs.
        self.reload_steps(was);
        // A lower no longer than the tick it began on is over before it can be read.
        // A drop is no switch, whatever was pressed beside it.
        let was_lowering = (was.equip).is_some_and(|equip| equip.phase == EquipPhase::Lowering);
        let switched = now.is_some_and(|now| now.switched_from == Some(was.weapon));
        let lowered =
            (self.outcome.accepted_switch).is_some_and(|accepted| accepted.durations.lower_ms > 0);
        if lowered && switched && !was_lowering {
            self.ran_inside_the_tick(FittedAction::PutAway);
        }
    }

    fn weapon_taken(&mut self, now: &WeaponInHand) {
        self.begin_activation();
        if let Some(timer) = now.reload {
            self.begin(FittedAction::Reload, timer);
        }
        self.begin_equip(now);
    }

    fn begin_activation(&mut self) {
        if let Some(activation) = self.begins.take() {
            self.tracks.begin(self.at, activation);
        }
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
        let pawn = self.pawn;
        let reloads = self.outcome.reloads.iter();
        let ours =
            |reload: &&ReloadDelivery| reload.pawn() == pawn && reload.weapon() == was.weapon;
        for reload in reloads.filter(ours) {
            let ended = match reload.outcome {
                ReloadOutcome::Started => {
                    if step == ReloadStep::Earlier {
                        self.push(ActionFact::End);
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
            if step == ReloadStep::Earlier {
                self.push(ActionFact::End);
            } else {
                self.ran_inside_the_tick(FittedAction::Reload);
            }
            step = ReloadStep::None;
        }
        step
    }

    fn shots(&mut self) {
        for event in self.outcome.weapon_events {
            let ours = matches!(event.emitter, Emitter::Entity { id, .. } if id == self.pawn);
            if ours && event.is_shot_in_hand() {
                self.push(ActionFact::Shot);
            }
        }
        if self.outcome.ends_reload {
            self.push(ActionFact::End);
        }
        for _ in 0..self.outcome.predicted_shots {
            self.push(ActionFact::Shot);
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
