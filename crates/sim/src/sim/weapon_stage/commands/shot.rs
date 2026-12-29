// One local weapon's tick after its machine has run: resolve the shot or sweep
// it produced, then land it. The weapon in hand and the quick-melee weapon both
// come through here.
// See: context/lib/entity_model.md §5

use super::*;
use crate::body_line::BodyLine;
use crate::sim::strike_stage::{self, StrikeWielder, StrikeWorld};
use crate::sim::weapon_stage::impact::land_weapon_impacts;
use crate::weapon::WeaponFireEvents;
use crate::weapon::execution::WeaponActivationAdvance;
use crate::weapon::melee::sweep::AimRay;

/// What a shot or a sweep reads besides its own weapon.
#[derive(Clone, Copy)]
pub(super) struct ShotScene<'a> {
    pub(super) command: &'a WeaponFireCommand,
    pub(super) collision_world: &'a CombinedCollisionWorld<'a>,
    pub(super) environment: EnvironmentView<'a>,
    pub(super) hit_zone_store: &'a HitZoneStore,
    pub(super) friendly_fire: LiveFriendlyFire<'a>,
    pub(super) anim_time: f64,
}

/// The weapon a shot leaves, as the caller resolved it.
pub(super) struct ShotWeapon<'a> {
    pub(super) entity: EntityId,
    pub(super) slot: usize,
    pub(super) pellet_salt_name: &'a str,
    pub(super) placement: &'a WeaponPlacementDescriptor,
}

/// A resolved tick, not yet landed.
pub(super) struct ResolvedTick {
    weapon: EntityId,
    /// Credit belongs to the weapon that passed the firing state machine, even
    /// when this same tick completes a lower or an impact policy repoints the
    /// inventory before later pellets land.
    credit_source: String,
    events: WeaponFireEvents,
    weapon_name: Option<String>,
    presented: weapon::PresentedContacts,
}

pub(super) fn resolve_weapon_tick(
    registry: &EntityRegistry,
    pawn: Option<EntityId>,
    weapon: ShotWeapon<'_>,
    component: &mut WeaponComponent,
    activation: &mut WeaponActivationAdvance,
    scene: ShotScene<'_>,
) -> ResolvedTick {
    let mut credit_source = component.effective().credit_source.to_string();
    let mut events = if let Some(attempt) = activation.shot.clone() {
        let shot = weapon::freeze_weapon_shot(component, attempt);
        weapon::resolve_activation_shot(
            registry,
            pawn,
            component,
            weapon.pellet_salt_name,
            weapon.slot,
            scene.command,
            weapon.placement,
            scene.collision_world,
            scene.environment,
            scene.hit_zone_store,
            scene.friendly_fire,
            scene.anim_time,
            shot,
        )
    } else {
        weapon::tick_resolved_component(
            registry,
            pawn,
            component,
            weapon.pellet_salt_name,
            weapon.slot,
            scene.command,
            weapon.placement,
            scene.collision_world,
            scene.environment,
            scene.hit_zone_store,
            scene.friendly_fire,
            scene.anim_time,
            activation
                .authorization
                .unwrap_or(WeaponFireAuthorization::Rejected),
        )
    };
    events.overheat = activation.overheat;
    if let Some(open) = activation.open_strike.take()
        && let Some(pawn) = pawn
        && let Some(body) = BodyLine::of(registry, pawn, 0.0)
        && let Some(swept) = strike_stage::sweep_strike(
            registry,
            StrikeWorld {
                collision: scene.collision_world,
                hit_zones: scene.hit_zone_store,
                friendly_fire: scene.friendly_fire,
                anim_time: scene.anim_time,
            },
            &StrikeWielder {
                entity: pawn,
                body,
                yaw: postretro_foundation::yaw_facing(scene.command.aim_direction),
                aim: AimRay {
                    origin: scene.command.aim_origin,
                    direction: scene.command.aim_direction,
                },
            },
            component,
            open,
        )
    {
        // The strike began in its own mode, which a selection may have left.
        credit_source.clone_from(&swept.shot.credit_source);
        events.impacts = swept.impacts;
        events.swept_from = Some(swept.eye);
        events.resolved_shot = Some(swept.shot);
    }
    ResolvedTick {
        weapon: weapon.entity,
        credit_source,
        events,
        weapon_name: descriptor_name(registry, weapon.entity),
        presented: weapon::PresentedContacts::default(),
    }
}

impl ResolvedTick {
    /// Name and burst what this tick struck. Every weapon of the tick presents
    /// before any of them lands: a landing may remove a body another struck.
    pub(super) fn present(
        &mut self,
        registry: &mut EntityRegistry,
        world: &CombinedCollisionWorld<'_>,
    ) {
        self.presented = self
            .events
            .present_contacts(registry, self.weapon_name.as_deref(), world);
    }

    /// Launch what flies, land what hit, and add it all to `result`. Call after
    /// [`Self::present`].
    pub(super) fn land(
        mut self,
        registry: &mut EntityRegistry,
        pawn: Option<EntityId>,
        friendly_fire: LiveFriendlyFire<'_>,
        on_impact: &mut impl FnMut(&mut EntityRegistry),
        result: &mut LocalWeaponCommandResult,
    ) {
        #[cfg(test)]
        // Determinism tests compare the cast set, including pellets a policy makes
        // inapplicable. Capture it before the first policy runs.
        result
            .weapon_impact_points
            .extend(self.events.impacts.iter().map(|impact| impact.point));
        // Fire, dry fire and spawn sound from the firing pawn (the weapon itself
        // when no pawn holds it); impacts carry their contacts instead.
        let shooter = entity_emitter(registry, pawn.unwrap_or(self.weapon));
        let weapon_name = self.weapon_name;
        if let Some(pawn) = pawn {
            let mut activation = None;
            for launch in std::mem::take(&mut self.events.projectile_launches) {
                let source = ProjectileSource {
                    weapon: weapon_name.clone(),
                    activation,
                    attackerless: false,
                };
                if let Some(projectile_id) =
                    spawn_projectile(registry, pawn, self.weapon, launch, None, source)
                {
                    activation.get_or_insert(projectile_id);
                    self.events
                        .spawned
                        .push(weapon::ActivationOutcome::Spawned(projectile_id));
                    result.projectile_spawns.push(projectile_id);
                }
            }
        }
        let shot_id = self
            .events
            .resolved_shot
            .as_ref()
            .map(|shot| shot.activation.shot_id);
        land_weapon_impacts(
            registry,
            friendly_fire,
            self.weapon,
            pawn,
            &self.credit_source,
            &self.events.impacts,
            on_impact,
            |registry, target| {
                if let Some(shot) = shot_id
                    && crate::sim::player_life::is_player_pawn(registry, target)
                {
                    result
                        .shot_damaged_pawns
                        .push(crate::sim::ShotDamagedPawn { shot, pawn: target });
                }
            },
        );
        if self.events.activate.is_some() {
            result.shot_weapon = Some(self.weapon);
        }
        result.weapon_events.extend(self.events.emissions(
            &shooter,
            weapon_name,
            self.presented.damage_type,
            self.presented.contacts,
        ));
        result
            .fluid_splashes
            .append(&mut self.events.fluid_splashes);
    }
}
