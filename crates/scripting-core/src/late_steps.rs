// Steps of a take's or a sale's reaction that a quit can lose: those that come
// after a `wait` and change what a save holds. The take and every step before
// the `wait` are saved as one.
// See: context/lib/items.md §6

use std::collections::{HashMap, HashSet, VecDeque};

use postretro_entities::Firing;

use crate::data_descriptors::{
    NamedReaction, PlayerEventDescriptor, PlayerEventTrigger, ReactionDescriptor, SequenceTarget,
};
use crate::data_registry::DataRegistry;
use crate::registry::{ComponentKind, ComponentValue, EntityRegistry};
use crate::slot_table::SlotTable;
use crate::ui::press_rules::{reaction_label, step_label};

/// The commands that change what a player's save holds of them. A sale is not
/// among them: it needs its event's player, whom a `wait` lets go.
const GRANTS: [&str; 4] = ["grantHealth", "grantResource", "takeResource", "grantLayer"];

/// What the installed level fires when an item is taken or sold.
fn take_and_sale_firings(registry: &DataRegistry, entities: &EntityRegistry) -> Vec<Firing> {
    let of_players = registry.player_events.iter().filter_map(|composed| {
        let PlayerEventDescriptor { trigger, fire, .. } = &composed.descriptor;
        let (PlayerEventTrigger::PickedUp { .. } | PlayerEventTrigger::Transacted { .. }) = trigger
        else {
            return None;
        };
        Some(Firing {
            source: format!("player event `{trigger}`"),
            fires: fire.clone(),
        })
    });
    let of_scripts = registry.item_events().iter().map(|event| Firing {
        source: "an item spawn's `taken` event".to_string(),
        fires: event.fire.clone(),
    });
    let of_points = entities
        .iter_with_kind(ComponentKind::ItemSpawn)
        .filter_map(|(_, component)| {
            let ComponentValue::ItemSpawn(point) = component else {
                return None;
            };
            (!point.on_taken.is_empty()).then(|| Firing {
                source: "`on_taken` of an item spawn in the map".to_string(),
                fires: vec![point.on_taken.clone()],
            })
        });
    of_players.chain(of_scripts).chain(of_points).collect()
}

/// One message per step that a take or a sale reaches past a `wait` and whose
/// work a save would hold, in the order they are reached.
pub fn steps_a_quit_can_lose(
    registry: &DataRegistry,
    entities: &EntityRegistry,
    slots: &SlotTable,
) -> Vec<String> {
    let mut bodies: HashMap<&str, Vec<&NamedReaction>> = HashMap::new();
    for reaction in &registry.reactions {
        bodies.entry(&reaction.name).or_default().push(reaction);
    }
    let mut messages = Vec::new();
    let mut told = HashSet::new();
    for firing in take_and_sale_firings(registry, entities) {
        let fires = firing.fires.iter().map(|name| (name.as_str(), false));
        // A name is walked once before any `wait` and once past one.
        let mut pending: VecDeque<(&str, bool)> = fires.collect();
        let mut walked = HashSet::new();
        while let Some((name, late)) = pending.pop_front() {
            if !walked.insert((name, late)) {
                continue;
            }
            for &reaction in bodies.get(name).into_iter().flatten() {
                let mut lost = |step: String, primitive: &str, args: &serde_json::Value| {
                    if let Some(work) = saved_work(primitive, args, slots)
                        && told.insert((reaction as *const NamedReaction, step.clone()))
                    {
                        messages.push(format!(
                            "{step} of {} {work} after a `wait`, and {} runs it: a quit in between keeps what was taken or bought and loses that step",
                            reaction_label(reaction),
                            firing.source,
                        ));
                    }
                };
                match &reaction.descriptor {
                    // Fired by name, a `progress` does nothing.
                    ReactionDescriptor::Progress(_) => {}
                    ReactionDescriptor::Primitive(body) => {
                        if late {
                            let step = format!("`{}`", body.primitive);
                            lost(step, &body.primitive, &body.args);
                        }
                        let then = body.on_complete.as_deref();
                        pending.extend(then.map(|then| (then, late)));
                    }
                    ReactionDescriptor::Sequence(steps) => {
                        let mut late = late;
                        for (index, step) in steps.iter().enumerate() {
                            if matches!(step.id, SequenceTarget::Wait) {
                                late = true;
                            } else if let Some(fired) = step.fired_reaction() {
                                pending.push_back((fired, late));
                            } else if late {
                                let label = step_label(index, &step.primitive);
                                lost(label, &step.primitive, &step.args);
                            }
                        }
                    }
                }
            }
        }
    }
    messages
}

/// What a step does that a save holds, or `None` for a step that Continue would
/// undo in any case.
fn saved_work(primitive: &str, args: &serde_json::Value, slots: &SlotTable) -> Option<String> {
    if GRANTS.contains(&primitive) {
        return Some("changes what its player carries".to_string());
    }
    // The commands that write a slot name it alike.
    let slot = args.get("slot").and_then(serde_json::Value::as_str)?;
    let persists = slots.get(slot).is_some_and(|record| record.schema.persist);
    persists.then(|| format!("writes saved slot `{slot}`"))
}
