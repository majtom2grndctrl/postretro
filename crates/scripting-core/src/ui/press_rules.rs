// What a player's press may run: a button's `onPress` and a dialog's `onCommit`
// run on the presser's machine alone, so neither may change the game. This walks
// a press through every reaction it reaches and names each step that would.
// See: context/lib/ui.md §4

use std::collections::{HashMap, HashSet};
use std::fmt;

use postretro_entities::PressSource;
use postretro_entities::reactions::system_commands::{SystemReactionClass, SystemReactionKind};
use postretro_foundation::defense::PLAYER_DEFENSE_SLOT_PREFIX;
use postretro_foundation::resources::PLAYER_RESOURCE_SLOT_PREFIX;

use crate::data_descriptors::{NamedReaction, ReactionDescriptor, SequenceStep, SequenceTarget};
use crate::data_registry::DataRegistry;
use crate::reaction_dispatch::presentation_capture::REPLICATED_PRESENTATION_PRIMITIVES;
use crate::slot_table::{ReplicationScope, SlotSchema, SlotTable, StoreDeclarationSet};

use super::descriptor::{AnchoredTree, Widget};
use super::expressions::{visit_widgets, widget_label};

/// Whether a press may write a slot the host shares with everyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedSlotWrites {
    /// At the frontend, where a shared slot is a game option.
    Allowed,
    /// In a level, or on a machine that has joined a host.
    Refused,
}

/// Who a slot's value belongs to, as a press sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotOwner {
    ThisMachine,
    /// One value for every machine, which the host holds.
    Host,
    /// One value for each player, which the host holds.
    EachPlayer,
}

impl SlotOwner {
    pub fn of(schema: &SlotSchema) -> Self {
        match schema.network {
            _ if schema.per_owner => Self::EachPlayer,
            ReplicationScope::OwnerPrivatePlayer => Self::EachPlayer,
            ReplicationScope::SharedGlobal => Self::Host,
            ReplicationScope::None => Self::ThisMachine,
        }
    }

    /// Why a widget may not write `slot`, or `None` when it may. An undeclared
    /// slot belongs to nobody, and the write itself reports it.
    pub fn refusal(owner: Option<Self>, slot: &str, shared: SharedSlotWrites) -> Option<String> {
        match owner? {
            Self::ThisMachine => None,
            Self::EachPlayer => Some(format!(
                "writes per-player slot `{slot}`, which only the host may"
            )),
            Self::Host if shared == SharedSlotWrites::Allowed => None,
            Self::Host => Some(format!(
                "writes shared slot `{slot}`, which is the host's: a widget may set it only at the frontend, on a machine that has joined no host"
            )),
        }
    }
}

/// The declared owner of a slot: a mod's incoming stores, over the live table.
/// A resource or defense layer the manifest adds has no slot until it commits,
/// so its name alone says whose it is.
pub fn incoming_slot_owner<'a>(
    declarations: &'a StoreDeclarationSet,
    live: &'a SlotTable,
) -> impl Fn(&str) -> Option<SlotOwner> + 'a {
    let declared: HashMap<String, SlotOwner> = declarations
        .iter()
        .flat_map(|store| {
            store.records.iter().map(|(slot, record)| {
                (
                    format!("{}.{slot}", store.namespace),
                    SlotOwner::of(&record.schema),
                )
            })
        })
        .collect();
    move |slot| {
        declared
            .get(slot)
            .copied()
            .or_else(|| live_slot_owner(live, slot))
            .or_else(|| {
                [PLAYER_RESOURCE_SLOT_PREFIX, PLAYER_DEFENSE_SLOT_PREFIX]
                    .iter()
                    .any(|family| slot.starts_with(family))
                    .then_some(SlotOwner::EachPlayer)
            })
    }
}

pub fn live_slot_owner(live: &SlotTable, slot: &str) -> Option<SlotOwner> {
    live.get(slot).map(|record| SlotOwner::of(&record.schema))
}

/// Every button of a tree that fires a name.
pub fn button_sources(tree_name: &str, tree: &AnchoredTree) -> Vec<PressSource> {
    let mut sources = Vec::new();
    visit_widgets(&tree.root, &mut |path, widget| {
        if let Widget::Button(button) = widget {
            sources.push(PressSource {
                control: format!("{} of tree `{tree_name}`", widget_label(path, widget)),
                address: button.on_press.clone(),
            });
        }
    });
    sources
}

