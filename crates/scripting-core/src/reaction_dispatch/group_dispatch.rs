// Group-command dispatch for named fires and sequence steps: role gate, kind
// resolution, and handoff to the entity-targeted primitive handler.
// See: context/lib/scripting.md §12 (Entity addressing)

use postretro_entities::CommandTarget;

use crate::ctx::ScriptCtx;
use crate::data_descriptors::GroupTarget;
use crate::group_resolution::{group_commands_apply_here, resolve_group};
use crate::reaction_registry::ReactionPrimitiveRegistry;

use super::primitive_dispatch::dispatch_add_owner_slot;

/// Run `primitive` over every live member of `target` on this machine.
///
/// Group commands are host and single-player only. Every machine runs the same
/// reactions, so a group command reaching a connected client is normal content:
/// it applies nothing and logs at debug, the same silence a client `addSlot`
/// keeps. Member and raw tag steps beside it are unaffected.
///
/// True when the command waits for a held level: none of it ran.
pub(super) fn dispatch_group(
    primitive: &str,
    target: &GroupTarget,
    args: &serde_json::Value,
    reaction_registry: &ReactionPrimitiveRegistry,
    script_ctx: &ScriptCtx,
) -> bool {
    let kind = target.kind.as_wire();
    if !group_commands_apply_here(script_ctx) {
        log::debug!(
            "[Scripting] group command '{primitive}' on kind '{kind}' is host-only; skipped on this client"
        );
        return false;
    }

    let whom = || CommandTarget::Group(target.clone());
    if super::held::keeps(primitive, whom, args, None, script_ctx) {
        return true;
    }
    run_on_group(primitive, target, args, reaction_registry, script_ctx);
    false
}

/// Run `primitive` over the members `target` has now.
fn run_on_group(
    primitive: &str,
    target: &GroupTarget,
    args: &serde_json::Value,
    reaction_registry: &ReactionPrimitiveRegistry,
    script_ctx: &ScriptCtx,
) {
    let kind = target.kind.as_wire();
    let targets = resolve_group(&script_ctx.registry.borrow(), target);

    if primitive == "addSlot" {
        dispatch_add_owner_slot(args, &targets, script_ctx);
        return;
    }
    if !reaction_registry.contains(primitive) {
        log::warn!(
            "[Scripting] primitive '{primitive}' is not registered; group command on kind '{kind}' had no effect"
        );
        return;
    }
    if targets.is_empty() {
        log::debug!(
            "[Scripting] group command '{primitive}' on kind '{kind}' (tag {:?}) matched nothing; no-op",
            target.tag,
        );
        return;
    }

    log::debug!(
        "[Scripting] dispatch group command '{primitive}' on kind '{kind}' (tag {:?}, {} targets)",
        target.tag,
        targets.len(),
    );
    let mut registry = script_ctx.registry.borrow_mut();
    super::presentation_capture::before_apply(script_ctx, &registry, primitive, &targets);
    match reaction_registry.dispatch_tagged(
        primitive,
        &mut registry,
        // Targets are pre-resolved by kind, so handlers must not rescan by
        // this tag. `""` means no tag filter.
        target.tag.as_deref().unwrap_or(""),
        &targets,
        args,
    ) {
        Ok(true) => {
            super::presentation_capture::after_apply(script_ctx, &registry, primitive, &targets)
        }
        Ok(false) => {}
        Err(error) => {
            log::warn!("[Scripting] group command '{primitive}' on kind '{kind}' failed: {error:?}")
        }
    }
}
