// The bodies of the pawns whose weapon another machine runs: each one's weapon clips,
// drawn at the tick this machine presents them at, and what their events sound.
// See: context/lib/entity_model.md §7b · context/lib/networking.md §Presentation
// events vs. replicated state

//! A pawn's [`PawnWeaponTimeline`] says which weapon it holds and what fitted action
//! runs. Its shots come apart from that: on a client as cues, whose clip starts with
//! the sound, and on the host seat from the tick that fired them, held here until
//! that tick is drawn. Both are told in host ticks, in the snapshot stamp's unit.
//!
//! A connected client's own body is one of them. Only its shots are its own
//! prediction, shown at once.

use std::collections::HashMap;
use std::sync::Arc;

use postretro_entities::components::mesh::ActionLayer;
use postretro_entities::{ComponentKind, ComponentValue, DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{ActivatedWeapon, ActivationLane};
use postretro_model::{elapsed_over_ticks_ms, ran_out};
use postretro_net::wire::{
    WireCharge, WireStrike, WireWeaponAction, WireWeaponActionKind, weapon_mode_at,
};

use super::clip_links::{ClipLinks, WielderKey};
use super::plays::{ChargeRef, StrikeRef};
use super::track::{
    ActionFact, ActionTrack, Arrival, FadePolicy, FittedAction, FittedBegin, HeldCharge, Swing,
    WeaponKey,
};
use super::{WeaponActions, archetype};
use crate::netcode::{
    DEFAULT_WIELDER_CLASS, PawnWeaponState, PawnWeaponTimeline, PresentedPawnWeapon,
};
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting_systems::hit_zones::HitZoneStore;

/// A sound one of a pawn's body events plays, at the pawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BodySound {
    pub(crate) pawn: EntityId,
    pub(crate) sound: String,
}

