// An NPC's swings: the built-in weapon behind each strike attack, and any melee
// weapon it carries. They run beside the burst of the weapon in hand, and
// neither ever cancels the other.
// See: context/lib/entity_model.md §7c

use glam::Quat;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityRegistry, Transform};
use postretro_foundation::{
    ActivationCursor, ActivationSounds, DeclaredStrike, MAX_CLIP_MOMENTS, ResolutionMode,
    StrikeTiming,
};
use postretro_sim::body_line::BodyLine;

use super::*;
use crate::apply::commit::AttackCooldown;
use crate::facing::mesh_yaw;
use crate::perception::target_aim;
use crate::sim::strike_stage::{StrikeWielder, StrikeWorld, run_strike};
use crate::targeting::TargetPawn;
use crate::weapon::execution::{
    NpcSwingStart, ResolvedActivationShot, action_program, advance_npc_swing,
};
use crate::weapon::melee::sweep::AimRay;

/// One attack's swing, as compute proposed it.
pub(crate) struct SwingRequest {
    pub attack_name: String,
    /// The melee weapon it swings and that weapon's mode; `None` swings the
    /// attack's own strike.
    pub carried: Option<(String, Option<u8>)>,
    /// Proposed on its clip moment, where only the turn, the cooldown and the
    /// surface hold gate it.
    pub clip_moment: bool,
    /// The swings it starts, in order: one for each clip moment the run reached,
    /// each closing the window of the one before. Never empty.
    pub moments: Vec<SwingMoment>,
    /// The attack speed its activity latched, which divides its window and its
    /// recovery.
    pub speed_thousandths: u16,
    /// An earlier moment of this entry already swung: no recovery gates it.
    pub later_moment: bool,
    /// No surface that passes sight stops the blow.
    pub shot_line_clear: bool,
}

/// When one swing of a request starts, and for how long.
#[derive(Clone, Copy)]
pub(crate) struct SwingMoment {
    /// Ticks before this one it starts on, inside the run that reached it.
    pub ago_ticks: u32,
    /// Milliseconds its moment's span keeps the window open at speed 1.
    pub span_ms: Option<u32>,
    /// The pass of the clip its moment belongs to.
    pub pass: Option<u32>,
    /// It starts the attack's recovery; a later moment of one pass does not.
    pub starts_cooldown: bool,
}

impl SwingMoment {
    /// A swing no clip times.
    pub(crate) const NOW: Self = Self {
        ago_ticks: 0,
        span_ms: None,
        pass: None,
        starts_cooldown: true,
    };
}

/// A swing that started this tick, whether or not it hits.
pub(crate) struct StartedSwing {
    pub attack_name: String,
    pub sounds: Arc<ActivationSounds>,
    pub action: Arc<WeaponActivationDescriptor>,
    pub shot_id: ShotId,
    pub cooldown: AttackCooldown,
}

/// Most swings one weapon starts on one tick: as many as an attack may name
/// moments, and as many shot ordinals as a shot id holds.
const MAX_SAME_TICK_SWINGS: u8 = MAX_CLIP_MOMENTS as u8;

/// What a weapon keeps of the swing it runs.
#[derive(Clone, Default)]
pub(super) struct Swing {
    /// Whom the attack was aimed at. The sweep hits whoever stands in it.
    target: Option<EntityId>,
    /// The strike this run found open, until the tick's sweep takes it.
    open: Option<ResolvedActivationShot>,
    /// Strikes this run found open and a later moment of it then closed, in
    /// order, swept before `open`. Empty but on a run over several moments.
    closed: Vec<ResolvedActivationShot>,
}

impl AiWeapon {
    pub(super) fn is_melee(&self) -> bool {
        self.descriptor.resolution == ResolutionMode::Melee
    }

    fn cursor(&self) -> Option<ActivationCursor> {
        self.component.state.activation_cursor()
    }

    fn cut_swing(&mut self) {
        self.component.cancel_activation();
        self.attack_name = None;
        self.swing = Swing::default();
    }

    /// Whether a tick of the window has yet to run.
    fn swing_open(&self) -> bool {
        let Some((cursor, strike)) = self
            .cursor()
            .and_then(|cursor| Some((cursor, cursor.strike?)))
        else {
            return false;
        };
        cursor.phase == ActivationPhase::Charging
            || self
                .component
                .last_activation_tick
                .is_none_or(|last| last.wrapping_sub(strike.base_tick) < strike.ticks.window_last)
    }

