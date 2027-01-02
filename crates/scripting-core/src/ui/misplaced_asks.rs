// Where a `fire` of a transaction or a player request is refused: in whatever
// runs with no press behind it. A trigger or a player event already has its
// player, so it acts for them rather than asking.
// See: context/lib/ui.md §4

use crate::data_descriptors::{
    CrossingDescriptor, Firing, NpcEventDescriptor, PlayerEventDescriptor, ReactionDescriptor,
    TriggerEventDescriptor,
};
use crate::data_registry::DataRegistry;
use crate::registry::{ComponentKind, ComponentValue, EntityRegistry};

use postretro_entities::SeamReactions;

use super::press_rules::{PressRules, fired_asks, reaction_label, step_label};

fn firing(source: impl Into<String>, fires: &[String]) -> Firing {
    Firing {
        source: source.into(),
        fires: fires.to_vec(),
    }
}

fn player_event(event: &PlayerEventDescriptor) -> Firing {
    firing(format!("player event `{}`", event.trigger), &event.fire)
}

fn crossing(crossing: &CrossingDescriptor) -> Firing {
    let source = match &crossing.slot {
        Some(slot) => format!("a crossing of `{slot}`"),
        None => "a crossing".to_string(),
    };
    firing(source, &crossing.fire)
}

fn npc_event(event: &NpcEventDescriptor) -> Firing {
    firing("an enemy event", &event.fire)
}

/// What the events of a manifest, or of a composed set, fire reactions from.
pub fn event_firings<'a>(
    trigger_events: &[TriggerEventDescriptor],
    player_events: impl IntoIterator<Item = &'a PlayerEventDescriptor>,
    crossings: impl IntoIterator<Item = &'a CrossingDescriptor>,
    npc_events: &[NpcEventDescriptor],
) -> Vec<Firing> {
    let triggers = trigger_events.iter().map(|event| {
        let TriggerEventDescriptor {
            tag, event, fire, ..
        } = event;
        firing(format!("trigger event `{event}` of tag `{tag}`"), fire)
    });
    triggers
        .chain(player_events.into_iter().map(player_event))
        .chain(crossings.into_iter().map(crossing))
        .chain(npc_events.iter().map(npc_event))
        .collect()
}

/// What the installed level's map and its own script fire reactions from.
pub fn level_firings(registry: &DataRegistry, entities: &EntityRegistry) -> Vec<Firing> {
    let mut firings = Vec::new();
    for kind in [
        ComponentKind::TriggerVolume,
        ComponentKind::Teleporter,
        ComponentKind::Seam,
        ComponentKind::ItemSpawn,
    ] {
        for (_, component) in entities.iter_with_kind(kind) {
            let (source, names) = match component {
                ComponentValue::TriggerVolume(trigger) => {
                    ("a trigger", vec![&trigger.on_fire, &trigger.on_exit])
                }
                ComponentValue::Teleporter(teleporter) => {
                    ("a teleporter", vec![&teleporter.on_teleport])
                }
                ComponentValue::Seam(seam) => {
                    let SeamReactions {
                        arrive,
                        waiting,
                        ready,
                        cancelled,
                    } = &seam.reactions;
                    ("a level seam", vec![arrive, waiting, ready, cancelled])
                }
                ComponentValue::ItemSpawn(point) => ("an item spawn", vec![&point.on_taken]),
                _ => continue,
            };
            let named = names.into_iter().filter(|name| !name.is_empty());
            let fires: Vec<String> = named.cloned().collect();
            firings.push(firing(format!("{source} in the map"), &fires));
        }
    }
    firings.extend(registry.level_crossings().iter().map(crossing));
    firings.extend(registry.level_player_events().iter().map(player_event));
    firings.extend(registry.level_npc_events.iter().map(npc_event));
    for event in registry.volume_trigger_events() {
        let source = format!("a trigger's `{}` event", event.event);
        firings.push(firing(source, &event.fire));
    }
    for event in registry.teleport_events() {
        let source = format!("a teleporter's `{}` event", event.event);
        firings.push(firing(source, &event.fire));
    }
    for event in registry.seam_events() {
        let source = format!("a level seam's `{}` event", event.event.name());
        firings.push(firing(source, &event.fire));
    }
    for event in registry.item_events() {
        firings.push(firing("an item spawn's `taken` event", &event.fire));
    }
    firings
}

/// One message per `fire` step that asks for something and that `firings`, a
/// level load or a kill count reaches.
pub fn misplaced_asks(rules: &PressRules<'_>, firings: &[Firing]) -> Vec<String> {
    const LEVEL_LOAD: &str = "levelLoad";
    let mut firings = firings.to_vec();
    firings.push(firing("a level load", &[LEVEL_LOAD.to_string()]));
    for reaction in rules.reactions() {
        if let ReactionDescriptor::Progress(progress) = &reaction.descriptor {
            let source = format!("the kill count of {}", reaction_label(reaction));
            firings.push(firing(source, std::slice::from_ref(&progress.fire)));
        }
    }
    let mut misplaced = Vec::new();
    for firing in &firings {
        for reaction in firing.fires.iter().flat_map(|name| rules.reached(name)) {
            for (index, ask) in fired_asks(reaction) {
                misplaced.push(format!(
                    "{} of {} asks for {ask}, and {} runs it",
                    step_label(index, "fire"),
                    reaction_label(reaction),
                    firing.source,
                ));
            }
        }
    }
    misplaced
}
