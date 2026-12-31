// Primitive-descriptor dispatch: tag target resolution, owner-slot grants, and
// system reactions.
// See: context/lib/scripting.md §12 (Reaction Dispatch Model)

use postretro_entities::CommandTarget;
use serde::Deserialize;

use crate::ctx::ScriptCtx;
use crate::data_descriptors::PrimitiveDescriptor;
use crate::reaction_registry::{ReactionPrimitiveRegistry, SystemReactionRegistry};
use crate::registry::{ComponentKind, EntityId};
use crate::slot_table::SlotType;

use super::group_dispatch::dispatch_group;

/// Routes a `Primitive` descriptor to one of three execution arms:
/// - A `kind` makes it a group command, resolved by kind and run through the
///   entity-targeted `ReactionPrimitiveRegistry`; host/single-player only
///   (`group_dispatch.rs`).
/// - A `Some(tag)` resolves tagged entities and runs the same registry.
/// - A `None` tag is a system reaction, dispatched against the
///   `SystemReactionRegistry`, which enqueues a typed command onto
///   `ScriptCtx::system_commands` for the app's per-frame drain.
///
/// All arms share the one named-event vocabulary.
///
/// True when the command waits for a held level: none of it ran, and what
/// follows it waits too.
pub(super) fn dispatch_primitive(
    descriptor: &PrimitiveDescriptor,
    reaction_registry: &ReactionPrimitiveRegistry,
    system_registry: &SystemReactionRegistry,
    script_ctx: &ScriptCtx,
) -> bool {
    // A `kind` makes this a group command: resolved by kind, host-only.
    if let Some(group) = descriptor.group_target() {
        return dispatch_group(
            &descriptor.primitive,
            &group,
            &descriptor.args,
            reaction_registry,
            script_ctx,
        );
    }

    // Connected clients compose the same descriptor graph for presentation
    // work, but must not make authoritative per-owner state mutations or emit
    // diagnostics for host-only gameplay events.
    if matches!(
        descriptor.primitive.as_str(),
        "addSlot" | "equipNpc" | "wieldNpc"
    ) && !script_ctx.owner_slot_writes_enabled.get()
    {
        return false;
    }

    let Some(tag) = descriptor.tag.as_deref() else {
        if descriptor.primitive == "addSlot" {
            log::warn!("[Scripting] addSlot requires a target tag; reaction had no effect");
            return false;
        }
        dispatch_system_reaction(
            &descriptor.primitive,
            &descriptor.args,
            system_registry,
            script_ctx,
        );
        return false;
    };

    let whom = || CommandTarget::Tag(tag.to_string());
    if super::held::keeps(
        &descriptor.primitive,
        whom,
        &descriptor.args,
        None,
        script_ctx,
    ) {
        return true;
    }
    dispatch_tag(
        &descriptor.primitive,
        tag,
        &descriptor.args,
        reaction_registry,
        script_ctx,
    );
    false
}

