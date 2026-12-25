//! The one size change open, a growth's or a planned resize's: who waits on
//! it, the phase it stands in, and why a growth's askers are refused.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeSet;
use std::sync::mpsc;

use super::super::ShResidencyDrainError;
use super::super::gpu::GrowthPlan;
use super::super::pool_demand::PoolDemand;
use super::clearing::ClearCursor;
use super::resize::{PlannedStep, ShPoolStepKind, StepBytes};
use super::{GrowthSize, SpreadCursor};

/// Why a growth's askers are refused, as today's growing drain refuses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::sh_streaming) enum GrowthRefusal {
    DeviceLimit,
    WholeMap(&'static str),
}

/// The one size change open, from its ask to its swap.
pub(super) struct OpenGrowth {
    /// The clusters that asked for a growth: the size is dropped when none
    /// still waits on it. Empty for a planned resize.
    pub(super) askers: BTreeSet<u32>,
    /// Every cluster that waits for its swap, the askers included, while it
    /// stays a mandatory target: a waiter demoted or gone leaves the set.
    pub(super) waiters: BTreeSet<u32>,
    pub(super) phase: Phase,
    /// Drains since the phase began: a model test's fixed count reads it.
    pub(super) drains: u32,
    /// The planned resize this is; `None` for a growth mandatory work asked.
    pub(super) planned: Option<PlannedStep>,
    /// What it creates and replaces, once sized.
    pub(super) bytes: Option<StepBytes>,
}

impl OpenGrowth {
    pub(super) fn kind(&self) -> ShPoolStepKind {
        self.planned
            .as_ref()
            .map_or(ShPoolStepKind::Need, |planned| planned.asked.kind())
    }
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
    /// A shrink begun: nothing new places past its size, and what demand
    /// holds there moves below it, some each drain.
    Clearing { cursor: ClearCursor },
    /// Sized; its generation is asked of the upload thread, once every
    /// family it changes has dropped its retired one and the caller permits
    /// it.
    Creating { plan: GrowthPlan, requested: bool },
    /// Arrived: every write to a family it changes lands in both, and slices
    /// copy live records into it, one out at a time.
    Spreading { cursor: SpreadCursor },
    /// Its last slice is out; it swaps in the drain that slice lands.
    Swapping,
}
