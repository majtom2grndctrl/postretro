// Fires the reactions that the events of the first-person weapon's clips name.
// See: context/lib/entity_model.md §Components (Weapon clips) · context/lib/scripting.md §12

use postretro_entities::{EntityId, FireOrigin, ScriptCtx};
use postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences;
use postretro_sim::emission::entity_emitter;
use postretro_sim::residual_drain::ResidualRegistries;

use crate::drain_named_events_with_sequences;

/// Fire each of `marks`, a reaction beside the pawn whose weapon it is for, in order.
/// Its presentation plays on this machine alone and nothing else in it runs. A sound
/// `at` its emitter plays as that weapon's own sounds do, on the pawn.
///
/// Whatever the reactions fire in turn dispatches here, never beside other sources'
/// follow-ups: those share one bound on how many run in a frame.
pub(crate) fn run_clip_marks<'a>(
    marks: impl IntoIterator<Item = (EntityId, &'a str)>,
    registries: ResidualRegistries<'_>,
    script_ctx: &ScriptCtx,
) {
    let content = script_ctx.data_registry.borrow();
    let follow_ups = drain_named_events_with_sequences(
        marks.into_iter().map(|(pawn, reaction)| {
            let registry = script_ctx.registry.borrow();
            (reaction, Some(entity_emitter(&registry, pawn)))
        }),
        FireOrigin::ClipMark,
        &content,
        registries.sequence,
        registries.reaction,
        registries.system,
        script_ctx,
    );
    dispatch_deferred_named_events_with_sequences(
        follow_ups,
        &content,
        registries.sequence,
        registries.reaction,
        registries.system,
        script_ctx,
    );
}
