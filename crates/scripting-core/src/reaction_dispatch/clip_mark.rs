// The rule a weapon clip's event dispatches under: what it fires only presents, so a
// clip never changes gameplay.
// See: context/lib/scripting.md §12 (Reaction Dispatch Model)

use postretro_entities::reactions::system_commands::{SystemReactionClass, SystemReactionKind};

use crate::ctx::ScriptCtx;
use crate::data_descriptors::{PrimitiveDescriptor, SequenceStep, SequenceTarget};

/// Whether a clip mark fired this dispatch and `body` is not for it to run.
pub(super) fn skips_body(reaction: &str, body: &PrimitiveDescriptor, ctx: &ScriptCtx) -> bool {
    ctx.system_commands.fired_by_clip_mark()
        && !body_presents(body)
        && skipped(reaction, &body.primitive, ctx)
}

/// Whether a clip mark fired this dispatch and `step` is not for it to run.
pub(super) fn skips_step(reaction: &str, step: &SequenceStep, ctx: &ScriptCtx) -> bool {
    ctx.system_commands.fired_by_clip_mark()
        && !step_presents(step)
        && skipped(reaction, &step.primitive, ctx)
}

/// A body with any target reaches entities.
fn body_presents(body: &PrimitiveDescriptor) -> bool {
    body.target.is_none()
        && body.kind.is_none()
        && body.tag.is_none()
        && system_reaction_presents(&body.primitive)
}

/// `wait` and `fire` do nothing themselves: what follows or answers them meets this rule
/// in its turn.
fn step_presents(step: &SequenceStep) -> bool {
    match &step.id {
        SequenceTarget::Wait | SequenceTarget::Fire => true,
        SequenceTarget::System => system_reaction_presents(&step.primitive),
        SequenceTarget::Entity(_)
        | SequenceTarget::Group(_)
        | SequenceTarget::Activators
        | SequenceTarget::FiredTrigger
        | SequenceTarget::FiredTeleporter
        | SequenceTarget::FiredSeam
        | SequenceTarget::FiredItemSpawn
        | SequenceTarget::EventPlayer => false,
    }
}

fn system_reaction_presents(primitive: &str) -> bool {
    SystemReactionKind::from_primitive_name(primitive).is_some_and(|kind| match kind.class() {
        SystemReactionClass::Presentation => true,
        SystemReactionClass::OpensMenu
        | SystemReactionClass::MachineLocal
        | SystemReactionClass::HostConsequence
        | SystemReactionClass::SlotWrite => false,
    })
}

/// Say so the first time this level, since a mark passes on every play of its clip.
/// Always true.
fn skipped(reaction: &str, primitive: &str, ctx: &ScriptCtx) -> bool {
    let step = (reaction.to_owned(), primitive.to_owned());
    if ctx.clip_mark_skips.borrow_mut().insert(step) {
        log::warn!(
            "[Scripting] reaction `{reaction}`: `{primitive}` does not run from a weapon clip's event, which can only present to its own player; skipping"
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The commands the docs promise a clip event, out of every kind there is.
    #[test]
    fn a_clip_mark_runs_the_presentation_commands_and_control_steps() {
        let step = |id, primitive: &str| SequenceStep {
            id,
            primitive: primitive.to_owned(),
            args: serde_json::Value::Null,
        };
        let running: Vec<&str> = SystemReactionKind::ALL
            .iter()
            .map(|kind| kind.primitive_name())
            .filter(|name| step_presents(&step(SequenceTarget::System, name)))
            .collect();
        assert_eq!(
            running,
            [
                "playSound",
                "rumble",
                "flashScreen",
                "vignette",
                "screenShake",
                "spawnParticles"
            ]
        );
        assert!(step_presents(&step(SequenceTarget::Wait, "wait")));
        assert!(step_presents(&step(SequenceTarget::Fire, "fire")));
        assert!(!step_presents(&step(
            SequenceTarget::EventPlayer,
            "applyDamage"
        )));
    }
}
