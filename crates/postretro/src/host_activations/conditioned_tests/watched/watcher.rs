// A connected client that watches the pawn: its own link, content, render clock and
// cues, through the client's shipped receive and presentation steps.
// See: context/lib/networking.md §Presentation events vs. replicated state

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::host_seat::{FRAME, asked, at_the_pawn, scene};
use super::*;
use crate::netcode::weapon_cues::ObserverWeaponCueDelivery;
use crate::pawn_weapons;
use crate::runtime_movers::KinematicMoverRenderCollector;
use crate::sound_events::ReloadReading;
use crate::weapon_actions::{HostAnswers, HostView};

/// Where a watcher's render clock stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Clock {
    /// Time sync has named no tick yet.
    Unnamed,
    /// This many ticks behind the host.
    Behind(f64),
}

pub(super) struct Watcher {
    pub(super) client_id: u64,
    pub(super) peer: Observer,
    pub(super) actions: WeaponActions,
    pub(super) clock: Clock,
    /// Lose every snapshot datagram while set.
    pub(super) deaf: bool,
    /// Lose every cue while set. They come again once it clears.
    pub(super) cueless: bool,
    /// Present every cue on arrival, as a hit on this client's own pawn does.
    pub(super) cues_at_once: bool,
    /// Know none of the level's movers while set.
    pub(super) doorless: bool,
    /// Every shot cue presented since a test last took them.
    pub(super) cues: Vec<ObserverWeaponCueDelivery>,
    pub(super) log: Log,
    time_sync: netcode::ClientTimeSync,
    pub(super) content: postretro_entities::ScriptCtx,
}

impl Watcher {
    pub(super) fn join(fixture: &mut Fixture, client_id: u64, link: LinkConfig) -> Self {
        let content = postretro_entities::ScriptCtx::new();
        content
            .data_registry
            .borrow_mut()
            .replace_entity_types(fixture.client_descriptors().to_vec());
        let slots = content.slot_table.clone();
        Self {
            client_id,
            peer: Observer::connect(&mut fixture.server, client_id, link, slots),
            actions: WeaponActions::default(),
            clock: Clock::Behind(BEHIND),
            deaf: false,
            cueless: false,
            cues_at_once: false,
            doorless: false,
            cues: Vec::new(),
            log: Log::default(),
            time_sync: netcode::ClientTimeSync::with_virtual_clock(Arc::new(AtomicU64::new(0))),
            content,
        }
    }

    /// Carry a tick's packets, apply its snapshots and hold its cues.
    pub(super) fn receive(&mut self, fixture: &mut Fixture) {
        if self.deaf {
            // The reliable cues come again; a snapshot does not.
            fixture.server.packets_to_send(self.client_id);
        }
        fixture.exchange_with(self.client_id, &mut self.peer);
        netcode::client_drive_time_sync(&mut self.peer.client, &mut self.time_sync, fixture.tick);
        if !self.cueless {
            let cues = self.time_sync.drain_weapon_cues();
            self.peer.replication.hold_observer_weapon_cues(cues);
        }
    }

    /// Leave the level, as a client does before the host's next one installs.
    pub(super) fn unload_level(&mut self, fixture: &Fixture) {
        let addr = fixture.server.local_addr()[0];
        let role = netcode::NetRole::Connect { addr };
        let mut endpoint = netcode::NetEndpoint::from_role(&role, None)
            .unwrap()
            .unwrap();
        let peer = &mut self.peer;
        // The endpoint owns the reset, so it borrows this client's state for it.
        let mut swap = |endpoint: &mut netcode::NetEndpoint| {
            let netcode::NetEndpoint::Client {
                client,
                replication,
                ..
            } = endpoint
            else {
                unreachable!("a connecting role makes a client")
            };
            std::mem::swap(client.as_mut(), &mut peer.client);
            std::mem::swap(replication.as_mut(), &mut peer.replication);
        };
        swap(&mut endpoint);
        endpoint.reset_level_scoped_client_state(&mut peer.registry);
        swap(&mut endpoint);
        self.peer.registry.clear_for_level_unload();
        self.actions.clear_level();
    }

