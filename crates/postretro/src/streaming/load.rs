//! One load's identity and live rank on the shared read issuer and decode pool.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use super::issuer_busy::IssuerBusyLog;

/// Whose work goes first at equal tier. Declaration order is that precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub(crate) enum LoadRank {
    /// The level the player is in.
    Running,
    /// A level whose load has not committed: beside the running one, or alone
    /// behind a loading screen, where it has the whole frame.
    Beside,
}

impl LoadRank {
    pub(crate) const ALL: [Self; 2] = [Self::Running, Self::Beside];
}

/// Where a load stands among loads at equal tier: rank first; between loads
/// of one rank, as in the instant between a commit's two rank writes, the
/// older load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LoadOrder {
    rank: LoadRank,
    id: u64,
}

/// One load as the shared threads see it. Its id is never reused in a
/// process, so two loads of one map stay apart.
#[derive(Debug)]
pub(crate) struct StreamLoad {
    id: u64,
    rank: AtomicU8,
    retired: AtomicBool,
    /// Where the issuer logs its busy time on this load's reads; `None`
    /// (play) times nothing.
    busy: Option<Arc<IssuerBusyLog>>,
}

static NEXT_LOAD_ID: AtomicU64 = AtomicU64::new(1);

impl StreamLoad {
    pub(crate) fn new(rank: LoadRank, busy: Option<Arc<IssuerBusyLog>>) -> Arc<Self> {
        Arc::new(Self {
            id: NEXT_LOAD_ID.fetch_add(1, Ordering::Relaxed),
            rank: AtomicU8::new(rank as u8),
            retired: AtomicBool::new(false),
            busy,
        })
    }

    /// Moves the load to `rank`: the next read plan and the next decode
    /// pickup already follow it. Called on the frame thread.
    pub(crate) fn set_rank(&self, rank: LoadRank) {
        self.rank.store(rank as u8, Ordering::Release);
    }

    pub(crate) fn rank(&self) -> LoadRank {
        if self.rank.load(Ordering::Acquire) == LoadRank::Running as u8 {
            LoadRank::Running
        } else {
            LoadRank::Beside
        }
    }

    pub(crate) fn order(&self) -> LoadOrder {
        LoadOrder {
            rank: self.rank(),
            id: self.id,
        }
    }

    /// The load ends: every route it has stops at once. Called before the first
    /// of them retires, as each retirement may pass the issuer's turn on, and
    /// the thread that takes it must find no read of this load to start.
    pub(crate) fn retire(&self) {
        self.retired.store(true, Ordering::Release);
    }

    pub(super) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
    }

    pub(super) fn busy(&self) -> Option<&IssuerBusyLog> {
        self.busy.as_deref()
    }
}
