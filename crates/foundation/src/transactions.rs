// What a mod sells: `defineTransaction({ cost, gives, when, credits })`
// declarations registered in `defineMod({ transactions })`.
// See: context/lib/items.md §4 · context/lib/scripting.md §2

use serde_json::{Map, Value};

use crate::data_descriptors::{AuthoredHandle, Credits, GiveDescriptor, NumberOrIr};
use crate::defense::{declaration_entry, list_entries};
use crate::ir::IrNode;

/// Maximum number of transactions a mod may register.
pub const MAX_DECLARED_TRANSACTIONS: usize = 256;

/// What a player pays and what they get. Data alone, so a button, a vending
/// machine and a paid door can share one.
#[derive(Debug, Clone, PartialEq)]
pub struct TransactionDescriptor {
    pub name: String,
    /// Resources and number slots, each at most once.
    pub cost: Vec<GiveDescriptor>,
    /// Never empty.
    pub gives: Vec<GiveDescriptor>,
    /// A Bool over the payer that must hold.
    pub when: Option<IrNode>,
    pub credits: Credits,
}

/// A mod's registered transactions, in registration order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TransactionVocabulary {
    pub transactions: Vec<TransactionDescriptor>,
}

impl TransactionVocabulary {
    pub fn get(&self, name: &str) -> Option<&TransactionDescriptor> {
        self.transactions.iter().find(|entry| entry.name == name)
    }

    /// Check a reference at `path`: the handle of a registered transaction.
    /// Returns its name.
    pub fn check_transaction(&self, path: &str, handle: &AuthoredHandle) -> Result<String, String> {
        let handle = handle.handle(path)?;
        let name = handle
            .expect_transaction()
            .map_err(|error| format!("`{path}`: {error}"))?;
        self.check_name(path, name)?;
        Ok(name.to_string())
    }

    /// Check that `name`, written at `path`, is registered.
    pub fn check_name(&self, path: &str, name: &str) -> Result<(), String> {
        if self.get(name).is_some() {
            return Ok(());
        }
        Err(format!(
            "`{path}`: transaction `{name}` is not registered in `defineMod({{ transactions }})`"
        ))
    }

    /// Parse the manifest's `transactions` array (absent when `None`). Every
    /// failure names its key path. Whether the resources, layers, weapons and
    /// slots it names exist is a later load check.
    pub fn from_manifest(transactions: Option<&Value>) -> Result<Self, String> {
        let entries = list_entries("transactions", transactions)?;
        let mut vocabulary = TransactionVocabulary::default();
        for (index, entry) in entries.iter().enumerate() {
            let path = format!("transactions[{index}]");
            if index >= MAX_DECLARED_TRANSACTIONS {
                return Err(format!(
                    "`{path}`: at most {MAX_DECLARED_TRANSACTIONS} transactions may be registered"
                ));
            }
            let (name, object) = declaration_entry(&path, entry, "transaction")?;
            if vocabulary.get(&name).is_some() {
                return Err(format!(
                    "`{path}`: transaction `{name}` is registered twice"
                ));
            }
            let transaction = parse_transaction(&path, name, object)?;
            vocabulary.transactions.push(transaction);
        }
        Ok(vocabulary)
    }
}

fn parse_transaction(
    path: &str,
    name: String,
    object: &Map<String, Value>,
) -> Result<TransactionDescriptor, String> {
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "kind" | "name" | "cost" | "gives" | "when" | "credits"
        ) {
            return Err(format!(
                "`{path}.{key}`: `defineTransaction` takes no option `{key}`"
            ));
        }
    }
    let cost = parse_entries(&format!("{path}.cost"), object.get("cost"))?;
    check_cost(&format!("{path}.cost"), &cost)?;
    let gives = parse_entries(&format!("{path}.gives"), object.get("gives"))?;
    if gives.is_empty() {
        return Err(format!(
            "`{path}.gives` must list something: a sale needs a count or a weapon to hand over"
        ));
    }
    Ok(TransactionDescriptor {
        name,
        cost,
        gives,
        when: parse_when(&format!("{path}.when"), object.get("when"))?,
        credits: parse_credits(&format!("{path}.credits"), object.get("credits"))?,
    })
}

fn parse_entries(path: &str, value: Option<&Value>) -> Result<Vec<GiveDescriptor>, String> {
    let entries = match value {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        // An empty Luau table has no sequence/map distinction.
        Some(Value::Object(fields)) if fields.is_empty() => return Ok(Vec::new()),
        Some(_) => return Err(format!("`{path}` must be a list")),
    };
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let path = format!("{path}[{index}]");
            let entry: GiveDescriptor = serde_json::from_value(entry.clone())
                .map_err(|error| format!("`{path}`: {error}"))?;
            entry.validate(&path).map_err(|error| error.to_string())?;
            Ok(entry)
        })
        .collect()
}

