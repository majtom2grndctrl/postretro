//! Engine-owned configuration and live item state for an item point: a
//! map-authored `item_spawn`, or an item placed by its own classname.
//!
//! Resolved descriptor data stays outside the ECS component so the component
//! column remains pure serde-serializable POD state.
//!
//! See: context/lib/items.md §3 · context/lib/entity_model.md §2

use postretro_foundation::ItemSpawns;
use serde::{Deserialize, Serialize};

use crate::registry::EntityId;
use crate::taker::Taker;

/// A stateful map point that hands out a touchable item descriptor.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ItemSpawnComponent {
    /// Canonical item descriptor name: the map's `item` KVP, or the classname
    /// of an item placed by its own.
    pub item_name: String,
    /// When true (`start_empty "1"`), the point waits empty at level start
    /// until a `fire` command fills it.
    pub start_empty: bool,
    pub keys: ItemPointKeys,
    pub price: PointPrice,
    /// The reaction each take fires; empty for none.
    pub on_taken: String,
    /// Live world item entity currently sitting on this point, if any.
    /// While that entity remains touchable in the world, `fire` makes no other.
    pub active_item: Option<EntityId>,
    /// Set during post-dispatch level install once `item_name` resolves to a
    /// non-enemy descriptor carrying `components.touchable`.
    pub resolved: bool,
    /// The takes that nothing has undone since: at most one where the first
    /// player has the item, one for each taker where every player may.
    pub takes: Vec<ItemTake>,
}

/// The `itemSpawns` keys a point names for itself. One it leaves blank reads
/// the mod's, as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ItemPointKeys {
    pub respawn_ms: Option<f32>,
    pub per_player: Option<bool>,
    pub keep_taken: Option<bool>,
}

impl ItemPointKeys {
    pub fn over(self, game: ItemSpawns) -> ItemSpawns {
        ItemSpawns {
            respawn_ms: self.respawn_ms.unwrap_or(game.respawn_ms),
            per_player: self.per_player.unwrap_or(game.per_player),
            keep_taken: self.keep_taken.unwrap_or(game.keep_taken),
        }
    }
}

/// What a point asks for its item, paid by whoever takes it from there.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PointPrice {
    #[default]
    Free,
    Asks {
        amount: u32,
        resource: String,
    },
    /// The map's price cannot be read. The point stays empty rather than give
    /// its item away.
    Unreadable,
}

/// One take of a point's item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemTake {
    pub taker: Taker,
    /// Ticks since, for `respawn_ms`.
    pub waited_ticks: u32,
    /// Its taker is gone and it is forgotten, but there was no room in the
    /// registry to put the item back yet.
    pub released: bool,
}
