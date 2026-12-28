// Commands to what a level holds still: kept as issued, and run when it is let
// go.
// See: context/lib/scripting.md §12 (Commands to a held level)

use postretro_entities::{CommandTarget, HeldCommand};

use crate::ctx::ScriptCtx;
use crate::reaction_registry::ReactionPrimitiveRegistry;
use crate::sequence::SequencedPrimitiveRegistry;

use super::group_dispatch::dispatch_group;
use super::primitive_dispatch::dispatch_tag;
use super::sequence_dispatch::dispatch_entity_step;

/// The entity-targeted primitives that write a player's own state, and so reach
/// nothing a level holds. Every other one waits by its target.
pub const OWNER_STATE_PRIMITIVES: [&str; 1] = ["addSlot"];

/// Keep `primitive` for the level to be let go, if `target` is one that waits.
/// True when it was kept: the caller does no more with it.
pub(super) fn keeps(
    primitive: &str,
    target: impl FnOnce() -> CommandTarget,
    args: &serde_json::Value,
    script_ctx: &ScriptCtx,
) -> bool {
    {
        let registry = script_ctx.registry.borrow();
        if !registry.is_level_held() || OWNER_STATE_PRIMITIVES.contains(&primitive) {
            return false;
        }
        let target = target();
        if !target.waits(&registry) {
            return false;
        }
        script_ctx.held_commands.push(HeldCommand::Step {
            primitive: primitive.to_string(),
            target,
            args: args.clone(),
            context: script_ctx.system_commands.fire_context(),
        });
    }
    log::debug!("[Scripting] `{primitive}` waits: the level is not whole yet");
    true
}

/// Run `commands` in the order they were issued, each over what its target names
/// now. For a level that was just let go: none of them waits again.
pub fn run_held_commands(
    commands: Vec<HeldCommand>,
    sequence_registry: &SequencedPrimitiveRegistry,
    reaction_registry: &ReactionPrimitiveRegistry,
    script_ctx: &ScriptCtx,
) {
    for command in commands {
        let (primitive, target, args, context) = match command {
            HeldCommand::Step {
                primitive,
                target,
                args,
                context,
            } => (primitive, target, args, context),
            HeldCommand::Bound(run) => {
                run(script_ctx);
                continue;
            }
        };
        let previous = script_ctx.system_commands.replace_fire_context(context);
        match target {
            CommandTarget::Tag(tag) => {
                dispatch_tag(&primitive, &tag, &args, reaction_registry, script_ctx);
            }
            CommandTarget::Group(group) => {
                dispatch_group(&primitive, &group, &args, reaction_registry, script_ctx);
            }
            CommandTarget::Entity(id) => {
                dispatch_entity_step(&primitive, id, &args, sequence_registry, script_ctx);
            }
        }
        script_ctx.system_commands.replace_fire_context(previous);
    }
}
