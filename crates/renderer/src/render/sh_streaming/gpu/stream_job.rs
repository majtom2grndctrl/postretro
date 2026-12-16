//! SH's stream jobs: the target handles a request names, and each job's
//! build into a batch of records on the stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

use std::sync::Arc;

use super::upload::pack_word_request;
use super::*;
use crate::render::mover_channel::{MoverChannelResources, NO_BASE};
use crate::render::sh_streaming::requests::{MoverTable, WordRequest};
use crate::render::stream_thread::{BuiltBatch, StreamJob};

/// The handles an SH request's targets resolve to, taken when it is sent:
/// the generation it names. Tracked handles, so their ledger rows stay
/// while the job waits to build.
pub(in crate::render::sh_streaming) struct ShStreamTargets {
    compose_indirection: GpuBuffer,
    sampled_indirection: GpuBuffer,
    depth_moments: GpuTexture,
    /// Each sparse family's row-pair buffer.
    row_pairs: Vec<(u32, GpuBuffer)>,
    mover_tables: [GpuBuffer; 2],
    grid: [u32; 3],
}

impl ShStreamTargets {
    fn row_pairs(&self, section_id: u32) -> Result<&GpuBuffer, String> {
        self.row_pairs
            .iter()
            .find(|(section, _)| *section == section_id)
            .map(|(_, buffer)| buffer)
            .ok_or_else(|| format!("no row-pair buffer for sparse family {section_id}"))
    }
}

impl StreamingGpuPools {
    /// The current generation's targets for a request.
    pub(in crate::render::sh_streaming) fn stream_targets(
        &self,
        mover_channel: &MoverChannelResources,
        grid: [u32; 3],
    ) -> Arc<ShStreamTargets> {
        let row_pairs = [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
            .into_iter()
            .filter_map(|section| {
                self.row_pair_target(section, 0)
                    .ok()
                    .map(|buffer| (section, buffer.clone()))
            })
            .collect();
        Arc::new(ShStreamTargets {
            compose_indirection: self.compose_indirection.clone(),
            sampled_indirection: self.sampled_indirection.clone(),
            depth_moments: self.depth_moments.clone(),
            row_pairs,
            mover_tables: mover_channel.table_buffers(),
            grid,
        })
    }
}

/// One SH batch to build on the stream thread.
pub(in crate::render::sh_streaming) enum ShStreamJob {
    /// A promotion and eviction pass's words, or a victim round's: packed
    /// here from the values the request captured.
    Words {
        request: WordRequest,
        targets: Arc<ShStreamTargets>,
    },
    /// A batch the frame thread packed with its targets' handles: an install
    /// (until its pack moves here) or a session clear's staged part. Staged,
    /// recorded and finished here; its byte vector goes back to the frame.
    Packed(StagedUploads),
    /// A build that fails (tests: a failed build is fatal).
    #[cfg(test)]
    Fail(String),
}

impl StreamJob for ShStreamJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        match *self {
            Self::Words { request, targets } => {
                let mut uploads = StagedUploads::from_scratch(scratch, 0);
                write_word_request(&mut uploads, &request, &targets)
                    .map_err(|error| error.to_string())?;
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: false,
                })
            }
            Self::Packed(uploads) => {
                drop(scratch);
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: true,
                })
            }
            #[cfg(test)]
            Self::Fail(reason) => {
                drop(scratch);
                Err(reason)
            }
        }
    }
}

/// Stage a word request, one record per copy: its row pairs, then compose
/// words, sampled words and moment texels as each per-cluster writer ordered
/// them, then released mover cells. None names another's data, so its
/// slices may end between any two.
fn write_word_request(
    uploads: &mut StagedUploads,
    request: &WordRequest,
    targets: &ShStreamTargets,
) -> Result<(), ShResidencyDrainError> {
    for &(section_id, row) in &request.row_clears {
        let buffer =
            targets
                .row_pairs(section_id)
                .map_err(|_| ShResidencyDrainError::GpuCapacity {
                    reason: "a cleared sparse row names no row-pair buffer",
                })?;
        uploads.write_buffer(buffer, u64::from(row) * 8, &[0; 8])?;
        uploads.end_record();
    }
    let packed = pack_word_request(request, targets.grid)?;
    for (buffer, spans) in [
        (&targets.compose_indirection, &packed.compose),
        (&targets.sampled_indirection, &packed.sampled),
    ] {
        for span in spans {
            uploads.write_buffer(
                buffer,
                u64::from(span.dense_start) * std::mem::size_of::<u32>() as u64,
                &span.bytes,
            )?;
            uploads.end_record();
        }
    }
    for span in &packed.moments {
        let row_bytes =
            u32::try_from(span.row_bytes()).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
        uploads.write_texture(
            &targets.depth_moments,
            span.origin,
            &span.bytes,
            row_bytes,
            span.rows,
            wgpu::Extent3d {
                width: row_bytes / 8,
                height: span.rows,
                depth_or_array_layers: 1,
            },
        )?;
        uploads.end_record();
    }
    for &(table, offset) in &request.mover_releases {
        let buffer = match table {
            MoverTable::Direct => &targets.mover_tables[0],
            MoverTable::Bounce => &targets.mover_tables[1],
        };
        uploads.write_buffer(buffer, offset, &NO_BASE.to_le_bytes())?;
        uploads.end_record();
    }
    Ok(())
}
