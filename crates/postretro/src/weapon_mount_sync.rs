// The weapon in a pawn's hands on its third-person body, for a host that sees
// the pawn's inventory: single play, and a capture run.
// See: context/lib/networking.md §Weapon placement is content

use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor};

use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;

/// Mounts each of `pawns`' active weapon on its body and binds what changed. A
/// pawn already carrying it, or with no body, is left alone.
pub(crate) fn mount_held_weapons(
    registry: &mut EntityRegistry,
    pawns: &[EntityId],
    descriptors: &[EntityTypeDescriptor],
    clip_tables: &MeshClipTables,
    hit_zone_store: &HitZoneStore,
) {
    for &pawn in pawns {
        if crate::netcode::synchronize_weapon_attachment_for_pawn(
            registry,
            pawn,
            descriptors,
            hit_zone_store,
        ) {
            crate::resolve_mesh_entity_bindings_for_entities(
                registry,
                clip_tables,
                hit_zone_store,
                [pawn],
            );
        }
    }
}
