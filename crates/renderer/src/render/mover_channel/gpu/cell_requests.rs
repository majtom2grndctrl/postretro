//! A cluster's id-57 cell writes as plain data, for its install request, and
//! their build and staging on the stream thread: each cell's words come from
//! the cluster's own rows there, at the range placement gave it.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)

use super::*;

/// One cell the stream thread builds: its table (direct 0, bounce 1), plan
/// and affinity cell, and the byte offset its payload lands at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) struct CellBuild {
    pub(in crate::render) table: usize,
    pub(in crate::render) plan: usize,
    pub(in crate::render) cell: u32,
    pub(in crate::render) offset: u64,
}

/// One cluster's channel writes, resolved to byte offsets: each cell to
/// build, then each pooled cell's base word, published after the payloads.
/// Names no GPU type and holds no payload byte.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::render) struct ChannelCellWrites {
    pub(in crate::render) cells: Vec<CellBuild>,
    pub(in crate::render) bases: Vec<(usize, u64, u32)>,
}

impl ChannelCellWrites {
    pub(in crate::render) fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.bases.is_empty()
    }
}

impl MoverChannelResources {
    /// `writes` as plain data for an install request: where each cell lands.
    pub(in crate::render) fn cell_writes(
        &self,
        writes: &ClusterChannelWrites,
    ) -> ChannelCellWrites {
        let mut out = ChannelCellWrites::default();
        for write in &writes.writes {
            out.cells.push(CellBuild {
                table: write.table as usize,
                plan: write.plan,
                cell: write.cell,
                offset: u64::from(write.base) * 4,
            });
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

    /// What the stream thread builds a streamed level's cells from: the kept
    /// structure and both layouts, shared, never copied. `None` on a level
    /// whose channel streams nothing.
    pub(in crate::render) fn cell_builder(&self) -> Option<ChannelCellBuilder> {
        self.streamed.as_ref().map(|streamed| ChannelCellBuilder {
            structure: Arc::clone(&streamed.structure),
            layout: Arc::clone(&self.layout),
            bounce_layout: Arc::clone(&self.bounce_layout),
        })
    }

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
        let cells = writes.cells.iter().all(|build| {
            let words = match build.table {
                0 => self.layout.plan_payload_words(build.plan),
                _ => self.bounce_layout.plan_payload_words(build.plan),
            };
            fits(build.table, build.offset, words as u64 * 4)
        });
        let bases = writes
            .bases
            .iter()
            .all(|&(table, offset, _)| fits(table, offset, 4));
        if cells && bases {
            Ok(())
        } else {
            Err(UploadError::Bounds)
        }
    }
}

/// A streamed level's cell structure and layouts, shared with the stream
/// thread: placement checks a cell through it, and the build writes the
/// cell's words through it from the same rows.
#[derive(Clone)]
pub(in crate::render) struct ChannelCellBuilder {
    pub(super) structure: Arc<StreamedStructure>,
    pub(super) layout: Arc<MoverChannelLayout>,
    pub(super) bounce_layout: Arc<BounceLayout>,
}

impl std::fmt::Debug for ChannelCellBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelCellBuilder").finish_non_exhaustive()
    }
}

