// See: context/lib/entity_model.md §7c · context/lib/networking.md
//! AI input policy around the canonical, persistent weapon component.
//!
//! Target selection remains in compute. Shot and activation execution follows
//! apply's actor and target validation. Resources, recovery, and switch timers
//! advance at the fixed-tick boundary.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{AmmoReserve, ComponentKind, EntityId, EntityRegistry};
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationPhase, ActivationRelease, ActivationToken, ShotId,
    WeaponActivationDescriptor, WeaponDescriptor,
};

use crate::ai_host::AiHost;
use crate::brain_programs::BrainPrograms;
use crate::npc_launch::ShotLaunch;
use crate::sim::ProjectileSource;
use crate::weapon::execution::{
    ActivationCommand, WeaponActivationCheckpoint, advance_authoritative_weapon_resource,
    advance_weapon_activation_with_reserve,
};
use crate::weapon::{FireButtonState, ProjectileLaunch, freeze_weapon_shot};

mod fresh;
#[cfg(test)]
mod fresh_tests;
mod lifecycle;
mod swing;
mod swings;
mod switching;

pub(crate) use swing::{SwingMoment, SwingRequest};

/// Where a shot starts and which way it flies. Compute's is the eye's; the
/// launch may replace it with the fired weapon's muzzle aim.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WeaponAim {
    pub origin: Vec3,
    pub direction: Vec3,
}

pub(crate) struct WeaponAttackRequest {
    pub canonical_weapon: String,
    pub attack_name: String,
    /// The attack's mode on that weapon; every start applies it, so no mode
    /// carries between attacks.
    pub mode: Option<u8>,
    /// Proposed on its clip moment: a held first shot whiffs that moment.
    pub clip_moment: bool,
    /// The entry of the activity it attacks in (`ClipClock::entry`).
    pub entry: u32,
    /// Shots pass along the eye's line. Otherwise the attack is held on the
    /// tick its weapon would have started.
    pub shot_line_clear: bool,
}

/// A due burst shot that launched nothing: the enemy was not aiming, or the
/// near-path test held it. It spent its shot and restarts the attack's
/// cooldown as a fired shot does (`entity_model.md` §2, Weapon mounts).
pub(crate) struct SkippedShot {
    pub attack_name: String,
    pub recovery_ms: f32,
    /// The near-path test held it; `false` when the enemy was not aiming.
    pub held: bool,
    /// The entry that started the attack.
    pub entry: u32,
}

/// An attack whose first shot could not launch, so its activation did not
/// start: nothing spent, no cooldown, its turn grant released as unstarted.
pub(crate) struct WithheldStart {
    pub attack_name: String,
    /// The attack started on its clip moment: the hold whiffs that moment and
    /// counts once, rather than starting a hold.
    pub clip_moment: bool,
    /// The shot line or the near-path test held it; `false` when the enemy was
    /// not aiming.
    pub held: bool,
}

/// What one actor's weapon advance did this tick.
#[derive(Default)]
pub(crate) struct WeaponAdvance {
    pub fired: Option<CommittedWeaponFire>,
    pub skipped: Option<SkippedShot>,
    /// The request's attack, withheld before it could start or cancel a burst
    /// in flight.
    pub withheld_request: Option<WithheldStart>,
    /// A started attack whose first shot, due this tick, was withheld.
    pub withheld: Option<WithheldStart>,
}

pub(crate) struct CommittedWeaponFire {
    pub sounds: Arc<postretro_foundation::ActivationSounds>,
    pub action: Arc<WeaponActivationDescriptor>,
    pub shot_id: ShotId,
    pub projectile: EntityId,
    /// The class observers present the projectile under: the weapon's name,
    /// naming the mode when the projectile is that mode's own.
    pub projectile_class: String,
    /// Canonical name of the weapon fired, and the type its shot deals.
    pub weapon: String,
    pub damage_type: Option<Arc<str>>,
    pub attack_name: String,
    pub recovery_ms: f32,
    /// The attack's first shot, started with no clip moment.
    pub untimed_start: bool,
    /// The entry that started the attack.
    pub entry: u32,
}

/// What starting an attack on one weapon would do this tick.
struct DryStart {
    /// The weapon takes the start: not one that refuses it (recovering, empty).
    starts: bool,
    /// The radius of a shot due on the start tick; `None` for a start that
    /// charges or waits first.
    shot_radius: Option<f32>,
}

