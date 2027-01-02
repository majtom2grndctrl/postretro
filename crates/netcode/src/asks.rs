// What a client's player asks the host for, sent and received, and the dialog
// commits that ask from a tree the host opened.
// See: context/lib/networking.md §Channel model · context/lib/items.md §5

use postretro_foundation::asks::{Ask, AskKind, PressTarget};
use postretro_net::wire;

use crate::{HostCommandQueues, NetEndpoint};

fn ask_to_wire(ask: Ask) -> wire::WireAsk {
    wire::WireAsk {
        kind: match ask.kind {
            AskKind::Transaction => wire::WireAskKind::Transaction,
            AskKind::Request => wire::WireAskKind::Request,
        },
        name: ask.name,
    }
}

fn ask_from_wire(ask: wire::WireAsk) -> Ask {
    Ask {
        kind: match ask.kind {
            wire::WireAskKind::Transaction => AskKind::Transaction,
            wire::WireAskKind::Request => AskKind::Request,
        },
        name: ask.name,
    }
}

pub(crate) fn commit_to_wire(commit: PressTarget) -> wire::WireCommit {
    match commit {
        PressTarget::Reaction(name) => wire::WireCommit::Reaction(name),
        PressTarget::Ask(ask) => wire::WireCommit::Ask(ask_to_wire(ask)),
    }
}

pub(crate) fn commit_from_wire(commit: wire::WireCommit) -> PressTarget {
    match commit {
        wire::WireCommit::Reaction(name) => PressTarget::Reaction(name),
        wire::WireCommit::Ask(ask) => PressTarget::Ask(ask_from_wire(ask)),
    }
}

impl NetEndpoint {
    /// Ask the host for something. Reliable and framed with the client's
    /// participation, so one sent in a level the player has left is dropped as
    /// it arrives. Outside participation nothing is sent. Returns whether it was.
    pub fn send_ask(&mut self, ask: Ask) -> bool {
        let Self::Client { client, .. } = self else {
            return false;
        };
        let ask = ask_to_wire(ask);
        if !client.is_participating() {
            return false;
        }
        if !ask.is_valid() {
            log::warn!(
                "[Netcode] `{}` was not asked for: a name on the wire is not blank and at most {} bytes",
                ask.name,
                wire::MAX_WEAPON_CUE_NAME_BYTES
            );
            return false;
        }
        client.send_input(wire::encode(&wire::ClientMessage::Ask(ask)));
        true
    }
}

impl HostCommandQueues {
    /// Keep what a client asked for until the host takes it. One whose name
    /// breaks the wire's bound is dropped, with one warning a client.
    pub(crate) fn keep_ask(&mut self, client_id: u64, ask: wire::WireAsk) {
        if self.leaving.contains(&client_id) {
            return;
        }
        if ask.is_valid() {
            self.asks.push((client_id, ask_from_wire(ask)));
        } else if self.malformed_askers.insert(client_id) {
            log::warn!("[Net] dropping asks from {client_id} whose name is blank or too long");
        }
    }

    /// Hear nothing more from a client whose final character is on its way: what
    /// it bought from here would be in no save.
    pub(crate) fn stop_hearing(&mut self, client_id: u64) {
        self.leaving.insert(client_id);
        self.asks.retain(|(asker, _)| *asker != client_id);
    }

    /// What clients asked for since this was last called, by client, in the order
    /// each arrived.
    pub fn take_asks(&mut self) -> Vec<(u64, Ask)> {
        std::mem::take(&mut self.asks)
    }
}

#[cfg(test)]
mod tests {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    use super::*;

    #[test]
    fn a_client_whose_asks_are_malformed_is_warned_of_once_a_connection() {
        let ask = |name: &str| wire::WireAsk {
            kind: wire::WireAskKind::Transaction,
            name: name.to_string(),
        };
        let mut queues = HostCommandQueues::default();
        let log = LogCapture::start();
        for _ in 0..3 {
            queues.keep_ask(7, ask(""));
            queues.keep_ask(7, ask("vend"));
            queues.keep_ask(8, ask(" "));
        }
        log.assert_logged_once(Level::Warn, "dropping asks from 7");
        log.assert_logged_once(Level::Warn, "dropping asks from 8");
        let kept = queues.take_asks();
        assert_eq!(kept, vec![(7, Ask::transaction("vend")); 3]);

        queues.remove_client(7);
        log.clear();
        queues.keep_ask(7, ask(""));
        log.assert_logged_once(Level::Warn, "dropping asks from 7");
    }
}
