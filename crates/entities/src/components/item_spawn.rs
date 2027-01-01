//! Engine-owned configuration and live item state for a map-authored `item_spawn`.
//!
//! Resolved descriptor data stays outside the ECS component so the component
//! column remains pure serde-serializable POD state.
//!
//! See: context/lib/items.md §3 · context/lib/entity_model.md §2

use serde::{Deserialize, Serialize};

use crate::registry::EntityId;

/// A stateful map point that hands out a touchable item descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSpawnComponent {
    /// Canonical item descriptor name authored in the map's `item` KVP.
    pub item_name: String,
    /// When true (`start_empty "1"`), the point waits empty at level start
    /// until a `fire` command fills it.
    pub start_empty: bool,
    /// Live world item entity currently sitting on this point, if any.
    /// While that entity remains touchable in the world, `fire` is a no-op.
    pub active_item: Option<EntityId>,
    /// Set during post-dispatch level install once `item_name` resolves to a
    /// non-enemy descriptor carrying `components.touchable`.
    pub resolved: bool,
}