/// Hold a cost to what a player can pay: resources and number slots, each
/// once, and a literal above zero.
fn check_cost(path: &str, cost: &[GiveDescriptor]) -> Result<(), String> {
    for (index, entry) in cost.iter().enumerate() {
        let path = format!("{path}[{index}]");
        let refused = |what: &str| {
            Err(format!(
                "`{path}`: a cost lists resources and number slots, never {what}"
            ))
        };
        match entry {
            GiveDescriptor::Health { .. } => return refused("`player.health`"),
            GiveDescriptor::Layer { .. } => return refused("a defense layer"),
            GiveDescriptor::Weapon { .. } => return refused("a weapon"),
            GiveDescriptor::Resource { .. } | GiveDescriptor::Slot { .. } => {}
        }
        if let Some(NumberOrIr::Literal(amount)) = entry.amount() {
            if *amount <= 0.0 {
                return Err(format!("`{path}.amount` must be above zero, got {amount}"));
            }
            if matches!(entry, GiveDescriptor::Resource { .. }) && amount.fract() != 0.0 {
                return Err(format!(
                    "`{path}.amount` must be a whole number for a resource, got {amount}"
                ));
            }
        }
        if cost[..index]
            .iter()
            .any(|earlier| same_count(earlier, entry))
        {
            return Err(format!("`{path}`: this count is already in the cost"));
        }
    }
    Ok(())
}

fn same_count(a: &GiveDescriptor, b: &GiveDescriptor) -> bool {
    match (a, b) {
        (
            GiveDescriptor::Resource { resource: a, .. },
            GiveDescriptor::Resource { resource: b, .. },
        ) => a == b,
        (GiveDescriptor::Slot { slot: a, .. }, GiveDescriptor::Slot { slot: b, .. }) => a == b,
        _ => false,
    }
}

fn parse_when(path: &str, value: Option<&Value>) -> Result<Option<IrNode>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let node: IrNode = serde_json::from_value(value.clone())
        .map_err(|error| format!("`{path}` must be a Bool expression: {error}"))?;
    crate::weapon_activation::check_activation_ir_caps(&node)
        .map_err(|error| format!("`{path}` expression {error}"))?;
    Ok(Some(node))
}

fn parse_credits(path: &str, value: Option<&Value>) -> Result<Credits, String> {
    match value.filter(|value| !value.is_null()) {
        None => Ok(Credits::default()),
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|_| format!("`{path}` must be \"taker\" or \"everyone\", got {value}")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cash(amount: Value) -> Value {
        json!({ "kind": "resource", "resource": { "kind": "resource", "name": "cash" }, "amount": amount })
    }

    fn rejected(mut fields: Value) -> String {
        fields["kind"] = json!("transaction");
        fields["name"] = json!("sale");
        TransactionVocabulary::from_manifest(Some(&json!([fields])))
            .expect_err("the transaction must reject")
    }

    #[test]
    fn a_sale_without_a_cost_is_free_and_credits_the_payer() {
        let vocabulary = TransactionVocabulary::from_manifest(Some(&json!([
            { "kind": "transaction", "name": "gift", "gives": [cash(json!(5))] },
        ])))
        .unwrap();
        let gift = vocabulary.get("gift").unwrap();
        assert!(gift.cost.is_empty() && gift.when.is_none());
        assert_eq!(gift.credits, Credits::Taker);
        assert!(vocabulary.check_name("transact", "theft").is_err());
    }

    #[test]
    fn a_cost_that_cannot_be_paid_rejects_naming_its_key() {
        let layer = json!({ "kind": "defenseLayer", "name": "armor" });
        for (cost, key) in [
            (json!([cash(json!(0))]), "transactions[0].cost[0].amount"),
            (json!([cash(json!(-1))]), "transactions[0].cost[0].amount"),
            (json!([cash(json!(1.5))]), "transactions[0].cost[0].amount"),
            (
                json!([{ "kind": "slot", "slot": "skills.xp", "amount": 0 }]),
                "transactions[0].cost[0].amount",
            ),
            (
                json!([cash(json!(1)), cash(json!(2))]),
                "transactions[0].cost[1]",
            ),
            (
                json!([{ "kind": "health", "amount": 1 }]),
                "transactions[0].cost[0]",
            ),
            (
                json!([{ "kind": "layer", "layer": layer, "amount": 1 }]),
                "transactions[0].cost[0]",
            ),
            (
                json!([{ "kind": "weapon", "weapon": "shotgun" }]),
                "transactions[0].cost[0]",
            ),
        ] {
            let error = rejected(json!({ "cost": cost, "gives": [cash(json!(1))] }));
            assert!(error.contains(key), "{key}: {error}");
        }
        let error = rejected(json!({ "cost": [cash(json!(1))], "gives": [] }));
        assert!(error.contains("transactions[0].gives"), "{error}");
    }

    #[test]
    fn a_slot_may_cost_a_fraction() {
        let fields = json!([{
            "kind": "transaction", "name": "sale",
            "cost": [{ "kind": "slot", "slot": "skills.xp", "amount": 0.5 }],
            "gives": [cash(json!(1))],
        }]);
        assert!(TransactionVocabulary::from_manifest(Some(&fields)).is_ok());
    }
}
