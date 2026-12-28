// Observer weapon cues in the frame: the host's per-tick publish, the client's
// release of due held cues, and observer impact bursts.
// See: context/lib/networking.md §Presentation events vs. replicated state ·
// context/lib/audio.md §4
use crate::{App, netcode};

impl App {
    /// Present this frame's due observer cues: held since arrival until the
    /// render tick reached their host tick, then materialized here, after
    /// remote sampling, so each anchor resolves on its presentation frame.
    /// See: context/lib/networking.md §Presentation events vs. replicated state.
    pub(crate) fn release_observer_weapon_cues(&mut self) {
        let render_server_tick = self.remote_player_presentation.render_server_tick;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let registry = session.scripting.script_ctx.registry.clone();
        let Some(netcode::NetEndpoint::Client { replication, .. }) = session.net_endpoint.as_mut()
        else {
            return;
        };
        let mut released = Vec::new();
        {
            let mut registry = registry.borrow_mut();
            replication.release_observer_weapon_cues(
                &mut registry,
                render_server_tick,
                &mut released,
            );
            // Projectiles that reached their drawn end with a contact flash
            // there, once, on that frame (matched cue or contact tombstone).
            netcode::spawn_projectile_contact_flashes(
                &mut registry,
                &session.scripting.script_ctx.data_registry.borrow().entities,
                replication,
            );
        }
        if released.is_empty() {
            return;
        }
        let mut registry = registry.borrow_mut();
        let data_registry = session.scripting.script_ctx.data_registry.borrow();
        self.observer_weapon_cues
            .extend(released.into_iter().filter_map(|cue| {
                netcode::weapon_cues::materialize_observer_weapon_cue(
                    cue,
                    replication,
                    &mut registry,
                    &data_registry.entities,
                )
            }));
        for cue in &self.observer_weapon_cues {
            if let Some(pawn) = crate::pawn_weapons::observed_shooter(cue) {
                self.presentation.weapon_actions.hear_shot(pawn, cue.tick);
            }
        }
    }

    /// Burst the impact cues presenting this frame, once per contact. Only a
    /// connected client receives cues; the host and single player burst from
    /// their own simulation and HIT ingestion, so this route never doubles them.
    pub(crate) fn spawn_observer_impact_bursts(
        &mut self,
        registry: &mut postretro_entities::EntityRegistry,
        tick_dt: f32,
    ) {
        let Some(netcode::NetEndpoint::Client { replication, .. }) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        netcode::weapon_cues::spawn_observer_impact_bursts(
            registry,
            &self.observer_weapon_cues,
            replication,
            &netcode::weapon_cues::ObserverScene {
                level: &self.collision_world,
                movers: &self.kinematic_mover_colliders,
                poses: &self.kinematic_mover_tick_states,
                render_server_tick: self.remote_player_presentation.render_server_tick,
                tick_dt,
            },
        );
    }

    /// Publish this fixed tick's observer cues before producer ownership or
    /// identity can retire, stamped from the host's in-tick counter. The host's own
    /// seat holds its clients' shots under that stamp, for the clip each plays.
    pub(crate) fn publish_observer_weapon_cues(&mut self, events: &postretro_sim::sim::TickEvents) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(netcode::NetEndpoint::Host {
            server,
            allocator,
            owners,
            projectile_presentations,
            tick,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            return;
        };
        crate::pawn_weapons::hold_client_shots(
            &mut self.presentation.weapon_actions,
            owners,
            *tick,
            &events.weapon,
        );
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
