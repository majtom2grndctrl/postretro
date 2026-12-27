// Always-on counters of streamed lightmap pool work, read by diagnostics.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency; Streaming frame bounds)

use std::time::Duration;

use postretro_render_cpu::lightmap_pool::{DrainStep, PerPool};

use super::drain_phases::LightmapDrainPhase;

/// What one drain landed and asked of the GPU, and its budgeted steps' time:
/// what the frame's streaming ledger counts it by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LightmapDrainWork {
    pub(crate) landed: bool,
    pub(crate) budgeted: Duration,
    /// Moves within a pool, and a shrink's into its next generation.
    pub(crate) repack_copies: usize,
    /// Layers copied into, and zeroed in, each pool's next generation.
    pub(crate) growth_layers: PerPool<u32>,
}

/// Cumulative and last-drain figures of the renderer's streamed lightmap and
/// mask pools. Plain values: callers never see a pool slot or a GPU handle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LightmapStreamCounters {
    /// Drains accepted (validated and planned), no-op drains included.
    pub drains: u64,
    /// Drains that asked the stream thread for GPU work, one batch each. A
    /// drain that asked only for its outcomes' turn to land is not one.
    pub submissions: u64,
    /// Pairs whose batch landed, cumulative: sampleable from that drain on.
    pub installs: u64,
    /// Pairs whose payload did not match their block, failed whole.
    pub failed_installs: u64,
    /// Pairs deferred: never-refused ones because growth waited on a
    /// retiring pool or would pass the device's array-layer limit, and any
    /// pair while a repack spreads across drains.
    pub deferred_pairs: u64,
    /// Blocks released: untargeted, or evicted for room.
    pub evictions: u64,
    /// Drains that repacked each pool in place through its spare layer, by
    /// either pass: each counts in the drain that plans it, however many
    /// drains its copies spread over.
    pub repacks: PerPool<u64>,
    /// Of those, drains that escalated to compaction.
    pub compactions: PerPool<u64>,
    /// Compactions that found no copy order: the layout stood, and the drain
    /// fell back to the downward pass, then growth.
    pub compaction_rollbacks: PerPool<u64>,
    /// Same-texture moves those repacks made, each in the drain that lands
    /// it. A move within one layer stages through the spare layer and takes
    /// two; a move to another layer takes one, or more when the item parks on
    /// the way.
    pub repack_copy_commands: PerPool<u64>,
    /// Drains whose swap made a generation each pool's demand grew live.
    pub growths: PerPool<u64>,
    /// Drains whose swap ended a planned resize of each pool: to a smaller
    /// generation, and back to a larger one.
    pub shrinks: PerPool<u64>,
    pub regrows: PerPool<u64>,
    /// Live layers growth and regrow slices copied into new generations, each
    /// in the drain that lands it: a generation dropped before its swap counts
    /// only the copies that landed.
    pub growth_layers_copied: PerPool<u64>,
    /// Block halves shrink slices copied into smaller generations, counted the
    /// same way.
    pub shrink_copy_commands: PerPool<u64>,
    /// Layers of new generations no slice copies whole, spare included, the
    /// upload thread zeroed: counted as their jobs report.
    pub growth_layers_zeroed: PerPool<u64>,
    /// Texture sets asked for each pool on this level: the first plus one
    /// per size change, counted in the drain that asks, none for a pool with
    /// nothing to hold. A repack never adds one.
    pub pool_texture_sets: PerPool<u32>,
    /// Usable layers of each pool's live generation (its textures have one
    /// more).
    pub pool_layers: PerPool<u32>,
    /// Requested bytes of each pool's live textures, spare layer included.
    pub active_pool_bytes: PerPool<u64>,
    /// Requested bytes of each pool's retiring generation, zero when none.
    pub retiring_pool_bytes: PerPool<u64>,
    /// Requested bytes of each pool's generation created and not yet live,
    /// zero when none.
    pub growing_pool_bytes: PerPool<u64>,
    /// Largest live, growing and retiring bytes both pools held at once,
    /// read as a generation arrives and at each swap.
    pub growth_transient_peak_bytes: u64,
    /// Block-table entries written, the install's whole table included and
    /// reset clears too, each in the drain that asks for it.
    pub table_entries_written: u64,
    /// Entries the last drain asked to write, clears excluded: those are
    /// counted apart in `last_drain_clears`.
    pub last_drain_table_writes: u64,
    /// Pairs the last drain placed and asked to upload.
    pub last_drain_uploads: u64,
    /// Those pairs' payload bytes.
    pub last_drain_install_bytes: u64,
    /// Frame-thread time of the last drain that asked for GPU work, in
    /// microseconds: planning it and asking for its batch. The stream thread
    /// stages, records and finishes the batch outside this time, and a later
    /// drain lands it; only the synchronous path waits for both here.
    pub last_drain_install_micros: u64,
    /// Largest such drain time, in microseconds.
    pub max_drain_install_micros: u64,
    /// Drains after which the level's pools were held: a repack was out,
    /// from the drain that planned it to the one before its last slice, or
    /// a growth was, from the drain that asked for its generation to the one
    /// before its swap.
    pub held_drains: u64,
    /// Target changes the first batch after each hold carried, set and
    /// removed: the delta the controller withheld while the pools held still.
    pub post_hold_target_deltas: u64,
    /// Pairs that waited a hold and rode a later batch uncharged, and their
    /// payload bytes.
    pub waiter_pairs: u64,
    pub waiter_bytes: u64,
    /// Repack chains asked of the planning worker, landed, and dropped by a
    /// reset before landing.
    pub plans_requested: u64,
    pub plans_landed: u64,
    pub plans_dropped: u64,
    /// Drains after which a chain was asked for and not yet landed.
    pub plan_in_flight_drains: u64,
    /// Drains from the last landed chain's request to its landing.
    pub last_plan_drains: u64,
    /// Chains that landed past the fixed landing count of a harness.
    pub plan_overruns: u64,
    /// Batches landed that the stream thread built, and its nanoseconds
    /// building them.
    pub stream_batches: u64,
    pub stream_build_ns: u64,
    /// Frame-thread nanoseconds of the drains' bounded steps, by
    /// [`DrainStep`]; the rest of a drain is its fixed work.
    pub step_ns: [u64; DrainStep::COUNT],
    /// Units each step took, by [`DrainStep`]: pairs tried or seated,
    /// candidates tried, entries cleared.
    pub step_units: [u64; DrainStep::COUNT],
    /// Drains in which a count stopped each step with work left.
    pub step_ceiling_stops: [u64; DrainStep::COUNT],
    /// Frame-thread nanoseconds of the drains' fixed work, by
    /// [`LightmapDrainPhase`]; zero without `dev-tools`. A drain the device
    /// refused adds its phases here but not its steps or target units.
    pub phase_ns: [u64; LightmapDrainPhase::COUNT],
    /// Target units the drains applied: every one their batches carried.
    pub target_units: u64,
    /// Mandatory and visible pairs the drain's time budget did not reach,
    /// owned back to the controller, each time cut.
    pub cut_pairs: u64,
    /// Band pairs the time budget did not reach, released.
    pub band_cuts: u64,
    /// A reset's old entries cleared, all drains, and in the last drain.
    pub entries_cleared: u64,
    pub last_drain_clears: u64,
    /// Buffer writes the table's entries took: a run of contiguous entries
    /// is one. Counted as the stream thread builds each batch.
    pub table_write_runs: u64,
    /// Gauges, read as the counters are: pairs placed whose batch has not
    /// landed, the stream-wait count, and the batches out, a drain's
    /// requests one batch.
    pub stream_wait_pairs: u64,
    pub batches_out: u64,
}

impl LightmapStreamCounters {
    /// Live, growing and retiring bytes of both pools.
    pub fn held_bytes(&self) -> u64 {
        self.active_pool_bytes.total()
            + self.growing_pool_bytes.total()
            + self.retiring_pool_bytes.total()
    }
}
