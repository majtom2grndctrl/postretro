// Source-origin policy shared by the real frame drain and conditioned proof.
// See: context/lib/scripting.md §12 · context/lib/networking.md
use super::event_moments::EventMoments;
use crate::{drain_timed_named_events, netcode, sound_events};
use postretro_entities::{Emitter, EventMoment, FireOrigin, ScriptCtx};
use postretro_sim::emission::{AiEmission, MovementEmission, WeaponEmission};

pub(crate) struct NamedFrameEvents<'a> {
    pub movement: &'a [MovementEmission],
    pub ai: &'a [AiEmission],
    pub observer: &'a [netcode::weapon_cues::ObserverWeaponCueDelivery],
    pub weapon: &'a [WeaponEmission],
    pub movers: &'a [(String, Option<Emitter>, Option<EventMoment>)],
    pub deaths: &'a [String],
    pub moments: &'a EventMoments,
}

pub(crate) fn drain_frame_named_events(
    events: NamedFrameEvents<'_>,
    scripting: &crate::session::ScriptingCore,
    script_ctx: &ScriptCtx,
) -> Vec<(String, FireOrigin)> {
    let mut follow_ups = Vec::new();
    let moments = events.moments;
    // Every post-tick named source uses the executing path, then
    // contributes `fire`/`on_complete` names to one bounded deferred
    // batch. This keeps movement, AI, weapon, mover, and death events
    // semantically aligned and lets waits enroll through the common
    // sequence control arm.
    follow_ups.extend(drain_timed_named_events(
        events.movement.iter().enumerate().map(|(index, emission)| {
            (
                emission.address,
                Some(emission.emitter.clone()),
                moments.movement(index),
            )
        }),
        // Movement events fire only for this machine's own pawn.
        postretro_entities::FireOrigin::EveryMachine(postretro_entities::MachineSource::OwnState),
        &script_ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        script_ctx,
    ));
    follow_ups.extend(drain_timed_named_events(
        events
            .ai
            .iter()
            .enumerate()
            .filter_map(|(index, emission)| {
                let address = emission.address.as_deref()?;
                Some((address, Some(emission.emitter.clone()), moments.ai(index)))
            }),
        postretro_entities::FireOrigin::HostOnly(postretro_entities::FireSubject::None),
        &script_ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        script_ctx,
    ));
    follow_ups.extend(drain_timed_named_events(
        events
            .ai
            .iter()
            .enumerate()
            .filter(|(_, emission)| emission.shot_id.is_some())
            .flat_map(|(index, emission)| {
                let moment = moments.ai(index);
                std::iter::once("activate")
                    .chain(
                        emission
                            .action
                            .as_ref()
                            .and_then(|a| a.emits.as_ref())
                            .and_then(|e| e.activate.as_deref()),
                    )
                    .map(move |address| (address, Some(emission.emitter.clone()), moment))
            }),
        postretro_entities::FireOrigin::EveryMachine(
            postretro_entities::MachineSource::HostMirrored,
        ),
        &script_ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        script_ctx,
    ));
    follow_ups.extend(drain_timed_named_events(
        events.observer.iter().flat_map(|cue| {
            let builtin = match cue.kind {
                netcode::weapon_cues::WeaponCueKind::Activate => "activate",
                netcode::weapon_cues::WeaponCueKind::Impact => "impact",
            };
            let moment = moments.cue(cue.tick);
            std::iter::once(builtin)
                .chain(cue.alias.as_deref())
                .map(move |address| (address, Some(cue.emitter.clone()), moment))
        }),
        postretro_entities::FireOrigin::EveryMachine(
            postretro_entities::MachineSource::HostMirrored,
        ),
        &script_ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        script_ctx,
    ));
    follow_ups.extend(drain_timed_named_events(
        events
            .weapon
            .iter()
            .enumerate()
            .flat_map(|(index, emission)| {
                let moment = moments.weapon(index);
                sound_events::weapon_emission_addresses(emission)
                    .map(move |address| (address, Some(emission.emitter.clone()), moment))
            }),
        postretro_entities::FireOrigin::EveryMachine(
            postretro_entities::MachineSource::HostMirrored,
        ),
        &script_ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        script_ctx,
    ));
    follow_ups.extend(drain_timed_named_events(
        events
            .movers
            .iter()
            .map(|(name, emitter, moment)| (name, emitter.clone(), *moment)),
        postretro_entities::FireOrigin::HostOnly(postretro_entities::FireSubject::None),
        &script_ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        script_ctx,
    ));
    follow_ups.extend(drain_timed_named_events(
        events.deaths.iter().map(|name| (name, None, None)),
        postretro_entities::FireOrigin::HostOnly(postretro_entities::FireSubject::None),
        &script_ctx.data_registry.borrow(),
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        script_ctx,
    ));
    follow_ups
}

#[cfg(test)]
#[path = "named_drains_tests.rs"]
mod tests;
