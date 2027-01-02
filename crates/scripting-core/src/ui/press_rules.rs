// What a player's press may run: a button's `onPress` and a dialog's `onCommit`
// run on the presser's machine alone, so neither may change the game; it may ask
// the host to. This walks a press through every reaction it reaches, names each
// step that would change the game, and collects what it asks for.
// See: context/lib/ui.md §4

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

use postretro_entities::reactions::system_commands::{SystemReactionClass, SystemReactionKind};
use postretro_entities::{Firing, PressSource};
use postretro_foundation::asks::{Ask, AskVocabulary, PressTarget};
use postretro_foundation::defense::PLAYER_DEFENSE_SLOT_PREFIX;
use postretro_foundation::resources::PLAYER_RESOURCE_SLOT_PREFIX;

use crate::data_descriptors::{NamedReaction, ReactionDescriptor, SequenceTarget};
use crate::data_registry::DataRegistry;
use crate::reaction_dispatch::presentation_capture::REPLICATED_PRESENTATION_PRIMITIVES;
use crate::slot_table::{ReplicationScope, SlotSchema, SlotTable, StoreDeclarationSet};

use super::descriptor::{AnchoredTree, Widget};
use super::expressions::{visit_widgets, widget_label};
use super::misplaced_asks::misplaced_asks;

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