    /// Whether `request` would start on this weapon now.
    fn takes(&self, request: &SwingRequest, later_moment: bool) -> bool {
        // A charge under way is this swing already: no request restarts it.
        if self
            .cursor()
            .is_some_and(|cursor| cursor.phase == ActivationPhase::Charging)
        {
            return false;
        }
        // The brain keeps each attack's own cooldown. A carried weapon recovers
        // on its own too, whichever attack swung it, and one attack's swing
        // never closes another's.
        let recovered = later_moment || self.component.cooldown_remaining_ms <= 0.0;
        let free =
            self.cursor().is_none() || self.attack_name.as_ref() == Some(&request.attack_name);
        request.carried.is_none() || (recovered && free)
    }

    /// Start every swing of `request` by `tick`, each closing the window the one
    /// before left open. A window closed inside this run is still swept once.
    fn start_swings(
        &mut self,
        request: &SwingRequest,
        target: Option<EntityId>,
        tick: u32,
        actor: EntityId,
        started: &mut Vec<StartedSwing>,
    ) {
        let mut later_moment = request.later_moment;
        let mut same_tick = 0;
        let mut previous = None;
        for moment in &request.moments {
            if !self.takes(request, later_moment) {
                return;
            }
            let start = tick.wrapping_sub(moment.ago_ticks);
            // Shots that start on one tick are told apart by their ordinals.
            same_tick = if previous == Some(start) {
                same_tick + 1
            } else {
                0
            };
            if same_tick >= MAX_SAME_TICK_SWINGS {
                continue;
            }
            previous = Some(start);
            // Windows run up to the tick before; this one is the new swing's.
            started.extend(self.run_swing(start.wrapping_sub(1), actor));
            self.swing.closed.extend(self.swing.open.take());
            let Some(swing) = self.start_swing(request, *moment, start, same_tick, actor) else {
                return;
            };
            self.swing.target = target;
            started.extend(swing);
            later_moment = true;
        }
    }

    /// Start one swing on `tick`. `None` when the weapon refuses it; the inner
    /// `None` is a charge, whose blow comes later.
    fn start_swing(
        &mut self,
        request: &SwingRequest,
        moment: SwingMoment,
        tick: u32,
        ordinal: u8,
        actor: EntityId,
    ) -> Option<Option<StartedSwing>> {
        let checkpoint = WeaponActivationCheckpoint::capture(&self.component);
        let recovering_ms = self.component.cooldown_remaining_ms;
        self.component.cancel_activation();
        self.component.cooldown_remaining_ms = 0.0;
        self.component.applied_mode = request.carried.as_ref().and_then(|(_, mode)| *mode);
        if ordinal > 0 {
            // The executor runs a weapon once a tick, and this is another swing.
            self.component.last_activation_tick = None;
        }
        let mut command = start_command(tick, actor);
        command.input.strike = DeclaredStrike {
            speed_thousandths: request.speed_thousandths,
            index: 0,
        };
        let start = NpcSwingStart {
            timing: moment.span_ms.map(StrikeTiming::open_for),
            ordinal,
        };
        let advanced = advance_npc_swing(&mut self.component, command, start);
        if advanced.initiated.is_none() || (advanced.shot.is_none() && self.cursor().is_none()) {
            checkpoint.restore(&mut self.component);
            return None;
        }
        if !moment.starts_cooldown {
            self.component.cooldown_remaining_ms = recovering_ms;
        }
        self.attack_name = Some(request.attack_name.clone());
        self.swing.open = advanced.open_strike;
        Some(advanced.shot.map(|shot| self.started(shot, moment)))
    }

    /// Run a live swing through `tick`. One whose NPC sat out ticks catches up
    /// on them here, and leaves its open window to one sweep.
    fn run_swing(&mut self, tick: u32, actor: EntityId) -> Option<StartedSwing> {
        let mut started = None;
        while let Some(cursor) = self.cursor() {
            let next = self
                .component
                .last_activation_tick
                .map_or(tick, |last| last.wrapping_add(1));
            if tick.wrapping_sub(next) > u32::MAX / 2 {
                break;
            }
            // An NPC holds a charge to its full, as its bursts do.
            let input = ActivationInput {
                release: full_charge_release(&self.component, cursor, next),
                ..ActivationInput::default()
            };
            let command = activation_command(next, actor, input, false, true);
            let advanced =
                advance_npc_swing(&mut self.component, command, NpcSwingStart::default());
            if advanced.open_strike.is_some() {
                self.swing.open = advanced.open_strike;
            }
            if let Some(shot) = advanced.shot {
                started = Some(self.started(shot, SwingMoment::NOW));
            }
        }
        if self.cursor().is_none() {
            self.attack_name = None;
        }
        started
    }