/// A shot that left a pawn's weapon on a host tick.
#[derive(Debug, Clone, Copy)]
struct Shot {
    pawn: EntityId,
    tick: u32,
    /// Shows once that tick is drawn, not on the next frame whatever it draws.
    waits: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PeerBodies {
    bodies: HashMap<EntityId, PeerBody>,
    /// Shots no frame has shown yet.
    shots: Vec<Shot>,
    /// Shots this client's own pawn predicted since the last frame, by their weapon.
    pub(super) own_shots: Vec<WeaponKey>,
    /// What this frame's events sound, until the audio step takes it.
    sounds: Vec<BodySound>,
}

#[derive(Clone, Debug)]
struct PeerBody {
    track: ActionTrack,
    /// The class the body's clips resolve for.
    wielder: Option<WielderKey>,
    weapon: Option<Arc<str>>,
    /// The mode it applies, by its position in the records.
    mode: u8,
    in_hand: Option<BodyWeapon>,
    /// The fitted action pushed to the track and not ended since.
    running: Option<WireWeaponAction>,
    /// The latest shot of the weapon in hand. An action begun before it is over,
    /// whatever news of it still comes.
    last_shot: Option<u32>,
    /// The tick last drawn.
    now: Option<f64>,
    layer: ActionLayer,
    /// Whether this frame presented the pawn. One it did not is dropped once its layer
    /// is off the body.
    present: bool,
}

/// A weapon as one class's body plays it.
#[derive(Debug, Clone, Copy)]
struct BodyWeapon {
    wielder: WielderKey,
    key: WeaponKey,
    /// Whether what leaves it is strikes. Those show by the records, not by shots.
    strikes: bool,
}

/// Which of a pawn's weapons a record means.
#[derive(Debug, Clone, Copy)]
enum Wielded<'a> {
    InHand(&'a str),
    /// The one that is quick melee with this one in hand. The records never name it.
    Quick(Option<&'a str>),
}

impl WeaponActions {
    /// A shot of `pawn`'s sounds this frame. Its clip starts now too, early or late
    /// as the sound is. `tick` is the host tick it was fired on.
    pub(crate) fn hear_shot(&mut self, pawn: EntityId, tick: u32) {
        self.peers.shots.push(Shot {
            pawn,
            tick,
            waits: false,
        });
    }

    /// `pawn` fired on host tick `tick`. Its clip waits until the pawn is drawn there.
    pub(crate) fn hold_shot(&mut self, pawn: EntityId, tick: u32) {
        self.peers.shots.push(Shot {
            pawn,
            tick,
            waits: true,
        });
    }

    /// Move every pawn whose weapon another machine runs to the tick it presents at
    /// this frame. Call once a frame, after its weapon timelines moved there and its
    /// cues were heard, and before the frame's sounds are gathered. Whether a body is
    /// drawn plays no part.
    pub(crate) fn advance_peers<'a>(
        &mut self,
        pawns: impl Iterator<Item = PresentedPawnWeapon<'a>>,
        content: &DataRegistry,
        models: &HitZoneStore,
        tick_dt: f32,
    ) {
        self.links.sync(content, models);
        self.peers
            .advance(pawns, &mut self.links, content, models, tick_dt);
    }

    /// The sounds the last [`advance_peers`](Self::advance_peers) passed, in order.
    pub(crate) fn drain_body_sounds(&mut self) -> impl Iterator<Item = BodySound> {
        self.peers.sounds.drain(..)
    }

    /// Whether `pawn`'s body sounds the reload of `weapon` itself, by an event its clip
    /// has and a key `is_loaded` knows, so the weapon's own reload sounds stay silent
    /// there.
    pub(crate) fn body_sounds_reload(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        models: &HitZoneStore,
        pawn: EntityId,
        weapon: &str,
        is_loaded: impl Fn(&str) -> bool,
    ) -> bool {
        let wielder = archetype(registry, pawn).unwrap_or(DEFAULT_WIELDER_CLASS);
        let (wielder, weapon) = self.links.body(content, models, wielder, weapon);
        self.links.reload_sounds_on_body(wielder, weapon, is_loaded)
    }
}

impl PeerBodies {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn advance<'a>(
        &mut self,
        pawns: impl Iterator<Item = PresentedPawnWeapon<'a>>,
        links: &mut ClipLinks,
        content: &DataRegistry,
        models: &HitZoneStore,
        tick_dt: f32,
    ) {
        self.sounds.clear();
        // Cues come in the order they arrived, which a lossy link can change.
        self.shots.sort_by_key(|shot| shot.tick);
        for body in self.bodies.values_mut() {
            body.present = false;
            body.layer = ActionLayer::default();
        }
        for presented in pawns {
            let pawn = presented.pawn;
            let body = self.bodies.entry(pawn).or_insert_with(PeerBody::new);
            let now = presented.timeline.tick();
            let shots = self
                .shots
                .iter()
                .filter(|shot| shot.pawn == pawn && !shot.waits_at(now))
                .map(|shot| shot.tick);
            body.follow(presented.timeline, shots, tick_dt, |weapon| {
                let class = presented.class;
                let weapon = match weapon {
                    Wielded::InHand(weapon) => weapon,
                    Wielded::Quick(in_hand) => quick_weapon(content, class, in_hand)?,
                };
                let (wielder, key) = links.body(content, models, class, weapon);
                Some(BodyWeapon {
                    wielder,
                    key,
                    strikes: links.strikes(wielder, key),
                })
            });
            if presented.own {
                for &weapon in &self.own_shots {
                    body.predict_shot(weapon, now);
                }
            }
            let wielder = body.wielder;
            let entries = &*links;
            let sounds = &mut self.sounds;
            body.layer = body.track.evaluate(
                now,
                tick_dt,
                |weapon, action| entries.body_entry(wielder?, weapon, action),
                |fired| {
                    // The player hears the view's events, never their own body's.
                    let heard = wielder.filter(|_| !presented.own);
                    let sound = heard.and_then(|wielder| {
                        entries.body_sound(wielder, fired.weapon, fired.action, fired.event)
                    });
                    sounds.extend(sound.map(|sound| BodySound {
                        pawn,
                        sound: sound.to_owned(),
                    }));
                },
            );
        }
        self.own_shots.clear();
        let bodies = &self.bodies;
        self.shots.retain(|shot| {
            let body = bodies.get(&shot.pawn).filter(|body| body.present);
            body.and_then(|body| body.now)
                .is_some_and(|now| shot.waits_at(now))
        });
    }

    /// Put every pawn's clips on its body, and take them off one no longer presented: a
    /// client's copy of it can stay in the level.
    pub(super) fn write_layers(&mut self, registry: &mut EntityRegistry) {
        for (&pawn, body) in &self.bodies {
            if let Ok(ComponentValue::Mesh(mesh)) =
                registry.get_component_value_mut(pawn, ComponentKind::Mesh)
                && let Some(animation) = &mut mesh.animation
            {
                animation.action = body.layer;
            }
        }
        self.bodies.retain(|_, body| body.present);
    }
}

