// What a press of `use` would do for a player (`player.action.kind`).
// See: context/lib/items.md §5

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    None,
    /// Take an item.
    Item,
    /// Work a trigger or a seam.
    Use,
}

/// Author-facing names of every [`ActionKind`]. The engine-state catalog
/// declares its `player.action.kind` enum from this list.
pub const ACTION_KIND_NAMES: &[&str] = &[
    ActionKind::None.as_str(),
    ActionKind::Item.as_str(),
    ActionKind::Use.as_str(),
];

impl ActionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Item => "item",
            Self::Use => "use",
        }
    }
}
