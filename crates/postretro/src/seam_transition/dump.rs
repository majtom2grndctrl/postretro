//! What a crossing is doing now, read for the live channel. It keeps nothing of
//! its own: each part is asked of whoever holds it.
//! See: context/lib/networking.md §Not netcode: the live introspection channel

use std::time::Instant;

use super::report::{CrossingNames, HolderReport};
use super::{Prefetch, SeamTransition, SeamWait};
use crate::App;
use crate::observability::{HeldLevelDump, HolderDump, SeamWaitDump, TransitionDump};
use crate::startup::level_loads::LevelLoads;
use crate::startup::lifecycle::LevelSwap;
use crate::startup::timing_events::ms;

impl SeamTransition {
    /// The crossing as of `now`. `loads` knows how far the load ahead has come,
    /// and `swap` how much of the level entered is still to commit.
    fn dump(&self, loads: &LevelLoads, swap: Option<&LevelSwap>, now: Instant) -> TransitionDump {
        TransitionDump {
            held: self
                .prefetch
                .as_ref()
                .and_then(|held| held.dump(loads, now)),
            wait: self.wait.as_ref().map(|wait| wait.dump(now)),
            swap: swap.map(LevelSwap::dump),
        }
    }
}

impl Prefetch {
    fn dump(&self, loads: &LevelLoads, now: Instant) -> Option<HeldLevelDump> {
        let load = loads.active()?;
        let load = (load.generation == self.generation).then_some(load)?;
        let CrossingNames { seam, from, to } = self.names.clone();
        Some(HeldLevelDump {
            seam,
            from,
            to,
            generation: self.generation,
            phase: load.held_phase(),
            since_dispatch_ms: ms(now.duration_since(self.dispatched)),
        })
    }
}

impl SeamWait {
    fn dump(&self, now: Instant) -> SeamWaitDump {
        let holders = self.holders.iter().map(|&holder| {
            let HolderReport {
                holder,
                viewer,
                map,
            } = self.names.report(holder);
            HolderDump {
                holder: holder.to_owned(),
                viewer,
                map: map.map(str::to_owned),
            }
        });
        let holders = holders.collect();
        let CrossingNames { seam, from, to } = self.names.clone();
        SeamWaitDump {
            seam,
            from,
            to,
            holders,
            since_open_ms: ms(now.duration_since(self.opened)),
        }
    }
}

impl App {
    /// What crossing a seamless seam is doing now. All of it is `None` on a
    /// client, which crosses behind a loading screen.
    pub(crate) fn transition_dump(&self, now: Instant) -> TransitionDump {
        let swap = self.level_swap.as_deref();
        self.seam_transition.dump(&self.level_loads, swap, now)
    }
}
