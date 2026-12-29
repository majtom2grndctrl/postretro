// The connected client's equip tick: its predicted lower, raise and repoint, at
// the speed the host evaluated for its pawn.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)

use std::cell::RefCell;
use std::rc::Rc;

use postretro_entities::{EntityId, EntityRegistry};

use crate::{netcode, sim};

/// What the equip pass did to the weapon in hand on one tick.
#[derive(Clone, Copy, Default)]
pub(crate) struct EquipTick {
    /// The switch it accepted, to declare to the host.
    pub accepted_switch: Option<sim::AcceptedSwitch>,
    /// The pawn whose hand it moved to the next weapon.
    pub repointed: Option<EntityId>,
}

impl EquipTick {
    /// Whether the weapon in hand as the tick began was put away on it. By now the
    /// next one may be up, so its state no longer says so.
    pub fn hand_lowers(&self) -> bool {
        self.accepted_switch.is_some() || self.repointed.is_some()
    }
}

/// Advance the local pawn's equip machine one fixed tick. A switch `command`
/// begins or re-targets latches the speed `endpoint`'s installed payload names
/// now.
#[allow(clippy::too_many_arguments)]
pub(crate) fn client_equip_tick(
    registry: &Rc<RefCell<EntityRegistry>>,
    collision: &crate::collision::CollisionWorld,
    hit_zones: &postretro_sim::scripting_systems::hit_zones::HitZoneStore,
    endpoint: Option<&netcode::NetEndpoint>,
    pawn: Option<EntityId>,
    mod_block_during_reload: bool,
    command: &sim::SimCommand,
    anim_time: f64,
    tick_dt: f32,
) -> EquipTick {
    let switch_speed = endpoint.map_or(
        postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
        netcode::NetEndpoint::client_weapon_switch_speed,
    );
    let (accepted_switch, repointed) = sim::simulate_client_wieldable_tick(
        registry.clone(),
        collision,
        hit_zones,
        pawn,
        mod_block_during_reload,
        command.select_slot,
        command.fire_button,
        command.reload,
        anim_time,
        tick_dt,
        switch_speed,
    );
    EquipTick {
        accepted_switch,
        repointed,
    }
}
