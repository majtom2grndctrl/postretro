//! Which change of GPU residency may start next while two levels' pools share
//! one memory target: one at a time, and only one whose projected peak fits.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)
//!
//! A pure decision over byte figures the renderer reads. Nothing here sees
//! what either level demands: the order below is over kinds of change, and
//! a tie goes to the change that adds the fewest bytes.

/// Why a change waits to start, in the order they go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeCause {
    /// The running level's mandatory work found no room. Ahead of every other,
    /// and the only one the level beside gives way to.
    RunningNeed,
    /// A planned shrink of either level: first of the rest, since only it
    /// makes the room they wait for.
    Shrink,
    /// The pools of the level beside, which hold nothing yet.
    FirstAllocation,
    /// The level beside has more to hold than its pools do.
    BesideNeed,
    /// A planned regrow of either level.
    Regrow,
}

impl ChangeCause {
    pub const ALL: [Self; 5] = [
        Self::RunningNeed,
        Self::Shrink,
        Self::FirstAllocation,
        Self::BesideNeed,
        Self::Regrow,
    ];
}

/// One change asked for that has created nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitingChange<K> {
    pub key: K,
    pub cause: ChangeCause,
    /// What it adds to the bytes held until its old generation has left.
    pub transient_bytes: u64,
    /// It was let start and did not: its level was busy, or what it holds
    /// did not fit it. The others get their turn first, a needed growth
    /// excepted.
    pub passed_over: bool,
}

/// What the renderer reads before it lets anything start.
#[derive(Debug, Clone, Copy)]
pub struct FitFacts<'a, K> {
    pub target_bytes: u64,
    /// Every byte the ledger holds.
    pub held_bytes: u64,
    /// Bytes that may yet be allocated whichever change is let start here, and
    /// that no change's own count: shared staging, and what a load already
    /// under way makes unweighed.
    pub owed_bytes: u64,
    /// A change let start has not ended.
    pub in_flight: bool,
    /// A replaced generation, or a released level, still holds bytes.
    pub leaving: bool,
    /// The swap to the level beside is queued: nothing releases it.
    pub swap_queued: bool,
    /// The level beside has made nothing yet: letting it go makes no room.
    pub beside_empty: bool,
    pub waiting: &'a [WaitingChange<K>],
}

/// What may start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitDecision<K> {
    Grant {
        key: K,
        projected_bytes: u64,
    },
    /// The running level needs a growth that does not fit beside the other
    /// level: release that one. The growth starts once its pools have left.
    ReleaseBeside {
        projected_bytes: u64,
    },
    Wait(FitWait),
}

/// Why nothing starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitWait {
    NothingWaits,
    InFlight,
    Leaving,
    /// Nothing that waits fits. Each is weighed again as bytes leave.
    NoRoom,
    /// The running level needs a growth that does not fit, and the level
    /// beside is about to replace it: what waits on the growth misses.
    SwapQueued {
        projected_bytes: u64,
    },
}

/// Decide what may start now, if anything.
pub fn decide<K: Copy>(facts: &FitFacts<'_, K>) -> FitDecision<K> {
    if facts.waiting.is_empty() {
        return FitDecision::Wait(FitWait::NothingWaits);
    }
    if facts.in_flight {
        return FitDecision::Wait(FitWait::InFlight);
    }
    // Bytes on their way out never cause a refusal: nothing is weighed
    // against them.
    if facts.leaving {
        return FitDecision::Wait(FitWait::Leaving);
    }
    let settled = facts.held_bytes.saturating_add(facts.owed_bytes);
    let projected = |change: &WaitingChange<K>| settled.saturating_add(change.transient_bytes);
    let fits = |change: &WaitingChange<K>| projected(change) <= facts.target_bytes;
    let needs = |change: &WaitingChange<K>| change.cause == ChangeCause::RunningNeed;
    let first = |changes: &mut dyn Iterator<Item = &WaitingChange<K>>| {
        changes
            .min_by_key(|change| {
                (
                    !needs(change) && change.passed_over,
                    change.cause,
                    change.transient_bytes,
                )
            })
            .copied()
    };
    // A needed growth that does not fit holds back everything else: what
    // started ahead of it would only keep it waiting.
    if let Some(need) = first(&mut facts.waiting.iter().filter(|change| needs(change)))
        && !fits(&need)
    {
        let projected_bytes = projected(&need);
        if facts.swap_queued {
            return FitDecision::Wait(FitWait::SwapQueued { projected_bytes });
        }
        // It starts as it would with one level's pools alone, whatever the
        // target, and the level beside waits for what is left.
        if facts.beside_empty {
            return FitDecision::Grant {
                key: need.key,
                projected_bytes,
            };
        }
        return FitDecision::ReleaseBeside { projected_bytes };
    }
    // One that does not fit never holds back one that does.
    match first(&mut facts.waiting.iter().filter(|change| fits(change))) {
        Some(change) => FitDecision::Grant {
            key: change.key,
            projected_bytes: projected(&change),
        },
        None => FitDecision::Wait(FitWait::NoRoom),
    }
}

/// The changes let start that did not, so that one no drain can begin, such as
/// a shrink whose level does not fit it, holds back none that can.
#[derive(Debug, Clone)]
pub struct PassedOver<K>(Vec<K>);

impl<K> Default for PassedOver<K> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: Copy + PartialEq> PassedOver<K> {
    /// `key` was let start and did not. Never one that ran to its end.
    pub fn note(&mut self, key: K) {
        self.0.retain(|passed| *passed != key);
        self.0.push(key);
    }

    /// Mark each of `waiting` that had its turn. Once all have, only the last
    /// to have it still gives way.
    pub fn mark(&mut self, waiting: &mut [WaitingChange<K>]) {
        self.0
            .retain(|passed| waiting.iter().any(|change| change.key == *passed));
        if self.0.len() == waiting.len() {
            self.0.drain(..self.0.len().saturating_sub(1));
        }
        for change in waiting {
            change.passed_over = self.0.contains(&change.key);
        }
    }
}

#[cfg(test)]
#[path = "fit_guard_tests.rs"]
mod tests;
