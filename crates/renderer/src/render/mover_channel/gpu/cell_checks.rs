//! A streamed cluster's id-57 content checks, run where its chunk is decoded
//! on a read/decode worker, never on the frame thread: every arriving row's
//! direct payload (each record's mask tight against its q bytes, own tiles
//! finite), its bounce tiles, and each direct or bounce cell the cluster can
//! write, borrowed id-41/45 terms included. The renderer refuses the cluster
//! from the verdict in the drain that admits it; placement then reads only
//! record headers, and the stream thread's build of the same rows cannot
//! fail.
//! See: context/lib/rendering_pipeline.md §4 (Mover state lighting, Cluster
//! SH residency)

use super::*;

/// What a streamed level's id-57 checks read, shared with the decode
/// workers: the kept structure, both layouts, and which tables a cluster can
/// write. Fixed at load, so a chunk's verdict depends on the chunk alone.
#[derive(Clone)]
pub(in crate::render) struct ChannelCellChecks {
    builder: ChannelCellBuilder,
    direct_pooled: bool,
    bounce_pooled: bool,
    /// A whole direct table whose cells waited for borrowed terms at load.
    /// Fixed for the level, as the checker a session takes is: a cell a
    /// reset hands back still waits under it.
    whole_waiting: bool,
}

impl std::fmt::Debug for ChannelCellChecks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelCellChecks")
            .field("direct_pooled", &self.direct_pooled)
            .field("bounce_pooled", &self.bounce_pooled)
            .field("whole_waiting", &self.whole_waiting)
            .finish_non_exhaustive()
    }
}

impl MoverChannelResources {
    /// The checks a streamed level's chunks need: `None` when no cluster
    /// can bring the channel anything this level. Built from load facts
    /// alone, so one taken at any point in the level checks what every
    /// later drain can place.
    pub(in crate::render) fn cell_checks(&self) -> Option<ChannelCellChecks> {
        if !self.checks_streamed_chunks() {
            return None;
        }
        Some(ChannelCellChecks {
            builder: self.cell_builder()?,
            direct_pooled: self.direct.pool.is_some(),
            bounce_pooled: self.bounce.pool.is_some(),
            whole_waiting: self
                .streamed
                .as_ref()
                .is_some_and(|streamed| streamed.whole_waited_at_load),
        })
    }
}

impl ChannelCellChecks {
    /// Whether a cluster's id-41/45 rows can complete a direct cell: then
    /// the checks read them.
    pub(in crate::render) fn reads_terms(&self) -> bool {
        self.direct_pooled || self.whole_waiting
    }

    /// Every check a cluster bringing `rows` must pass before any of it
    /// places. Each row is checked whole, every copy of it and every cell it
    /// can write, not only the cells it happens to bring first: any carrying
    /// cluster may be a cell's first, and the same PRL is accepted or refused
    /// alike in every mode and every order.
    pub(in crate::render) fn check_rows(
        &self,
        rows: &ClusterTermRows<'_>,
    ) -> Result<(), MoverChannelError> {
        #[cfg(test)]
        crate::render::uploads::work_counters::read(rows_bytes(rows));
        let builder = &self.builder;
        let structure = &*builder.structure;
        let section = &structure.section;
        let direct_streams = !section.payload_held(MoverChannelBlock::Direct);
        let bounce_streams = !section.payload_held(MoverChannelBlock::Bounce);
        if direct_streams || bounce_streams {
            for row in &rows.channel_rows {
                let Some(position) = section.listed_position(row.cell as usize) else {
                    return Err(MoverChannelError(format!(
                        "a streamed row names affinity cell {}, which the section does not list",
                        row.cell
                    )));
                };
                let payload = section
                    .cell_payload(position, &structure.slices[position], Some(*row))
                    .map_err(|error| MoverChannelError(error.to_string()))?;
                if direct_streams {
                    check_direct_cell(section, position, payload)?;
                }
                if bounce_streams && let Some(plan) = builder.bounce_layout.plan_of_cell(row.cell) {
                    builder.bounce_layout.check_cell(section, plan, payload)?;
                }
            }
        }
        if self.reads_terms() {
            // A pooled cell is brought by its id-57 row; a whole table's cell
            // waiting for terms by any row naming it.
            let mut cells: Vec<u32> = rows.channel_rows.iter().map(|row| row.cell).collect();
            if self.whole_waiting {
                cells.extend(rows.static_rows.iter().map(|row| row.cell));
                cells.extend(rows.animated_rows.iter().map(|row| row.cell));
            }
            cells.sort_unstable();
            cells.dedup();
            for cell in cells {
                if let Some(plan) = builder.layout.plan_of_cell(cell) {
                    builder.check_direct(rows, plan, cell)?;
                }
            }
        }
        if self.bounce_pooled {
            for row in &rows.channel_rows {
                if let Some(plan) = builder.bounce_layout.plan_of_cell(row.cell) {
                    builder.check_bounce(rows, plan, row.cell)?;
                }
            }
        }
        Ok(())
    }
}

/// The payload bytes `rows` carries, which the checks read (tests count
/// where they run).
#[cfg(test)]
fn rows_bytes(rows: &ClusterTermRows<'_>) -> u64 {
    let halves = |tiles: &MoverHalves<'_>| match tiles {
        MoverHalves::Decoded(halves) => halves.len() as u64 * 2,
        MoverHalves::Encoded(bytes) => bytes.len() as u64,
    };
    rows.channel_rows
        .iter()
        .map(|row| (row.direct.len() + row.bounce.len()) as u64)
        .chain(
            rows.static_rows
                .iter()
                .chain(&rows.animated_rows)
                .map(|row| halves(&row.tiles)),
        )
        .sum()
}
