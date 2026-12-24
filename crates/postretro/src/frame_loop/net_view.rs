// What render prep reads from the net endpoint, by role.
// See: context/lib/networking.md

use crate::netcode;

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
