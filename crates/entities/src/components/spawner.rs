//! Engine-owned configuration for a map-authored enemy spawner.
//!
//! The resolved descriptor deliberately lives outside the ECS component: every
//! component value is serde-serializable while descriptors are runtime data.
//!
//! See: context/lib/entity_model.md §2 (engine components)

use serde::{Deserialize, Serialize};

/// A stateless map point that may create `count` enemies whenever it is fired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnerComponent {
    /// Canonical descriptor name authored in the map's `archetype` KVP.
    pub archetype_name: String,
    /// Number of enemies created for each fire. Invalid load-time input becomes
    /// zero, preserving the map entity while making it inert.
    pub count: u32,
    /// Tags each spawned NPC carries, from the map's space-delimited
    /// `spawned_tags` KVP. The spawner's own `_tags` never pass to its spawns,
    /// so it can be addressed apart from its output. Empty spawns untagged NPCs.
    pub spawned_tags: Vec<String>,
    /// The map's `keep_corpse` flag applies to every enemy this spawner creates.
    #[serde(default)]
    pub keep_corpse: bool,
    /// Set during the post-dispatch level-install validation pass.
    pub resolved: bool,
}
