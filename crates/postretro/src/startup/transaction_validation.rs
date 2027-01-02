//! Drop a level script's reactions that sell what the mod does not.
//! See: context/lib/items.md §4

use postretro_entities::DataRegistry;
use postretro_scripting_core::data_descriptors::ReactionDescriptor;
use postretro_sim::validate_transaction_reference_args as check;

/// Runs as a level installs, and never on a hot reload: a sale looks its
/// transaction up when it is asked for, so one that a reload takes away is
/// refused there, and one that a later reload brings back sells again.
pub(super) fn validate_sold_transactions(data: &mut DataRegistry) {
    for index in 0..data.reactions.len() {
        let reaction = &data.reactions[index];
        let sold = &data.transactions;
        let checked = match &reaction.descriptor {
            ReactionDescriptor::Primitive(body) => check(&body.primitive, &body.args, sold),
            ReactionDescriptor::Sequence(steps) => steps
                .iter()
                .try_for_each(|step| check(&step.primitive, &step.args, sold)),
            ReactionDescriptor::Progress(_) => Ok(()),
        };
        if let Err(error) = checked {
            data.report_fault(
                log::Level::Error,
                format_args!(
                    "[Scripting] reaction `{}`: {error}. Dropping the reaction",
                    reaction.name
                ),
            );
            data.reactions[index].descriptor = ReactionDescriptor::Sequence(Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use postretro_entities::{NamedReaction, PrimitiveDescriptor};
    use postretro_foundation::transactions::TransactionVocabulary;
    use postretro_test_log_capture::LogCapture;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_reaction_that_sells_an_unregistered_transaction_is_dropped_by_name() {
        let gives = json!([{ "kind": "health", "amount": 1.0 }]);
        let manifest = json!([{ "kind": "transaction", "name": "buyKit", "gives": gives }]);
        let mut data = DataRegistry::new();
        data.transactions = TransactionVocabulary::from_manifest(Some(&manifest))
            .unwrap()
            .into();
        for sold in ["buyKit", "buyMoon"] {
            data.reactions.push(NamedReaction {
                name: format!("sells-{sold}"),
                unnamed: false,
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "transact".into(),
                    kind: None,
                    tag: None,
                    target: Some("@activators".into()),
                    on_complete: None,
                    args: json!({ "transaction": { "kind": "transaction", "name": sold } }),
                }),
            });
        }
        let log = LogCapture::start();
        validate_sold_transactions(&mut data);
        let dropped = |index: usize| matches!(&data.reactions[index].descriptor, ReactionDescriptor::Sequence(steps) if steps.is_empty());
        assert!(!dropped(0));
        assert!(dropped(1));
        log.assert_logged_once(log::Level::Error, "sells-buyMoon");
    }
}
