//! What the reactions of a fire about one thing may read: a teleport's, a
//! seam's or a take's, each of which publishes its player and that thing.
//! See: context/lib/scripting.md §12

use postretro_entities::{ReactionDescriptor, SequenceTarget};
use postretro_scripting_core::data_descriptors::SubjectToken;
use postretro_scripting_core::player_event_scope::{
    reaction_uses_event_player, reads_dispatch_input,
};

/// Whether a reaction's own target, or a step's, is `token`.
pub(crate) fn reaction_targets(descriptor: &ReactionDescriptor, token: SubjectToken) -> bool {
    targets(descriptor).any(|target| target == token)
}

/// Whether a reaction reads what a fire that publishes `on.activators` and
/// `own` does not, or reads either after a `wait`, which neither outlives.
///
/// A positioned `at` is not refused: no such fire publishes an emitter, so
/// `playSound` skips it at dispatch with one warning per source and sound, and
/// the rest of the reaction runs.
pub(crate) fn reads_beyond_its_fire(descriptor: &ReactionDescriptor, own: SubjectToken) -> bool {
    let foreign = |token| token != own && token != SubjectToken::Activators;
    if reaction_uses_event_player(descriptor) || targets(descriptor).any(foreign) {
        return true;
    }
    match descriptor {
        ReactionDescriptor::Primitive(primitive) => args_read_beyond(&primitive.args),
        ReactionDescriptor::Sequence(steps) => {
            let mut waited = false;
            steps.iter().any(|step| {
                if matches!(step.id, SequenceTarget::Wait) {
                    waited = true;
                    let interruptible = step.args.get("interruptible");
                    return interruptible.and_then(serde_json::Value::as_bool) == Some(true);
                }
                args_read_beyond(&step.args)
                    || (waited && SubjectToken::of_sequence_target(&step.id).is_some())
            })
        }
        ReactionDescriptor::Progress(_) => false,
    }
}

fn targets(descriptor: &ReactionDescriptor) -> impl Iterator<Item = SubjectToken> {
    let (own, steps) = match descriptor {
        ReactionDescriptor::Primitive(primitive) => {
            let own = primitive.target.as_deref();
            (own.and_then(SubjectToken::from_wire), &[][..])
        }
        ReactionDescriptor::Sequence(steps) => (None, &steps[..]),
        ReactionDescriptor::Progress(_) => (None, &[][..]),
    };
    let steps = steps.iter();
    own.into_iter()
        .chain(steps.filter_map(|step| SubjectToken::of_sequence_target(&step.id)))
}

fn args_read_beyond(args: &serde_json::Value) -> bool {
    ["@occupancy", "@rising", "@dt"]
        .iter()
        .any(|name| reads_dispatch_input(args, name))
        || matches!(
            args.get("audience").and_then(serde_json::Value::as_str),
            Some("@trigger" | "@player")
        )
}
