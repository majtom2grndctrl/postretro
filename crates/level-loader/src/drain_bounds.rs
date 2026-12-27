//! What one streaming drain may spend and land: a play drain's bounds, none,
//! or what the running level's drains left of the frame's.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::time::Duration;

use postretro_level_format::lightmap_pool::PerPool;

/// The bounds a drain batch runs under, `L` its resource's leftover.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DrainBounds<L> {
    /// Play's budgets, ceilings and landing limits.
    #[default]
    Play,
    /// None: a load settling alone behind a loading screen, or capture's
    /// synchronous path. No world frame draws meanwhile.
    Lifted,
    /// A load beside the running level: what that level's drain of the same
    /// resource left of the frame's one set of bounds. A spent clock gives it
    /// no unit, not even a step's first.
    Left(L),
}

impl<L> DrainBounds<L> {
    pub fn lifted(&self) -> bool {
        matches!(self, Self::Lifted)
    }
}

/// What the running level's lightmap drain left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightmapLeft {
    pub time: Duration,
    /// The running level landed nothing: one earlier drain's requests may
    /// land.
    pub lands: bool,
    pub repack_copies: usize,
    /// Live layers a growing pool may copy, by pool.
    pub growth_layers: PerPool<u32>,
}

/// What the running level's probe plan and drain left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeLeft {
    /// The plan's time.
    pub time: Duration,
    /// The running level landed no batch: one may land.
    pub lands: bool,
    pub installs: usize,
}

/// What the running level's SH drain left: the time, what that drain landed
/// of the frame's one landing bound, and the frame's one zeroing job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShLeft {
    pub time: Duration,
    pub landed_bytes: u64,
    pub landed_copies: u64,
    /// The running level's growth asked for no zeroing: one job may go.
    pub zeroes: bool,
}
