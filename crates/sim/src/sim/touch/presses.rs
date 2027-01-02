//! The button edges a touch pass answers, by player.

use std::collections::HashMap;

use crate::trigger_system::PlayerId;

/// Who pressed what on one tick. Triggers and seams read `use_pressed` too.
#[derive(Debug, Clone, Default)]
pub struct TouchPresses {
    pub use_pressed: HashMap<PlayerId, bool>,
    pub drop_pressed: HashMap<PlayerId, bool>,
    pub trade_pressed: HashMap<PlayerId, bool>,
}

impl TouchPresses {
    /// Add what `player` pressed to what they already had this tick.
    pub fn press(&mut self, player: PlayerId, use_: bool, drop: bool, trade: bool) {
        for (edges, pressed) in [
            (&mut self.use_pressed, use_),
            (&mut self.drop_pressed, drop),
            (&mut self.trade_pressed, trade),
        ] {
            if pressed {
                edges.insert(player, true);
            }
        }
    }

    pub(crate) fn uses(&self, player: PlayerId) -> bool {
        self.use_pressed.get(&player).copied().unwrap_or(false)
    }

    pub(crate) fn drops(&self, player: PlayerId) -> bool {
        self.drop_pressed.get(&player).copied().unwrap_or(false)
    }

    pub(crate) fn trades(&self, player: PlayerId) -> bool {
        self.trade_pressed.get(&player).copied().unwrap_or(false)
    }
}
