//! Install-time checks on a player event's fire list. A reaction that breaks
//! one costs this source its address, never the reaction: the address still
//! runs under every other source.
//! See: context/lib/scripting.md §12 (Player events)

use std::collections::HashSet;

use postretro_entities::reactions::system_commands::{SystemReactionClass, SystemReactionKind};
use postretro_entities::{MachineRole, SlotTable, system_reaction_is_machine_local};
use postretro_foundation::asks::Ask;
use postretro_scripting_core::data_descriptors::{
    NamedReaction, ReactionDescriptor, SequenceTarget, SubjectToken,
};
use postretro_scripting_core::data_registry::DataRegistry;
use postretro_scripting_core::player_event_scope::{
    EVENT_PLAYER_TOKEN, audience_token, is_local_player_slot, plain_per_player_read,
    reaction_uses_event_player, reads_dispatch_input,
};
use postretro_scripting_core::reaction_dispatch::PrepartitionedReactionStep;

use crate::subject_fire::reaction_targets;

/// The trigger-fire occupancy input. A player-event fire binds against a scope
/// that publishes it, seeded zero, so a read would silently see 0.
const OCCUPANCY_INPUT: &str = "@occupancy";

/// Why `reaction` cannot run under a player event, or `None` when it can.
pub(super) fn fire_list_violation(
    reaction: &NamedReaction,
    data_registry: &DataRegistry,
    slot_table: &SlotTable,
) -> Option<String> {
    if let Some(rule) = direct_violation(&reaction.descriptor, slot_table) {
        return Some(rule);
    }
    // Checked on fire-list reactions only: the drain begins their origin with
    // no paired enter. A reaction reached through `fire` or `onComplete`
    // dispatches with no origin, which the trigger-coupled rows (V2, V3)
    // already govern.
    if holds_interruptible_wait(&reaction.descriptor) {
        return Some(
            "uses an interruptible `wait`, which only a trigger's exit cancels".to_string(),
        );
    }
    route_violation(reaction, data_registry, slot_table)
}

/// An interruptible `wait` parks until its paired trigger exit; a player event
/// has none, so the scheduler would demote the wait to non-interruptible, with
/// a warning, at runtime.
fn holds_interruptible_wait(descriptor: &ReactionDescriptor) -> bool {
    let ReactionDescriptor::Sequence(steps) = descriptor else {
        return false;
    };
    steps.iter().any(|step| {
        matches!(step.id, SequenceTarget::Wait)
            && step
                .args
                .get("interruptible")
                .and_then(serde_json::Value::as_bool)
                == Some(true)
    })
}

/// What no player-event reaction may do itself. Presentation and a menu are
/// allowed: the fire routes them to the event player's machine.
fn direct_violation(descriptor: &ReactionDescriptor, slot_table: &SlotTable) -> Option<String> {
    if let Some(slot) = plain_per_player_read(descriptor, slot_table) {
        if is_local_player_slot(&slot) {
            return Some(format!(
                "reads `{slot}`, which each machine publishes for its own player; a player event cannot read it for the event's player"
            ));
        }
        return Some(format!(
            "reads per-player slot `{slot}` without an owner, which outside the event's condition names no player; read it with `byPlayer(on.player)`"
        ));
    }
    if reaction_targets(descriptor, SubjectToken::FiredTeleporter) {
        return Some("uses `on.teleporter`, which only teleport events publish".to_string());
    }
    if reaction_targets(descriptor, SubjectToken::FiredSeam) {
        return Some("uses `on.seam`, which only seam arrive events publish".to_string());
    }
    if reaction_targets(descriptor, SubjectToken::FiredItemSpawn) {
        return Some("uses `on.itemSpawn`, which only item taken events publish".to_string());
    }
    if let Some(token) = trigger_token(descriptor) {
        return Some(format!("uses `{token}`, which only trigger events publish"));
    }
    if reads_occupancy(descriptor) {
        return Some("uses `on.occupancy`, which only trigger events publish".to_string());
    }
    if let Some((step, ask)) = asks(descriptor) {
        return Some(format!(
            "asks for {ask} in step {step}, which only a button or text entry may do; a player event already has its player, so let it act itself"
        ));
    }
    machine_local_effect(descriptor, slot_table)
}

/// The first step that asks the host for something.
fn asks(descriptor: &ReactionDescriptor) -> Option<(usize, Ask)> {
    let ReactionDescriptor::Sequence(steps) = descriptor else {
        return None;
    };
    let mut steps = steps.iter().enumerate();
    steps.find_map(|(index, step)| Some((index, step.fired_ask()?)))
}