    fn started(&self, shot: ResolvedActivationShot, moment: SwingMoment) -> StartedSwing {
        let shot = freeze_weapon_shot(&self.component, shot);
        StartedSwing {
            attack_name: self.attack_name.clone().unwrap_or_default(),
            sounds: shot.sounds.clone(),
            action: Arc::clone(shot.action()),
            shot_id: shot.activation.shot_id,
            cooldown: AttackCooldown {
                recovery_ms: shot.activation.recovery_ms,
                starts: moment.starts_cooldown,
                pass: moment.pass,
            },
        }
    }
}

/// AI has no physical release channel. Its controller releases at authored full
/// charge; the shared executor retains all ordinary minimum, clamp, identity
/// and cancellation rules.
pub(super) fn full_charge_release(
    weapon: &WeaponComponent,
    cursor: ActivationCursor,
    tick: u32,
) -> Option<ActivationRelease> {
    if cursor.phase != ActivationPhase::Charging {
        return None;
    }
    let charge = action_program(weapon, cursor.mode, cursor.token.lane)?
        .timing
        .charge?;
    (tick.wrapping_sub(cursor.token.start_tick) >= charge.full_ticks).then_some(ActivationRelease {
        token: cursor.token,
        release_tick: tick,
    })
}

impl ActorWeapons {
    /// Every weapon that swings: built-in ones by attack name, then carried ones.
    fn swinging(&mut self) -> impl Iterator<Item = &mut AiWeapon> {
        let carried = self.weapons.values_mut().filter(|weapon| weapon.is_melee());
        self.strikes.values_mut().chain(carried)
    }

    pub(super) fn cut_swings(&mut self) {
        self.swinging().for_each(AiWeapon::cut_swing);
    }

    fn swing_weapon(
        &mut self,
        registry: &EntityRegistry,
        actor: EntityId,
        request: &SwingRequest,
    ) -> Option<&mut AiWeapon> {
        match &request.carried {
            None => self.strikes.get_mut(&request.attack_name),
            Some((name, _)) if self.ready(registry, actor, name) => self.weapons.get_mut(name),
            Some(_) => None,
        }
    }

    /// Install the built-in weapon behind each of `program`'s strike attacks.
    /// A swing whose strike is unchanged runs on.
    pub(super) fn sync_strikes(&mut self, program: &crate::brain_programs::BrainEntityPrograms) {
        let mut previous = std::mem::take(&mut self.strikes);
        for (attack, canonical, descriptor) in program.strike_attacks().built_in() {
            let kept = previous.remove(attack).filter(|weapon| {
                *weapon.descriptor == **descriptor
                    && *weapon.component.descriptor_identity == *canonical
            });
            let weapon =
                kept.unwrap_or_else(|| AiWeapon::new(Arc::clone(descriptor), &canonical, 0));
            self.strikes.insert(attack.to_string(), weapon);
        }
    }
}

impl AiWeaponControllers {
    /// Whether `request`, held at a surface, would otherwise start now.
    pub(crate) fn takes_swing(
        &mut self,
        registry: &EntityRegistry,
        actor: EntityId,
        request: &SwingRequest,
    ) -> bool {
        self.actors
            .get_mut(&actor)
            .and_then(|weapons| weapons.swing_weapon(registry, actor, request))
            .is_some_and(|weapon| weapon.takes(request, request.later_moment))
    }

    /// Start `request` and run every swing in flight up to this tick, noting
    /// their open windows for this tick's [`Self::sweep`]. A swing needs no aim
    /// and no target once it has started.
    pub(crate) fn advance_swings<H: AiHost + ?Sized>(
        &mut self,
        registry: &EntityRegistry,
        actor: EntityId,
        request: Option<SwingRequest>,
        target: Option<EntityId>,
        host: &mut H,
    ) -> Vec<StartedSwing> {
        let tick = self.tick;
        let mut started = Vec::new();
        let Some(weapons) = self.actors.get_mut(&actor) else {
            return started;
        };
        weapons.swinging().for_each(|weapon| {
            weapon.swing.open = None;
            weapon.swing.closed.clear();
        });
        if let Some(request) = request
            && let Some(weapon) = weapons.swing_weapon(registry, actor, &request)
        {
            weapon.start_swings(&request, target, tick, actor, &mut started);
        }
        let mut open = false;
        for weapon in weapons.swinging() {
            // A charge its NPC lets go of this tick.
            started.extend(weapon.run_swing(tick, actor));
            open |= weapon.swing.open.is_some() || !weapon.swing.closed.is_empty();
        }
        if open {
            self.open_strikes.push(actor);
            host.open_strikes();
        }
        started
    }

