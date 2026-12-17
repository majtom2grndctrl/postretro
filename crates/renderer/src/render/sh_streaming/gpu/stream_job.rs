//! SH's stream jobs: the target handles a request names, and each job's
//! build into a batch of records on the stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

use std::sync::Arc;

use super::install_job::write_install;
use super::upload::pack_word_request;
use super::*;
use crate::render::mover_channel::{MoverChannelResources, NO_BASE};
use crate::render::sh_streaming::requests::{InstallRequest, MoverTable, WordRequest};
use crate::render::stream_thread::{BuiltBatch, StreamJob};
use crate::render::uploads::SliceBound;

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

/// An install payload's bytes, reserved on the level's stream payload row
/// from its send until the payload drops: built, or dropped unbuilt by a
/// reset or a closed lane, on the stream thread either way.
pub(in crate::render::sh_streaming) struct PayloadHold {
    row: postretro_memory::HostRow,
    bytes: u64,
}

impl PayloadHold {
    pub(in crate::render::sh_streaming) fn new(
        row: &postretro_memory::HostRow,
        bytes: u64,
    ) -> Self {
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

/// One SH batch to build on the stream thread.
pub(in crate::render::sh_streaming) enum ShStreamJob {
    /// A promotion and eviction pass's words, or a victim round's: packed
    /// here from the values the request captured.
    Words {
        request: WordRequest,
        targets: Arc<ShStreamTargets>,
        /// The landing bound: no record it stages is larger.
        record_cap: SliceBound,
    },
    /// A placed install: its payload parsed, packed and staged here, and
    /// dropped here once built.
    Install {
        request: InstallRequest,
        targets: Arc<ShInstallTargets>,
        /// The landing bound: no record it stages is larger.
        record_cap: SliceBound,
        /// The payload's bytes on the stream's host row, until it drops.
        held: PayloadHold,
    },
    /// A batch the frame thread packed with its targets' handles: a session
    /// clear's staged part (until Task 10 of `streaming-frame-bounds--sh-pool`
    /// clears in requests). Staged, recorded and finished here; its byte
    /// vector goes back to the frame.
    Packed(StagedUploads),
    /// A build that fails (tests: a failed build is fatal).
    #[cfg(test)]
    Fail(String),
}

impl StreamJob for ShStreamJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        match *self {
            Self::Words {
                request,
                targets,
                record_cap,
            } => {
                let mut uploads = StagedUploads::from_scratch(scratch, 0);
                write_word_request(&mut uploads, &request, &targets, record_cap)
                    .map_err(|error| error.to_string())?;
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: false,
                })
            }
            Self::Install {
                request,
                targets,
                record_cap,
                held,
            } => {
                let mut uploads = StagedUploads::from_scratch(scratch, request.chunk.bytes.len());
                uploads.set_record_cap(record_cap);
                let written = write_install(&mut uploads, &request, &targets);
                // The payload's bytes free here, on the stream thread.
                drop(request);
                drop(held);
                written.map_err(|error| error.to_string())?;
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
///
/// Row-pair clears and mover-cell releases each write one value, and nothing
/// else in a request writes their buffers, so their order within it is free:
/// each run of adjacent slots is one copy, cut where a record would pass
/// `record_cap`.
pub(super) fn write_word_request(
    uploads: &mut StagedUploads,
    request: &WordRequest,
    targets: &ShStreamTargets,
    record_cap: SliceBound,
) -> Result<(), ShResidencyDrainError> {
    const ROW_PAIR: [u8; 8] = [0; 8];
    let clears = request
        .row_clears
        .iter()
        .map(|&(section_id, row)| (section_id, u64::from(row)));
    for (section_id, row, rows) in fill_runs(clears, 1, max_run(record_cap, ROW_PAIR.len())) {
        let buffer =
            targets
                .row_pairs(section_id)
                .map_err(|_| ShResidencyDrainError::GpuCapacity {
                    reason: "a cleared sparse row names no row-pair buffer",
                })?;
        uploads.write_buffer_fill(buffer, row * 8, &ROW_PAIR, rows)?;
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
    let base = NO_BASE.to_le_bytes();
    let releases = request.mover_releases.iter().copied();
    for (table, offset, cells) in
        fill_runs(releases, base.len() as u64, max_run(record_cap, base.len()))
    {
        let buffer = match table {
            MoverTable::Direct => &targets.mover_tables[0],
            MoverTable::Bounce => &targets.mover_tables[1],
        };
        uploads.write_buffer_fill(buffer, offset, &base, cells)?;
        uploads.end_record();
    }
    Ok(())
}

/// The most slots of `slot_bytes` one fill record holds under `record_cap`.
fn max_run(record_cap: SliceBound, slot_bytes: usize) -> usize {
    (record_cap.bytes / slot_bytes as u64).max(1) as usize
}

/// Sorted, deduplicated `(key, slot)` writes as `(key, first slot, count)`
/// runs, a run's slots `step` apart and at most `max_run` of them.
fn fill_runs<K: Ord + Copy>(
    writes: impl Iterator<Item = (K, u64)>,
    step: u64,
    max_run: usize,
) -> Vec<(K, u64, usize)> {
    let mut writes: Vec<(K, u64)> = writes.collect();
    writes.sort_unstable();
    writes.dedup();
    let mut runs: Vec<(K, u64, usize)> = Vec::new();
    for (key, slot) in writes {
        match runs.last_mut() {
            Some((last_key, first, count))
                if *last_key == key
                    && *count < max_run
                    && *first + *count as u64 * step == slot =>
            {
                *count += 1;
            }
            _ => runs.push((key, slot, 1)),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    // Adjacent row clears are one copy however the request ordered them, a
    // repeat adds nothing, and a run stops at a gap, a family change or the
    // record cap.
    #[test]
    fn fill_runs_join_adjacent_slots_per_key_up_to_the_cap() {
        let writes = [(27, 29), (27, 27), (41, 28), (27, 28), (27, 29), (27, 31)];
        assert_eq!(
            fill_runs(writes.into_iter(), 1, 8),
            [(27, 27, 3), (27, 31, 1), (41, 28, 1)]
        );
        assert_eq!(
            fill_runs(writes.into_iter(), 1, 2),
            [(27, 27, 2), (27, 29, 1), (27, 31, 1), (41, 28, 1)]
        );
        let releases = [
            (MoverTable::Bounce, 8),
            (MoverTable::Bounce, 4),
            (MoverTable::Direct, 8),
        ];
        assert_eq!(
            fill_runs(releases.into_iter(), 4, 8),
            [(MoverTable::Direct, 8, 1), (MoverTable::Bounce, 4, 2)]
        );
    }
}
