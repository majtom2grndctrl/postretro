// Players' weapons in the frame: other players' and a connected client's own on their
// drawn bodies, with the sounds those make, and the local player's in the view.
// See: context/lib/entity_model.md §7b · context/lib/audio.md §4 ·
// context/lib/networking.md §Host-side remote-pawn presentation
use postretro_audio::SoundRequest;
use postretro_entities::{DataRegistry, Emitter, EntityId, EntityRegistry, WeaponEmission};
use postretro_foundation::ActivatedWeapon;

use crate::netcode::weapon_cues::{ObserverWeaponCueDelivery, WeaponCueKind};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::{AcceptedSwitch, TickEvents};
use crate::sound_events::{self, AnchorScene, ReloadReading};
use crate::viewmodel::motion::FrameClock;
use crate::weapon_actions::{HostAnswers, HostView, PredictedTick, TickOutcome, WeaponActions};
use crate::{App, followed_player_pawn, netcode};

impl App {
    /// Resolve every weapon's view clips and the body clips every player class starts
    /// with, warning once a level about each one its models cannot play, and about what
    /// each class's first-person arms lack. Runs beside
    /// [`Session::refresh_descriptor_sounds`](crate::session::Session::refresh_descriptor_sounds),
    /// after the level's models are bound.
    pub(crate) fn check_weapon_clips(&mut self) {
        if let Some(session) = self.session.as_ref() {
            self.presentation.weapon_actions.check_loadouts(
                &session.scripting.script_ctx.data_registry.borrow(),
                &session.hit_zone_store,
            );
        }
    }

    /// Note what the local pawn's weapon did this tick, on a peer that simulates its own.
    pub(crate) fn observe_weapon_tick(&mut self, tick: &TickEvents, tick_dt: f32) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let registry = script_ctx.registry.borrow();
        self.presentation.weapon_actions.observe_tick(
            &registry,
            &script_ctx.data_registry.borrow(),
            &session.hit_zone_store,
            followed_player_pawn(&registry),
            tick_dt,
            TickOutcome::of(tick),
        );
    }

    /// Note what this connected client's tick predicted of its own weapon, for its view
    /// and its own body. `pulls_before` counts the pulls already queued as it began.
    pub(crate) fn observe_predicted_weapon_tick(
        &mut self,
        switch: Option<AcceptedSwitch>,
        declaration: Option<u32>,
        pulls_before: usize,
        tick_dt: f32,
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let registry = script_ctx.registry.borrow();
        self.presentation.weapon_actions.observe_predicted_tick(
            &registry,
            &script_ctx.data_registry.borrow(),
            &session.hit_zone_store,
            registry.local_player_movement_pawn(),
            tick_dt,
            PredictedTick {
                switch,
                declaration,
                pulls: self
                    .client_weapon
                    .due
                    .get(pulls_before..)
                    .unwrap_or_default(),
                quick_start: self.client_weapon.quick_start,
            },
        );
    }

    /// Move the first-person weapon to this frame. Runs once a frame, after its ticks
    /// and [`present_body_weapons`](Self::present_body_weapons), whose step a client's
    /// view reads its reload from.
    pub(crate) fn present_weapon_view(&mut self, clock: FrameClock) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let registry = script_ctx.registry.borrow();
        let endpoint = session.net_endpoint.as_ref();
        let host = match endpoint {
            Some(netcode::NetEndpoint::Client {
                replication,
                time_sync,
                pending_switch_declarations,
                ..
            }) => Some(HostView {
                own: replication.presented_own_weapon(),
                reading: ReloadReading::for_local_pawn(
                    &netcode::client_weapon_projection(endpoint),
                    &registry,
                ),
                answers: HostAnswers {
                    accepts: &time_sync.accepts,
                    switches: pending_switch_declarations,
                    starts: &self.client_weapon.records,
                },
            }),
            _ => None,
        };
        self.presentation.weapon_actions.present_view(
            &registry,
            &script_ctx.data_registry.borrow(),
            &session.hit_zone_store,
            registry.local_player_movement_pawn(),
            host,
            clock,
        );
    }

    /// Put this frame's weapon clips on every drawn body, the local pawn's included.
    pub(crate) fn present_weapon_bodies(&mut self, clock: FrameClock) {
        let connected_client = self.is_connected_client();
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let mut registry = script_ctx.registry.borrow_mut();
        let pawn = followed_player_pawn(&registry);
        self.presentation.weapon_actions.present(
            &mut registry,
            &script_ctx.data_registry.borrow(),
            &session.hit_zone_store,
            pawn,
            connected_client,
            clock,
        );
    }

    /// Draw what every pawn whose weapon another machine runs holds and does, at the
    /// tick this frame presents it at. Runs once a frame, before its sounds are
    /// gathered: after a client's remote sampling, which mounts the weapons, and after
    /// its due cues, whose shots start their clips here. The host seat mounts here as
    /// well.
    pub(crate) fn present_body_weapons(&mut self, alpha: f32, tick_dt: f32) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let script_ctx = &session.scripting.script_ctx;
        let content = script_ctx.data_registry.borrow();
        match session.net_endpoint.as_mut() {
            Some(netcode::NetEndpoint::Host {
                client_pawn_weapons,
                tick,
                ..
            }) => {
                let mut registry = script_ctx.registry.borrow_mut();
                netcode::host_present_pawn_weapons(
                    &mut registry,
                    client_pawn_weapons,
                    &content.entities,
                    &session.hit_zone_store,
                    &session.mesh_clip_tables,
                    *tick,
                    alpha,
                );
                self.presentation.weapon_actions.advance_peers(
                    client_pawn_weapons.presented(&registry),
                    &content,
                    &session.hit_zone_store,
                    tick_dt,
                );
            }
            Some(netcode::NetEndpoint::Client { replication, .. }) => {
                self.presentation.weapon_actions.advance_peers(
                    replication.presented_pawn_weapons(),
                    &content,
                    &session.hit_zone_store,
                    tick_dt,
                );
            }
            // A host that ended its session plays on without the others.
            None => self.presentation.weapon_actions.advance_peers(
                std::iter::empty(),
                &content,
                &session.hit_zone_store,
                tick_dt,
            ),
        }
    }
}

