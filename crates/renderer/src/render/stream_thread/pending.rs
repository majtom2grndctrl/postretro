// What the stream thread has been sent and not run: a queue a lane, and which one goes next.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::commands::Command;

/// Whose work a load's lanes carry: the running level's, or, until it is
/// set, a load's beside it. The thread reads it each time it picks its next
/// command, so a commit ranks up what is already queued.
#[derive(Debug, Clone, Default)]
pub(crate) struct LaneRank(Arc<AtomicBool>);

impl LaneRank {
    pub(crate) fn set_running(&self, running: bool) {
        self.0.store(running, Ordering::Release);
    }

    fn is_running(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

struct PendingLane {
    lane: u64,
    rank: LaneRank,
    commands: VecDeque<(u64, Command)>,
}

/// Every command taken off the channel and not yet run, in its lane's order.
#[derive(Default)]
pub(super) struct PendingCommands {
    taken: u64,
    lanes: Vec<PendingLane>,
    /// Commands of no open lane.
    laneless: VecDeque<(u64, Command)>,
}

impl PendingCommands {
    /// `lane` opened: its commands queue at `rank`.
    pub(super) fn open(&mut self, lane: u64, rank: LaneRank) {
        self.lanes.push(PendingLane {
            lane,
            rank,
            commands: VecDeque::new(),
        });
    }

    /// `lane` closed: its queue, which its close ended, goes.
    pub(super) fn close(&mut self, lane: u64) {
        self.lanes.retain(|pending| pending.lane != lane);
    }

    pub(super) fn push(&mut self, command: Command) {
        let at = self.taken;
        self.taken += 1;
        let pending = command
            .lane()
            .and_then(|lane| self.lanes.iter_mut().find(|pending| pending.lane == lane));
        match pending {
            Some(pending) => pending.commands.push_back((at, command)),
            None => self.laneless.push_back((at, command)),
        }
    }

    /// The next to run: the running level's oldest, else the oldest of a load
    /// beside it. A command of no lane goes once everything sent before it
    /// has. With one rank queued this is the order they were sent in.
    pub(super) fn pop(&mut self) -> Option<Command> {
        let heads = || {
            self.lanes
                .iter()
                .enumerate()
                .filter_map(|(index, pending)| Some((index, pending.commands.front()?.0)))
        };
        let oldest = heads().map(|(_, at)| at).min();
        if let Some((at, _)) = self.laneless.front()
            && oldest.is_none_or(|oldest| *at < oldest)
        {
            return self.laneless.pop_front().map(|(_, command)| command);
        }
        let (next, _) =
            heads().min_by_key(|&(index, at)| (!self.lanes[index].rank.is_running(), at))?;
        let (_, command) = self.lanes[next].commands.pop_front()?;
        Some(command)
    }
}
