// Per-shot observer weapon cue publication, delivery, and observer impact bursts.
// See: context/lib/networking.md §Combat authority · context/lib/audio.md §4
use crate::{App, netcode};

impl App {
    /// Burst this frame's received impact cues, once per contact. Only a
    /// connected client receives cues; the host and single player burst from
    /// their own simulation and HIT ingestion, so this route never doubles them.
    pub(crate) fn spawn_observer_impact_bursts(
        &self,
        registry: &mut postretro_entities::EntityRegistry,
    ) {
        if self.is_connected_client() {
            netcode::weapon_cues::spawn_observer_impact_bursts(
                registry,
                &self.observer_weapon_cues,
            );
        }
    }

    /// Publish this fixed tick's observer cues before producer ownership or
    /// identity can retire, stamped from the host's in-tick counter.
    pub(crate) fn publish_observer_weapon_cues(&mut self, events: &postretro_sim::sim::TickEvents) {
        let Some(netcode::NetEndpoint::Host {
            server,
            allocator,
            owners,
            projectile_presentations,
            tick,
            ..
        }) = self.session.as_mut().and_then(|s| s.net_endpoint.as_mut())
        else {
            return;
        };
        netcode::weapon_cues::publish_host_tick_cues(
            server,
            allocator,
            owners,
            projectile_presentations,
            *tick,
            events,
        );
    }
}
