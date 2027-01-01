// Which of the host's heat and ammo samples describe the weapon now in a slot.
// See: context/lib/networking.md

use postretro_entities::components::inventory::{Inventory, WIELDABLE_SLOT_CAPACITY};
use postretro_entities::{EntityId, EntityRegistry};
use postretro_sim::weapon::{ReplicatedWeaponProjection, SlotSample};

type Sample<T> = Option<SlotSample<T>>;

/// The samples a heat reading takes, and those an ammo reading does.
type HeatSamples = (Sample<Option<f32>>, Sample<Option<f32>>, Sample<bool>);
type AmmoSamples = (
    Sample<Option<f32>>,
    Sample<Option<f32>>,
    Sample<Option<f32>>,
);

/// On a connected client, the weapons its pawn's slots last held.
///
/// The host's samples name a slot, not a weapon, and nothing orders them against
/// the tuning that replaces the weapon there. The ones held when a weapon takes
/// another's slot are taken for the other's, until the host sends any that
/// differ. That is a limit: where the new weapon's own land before its tuning,
/// its glow shows rest until they change.
#[derive(Clone, Debug)]
pub(super) struct SlotSamples([Slot; WIELDABLE_SLOT_CAPACITY]);

impl Default for SlotSamples {
    fn default() -> Self {
        Self([Slot::default(); WIELDABLE_SLOT_CAPACITY])
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// The last weapon seen here. An empty slot keeps it, so one that fills a
    /// slot another left is a replacement too.
    weapon: Option<EntityId>,
    /// The samples held when `weapon` replaced another, while they stand.
    outdated_heat: Option<HeatSamples>,
    outdated_ammo: Option<AmmoSamples>,
}

impl SlotSamples {
    /// Take from `host` the samples of a weapon that has left its slot.
    pub(super) fn drop_outdated(
        &mut self,
        registry: &EntityRegistry,
        host: &mut ReplicatedWeaponProjection,
    ) {
        let Some(inventory) = registry
            .local_player_movement_pawn()
            .and_then(|pawn| registry.get_component::<Inventory>(pawn).ok())
        else {
            return;
        };
        let held = *host;
        let heat = (held.heat, held.overheat_at, held.overheated);
        let ammo = (held.magazine, held.reserve, held.reserve_max);
        for (index, (slot, weapon)) in self.0.iter_mut().zip(inventory.wieldables).enumerate() {
            if weapon.is_some() && weapon != slot.weapon {
                if slot.weapon.is_some() {
                    slot.outdated_heat = Some(heat);
                    slot.outdated_ammo = Some(ammo);
                }
                slot.weapon = weapon;
            }
            slot.outdated_heat = slot.outdated_heat.filter(|outdated| *outdated == heat);
            slot.outdated_ammo = slot.outdated_ammo.filter(|outdated| *outdated == ammo);
            if slot.outdated_heat.is_some() {
                drop_of(index, &mut host.heat);
                drop_of(index, &mut host.overheat_at);
                drop_of(index, &mut host.overheated);
            }
            if slot.outdated_ammo.is_some() {
                drop_of(index, &mut host.magazine);
                drop_of(index, &mut host.reserve);
                drop_of(index, &mut host.reserve_max);
            }
        }
    }
}

/// Forget `sample` if it describes `slot`.
fn drop_of<T>(slot: usize, sample: &mut Sample<T>) {
    if sample.as_ref().is_some_and(|sample| sample.slot == slot) {
        *sample = None;
    }
}

#[cfg(test)]
#[path = "slot_samples_tests.rs"]
mod tests;
