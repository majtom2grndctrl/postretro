//! One load's identity and live rank on the shared read issuer and decode pool.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use super::issuer_busy::IssuerBusyLog;

/// Whose work goes first at equal tier. Declaration order is that precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub(crate) enum LoadRank {
    /// The level the player is in.
    Running,
    /// A level that settles beside the running one.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "production streams one load at a time, always running"
        )
    )]
    Beside,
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
            busy,
        })
    }

    /// Moves the load to `rank`: the next read plan and the next decode
    /// pickup already follow it. Called on the frame thread.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "production streams one load at a time")
    )]
    pub(crate) fn set_rank(&self, rank: LoadRank) {
        self.rank.store(rank as u8, Ordering::Release);
    }

    pub(crate) fn order(&self) -> LoadOrder {
        let rank = if self.rank.load(Ordering::Acquire) == LoadRank::Running as u8 {
            LoadRank::Running
        } else {
            LoadRank::Beside
        };
        LoadOrder { rank, id: self.id }
    }

    pub(super) fn busy(&self) -> Option<&IssuerBusyLog> {
        self.busy.as_deref()
    }
}
