//! A cluster's pooled channel-cell writes as plain data, for its install
//! request, and their staging on the stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)

use super::*;

/// One cluster's channel writes, resolved to byte offsets: each payload by
/// table (direct 0, bounce 1) and its words, then each pooled cell's base
/// word, published after the payloads. Names no GPU type.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::render) struct ChannelCellWrites {
    pub(in crate::render) payloads: Vec<(usize, u64, Vec<u32>)>,
    pub(in crate::render) bases: Vec<(usize, u64, u32)>,
}

impl MoverChannelResources {
    /// `writes` as plain data for an install request, its words moved out:
    /// undo and commit read only where each write went.
    pub(in crate::render) fn take_cell_writes(
        &self,
        writes: &mut ClusterChannelWrites,
    ) -> ChannelCellWrites {
        let mut out = ChannelCellWrites::default();
        for write in &mut writes.writes {
            out.payloads.push((
                write.table as usize,
                u64::from(write.base) * 4,
                std::mem::take(&mut write.words),
            ));
        }
        for write in writes.writes.iter().filter(|write| write.pooled) {
            let offset = match write.table {
                TableKind::Direct => self.layout.base_byte_offset(write.plan),
                TableKind::Bounce => self.bounce_layout.base_byte_offset(write.plan),
            };
            out.bases.push((write.table as usize, offset, write.base));
        }
        out
    }
}

impl MoverChannelResources {
    /// Whether every write lands inside its table: checked at placement, so
    /// the stream thread's build cannot refuse the cluster.
    pub(in crate::render) fn check_cell_writes(
        &self,
        writes: &ChannelCellWrites,
    ) -> Result<(), UploadError> {
        let size = |table: usize| match table {
            0 => self.direct.buffer.size(),
            _ => self.bounce.buffer.size(),
        };
        let fits = |table: usize, offset: u64, bytes: u64| {
            offset.is_multiple_of(4)
                && offset
                    .checked_add(bytes)
                    .is_some_and(|end| end <= size(table))
        };
        let payloads = writes
            .payloads
            .iter()
            .all(|(table, offset, words)| fits(*table, *offset, words.len() as u64 * 4));
        let bases = writes
            .bases
            .iter()
            .all(|&(table, offset, _)| fits(table, offset, 4));
        if payloads && bases {
            Ok(())
        } else {
            Err(UploadError::Bounds)
        }
    }
}

/// Stage `writes` into `tables` (direct first): each payload a record of its
/// own, then the base words among the batch's naming writes, so no base
/// points at unwritten words.
pub(in crate::render) fn stage_cell_writes(
    uploads: &mut StagedUploads,
    tables: &[crate::render::GpuBuffer; 2],
    writes: &ChannelCellWrites,
) -> Result<(), UploadError> {
    for (table, offset, words) in &writes.payloads {
        uploads.write_buffer(&tables[*table], *offset, bytemuck::cast_slice(words))?;
        uploads.end_record();
    }
    let uploads = uploads.naming();
    for &(table, offset, base) in &writes.bases {
        uploads.write_buffer(&tables[table], offset, &base.to_le_bytes())?;
    }
    Ok(())
}
