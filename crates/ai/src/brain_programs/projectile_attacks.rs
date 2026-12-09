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
    /// The attack's mode, an index into the weapon's modes; `None` without modes.
    mode: Option<u8>,
}

impl ResolvedProjectileAttack {
    pub(crate) fn canonical_weapon_name(&self) -> &str {
        &self.canonical_weapon_name
    }

    /// The attack's mode, the one its starts apply.
    pub(crate) fn mode(&self) -> Option<u8> {
        self.mode
    }

    fn mode_descriptor(&self) -> Option<&postretro_foundation::AttackModeDescriptor> {
        self.mode
            .and_then(|index| self.descriptor.modes.get(usize::from(index)))
    }

    /// The weapon's range scaled by the attack's mode, as its shots fly.
    pub(crate) fn range(&self) -> f32 {
        self.descriptor.range
            * self
                .mode_descriptor()
                .and_then(|mode| mode.range_scale)
                .unwrap_or(1.0)
    }

    #[cfg(test)]
    pub(crate) fn damage(&self) -> f32 {
        self.descriptor.damage
    }

    /// Recovery of the primary action the attack's mode runs.
    pub(crate) fn cooldown_ms(&self) -> f32 {
        self.mode_descriptor()
            .and_then(|mode| mode.primary.as_ref())
            .unwrap_or(&self.descriptor.primary)
            .recovery_ms
    }

    #[cfg(test)]
    pub(crate) fn credit_source(&self) -> Option<&str> {
        self.descriptor.credit_source.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn projectile(&self) -> &postretro_foundation::ProjectileDescriptor {
        self.mode_descriptor()
            .and_then(|mode| mode.projectile.as_ref())
            .or(self.descriptor.projectile.as_ref())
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
            .and_then(|weapon| {
                // The attack fires its mode, else the weapon's default.
                // stat-seam: descriptor read, resolving that mode over the bases.
                let mode = match attack.mode.as_deref() {
                    Some(name) => Some(weapon.mode_index(name)?),
                    None => weapon.default_mode_index(),
                };
                let listed = mode.and_then(|index| weapon.modes.get(usize::from(index)));
                let resolution =
                    listed.map_or(weapon.resolution, |mode| mode.resolution_over(weapon.resolution));
                if resolution != ResolutionMode::Projectile {
                    return None;
                }
                listed
                    .and_then(|mode| mode.projectile.as_ref())
                    .or(weapon.projectile.as_ref())?;
                let descriptor = weapons
                    .entry(weapon_name)
                    .or_insert_with(|| Arc::new(weapon.clone()));
                Some(ResolvedProjectileAttack {
                    canonical_weapon_name: weapon_name.to_string(),
                    descriptor: Arc::clone(descriptor),
                    mode,
                })
            });

            match resolved {
                Some(resolved) => Some((attack_name.clone(), resolved)),
                None => {
                    let warning_key = format!("brain-attack-weapon:{attack_name}:{weapon_name}");
                    if warned.insert(warning_key) {
                        log::warn!(
                            "[AI] behavior attack `{attack_name}` references weapon `{weapon_name}` \
                             that is missing, has no weapon descriptor, does not list its mode, or does not fire \
                             projectiles in that mode; \
                             attack disabled"
                        );
                    }
                    None
                }
            }
        })
        .collect()
}