/// Whether a player event must refuse this system reaction: machine-local on
/// the host, so it would land on the host's screen, and not presentation or a
/// menu, which the fire forwards to the event player instead.
pub(crate) fn player_event_refuses(
    kind: SystemReactionKind,
    args: &serde_json::Value,
    slot_table: &SlotTable,
) -> bool {
    !kind.class().has_an_audience()
        && system_reaction_is_machine_local(kind, args, slot_table, MachineRole::Host)
}

/// A `closeDialog`, a text edit, a cell write, or a `setState` on a slot that
/// does not replicate, as a body or as a system step: each would land on the
/// host's screen.
fn machine_local_effect(descriptor: &ReactionDescriptor, slot_table: &SlotTable) -> Option<String> {
    let refused = |primitive: &str, args: &serde_json::Value| {
        let kind = SystemReactionKind::from_primitive_name(primitive)?;
        if !player_event_refuses(kind, args, slot_table) {
            return None;
        }
        Some(match kind.class() {
            SystemReactionClass::SlotWrite => format!(
                "`setState` writes `{}`, which does not replicate, so the write stays on the host",
                args.get("slot")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
            ),
            _ => format!(
                "`{primitive}` is machine-local: fired on the host it runs on the host's screen, not the event player's"
            ),
        })
    };
    match descriptor {
        ReactionDescriptor::Primitive(primitive)
            if primitive.tag.is_none() && primitive.kind.is_none() =>
        {
            refused(&primitive.primitive, &primitive.args)
        }
        ReactionDescriptor::Sequence(steps) => steps
            .iter()
            .filter(|step| matches!(step.id, SequenceTarget::System))
            .find_map(|step| refused(&step.primitive, &step.args)),
        _ => None,
    }
}

fn reads_occupancy(descriptor: &ReactionDescriptor) -> bool {
    match descriptor {
        ReactionDescriptor::Primitive(primitive) => {
            reads_dispatch_input(&primitive.args, OCCUPANCY_INPUT)
        }
        ReactionDescriptor::Sequence(steps) => steps
            .iter()
            .any(|step| reads_dispatch_input(&step.args, OCCUPANCY_INPUT)),
        ReactionDescriptor::Progress(_) => false,
    }
}

fn trigger_token(descriptor: &ReactionDescriptor) -> Option<&'static str> {
    fn trigger_audience(args: &serde_json::Value) -> Option<&'static str> {
        match audience_token(args) {
            Some("@activators") => Some("on.activators"),
            Some("@trigger") => Some("on.trigger"),
            _ => None,
        }
    }
    match descriptor {
        ReactionDescriptor::Primitive(primitive) => match primitive.target.as_deref() {
            Some("@activators") => Some("on.activators"),
            Some("@trigger") => Some("on.trigger"),
            _ => trigger_audience(&primitive.args),
        },
        ReactionDescriptor::Sequence(steps) => steps.iter().find_map(|step| match step.id {
            SequenceTarget::Activators => Some("on.activators"),
            SequenceTarget::FiredTrigger => Some("on.trigger"),
            _ => trigger_audience(&step.args),
        }),
        ReactionDescriptor::Progress(_) => None,
    }
}

/// Distinct reaction addresses reachable from `address` that contain a
/// machine-local UI or text verb, or a menu with no audience, since a fire
/// with no context opens it on the host. Includes the root and post-wait steps,
/// and follows every `fire` and `onComplete` edge in every same-named body. Cycles
/// terminate at the address boundary; output follows deterministic discovery
/// order. Hosted trigger installation uses this to warn per (binding, reaction).
pub fn reachable_machine_local_reactions(
    address: &str,
    data_registry: &DataRegistry,
) -> Vec<String> {
    walk_machine_local_routes(vec![address.to_string()], Vec::new(), data_registry)
}

/// Start from the bodies and deferred routes the trigger binder actually kept.
/// Same-address siblings rejected during partitioning are not direct roots.
pub fn reachable_machine_local_reactions_from_residual(
    steps: &[PrepartitionedReactionStep],
    data_registry: &DataRegistry,
) -> Vec<String> {
    let mut pending = Vec::new();
    let mut reached = Vec::new();
    let mut direct = HashSet::new();
    for step in steps {
        match step {
            PrepartitionedReactionStep::Descriptor(name, _, descriptor) => {
                if descriptor_runs_any_step(descriptor, is_machine_local)
                    && direct.insert(name.clone())
                {
                    reached.push(name.clone());
                }
                pending.extend(context_free_routes(descriptor));
            }
            PrepartitionedReactionStep::DeferredEvent(address)
            | PrepartitionedReactionStep::OnComplete { event: address, .. } => {
                pending.push(address.clone());
            }
        }
    }
    walk_machine_local_routes(pending, reached, data_registry)
}

