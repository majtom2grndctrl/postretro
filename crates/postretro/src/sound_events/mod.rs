// Gameplay sound events on the app drain: turns host-local emissions into
// anchored sound requests after the tick loop, and answers where each anchor
// is each frame. The sim supplies emitter identity only.
// See: context/lib/audio.md §4

mod anchors;
mod client_overheat;
mod client_reload;
mod descriptors;
mod movers;

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityRegistry};

pub(crate) use anchors::{AnchorScene, entity_from_key, entity_key, listener_attached_key};
pub(crate) use client_overheat::ClientOverheatEdges;
#[cfg(test)]
pub(crate) use client_overheat::{ClientOverheatEdge, OverheatReading, ProjectedHeatWeapon};
pub(crate) use client_reload::{ClientReloadEdges, ReloadReading};
#[cfg(test)]
pub(crate) use client_reload::{ProjectedWeapon, ReloadSample};
pub(crate) use descriptors::{
    DescriptorSoundTable, LocalFluids, ai_sounds, frozen_sound, is_reload_cue, movement_sound,
    warn_unknown_sound_keys, weapon_emission_addresses, weapon_emission_sound, weapon_sound,
};
pub(crate) use movers::{MoverEdge, resolve_mover_edges};

mod teleporters;
pub(crate) use teleporters::{arrival_sound, observed_arrival_sounds};

/// The weapon the local pawn holds in `slot`, the slot a replicated host sample
/// names, beside the inventory that says whether it is the one in hand. A firing
/// slot, so the quick-melee one names that weapon.
pub(crate) fn local_weapon_in_slot(
    registry: &EntityRegistry,
    slot: usize,
) -> Option<(&Inventory, EntityId, &WeaponComponent)> {
    let pawn = registry.local_player_movement_pawn()?;
    let inventory = registry.get_component::<Inventory>(pawn).ok()?;
    let weapon = inventory.weapon_at(slot)?;
    let component = registry.get_component::<WeaponComponent>(weapon).ok()?;
    Some((inventory, weapon, component))
}
