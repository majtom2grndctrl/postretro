//! The counts that size a streaming drain's GPU work: repack copies and
//! growth layers a lightmap drain asks for, and probe installs a probe drain
//! plans. One struct read through one accessor, so a later change can size
//! them from measured GPU time without touching a caller.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds: Shares)

/// A streaming drain's GPU-sized counts. Each stays a count, not a time: the
/// frame thread cannot time GPU work before it submits it, and the Mac has
/// no GPU timestamps to time it after. Values are the shares' measured
/// figures (§4, Shares).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamingGpuLimits {
    /// Copies one lightmap drain records across both pools. A repack with
    /// more spreads across drains, this many a drain; one with as many or
    /// fewer completes in the drain that applies it. About 1.5 ms of GPU
    /// work at the 1660 Super's measured 5.7 µs a copy, lightmap's GPU
    /// share of a frame.
    pub repack_copies_per_drain: usize,
    /// Live layers one lightmap drain copies into a growing generation, per
    /// pool. About 150 µs of GPU work on the 1660 Super for a pool of the
    /// stress map's formats, inside lightmap's GPU share; the zeroing of the
    /// layers no copy writes is paced to the same count a drain.
    pub growth_layers_per_drain: u32,
    /// Probe installs one probe drain plans, both classes together: their
    /// tiles and table rows are the drain's one probe batch, so the GPU work
    /// a drain asks is this many records at the level's tile size. It is
    /// the probe read permit count: a drain can install no more records
    /// than its permits read, so today this never binds first.
    pub probe_installs_per_drain: usize,
}

const LIMITS: StreamingGpuLimits = StreamingGpuLimits {
    repack_copies_per_drain: 256,
    growth_layers_per_drain: 2,
    probe_installs_per_drain: 16,
};

/// The GPU-sized counts every streaming drain reads. The one accessor: a
/// caller never names a count's value.
pub const fn streaming_gpu_limits() -> StreamingGpuLimits {
    LIMITS
}

#[cfg(test)]
mod tests {
    use super::*;

    // The seam carries today's counts unchanged (owner, 2026-12-20): a
    // change to one is a brief's, sized from measured GPU time.
    #[test]
    fn the_gpu_sized_counts_are_todays() {
        assert_eq!(
            streaming_gpu_limits(),
            StreamingGpuLimits {
                repack_copies_per_drain: 256,
                growth_layers_per_drain: 2,
                probe_installs_per_drain: 16,
            }
        );
    }

    // Callers read the counts through the accessor alone: no source file
    // in the workspace keeps a count's old constant beside it.
    #[test]
    fn every_caller_reads_the_counts_through_the_accessor() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the workspace's crates directory");
        let mut found = Vec::new();
        let mut stack = vec![crates.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("readable source tree") {
                let path = entry.expect("a directory entry").path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|name| name != "target") {
                        stack.push(path);
                    }
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs")
                    || path.ends_with("streaming_gpu_limits.rs")
                {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("readable source");
                for name in ["REPACK_COPIES_PER_DRAIN", "GROWTH_LAYERS_PER_DRAIN"] {
                    if text.contains(name) {
                        found.push(format!("{}: {name}", path.display()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }
}
