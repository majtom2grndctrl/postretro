//! What players have asked the host for and the next tick has still to answer,
//! and what the engine has already warned about an ask.
//! See: context/lib/items.md §5

use std::collections::HashSet;

use postretro_foundation::asks::{Ask, AskKind};

use crate::player_key::PlayerKey;

/// How many of one player's asks wait for a tick. Past it the host drops them,
/// so a guest who sends without end costs the others nothing.
pub const MAX_WAITING_ASKS: usize = 64;

/// One ask and the player it is for: who pressed, never who is the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerAsk {
    pub player: PlayerKey,
    pub ask: Ask,
}

/// The asks of the running level, a guest's and the host's own alike, in the
/// order they arrived.
#[derive(Debug, Default)]
pub struct Asks {
    waiting: Vec<PlayerAsk>,
    /// Players whose asks past the bound were warned of.
    overflowed: HashSet<PlayerKey>,
    pub warnings: AskWarnings,
}

impl Asks {
    pub fn push(&mut self, player: PlayerKey, ask: Ask) {
        let waiting = self.waiting.iter().filter(|held| held.player == player);
        if waiting.count() >= MAX_WAITING_ASKS {
            if self.overflowed.insert(player) {
                log::warn!(
                    "[Asks] {player} asked for more than {MAX_WAITING_ASKS} things in one tick; the rest, {ask} first, are dropped"
                );
            }
            return;
        }
        self.waiting.push(PlayerAsk { player, ask });
    }

    /// Every ask nobody has answered, oldest first.
    pub fn take(&mut self) -> Vec<PlayerAsk> {
        std::mem::take(&mut self.waiting)
    }

    /// Drop what `player` still waits for: their character has been saved as it
    /// stood, so a sale now would be lost to it.
    pub fn forget(&mut self, player: PlayerKey) {
        self.waiting.retain(|held| held.player != player);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What has been warned about already: a held button may ask again and again.
#[derive(Debug, Default)]
pub struct AskWarnings {
    unheard: HashSet<String>,
    nothing_to_sell_in: HashSet<String>,
    unasked: HashSet<PlayerKey>,
    misplaced: HashSet<(String, usize)>,
}

impl AskWarnings {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// A player request was handled and nothing subscribes to it.
    pub fn unheard(&mut self, request: &str) {
        if self.unheard.insert(request.to_string()) {
            log::warn!(
                "[Asks] player request `{request}` did nothing: no player event here is `requested({request})`"
            );
        }
    }

    /// Something was asked for where no level is being played.
    pub fn no_level(&mut self, ask: &Ask) {
        match ask.kind {
            AskKind::Request => self.unheard(&ask.name),
            AskKind::Transaction => {
                if self.nothing_to_sell_in.insert(ask.name.clone()) {
                    log::warn!("[Asks] {ask} sold nothing: no level is being played");
                }
            }
        }
    }

    /// A guest asked for what no button or text entry of the host's names. Once
    /// a player, since the name is theirs to make up.
    pub fn unasked(&mut self, player: PlayerKey, ask: &Ask) {
        if self.unasked.insert(player) {
            log::warn!(
                "[Asks] {player} asked for {ask}, which no button or text entry here names; dropped"
            );
        }
    }

    /// A `fire` step asked for something and no press ran it.
    pub fn misplaced(&mut self, reaction: &str, step: usize, ask: &Ask) {
        if self.misplaced.insert((reaction.to_string(), step)) {
            log::error!(
                "[Scripting] reaction `{reaction}` step {step}: `fire` asks for {ask}, which only a button or text entry may do; nothing was asked"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use postretro_foundation::Seat;
    use postretro_test_log_capture::LogCapture;

    use super::*;

    #[test]
    fn asks_past_the_bound_drop_for_that_player_alone() {
        let (guest, host) = (PlayerKey::Seat(Seat(1)), PlayerKey::Seat(Seat(0)));
        let mut asks = Asks::default();
        let log = LogCapture::start();
        for index in 0..100 {
            asks.push(guest, Ask::request(format!("r{index}")));
        }
        asks.push(host, Ask::request("mine"));

        let taken = asks.take();
        let first: Vec<String> = (0..MAX_WAITING_ASKS).map(|i| format!("r{i}")).collect();
        let of = |player| {
            let held = taken.iter().filter(move |held| held.player == player);
            held.map(|held| held.ask.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(of(guest), first);
        assert_eq!(of(host), ["mine"]);
        log.assert_logged_once(log::Level::Warn, "are dropped");
    }

    #[test]
    fn a_player_who_has_left_waits_for_nothing() {
        let (gone, here) = (PlayerKey::Seat(Seat(1)), PlayerKey::Seat(Seat(0)));
        let mut asks = Asks::default();
        asks.push(gone, Ask::transaction("sale"));
        asks.push(here, Ask::transaction("sale"));
        asks.forget(gone);
        assert_eq!(asks.take().len(), 1);
    }
}
