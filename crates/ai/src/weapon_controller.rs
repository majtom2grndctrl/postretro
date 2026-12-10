// See: context/lib/entity_model.md §7c · context/lib/networking.md
//! AI input policy around the canonical, persistent weapon component.
//!
//! Target selection remains in compute. Resource/timing transitions use sim's
//! shared executor only after apply rechecks the actor and selected target.
use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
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
    advance_weapon_activation,
};
use crate::weapon::{FireButtonState, ProjectileLaunch, freeze_weapon_shot};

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
}

/// A due burst shot that launched nothing: the enemy was not aiming, or the
/// near-path test held it. It spent its shot and restarts the attack's
/// cooldown as a fired shot does (`entity_model.md` §2, Weapon mounts).
pub(crate) struct SkippedShot {
    pub attack_name: String,
    pub recovery_ms: f32,
    /// The near-path test held it; `false` when the enemy was not aiming.
    pub held: bool,
}

/// An attack whose first shot could not launch, so its activation did not
/// start: nothing spent, no cooldown, its turn grant released as unstarted.
pub(crate) struct WithheldStart {
    pub attack_name: String,
    /// The attack started on its clip moment: the hold whiffs that moment and
    /// counts once, rather than starting a hold.
    pub clip_moment: bool,
    /// The near-path test held it; `false` when the enemy was not aiming.
    pub held: bool,
}

/// What one actor's weapon advance did this tick.
#[derive(Default)]
pub(crate) struct WeaponAdvance {
    pub fired: Option<CommittedWeaponFire>,
    pub skipped: Option<SkippedShot>,
    /// The request's attack, withheld before it could cancel a burst in flight.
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
    pub attack_name: String,
    pub recovery_ms: f32,
}

struct AiWeapon {
    descriptor: Arc<WeaponDescriptor>,
    component: WeaponComponent,
    attack_name: Option<String>,
    /// The running activation started on its attack's clip moment.
    clip_moment: bool,
    /// The running activation has yet to reach its first shot: one that
    /// cannot launch then leaves the attack unstarted, however many charge
    /// ticks came first.
    first_shot_due: bool,
}

#[derive(Default)]
struct ActorWeapons {
    weapons: HashMap<String, AiWeapon>,
    active: Option<String>,
    graph: Option<Arc<postretro_foundation::BehaviorGraphDescriptor>>,
    descriptor_generation: Option<u64>,
}

impl ActorWeapons {
    fn cancel_all(&mut self) {
        self.active = None;
        for weapon in self.weapons.values_mut() {
            weapon.component.cancel_activation();
            weapon.attack_name = None;
        }
    }
}

#[derive(Default)]
pub(crate) struct AiWeaponControllers {
    actors: HashMap<EntityId, ActorWeapons>,
    tick: u32,
}

