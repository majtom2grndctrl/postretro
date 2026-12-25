// The renderer's stream thread: builds streamed upload batches off the frame thread, in slices the frame submits.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads), §4 (Streaming frame bounds) · context/lib/boot_sequence.md §2
//
// The thread knows nothing of the resource it builds for. A consumer opens a
// lane, sends jobs that write a batch, and receives the batch back as
// finished command buffers cut on record boundaries. The thread creates and
// maps staging, records copies and finishes encoders; it never submits: the
// frame thread submits every slice, in order, through the renderer's one
// submit chokepoint (`uploads::stream_landing`). It also frees the staging
// every pool gives up (`uploads::surplus_staging`).

mod build_clock;
mod commands;
mod pending;
mod thread;

#[cfg(test)]
mod tests;

pub(crate) use build_clock::BuildClock;
pub(crate) use pending::LaneRank;
#[cfg(test)]
pub(crate) use thread::without_waiting;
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

/// A request's payload bytes, reserved on its level's stream payload row
/// from its send until the payload drops: built, or dropped unbuilt by a
/// reset or a closed lane, on the stream thread either way.
pub(crate) struct PayloadHold {
    row: postretro_memory::HostRow,
    bytes: u64,
}

impl PayloadHold {
    pub(crate) fn new(row: &postretro_memory::HostRow, bytes: u64) -> Self {
        row.add_reserved(bytes);
        Self {
            row: row.clone(),
            bytes,
        }
    }
}

impl Drop for PayloadHold {
    fn drop(&mut self) {
        self.row.release_reserved(self.bytes);
    }
}

/// What a job wrote.
pub(crate) struct BuiltBatch {
    pub(crate) uploads: StagedUploads,
    /// The batch's byte vector goes back to the job's sender once built,
    /// not to the lane's scratch: only a batch a test packed by hand.
    pub(crate) return_scratch: bool,
}
