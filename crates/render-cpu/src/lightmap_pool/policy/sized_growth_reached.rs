// What a run of the late-landing mirror reached, counted so a test can show its cases reach the orders it is about.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Reached {
    pub swaps: u32,
    /// Slices asked for while an earlier drain's uploads were out.
    pub slices_behind_uploads: u32,
    pub repack_copies: u32,
    /// Drains a sized growth waited, not permitted.
    pub refused_drains: u32,
    pub shrink_swaps: u32,
    pub shrink_copies: u32,
    /// Queued blocks a shrink's slice passed over: evicted for the layout.
    pub passed_over: u32,
    pub misfits: u32,
    /// Growths begun in a pool below its full bound: a regrow, or a pair's.
    pub regrows: u32,
    pub growths_while_shrunk: u32,
    pub repacks_while_shrunk: u32,
    /// Shrinks dropped: by a reset, or their generation given up.
    pub dropped_shrinks: u32,
    pub aborts_while_shrinking: u32,
    pub withdrawn_layouts: u32,
    /// Drains that evicted for a layout and left more of it to evict.
    pub eviction_drains: u32,
}

impl Reached {
    pub(super) fn add(&mut self, other: &Self) {
        let mut into = self.fields();
        for (into, from) in into.iter_mut().zip(other.clone().fields()) {
            **into += *from;
        }
    }

    fn fields(&mut self) -> [&mut u32; 15] {
        [
            &mut self.swaps,
            &mut self.slices_behind_uploads,
            &mut self.repack_copies,
            &mut self.refused_drains,
            &mut self.shrink_swaps,
            &mut self.shrink_copies,
            &mut self.passed_over,
            &mut self.misfits,
            &mut self.regrows,
            &mut self.growths_while_shrunk,
            &mut self.repacks_while_shrunk,
            &mut self.dropped_shrinks,
            &mut self.aborts_while_shrinking,
            &mut self.withdrawn_layouts,
            &mut self.eviction_drains,
        ]
    }
}