impl AiWeaponControllers {
    /// Install/refresh only at the same lifecycle boundary as bound brain data.
    /// A valid replacement preserves live resources and owed recovery while
    /// cancelling old execution; missing/dead actors release all private data.
    pub(crate) fn sync(
        &mut self,
        registry: &EntityRegistry,
        programs: &BrainPrograms,
        mut is_quiescent: impl FnMut(EntityId) -> bool,
    ) {
        self.actors
            .retain(|actor, _| programs.get(*actor).is_some() && !is_quiescent(*actor));
        for (actor, value) in registry.iter_with_kind(ComponentKind::Brain) {
            let ComponentValue::Brain(brain) = value else {
                continue;
            };
            if is_quiescent(actor) {
                continue;
            }
            let Some(program) = programs.get(actor) else {
                continue;
            };
            let actor_weapons = self.actors.entry(actor).or_default();
            let (graph, generation) = program.installation();
            if actor_weapons
                .graph
                .as_ref()
                .is_some_and(|installed| Arc::ptr_eq(installed, graph))
                && actor_weapons.descriptor_generation == Some(generation)
            {
                continue;
            }
            actor_weapons.weapons.retain(|canonical, _| {
                brain.graph.attacks.keys().any(|attack| {
                    program
                        .resolved_projectile_attack(attack)
                        .is_some_and(|resolved| resolved.canonical_weapon_name() == canonical)
                })
            });
            for attack in brain.graph.attacks.keys() {
                let Some(resolved) = program.resolved_projectile_attack(attack) else {
                    continue;
                };
                let canonical = resolved.canonical_weapon_name();
                let descriptor = resolved.descriptor();
                match actor_weapons.weapons.get_mut(canonical) {
                    Some(weapon) if !Arc::ptr_eq(&weapon.descriptor, descriptor) => {
                        weapon.component.refresh_from_descriptor(descriptor);
                        weapon.descriptor = Arc::clone(descriptor);
                        weapon.attack_name = None;
                    }
                    Some(_) => {}
                    None => {
                        actor_weapons.weapons.insert(
                            canonical.to_string(),
                            AiWeapon {
                                descriptor: Arc::clone(descriptor),
                                component: WeaponComponent::from_descriptor_with_canonical(
                                    descriptor,
                                    Some(canonical),
                                ),
                                attack_name: None,
                                clip_moment: false,
                                first_shot_due: false,
                            },
                        );
                    }
                }
            }
            if actor_weapons.active.as_ref().is_some_and(|canonical| {
                actor_weapons
                    .weapons
                    .get(canonical)
                    .is_none_or(|weapon| weapon.component.state.activation_cursor().is_none())
            }) {
                actor_weapons.active = None;
            }
            actor_weapons.graph = Some(Arc::clone(graph));
            actor_weapons.descriptor_generation = Some(generation);
        }
    }

    /// Private components are absent from the registry's resource sweep.
    /// Advance them through the same passive helper exactly once per AI tick.
    pub(crate) fn begin_tick(&mut self, dt_ms: f32) {
        self.tick = self.tick.wrapping_add(1);
        for actor in self.actors.values_mut() {
            for weapon in actor.weapons.values_mut() {
                advance_authoritative_weapon_resource(&mut weapon.component, dt_ms);
            }
        }
    }

    pub(crate) fn remove_actor(&mut self, actor: EntityId) {
        self.actors.remove(&actor);
    }

    /// Cancel one actor's execution in flight, keeping its installed weapons,
    /// paid resources and owed recovery. Attack-turn arbitration ends a burst
    /// here when its turn ends, its enemy holds none for it, or its attack no
    /// longer resolves in the current graph, so no shot of it lands without a
    /// turn.
    pub(crate) fn cancel_actor(&mut self, actor: EntityId) {
        let Some(actor_weapons) = self.actors.get_mut(&actor) else {
            return;
        };
        actor_weapons.cancel_all();
    }

    /// The attack whose execution this actor has in flight, if any.
    pub(crate) fn executing_attack(&self, actor: EntityId) -> Option<&str> {
        let actor_weapons = self.actors.get(&actor)?;
        let weapon = actor_weapons.weapons.get(actor_weapons.active.as_ref()?)?;
        weapon
            .component
            .state
            .activation_cursor()
            .and(weapon.attack_name.as_deref())
    }

    /// The weapon whose execution this actor has in flight, if any.
    pub(crate) fn active_weapon(&self, actor: EntityId) -> Option<&str> {
        self.actors.get(&actor)?.active.as_deref()
    }

