// The local pawn's weapon as a track's facts, read off its own weapon machine once a
// tick.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_entities::components::weapon::{ShownSwing, WeaponComponent};
use postretro_entities::{Emitter, EntityId, EntityRegistry, WeaponEmission};
use postretro_foundation::ActivationToken;
use postretro_model::elapsed_over_ticks_ms;

use super::host_reload::ViewChanges;
use super::plays::StrikeRef;
use super::track::{
    ActionFact, ActionTrack, Arrival, FittedAction, FittedBegin, KnownWeapon, Swing, WeaponKey,
};
use crate::sim::{AcceptedSwitch, ReloadDelivery, ReloadOutcome, TickEvents};
use crate::viewmodel::motion::FrameClock;
use crate::viewmodel::motion::signals::{EquipPhase, StateTimer, WeaponInHand, weapon_in_hand};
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

/// Everything that shows the local pawn's weapon. Each hears every fact.
pub(super) struct LocalTracks<'a> {
    /// `None` on a connected client, whose body follows the host.
    pub(super) body: Option<&'a mut ActionTrack>,
    pub(super) view: &'a mut ActionTrack,
    pub(super) view_changes: &'a mut ViewChanges,
}

impl LocalTracks<'_> {
    fn push(&mut self, at: f64, fact: ActionFact) {
        if let Some(body) = &mut self.body {
            body.push(at, fact);
        }
        self.view.push(at, fact);
        // The rest leave a reload that the host runs as it is.
        if !matches!(
            fact,
            ActionFact::Shot | ActionFact::SwingEnd | ActionFact::Mode(_)
        ) {
            self.view_changes.note(at);
        }
    }

    fn reset(&mut self) {
        if let Some(body) = &mut self.body {
            body.reset();
        }
        self.view.reset();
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
    /// The swing pushed to the tracks and not ended since.
    swing: Option<ActivationToken>,
    /// The quick-melee weapon, from its latest swing on.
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

    /// The quick-melee weapon that swung last.
    pub(super) fn quick(&self) -> Option<EntityId> {
        self.quick
    }

    /// Watch no pawn. The next one seen starts afresh.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Push what this tick did to `tracks`. `known` finds a weapon entity's
    /// archetype, and is asked once for each weapon taken in hand and each quick swing.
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
        let swing = self.read_swing(registry, pawn, &mut known);
        let hand = weapon_in_hand(registry, pawn);
        let was = std::mem::replace(&mut self.hand, hand);
        let mut tick = TickFacts {
            at,
            tick_dt,
            pawn,
            outcome,
            tracks,
            swing: swing.begins,
        };
        if swing.ends {
            tick.push(ActionFact::SwingEnd);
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
            tick.begin_swing();
        }
    }

    /// The swing that `pawn` shows, of whichever of its weapons, beside the one it last
    /// showed.
    fn read_swing(
        &mut self,
        registry: &EntityRegistry,
        pawn: EntityId,
        known: &mut impl FnMut(EntityId) -> Option<KnownWeapon>,
    ) -> SwingStep {
        let quick = quick_swing(registry, pawn);
        let swinging = quick.and_then(|(_, component)| component.swing_begun());
        let swinging = swinging.or_else(|| {
            let hand = weapon_in_hand(registry, pawn)?.weapon;
            let component = registry.get_component::<WeaponComponent>(hand).ok()?;
            component.swing_begun()
        });
        let token = swinging.map(|(swing, _)| swing.token);
        let was = std::mem::replace(&mut self.swing, token);
        if was == token {
            return SwingStep::default();
        }
        // Where this machine's content lacks the weapon, nothing shows its swing.
        let quick = match quick {
            Some((weapon, _)) => {
                self.quick = Some(weapon);
                known(weapon).map(Some)
            }
            None => Some(None),
        };
        let begins = swinging.zip(quick);
        SwingStep {
            ends: was.is_some() && begins.is_none(),
            begins: begins.map(|((swing, age), quick)| self.swing_begin(&swing, age, quick)),
        }
    }

    fn swing_begin(&self, swing: &ShownSwing, age: u32, quick: Option<KnownWeapon>) -> FittedBegin {
        let strike = StrikeRef {
            action: swing.token.lane.action(),
            mode: swing.mode,
            index: swing.index,
        };
        FittedBegin {
            action: FittedAction::Strike(Swing { strike, quick }),
            start: self.latest_tick() - f64::from(age),
            total_ms: swing.length_ms,
            lead_ms: 0.0,
            // One further along swung before this pawn was watched.
            arrival: match age {
                0 => Arrival::PaysPassed,
                _ => Arrival::SkipsPassed,
            },
        }
    }
}

/// What became of the pawn's swing since it was last read.
#[derive(Debug, Clone, Copy, Default)]
struct SwingStep {
    ends: bool,
    begins: Option<FittedBegin>,
}

/// One tick's facts, in the order they take hold: what ended, then the shots, then
/// what began.
struct TickFacts<'a> {
    at: f64,
    tick_dt: f32,
    pawn: EntityId,
    outcome: TickOutcome<'a>,
    tracks: LocalTracks<'a>,
    /// The swing that began this tick, not pushed yet.
    swing: Option<FittedBegin>,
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
        self.begin_swing();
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
        self.begin_swing();
        if let Some(timer) = now.reload {
            self.begin(FittedAction::Reload, timer);
        }
        self.begin_equip(now);
    }

    fn begin_swing(&mut self) {
        if let Some(swing) = self.swing.take() {
            self.push(ActionFact::Begin(swing));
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