/// The tag arm: run `primitive` over every entity that carries `tag` now.
pub(super) fn dispatch_tag(
    primitive: &str,
    tag: &str,
    args: &serde_json::Value,
    reaction_registry: &ReactionPrimitiveRegistry,
    script_ctx: &ScriptCtx,
) {
    // Raw tag scans walk the Transform column: every spawned entity carries a
    // Transform, so it enumerates all of them. Empty target sets are passed
    // through; handlers decide whether to warn.
    let targets: Vec<EntityId> = {
        let reg = script_ctx.registry.borrow();
        reg.query_by_component_and_tag(ComponentKind::Transform, Some(tag))
            .map(|(id, _)| id)
            .collect()
    };

    if primitive == "addSlot" {
        dispatch_add_owner_slot(args, &targets, script_ctx);
        return;
    }

    // Debug, not info: this fires per step on every drain, each landing
    // included; a client landing logs only its own-state drop warning above
    // debug (`scripting.md` §12).
    log::debug!(
        "[Scripting] dispatch primitive '{}' on tag '{}' ({} targets)",
        primitive,
        tag,
        targets.len(),
    );

    let mut reg = script_ctx.registry.borrow_mut();
    super::presentation_capture::before_apply(script_ctx, &reg, primitive, &targets);
    match reaction_registry.dispatch_tagged(primitive, &mut reg, tag, &targets, args) {
        Ok(true) => super::presentation_capture::after_apply(script_ctx, &reg, primitive, &targets),
        Ok(false) => log::warn!(
            "[Scripting] primitive '{}' is not registered; reaction had no effect",
            primitive,
        ),
        Err(e) => log::warn!(
            "[Scripting] primitive '{}' dispatch failed: {e:?}",
            primitive,
        ),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddSlotArgs {
    slot: String,
    delta: f32,
}

/// Resolve the tagged or grouped pawn recipients while a named/crossing/level-load
/// reaction fires, and add to each seat's value at once, so the body's later
/// steps see it (body order). A pawn whose seat was released reads no seat
/// here: it warns and is skipped, and the store holds no value for it.
pub(super) fn dispatch_add_owner_slot(
    args: &serde_json::Value,
    targets: &[EntityId],
    script_ctx: &ScriptCtx,
) {
    let args: AddSlotArgs = match serde_json::from_value::<AddSlotArgs>(args.clone()) {
        Ok(args) if args.delta.is_finite() => args,
        Ok(_) => {
            log::warn!("[Scripting] addSlot delta must be finite; reaction had no effect");
            return;
        }
        Err(error) => {
            log::warn!("[Scripting] addSlot has invalid args; reaction had no effect: {error}");
            return;
        }
    };

    {
        let slot_table = script_ctx.slot_table.borrow();
        let Some(record) = slot_table.get(&args.slot) else {
            log::warn!(
                "[Scripting] addSlot references unknown slot `{}`; reaction had no effect",
                args.slot
            );
            return;
        };
        if !record.schema.per_owner {
            log::warn!(
                "[Scripting] addSlot requires per-owner slot `{}`; reaction had no effect",
                args.slot
            );
            return;
        }
        if record.schema.slot_type != SlotType::Number {
            log::warn!(
                "[Scripting] addSlot requires numeric slot `{}`; reaction had no effect",
                args.slot
            );
            return;
        }
        if record.schema.readonly {
            log::warn!(
                "[Scripting] addSlot rejects readonly slot `{}`; reaction had no effect",
                args.slot
            );
            return;
        }
    }

    // A valid descriptor with no matching pawns is a normal no-op. Validate
    // first so malformed named level-load and crossing descriptors cannot
    // survive merely because their current level has no recipients.
    if targets.is_empty() {
        return;
    }

    let seats: Vec<_> = {
        let registry = script_ctx.registry.borrow();
        targets
            .iter()
            .filter_map(|target| match registry.seat_for_pawn(*target) {
                Some(seat) => Some(seat),
                None => {
                    log::warn!(
                        "[Scripting] addSlot target {target:?} has no player seat; skipping"
                    );
                    None
                }
            })
            .collect()
    };
    if seats.is_empty() {
        return;
    }

    let mut slot_table = script_ctx.slot_table.borrow_mut();
    for seat in seats {
        if let Err(error) =
            crate::store_bridge::add_owner_slot_value(&mut slot_table, &args.slot, seat, args.delta)
        {
            log::warn!("[Scripting] addSlot for `{}` skipped: {error}", args.slot);
        }
    }
}

/// System-reaction arm: no entity targets. The handler parses `args` and
/// enqueues a typed command the app drains once per frame; a store write
/// (`setState`, a text edit) lands at once through the queue's state sink
/// when one is installed. A system body and a system sequence step share it.
pub(super) fn dispatch_system_reaction(
    primitive: &str,
    args: &serde_json::Value,
    system_registry: &SystemReactionRegistry,
    script_ctx: &ScriptCtx,
) {
    // Debug, not info: this fires per step on every drain, each landing
    // included; a client landing logs only its own-state drop warning above
    // debug (`scripting.md` §12).
    log::debug!("[Scripting] dispatch system reaction '{primitive}'");

    match system_registry.dispatch(primitive, args, &script_ctx.system_commands) {
        Ok(true) => {}
        Ok(false) => log::warn!(
            "[Scripting] system reaction '{primitive}' is not registered; reaction had no effect",
        ),
        Err(e) => log::warn!("[Scripting] system reaction '{primitive}' dispatch failed: {e:?}",),
    }
}
