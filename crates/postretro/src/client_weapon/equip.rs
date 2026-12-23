// The connected client's equip tick: its predicted lower, raise and repoint, at
// the speed the host evaluated for its pawn.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)

use std::cell::RefCell;
use std::rc::Rc;

use postretro_entities::{EntityId, EntityRegistry};

use crate::{netcode, sim};

/// Advance the local pawn's equip machine one fixed tick. A switch `command`
/// begins or re-targets latches the speed `endpoint`'s installed payload names
/// now. Returns that switch, which the caller declares, and the pawn a
/// completed lower repointed.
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
) -> (Option<sim::AcceptedSwitch>, Option<EntityId>) {
    let switch_speed = endpoint.map_or(
        postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
        netcode::NetEndpoint::client_weapon_switch_speed,
    );
    sim::simulate_client_wieldable_tick(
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
    )
}
