// A widget prop computed from state: an IR tree standing where a slot bind, a
// predicate or a `disabled` flag would. See: context/lib/ui.md §3

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::ir::IrNode;

/// Prefix of the name an expression's value takes in the UI's slot snapshot. No
/// declared slot can hold a NUL, so a result never shadows one.
const RESULT_KEY_PREFIX: &str = "\0expression:";

/// An authored expression on a widget prop. Its wire form is the bare IR node
/// (`{ "op": "ge", … }`), so it sits where a `{ slot }` source would and keeps
/// flat siblings such as `format`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "IrNode", into = "IrNode")]
pub struct UiExpression {
    node: IrNode,
    result_key: Arc<str>,
}

impl UiExpression {
    pub fn node(&self) -> &IrNode {
        &self.node
    }

    /// Where the frame's slot snapshot holds this expression's value. Equal
    /// expressions share one key, so each is evaluated once a frame.
    pub fn result_key(&self) -> &str {
        &self.result_key
    }
}

impl From<IrNode> for UiExpression {
    fn from(node: IrNode) -> Self {
        // Serializing a closed tree of scalars cannot fail.
        let wire = serde_json::to_string(&node).unwrap_or_default();
        Self {
            result_key: format!("{RESULT_KEY_PREFIX}{wire}").into(),
            node,
        }
    }
}

impl From<UiExpression> for IrNode {
    fn from(expression: UiExpression) -> Self {
        expression.node
    }
}

impl PartialEq for UiExpression {
    fn eq(&self, other: &Self) -> bool {
        self.result_key == other.result_key
    }
}

/// A button's or slider's `disabled`: a fixed flag, or a Bool expression read
/// each frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Disabled {
    Fixed(bool),
    When(UiExpression),
}

impl Default for Disabled {
    fn default() -> Self {
        Disabled::Fixed(false)
    }
}

impl Disabled {
    /// `skip_serializing_if`: a widget that is never disabled omits the key.
    pub(super) fn is_never(&self) -> bool {
        matches!(self, Disabled::Fixed(false))
    }
}
