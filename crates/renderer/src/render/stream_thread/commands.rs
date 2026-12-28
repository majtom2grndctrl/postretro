// What the stream thread is sent, and the sending side, which wakes it.
// See: context/lib/boot_sequence.md §2 (Stream thread)

use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc;
use std::thread::Thread;

use super::pending::{LaneRank, RaisedBelow};
use super::thread::LaneMessage;
use super::{BuildClock, StreamJob};
use crate::render::GpuBuffer;
use crate::render::uploads::{SliceBound, StagingPool};

pub(super) type Leftovers = Box<dyn Send>;

pub(super) enum Command {
    Open {
        lane: u64,
        pool: StagingPool,
        bound: SliceBound,
        label: &'static str,
        out: mpsc::Sender<LaneMessage>,
        cancel: Arc<AtomicU64>,
        scratch_row: postretro_memory::HostRow,
        clock: BuildClock,
        rank: LaneRank,
        raised: RaisedBelow,
    },
    Job {
        lane: u64,
        ticket: u64,
        job: Box<dyn StreamJob>,
    },
    /// A landed slice's staging, recycled once its submission completes.
    Recycle { lane: u64, staging: GpuBuffer },
    /// Anything the frame thread hands back to drop here.
    Discard { lane: u64, leftovers: Leftovers },
    /// The lane's owner is gone: drop its pool, scratch and everything out.
    Close { lane: u64, leftovers: Leftovers },
    /// CPU work the frame thread hands off, run in order with the jobs (a
    /// replacement clear's fresh session), and test handshakes (`lane`
    /// `None`). A panic in it fails its lane, as a failed build does.
    Run {
        lane: Option<u64>,
        work: Box<dyn FnOnce() + Send>,
    },
    /// Test only: end the thread as if it had died.
    #[cfg(test)]
    Exit,
}

impl Command {
    /// The lane it keeps its order in.
    pub(super) fn lane(&self) -> Option<u64> {
        match self {
            Self::Open { lane, .. }
            | Self::Job { lane, .. }
            | Self::Recycle { lane, .. }
            | Self::Discard { lane, .. }
            | Self::Close { lane, .. } => Some(*lane),
            Self::Run { lane, .. } => *lane,
            #[cfg(test)]
            Self::Exit => None,
        }
    }
}

/// Work picked up ahead of every queued job, a growth's sizing, with the
/// lane a panic in it fails.
pub(super) type RunAhead = (u64, Box<dyn FnOnce() + Send>);

/// The thread's command channels and its wake. The thread parks, never
/// blocks on a channel, because surplus staging must wake it too, from a map
/// callback that may not allocate, as a channel send does
/// (`uploads::surplus_staging`).
#[derive(Clone)]
pub(super) struct CommandSender {
    commands: mpsc::Sender<Command>,
    ahead: mpsc::Sender<RunAhead>,
    // Drops after the channels: the last sender's drop ends the thread.
    thread: WakeOnDrop,
}

#[derive(Clone)]
struct WakeOnDrop(Thread);

impl Drop for WakeOnDrop {
    fn drop(&mut self) {
        self.0.unpark();
    }
}

impl CommandSender {
    pub(super) fn new(
        commands: mpsc::Sender<Command>,
        ahead: mpsc::Sender<RunAhead>,
        thread: Thread,
    ) -> Self {
        Self {
            commands,
            ahead,
            thread: WakeOnDrop(thread),
        }
    }

    /// `Err` when the thread is gone: the command drops here.
    pub(super) fn send(&self, command: Command) -> Result<(), ThreadGone> {
        self.commands.send(command).map_err(|_| ThreadGone)?;
        self.thread.0.unpark();
        Ok(())
    }

    pub(super) fn send_ahead(&self, work: RunAhead) -> Result<(), ThreadGone> {
        self.ahead.send(work).map_err(|_| ThreadGone)?;
        self.thread.0.unpark();
        Ok(())
    }
}

/// The stream thread is gone: nothing sent reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThreadGone;