#[derive(Clone)]
struct AiWeapon {
    descriptor: Arc<WeaponDescriptor>,
    component: WeaponComponent,
    attack_name: Option<String>,
    /// The running activation started on its attack's clip moment.
    clip_moment: bool,
    /// The entry that started the running burst.
    entry: u32,
    /// The running activation has yet to reach its first shot: one that
    /// cannot launch then leaves the attack unstarted, however many charge
    /// ticks came first.
    first_shot_due: bool,
    /// What a melee weapon keeps of the swing it runs.
    swing: swing::Swing,
    incarnation: u64,
}

pub(crate) fn actor_reserve_mut(
    registry: &mut EntityRegistry,
    actor: EntityId,
) -> Option<&mut AmmoReserve> {
    match registry.get_component_value_mut(actor, postretro_entities::ComponentKind::AmmoReserve) {
        Ok(postretro_entities::ComponentValue::AmmoReserve(reserve)) => Some(reserve),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// Weapons this test thread built from a descriptor, copies not among them.
    static WEAPONS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl AiWeapon {
    /// One no NPC has carried yet.
    fn new(descriptor: Arc<WeaponDescriptor>, canonical: &str) -> Self {
        #[cfg(test)]
        WEAPONS_BUILT.set(WEAPONS_BUILT.get() + 1);
        Self {
            component: WeaponComponent::from_descriptor_with_canonical(
                &descriptor,
                Some(canonical),
            ),
            descriptor,
            attack_name: None,
            clip_moment: false,
            entry: 0,
            first_shot_due: false,
            swing: swing::Swing::default(),
            incarnation: 0,
        }
    }

    /// Start `mode` for real, read what it did, and restore the component
    /// whole: the dry run needs no copy of it. `applied_mode` is not
    /// checkpointed; the next start overwrites it.
    fn dry_run_start(
        &mut self,
        mut carrier_reserve: Option<&mut AmmoReserve>,
        tick: u32,
        actor: EntityId,
        mode: Option<u8>,
        dt_ms: f32,
    ) -> DryStart {
        self.component.applied_mode = mode;
        let checkpoint =
            WeaponActivationCheckpoint::capture(&self.component, carrier_reserve.as_deref());
        self.component.tick_bloom(dt_ms.max(0.0));
        let advanced = advance_weapon_activation_with_reserve(
            &mut self.component,
            carrier_reserve.as_deref_mut(),
            start_command(tick, actor),
            0.0,
            false,
            true,
        );
        // An empty weapon initiates and ends on the same tick with no shot.
        let starts = advanced.initiated.is_some()
            && (advanced.shot.is_some() || advanced.terminal.is_none());
        // The radius the frozen shot would carry, without building it: its
        // values were scaled from the started mode's own projectile.
        let shot_radius = advanced
            .shot
            .map(|attempt| attempt.values.projectile_radius.unwrap_or(0.0));
        checkpoint.restore(&mut self.component, carrier_reserve);
        DryStart {
            starts,
            shot_radius,
        }
    }
}

#[derive(Clone, Default)]
struct ActorWeapons {
    /// Carried weapons by canonical name.
    weapons: BTreeMap<String, AiWeapon>,
    /// The built-in weapon of each strike attack, by attack name: ready whatever
    /// the NPC wields, and never in hand.
    strikes: BTreeMap<String, AiWeapon>,
    /// The carried weapon whose burst is in flight. A swing never takes it.
    active: Option<String>,
    graph: Option<Arc<postretro_foundation::BehaviorGraphDescriptor>>,
    descriptor_generation: Option<u64>,
    equipment_revision: Option<u64>,
    life_revision: u64,
    builtins: HashSet<String>,
    hand: Option<String>,
}

impl ActorWeapons {
    fn cancel_burst(&mut self) {
        self.active = None;
        for weapon in self.weapons.values_mut() {
            if !weapon.is_melee() {
                weapon.component.cancel_activation();
                weapon.attack_name = None;
            }
        }
    }

    fn cancel_all(&mut self) {
        self.cancel_burst();
        self.cut_swings();
    }
}

/// The weapons NPCs carry. They are held here, not in the registry.
#[derive(Clone, Default)]
pub struct AiWeaponControllers {
    actors: HashMap<EntityId, ActorWeapons>,
    tick: u32,
    /// How long that tick lasts.
    tick_ms: f32,
    live_order: Vec<EntityId>,
    descriptors: HashMap<String, Arc<WeaponDescriptor>>,
    descriptor_generation: Option<u64>,
    /// NPCs with a swing whose window this tick's runs found open, in the order
    /// they acted. Reused storage.
    open_strikes: Vec<EntityId>,
    /// An NPC's stature where no hitbox gives one.
    agent_height: f32,
}

impl AiWeaponControllers {
    /// Charging and waits commit every valid tick. Each due shot asks `launch`
    /// where it leaves, at its projectile's radius: a launched shot that fails
    /// to materialize restores the shot transaction; a shot that cannot launch
    /// (not aiming, or held by the near-path test) is skipped and keeps its
    /// spend, unless it was the activation's first, which then does not start.
    /// Passive regen stays paid.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn advance_actor<H: AiHost + ?Sized>(
        &mut self,
        registry: &mut EntityRegistry,
        actor: EntityId,
        request: Option<WeaponAttackRequest>,
        aim: Option<WeaponAim>,
        launch: &dyn Fn(&str, f32) -> ShotLaunch,
        dt_ms: f32,
        host: &mut H,
    ) -> WeaponAdvance {
        let mut outcome = WeaponAdvance::default();
        let Some(actor_weapons) = self.actors.get_mut(&actor) else {
            return outcome;
        };
        if aim.is_none() {
            actor_weapons.cancel_burst();
        }
        let mut request = request.filter(|request| {
            aim.is_some() && actor_weapons.ready(registry, actor, &request.canonical_weapon)
        });
        // A request for another weapon cancels the burst in flight, so a first
        // shot due on the start tick is decided before that cancel, on a dry
        // run of the start (the shot's own scaled radius included): one that
        // cannot launch leaves the attack unstarted and the running burst
        // untouched. A start with no shot due this tick (a charge, a weapon
        // that refuses to start) is not decided here; its first shot is
        // decided when it comes due.
        //
        // A request whose shot line is blocked never starts, and its dry run
        // says whether it would have: a weapon still running or refusing the
        // start was not due, so nothing is held. A charge counts on its start
        // tick, since the attack would have begun there. Only these ticks and
        // weapon-switch ticks pay the dry run.
        let switches_weapon = request.as_ref().is_some_and(|requested| {
            actor_weapons
                .active
                .as_ref()
                .is_some_and(|active| active != &requested.canonical_weapon)
        });
        if let Some(requested) = request.as_ref()
            && (switches_weapon || !requested.shot_line_clear)
        {
            let start = actor_weapons
                .weapons
                .get_mut(&requested.canonical_weapon)
                .filter(|weapon| weapon.component.state.activation_cursor().is_none())
                .map(|weapon| {
                    weapon.dry_run_start(
                        actor_reserve_mut(registry, actor),
                        self.tick,
                        actor,
                        requested.mode,
                        dt_ms,
                    )
                });
            let shot = start
                .as_ref()
                .and_then(|start| start.shot_radius)
                .map(|radius| launch(&requested.canonical_weapon, radius));
            let line_holds = !requested.shot_line_clear && start.is_some_and(|start| start.starts);
            let held = match shot {
                Some(ShotLaunch::NotAiming) => Some(false),
                Some(ShotLaunch::Held) => Some(true),
                Some(ShotLaunch::Launch(_)) | None => line_holds.then_some(true),
            };
            if held.is_some() || !requested.shot_line_clear {
                outcome.withheld_request =
                    request
                        .take()
                        .zip(held)
                        .map(|(request, held)| WithheldStart {
                            attack_name: request.attack_name,
                            clip_moment: request.clip_moment,
                            held,
                        });
            }
        }
        if let Some(request) = request.as_ref()
            && actor_weapons
                .active
                .as_ref()
                .is_some_and(|active| active != &request.canonical_weapon)
            && let Some(previous) = actor_weapons
                .active
                .take()
                .and_then(|name| actor_weapons.weapons.get_mut(&name))
        {
            previous.component.cancel_activation();
            previous.attack_name = None;
        }
        for (canonical, weapon) in &mut actor_weapons.weapons {
            // Its swings run beside the burst (`advance_swings`).
            if weapon.is_melee() {
                continue;
            }
            let ready = registry.npc_equipment(actor).is_none_or(|equipment| {
                equipment.carries(canonical)
                    && (actor_weapons.builtins.contains(canonical)
                        || (!equipment.switching()
                            && equipment.items().wielded_weapon.as_ref() == Some(canonical)))
            });
            if !ready {
                continue;
            }
            let starts = request
                .as_ref()
                .filter(|request| &request.canonical_weapon == canonical)
                .filter(|_| weapon.component.state.activation_cursor().is_none());
            let mut input = ActivationInput::default();
            if let Some(request) = starts {
                // An NPC keeps no selection: the start resolves its attack's mode.
                weapon.component.applied_mode = request.mode;
                input.initiation = Some(ActivationToken {
                    start_tick: self.tick,
                    lane: ActivationLane::Primary,
                });
                weapon.attack_name = Some(request.attack_name.clone());
            }
            input.release = weapon
                .component
                .state
                .activation_cursor()
                .and_then(|cursor| {
                    swing::full_charge_release(&weapon.component, cursor, self.tick)
                });
            let checkpoint = WeaponActivationCheckpoint::capture(
                &weapon.component,
                registry.get_component::<AmmoReserve>(actor).ok(),
            );
            weapon.component.tick_bloom(dt_ms.max(0.0));
            let command = activation_command(
                self.tick,
                actor,
                input,
                starts.is_some(),
                starts.is_some() || weapon.attack_name.is_some(),
            );
            let advanced = advance_weapon_activation_with_reserve(
                &mut weapon.component,
                actor_reserve_mut(registry, actor),
                command,
                0.0,
                false,
                aim.is_some(),
            );
            if advanced.initiated.is_some() {
                actor_weapons.active = Some(canonical.clone());
                weapon.first_shot_due = true;
                weapon.clip_moment = starts.is_some_and(|request| request.clip_moment);
                weapon.entry = starts.map_or(0, |request| request.entry);
            }
            if let Some(attempt) = advanced.shot {
                let shot = freeze_weapon_shot(&weapon.component, attempt);
                debug_assert!(aim.is_some(), "a live AI execution retains an aim");
                let projectile = shot
                    .projectile
                    .as_ref()
                    .expect("AI sync admits projectile weapons");
                let attack_name = weapon
                    .attack_name
                    .clone()
                    .expect("AI execution retains its initiating attack");
                let first_shot = std::mem::take(&mut weapon.first_shot_due);
                let shot_aim = match launch(canonical, projectile.radius) {
                    ShotLaunch::Launch(aim) => aim,
                    decision => {
                        let held = decision == ShotLaunch::Held;
                        if first_shot {
                            // The first shot could not launch: the attack does
                            // not start, so nothing is spent, and a charge
                            // that led up to it ends with it.
                            checkpoint
                                .restore(&mut weapon.component, actor_reserve_mut(registry, actor));
                            weapon.component.cancel_activation();
                            outcome.withheld = Some(WithheldStart {
                                attack_name,
                                held,
                                clip_moment: weapon.clip_moment,
                            });
                        } else {
                            outcome.skipped = Some(SkippedShot {
                                attack_name,
                                recovery_ms: shot.activation.recovery_ms,
                                held,
                                entry: weapon.entry,
                            });
                        }
                        if weapon.component.state.activation_cursor().is_none() {
                            weapon.attack_name = None;
                            if actor_weapons.active.as_ref() == Some(canonical) {
                                actor_weapons.active = None;
                            }
                        }
                        continue;
                    }
                };
                let projectile_mode = weapon
                    .component
                    .projectile_mode_name(shot.activation.mode)
                    .map(str::to_string);
                let projectile_class = postretro_foundation::projectile_presentation_name(
                    canonical,
                    projectile_mode.as_deref(),
                );
                let damage_type = registry.damage_type_index(shot.damage_type.as_deref());
                let projectile_launch = ProjectileLaunch {
                    sounds: Some(shot.sounds.clone()),
                    origin: shot_aim.origin,
                    direction: shot_aim.direction,
                    speed: projectile.speed,
                    radius: projectile.radius,
                    range: shot.activation.values.range,
                    lifetime: projectile.lifetime_ms / 1000.0,
                    damage: shot.activation.values.damage,
                    knockback_impulse: shot.knockback.map_or(Vec3::ZERO, |push| {
                        push.impulse(
                            postretro_foundation::yaw_facing(shot_aim.direction),
                            shot_aim.direction,
                        )
                    }),
                    credit_source: shot.credit_source.clone(),
                    damage_type,
                    descriptor: projectile.clone(),
                    splash: shot.splash.clone(),
                    action: Some(Arc::clone(shot.action())),
                    shot_id: Some(shot.activation.shot_id),
                    model_scale: shot.projectile_model_scale,
                    mode: projectile_mode,
                };
                let source = ProjectileSource {
                    weapon: Some(canonical.clone()),
                    activation: None,
                    attackerless: false,
                };
                if let Some(projectile) =
                    host.spawn_projectile(registry, actor, actor, projectile_launch, source)
                {
                    outcome.fired = Some(CommittedWeaponFire {
                        sounds: shot.sounds.clone(),
                        action: Arc::clone(shot.action()),
                        shot_id: shot.activation.shot_id,
                        projectile,
                        projectile_class,
                        weapon: canonical.clone(),
                        damage_type: registry.dealt_damage_type_name(damage_type),
                        attack_name,
                        recovery_ms: shot.activation.recovery_ms,
                        untimed_start: first_shot && !weapon.clip_moment,
                        entry: weapon.entry,
                    });
                } else {
                    // Nothing launched: the same shot is retried, still first
                    // if it was.
                    checkpoint.restore(&mut weapon.component, actor_reserve_mut(registry, actor));
                    weapon.first_shot_due = first_shot;
                }
            }
            if weapon.component.state.activation_cursor().is_none() {
                weapon.attack_name = None;
                if actor_weapons.active.as_ref() == Some(canonical) {
                    actor_weapons.active = None;
                }
            }
        }
        outcome
    }

    /// `actor`'s live weapon named `canonical`, in hand or not, while it carries
    /// one or an attack of its own is built on one.
    pub fn weapon(&self, actor: EntityId, canonical: &str) -> Option<&WeaponComponent> {
        let actor = self.actors.get(&actor)?;
        actor
            .weapons
            .get(canonical)
            .map(|weapon| &weapon.component)
            .or_else(|| {
                actor
                    .strikes
                    .values()
                    .map(|weapon| &weapon.component)
                    .find(|weapon| *weapon.descriptor_identity == *canonical)
            })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn carry(
        &mut self,
        actor: EntityId,
        canonical: &str,
        descriptor: &WeaponDescriptor,
    ) -> &mut WeaponComponent {
        let weapon = AiWeapon::new(Arc::new(descriptor.clone()), canonical);
        let weapons = &mut self.actors.entry(actor).or_default().weapons;
        weapons.insert(canonical.to_owned(), weapon);
        &mut weapons.get_mut(canonical).expect("just inserted").component
    }

    #[cfg(test)]
    pub(crate) fn weapon_mut(
        &mut self,
        actor: EntityId,
        canonical: &str,
    ) -> Option<&mut WeaponComponent> {
        self.actors
            .get_mut(&actor)?
            .weapons
            .get_mut(canonical)
            .map(|weapon| &mut weapon.component)
    }
}

/// The AI's command for one weapon this tick: the primary lane only, pressed
/// on a start and held while an attack runs.
fn activation_command(
    tick: u32,
    actor: EntityId,
    input: ActivationInput,
    pressed: bool,
    active: bool,
) -> ActivationCommand {
    ActivationCommand {
        quick: Default::default(),
        tick,
        pawn: actor.to_raw(),
        real_command: true,
        input,
        controller_starts: false,
        primary: FireButtonState { pressed, active },
        secondary: FireButtonState {
            pressed: false,
            active: false,
        },
    }
}

/// The command that starts an activation this tick, as the advance below
/// builds it for a request.
fn start_command(tick: u32, actor: EntityId) -> ActivationCommand {
    let input = ActivationInput {
        initiation: Some(ActivationToken {
            start_tick: tick,
            lane: ActivationLane::Primary,
        }),
        ..ActivationInput::default()
    };
    activation_command(tick, actor, input, true, true)
}