    /// Whether the swing of `attack` still has a window tick to run, so its turn
    /// stays held.
    pub(crate) fn swing_open(&self, actor: EntityId, attack: &str) -> bool {
        self.actors.get(&actor).is_some_and(|weapons| {
            weapons
                .strikes
                .get(attack)
                .into_iter()
                .chain(weapons.weapons.values().filter(|weapon| {
                    weapon.is_melee() && weapon.attack_name.as_deref() == Some(attack)
                }))
                .any(AiWeapon::swing_open)
        })
    }

    /// Whether anything `actor` started still runs: a burst, or a swing with a
    /// window tick to come.
    pub(crate) fn attack_live(&self, actor: EntityId) -> bool {
        self.executing_attack(actor).is_some() || self.any_swing_open(actor)
    }

    /// Whether any swing of `actor` still has a window tick to run.
    pub(crate) fn any_swing_open(&self, actor: EntityId) -> bool {
        self.actors.get(&actor).is_some_and(|weapons| {
            let carried = weapons.weapons.values().filter(|weapon| weapon.is_melee());
            let mut swinging = weapons.strikes.values().chain(carried);
            swinging.any(AiWeapon::swing_open)
        })
    }

    /// Close every window of `actor` and end its swings; bodies already struck
    /// stay struck.
    pub(crate) fn cut_swings(&mut self, actor: EntityId) {
        if let Some(weapons) = self.actors.get_mut(&actor) {
            weapons.cut_swings();
        }
    }

    /// Sweep the windows this tick's runs found open against bodies as they
    /// stand, NPC by NPC in the order they acted. An NPC stopped or thrown into
    /// a reaction since then, by an earlier sweep included, strikes no one.
    pub(crate) fn sweep<H: AiHost + ?Sized>(
        &mut self,
        registry: &mut EntityRegistry,
        world: StrikeWorld<'_>,
        host: &mut H,
    ) {
        let agent_height = self.agent_height;
        let mut open = std::mem::take(&mut self.open_strikes);
        for actor in open.drain(..) {
            let Some(weapons) = self.actors.get_mut(&actor) else {
                continue;
            };
            let mut stopped = false;
            for weapon in weapons.swinging() {
                let Swing {
                    target,
                    open,
                    closed,
                } = &mut weapon.swing;
                for strike in closed.drain(..).chain(open.take()) {
                    stopped = stopped
                        || host.is_quiescent(registry, actor)
                        || registry.is_inventory_owned(actor)
                        || reacted_since_acting(registry, actor);
                    let wielder = wielder(registry, actor, *target, agent_height);
                    let Some(wielder) = wielder.filter(|_| !stopped) else {
                        continue;
                    };
                    let landed = run_strike(
                        registry,
                        world,
                        &wielder,
                        actor,
                        &mut weapon.component,
                        strike,
                        &mut |registry| host.on_impact(registry),
                    );
                    if let Some(impact) = landed {
                        host.strike_landed(impact);
                    }
                }
            }
            if stopped {
                weapons.cut_swings();
            }
        }
        self.open_strikes = open;
    }

    /// Forget windows no sweep took last tick, and note the stature this map
    /// gives an NPC without a hitbox.
    pub(crate) fn begin_sweeps(&mut self, agent_height: f32) {
        self.open_strikes.clear();
        self.agent_height = agent_height;
    }
}

/// Something other than the brain switched `actor`'s mesh since it acted: a
/// flinch, which its next run takes in full.
fn reacted_since_acting(registry: &EntityRegistry, actor: EntityId) -> bool {
    let Ok(brain) = registry.get_component::<BrainComponent>(actor) else {
        return true;
    };
    let switches = registry
        .get_component::<MeshComponent>(actor)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
        .map(|animation| animation.switches.get());
    brain.clip_clock.recovered
        || switches
            .zip(brain.clip_clock.mesh_switches)
            .is_some_and(|(now, seen)| now != seen)
}

/// `actor` as it stands, looking at `target`, or straight ahead once that body
/// is gone.
fn wielder(
    registry: &EntityRegistry,
    actor: EntityId,
    target: Option<EntityId>,
    agent_height: f32,
) -> Option<StrikeWielder> {
    let rotation: Quat = registry.get_component::<Transform>(actor).ok()?.rotation;
    let body = BodyLine::of(registry, actor, agent_height)?;
    let yaw = mesh_yaw(rotation);
    let at_target = target.and_then(|entity| {
        let position = registry.get_component::<Transform>(entity).ok()?.position;
        let target = TargetPawn {
            entity,
            position,
            life: 0,
        };
        (target_aim(registry, target)? - body.eye).try_normalize()
    });
    Some(StrikeWielder {
        entity: actor,
        body,
        yaw,
        aim: AimRay {
            origin: body.eye,
            direction: at_target.unwrap_or_else(|| Vec3::new(-yaw.sin(), 0.0, -yaw.cos())),
        },
    })
}
