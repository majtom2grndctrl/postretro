//! Entities a script's reads pass over while everything else sees them.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use std::collections::HashSet;

use super::{EntityId, EntityRegistry};

impl EntityRegistry {
    /// Leave `entities` out of what a script reads, and out of nothing else,
    /// until the next call names others. A level's data script must not meet an
    /// entity that is alive only because a level change drew it early.
    pub fn hide_from_scripts(&mut self, entities: HashSet<EntityId>) {
        self.hidden_from_scripts = entities;
    }

    pub fn is_hidden_from_scripts(&self, id: EntityId) -> bool {
        self.hidden_from_scripts.contains(&id)
    }
}