    /// The pawn's copy here, once a snapshot brought it.
    pub(super) fn pawn(&self, fixture: &Fixture) -> Option<EntityId> {
        let network = wire::NetworkId(fixture.pawn_network());
        let mut entities = self.peer.replication.entity_network_ids().into_iter();
        entities.find_map(|(entity, id)| (id == network).then_some(entity))
    }

    /// One frame, the host's last tick being `now`.
    pub(super) fn draw(&mut self, fixture: &Fixture, now: u32) {
        let content = self.content.data_registry.borrow();
        let (models, tables) = (&fixture.zones, Default::default());
        let Observer {
            registry,
            replication,
            state,
            ..
        } = &mut self.peer;
        let render = match self.clock {
            Clock::Unnamed => None,
            Clock::Behind(ticks) => Some(f64::from(now) - ticks),
        };
        if let Some(tick) = render {
            netcode::client_sample_interpolation_at(registry, replication, tick, 0.0, 1.0);
        }
        let entities = &content.entities;
        netcode::client_present_pawn_weapons(
            registry,
            replication,
            state,
            entities,
            models,
            &tables,
        );

        let mut cues = Vec::new();
        let cue_clock = render.filter(|_| !self.cues_at_once);
        replication.release_observer_weapon_cues(registry, cue_clock, &mut cues);
        let (mut sounds, mut shown) = (Vec::new(), Vec::new());
        for cue in cues {
            let delivery = netcode::weapon_cues::materialize_observer_weapon_cue(
                cue,
                replication,
                registry,
                entities,
            );
            let Some(delivery) = delivery else { continue };
            if let Some(shooter) = pawn_weapons::observed_shooter(&delivery) {
                self.actions.hear_shot(shooter, delivery.tick);
            }
            sounds.extend(delivery.sound.clone());
            shown.push(delivery);
        }
        let doors = fixture.doors.colliders.as_slice();
        netcode::weapon_cues::spawn_observer_impact_bursts(
            registry,
            &shown,
            replication,
            &netcode::weapon_cues::ObserverScene {
                level: &fixture.world,
                movers: if self.doorless { &[] } else { doors },
                poses: &fixture.doors.poses,
                render_server_tick: render,
                tick_dt: DT,
            },
        );
        self.cues.extend(shown);
        let peers = replication.presented_pawn_weapons();
        self.actions.advance_peers(peers, &content, models, DT);
        // It has no pawn of its own, as one that has yet to spawn.
        let (accepts, switches, starts) = Default::default();
        let host = HostView {
            own: replication.presented_own_weapon(),
            reading: ReloadReading::Absent,
            answers: HostAnswers {
                accepts: &accepts,
                switches: &switches,
                starts: &starts,
            },
        };
        let seat = crate::followed_player_pawn(registry);
        self.actions
            .present_view(registry, &content, models, seat, Some(host), FRAME);
        sounds.extend(at_the_pawn(pawn_weapons::body_sounds(
            &mut self.actions,
            &mut scene(registry, &mut KinematicMoverRenderCollector::new()),
        )));
        sounds.extend(asked(self.actions.view_sounds()));
        let raised = asked(self.actions.view_emits());
        self.actions
            .present(registry, &content, models, seat, true, FRAME);

        if let Some(pawn) = self.pawn(fixture) {
            let mut peers = self.peer.replication.presented_pawn_weapons();
            if let Some(shown) = peers.find(|presented| presented.pawn == pawn) {
                let tick = shown.timeline.tick();
                let drawn = Drawn::read(&self.peer.registry, pawn, tick, sounds, raised);
                self.log.push(drawn);
            }
        }
    }
}