fn walk_machine_local_routes(
    mut pending: Vec<String>,
    mut reached: Vec<String>,
    data_registry: &DataRegistry,
) -> Vec<String> {
    let mut visited = HashSet::new();
    let mut warned: HashSet<String> = reached.iter().cloned().collect();
    while let Some(address) = pending.pop() {
        if !visited.insert(address.clone()) {
            continue;
        }
        let mut machine_local = false;
        for reaction in data_registry
            .reactions
            .iter()
            .filter(|reaction| reaction.name == address)
        {
            machine_local |= descriptor_runs_any_step(&reaction.descriptor, |primitive, args| {
                is_machine_local(primitive, args) || opens_on_the_host(primitive, args)
            });
            pending.extend(context_free_routes(&reaction.descriptor));
        }
        if machine_local && warned.insert(address.clone()) {
            reached.push(address);
        }
    }
    reached
}

fn is_class(primitive: &str, class: SystemReactionClass) -> bool {
    SystemReactionKind::from_primitive_name(primitive).is_some_and(|kind| kind.class() == class)
}

fn is_machine_local(primitive: &str, _: &serde_json::Value) -> bool {
    is_class(primitive, SystemReactionClass::MachineLocal)
}

/// A menu fired with no player in its context, which names no one else either.
fn opens_on_the_host(primitive: &str, args: &serde_json::Value) -> bool {
    is_class(primitive, SystemReactionClass::OpensMenu) && args.get("audience").is_none()
}

fn descriptor_runs_any_step(
    descriptor: &ReactionDescriptor,
    runs: impl Fn(&str, &serde_json::Value) -> bool,
) -> bool {
    match descriptor {
        ReactionDescriptor::Primitive(primitive) => runs(&primitive.primitive, &primitive.args),
        ReactionDescriptor::Sequence(steps) => {
            steps.iter().any(|step| runs(&step.primitive, &step.args))
        }
        ReactionDescriptor::Progress(_) => false,
    }
}

/// `fire` steps and completion follow-ups dispatch with no context, so
/// whatever they reach runs on the host as nobody's reaction. Walk both, at
/// any depth, from `start`.
fn route_violation(
    start: &NamedReaction,
    data_registry: &DataRegistry,
    slot_table: &SlotTable,
) -> Option<String> {
    let mut pending: Vec<String> = context_free_routes(&start.descriptor).collect();
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(address) = pending.pop() {
        if !visited.insert(address.clone()) {
            continue;
        }
        for reached in data_registry
            .reactions
            .iter()
            .filter(|reaction| reaction.name == address)
        {
            if let Some(rule) = reached_violation(&reached.descriptor, slot_table) {
                return Some(format!(
                    "reaches reaction `{}` through `fire` or `onComplete`, which dispatch without the event player, and `{}` {rule}",
                    reached.name, reached.name
                ));
            }
            pending.extend(context_free_routes(&reached.descriptor));
        }
    }
    None
}

/// What a reaction reached without context may not hold: presentation or a
/// menu (it would show on the host), a machine-local effect, a plain per-player read,
/// or `on.player` itself.
fn reached_violation(descriptor: &ReactionDescriptor, slot_table: &SlotTable) -> Option<String> {
    let presents = |primitive: &str| {
        SystemReactionKind::from_primitive_name(primitive)
            .is_some_and(|kind| kind.class().has_an_audience())
    };
    let presented = match descriptor {
        ReactionDescriptor::Primitive(primitive) => {
            presents(&primitive.primitive).then_some(primitive.primitive.as_str())
        }
        ReactionDescriptor::Sequence(steps) => steps
            .iter()
            .find(|step| matches!(step.id, SequenceTarget::System) && presents(&step.primitive))
            .map(|step| step.primitive.as_str()),
        ReactionDescriptor::Progress(_) => None,
    };
    if let Some(primitive) = presented {
        return Some(format!(
            "presents `{primitive}`, which would show on the host; list it in the event's fire list instead"
        ));
    }
    if reaction_uses_event_player(descriptor) {
        return Some(format!(
            "uses `{EVENT_PLAYER_TOKEN}`, which a context-free dispatch does not carry"
        ));
    }
    direct_violation(descriptor, slot_table)
}

fn context_free_routes(descriptor: &ReactionDescriptor) -> Box<dyn Iterator<Item = String> + '_> {
    match descriptor {
        ReactionDescriptor::Primitive(primitive) => Box::new(primitive.on_complete.iter().cloned()),
        ReactionDescriptor::Sequence(steps) => Box::new(
            steps
                .iter()
                .filter_map(|step| step.fired_reaction().map(str::to_string)),
        ),
        // A `progress` fires its target from the tracker, not this event.
        ReactionDescriptor::Progress(_) => Box::new(std::iter::empty()),
    }
}
