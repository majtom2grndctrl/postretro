//! The one growth open: who waits on it, the phase it stands in, and why its
//! askers are refused.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeSet;
use std::sync::mpsc;

use super::super::ShResidencyDrainError;
use super::super::gpu::GrowthPlan;
use super::super::pool_demand::PoolDemand;
use super::{GrowthSize, SpreadCursor};

/// Why a growth's askers are refused, as today's growing drain refuses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::sh_streaming) enum GrowthRefusal {
    DeviceLimit,
    WholeMap(&'static str),
}

/// The one growth open, from its ask to its swap.
pub(super) struct OpenGrowth {
    /// The clusters that asked for it: the size is dropped when none still
    /// waits on it.
    pub(super) askers: BTreeSet<u32>,
    /// Every cluster that waits for its swap, the askers included, while it
    /// stays a mandatory target: a waiter demoted or gone leaves the set.
    pub(super) waiters: BTreeSet<u32>,
    pub(super) phase: Phase,
    /// Drains since the phase began: a model test's fixed count reads it.
    pub(super) drains: u32,
}

pub(super) enum Phase {
    /// Asked this drain; the size goes to the stream thread once it returns.
    Asked {
        demand: PoolDemand,
        mandatory: Vec<u32>,
    },
    /// The stream thread sizes it against the held pool: the sizing hold.
    Sizing {
        reply: mpsc::Receiver<Result<GrowthSize, ShResidencyDrainError>>,
    },
    /// Sized; its generation is asked of the upload thread, once every
    /// family it grows has dropped its retired one.
    Creating { plan: GrowthPlan, requested: bool },
    /// Arrived: every write to a family it grows lands in both, and slices
    /// copy live records into it, one out at a time.
    Spreading { cursor: SpreadCursor },
    /// Its last slice is out; it swaps in the drain that slice lands.
    Swapping,
}
