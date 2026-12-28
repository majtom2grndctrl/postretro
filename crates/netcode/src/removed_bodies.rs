// What a replicated body was, kept past its removal so a contact that names it
// late still says what it struck.
// See: context/lib/networking.md §Presentation events vs. replicated state

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use postretro_net::wire::NetworkId;

/// Removed bodies one peer remembers. A contact names its body at most a round
/// trip and a flight after the removal; past this bound the oldest leaves
/// first, and a contact on it is one on a body unknown. An id is never
/// recycled, so a stale entry cannot name another body.
pub(crate) const MAX_REMOVED_BODIES: usize = 256;

/// The canonical names of the last [`MAX_REMOVED_BODIES`] bodies removed on
/// this peer. Host and client each hold their own, for the level alone.
#[derive(Debug, Default)]
pub(crate) struct RemovedBodies {
    names: HashMap<NetworkId, Arc<str>>,
    /// Removal order, oldest first.
    order: VecDeque<NetworkId>,
}

impl RemovedBodies {
    pub(crate) fn remember(&mut self, network_id: NetworkId, name: Arc<str>) {
        if self.names.insert(network_id, name).is_some() {
            return;
        }
        if self.order.len() == MAX_REMOVED_BODIES
            && let Some(oldest) = self.order.pop_front()
        {
            self.names.remove(&oldest);
        }
        self.order.push_back(network_id);
    }

    pub(crate) fn name(&self, network_id: NetworkId) -> Option<Arc<str>> {
        self.names.get(&network_id).cloned()
    }

    pub(crate) fn clear(&mut self) {
        self.names.clear();
        self.order.clear();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn len(&self) -> usize {
        debug_assert_eq!(self.names.len(), self.order.len());
        self.names.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_run_of_removals_keeps_only_the_newest_names() {
        let mut bodies = RemovedBodies::default();
        let removed = MAX_REMOVED_BODIES as u32 * 4;
        for id in 0..removed {
            // A second despawn of one identity spends no second place.
            bodies.remember(NetworkId(id), "grunt".into());
            bodies.remember(NetworkId(id), "grunt".into());
            assert!(bodies.len() <= MAX_REMOVED_BODIES);
        }
        assert_eq!(bodies.len(), MAX_REMOVED_BODIES);
        let oldest_kept = removed - MAX_REMOVED_BODIES as u32;
        assert_eq!(bodies.name(NetworkId(oldest_kept - 1)), None);
        assert_eq!(
            bodies.name(NetworkId(oldest_kept)).as_deref(),
            Some("grunt")
        );
        bodies.clear();
        assert_eq!(bodies.len(), 0);
        assert_eq!(bodies.name(NetworkId(removed - 1)), None);
    }
}
