// What one predicted pull struck, frozen for the burst it throws and the cues
// it raises.
// See: context/lib/entity_model.md §5

use std::sync::Arc;

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry, ImpactContact};
use postretro_sim::emission;

use crate::collision::moving::CombinedCollisionWorld;
use crate::weapon;

pub(crate) struct PullContacts {
    pub(crate) contacts: Vec<ImpactContact>,
    /// The canonical name of the weapon pulled.
    pub(crate) weapon: Option<String>,
    /// The type the shot deals, the mod's default included.
    pub(crate) damage_type: Option<Arc<str>>,
}

impl PullContacts {
    /// The contacts of `shot` out of `weapon`, as `resolution` found them from
    /// `origin`.
    pub(crate) fn freeze(
        registry: &mut EntityRegistry,
        weapon: EntityId,
        shot: &weapon::ResolvedWeaponShot,
        resolution: &weapon::ClientFireResolution,
        origin: Vec3,
    ) -> Self {
        let mut contacts = resolution.impact_contacts();
        emission::freeze_contacts(registry, &mut contacts, Some(origin));
        let damage_type = registry.damage_type_index(shot.damage_type.as_deref());
        Self {
            contacts,
            weapon: emission::descriptor_name(registry, weapon),
            damage_type: registry.dealt_damage_type_name(damage_type),
        }
    }

    /// Burst once per contact, each struck where `world` had it.
    pub(crate) fn throw_bursts(
        &self,
        registry: &mut EntityRegistry,
        world: &CombinedCollisionWorld<'_>,
    ) {
        weapon::spawn_impact_effects_for_contacts(
            registry,
            &self.contacts,
            &weapon::BurstSource {
                weapon: self.weapon.as_deref(),
                damage_type: self.damage_type.as_ref(),
                world: Some(world),
                late_secs: 0.0,
            },
        );
    }
}
