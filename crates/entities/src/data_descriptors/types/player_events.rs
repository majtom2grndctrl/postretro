// Data-context descriptors: player events (`players().on`).
// See: context/lib/scripting.md §12 (Player events)

use postretro_foundation::ir::IrNode;

/// The edge of a player's condition a player event fires on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerEventEdge {
    /// `becomes(cond)`: false → true.
    Becomes,
    /// `ceases(cond)`: true → false.
    Ceases,
}

impl PlayerEventEdge {
    pub fn from_wire(word: &str) -> Option<Self> {
        match word {
            "becomes" => Some(Self::Becomes),
            "ceases" => Some(Self::Ceases),
            _ => None,
        }
    }

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Becomes => "becomes",
            Self::Ceases => "ceases",
        }
    }
}

/// What a player event fires on: an edge of a per-player condition, or a
/// discrete source. Discrete sources carry no condition and keep no
/// edge memory.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEventTrigger {
    /// `becomes(cond)` / `ceases(cond)`.
    Edge {
        edge: PlayerEventEdge,
        /// A Bool fluent expression. Plain per-player reads bind to the
        /// player being evaluated.
        condition: IrNode,
    },
    /// `assistReceived()`: an assist completed on this player, the target.
    AssistReceived,
    /// `assistGiven()`: this player completed an assist, the helper.
    AssistGiven,
    /// `pickedUp(item?)`: this player took an item, after its gives landed.
    /// `None` hears every item.
    PickedUp { item: Option<String> },
    /// `shotFired(weapon?)`: this player shot or swung. `None` hears every
    /// weapon.
    ShotFired { weapon: Option<String> },
    /// `transacted(transaction?)`: this player paid, and a sale went through.
    /// `None` hears every sale, one off a shelf among them.
    Transacted { transaction: Option<String> },
    /// `refused(what?)`: this player tried to buy and nothing was sold. At most
    /// one of the two is set; with neither it hears every refusal.
    Refused {
        transaction: Option<String>,
        item: Option<String>,
    },
    /// `requested(request, { when? })`: this player asked for it from a button
    /// or a text entry.
    Requested {
        request: String,
        /// A Bool over that player, read as the ask is handled.
        when: Option<IrNode>,
    },
}

impl PlayerEventTrigger {
    /// The Bool over the player it reads, by its key in the entry.
    pub fn expression(&self) -> Option<(&'static str, &IrNode)> {
        match self {
            Self::Edge { condition, .. } => Some(("condition", condition)),
            Self::Requested { when, .. } => when.as_ref().map(|when| ("when", when)),
            _ => None,
        }
    }

    /// The wire `edge` word.
    pub const fn as_wire(&self) -> &'static str {
        match self {
            Self::Edge { edge, .. } => edge.as_wire(),
            Self::AssistReceived => "assistReceived",
            Self::AssistGiven => "assistGiven",
            Self::PickedUp { .. } => "pickedUp",
            Self::ShotFired { .. } => "shotFired",
            Self::Transacted { .. } => "transacted",
            Self::Refused { .. } => "refused",
            Self::Requested { .. } => "requested",
        }
    }
}

/// As a script spells it, for diagnostics.
impl std::fmt::Display for PlayerEventTrigger {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let of = match self {
            Self::PickedUp { item } => item.as_deref(),
            Self::ShotFired { weapon } => weapon.as_deref(),
            Self::Transacted { transaction } => transaction.as_deref(),
            Self::Refused { transaction, item } => transaction.as_deref().or(item.as_deref()),
            Self::Requested { request, .. } => Some(request.as_str()),
            Self::Edge { .. } | Self::AssistReceived | Self::AssistGiven => None,
        };
        write!(formatter, "{}({})", self.as_wire(), of.unwrap_or_default())
    }
}

/// `players().on(trigger, fire, { levels? })`, returned under a
/// `playerEvents` manifest key. Wire: `{ edge, condition, fire, levels? }`
/// for `becomes` / `ceases`; `{ edge, fire, levels? }` for a discrete source,
/// which takes no condition, with `item?` beside it for `pickedUp` and
/// `weapon?` for `shotFired`: a descriptor's canonical name. `transaction?` is
/// beside `transacted`, and `transaction?` or `item?` beside `refused`, so that
/// one name on both does not confuse them. `requested` carries `request`, its
/// request's name, and `when?`. `levels` scopes a `ModManifest`
/// entry; a level script's entry carrying it is skipped at parse with a
/// warning, and its siblings install.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerEventDescriptor {
    pub trigger: PlayerEventTrigger,
    pub fire: Vec<String>,
    pub levels: Vec<String>,
    /// The entry's position in its authored `playerEvents` array, counted
    /// from 0 in both runtimes. Diagnostics only — not part of the entry's
    /// content: a skipped sibling leaves later survivors at their authored
    /// positions, and edge memory and dedupe key on `trigger`.
    pub authored_index: usize,
}

/// Where a composed player event was declared, for diagnostics that name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEventSource {
    /// `ModManifest.playerEvents[index]`.
    ModGlobal { index: usize },
    /// `setupLevel().playerEvents[index]`.
    Level { index: usize },
}

impl std::fmt::Display for PlayerEventSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ModGlobal { index } => write!(formatter, "ModManifest.playerEvents[{index}]"),
            Self::Level { index } => write!(formatter, "setupLevel().playerEvents[{index}]"),
        }
    }
}

/// One active player event after composition, in composed order.
#[derive(Debug, Clone, PartialEq)]
pub struct ComposedPlayerEvent {
    pub descriptor: PlayerEventDescriptor,
    pub source: PlayerEventSource,
}
