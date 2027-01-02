//! What a press asks the host for, as it crosses the wire.
//! See: context/lib/networking.md §Channel model

use bitcode::{Decode, Encode};

use super::presentation_name_fits;

/// The two kinds of thing a player can ask for, which share no names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum WireAskKind {
    Transaction,
    Request,
}

/// One ask. By name, so the two machines need not agree on a registration order;
/// the host drops a name it does not know.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct WireAsk {
    pub kind: WireAskKind,
    pub name: String,
}

impl WireAsk {
    /// Whether its name is in the bound every name on the wire keeps.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        presentation_name_fits(&self.name)
    }
}

/// What the client does when the player commits a tree the host opened.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum WireCommit {
    /// Fires its own reaction of this name.
    Reaction(String),
    /// Asks the host.
    Ask(WireAsk),
}

impl WireCommit {
    /// Whether its name is in the bound every name on the wire keeps.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Reaction(name) => presentation_name_fits(name),
            Self::Ask(ask) => ask.is_valid(),
        }
    }
}