/// The archetype `class` swings as quick melee with `in_hand` in its hand, as this
/// machine's content has it.
fn quick_weapon<'a>(
    content: &'a DataRegistry,
    class: &str,
    in_hand: Option<&str>,
) -> Option<&'a str> {
    let named = |name| find_descriptor(&content.entities, name);
    let own = || named(class)?.inventory.as_ref()?.quick_melee_weapon();
    match in_hand.and_then(named).and_then(|it| it.weapon.as_ref()) {
        Some(hand) => hand.quick_melee.over(own()),
        None => own(),
    }
}

impl Shot {
    fn waits_at(&self, now: f64) -> bool {
        self.waits && f64::from(self.tick) > now
    }
}

impl PeerBody {
    fn new() -> Self {
        Self {
            track: ActionTrack::new(FadePolicy::EveryChange),
            wielder: None,
            weapon: None,
            mode: 0,
            in_hand: None,
            running: None,
            last_shot: None,
            now: None,
            layer: ActionLayer::default(),
            present: true,
        }
    }

    /// Tell the track what the pawn did since the last frame, in the order of the
    /// host's ticks. `find` is asked once for each weapon taken in hand and each quick
    /// strike.
    fn follow(
        &mut self,
        timeline: &PawnWeaponTimeline,
        shots: impl Iterator<Item = u32>,
        tick_dt: f32,
        mut find: impl FnMut(Wielded<'_>) -> Option<BodyWeapon>,
    ) {
        let now = timeline.tick();
        let first_sight = timeline.reached().any(|state| state.first_sight);
        let mut frame = Frame {
            now,
            before: self.now.replace(now).filter(|_| !first_sight),
            told_through: f64::NEG_INFINITY,
            tick_dt,
        };
        self.present = true;
        let mut shots = shots.peekable();
        for state in timeline.reached() {
            // On one tick, what the weapon does shows over its shot.
            while let Some(shot) = shots.next_if(|&shot| shot < state.tick) {
                self.shoot(shot, timeline, &mut frame);
            }
            self.enter(state, &mut frame, &mut find);
        }
        for shot in shots {
            self.shoot(shot, timeline, &mut frame);
        }
    }

    fn enter(
        &mut self,
        state: &PawnWeaponState,
        frame: &mut Frame,
        find: &mut impl FnMut(Wielded<'_>) -> Option<BodyWeapon>,
    ) {
        let at = frame.tell_at(match frame.before {
            Some(_) => f64::from(state.tick),
            None => frame.now,
        });
        if state.first_sight {
            self.track.reset();
        }
        if state.first_sight || self.weapon != state.weapon {
            let weapon = state.weapon.as_deref();
            self.in_hand = weapon.and_then(|weapon| find(Wielded::InHand(weapon)));
            self.wielder = self.in_hand.map(|weapon| weapon.wielder).or(self.wielder);
            let key = self.in_hand.map(|weapon| weapon.key);
            self.track
                .push(at, ActionFact::Weapon(key, weapon_mode_at(state.mode)));
            self.weapon = state.weapon.clone();
            self.running =
                (self.running).filter(|running| !state.first_sight && running.kind.is_quick());
            self.last_shot = None;
        } else if self.mode != state.mode {
            self.track
                .push(at, ActionFact::Mode(weapon_mode_at(state.mode)));
        }
        self.mode = state.mode;
        // The shot that ended it can present ahead of news that it began.
        let action = state
            .action
            .filter(|action| self.last_shot.is_none_or(|shot| action.start_tick >= shot));
        if action == self.running {
            return;
        }
        let was = std::mem::replace(&mut self.running, action);
        let fitted =
            action.and_then(|action| Some((action, self.fitted(action.kind, state, find)?)));
        let Some((action, fitted)) = fitted else {
            self.track.push(at, ActionFact::End);
            return;
        };
        if let Some(ticks) = was.and_then(|was| stood_still(&was, &action, state, frame.tick_dt)) {
            self.track.push(at, ActionFact::Paused(ticks));
            return;
        }
        let arrival = if frame.before.is_none() {
            Arrival::SkipsThrough(frame.now.max(f64::from(state.stamp)))
        } else if state.begins_its_action() {
            Arrival::PaysPassed
        } else {
            Arrival::SkipsPassed
        };
        self.track.push(
            at,
            ActionFact::Begin(FittedBegin {
                action: fitted,
                start: f64::from(action.start_tick),
                total_ms: action.duration_ms,
                lead_ms: 0.0,
                arrival,
            }),
        );
    }

    /// What the body plays for `kind`; `None` where this machine's content has no weapon
    /// that does it.
    fn fitted(
        &mut self,
        kind: WireWeaponActionKind,
        state: &PawnWeaponState,
        find: &mut impl FnMut(Wielded<'_>) -> Option<BodyWeapon>,
    ) -> Option<FittedAction> {
        let (lane, mode) = match kind {
            WireWeaponActionKind::PutAway => return Some(FittedAction::PutAway),
            WireWeaponActionKind::Draw => return Some(FittedAction::Draw),
            WireWeaponActionKind::Reload => return Some(FittedAction::Reload),
            WireWeaponActionKind::Strike(WireStrike { lane, mode, .. })
            | WireWeaponActionKind::Charge(WireCharge { lane, mode }) => (lane, mode),
        };
        let lane = ActivationLane::from_tag(lane)?;
        let quick = match lane.weapon() {
            ActivatedWeapon::InHand => None,
            ActivatedWeapon::Quick => {
                let quick = find(Wielded::Quick(state.weapon.as_deref()))?;
                self.wielder = Some(quick.wielder);
                Some(quick.key)
            }
        };
        let (action, mode) = (lane.action(), weapon_mode_at(mode));
        Some(match kind {
            WireWeaponActionKind::Strike(WireStrike { index, .. }) => {
                let strike = StrikeRef {
                    action,
                    mode,
                    index,
                };
                FittedAction::Strike(Swing { strike, quick })
            }
            _ => {
                let charge = ChargeRef { action, mode };
                FittedAction::Charge(HeldCharge { charge, quick })
            }
        })
    }

    /// Show a shot this client predicted, now, where the drawn body holds its weapon.
    /// The host's records run behind it, so what one of them runs here goes on, but for
    /// the charge the shot ends.
    fn predict_shot(&mut self, weapon: WeaponKey, now: f64) {
        if self.in_hand.is_some_and(|in_hand| in_hand.key == weapon) {
            self.track.push(now, ActionFact::Shot);
        }
    }

    /// Show a shot fired on `tick`, unless another weapon than the one drawn fired
    /// it, or no news says which did. The sound of a strike comes as a shot's does.
    fn shoot(&mut self, tick: u32, timeline: &PawnWeaponTimeline, frame: &mut Frame) {
        if self.in_hand.is_some_and(|weapon| weapon.strikes) {
            return;
        }
        let fired = timeline.weapon_that_fired(tick);
        if fired.is_none() || fired != self.weapon.as_deref() {
            return;
        }
        let shot = f64::from(tick);
        let drawn_now = frame
            .before
            .is_some_and(|before| before < shot && shot <= frame.now);
        let at = frame.tell_at(if drawn_now { shot } else { frame.now });
        if self
            .running
            .take_if(|running| running.start_tick < tick)
            .is_some()
        {
            self.track.push(at, ActionFact::EndedAt(shot));
        }
        self.last_shot = self.last_shot.max(Some(tick));
        self.track.push(at, ActionFact::Shot);
    }
}

/// One frame's step of one pawn.
struct Frame {
    now: f64,
    /// The tick drawn the frame before; `None` on the frame that first shows the pawn.
    before: Option<f64>,
    /// The time of the last fact told, which no later one may come before.
    told_through: f64,
    tick_dt: f32,
}

impl Frame {
    fn tell_at(&mut self, at: f64) -> f64 {
        self.told_through = self.told_through.max(at);
        self.told_through
    }
}

/// How many ticks later all of `was` comes as `now`, if that is what `state` says: a
/// timer that stood still is told of as one begun later. An action that begins where
/// the last one ran out is another, and so is every strike and charge: nothing holds
/// one up.
pub(super) fn stood_still(
    was: &WireWeaponAction,
    now: &WireWeaponAction,
    state: &PawnWeaponState,
    tick_dt: f32,
) -> Option<f64> {
    let ticks = now.start_tick.checked_sub(was.start_tick)?;
    let unheard = state.stamp.saturating_sub(state.changed_after);
    let elapsed_ms = elapsed_over_ticks_ms(f64::from(ticks), tick_dt);
    (was.kind == now.kind
        && !matches!(
            now.kind,
            WireWeaponActionKind::Strike(_) | WireWeaponActionKind::Charge(_)
        )
        && was.duration_ms == now.duration_ms
        && ticks <= unheard
        && !ran_out(was.duration_ms, elapsed_ms, tick_dt))
    .then_some(f64::from(ticks))
}