    pub(crate) fn cancel_activations(&mut self) {
        for actor in self.actors.values_mut() {
            actor.cancel_all();
        }
    }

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
            actor_weapons.cancel_all();
        }
        let mut request = request.filter(|_| aim.is_some());
        // A request for another weapon cancels the burst in flight, so a first
        // shot due on the start tick is decided before that cancel, on a dry
        // run of the start (the shot's own scaled radius included): one that
        // cannot launch leaves the attack unstarted and the running burst
        // untouched. A start with no shot due this tick (a charge, a weapon
        // that refuses to start) is not decided here; its first shot is
        // decided when it comes due. Only weapon-switch ticks pay the dry run.
        if let Some(requested) = request.as_ref()
            && actor_weapons
                .active
                .as_ref()
                .is_some_and(|active| active != &requested.canonical_weapon)
            && actor_weapons
                .weapons
                .get(&requested.canonical_weapon)
                .is_some_and(|weapon| weapon.component.state.activation_cursor().is_none())
        {
            let decision = actor_weapons
                .weapons
                .get_mut(&requested.canonical_weapon)
                .and_then(|weapon| {
                    // Advanced for real and restored whole: the dry run needs
                    // no copy of the component. The start runs the attack's mode.
                    // `applied_mode` is not checkpointed; the next start
                    // overwrites it.
                    weapon.component.applied_mode = requested.mode;
                    let checkpoint = WeaponActivationCheckpoint::capture(&weapon.component);
                    let advanced = advance_weapon_activation(
                        &mut weapon.component,
                        start_command(self.tick, actor),
                        dt_ms,
                        false,
                        true,
                    );
                    let radius = advanced.shot.map(|attempt| {
                        freeze_weapon_shot(&weapon.component, attempt)
                            .projectile
                            .map_or(0.0, |projectile| projectile.radius)
                    });
                    checkpoint.restore(&mut weapon.component);
                    radius
                })
                .map(|radius| launch(&requested.canonical_weapon, radius));
            if let Some(decision) = decision
                && !matches!(decision, ShotLaunch::Launch(_))
            {
                outcome.withheld_request = Some(WithheldStart {
                    attack_name: requested.attack_name.clone(),
                    clip_moment: requested.clip_moment,
                    held: decision == ShotLaunch::Held,
                });
                request = None;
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
            // AI has no physical release channel. Its controller explicitly
            // releases at authored full charge; the shared executor retains
            // all ordinary minimum, clamp, identity and cancellation rules.
            if let Some(cursor) = weapon.component.state.activation_cursor()
                && cursor.phase == ActivationPhase::Charging
                && let Some(timing) = crate::weapon::execution::action_program(
                    &weapon.component,
                    cursor.mode,
                    cursor.token.lane,
                )
                .and_then(|program| program.timing.charge)
                && self.tick.wrapping_sub(cursor.token.start_tick) >= timing.full_ticks
            {
                input.release = Some(ActivationRelease {
                    token: cursor.token,
                    release_tick: self.tick,
                });
            }
            let checkpoint = WeaponActivationCheckpoint::capture(&weapon.component);
            let command = activation_command(
                self.tick,
                actor,
                input,
                starts.is_some(),
                starts.is_some() || weapon.attack_name.is_some(),
            );
            let advanced = advance_weapon_activation(
                &mut weapon.component,
                command,
                dt_ms,
                false,
                aim.is_some(),
            );
            if advanced.initiated.is_some() {
                actor_weapons.active = Some(canonical.clone());
                weapon.first_shot_due = true;
                weapon.clip_moment = starts.is_some_and(|request| request.clip_moment);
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
                            checkpoint.restore(&mut weapon.component);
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
                        postretro_foundation::knockback_impulse(
                            push.speed,
                            push.upward_bias,
                            shot_aim.direction,
                        )
                    }),
                    credit_source: shot.credit_source.clone(),
                    damage_type: registry.damage_type_index(shot.damage_type.as_deref()),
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
                        attack_name,
                        recovery_ms: shot.activation.recovery_ms,
                    });
                } else {
                    // Nothing launched: the same shot is retried, still first
                    // if it was.
                    checkpoint.restore(&mut weapon.component);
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

    #[cfg(test)]
    pub(crate) fn weapon(&self, actor: EntityId, canonical: &str) -> Option<&WeaponComponent> {
        self.actors
            .get(&actor)?
            .weapons
            .get(canonical)
            .map(|weapon| &weapon.component)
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
