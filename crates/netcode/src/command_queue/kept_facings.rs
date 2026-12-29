// The facing every received command carried, kept past playout so a strike's
// declaration is judged by the yaw its client swung at.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use std::collections::VecDeque;

use super::{ClientCommandState, HostCommandQueues};
use crate::prediction::client_tick_le;

/// Commands kept per client, about a minute: the longest window at unit speed
/// and the time its shot stays open after. A declaration past it is refused.
const KEPT_FACINGS: usize = 4096;

/// A command's facing yaw and the teleport frame it was sampled in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct KeptFacing {
    pub yaw: f32,
    pub teleport_yaw_stamp: f32,
}

#[derive(Debug, Default)]
pub(super) struct KeptFacings {
    /// Ascending by client tick, across the tick wrap.
    facings: VecDeque<(u32, KeptFacing)>,
}

impl KeptFacings {
    /// Keep a sanitized command's facing at intake, so a catch-up trim that
    /// drops the command leaves it. A repeated tick keeps its first.
    pub(super) fn observe(&mut self, client_tick: u32, facing: KeptFacing) {
        if self
            .facings
            .back()
            .is_some_and(|&(newest, _)| client_tick_le(client_tick, newest))
        {
            return;
        }
        if self.facings.len() == KEPT_FACINGS {
            self.facings.pop_front();
        }
        self.facings.push_back((client_tick, facing));
    }

    /// The facing of the command for exactly `client_tick`, if it was received.
    fn at(&self, client_tick: u32) -> Option<KeptFacing> {
        let after = self
            .facings
            .partition_point(|&(tick, _)| client_tick_le(tick, client_tick));
        let &(tick, facing) = self.facings.get(after.checked_sub(1)?)?;
        (tick == client_tick).then_some(facing)
    }
}

impl ClientCommandState {
    /// Whether the stream has resolved or passed `client_tick`.
    fn reached(&self, client_tick: u32) -> bool {
        self.resolved_cursor
            .is_some_and(|cursor| client_tick_le(client_tick, cursor))
    }
}

impl HostCommandQueues {
    pub(crate) fn kept_facing(&self, client_id: u64, client_tick: u32) -> Option<KeptFacing> {
        self.clients.get(&client_id)?.kept_facings.at(client_tick)
    }

    /// Whether the host has resolved `client_id`'s tick `client_tick`, or
    /// passed it. A client that sends nothing reaches none.
    pub(crate) fn has_reached(&self, client_id: u64, client_tick: u32) -> bool {
        self.clients
            .get(&client_id)
            .is_some_and(|state| state.reached(client_tick))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facing(yaw: f32) -> KeptFacing {
        KeptFacing {
            yaw,
            teleport_yaw_stamp: 0.0,
        }
    }

    #[test]
    fn kept_facings_answer_exact_ticks_across_the_wrap_and_drop_the_oldest() {
        let mut kept = KeptFacings::default();
        let first = u32::MAX - 1;
        for offset in [0, 1, 2, 4] {
            kept.observe(first.wrapping_add(offset), facing(offset as f32));
        }
        kept.observe(first.wrapping_add(4), facing(9.0));
        let yaw = |kept: &KeptFacings, offset: u32| {
            kept.at(first.wrapping_add(offset)).map(|facing| facing.yaw)
        };
        assert_eq!(yaw(&kept, 0), Some(0.0));
        assert_eq!(yaw(&kept, 2), Some(2.0));
        assert_eq!(yaw(&kept, 3), None, "a tick with no command has no yaw");
        assert_eq!(yaw(&kept, 4), Some(4.0), "a repeat keeps the first");
        assert_eq!(yaw(&kept, 5), None);
        assert_eq!(kept.at(first.wrapping_sub(1)), None);

        for offset in 5..5 + KEPT_FACINGS as u32 {
            kept.observe(first.wrapping_add(offset), facing(0.0));
        }
        assert_eq!(kept.facings.len(), KEPT_FACINGS);
        assert_eq!(yaw(&kept, 4), None);
    }
}
