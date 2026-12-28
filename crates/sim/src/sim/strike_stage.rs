// The host's sweep of a strike whose hit window is open, for any wielder it
// runs. It reads bodies as they stand, so it runs after the tick has moved them:
// the weapon stage for the local player, and after agent steering and the movers'
// blocking pass for an NPC. A remote client declares its own contacts instead.
// See: context/lib/entity_model.md §5, §Components (Weapon vocabulary)

use glam::Vec3;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::reactions::emitter::shot_direction;
use postretro_entities::{EntityId, EntityRegistry, LiveFriendlyFire};
use postretro_foundation::DamagePayload;

use super::allegiance::{AllegianceStamp, ShotAllegiance};
use super::weapon_stage::land_weapon_impacts;
use crate::body_line::BodyLine;
use crate::collision::moving::CombinedCollisionWorld;
use crate::emission::{Emitter, WeaponEmission, entity_emitter};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::weapon::execution::ResolvedActivationShot;
use crate::weapon::melee::push::push_direction;
use crate::weapon::melee::shape::StrikeShape;
use crate::weapon::melee::sweep::{AimRay, StrikeContact, sweep};
use crate::weapon::{
    ActivationOutcome, PresentedContacts, ResolvedWeaponShot, WeaponFireEvents, WeaponImpact,
    freeze_weapon_shot,
};

/// What every sweep of a tick reads besides the bodies.
#[derive(Clone, Copy)]
pub struct StrikeWorld<'a> {
    pub collision: &'a CombinedCollisionWorld<'a>,
    pub hit_zones: &'a HitZoneStore,
    pub friendly_fire: LiveFriendlyFire<'a>,
    pub anim_time: f64,
}

/// Who swings, as they stand when the sweep runs.
#[derive(Debug, Clone, Copy)]
pub struct StrikeWielder {
    pub entity: EntityId,
    pub body: BodyLine,
    /// The way the arc and an authored knockback face.
    pub yaw: f32,
    pub aim: AimRay,
}

/// The bodies one window tick newly touched, not yet hurt.
pub struct SweptStrike {
    pub shot: ResolvedWeaponShot,
    pub impacts: Vec<WeaponImpact>,
    /// The wielder's eye as it swept.
    pub eye: Vec3,
}

impl SweptStrike {
    /// Name and burst the tick's contacts, and return its one `impact`, however
    /// many bodies it touched. Call before they are hurt. `weapon` is the swung
    /// weapon's descriptor name.
    pub fn present(
        &self,
        registry: &mut EntityRegistry,
        world: &CombinedCollisionWorld<'_>,
        wielder: &Emitter,
        weapon: Option<String>,
    ) -> Option<WeaponEmission> {
        let events = WeaponFireEvents {
            impacts: self.impacts.clone(),
            resolved_shot: Some(self.shot.clone()),
            swept_from: Some(self.eye),
            ..WeaponFireEvents::default()
        };
        let PresentedContacts {
            contacts,
            damage_type,
        } = events.present_contacts(registry, weapon.as_deref(), world);
        events
            .emissions(wielder, weapon, damage_type, contacts)
            .pop()
    }
}

/// Sweep `open`, the strike [`WeaponActivationAdvance::open_strike`] reports for
/// this tick, and remember on `weapon` whom it struck. `None` when it touches
/// nobody new.
///
/// [`WeaponActivationAdvance::open_strike`]: crate::weapon::execution::WeaponActivationAdvance::open_strike
pub fn sweep_strike(
    registry: &EntityRegistry,
    world: StrikeWorld<'_>,
    wielder: &StrikeWielder,
    weapon: &mut WeaponComponent,
    open: ResolvedActivationShot,
) -> Option<SweptStrike> {
    let strike = open.compiled_strike()?;
    let damage_type = registry.damage_type_index(
        strike
            .damage_type
            .as_deref()
            .or(weapon.effective_in(open.mode).damage_type),
    );
    let allegiance = ShotAllegiance::new(
        registry,
        world.friendly_fire,
        AllegianceStamp::current(registry, wielder.entity),
        damage_type,
    );
    let shape = StrikeShape {
        body: wielder.body,
        yaw: wielder.yaw,
        arc_degrees: strike.arc_degrees,
        reach: open.values.range,
    };
    let struck = weapon.struck.of(open.shot_id);
    let contacts = sweep(
        registry,
        world.hit_zones,
        world.collision,
        allegiance,
        world.anim_time,
        wielder.entity,
        shape,
        wielder.aim,
        struck.bodies(),
    );
    if contacts.is_empty() {
        return None;
    }
    for contact in &contacts {
        struck.add(contact.target);
    }
    let shot = freeze_weapon_shot(weapon, open);
    let impacts = contacts
        .into_iter()
        .map(|contact| impact(registry, wielder, &shot, damage_type, contact))
        .collect();
    Some(SweptStrike {
        shot,
        impacts,
        eye: wielder.body.eye,
    })
}

fn impact(
    registry: &EntityRegistry,
    wielder: &StrikeWielder,
    shot: &ResolvedWeaponShot,
    damage_type: Option<u16>,
    contact: StrikeContact,
) -> WeaponImpact {
    let away = push_direction(registry, wielder.entity, contact.target);
    WeaponImpact {
        point: contact.point,
        normal: contact.normal,
        direction: shot_direction(wielder.body.eye, contact.point),
        target: Some(contact.target),
        zone: contact.zone,
        outcome: ActivationOutcome::Hit(DamagePayload {
            amount: shot.activation.values.damage,
            impulse: shot
                .knockback
                .map_or(Vec3::ZERO, |push| push.impulse(wielder.yaw, away)),
            damage_type,
        }),
    }
}

/// Sweep and land `open` for a wielder with no local weapon command, as an NPC
/// has none. `weapon_id` is the entity its damage names, and the cue names the
/// weapon's own descriptor, since a weapon an NPC carries is no entity. Returns
/// the tick's impact cue; the strike's `activate` cue belongs to the tick it
/// started on.
pub fn run_strike(
    registry: &mut EntityRegistry,
    world: StrikeWorld<'_>,
    wielder: &StrikeWielder,
    weapon_id: EntityId,
    weapon: &mut WeaponComponent,
    open: ResolvedActivationShot,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) -> Option<WeaponEmission> {
    let swept = sweep_strike(registry, world, wielder, weapon, open)?;
    let emitter = entity_emitter(registry, wielder.entity);
    let name = Some(weapon.descriptor_identity.to_string());
    let cue = swept.present(registry, world.collision, &emitter, name);
    land_weapon_impacts(
        registry,
        world.friendly_fire,
        weapon_id,
        Some(wielder.entity),
        &swept.shot.credit_source,
        &swept.impacts,
        on_impact,
        |_, _| {},
    );
    cue
}
