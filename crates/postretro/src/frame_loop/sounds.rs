// The frame's sounds: shot owners, status presentation, descriptor sounds and
// the ghost voices beside them.
// See: context/lib/audio.md

use postretro_entities::ScriptCtx;

use super::FrameTimes;
use super::fixed_ticks::TickOutcome;
use crate::{App, netcode, pawn_weapons, sound_events};

/// Plays every sound the frame's events and presentation raise. Returns the
/// resolved mover edges, whose reactions the script drain dispatches.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    outcome: &TickOutcome,
    mut client_sounds: Vec<postretro_audio::SoundRequest>,
    times: &FrameTimes,
) -> Vec<sound_events::MoverEdge> {
    let FrameTimes {
        frame_dt, alpha, ..
    } = *times;
    // Who fired each shot this frame, before impacts are attributed.
    app.record_ghost_shot_owners(&outcome.weapon_script_events, &outcome.ai_events);
    // Status tick sounds and attached emitters follow each entity's status
    // presence on this machine; the emitters spawn at render prep.
    let mut status_sounds = Vec::new();
    {
        let registry = script_ctx.registry.borrow();
        let own_pawn = if app.is_connected_client() {
            registry.local_player_pawn()
        } else {
            registry.local_player_movement_pawn()
        };
        app.presentation.status_presentation.update(
            &registry,
            own_pawn,
            frame_dt * 1000.0,
            &mut status_sounds,
        );
    }
    // Descriptor sounds for this frame's events, placed at fire time.
    // They play alongside any reaction addressed to the same event.
    // The listener's pawn is named here, before any play this frame,
    // with the key the audio step's listener carries: own-pawn
    // treatment is decided at `play`, ahead of `audio.update`.
    let (mover_edges, descriptor_sounds, listener_attached) = {
        let registry = script_ctx.registry.borrow();
        let listener_attached = sound_events::listener_attached_key(&registry);
        let mut scene = sound_events::AnchorScene {
            registry: &registry,
            world: app.level.as_ref(),
            movers: &mut app.presentation.kinematic_mover_render,
        };
        let edges = sound_events::resolve_mover_edges(&outcome.mover_events, &mut scene);
        let mut requests: Vec<crate::ghost_links::LocalSound> = edges
            .iter()
            .filter_map(sound_events::MoverEdge::sound_request)
            .map(Into::into)
            .collect();
        let weapon_actions = &mut app.presentation.weapon_actions;
        if let Some(session) = app.session.as_ref() {
            let table = &session.scripting.descriptor_sounds;
            // Swim edges resolve their fluid by name in this machine's own
            // manifest, through the active (host, on a client) table.
            let data_registry = session.scripting.script_ctx.data_registry.borrow();
            let fluids = sound_events::LocalFluids {
                active: &app.environment_fluids,
                local: &data_registry.fluids,
            };
            for emission in &outcome.movement_events {
                requests.extend(
                    sound_events::movement_sound(emission, fluids, &mut scene).map(Into::into),
                );
            }
            drop(data_registry);
            for emission in &outcome.ai_events {
                requests.extend(
                    sound_events::ai_sounds(table, emission, &mut scene)
                        .into_iter()
                        .map(Into::into),
                );
            }
            // A clip's sound stands in for a weapon's own key only where it can play.
            let audio = session.audio.as_ref();
            let is_loaded = |key: &str| audio.is_some_and(|audio| audio.has_sound(key));
            for emission in &outcome.weapon_script_events {
                if weapon_actions.view_voices(emission, is_loaded) {
                    continue;
                }
                if let Some(netcode::NetEndpoint::Host { owners, .. }) = &session.net_endpoint
                    && pawn_weapons::body_sounds_reload(
                        emission,
                        owners,
                        weapon_actions,
                        &registry,
                        &session.scripting.script_ctx.data_registry.borrow(),
                        &session.hit_zone_store,
                        is_loaded,
                    )
                {
                    continue;
                }
                if let Some(request) =
                    sound_events::weapon_emission_sound(table, emission, &mut scene)
                {
                    // An impact's ghost voice needs its shot's owner, which
                    // the contact set does not carry.
                    let shot_owner = (emission.address == "impact")
                        .then(|| app.presentation.ghost_links.shot_owner(emission.shot_id))
                        .flatten();
                    requests.push(crate::ghost_links::LocalSound {
                        request,
                        shot_owner,
                    });
                }
            }
            requests.extend(pawn_weapons::body_sounds(weapon_actions, &mut scene).map(Into::into));
            requests.extend(weapon_actions.view_sounds().map(|(pawn, key)| {
                let emitter = postretro_sim::emission::entity_emitter(&registry, pawn);
                let request = sound_events::frozen_sound(key, &emitter, &mut scene);
                crate::ghost_links::LocalSound::from(request)
            }));
        }
        for cue in &app.observer_weapon_cues {
            let shot_owner = (cue.kind == netcode::weapon_cues::WeaponCueKind::Impact)
                .then(|| app.presentation.ghost_links.shot_owner(Some(cue.shot_id)))
                .flatten();
            for key in [cue.sound.as_deref(), cue.additional_sound.as_deref()]
                .into_iter()
                .flatten()
            {
                requests.push(crate::ghost_links::LocalSound {
                    request: sound_events::frozen_sound(key, &cue.emitter, &mut scene),
                    shot_owner,
                });
            }
        }
        requests.extend(client_sounds.drain(..).map(Into::into));
        requests.extend(app.pending_teleport_sounds.drain(..).map(Into::into));
        requests.extend(status_sounds.drain(..).map(Into::into));
        (edges, requests, listener_attached)
    };
    // A client's received link states enter link history once, here, so
    // ghost-voice admission and the membership update later this frame read
    // the same history. The Ghost bus takes a client's received host fields,
    // follows its resolved profile (a script ramp re-targets it each frame),
    // then this frame's ghost voices are judged before any sound
    // plays: a ghost voice starts only beside a real voice `play` admitted.
    // The sky's controls land beside them, for presentation later this frame.
    app.drain_received_ghost_link_state();
    app.drain_received_ghost_audio();
    app.drain_received_sky_controls();
    app.present_ghost_bus(std::time::Duration::try_from_secs_f32(frame_dt).unwrap_or_default());
    let ghost_voices = app.plan_ghost_voices(&descriptor_sounds, alpha);
    if let Some(audio) = app
        .session
        .as_mut()
        .and_then(|session| session.audio.as_mut())
    {
        audio.set_listener_attached(listener_attached);
        ghost_voices.play_beside(descriptor_sounds, |request, _| {
            audio.play(request).is_some()
        });
    }

    mover_edges
}
