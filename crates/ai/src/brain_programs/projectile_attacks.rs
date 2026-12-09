// Weapon attacks resolved against their weapon descriptors once per graph bind.
// See: context/lib/entity_model.md §7c

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::{BehaviorGraphDescriptor, ResolutionMode};

/// Descriptor-owned projectile tuning resolved once for a weapon-referencing
/// attack. This stays beside bound programs rather than on `BrainComponent` so
/// it is derived-only and never serialized with the retained graph.
/// Evaluator-owned derived state keeps the tick path from re-resolving weapon
/// descriptor data for each firing attempt.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedProjectileAttack {
    canonical_weapon_name: String,
    descriptor: Arc<postretro_foundation::WeaponDescriptor>,
}

impl ResolvedProjectileAttack {
    pub(crate) fn canonical_weapon_name(&self) -> &str {
        &self.canonical_weapon_name
    }

    pub(crate) fn range(&self) -> f32 {
        self.descriptor.range
    }

    #[cfg(test)]
    pub(crate) fn damage(&self) -> f32 {
        self.descriptor.damage
    }

    pub(crate) fn cooldown_ms(&self) -> f32 {
        self.descriptor.primary.recovery_ms
    }

    #[cfg(test)]
    pub(crate) fn credit_source(&self) -> Option<&str> {
        self.descriptor.credit_source.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn projectile(&self) -> &postretro_foundation::ProjectileDescriptor {
        self.descriptor
            .projectile
            .as_ref()
            .expect("resolved projectile weapon")
    }

    pub(crate) fn descriptor(&self) -> &Arc<postretro_foundation::WeaponDescriptor> {
        &self.descriptor
    }
}

pub(super) fn resolve_projectile_attacks(
    graph: &BehaviorGraphDescriptor,
    descriptors: &[EntityTypeDescriptor],
    warned: &mut HashSet<String>,
) -> HashMap<String, ResolvedProjectileAttack> {
    // Several named graph attacks may reference one physical weapon. Share
    // its retained descriptor identity so controller sync sees replacement
    // only when the descriptor generation changes, never when the alias does.
    let mut weapons = HashMap::<&str, Arc<postretro_foundation::WeaponDescriptor>>::new();
    graph
        .attacks
        .iter()
        .filter_map(|(attack_name, attack)| {
            let weapon_name = attack.weapon.as_deref()?;
            let resolved = crate::scripting::builtins::data_archetype::find_descriptor(
                descriptors,
                weapon_name,
            )
            .and_then(|descriptor| descriptor.weapon.as_ref())
            .filter(|weapon| weapon.resolution == ResolutionMode::Projectile)
            .and_then(|weapon| {
                weapon.projectile.as_ref()?;
                let descriptor = weapons.entry(weapon_name)
                    .or_insert_with(|| Arc::new(weapon.clone()));
                Some(ResolvedProjectileAttack {
                    canonical_weapon_name: weapon_name.to_string(),
                    descriptor: Arc::clone(descriptor),
                })
            });

            match resolved {
                Some(resolved) => Some((attack_name.clone(), resolved)),
                None => {
                    let warning_key = format!("brain-attack-weapon:{attack_name}:{weapon_name}");
                    if warned.insert(warning_key) {
                        log::warn!(
                            "[AI] behavior attack `{attack_name}` references weapon `{weapon_name}` \
                             that is missing, has no weapon descriptor, or is not a projectile weapon; \
                             attack disabled"
                        );
                    }
                    None
                }
            }
        })
        .collect()
}
