// The host seat's own view of its clients' weapons: recorded each fixed tick and
// drawn on the pawn's delayed tick, as a client draws them.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use std::collections::HashMap;

use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor};

use super::{PawnWeaponTimeline, PresentedPawnWeapon};
use crate::command_queue::{MovementOwners, active_wieldable_for_pawn};
use crate::replication::ReplicableSet;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::weapon_action_records::active_weapon_mode;
use crate::weapon_mounts::{pawn_wielder_class, weapon_archetype};

/// Every client's pawn on the host seat. The host's own pawn is drawn live and has
/// no entry.
#[derive(Debug, Default)]
pub struct HostPawnWeapons(HashMap<EntityId, PawnWeaponTimeline>);

impl HostPawnWeapons {
    /// The clients' pawns as the last [`host_present_pawn_weapons`] left them.
    pub fn presented<'a>(
        &'a self,
        registry: &'a EntityRegistry,
    ) -> impl Iterator<Item = PresentedPawnWeapon<'a>> {
        self.0
            .iter()
            .filter(|(pawn, _)| registry.exists(**pawn))
            .map(|(&pawn, timeline)| PresentedPawnWeapon {
                pawn,
                class: pawn_wielder_class(registry, pawn),
                own: false,
                timeline,
            })
    }

    /// Whether `pawn`'s weapon is drawn from here.
    pub(crate) fn follows(&self, pawn: EntityId) -> bool {
        self.0.contains_key(&pawn)
    }
}

/// Record what each client's pawn holds and does at the end of the running tick.
/// Call once per fixed tick, right after [`crate::host_record_weapon_actions`],
/// whose values it takes. A pawn that lost its owner is forgotten. Allocates only
/// for a new pawn and a weapon newly in hand.
pub fn host_record_pawn_weapons(
    registry: &EntityRegistry,
    owners: &MovementOwners,
    replicable: &ReplicableSet,
    weapons: &mut HostPawnWeapons,
    in_tick_counter: u32,
) {
    let stamp = crate::stamp_of_running_tick(in_tick_counter);
    weapons.0.retain(|pawn, _| owners.owner_of(*pawn).is_some());
    for (pawn, _) in owners.iter() {
        weapons.0.entry(pawn).or_default().observe(
            stamp,
            stamp.wrapping_sub(1),
            weapon_archetype(registry, active_wieldable_for_pawn(registry, pawn)),
            active_weapon_mode(registry, pawn),
            replicable.weapon_action(pawn),
        );
    }
}

/// Move every client's pawn to the tick the host seat draws it at this frame, and
/// mount what it then holds. `current_tick` is the counter after the frame's fixed
/// ticks, as [`crate::host_present_client_pawns`] takes it. Nothing here is read by
/// authority or serialized, so it runs before the frame's sounds are gathered.
#[allow(clippy::too_many_arguments)]
pub fn host_present_pawn_weapons(
    registry: &mut EntityRegistry,
    weapons: &mut HostPawnWeapons,
    descriptors: &[EntityTypeDescriptor],
    hit_zone_store: &HitZoneStore,
    mesh_clip_tables: &MeshClipTables,
    current_tick: u32,
    alpha: f32,
) {
    let tick = crate::stamp_of_host_presented_tick(crate::host_presented_client_pawn_tick(
        current_tick,
        alpha,
    ));
    for (&pawn, timeline) in &mut weapons.0 {
        if !timeline.present(Some(tick)) {
            continue;
        }
        let class = pawn_wielder_class(registry, pawn).to_owned();
        PresentedPawnWeapon {
            pawn,
            class: &class,
            own: false,
            timeline,
        }
        .mount(registry, descriptors, hit_zone_store, mesh_clip_tables);
    }
}
