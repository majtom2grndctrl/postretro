// Sequence-body dispatch and install-time sequence primitive validation.
// See: context/lib/scripting.md §12 (Reaction Dispatch Model)

use postretro_entities::CommandTarget;

use crate::ctx::ScriptCtx;
use crate::data_descriptors::{NamedReaction, ReactionDescriptor, SequenceStep, SequenceTarget};
use crate::data_registry::ScopedReaction;
use crate::reaction_registry::{ReactionPrimitiveRegistry, SystemReactionRegistry};
use crate::registry::EntityId;
use crate::sequence::SequencedPrimitiveRegistry;

use super::group_dispatch::dispatch_group;
use super::primitive_dispatch::dispatch_system_reaction;
use postretro_entities::reactions::system_commands::{SystemReactionCommand, SystemReactionKind};

/// Dispatch a `sequence` body. Returns the `fire`-step event names collected
/// while walking the body (in authored order), which callers extend into their
/// `chained` list for the app-side deferred dispatch hop.
///
/// The control arm sits **ahead of** the entity-target guard: on a `@wait` step
/// it hands the remaining steps, the wait's args, the reaction `address`, and the
/// `body_ordinal` (the first two components of a scheduler instance key, which
/// nothing downstream can reconstruct) to the registered control handler, then
/// `break`s — no step past a wait runs in this drain. On a `@fire` step it
/// collects the target `event` name, or asks the host for its `ask`, which only a
/// press may.
///
/// A group step resolves its kind against the registry as it runs, through the
/// entity-targeted `reaction_registry` handler — so a group step after a `wait`
/// reaches whoever exists at landing, in authored order with member steps.
///
/// A system step enqueues its command inside the caller's fire context, as the
/// same reaction does as a body. Inside a client's `wait` landing only the
/// steps its landing mode keeps apply, and from a weapon clip's event only
/// presentation; `wait` and `fire` still run.
pub(super) fn dispatch_sequence(
    address: &str,
    body_ordinal: usize,
    steps: &[SequenceStep],
    sequence_registry: &SequencedPrimitiveRegistry,
    reaction_registry: &ReactionPrimitiveRegistry,
    system_registry: &SystemReactionRegistry,
    script_ctx: &ScriptCtx,
) -> Vec<String> {
    let mut fired = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        if super::clip_mark::skips_step(address, step, script_ctx) {
            continue;
        }
        if !matches!(step.id, SequenceTarget::Wait | SequenceTarget::Fire)
            && super::client_landing_drops(address, &step.primitive, &step.args, script_ctx)
        {
            continue;
        }
        let id = match &step.id {
            SequenceTarget::Wait => {
                if let Some(control) = sequence_registry.get_control(&step.primitive) {
                    control(
                        script_ctx,
                        address,
                        body_ordinal,
                        &steps[i + 1..],
                        &step.args,
                    );
                } else {
                    log::error!(
                        "[Scripting] sequence step {i}: control primitive '{}' has no registered handler; the tail will not run",
                        step.primitive
                    );
                }
                break;
            }
            SequenceTarget::Fire => {
                if let Some(ask) = step.fired_ask() {
                    if script_ctx.system_commands.fired_by_press() {
                        let ask = SystemReactionCommand::Ask(ask);
                        script_ctx.system_commands.push(ask);
                    } else {
                        let mut asks = script_ctx.asks.borrow_mut();
                        asks.warnings.misplaced(address, i, &ask);
                    }
                    continue;
                }
                match step.fired_reaction() {
                    Some(event) => fired.push(event.to_string()),
                    None => log::warn!(
                        "[Scripting] sequence step {i}: fire step is missing its `event` name; skipping"
                    ),
                }
                continue;
            }
            SequenceTarget::System => {
                dispatch_system_reaction(&step.primitive, &step.args, system_registry, script_ctx);
                continue;
            }
            SequenceTarget::Group(group) => {
                dispatch_group(
                    &step.primitive,
                    group,
                    &step.args,
                    reaction_registry,
                    script_ctx,
                );
                continue;
            }
            SequenceTarget::Entity(id) => *id,
            SequenceTarget::Activators
            | SequenceTarget::FiredTrigger
            | SequenceTarget::FiredTeleporter
            | SequenceTarget::FiredSeam
            | SequenceTarget::FiredItemSpawn
            | SequenceTarget::EventPlayer => {
                log::warn!(
                    "[Scripting] sequence step {i}: sentinel target has no trigger fire context; skipping"
                );
                continue;
            }
        };
        let whom = || CommandTarget::Entity(id);
        if super::held::keeps(&step.primitive, whom, &step.args, Some(i), script_ctx) {
            continue;
        }
        dispatch_entity_step(
            &step.primitive,
            Some(i),
            id,
            &step.args,
            sequence_registry,
            script_ctx,
        );
    }
    fired
}

