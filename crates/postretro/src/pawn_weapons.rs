// Other players' weapons in the frame: moved to the tick each pawn is drawn at, with
// the clips their bodies play and the sounds those make.
// See: context/lib/entity_model.md §7b · context/lib/audio.md §4 ·
// context/lib/networking.md §Host-side remote-pawn presentation
use postretro_audio::SoundRequest;
use postretro_entities::{DataRegistry, Emitter, EntityId, EntityRegistry, WeaponEmission};

use crate::netcode::weapon_cues::{ObserverWeaponCueDelivery, WeaponCueKind};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sound_events::{self, AnchorScene};
use crate::weapon_actions::WeaponActions;
use crate::{App, netcode};

impl App {
    /// Draw what every other player's pawn holds and does at the tick this frame
    /// presents it at. Runs once a frame, before its sounds are gathered: after a
    /// client's remote sampling, which mounts the weapons, and after its due cues,
    /// whose shots start their clips here. The host seat mounts here as well.
    pub(crate) fn present_other_pawn_weapons(&mut self, alpha: f32, tick_dt: f32) {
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
                session.weapon_actions.advance_peers(
                    client_pawn_weapons.presented(&registry),
                    &content,
                    &session.hit_zone_store,
                    tick_dt,
                );
            }
            Some(netcode::NetEndpoint::Client { replication, .. }) => {
                session.weapon_actions.advance_peers(
                    replication.presented_pawn_weapons(),
                    &content,
                    &session.hit_zone_store,
                    tick_dt,
                );
            }
            None => {}
        }
    }
}

/// The pawn whose shot `cue` presents.
pub(crate) fn observed_shooter(cue: &ObserverWeaponCueDelivery) -> Option<EntityId> {
    match cue.emitter {
        Emitter::Entity { id, .. } if cue.kind == WeaponCueKind::Activate => Some(id),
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
    for event in events.iter().filter(|event| event.is_shot()) {
        if let Emitter::Entity { id, .. } = event.emitter
            && owners.owner_of(id).is_some()
        {
            actions.hold_shot(id, tick);
        }
    }
}

/// Whether the host seat leaves a reload sound of `emission`'s out, the pawn being a
/// client's, by `owners`, and sounding that reload by its body clip's events. The
/// event itself still goes to everything else that listens.
pub(crate) fn body_sounds_reload(
    emission: &WeaponEmission,
    owners: &netcode::MovementOwners,
    actions: &mut WeaponActions,
    registry: &EntityRegistry,
    content: &DataRegistry,
    models: &HitZoneStore,
) -> bool {
    let reload = sound_events::is_reload_sound(emission.address);
    match (&emission.emitter, &emission.weapon) {
        (&Emitter::Entity { id, .. }, Some(weapon)) if reload && owners.owner_of(id).is_some() => {
            actions.body_sounds_reload(registry, content, models, id, weapon)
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
