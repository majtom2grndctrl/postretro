//! A streamed cluster's id-57 cells on the frame thread: the cells it places
//! at their fixed ranges and the whole direct cells it completes, and each
//! cell's release. Nothing here reads a payload byte: the decode workers
//! checked every row (`cell_checks.rs`), and the stream thread builds each
//! cell's words (`cell_requests.rs`).
//! See: context/lib/rendering_pipeline.md §4 (Mover state lighting, Cluster SH
//! residency)

use super::*;

impl MoverChannelResources {
    /// Whether a streamed level's chunks carry this table's checks, for the
    /// level's life: its whole direct table had cells waiting for terms at
    /// load, or a table is pooled. A session's checker and the drain's need
    /// for a verdict both key on this, so a cell a reset hands back after
    /// the session took its checker still arrives checked.
    pub(in crate::render) fn checks_streamed_chunks(&self) -> bool {
        self.streamed.as_ref().is_some_and(|streamed| {
            streamed.whole_waited_at_load
                || self.direct.pool.is_some()
                || self.bounce.pool.is_some()
        })
    }

    /// Whether a streamed cluster can bring this table anything now: a whole
    /// direct cell still waiting for its terms, or a pooled payload.
    pub(in crate::render) fn has_streamed_cells(&self) -> bool {
        self.streamed.as_ref().is_some_and(|streamed| {
            streamed.direct_written.is_some()
                || self.direct.pool.is_some()
                || self.bounce.pool.is_some()
        })
    }

    /// Whether a cluster bringing `first_cells` first can complete a direct
    /// cell from its id-41/45 rows: a whole cell still waiting for its
    /// borrowed terms, or a pooled direct cell it places.
    pub(in crate::render) fn wants_terms(&self, first_cells: &[u32]) -> bool {
        self.streamed.as_ref().is_some_and(|streamed| {
            streamed.direct_written.is_some()
                || (self.direct.pool.is_some()
                    && first_cells
                        .iter()
                        .any(|&cell| self.layout.plan_of_cell(cell).is_some()))
        })
    }

    /// Whether listed cell `cell` places a payload per resident cluster in
    /// either table.
    pub(in crate::render) fn pools_cell(&self, cell: u32) -> bool {
        (self.direct.pool.is_some() && self.layout.plan_of_cell(cell).is_some())
            || (self.bounce.pool.is_some() && self.bounce_layout.plan_of_cell(cell).is_some())
    }

    /// Pool bytes allocated and bytes resident cells fill, over both tables:
    /// the channel's share of the streamed SH pool. The first figure is the
    /// whole payload from load, and never changes.
    pub(in crate::render) fn pool_bytes(&self) -> (u64, u64) {
        let (direct, bounce) = (self.direct.pool_bytes(), self.bounce.pool_bytes());
        (direct.0 + bounce.0, direct.1 + bounce.1)
    }

    /// The cells one streamed cluster brings: each pooled cell `first_cells`
    /// names (cells whose first resident cluster this is) at its fixed
    /// range, and each whole direct cell still waiting that the cluster's
    /// rows complete. `rows` are record headers alone: the cluster's verdict
    /// already holds every content check ([`ChannelCellChecks`]), and the
    /// stream thread builds the words from the same rows
    /// ([`ChannelCellBuilder`]), so its build cannot refuse.
    pub(in crate::render) fn stage_cluster(
        &mut self,
        rows: &ClusterTermRows<'_>,
        first_cells: &[u32],
    ) -> Result<ClusterChannelWrites, MoverChannelError> {
        let mut out = ClusterChannelWrites::default();
        let result = self.place_cluster(rows, first_cells, &mut out);
        if let Err(error) = result {
            self.undo_cluster(&out);
            return Err(error);
        }
        Ok(out)
    }

    /// [`Self::stage_cluster`] behind the checks the decode workers run
    /// ([`ChannelCellChecks`]): the old arrival in one call, for tests that
    /// hand the channel rows directly.
    #[cfg(test)]
    pub(in crate::render) fn stage_checked(
        &mut self,
        rows: &ClusterTermRows<'_>,
        first_cells: &[u32],
    ) -> Result<ClusterChannelWrites, MoverChannelError> {
        if let Some(checks) = self.cell_checks() {
            checks.check_rows(rows)?;
        }
        self.stage_cluster(rows, first_cells)
    }

