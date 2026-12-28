// What the stream thread has been sent and not run: a queue a lane, and which one goes next.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use super::commands::Command;

/// Whose work a load's lanes carry: the running level's, or, until it is
/// set, a load's beside it. The thread reads it each time it picks its next
/// command, so a commit ranks up what is already queued.
#[derive(Debug, Clone, Default)]
pub(crate) struct LaneRank(Arc<AtomicU8>);

impl LaneRank {
    /// The default.
    const BESIDE: u8 = 0;
    const RUNNING: u8 = 1;
    const LEFT: u8 = 2;

    pub(crate) fn set_running(&self, running: bool) {
        let rank = if running { Self::RUNNING } else { Self::BESIDE };
        self.0.store(rank, Ordering::Release);
    }

    /// The level is left for good: the thread drops its queued builds unbuilt,
    /// and runs what else it sent behind the running level's work.
    pub(crate) fn leave(&self) {
        self.0.store(Self::LEFT, Ordering::Release);
    }

    fn is_running(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::RUNNING
    }

    pub(super) fn is_left(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::LEFT
    }
}

/// The first of a lane's tickets that keeps its load's rank: the jobs below
/// it go before every other load's, the running level's included. Read live,
/// as [`LaneRank`] is; zero raises none.
#[derive(Debug, Clone, Default)]
pub(super) struct RaisedBelow(Arc<AtomicU64>);

impl RaisedBelow {
    pub(super) fn set(&self, ticket: u64) {
        self.0.store(ticket, Ordering::Release);
    }

    pub(super) fn get(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

/// Whose turn comes first.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    Raised,
    Running,
    Beside,
}

struct PendingLane {
    lane: u64,
    rank: LaneRank,
    raised: RaisedBelow,
    commands: VecDeque<(u64, Command)>,
}

impl PendingLane {
    fn turn(&self) -> Turn {
        let raised = self.raised.get();
        let next_ticket = || {
            self.commands.iter().find_map(|(_, command)| match command {
                Command::Job { ticket, .. } => Some(*ticket),
                _ => None,
            })
        };
        if raised > 0 && next_ticket().is_some_and(|ticket| ticket < raised) {
            Turn::Raised
        } else if self.rank.is_running() {
            Turn::Running
        } else {
            Turn::Beside
        }
    }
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
    /// `lane` opened: its commands queue at `rank`, but for those `raised`.
    pub(super) fn open(&mut self, lane: u64, rank: LaneRank, raised: RaisedBelow) {
        self.lanes.push(PendingLane {
            lane,
            rank,
            raised,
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

    /// The next to run: a raised lane's oldest, else the running level's, else
    /// that of a load beside it. A command of no lane goes once everything sent
    /// before it has. With one rank queued this is the order they were sent in.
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
        let (next, _) = heads().min_by_key(|&(index, at)| (self.lanes[index].turn(), at))?;
        let (_, command) = self.lanes[next].commands.pop_front()?;
        Some(command)
    }
}
