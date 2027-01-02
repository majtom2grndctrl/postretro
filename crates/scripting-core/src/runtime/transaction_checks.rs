// Load checks of what a mod sells: what each transaction lists, and every
// reaction and player event that names one.
// See: context/lib/items.md §4

use crate::data_descriptors::{
    EntityTypeDescriptor, PlayerEventDescriptor, PlayerEventTrigger, ReactionDescriptor,
    ScopedReaction,
};
use postretro_foundation::AuthoredHandle;
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::resources::ResourceVocabulary;
use postretro_foundation::transactions::TransactionVocabulary;

use super::give_checks::check_give_references;

/// A manifest's transactions and everything they name or that names them.
pub(crate) struct IncomingTransactions<'a> {
    pub(crate) transactions: &'a TransactionVocabulary,
    pub(crate) entities: &'a [EntityTypeDescriptor],
    pub(crate) defense: &'a DefenseVocabulary,
    pub(crate) resources: &'a ResourceVocabulary,
    pub(crate) reactions: &'a [ScopedReaction],
    pub(crate) player_events: &'a [PlayerEventDescriptor],
}

impl IncomingTransactions<'_> {
    /// Check every reference, naming the failing key path.
    pub(crate) fn check(&self) -> Result<(), String> {
        for (index, transaction) in self.transactions.transactions.iter().enumerate() {
            for (key, list) in [("cost", &transaction.cost), ("gives", &transaction.gives)] {
                check_give_references(
                    &format!("transactions[{index}].{key}"),
                    list,
                    self.entities,
                    self.defense,
                    self.resources,
                )?;
            }
        }
        for (index, scoped) in self.reactions.iter().enumerate() {
            let path = format!("reactions[{index}]");
            match &scoped.reaction.descriptor {
                ReactionDescriptor::Primitive(primitive) => {
                    self.check_step(&path, &primitive.primitive, &primitive.args)?;
                }
                ReactionDescriptor::Sequence(steps) => {
                    for (position, step) in steps.iter().enumerate() {
                        let path = format!("{path}.steps[{position}]");
                        self.check_step(&path, &step.primitive, &step.args)?;
                    }
                }
                ReactionDescriptor::Progress(_) => {}
            }
        }
        for event in self.player_events {
            if let PlayerEventTrigger::Transacted {
                transaction: Some(name),
            }
            | PlayerEventTrigger::Refused {
                transaction: Some(name),
                ..
            } = &event.trigger
            {
                let path = format!("playerEvents[{}].transaction", event.authored_index);
                self.transactions.check_name(&path, name)?;
            }
        }
        Ok(())
    }

    fn check_step(
        &self,
        path: &str,
        primitive: &str,
        args: &serde_json::Value,
    ) -> Result<(), String> {
        if primitive != "transact" {
            return Ok(());
        }
        let handle = AuthoredHandle(args.get("transaction").cloned().unwrap_or_default());
        self.transactions
            .check_transaction(&format!("{path}.args.transaction"), &handle)
            .map(drop)
    }
}
