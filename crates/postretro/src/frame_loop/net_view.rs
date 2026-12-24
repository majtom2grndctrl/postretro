// What render prep reads from the net endpoint, by role.
// See: context/lib/networking.md

use postretro_entities::{DataRegistry, EntityId, EntityRegistry};

use crate::netcode;
use crate::viewmodel::asset::{DrawnViewmodel, client_viewmodel, host_viewmodel};

/// The server tick a billboard's replicated timing presents against. A client
/// estimates it from the clock at the call.
pub(super) fn presentation_tick(net_endpoint: Option<&netcode::NetEndpoint>) -> f64 {
    match net_endpoint {
        Some(netcode::NetEndpoint::Host { tick, .. }) => f64::from(*tick),
        Some(netcode::NetEndpoint::Client {
            time_sync,
            replication,
            ..
        }) => time_sync
            .estimated_server_tick()
            .unwrap_or_else(|| replication.latest_server_tick().map_or(0.0, f64::from)),
        None => 0.0,
    }
}

/// The first-person model the local pawn holds, and where its role reads it.
pub(super) fn local_viewmodel<'a>(
    net_endpoint: Option<&netcode::NetEndpoint>,
    registry: &EntityRegistry,
    local_pawn: EntityId,
    descriptors: &'a DataRegistry,
) -> Option<DrawnViewmodel<'a>> {
    match net_endpoint {
        Some(netcode::NetEndpoint::Client {
            replication,
            tuning,
            ..
        }) => client_viewmodel(
            registry,
            local_pawn,
            &descriptors.entities,
            tuning.as_deref(),
            replication.local_active_weapon_archetype(),
        ),
        _ => host_viewmodel(registry, local_pawn, descriptors),
    }
}
