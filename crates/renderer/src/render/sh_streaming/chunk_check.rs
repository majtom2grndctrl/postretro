//! A streamed level's content checks of one decoded chunk, as the
//! [`ShChunkChecker`] the session hands its read/decode workers: they run
//! beside the decode, off the frame thread, and the chunk arrives with its
//! verdict. Today the checks are id 57's (`mover_channel`'s
//! `ChannelCellChecks`); placement makes the refusal from the verdict and
//! reads only record headers.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

use std::sync::Arc;

use postretro_level_format::mover_probe_channel::{MoverHalves, parse_streamed_rows};
use postretro_level_loader::{ShChunkChecker, ShChunkVerdict};

use super::mover_cells::{cluster_term_rows, term_row_views};
use super::payload::SparseRowView;
use super::*;
use crate::render::mover_channel::{ChannelCellChecks, MoverChannelResources};

/// The checks a level's chunks need, shared by every worker that decodes
/// them.
#[derive(Debug)]
pub(in crate::render) struct ShChunkChecks {
    mover: ChannelCellChecks,
}

impl ShChunkChecks {
    /// The level's checker: `None` when its chunks carry nothing the
    /// renderer checks.
    pub(in crate::render) fn for_level(
        mover_channel: &MoverChannelResources,
    ) -> Option<Arc<dyn ShChunkChecker>> {
        let mover = mover_channel.cell_checks()?;
        Some(Arc::new(Self { mover }))
    }

    fn check_mover(&self, chunk: &DecodedClusterShPayload) -> Result<(), String> {
        let channel_rows = match chunk.mover_channel_rows() {
            Some(block) => parse_streamed_rows(block).map_err(|error| error.to_string())?,
            None => Vec::new(),
        };
        let term_rows = if self.mover.reads_terms() {
            term_row_views(chunk.cluster_id, chunk).map_err(|error| error.to_string())?
        } else {
            Vec::new()
        };
        let rows = cluster_term_rows(channel_rows, &term_rows, |row: &SparseRowView<'_>| {
            (
                row.row,
                &row.entry_tile_f16_offsets,
                MoverHalves::Encoded(row.tiles),
            )
        });
        self.mover
            .check_rows(&rows)
            .map_err(|error| error.to_string())
    }
}

impl ShChunkChecker for ShChunkChecks {
    fn check(&self, chunk: &DecodedClusterShPayload) -> ShChunkVerdict {
        match self.check_mover(chunk) {
            Ok(()) => ShChunkVerdict::Valid,
            Err(reason) => ShChunkVerdict::Refused(reason),
        }
    }
}
