// Load checks on NPC attacks that swing a strike, for what only the whole
// mod's descriptors answer.
// See: context/lib/entity_model.md §7c (Stances and attacks)

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::data_descriptors::descriptor_label;
use postretro_foundation::{ActivationStepDescriptor, StrikeDescriptor, WeaponDescriptor};

use super::equipment_checks::{DescriptorTable, weapon};

/// A weapon attack may name `queueRange` only when its weapon swings, and at
/// least at the reach it swings to. A weapon that does not resolve is reported
/// where its attack is.
pub(super) fn check_queue_ranges(
    entities: &[EntityTypeDescriptor],
    table: &DescriptorTable<'_>,
) -> Result<(), String> {
    for descriptor in entities {
        let attacks = descriptor.behavior.iter().flat_map(|graph| &graph.attacks);
        for (name, attack) in attacks {
            let (Some(queue_range), Some(weapon_name)) = (attack.queue_range, &attack.weapon)
            else {
                continue;
            };
            let Some(weapon) = weapon(table, weapon_name) else {
                continue;
            };
            let path = format!(
                "{}: `components.behavior.attacks.{name}.queueRange`",
                descriptor_label(descriptor.canonical_name.as_deref())
            );
            match weapon.resolve_melee_attack_mode(attack.mode.as_deref()) {
                None if weapon.attacks_for_npc(attack.mode.as_deref()) => {
                    return Err(format!(
                        "{path} must be omitted: weapon `{weapon_name}` is not melee, and an attack that shoots fires from its standoff"
                    ));
                }
                Some(swing) if queue_range < swing.reach => {
                    return Err(format!(
                        "{path} must be at least the {} m that weapon `{weapon_name}` reaches, got {queue_range}",
                        swing.reach
                    ));
                }
                None | Some(_) => {}
            }
        }
    }
    Ok(())
}

/// Warn once for each field an attack's strike authors that only a weapon's
/// swing reads, unless some weapon lists that strike and so reads it. Call it
/// once per committed load, on the snapshot that load installs.
pub(super) fn warn_unread_strike_fields(entities: &[EntityTypeDescriptor]) {
    let mut warned: Vec<&StrikeDescriptor> = Vec::new();
    for descriptor in entities {
        for (name, attack) in descriptor.behavior.iter().flat_map(|graph| &graph.attacks) {
            let Some(strike) = attack.strike.as_deref() else {
                continue;
            };
            if strike.weapon_only_fields().next().is_none() || warned.contains(&strike) {
                continue;
            }
            let listed = entities
                .iter()
                .filter_map(|descriptor| descriptor.weapon.as_ref())
                .any(|weapon| lists(weapon, strike));
            if listed {
                continue;
            }
            warned.push(strike);
            for field in strike.weapon_only_fields() {
                log::warn!(
                    "[Scripting] {}: attack `{name}`: strike `{}` authors `{field}`, which no weapon that lists it reads; an attack's `release` animates its swing and the graph chains its attacks",
                    descriptor_label(descriptor.canonical_name.as_deref()),
                    strike.name
                );
            }
        }
    }
}

fn lists(weapon: &WeaponDescriptor, strike: &StrikeDescriptor) -> bool {
    let own = std::iter::once(&weapon.primary).chain(&weapon.secondary);
    let modes = weapon
        .modes
        .iter()
        .flat_map(|mode| mode.primary.iter().chain(&mode.secondary));
    own.chain(modes)
        .flat_map(|action| &action.steps)
        .any(|step| matches!(step, ActivationStepDescriptor::Strike(listed) if **listed == *strike))
}
