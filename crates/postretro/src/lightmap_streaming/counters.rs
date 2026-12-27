//! Lightmap controller counters and residency byte gauges.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use super::*;

/// Cumulative since controller creation, except the `last_frame_*` gauges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LightmapResidencyCounters {
    pub(crate) baked_recomputes: u64,
    pub(crate) residency_lookups: u64,
    /// Delta units sent: `target_set` plus `target_remove` entries against
    /// what the renderer last accepted. A reset's targets are excluded,
    /// its first slice in `target_reset` and its later slices as sets.
    pub(crate) target_deltas: u64,
    pub(crate) drains: u64,
    pub(crate) reads_requested: u64,
    pub(crate) installs: u64,
    pub(crate) refusals: u64,
    /// Pairs the renderer handed back unplaced, and band refusals of blocks
    /// promoted out of the band while their batch was out, which are read
    /// again: counted transient misses.
    pub(crate) deferrals: u64,
    /// Pairs a held outcome handed back: each waits the hold out and rides
    /// the next batch after it uncharged. Not in `deferrals`.
    pub(crate) hold_deferrals: u64,
    /// Mandatory and visible pairs the renderer's frame budget cut, each at
    /// its first cut; and cuts of a pair already cut, which keeps its place.
    pub(crate) cut_pairs: u64,
    pub(crate) cut_again: u64,
    /// Band pairs the frame budget cut, released.
    pub(crate) band_cuts: u64,
    /// Cut pairs a held outcome made hold waiters.
    pub(crate) cut_to_waiter: u64,
    /// Longest ended frame-budget wait, in drains from its first cut.
    pub(crate) longest_cut_wait_frames: u32,
    /// Frame-budget waits that passed [`HOLD_CEILING_FRAMES`], each logged
    /// once as it passed: reported, not enforced.
    pub(crate) cut_waits_past_ceiling: u64,
    /// Level holds begun: outcomes that held the level's pools still after
    /// a drain that did not.
    pub(crate) holds: u64,
    /// Outcomes that left the level's pools held.
    pub(crate) held_drains: u64,
    /// Longest ended hold, in frames from its request drain to the drain
    /// that ended it, both counted: one batch a frame.
    pub(crate) longest_hold_frames: u32,
    /// Ended holds longer than [`HOLD_CEILING_FRAMES`]: reported, not
    /// enforced. A planned resize's are the second count, and none is warned
    /// of: no demand waits for one.
    pub(crate) holds_past_ceiling: u64,
    pub(crate) resize_holds_past_ceiling: u64,
    /// Unheld waits of a sized pool growth for its caller's permission. No
    /// hold counts them.
    pub(crate) growth_waits: u64,
    /// Longest such wait, one still open included: drains, one a frame.
    pub(crate) longest_growth_wait_frames: u32,
    /// Such waits that passed [`HOLD_CEILING_FRAMES`], each logged once as it
    /// passed: reported, not enforced.
    pub(crate) growth_waits_past_ceiling: u64,
    pub(crate) evictions: u64,
    pub(crate) cancelled_reads: u64,
    pub(crate) failed_reads: u64,
    /// Pairs the renderer could not install (payload did not fill its
    /// block): a contract violation, handled as a failed read.
    pub(crate) failed_installs: u64,
    /// Read pairs whose block left demand before they installed: completed
    /// after it left, ready when it left, or handed back deferred after it
    /// left; dropped.
    pub(crate) departed_reads: u64,
    /// Completions from another generation or content; dropped.
    pub(crate) stale_completions: u64,
    /// Completions for a block with no read in flight; dropped.
    pub(crate) duplicate_completions: u64,
    /// Reads requested optional whose block became mandatory or visible
    /// while in flight, each counted once: their pending read or queued
    /// decode is lifted in place. Promotions of pairs in hand count nothing
    /// here.
    pub(crate) lifted_in_flight: u64,
    /// Batches the renderer failed and rolled back.
    pub(crate) aborted_drains: u64,
    /// Visible misses, in two buckets of block-frames drawn on any frame
    /// that draws cells, counted after the frame's drain. A block may land in
    /// both. Outside the baked set: drawn while not mandatory at lead L,
    /// resident or not; this is the check on the baked set's dilation.
    pub(crate) drawn_outside_baked_set: u64,
    /// Drawn while not installed, whatever its class: the stream lagged, or
    /// a non-portal frame drew a block it may not read. None that only an
    /// optional mirror draws, which count in `mirror_misses`.
    pub(crate) drawn_not_resident: u64,
    /// Block-frames drawn while not installed by the mirror alone, its cells an
    /// optional demand.
    pub(crate) mirror_misses: u64,
    pub(crate) last_frame_drawn_outside_baked_set: u32,
    pub(crate) last_frame_drawn_not_resident: u32,
    /// `drawn_not_resident` by cause; each block-frame lands in one bucket.
    pub(crate) miss_buckets: LightmapMissBuckets,
    pub(crate) last_frame_miss_buckets: LightmapMissBuckets,
}

/// Gauges of what is resident and what the current camera cell's mandatory
/// set (lead L plus the pins) needs, in upload bytes per section: id 22
/// (irradiance plus direction) and id 42 (its present planes). Kept
/// incrementally on install, eviction and retarget, never recomputed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LightmapResidencyBytes {
    pub(crate) resident_blocks: u32,
    pub(crate) resident_lightmap_bytes: u64,
    pub(crate) resident_shadowmask_bytes: u64,
    pub(crate) mandatory_blocks: u32,
    pub(crate) mandatory_lightmap_bytes: u64,
    pub(crate) mandatory_shadowmask_bytes: u64,
}

impl LightmapResidencyBytes {
    pub(super) fn add_resident(&mut self, facts: &BlockFacts) {
        self.resident_blocks += 1;
        self.resident_lightmap_bytes += facts.lightmap_bytes;
        self.resident_shadowmask_bytes += facts.shadowmask_bytes;
    }

    pub(super) fn remove_resident(&mut self, facts: &BlockFacts) {
        self.resident_blocks -= 1;
        self.resident_lightmap_bytes -= facts.lightmap_bytes;
        self.resident_shadowmask_bytes -= facts.shadowmask_bytes;
    }

    pub(super) fn add_mandatory(&mut self, facts: &BlockFacts) {
        self.mandatory_blocks += 1;
        self.mandatory_lightmap_bytes += facts.lightmap_bytes;
        self.mandatory_shadowmask_bytes += facts.shadowmask_bytes;
    }

    pub(super) fn remove_mandatory(&mut self, facts: &BlockFacts) {
        self.mandatory_blocks -= 1;
        self.mandatory_lightmap_bytes -= facts.lightmap_bytes;
        self.mandatory_shadowmask_bytes -= facts.shadowmask_bytes;
    }
}