    fn place_cluster(
        &mut self,
        rows: &ClusterTermRows<'_>,
        first_cells: &[u32],
        out: &mut ClusterChannelWrites,
    ) -> Result<(), MoverChannelError> {
        let Some(streamed) = self.streamed.as_ref() else {
            return Ok(());
        };
        // A whole direct table's cells waiting for a borrowed term.
        if let Some(written) = streamed.direct_written.as_ref() {
            let mut cells: Vec<u32> = rows
                .static_rows
                .iter()
                .map(|row| row.cell)
                .chain(rows.animated_rows.iter().map(|row| row.cell))
                .chain(rows.channel_rows.iter().map(|row| row.cell))
                .collect();
            cells.sort_unstable();
            cells.dedup();
            for cell in cells {
                let Some(plan) = self.layout.plan_of_cell(cell) else {
                    continue;
                };
                if written[plan] {
                    continue;
                }
                out.writes.push(PlacedWrite {
                    table: TableKind::Direct,
                    plan,
                    cell,
                    base: self.layout.whole_base(plan).unwrap_or(NO_BASE),
                    pooled: false,
                    placed_here: false,
                });
            }
        }

        // Pooled cells this cluster brings first.
        let mut placed = Vec::new();
        for &cell in first_cells {
            if self.direct.pool.is_some()
                && let Some(plan) = self.layout.plan_of_cell(cell)
            {
                placed.push((TableKind::Direct, plan, cell));
            }
            if self.bounce.pool.is_some()
                && let Some(plan) = self.bounce_layout.plan_of_cell(cell)
            {
                placed.push((TableKind::Bounce, plan, cell));
            }
        }
        for (table, plan, cell) in placed {
            let (pool, payload_word) = match table {
                TableKind::Direct => (self.direct.pool.as_mut(), self.direct.payload_word),
                TableKind::Bounce => (self.bounce.pool.as_mut(), self.bounce.payload_word),
            };
            let (range, placed_here) = pool
                .and_then(|pool| {
                    let existed = pool.range(plan).is_some();
                    pool.place(plan).map(|range| (range, !existed))
                })
                .ok_or_else(|| MoverChannelError(format!("cell plan {plan} cannot place")))?;
            out.writes.push(PlacedWrite {
                table,
                plan,
                cell,
                base: payload_word as u32 + range.start,
                pooled: true,
                placed_here,
            });
        }
        Ok(())
    }

    /// Free the ranges `writes` newly placed: a later step of the install
    /// failed. A range the cell held before the cluster stays placed: its
    /// pending release frees it and writes the cell's not-resident base
    /// word, which a release here would leave pointing at a freed range.
    pub(in crate::render) fn undo_cluster(&mut self, writes: &ClusterChannelWrites) {
        for write in writes.writes.iter().filter(|write| write.placed_here) {
            if let Some(pool) = self.table_mut(write.table).pool.as_mut() {
                pool.release(write.plan);
            }
        }
    }

    /// The cluster's placement completed: a whole table's cells it writes
    /// are marked written, so no later cluster writes them again. Returns
    /// the plans it marked, which [`Self::hand_back_cells`] takes back if
    /// the install is dropped before its writes land.
    pub(in crate::render) fn commit_cluster(
        &mut self,
        writes: &ClusterChannelWrites,
    ) -> Vec<usize> {
        let Some(streamed) = self.streamed.as_mut() else {
            return Vec::new();
        };
        let Some(written) = streamed.direct_written.as_mut() else {
            return Vec::new();
        };
        let mut marked = Vec::new();
        for write in writes.writes.iter().filter(|write| !write.pooled) {
            if !std::mem::replace(&mut written[write.plan], true) {
                marked.push(write.plan);
            }
        }
        if written.iter().all(|written| *written) {
            streamed.direct_written = None;
        }
        marked
    }