/// Run one step on the entity it names. `index` is its place in its sequence.
pub(super) fn dispatch_entity_step(
    primitive: &str,
    index: Option<usize>,
    id: EntityId,
    args: &serde_json::Value,
    sequence_registry: &SequencedPrimitiveRegistry,
    script_ctx: &ScriptCtx,
) {
    let named = || match index {
        Some(index) => format!("sequence step {index} `{primitive}`"),
        None => format!("step `{primitive}`"),
    };
    if !script_ctx.registry.borrow().exists(id) {
        log::warn!("[Scripting] {}: entity {id:?} not found, skipping", named());
        return;
    }
    let Some(handler) = sequence_registry.get(primitive) else {
        // Should be unreachable for validated manifests; guards against runtime primitive-table mutations.
        log::error!("[Scripting] {}: unknown primitive, skipping", named());
        return;
    };
    super::presentation_capture::before_apply(
        script_ctx,
        &script_ctx.registry.borrow(),
        primitive,
        &[id],
    );
    if let Err(e) = handler(id, args) {
        log::warn!("[Scripting] {} on entity {id:?} failed: {e}", named());
    } else {
        super::presentation_capture::after_apply(
            script_ctx,
            &script_ctx.registry.borrow(),
            primitive,
            &[id],
        );
    }
}

/// Called at `setupLevel()` time, before reactions land in [`DataRegistry`].
/// Drops any `Sequence` reaction whose steps name an unknown primitive; logs an error per rejection.
pub fn validate_sequence_primitives(
    reactions: Vec<NamedReaction>,
    sequence_registry: &SequencedPrimitiveRegistry,
) -> Vec<NamedReaction> {
    reactions
        .into_iter()
        .filter(|named| sequence_primitives_are_valid(named, sequence_registry, "setupLevel"))
        .collect()
}

/// Called before `ModManifest.reactions` land in durable global storage.
/// Preserves each surviving reaction's level scope.
pub fn validate_scoped_sequence_primitives(
    reactions: Vec<ScopedReaction>,
    sequence_registry: &SequencedPrimitiveRegistry,
) -> Vec<ScopedReaction> {
    reactions
        .into_iter()
        .filter(|scoped| {
            sequence_primitives_are_valid(
                &scoped.reaction,
                sequence_registry,
                "ModManifest.reactions",
            )
        })
        .collect()
}

fn sequence_primitives_are_valid(
    named: &NamedReaction,
    sequence_registry: &SequencedPrimitiveRegistry,
    source: &str,
) -> bool {
    let ReactionDescriptor::Sequence(steps) = &named.descriptor else {
        return true;
    };
    for (i, step) in steps.iter().enumerate() {
        // Group and subject-token steps name entity-targeted reaction
        // primitives (`applyDamage`, `grantHealth`, `updateNpcState`, …), which
        // this id-step registry does not hold. A group step resolves its handler
        // when it runs and warns there if none is registered; a subject-token
        // step binds by name in the trigger tick, and Pass A's V4a — not this
        // check — owns rejecting one after a `wait`, with an error naming the
        // reaction.
        if matches!(
            step.id,
            SequenceTarget::Group(_)
                | SequenceTarget::Activators
                | SequenceTarget::FiredTrigger
                | SequenceTarget::FiredTeleporter
                | SequenceTarget::FiredSeam
                | SequenceTarget::FiredItemSpawn
                | SequenceTarget::EventPlayer
        ) {
            continue;
        }
        // A system step names a system reaction kind, which the parser
        // already proved; every kind is registered (drift-guarded in sim by
        // `registers_exactly_the_classified_system_reaction_kinds`).
        let known = if matches!(step.id, SequenceTarget::System) {
            SystemReactionKind::from_primitive_name(&step.primitive).is_some()
        } else {
            sequence_registry.contains(&step.primitive)
        };
        if !known {
            log::error!(
                "[Scripting] {source}: sequence step {i} names unknown primitive \"{}\"",
                step.primitive
            );
            return false;
        }
    }
    true
}
