// The host's accepts of this client's shots and switches, with the host tick
// each input was applied on.
// See: context/lib/networking.md §Combat authority

use std::collections::VecDeque;

use postretro_net::wire::{
    ActivationOutcome, NetworkId, ServerSwitchAccepted, WireActivationToken,
};

/// Accepts of each kind held: as many as the undrained activation outcomes.
const MAX_HELD_ACCEPTS: usize = 64;

/// A start the host accepted. `host_tick` is in the unit of a snapshot's server
/// tick: a reload record of `weapon` that starts before it is one the start cut,
/// and one that starts at it or later still runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationAccept {
    pub token: WireActivationToken,
    pub weapon: NetworkId,
    pub host_tick: u32,
}

/// The newest accepts, oldest first. Reading one does not take it: the outcome
/// queues that settle a shot or a switch are drained apart from these.
#[derive(Debug, Default)]
pub struct ClientAccepts {
    activations: VecDeque<ActivationAccept>,
    switches: VecDeque<ServerSwitchAccepted>,
}

fn hold<T>(accepts: &mut VecDeque<T>, accept: T) {
    if accepts.len() == MAX_HELD_ACCEPTS {
        accepts.pop_front();
    }
    accepts.push_back(accept);
}

impl ClientAccepts {
    pub fn activations(&self) -> impl DoubleEndedIterator<Item = &ActivationAccept> {
        self.activations.iter()
    }

    pub fn activation(&self, token: WireActivationToken) -> Option<&ActivationAccept> {
        self.activations()
            .rev()
            .find(|accept| accept.token == token)
    }

    pub fn switches(&self) -> impl DoubleEndedIterator<Item = &ServerSwitchAccepted> {
        self.switches.iter()
    }

    pub fn switch(&self, declaration_id: u32) -> Option<&ServerSwitchAccepted> {
        self.switches()
            .rev()
            .find(|accept| accept.declaration_id == declaration_id)
    }

    pub(crate) fn note_activation(&mut self, outcome: &ActivationOutcome) {
        if let ActivationOutcome::InitiationAccepted {
            token,
            weapon,
            host_tick,
        } = *outcome
        {
            hold(
                &mut self.activations,
                ActivationAccept {
                    token,
                    weapon,
                    host_tick,
                },
            );
        }
    }

    pub(crate) fn note_switch(&mut self, accepted: ServerSwitchAccepted) {
        hold(&mut self.switches, accepted);
    }

    pub(crate) fn clear(&mut self) {
        self.activations.clear();
        self.switches.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientTimeSync, SwitchOutcome};

    fn token(start_tick: u32) -> WireActivationToken {
        WireActivationToken {
            lane: 0,
            start_tick,
        }
    }

    fn accepted(start_tick: u32, host_tick: u32) -> ActivationOutcome {
        ActivationOutcome::InitiationAccepted {
            token: token(start_tick),
            weapon: NetworkId(3),
            host_tick,
        }
    }

    // The app reads an accept's host tick after the queues that settle the shot
    // and the switch have been drained, and only an accept is one.
    #[test]
    fn accepts_outlive_the_outcome_drains_and_name_their_host_tick() {
        let mut time_sync = ClientTimeSync::new();
        time_sync.retain_activation_outcomes(vec![
            accepted(10, 40),
            ActivationOutcome::InitiationRejected {
                token: token(12),
                recovery_ticks: 1,
            },
        ]);
        let switch = ServerSwitchAccepted {
            declaration_id: 5,
            slot: 2,
            host_tick: 44,
        };
        time_sync.retain_switch_outcome(SwitchOutcome::Accepted(switch));
        time_sync.retain_switch_outcome(SwitchOutcome::Refused(
            postretro_net::wire::ServerSwitchRefused {
                declaration_id: 6,
                slot: 1,
            },
        ));
        assert_eq!(time_sync.drain_activation_outcomes().count(), 2);
        assert_eq!(time_sync.drain_switch_outcomes().count(), 2);

        assert_eq!(
            time_sync.accepts.activation(token(10)),
            Some(&ActivationAccept {
                token: token(10),
                weapon: NetworkId(3),
                host_tick: 40,
            })
        );
        assert_eq!(time_sync.accepts.activation(token(12)), None);
        assert_eq!(time_sync.accepts.switch(5), Some(&switch));
        assert_eq!(time_sync.accepts.switch(6), None);
    }

    #[test]
    fn a_full_store_drops_its_oldest_accept() {
        let mut accepts = ClientAccepts::default();
        for tick in 0..=MAX_HELD_ACCEPTS as u32 {
            accepts.note_activation(&accepted(tick, tick));
        }
        assert_eq!(accepts.activations().count(), MAX_HELD_ACCEPTS);
        assert_eq!(accepts.activation(token(0)), None);
        assert!(accepts.activation(token(1)).is_some());
    }
}