/// Every `onCommit` the reactions open a dialog with. Whatever fired the
/// reaction, the commit is a press on the machine the dialog opened on.
pub fn commit_sources<'a>(
    reactions: impl IntoIterator<Item = &'a NamedReaction>,
) -> Vec<PressSource> {
    let commit = |reaction: &NamedReaction, primitive: &str, args: &serde_json::Value| {
        if primitive != SystemReactionKind::ShowDialog.primitive_name() {
            return None;
        }
        let text = |key: &str| args.get(key).and_then(serde_json::Value::as_str);
        Some(PressSource {
            control: format!(
                "`onCommit` of dialog `{}`, opened by {}",
                text("tree").unwrap_or_default(),
                reaction_label(reaction)
            ),
            address: text("onCommit")?.to_string(),
        })
    };
    let mut sources = Vec::new();
    for reaction in reactions {
        match &reaction.descriptor {
            ReactionDescriptor::Primitive(body) => {
                sources.extend(commit(reaction, &body.primitive, &body.args));
            }
            ReactionDescriptor::Sequence(steps) => sources.extend(
                steps
                    .iter()
                    .filter_map(|step| commit(reaction, &step.primitive, &step.args)),
            ),
            ReactionDescriptor::Progress(_) => {}
        }
    }
    sources
}

/// One step a press may not run.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StepFault {
    reaction: String,
    step: String,
    rule: String,
}

impl fmt::Display for StepFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {} {}", self.step, self.reaction, self.rule)
    }
}

/// The reactions a press can reach, by name, with what it may do to a slot.
pub struct PressRules<'a> {
    bodies: HashMap<&'a str, Vec<&'a NamedReaction>>,
    slot_owner: Box<dyn Fn(&str) -> Option<SlotOwner> + 'a>,
}

impl<'a> PressRules<'a> {
    pub fn new(
        reactions: impl IntoIterator<Item = &'a NamedReaction>,
        slot_owner: impl Fn(&str) -> Option<SlotOwner> + 'a,
    ) -> Self {
        let mut bodies: HashMap<&str, Vec<&NamedReaction>> = HashMap::new();
        for reaction in reactions {
            bodies.entry(&reaction.name).or_default().push(reaction);
        }
        Self {
            bodies,
            slot_owner: Box::new(slot_owner),
        }
    }

    /// One message per source that a press would break the rules from, naming the
    /// control and every step at fault.
    pub fn faults<'s>(
        &self,
        sources: impl IntoIterator<Item = &'s PressSource>,
        shared: SharedSlotWrites,
    ) -> Vec<String> {
        sources
            .into_iter()
            .filter_map(|source| {
                let fault = self.press_fault(&source.address, shared)?;
                Some(format!("{}: {fault}", source.control))
            })
            .collect()
    }

    /// Every step at fault that `address` reaches: through each body of a name,
    /// `fire`, `onComplete`, and past a `wait`. `None` when the press may run.
    /// A name nothing here answers is not a fault; it may be another's to answer.
    pub fn press_fault(&self, address: &str, shared: SharedSlotWrites) -> Option<String> {
        let mut faults = Vec::new();
        let mut visited = HashSet::new();
        let mut pending = vec![address];
        while let Some(address) = pending.pop() {
            if !visited.insert(address) {
                continue;
            }
            for reaction in self.bodies.get(address).into_iter().flatten() {
                self.walk(reaction, shared, &mut faults, &mut pending);
            }
        }
        (!faults.is_empty()).then(|| {
            let faults: Vec<String> = faults.iter().map(StepFault::to_string).collect();
            faults.join(", and ")
        })
    }

    fn walk<'w>(
        &self,
        reaction: &'w NamedReaction,
        shared: SharedSlotWrites,
        faults: &mut Vec<StepFault>,
        pending: &mut Vec<&'w str>,
    ) {
        let mut check = |step: String, primitive: &str, args: &serde_json::Value| {
            if let Some(rule) = self.step_rule(primitive, args, shared) {
                faults.push(StepFault {
                    reaction: reaction_label(reaction),
                    step,
                    rule,
                });
            }
        };
        match &reaction.descriptor {
            // Fired by name, a `progress` does nothing.
            ReactionDescriptor::Progress(_) => {}
            ReactionDescriptor::Primitive(body) => {
                check(format!("`{}`", body.primitive), &body.primitive, &body.args);
                pending.extend(body.on_complete.as_deref());
            }
            ReactionDescriptor::Sequence(steps) => {
                for (index, step) in steps.iter().enumerate() {
                    match step.id {
                        SequenceTarget::Wait => {}
                        SequenceTarget::Fire => pending.extend(fired_name(step)),
                        _ => check(
                            format!("step {} (`{}`)", index + 1, step.primitive),
                            &step.primitive,
                            &step.args,
                        ),
                    }
                }
            }
        }
    }

    /// What is wrong with one step, or `None` when a press may run it.
    fn step_rule(
        &self,
        primitive: &str,
        args: &serde_json::Value,
        shared: SharedSlotWrites,
    ) -> Option<String> {
        const CHANGES_GAME: &str =
            "changes the game, which a press may not: only the host decides that";
        let Some(kind) = SystemReactionKind::from_primitive_name(primitive) else {
            // An entity step presents when it only writes lights, fog, emitters
            // or emissive surfaces.
            let presents = REPLICATED_PRESENTATION_PRIMITIVES.contains(&primitive);
            return (!presents).then(|| CHANGES_GAME.to_string());
        };
        match kind {
            SystemReactionKind::SetState
            | SystemReactionKind::AppendText
            | SystemReactionKind::BackspaceText
            | SystemReactionKind::ClearText => {
                let slot = args.get("slot").and_then(serde_json::Value::as_str)?;
                SlotOwner::refusal((self.slot_owner)(slot), slot, shared)
            }
            SystemReactionKind::LoadLevel
            | SystemReactionKind::RestartLevel
            | SystemReactionKind::ReturnToFrontend
            | SystemReactionKind::LeaveSession
            | SystemReactionKind::EndSession
            | SystemReactionKind::Checkpoint => None,
            _ => match kind.class() {
                SystemReactionClass::Presentation
                | SystemReactionClass::OpensMenu
                | SystemReactionClass::MachineLocal => None,
                SystemReactionClass::HostConsequence | SystemReactionClass::SlotWrite => {
                    Some(CHANGES_GAME.to_string())
                }
            },
        }
    }
}

