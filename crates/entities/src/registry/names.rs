// Shared copies of the names presentation carries per hit: weapons, damage
// types and bodies.
// See: context/lib/entity_model.md §8

use std::collections::HashSet;
use std::sync::Arc;

/// Names kept shared. A mod's own descriptors stay far below it; past it a new
/// name is still answered, unshared, so names off the wire cannot grow it.
const MAX_SHARED_NAMES: usize = 4096;

#[derive(Debug, Clone, Default)]
pub(super) struct NameTable {
    names: HashSet<Arc<str>>,
}

impl NameTable {
    pub(super) fn known(&self, name: &str) -> Option<Arc<str>> {
        self.names.get(name).cloned()
    }

    pub(super) fn intern(&mut self, name: &str) -> Arc<str> {
        if let Some(known) = self.known(name) {
            return known;
        }
        let shared: Arc<str> = name.into();
        if self.names.len() < MAX_SHARED_NAMES {
            self.names.insert(Arc::clone(&shared));
        }
        shared
    }
}