/// The pawn whose shot `cue` presents, of the weapon in its hand. A quick-melee swing's
/// cue is no shot of that weapon.
pub(crate) fn observed_shooter(cue: &ObserverWeaponCueDelivery) -> Option<EntityId> {
    let in_hand = cue.shot_id.lane.weapon() == ActivatedWeapon::InHand;
    match cue.emitter {
        Emitter::Entity { id, .. } if in_hand && cue.kind == WeaponCueKind::Activate => Some(id),
        _ => None,
    }
}

/// Hold the shots clients' pawns fired on the running tick until the host seat draws
/// each pawn there. Their sounds play at once, as the host's own do.
pub(crate) fn hold_client_shots(
    actions: &mut WeaponActions,
    owners: &netcode::MovementOwners,
    in_tick_counter: u32,
    events: &[WeaponEmission],
) {
    let tick = netcode::observer_cue_tick(in_tick_counter);
    for event in events.iter().filter(|event| event.is_shot_in_hand()) {
        if let Emitter::Entity { id, .. } = event.emitter
            && owners.owner_of(id).is_some()
        {
            actions.hold_shot(id, tick);
        }
    }
}

/// Whether the host seat leaves a reload sound of `emission`'s out, the pawn being a
/// client's, by `owners`, and sounding that reload by its body clip's events, with a key
/// `is_loaded` knows. The event itself still goes to everything else that listens.
pub(crate) fn body_sounds_reload(
    emission: &WeaponEmission,
    owners: &netcode::MovementOwners,
    actions: &mut WeaponActions,
    registry: &EntityRegistry,
    content: &DataRegistry,
    models: &HitZoneStore,
    is_loaded: impl Fn(&str) -> bool,
) -> bool {
    let reload = sound_events::is_reload_cue(emission.address);
    match (&emission.emitter, &emission.weapon) {
        (&Emitter::Entity { id, .. }, Some(weapon)) if reload && owners.owner_of(id).is_some() => {
            actions.body_sounds_reload(registry, content, models, id, weapon, is_loaded)
        }
        _ => false,
    }
}

/// This frame's body event sounds, each at its pawn like the pawn's weapon sounds.
pub(crate) fn body_sounds<'a>(
    actions: &'a mut WeaponActions,
    scene: &'a mut AnchorScene<'_>,
) -> impl Iterator<Item = SoundRequest> + 'a {
    actions.drain_body_sounds().map(|body| {
        let emitter = postretro_sim::emission::entity_emitter(scene.registry, body.pawn);
        sound_events::frozen_sound(&body.sound, &emitter, scene)
    })
}