fn fired_name(step: &SequenceStep) -> Option<&str> {
    step.args.get("event").and_then(serde_json::Value::as_str)
}

/// A reaction the author gave no name has only the one the SDK derived.
fn reaction_label(reaction: &NamedReaction) -> String {
    if reaction.unnamed {
        "an unnamed reaction".to_string()
    } else {
        format!("reaction `{}`", reaction.name)
    }
}

/// What one manifest brings to its press check.
pub struct IncomingPresses<'a> {
    pub trees: &'a [crate::data_descriptors::RegisteredUiTree],
    pub reactions: &'a [crate::data_registry::ScopedReaction],
    pub stores: &'a StoreDeclarationSet,
}

impl IncomingPresses<'_> {
    /// One error over every bad button and `onCommit` of the mod, judged over all
    /// its reactions whatever their `levels`, and, with a level loaded, over
    /// what each press would run there. A shared slot passes: where a mod's menu
    /// will open is not known, so the press reports that.
    pub fn fault(&self, installed: &DataRegistry, live: &SlotTable) -> Option<String> {
        let own = || self.reactions.iter().map(|scoped| &scoped.reaction);
        let mut sources: Vec<PressSource> = self
            .trees
            .iter()
            .flat_map(|registered| button_sources(&registered.name, &registered.tree))
            .collect();
        sources.extend(commit_sources(own()));
        let owner = incoming_slot_owner(self.stores, live);
        let mut faults = PressRules::new(own(), &owner).faults(&sources, SharedSlotWrites::Allowed);

        if let Some(composed) = installed.compose_reactions_over_level(self.reactions) {
            let rules = PressRules::new(&composed, &owner);
            faults.extend(rules.faults(&sources, SharedSlotWrites::Allowed));
            // The level's own controls were judged as it loaded. Only what this
            // manifest would newly break in them is its fault.
            let level = installed.level_press_sources();
            let before = PressRules::new(&installed.reactions, |slot: &str| {
                live_slot_owner(live, slot)
            })
            .faults(level, SharedSlotWrites::Refused);
            faults.extend(
                rules
                    .faults(level, SharedSlotWrites::Refused)
                    .into_iter()
                    .filter(|fault| !before.contains(fault)),
            );
        }
        let mut seen = HashSet::new();
        faults.retain(|fault| seen.insert(fault.clone()));
        refusal_message(&faults)
    }
}

/// The one error that names every control at fault, or `None` for none.
pub fn refusal_message(faults: &[String]) -> Option<String> {
    (!faults.is_empty()).then(|| {
        format!(
            "{} may not run what {} would: {}",
            if faults.len() == 1 {
                "a control".to_string()
            } else {
                format!("{} controls", faults.len())
            },
            if faults.len() == 1 {
                "its press"
            } else {
                "their presses"
            },
            faults.join("; ")
        )
    })
}
