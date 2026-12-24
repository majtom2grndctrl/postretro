// The load warning for an NPC's reload speed, which nothing reads.
// See: context/lib/entity_model.md §Components

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::data_descriptors::descriptor_label;

/// Warn once for each NPC descriptor that authors `weaponSpeed.reload`: an NPC
/// never reloads. A descriptor with `movement` is a player, whatever else it
/// declares. Call it once per committed load, on the snapshot that load
/// installs; the parsers run more often than that.
pub(super) fn warn_unused_reload_speeds(entities: &[EntityTypeDescriptor]) {
    for descriptor in entities {
        let npc = descriptor.behavior.is_some() && descriptor.movement.is_none();
        let authored = descriptor
            .weapon_speed
            .as_ref()
            .is_some_and(|speed| speed.reload.is_some());
        if npc && authored {
            log::warn!(
                "[Scripting] {}: `components.weaponSpeed.reload` has no effect; an NPC never reloads",
                descriptor_label(descriptor.canonical_name.as_deref())
            );
        }
    }
}
