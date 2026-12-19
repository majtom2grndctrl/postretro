// The renderer's stream thread: builds streamed upload batches off the frame thread, in slices the frame submits.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads), §4 (Streaming frame bounds) · context/lib/boot_sequence.md §2
//
// The thread knows nothing of the resource it builds for. A consumer opens a
// lane, sends jobs that write a batch, and receives the batch back as
// finished command buffers cut on record boundaries. The thread creates and
// maps staging, records copies and finishes encoders; it never submits: the
// frame thread submits every slice, in order, through the renderer's one
// submit chokepoint (`uploads::stream_landing`).

mod build_clock;
mod thread;

#[cfg(test)]
mod tests;

pub(crate) use build_clock::BuildClock;
pub(crate) use thread::{BuiltSlice, LaneMessage, StreamLane, StreamThread};

use crate::render::uploads::StagedUploads;

/// A batch to build on the stream thread, from the plain data and target
/// handles the job carries. Runs under the build's error scopes; an `Err`,
/// a panic or a wgpu validation error fails the build.
pub(crate) trait StreamJob: Send + 'static {
    /// Write the batch, marking its records. `scratch` is the lane's reused
    /// byte vector for a batch built here.
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String>;
}

/// What a job wrote.
pub(crate) struct BuiltBatch {
    pub(crate) uploads: StagedUploads,
    /// The batch's byte vector goes back to the job's sender once built,
    /// not to the lane's scratch: only a batch a test packed by hand.
    pub(crate) return_scratch: bool,
}
