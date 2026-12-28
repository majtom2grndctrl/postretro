// `spawnParticles(effect, { at: on.emitter })`: throw a declared effect where
// the event that fired the reaction happened.
// See: context/lib/scripting.md §10.4

use postretro_entities::ThrowSite;
use postretro_foundation::effect_handle_name;
use postretro_scripting_core::reaction_registry::ReactionError;

use super::event_emitter::EventEmitters;
use super::{SystemReactionCommand, SystemReactionRegistry};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpawnParticlesArgs {
    /// A `defineParticles` handle; only its name is read.
    effect: serde_json::Value,
    #[serde(default)]
    audience: Option<postretro_entities::Audience>,
    /// `"@emitter"`: a throw has no place of its own, so it is required.
    at: String,
}

pub(super) fn register_spawn_particles(registry: &mut SystemReactionRegistry) {
    let emitters = EventEmitters::default();
    registry.register("spawnParticles", move |args, queue| {
        let parsed: SpawnParticlesArgs =
            serde_json::from_value(args.clone()).map_err(|e| ReactionError::InvalidArgument {
                reason: format!("spawnParticles: failed to deserialize args: {e}"),
            })?;
        let Some(effect) = effect_handle_name(&parsed.effect).map(str::to_owned) else {
            return Err(ReactionError::InvalidArgument {
                reason: "spawnParticles: `effect` must be a `defineParticles` effect".to_string(),
            });
        };
        let Some(emitter) = emitters.resolve("spawnParticles", &effect, &parsed.at, queue)? else {
            return Ok(());
        };
        queue.push(SystemReactionCommand::SpawnParticles {
            audience: parsed.audience,
            effect,
            at: ThrowSite::Event {
                emitter,
                moment: queue.event_moment(),
            },
        });
        Ok(())
    });
}