impl ChannelCellBuilder {
    /// Direct cell `plan`'s payload and borrowed rows from `rows`: a cluster
    /// bringing part of a gated cell's terms but not all refuses.
    fn direct_inputs<'a>(
        &'a self,
        rows: &ClusterTermRows<'a>,
        plan: usize,
        cell: u32,
    ) -> Result<
        (
            MoverCellPayload<'a>,
            Option<TermRow<'a>>,
            Option<TermRow<'a>>,
        ),
        MoverChannelError,
    > {
        let section = &self.structure.section;
        let (needs_static, needs_animated) = self.layout.plan_needs(plan);
        let (static_valid, animated_valid) = self.layout.plan_valid_masks(plan);
        let static_row = find_row(&rows.static_rows, cell, static_valid);
        let animated_row = find_row(&rows.animated_rows, cell, animated_valid);
        let streamed_payload = !section.payload_held(MoverChannelBlock::Direct);
        let row = channel_row(rows, cell);
        if (streamed_payload && row.is_none())
            || (needs_static && static_row.is_none())
            || (needs_animated && animated_row.is_none())
        {
            return Err(MoverChannelError(format!(
                "a cluster brings part of affinity cell {cell}'s gated terms but not all of them"
            )));
        }
        let payload =
            self.layout
                .plan_direct_payload(section, &self.structure.slices, plan, row)?;
        Ok((payload, static_row, animated_row))
    }

    fn bounce_payload<'a>(
        &'a self,
        rows: &ClusterTermRows<'a>,
        plan: usize,
        cell: u32,
    ) -> Result<MoverCellPayload<'a>, MoverChannelError> {
        let section = &self.structure.section;
        let position = self.bounce_layout.position(plan);
        section
            .cell_payload(
                position,
                &self.structure.slices[position],
                channel_row(rows, cell),
            )
            .map_err(|error| MoverChannelError(error.to_string()))
    }

    /// Every check direct cell `plan`'s build makes, reading `rows` in place.
    pub(super) fn check_direct(
        &self,
        rows: &ClusterTermRows<'_>,
        plan: usize,
        cell: u32,
    ) -> Result<(), MoverChannelError> {
        let (payload, static_row, animated_row) = self.direct_inputs(rows, plan, cell)?;
        self.layout.check_cell(
            &self.structure.section,
            plan,
            payload,
            static_row,
            animated_row,
        )
    }

    /// Every check bounce cell `plan`'s build makes, reading `rows` in place.
    pub(super) fn check_bounce(
        &self,
        rows: &ClusterTermRows<'_>,
        plan: usize,
        cell: u32,
    ) -> Result<(), MoverChannelError> {
        let payload = self.bounce_payload(rows, plan, cell)?;
        self.bounce_layout
            .check_cell(&self.structure.section, plan, payload)
    }

    /// Cell `build`'s payload words from `rows` (the stream thread).
    pub(in crate::render) fn build(
        &self,
        rows: &ClusterTermRows<'_>,
        build: &CellBuild,
    ) -> Result<Vec<u32>, MoverChannelError> {
        let section = &self.structure.section;
        let write = if build.table == TableKind::Direct as usize {
            let (payload, static_row, animated_row) =
                self.direct_inputs(rows, build.plan, build.cell)?;
            self.layout
                .cell_write(section, build.plan, payload, static_row, animated_row)?
        } else {
            let payload = self.bounce_payload(rows, build.plan, build.cell)?;
            self.bounce_layout
                .cell_write(section, build.plan, payload)?
        };
        Ok(write.words)
    }
}

fn channel_row<'a>(rows: &ClusterTermRows<'a>, cell: u32) -> Option<MoverStreamedRow<'a>> {
    rows.channel_rows
        .iter()
        .find(|row| row.cell == cell)
        .copied()
}

/// Why a cell's build failed on the stream thread: a placed install cannot
/// refuse, so this is fatal.
#[derive(Debug)]
pub(in crate::render) enum CellStageError {
    Build(MoverChannelError),
    Upload(UploadError),
}

impl std::fmt::Display for CellStageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Build(error) => write!(f, "mover channel cell build failed: {}", error.0),
            Self::Upload(error) => write!(f, "mover channel cell write: {error}"),
        }
    }
}

/// Build and stage `writes` into `tables` (direct first) from the cluster's
/// `rows`: each cell's payload a record of its own, then the base words
/// among the batch's naming writes, so no base points at unwritten words.
pub(in crate::render) fn stage_cell_writes(
    uploads: &mut StagedUploads,
    tables: &[crate::render::GpuBuffer; 2],
    writes: &ChannelCellWrites,
    builder: Option<&ChannelCellBuilder>,
    rows: &ClusterTermRows<'_>,
) -> Result<(), CellStageError> {
    if !writes.cells.is_empty() {
        let builder = builder.ok_or(CellStageError::Build(MoverChannelError(
            "a cell write names a level whose channel streams nothing".to_owned(),
        )))?;
        for build in &writes.cells {
            let words = builder.build(rows, build).map_err(CellStageError::Build)?;
            uploads
                .write_buffer(
                    &tables[build.table],
                    build.offset,
                    bytemuck::cast_slice(&words),
                )
                .map_err(CellStageError::Upload)?;
            uploads.end_record();
        }
    }
    let uploads = uploads.naming();
    for &(table, offset, base) in &writes.bases {
        uploads
            .write_buffer(&tables[table], offset, &base.to_le_bytes())
            .map_err(CellStageError::Upload)?;
    }
    Ok(())
}