/// Every button of a tree.
pub fn button_sources(tree_name: &str, tree: &AnchoredTree) -> Vec<PressSource> {
    let mut sources = Vec::new();
    visit_widgets(&tree.root, &mut |path, widget| {
        if let Widget::Button(button) = widget {
            sources.push(PressSource {
                control: format!("{} of tree `{tree_name}`", widget_label(path, widget)),
                target: button.on_press.clone(),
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
            target: PressTarget::from_json(args.get("onCommit")?).ok()?,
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

/// What to call to learn who owns a slot; `None` for one that does not exist.
type SlotOwnerLookup<'a> = Box<dyn Fn(&str) -> Option<SlotOwner> + 'a>;

/// The reactions a press can reach, by name, with what it may do to a slot and
/// what it may ask for.
pub struct PressRules<'a> {
    bodies: BTreeMap<&'a str, Vec<&'a NamedReaction>>,
    slot_owner: SlotOwnerLookup<'a>,
    asks: Option<AskVocabulary<'a>>,
}

impl<'a> PressRules<'a> {
    pub fn new(
        reactions: impl IntoIterator<Item = &'a NamedReaction>,
        slot_owner: impl Fn(&str) -> Option<SlotOwner> + 'a,
    ) -> Self {
        let mut bodies: BTreeMap<&str, Vec<&NamedReaction>> = BTreeMap::new();
        for reaction in reactions {
            bodies.entry(&reaction.name).or_default().push(reaction);
        }
        Self {
            bodies,
            slot_owner: Box::new(slot_owner),
            asks: None,
        }
    }

    /// Judge what a press asks for too: a name `asks` does not hold is a fault.
    pub fn answering(mut self, asks: AskVocabulary<'a>) -> Self {
        self.asks = Some(asks);
        self
    }

    pub(super) fn reactions(&self) -> impl Iterator<Item = &'a NamedReaction> {
        self.bodies.values().flatten().copied()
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
                let fault = self.press_fault(&source.target, shared)?;
                Some(format!("{}: {fault}", source.control))
            })
            .collect()
    }

    /// Everything the presses of `sources` can ask the host for.
    pub fn asks<'s>(&self, sources: impl IntoIterator<Item = &'s PressSource>) -> BTreeSet<Ask> {
        let mut asks = BTreeSet::new();
        for source in sources {
            match &source.target {
                PressTarget::Ask(ask) => {
                    asks.insert(ask.clone());
                }
                PressTarget::Reaction(name) => {
                    let steps = self.reached(name).into_iter().flat_map(fired_asks);
                    asks.extend(steps.map(|(_, ask)| ask));
                }
            }
        }
        asks
    }

    /// Every reaction `address` reaches: each body of a name, and what those
    /// reach through `fire`, `onComplete`, and past a `wait`. A name nothing here
    /// answers reaches nothing; it may be another's to answer.
    pub(super) fn reached<'n>(&self, address: &'n str) -> Vec<&'a NamedReaction>
    where
        'a: 'n,
    {
        let mut reached = Vec::new();
        let mut visited: HashSet<&'n str> = HashSet::new();
        let mut pending: Vec<&'n str> = vec![address];
        while let Some(address) = pending.pop() {
            if !visited.insert(address) {
                continue;
            }
            for &reaction in self.bodies.get(address).into_iter().flatten() {
                match &reaction.descriptor {
                    // Fired by name, a `progress` does nothing.
                    ReactionDescriptor::Progress(_) => {}
                    ReactionDescriptor::Primitive(body) => {
                        pending.extend(body.on_complete.as_deref());
                    }
                    ReactionDescriptor::Sequence(steps) => {
                        pending.extend(steps.iter().filter_map(|step| step.fired_reaction()));
                    }
                }
                reached.push(reaction);
            }
        }
        reached
    }

    /// Every step at fault that a press of `target` reaches, or `None` when it
    /// may run.
    fn press_fault(&self, target: &PressTarget, shared: SharedSlotWrites) -> Option<String> {
        let name = match target {
            PressTarget::Ask(ask) => return self.unregistered(ask),
            PressTarget::Reaction(name) => name,
        };
        let mut faults = Vec::new();
        for reaction in self.reached(name) {
            self.check_body(reaction, shared, &mut faults);
        }
        (!faults.is_empty()).then(|| {
            let faults: Vec<String> = faults.iter().map(StepFault::to_string).collect();
            faults.join(", and ")
        })
    }

    fn unregistered(&self, ask: &Ask) -> Option<String> {
        let asks = self.asks?;
        asks.check("onPress", ask)
            .err()
            .map(|_| format!("asks for {ask}, which `defineMod` does not register"))
    }

    fn check_body(
        &self,
        reaction: &NamedReaction,
        shared: SharedSlotWrites,
        faults: &mut Vec<StepFault>,
    ) {
        let mut fault = |step: String, rule: Option<String>| {
            faults.extend(rule.map(|rule| StepFault {
                reaction: reaction_label(reaction),
                step,
                rule,
            }));
        };
        match &reaction.descriptor {
            ReactionDescriptor::Progress(_) => {}
            ReactionDescriptor::Primitive(body) => fault(
                format!("`{}`", body.primitive),
                self.step_rule(&body.primitive, &body.args, shared),
            ),
            ReactionDescriptor::Sequence(steps) => {
                for (index, step) in steps.iter().enumerate() {
                    let rule = match step.id {
                        SequenceTarget::Wait => None,
                        SequenceTarget::Fire => {
                            step.fired_ask().and_then(|ask| self.unregistered(&ask))
                        }
                        _ => self.step_rule(&step.primitive, &step.args, shared),
                    };
                    fault(step_label(index, &step.primitive), rule);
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
            | SystemReactionKind::Checkpoint
            | SystemReactionKind::SaveRun => None,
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

/// Each `fire` step of a body that asks the host for something, by its index.
pub(crate) fn fired_asks(reaction: &NamedReaction) -> impl Iterator<Item = (usize, Ask)> {
    let steps = match &reaction.descriptor {
        ReactionDescriptor::Sequence(steps) => steps.as_slice(),
        _ => &[],
    };
    let steps = steps.iter().enumerate();
    steps.filter_map(|(index, step)| Some((index, step.fired_ask()?)))
}

pub(crate) fn step_label(index: usize, primitive: &str) -> String {
    format!("step {} (`{primitive}`)", index + 1)
}

/// A reaction the author gave no name has only the one the SDK derived.
pub(crate) fn reaction_label(reaction: &NamedReaction) -> String {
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
    /// What fires its reactions with no press behind it.
    pub firings: Vec<Firing>,
}

impl IncomingPresses<'_> {
    /// One error over every bad button and `onCommit` of the mod, and every
    /// `fire` that asks for something where nobody pressed. Each is judged over
    /// all the mod's reactions whatever their `levels`, and, with a level loaded,
    /// over what would run there. A shared slot passes: where a mod's menu will
    /// open is not known, so the press reports that.
    pub fn fault(&self, installed: &DataRegistry, live: &SlotTable) -> Option<String> {
        let own = || self.reactions.iter().map(|scoped| &scoped.reaction);
        let mut sources: Vec<PressSource> = self
            .trees
            .iter()
            .flat_map(|registered| button_sources(&registered.name, &registered.tree))
            .collect();
        sources.extend(commit_sources(own()));
        let owner = incoming_slot_owner(self.stores, live);
        let rules = PressRules::new(own(), &owner);
        let mut faults = rules.faults(&sources, SharedSlotWrites::Allowed);
        let mut misplaced = misplaced_asks(&rules, &self.firings);

        if let Some(composed) = installed.compose_reactions_over_level(self.reactions) {
            let rules = PressRules::new(&composed, &owner);
            faults.extend(rules.faults(&sources, SharedSlotWrites::Allowed));
            misplaced.extend(misplaced_asks(&rules, &self.firings));
            // The level's own controls and events were judged as it loaded. Only
            // what this manifest would newly break in them is its fault.
            let before = PressRules::new(&installed.reactions, |slot: &str| {
                live_slot_owner(live, slot)
            });
            let newly = |now: Vec<String>, before: Vec<String>| {
                now.into_iter().filter(move |fault| !before.contains(fault))
            };
            let level = installed.level_press_sources();
            faults.extend(newly(
                rules.faults(level, SharedSlotWrites::Refused),
                before.faults(level, SharedSlotWrites::Refused),
            ));
            let level = installed.level_firings();
            misplaced.extend(newly(
                misplaced_asks(&rules, level),
                misplaced_asks(&before, level),
            ));
        }
        refusal_message(&faults, &misplaced)
    }
}

/// The one error that names every control and every misplaced `fire` at fault, or
/// `None` for none.
pub fn refusal_message(faults: &[String], misplaced: &[String]) -> Option<String> {
    let distinct = |faults: &[String]| {
        let mut seen = HashSet::new();
        let mut faults = faults.to_vec();
        faults.retain(|fault| seen.insert(fault.clone()));
        faults
    };
    let (faults, misplaced) = (distinct(faults), distinct(misplaced));
    let controls = match faults.len() {
        0 => None,
        1 => Some("a control may not run what its press would".to_string()),
        count => Some(format!(
            "{count} controls may not run what their presses would"
        )),
    };
    let parts = [
        controls.map(|controls| format!("{controls}: {}", faults.join("; "))),
        (!misplaced.is_empty()).then(|| {
            format!(
                "only what a button or text entry runs may `fire` a transaction or player request: {}",
                misplaced.join("; ")
            )
        }),
    ];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::data_descriptors::SequenceStep;

    fn fires(name: &str, args: serde_json::Value) -> NamedReaction {
        NamedReaction {
            name: name.to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Sequence(vec![SequenceStep {
                id: SequenceTarget::Fire,
                primitive: "fire".to_string(),
                args,
            }]),
        }
    }

    #[test]
    fn a_press_offers_what_it_names_and_what_its_reactions_reach() {
        let ask = json!({ "ask": { "kind": "transaction", "name": "buy" } });
        let secret = json!({ "ask": { "kind": "transaction", "name": "openVault" } });
        let reactions = [
            fires("click", json!({ "event": "then" })),
            fires("then", ask),
            fires("unpressed", secret),
        ];
        let source = |target: PressTarget| PressSource {
            control: "button".to_string(),
            target,
        };
        let sources = [source("click".into()), source(Ask::request("wave").into())];
        let offered = PressRules::new(&reactions, |_: &str| None).asks(&sources);
        let expected = [Ask::transaction("buy"), Ask::request("wave")];
        assert_eq!(offered, BTreeSet::from(expected));
    }
}
