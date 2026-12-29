// The strike timing table: every weapon's strikes, which a host's players run
// on, and every NPC attack's. The run dump prints it.
// See: context/lib/entity_model.md §Components (Weapon activations)

mod release;
#[cfg(any(test, feature = "test-support"))]
pub mod test_models;
#[cfg(test)]
mod tests;
mod warnings;

use postretro_entities::ScriptCtx;
use postretro_foundation::{
    HIT_EVENT, StrikeClip, StrikeTimings, WeaponDescriptor, built_in_weapon_name,
};

use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};

/// Resolve the strikes of every active weapon and attack and install the table,
/// replacing any earlier one. `models` holds the running level's clips; without
/// it none resolves and nothing is judged. A running swing whose strike changed
/// is cut.
pub fn install_strike_timings(ctx: &ScriptCtx, models: Option<&HitZoneStore>) {
    let mut table = StrikeTimings::default();
    let registry = ctx.data_registry.borrow();
    let entities = &registry.entities;
    for descriptor in entities {
        let Some(name) = &descriptor.canonical_name else {
            continue;
        };
        if let Some(weapon) = &descriptor.weapon {
            let viewmodel = viewmodel(weapon, models);
            table.add_weapon(name, weapon, &|clip| strike_clip(viewmodel?, clip));
        }
        for (attack_name, attack) in descriptor.behavior.iter().flat_map(|graph| &graph.attacks) {
            let own = attack.built_in_weapon();
            // A weapon it carries has its rows under its own name.
            let carried = attack.weapon.as_deref().and_then(|carried| {
                let declared = entities
                    .iter()
                    .find(|entity| entity.canonical_name.as_deref() == Some(carried));
                declared?.weapon.as_ref()
            });
            let Some(swung) = own.as_ref().or(carried) else {
                continue;
            };
            let moments = models.map_or_else(Vec::new, |models| {
                release::moments_of_attack(descriptor, attack_name, models)
            });
            let owner = built_in_weapon_name(name, attack_name);
            if let Some(models) = models
                && let Some(swing) = swung.resolve_melee_attack_mode(attack.mode.as_deref())
            {
                warnings::warn_windows_cut(&owner, &swing, &moments, models);
            }
            if let Some(weapon) = &own {
                table.add_attack(&owner, weapon, &moments);
            }
        }
    }
    if let Some(models) = models {
        warnings::warn_clip_problems(&table, models);
    }
    ctx.registry
        .borrow_mut()
        .set_strike_timings(table, ctx.owner_slot_writes_enabled.clone());
}

/// The loaded model `weapon` is seen as. One with no skin plays no clip, so it
/// times nothing either.
fn viewmodel<'a>(
    weapon: &WeaponDescriptor,
    models: Option<&'a HitZoneStore>,
) -> Option<&'a ModelHitZones> {
    // Spelled as the draw reads it.
    let name = weapon.viewmodel.as_deref()?.trim();
    models?.get_by_name(name).filter(|model| model.skinned)
}

fn strike_clip(model: &ModelHitZones, name: &str) -> Option<StrikeClip> {
    let clip = model.clips.iter().find(|clip| clip.name == name)?;
    let hit = clip.events.iter().find(|event| event.name == HIT_EVENT);
    let span = hit.and_then(|hit| Some((hit.time, hit.end?)));
    Some(StrikeClip::from_seconds(clip.duration, span))
}