    /// Whole direct cells a dropped install had marked written (a reset
    /// before its writes landed): each waits again for the next cluster
    /// carrying its terms. The whole table outlives the session, so a cell
    /// whose writes landed stays written.
    pub(in crate::render) fn hand_back_cells(&mut self, plans: &[usize]) {
        if plans.is_empty() {
            return;
        }
        let cells = self.layout.cell_count();
        let Some(streamed) = self.streamed.as_mut() else {
            return;
        };
        let written = streamed
            .direct_written
            .get_or_insert_with(|| vec![true; cells]);
        for &plan in plans {
            if let Some(written) = written.get_mut(plan) {
                *written = false;
            }
        }
    }

    /// The last resident cluster carrying listed cell `cell` left: free its
    /// pooled payloads, and name in `released` each table's base word (by
    /// table index, direct 0, and byte offset) that must read [`NO_BASE`],
    /// in a request that lands before any later install can reuse the range.
    pub(in crate::render) fn release_cell(
        &mut self,
        released: &mut Vec<(usize, u64)>,
        cell: u32,
    ) -> Result<(), UploadError> {
        for kind in [TableKind::Direct, TableKind::Bounce] {
            let (plan, offset) = match kind {
                TableKind::Direct => {
                    let plan = self.layout.plan_of_cell(cell);
                    (plan, plan.map(|plan| self.layout.base_byte_offset(plan)))
                }
                TableKind::Bounce => {
                    let plan = self.bounce_layout.plan_of_cell(cell);
                    (
                        plan,
                        plan.map(|plan| self.bounce_layout.base_byte_offset(plan)),
                    )
                }
            };
            let (Some(plan), Some(offset)) = (plan, offset) else {
                continue;
            };
            let table = self.table_mut(kind);
            if table
                .pool
                .as_mut()
                .and_then(|pool| pool.release(plan))
                .is_some()
            {
                if offset
                    .checked_add(4)
                    .is_none_or(|end| end > table.buffer.size())
                {
                    return Err(UploadError::Bounds);
                }
                released.push((kind as usize, offset));
            }
        }
        Ok(())
    }

    /// A new residency session starts with no cell resident: every pooled
    /// cell is forgotten here, and each pooled table's run of base words
    /// (table index, first byte offset, cells) returns for a replacement
    /// clear's requests to set to [`NO_BASE`]. A first generation's tables
    /// already read so from load.
    pub(in crate::render) fn clear_pools(&mut self) -> Vec<(usize, u64, u32)> {
        let mut runs = Vec::new();
        for kind in [TableKind::Direct, TableKind::Bounce] {
            let (bases, cells) = match kind {
                TableKind::Direct => (self.layout.base_byte_offset(0), self.layout.cell_count()),
                TableKind::Bounce => (
                    self.bounce_layout.base_byte_offset(0),
                    self.bounce_layout.cell_count(),
                ),
            };
            let Some(pool) = self.table_mut(kind).pool.as_mut() else {
                continue;
            };
            pool.clear();
            if cells > 0 {
                runs.push((kind as usize, bases, cells as u32));
            }
        }
        runs
    }

    /// [`Self::release_cell`] with its base words staged into `uploads`:
    /// tests with no stream.
    #[cfg(test)]
    pub(in crate::render) fn release_cell_into(
        &mut self,
        uploads: &mut StagedUploads,
        cell: u32,
    ) -> Result<(), UploadError> {
        let mut released = Vec::new();
        self.release_cell(&mut released, cell)?;
        let buffers = self.table_buffers();
        for (table, offset) in released {
            uploads.write_buffer(&buffers[table], offset, &NO_BASE.to_le_bytes())?;
        }
        Ok(())
    }

    /// Build and stage `writes` into a batch on this thread from the rows
    /// the cluster brought (tests with no stream).
    #[cfg(test)]
    pub(in crate::render) fn stage_writes(
        &self,
        uploads: &mut StagedUploads,
        writes: &ClusterChannelWrites,
        rows: &ClusterTermRows<'_>,
    ) -> Result<(), CellStageError> {
        let requests = self.cell_writes(writes);
        let builder = self.cell_builder();
        stage_cell_writes(
            uploads,
            &self.table_buffers(),
            &requests,
            builder.as_ref(),
            rows,
        )
    }

    pub(super) fn table_mut(&mut self, kind: TableKind) -> &mut ChannelTable {
        match kind {
            TableKind::Direct => &mut self.direct,
            TableKind::Bounce => &mut self.bounce,
        }
    }
}
