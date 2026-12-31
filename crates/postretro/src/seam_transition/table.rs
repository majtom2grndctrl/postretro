//! What a seam's evaluation comes to: one tick's facts of it, and the tables
//! that answer them.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::collections::BTreeSet;

use super::Viewer;

/// How far the load a seam swaps to has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrefetchReading {
    /// None can be loaded ahead of this seam.
    Failed,
    /// Every state short of ready, no load at all included.
    Loading,
    /// Its first frame would be an ordinary one, for the players as they stand.
    Ready,
}

/// Which level an eye sees past the seam in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Side {
    Running,
    /// The one held beyond the seam.
    Held,
}

/// What keeps a seam from swapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Holder {
    /// The level beyond is not loaded and settled.
    NotReady,
    /// The level beyond is settled, and the VM its script runs in is not whole.
    ScriptVm,
    /// Something of the level beyond stands where the host would arrive.
    BlockedArrival,
    /// A player sees past the seam.
    Eye { viewer: Viewer, side: Side },
    /// An NPC that has not died is in the seam.
    Npc,
}

pub(crate) type Holders = BTreeSet<Holder>;

/// One seam as the frame's last tick left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeamReading {
    /// The players in it, in viewer order.
    pub(crate) inside: Vec<Viewer>,
    pub(crate) armed: bool,
    pub(crate) prefetch: PrefetchReading,
    pub(crate) holders: Holders,
}

impl SeamReading {
    /// A swap would show in no player's view, and leave no NPC behind.
    fn is_blind_and_clear(&self) -> bool {
        let holds = |holder: &Holder| matches!(holder, Holder::Eye { .. } | Holder::Npc);
        !self.holders.iter().any(holds)
    }
}

/// What an evaluation does about a seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Nothing,
    /// The open wait ends, and the running level stays.
    Cancelled,
    /// A wait opens.
    Waiting,
    /// The open wait goes on.
    Hold,
    /// `ready_event`: an open wait ends in it.
    Swap {
        ready_event: bool,
    },
    /// Cross behind a loading screen. An open wait ends.
    Fallback,
}

/// The door's table: the first row that matches. `clock_expired` says a wait has
/// read the load unready for as long as one may.
pub(crate) fn door_outcome(reading: &SeamReading, wait_open: bool, clock_expired: bool) -> Outcome {
    use PrefetchReading::{Failed, Loading, Ready};
    if reading.inside.is_empty() || !reading.armed {
        return match wait_open {
            true => Outcome::Cancelled,
            false => Outcome::Nothing,
        };
    }
    match (reading.prefetch, wait_open) {
        (Failed, _) => Outcome::Fallback,
        (Loading, _) if clock_expired => Outcome::Fallback,
        (Ready, ready_event) if reading.is_blind_and_clear() => Outcome::Swap { ready_event },
        (Ready | Loading, false) => Outcome::Waiting,
        (Ready | Loading, true) => Outcome::Hold,
    }
}

/// Which of the seams `evaluating` in one frame, in map order, takes the table
/// alone. `None`: each does. `loaded_for` is the seam the level beside is for,
/// and `occupied` says whether a player is in a seam.
pub(crate) fn takes_the_table(
    evaluating: &[u16],
    loaded_for: Option<u16>,
    occupied: impl Fn(u16) -> bool,
) -> Option<u16> {
    if let &[only] = evaluating {
        return Some(only);
    }
    loaded_for
        .filter(|&seam| evaluating.contains(&seam) && occupied(seam))
        .or_else(|| evaluating.iter().copied().find(|&seam| occupied(seam)))
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
