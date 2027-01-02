// What a press asks the host for. A button never does the thing: it names a
// transaction or a player request, and the host decides.
// See: context/lib/items.md §5 · context/lib/ui.md §4

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defense::HandleRef;
use crate::player_requests::PlayerRequestVocabulary;
use crate::transactions::TransactionVocabulary;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AskKind {
    Transaction,
    Request,
}

/// A transaction or a player request, by name. The kind is part of it, so the
/// two may share a name, with each other and with a reaction.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "HandleRef", into = "HandleRef")]
pub struct Ask {
    pub kind: AskKind,
    pub name: String,
}

impl Ask {
    pub fn transaction(name: impl Into<String>) -> Self {
        Self {
            kind: AskKind::Transaction,
            name: name.into(),
        }
    }

    pub fn request(name: impl Into<String>) -> Self {
        Self {
            kind: AskKind::Request,
            name: name.into(),
        }
    }

    /// Parse the handle either SDK lowers.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        HandleRef::from_json(value)?.try_into()
    }
}

impl fmt::Display for Ask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            AskKind::Transaction => write!(f, "transaction `{}`", self.name),
            AskKind::Request => write!(f, "player request `{}`", self.name),
        }
    }
}

impl TryFrom<HandleRef> for Ask {
    type Error = String;

    fn try_from(handle: HandleRef) -> Result<Self, String> {
        match handle {
            HandleRef::Transaction { name } => Ok(Self::transaction(name)),
            HandleRef::PlayerRequest { name } => Ok(Self::request(name)),
            other => Err(format!(
                "expected a transaction or player request handle, got {}",
                other.describe()
            )),
        }
    }
}

impl From<Ask> for HandleRef {
    fn from(ask: Ask) -> Self {
        match ask.kind {
            AskKind::Transaction => Self::Transaction { name: ask.name },
            AskKind::Request => Self::PlayerRequest { name: ask.name },
        }
    }
}

/// What a button's `onPress` or a dialog's `onCommit` sets off: a reaction or
/// reserved action, written as a bare name, or an ask, written as its handle.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "Value", into = "Value")]
pub enum PressTarget {
    Reaction(String),
    Ask(Ask),
}

impl PressTarget {
    pub fn from_json(value: &Value) -> Result<Self, String> {
        match value {
            Value::String(name) => Ok(Self::Reaction(name.clone())),
            other => Ask::from_json(other).map(Self::Ask),
        }
    }

    /// The name it fires, where it is no ask.
    pub fn reaction(&self) -> Option<&str> {
        match self {
            Self::Reaction(name) => Some(name),
            Self::Ask(_) => None,
        }
    }

    pub fn ask(&self) -> Option<&Ask> {
        match self {
            Self::Reaction(_) => None,
            Self::Ask(ask) => Some(ask),
        }
    }
}

impl From<&str> for PressTarget {
    fn from(name: &str) -> Self {
        Self::Reaction(name.to_string())
    }
}

impl From<String> for PressTarget {
    fn from(name: String) -> Self {
        Self::Reaction(name)
    }
}

impl From<Ask> for PressTarget {
    fn from(ask: Ask) -> Self {
        Self::Ask(ask)
    }
}

impl TryFrom<Value> for PressTarget {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, String> {
        Self::from_json(&value)
    }
}

impl From<PressTarget> for Value {
    fn from(target: PressTarget) -> Self {
        match target {
            PressTarget::Reaction(name) => Value::String(name),
            PressTarget::Ask(ask) => {
                let kind = match ask.kind {
                    AskKind::Transaction => "transaction",
                    AskKind::Request => "playerRequest",
                };
                serde_json::json!({ "kind": kind, "name": ask.name })
            }
        }
    }
}

/// Everything a mod registers that a press may ask for.
#[derive(Debug, Clone, Copy)]
pub struct AskVocabulary<'a> {
    pub transactions: &'a TransactionVocabulary,
    pub requests: &'a PlayerRequestVocabulary,
}

impl AskVocabulary<'_> {
    /// Check that `ask`, written at `path`, is registered.
    pub fn check(&self, path: &str, ask: &Ask) -> Result<(), String> {
        match ask.kind {
            AskKind::Transaction => self.transactions.check_name(path, &ask.name),
            AskKind::Request => self.requests.check_name(path, &ask.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_bare_name_fires_and_a_handle_asks_by_its_kind() {
        for (wire, target) in [
            (json!("buy"), PressTarget::from("buy")),
            (
                json!({ "kind": "transaction", "name": "buy" }),
                Ask::transaction("buy").into(),
            ),
            (
                json!({ "kind": "playerRequest", "name": "buy" }),
                Ask::request("buy").into(),
            ),
        ] {
            let parsed: PressTarget = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(parsed, target);
            assert_eq!(serde_json::to_value(parsed).unwrap(), wire);
        }
    }

    #[test]
    fn a_handle_nobody_can_ask_for_is_refused_by_what_it_is() {
        let error = PressTarget::from_json(&json!({ "kind": "status", "name": "burning" }))
            .expect_err("a status is not an ask");
        assert!(error.contains("status `burning`"), "{error}");
    }
}
