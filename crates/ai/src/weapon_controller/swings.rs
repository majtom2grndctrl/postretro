// An actor's swings: the built-in weapon behind each strike attack, and any melee
// weapon it carries. They run beside the burst of the weapon in hand, and
// neither ever cancels the other.
// See: context/lib/entity_model.md §7c

use glam::Quat;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityRegistry, Transform};
use postretro_sim::body_line::BodyLine;

use super::fresh::FreshWeapons;
use super::swing::{Run, StartedSwing, Swing, SwingRequest};
use super::*;
use crate::facing::mesh_yaw;
use crate::perception::target_aim;
use crate::sim::strike_stage::{StrikeWielder, StrikeWorld, run_strike};
use crate::targeting::TargetPawn;
use crate::weapon::melee::sweep::AimRay;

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
    pub(super) fn sync_strikes(
        &mut self,
        program: &crate::brain_programs::BrainEntityPrograms,
        fresh: &mut FreshWeapons,
    ) {
        let mut previous = std::mem::take(&mut self.strikes);
        for (attack, canonical, descriptor) in program.strike_attacks().built_in() {
            let kept = previous.remove(attack).filter(|weapon| {
                *weapon.descriptor == **descriptor
                    && *weapon.component.descriptor_identity == *canonical
            });
            let weapon = kept.unwrap_or_else(|| fresh.weapon(descriptor, &canonical, 0));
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
        registry: &mut EntityRegistry,
        actor: EntityId,
        request: Option<SwingRequest>,
        target: Option<EntityId>,
        host: &mut H,
    ) -> Vec<StartedSwing> {
        let run = Run {
            tick: self.tick,
            tick_ms: self.tick_ms,
            actor,
        };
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
            weapon.start_swings(
                super::actor_reserve_mut(registry, actor),
                &request,
                target,
                run,
                &mut started,
            );
        }
        let mut open = false;
        for weapon in weapons.swinging() {
            // A charge its NPC lets go of this tick.
            started.extend(weapon.run_swing(
                super::actor_reserve_mut(registry, actor),
                run.tick,
                run,
            ));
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
                    ..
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
