//! What tests read of a growth's frame-thread work, counted in records.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

/// A growth's frame-thread work, counted in records as each slice or size
/// request is sent: what tests read. The playback row counts a slice's
/// copies where it lands instead (`drain_meter.rs`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct GrowthCounters {
    /// Growths asked, sized, created and swapped.
    pub(in crate::render::sh_streaming) asked: u64,
    pub(in crate::render::sh_streaming) swapped: u64,
    /// Slices sent, and the records they named.
    pub(in crate::render::sh_streaming) slices: u64,
    pub(in crate::render::sh_streaming) nodes_copied: u64,
    pub(in crate::render::sh_streaming) slots_copied: u64,
    pub(in crate::render::sh_streaming) rows_copied: u64,
    /// Node ordinals and rows walked, live or not.
    pub(in crate::render::sh_streaming) records_walked: u64,
    /// The most records one drain's slice walked.
    pub(in crate::render::sh_streaming) max_walked_per_drain: u64,
    /// Live nodes and rows shrinks moved below their new size.
    pub(in crate::render::sh_streaming) nodes_moved: u64,
    pub(in crate::render::sh_streaming) rows_moved: u64,
}

/// One slice's walk, as a test reads it.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct SliceWalk {
    pub(in crate::render::sh_streaming) walked: u32,
    pub(in crate::render::sh_streaming) nodes: u32,
    pub(in crate::render::sh_streaming) slots: u32,
    pub(in crate::render::sh_streaming) rows: u32,
    pub(in crate::render::sh_streaming) row_bytes: u64,
    /// The copy commands its records make, counted as it walks.
    pub(in crate::render::sh_streaming) copies: u32,
    pub(in crate::render::sh_streaming) last: bool,
}
