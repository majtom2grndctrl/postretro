//! Parsed sparse cluster payloads and renderer-local upload plans.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)
//!
//! These types are intentionally CPU-only. They borrow no wgpu state. An
//! install's placement reads row headers alone ([`SparseHeaderReader`], a row
//! at a time, into a plain [`SparseRowHeader`]): every count its checks need,
//! counted in rows and entries. The stream thread parses the bodies
//! ([`parse_sparse_rows`]) when it builds the install's batch.

use postretro_level_format::cluster_sh_payloads::CLUSTER_SH_SPARSE_ROW_RECORD_SIZE;

use super::*;

/// One sparse row of a chunk with its body: the stream thread's build and
/// the mover channel's borrowed terms. From [`parse_sparse_row_headers`],
/// `lights` and `tile_f16` are empty.
#[derive(Debug, Clone)]
pub(super) struct ParsedSparseRow {
    pub(super) row: u32,
    pub(super) entry_count: u32,
    pub(super) tile_f16_count: u32,
    pub(super) lights: Vec<u32>,
    pub(super) entry_tile_f16_offsets: Vec<u32>,
    pub(super) tile_f16: Vec<u16>,
}

/// One sparse row's header as placement reads it. The reader proved its
/// entries canonical (each starts where the last ended), so their tile
/// offsets start at the row's first tile, never fall and end inside its
/// tiles: nothing holds them or checks them again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SparseRowHeader {
    pub(super) row: u32,
    pub(super) entry_count: u32,
    pub(super) tile_f16_count: u32,
}

/// A sparse row this install writes first, with its renderer-local first-fit
/// ranges. Placement holds its header only; the stream thread's build holds
/// the parsed body.
#[derive(Debug)]
pub(super) struct SparseInstallPlan {
    pub(super) section_id: u32,
    pub(super) header: SparseRowHeader,
    pub(super) entries: PoolRange,
    pub(super) tiles: PoolRange,
}

impl SparseInstallPlan {
    /// The direct row's upload over its parsed `body` (the build).
    pub(super) fn direct_upload<'a>(
        &self,
        body: &'a ParsedSparseRow,
    ) -> Result<DirectSparseRowUpload<'a>, ShResidencyDrainError> {
        let placed = self.direct_placement()?;
        let offsets = body
            .entry_tile_f16_offsets
            .iter()
            .map(|offset| {
                self.tiles
                    .start
                    .checked_add(*offset)
                    .ok_or(ShResidencyDrainError::SlotOverflow)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(DirectSparseRowUpload {
            row: placed.row,
            entry_start: placed.entry_start,
            entry_end: placed.entry_end,
            tile_f16_start: placed.tile_f16_start,
            entry_tile_f16_offsets: offsets,
            entry_count: placed.entry_count,
            tile_f16_count: placed.tile_f16_count,
            lights: &body.lights,
            tile_f16: &body.tile_f16,
        })
    }

    /// The direct row's ranges and counts, which placement checks.
    pub(super) fn direct_placement(&self) -> Result<DirectRowPlacement, ShResidencyDrainError> {
        Ok(DirectRowPlacement {
            row: self.header.row,
            entry_start: self.entries.start,
            entry_end: self
                .entries
                .start
                .checked_add(self.entries.len)
                .ok_or(ShResidencyDrainError::SlotOverflow)?,
            tile_f16_start: self.tiles.start,
            entry_count: self.header.entry_count,
            tile_f16_count: self.header.tile_f16_count,
        })
    }
}

/// Little-endian f16 halves. Tile payloads are most of a cluster's bytes, so
/// the little-endian host path is one bulk copy rather than a per-half loop.
fn f16_halves(bytes: &[u8]) -> Vec<u16> {
    if cfg!(target_endian = "little") {
        let count = bytes.len() / 2;
        let mut halves = vec![0u16; count];
        bytemuck::cast_slice_mut(&mut halves).copy_from_slice(&bytes[..count * 2]);
        return halves;
    }
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|half| u16::from_le_bytes([half[0], half[1]]))
        .collect()
}

/// Every row of a sparse block with its light list and tiles: the stream
/// thread's build, the mover channel's borrowed terms included.
pub(super) fn parse_sparse_rows(
    cluster_id: u32,
    bytes: &[u8],
) -> Result<Vec<ParsedSparseRow>, ShResidencyDrainError> {
    parse_sparse_block(cluster_id, bytes, true)
}

/// One sparse row as the mover channel's placement checks read it: its
/// entry offsets (a header, counted in entries) and its tiles, the chunk's
/// encoded bytes in place.
#[derive(Debug, Clone)]
pub(super) struct SparseRowView<'a> {
    pub(super) row: u32,
    pub(super) entry_tile_f16_offsets: Vec<u32>,
    pub(super) tiles: &'a [u8],
}

/// Every row of a sparse block with its tiles borrowed from `bytes`: checked
/// as [`parse_sparse_rows`] checks them, and nothing of a body copied.
pub(super) fn parse_sparse_row_views(
    cluster_id: u32,
    bytes: &[u8],
) -> Result<Vec<SparseRowView<'_>>, ShResidencyDrainError> {
    let headers = parse_sparse_block(cluster_id, bytes, false)?;
    // The block's length was checked whole: its tiles end it, one row's
    // after another's.
    let tile_halves: u64 = headers
        .iter()
        .map(|row| u64::from(row.tile_f16_count))
        .sum();
    let tile_bytes =
        usize::try_from(tile_halves * 2).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
    let mut at = bytes
        .len()
        .checked_sub(tile_bytes)
        .ok_or(malformed(cluster_id, "sparse tile payload is truncated"))?;
    let mut views = Vec::with_capacity(headers.len());
    for header in headers {
        let len = header.tile_f16_count as usize * 2;
        let tiles = bytes
            .get(at..at + len)
            .ok_or(malformed(cluster_id, "sparse tile payload is truncated"))?;
        at += len;
        views.push(SparseRowView {
            row: header.row,
            entry_tile_f16_offsets: header.entry_tile_f16_offsets,
            tiles,
        });
    }
    Ok(views)
}

/// Every row of a sparse block, headers only: row, counts and entry offsets,
/// checked as [`parse_sparse_rows`] checks them, with no light list or tile
/// copied. Every row at once: [`SparseHeaderReader`]'s reference in tests.
#[cfg(test)]
pub(super) fn parse_sparse_row_headers(
    cluster_id: u32,
    bytes: &[u8],
) -> Result<Vec<ParsedSparseRow>, ShResidencyDrainError> {
    parse_sparse_block(cluster_id, bytes, false)
}

/// A sparse block's row headers read one row at a time, so placement can
/// stop between rows and resume next drain. It makes every check
/// [`parse_sparse_row_headers`] makes, a row's own when it reads that row and
/// the block's totals after its last.
#[derive(Debug, Clone, Copy)]
pub(super) struct SparseHeaderReader {
    row_count: u32,
    entry_count: u32,
    tile_f16_count: u32,
    entry_base: usize,
    next_row: u32,
    expected_entry: u32,
    expected_tile: u32,
}

impl SparseHeaderReader {
    /// Check the block's header and length.
    pub(super) fn new(cluster_id: u32, bytes: &[u8]) -> Result<Self, ShResidencyDrainError> {
        let row_count =
            u32_at(bytes, 0).ok_or(malformed(cluster_id, "sparse header is truncated"))?;
        let entry_count =
            u32_at(bytes, 4).ok_or(malformed(cluster_id, "sparse header is truncated"))?;
        let tile_f16_count =
            u32_at(bytes, 8).ok_or(malformed(cluster_id, "sparse header is truncated"))?;
        if u32_at(bytes, 12) != Some(0) {
            return Err(malformed(
                cluster_id,
                "sparse header reserved word is nonzero",
            ));
        }
        let rows_bytes = (row_count as usize)
            .checked_mul(CLUSTER_SH_SPARSE_ROW_RECORD_SIZE)
            .and_then(|count| count.checked_add(16))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let entries_bytes = (entry_count as usize)
            .checked_mul(16)
            .and_then(|count| count.checked_add(rows_bytes))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let tiles_bytes = (tile_f16_count as usize)
            .checked_mul(2)
            .and_then(|count| count.checked_add(entries_bytes))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if bytes.len() != tiles_bytes {
            return Err(malformed(cluster_id, "sparse block length is invalid"));
        }
        Ok(Self {
            row_count,
            entry_count,
            tile_f16_count,
            entry_base: rows_bytes,
            next_row: 0,
            expected_entry: 0,
            expected_tile: 0,
        })
    }

    /// Rows the block holds.
    pub(super) fn row_count(&self) -> u32 {
        self.row_count
    }

    /// The next row's header, its entries checked canonical; `None` after
    /// the last row, once the block's totals check.
    pub(super) fn next(
        &mut self,
        cluster_id: u32,
        bytes: &[u8],
    ) -> Result<Option<SparseRowHeader>, ShResidencyDrainError> {
        if self.next_row == self.row_count {
            if self.expected_entry != self.entry_count {
                return Err(malformed(
                    cluster_id,
                    "sparse row count disagrees with entry count",
                ));
            }
            if self.expected_tile != self.tile_f16_count {
                return Err(malformed(
                    cluster_id,
                    "sparse tile count disagrees with entries",
                ));
            }
            return Ok(None);
        }
        let offset = 16 + self.next_row as usize * CLUSTER_SH_SPARSE_ROW_RECORD_SIZE;
        self.next_row += 1;
        let row = u32_at(bytes, offset).ok_or(malformed(cluster_id, "truncated sparse row"))?;
        let first_entry =
            u32_at(bytes, offset + 4).ok_or(malformed(cluster_id, "truncated sparse row"))?;
        let count =
            u32_at(bytes, offset + 8).ok_or(malformed(cluster_id, "truncated sparse row"))?;
        if first_entry != self.expected_entry {
            return Err(malformed(
                cluster_id,
                "sparse row records are not canonical",
            ));
        }
        let end = first_entry
            .checked_add(count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if end > self.entry_count {
            return Err(malformed(
                cluster_id,
                "sparse row count disagrees with entry count",
            ));
        }
        self.expected_entry = end;
        let mut parsed = SparseRowHeader {
            row,
            entry_count: count,
            tile_f16_count: 0,
        };
        for entry in first_entry..end {
            let offset = self.entry_base + entry as usize * 16;
            let first_tile =
                u32_at(bytes, offset + 4).ok_or(malformed(cluster_id, "truncated sparse entry"))?;
            let tile_count =
                u32_at(bytes, offset + 8).ok_or(malformed(cluster_id, "truncated sparse entry"))?;
            if u32_at(bytes, offset + 12) != Some(0) || first_tile != self.expected_tile {
                return Err(malformed(cluster_id, "sparse entries are not canonical"));
            }
            self.expected_tile = self
                .expected_tile
                .checked_add(tile_count)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            parsed.tile_f16_count = parsed
                .tile_f16_count
                .checked_add(tile_count)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
        }
        Ok(Some(parsed))
    }
}

fn parse_sparse_block(
    cluster_id: u32,
    bytes: &[u8],
    bodies: bool,
) -> Result<Vec<ParsedSparseRow>, ShResidencyDrainError> {
    let row_count = u32_at(bytes, 0).ok_or(malformed(cluster_id, "sparse header is truncated"))?;
    let entry_count =
        u32_at(bytes, 4).ok_or(malformed(cluster_id, "sparse header is truncated"))?;
    let tile_f16_count =
        u32_at(bytes, 8).ok_or(malformed(cluster_id, "sparse header is truncated"))?;
    if u32_at(bytes, 12) != Some(0) {
        return Err(malformed(
            cluster_id,
            "sparse header reserved word is nonzero",
        ));
    }
    let rows_bytes = (row_count as usize)
        .checked_mul(CLUSTER_SH_SPARSE_ROW_RECORD_SIZE)
        .and_then(|count| count.checked_add(16))
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let entries_bytes = (entry_count as usize)
        .checked_mul(16)
        .and_then(|count| count.checked_add(rows_bytes))
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let tiles_bytes = (tile_f16_count as usize)
        .checked_mul(2)
        .and_then(|count| count.checked_add(entries_bytes))
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    if bytes.len() != tiles_bytes {
        return Err(malformed(cluster_id, "sparse block length is invalid"));
    }
    let mut rows = Vec::with_capacity(row_count as usize);
    let mut expected_entry = 0u32;
    for row_index in 0..row_count as usize {
        let offset = 16 + row_index * CLUSTER_SH_SPARSE_ROW_RECORD_SIZE;
        let row = u32_at(bytes, offset).ok_or(malformed(cluster_id, "truncated sparse row"))?;
        let first_entry =
            u32_at(bytes, offset + 4).ok_or(malformed(cluster_id, "truncated sparse row"))?;
        let count =
            u32_at(bytes, offset + 8).ok_or(malformed(cluster_id, "truncated sparse row"))?;
        if first_entry != expected_entry {
            return Err(malformed(
                cluster_id,
                "sparse row records are not canonical",
            ));
        }
        expected_entry = expected_entry
            .checked_add(count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        // The block's length was proven against `entry_count`, so no row can
        // hold more entries than the header names. Refuse before reserving
        // from a count the file has not yet agreed to.
        if expected_entry > entry_count {
            return Err(malformed(
                cluster_id,
                "sparse row count disagrees with entry count",
            ));
        }
        rows.push(ParsedSparseRow {
            row,
            entry_count: count,
            tile_f16_count: 0,
            lights: Vec::with_capacity(if bodies { count as usize } else { 0 }),
            entry_tile_f16_offsets: Vec::with_capacity(count as usize),
            tile_f16: Vec::new(),
        });
    }
    if expected_entry != entry_count {
        return Err(malformed(
            cluster_id,
            "sparse row count disagrees with entry count",
        ));
    }
    let mut expected_tile = 0u32;
    let entry_base = rows_bytes;
    let mut row_index = 0usize;
    let mut row_entry_end = rows.first().map_or(0, |row| row.entry_count);
    for entry in 0..entry_count as usize {
        let offset = entry_base + entry * 16;
        let light = u32_at(bytes, offset).ok_or(malformed(cluster_id, "truncated sparse entry"))?;
        let first_tile =
            u32_at(bytes, offset + 4).ok_or(malformed(cluster_id, "truncated sparse entry"))?;
        let tile_count =
            u32_at(bytes, offset + 8).ok_or(malformed(cluster_id, "truncated sparse entry"))?;
        if u32_at(bytes, offset + 12) != Some(0) || first_tile != expected_tile {
            return Err(malformed(cluster_id, "sparse entries are not canonical"));
        }
        expected_tile = expected_tile
            .checked_add(tile_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        while entry as u32 >= row_entry_end {
            row_index = row_index
                .checked_add(1)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            let Some(row) = rows.get(row_index) else {
                return Err(malformed(cluster_id, "sparse entry has no row"));
            };
            row_entry_end = row_entry_end
                .checked_add(row.entry_count)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
        }
        let row = rows
            .get_mut(row_index)
            .ok_or(malformed(cluster_id, "sparse entry has no row"))?;
        let local_tile_offset = row.tile_f16_count;
        row.tile_f16_count = row
            .tile_f16_count
            .checked_add(tile_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if bodies {
            row.lights.push(light);
        }
        row.entry_tile_f16_offsets.push(local_tile_offset);
    }
    if expected_tile != tile_f16_count {
        return Err(malformed(
            cluster_id,
            "sparse tile count disagrees with entries",
        ));
    }
    if !bodies {
        // The block's length was checked whole above: every row's tiles are
        // there for the build to copy.
        return Ok(rows);
    }
    let tile_payload = bytes
        .get(entries_bytes..)
        .ok_or(malformed(cluster_id, "sparse tile payload is truncated"))?;
    let mut row_tile_start = 0u32;
    for row in &mut rows {
        let row_tile_end = row_tile_start
            .checked_add(row.tile_f16_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let start = usize::try_from(row_tile_start)
            .ok()
            .and_then(|value| value.checked_mul(2))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let end = usize::try_from(row_tile_end)
            .ok()
            .and_then(|value| value.checked_mul(2))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let body = tile_payload
            .get(start..end)
            .ok_or(malformed(cluster_id, "sparse tile payload is truncated"))?;
        #[cfg(test)]
        crate::render::uploads::work_counters::read(body.len() as u64);
        row.tile_f16 = f16_halves(body);
        row_tile_start = row_tile_end;
    }

    Ok(rows)
}

/// Whether entry offsets start at `allocation_start`, never fall and end
/// inside `tile_f16_count` halves: what the header reader proves of every
/// row it accepts (tests check the proof against the whole parse).
#[cfg(test)]
pub(super) fn sparse_offsets_fit_allocation(
    offsets: &[u32],
    allocation_start: u32,
    tile_f16_count: u32,
) -> bool {
    let Some(allocation_end) = allocation_start.checked_add(tile_f16_count) else {
        return false;
    };
    if offsets.is_empty() {
        return tile_f16_count == 0;
    }
    if offsets[0] != allocation_start {
        return false;
    }
    offsets
        .windows(2)
        .all(|pair| pair[0] <= pair[1] && pair[1] <= allocation_end)
        && offsets
            .last()
            .is_none_or(|&offset| offset <= allocation_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_zero_tile_entry_at_allocation_end_is_valid_but_positive_overrun_is_not() {
        // Regression: compiler-emitted id-50 rows can retain a light with no kept tiles.
        let mut block = Vec::new();
        for word in [1u32, 2, 108, 0, 8, 0, 2, 7, 0, 108, 0, 9, 108, 0, 0] {
            block.extend_from_slice(&word.to_le_bytes());
        }
        block.resize(block.len() + 108 * 2, 0);
        let rows = parse_sparse_rows(0, &block).unwrap();
        let row = &rows[0];
        assert_eq!(row.entry_tile_f16_offsets, [0, 108]);
        assert_eq!(row.tile_f16_count, 108);
        assert!(sparse_offsets_fit_allocation(
            &[4, 112],
            4,
            row.tile_f16_count
        ));
        // Moving the second start to 113 would extend the positive first entry past 108 halves.
        assert!(!sparse_offsets_fit_allocation(
            &[4, 113],
            4,
            row.tile_f16_count
        ));

        let mut empty_block = Vec::new();
        for word in [1u32, 1, 0, 0, 9, 0, 1, 7, 0, 0, 0] {
            empty_block.extend_from_slice(&word.to_le_bytes());
        }
        let empty_row = parse_sparse_rows(0, &empty_block).unwrap();
        assert_eq!(empty_row[0].tile_f16_count, 0);
        assert_eq!(empty_row[0].entry_tile_f16_offsets, [0]);
        assert!(sparse_offsets_fit_allocation(&[0], 0, 0));
        assert!(!sparse_offsets_fit_allocation(&[], 0, 1));

        // Headers carry the same counts and offsets, and no body.
        let headers = parse_sparse_row_headers(0, &block).unwrap();
        assert_eq!(headers[0].row, rows[0].row);
        assert_eq!(headers[0].entry_count, 2);
        assert_eq!(headers[0].tile_f16_count, 108);
        assert_eq!(headers[0].entry_tile_f16_offsets, [0, 108]);
        assert!(headers[0].lights.is_empty() && headers[0].tile_f16.is_empty());
        // A header parse refuses what a full parse refuses.
        assert!(parse_sparse_row_headers(0, &block[..block.len() - 2]).is_err());
    }

    /// Every row the reader yields, or its first refusal.
    fn read_all(bytes: &[u8]) -> Result<Vec<SparseRowHeader>, ShResidencyDrainError> {
        let mut reader = SparseHeaderReader::new(0, bytes)?;
        let mut rows = Vec::new();
        while let Some(row) = reader.next(0, bytes)? {
            rows.push(row);
        }
        Ok(rows)
    }

    /// A whole-parse row's header, its offsets checked canonical as the
    /// reader proves them: from zero, by each entry's tiles.
    fn header(row: &ParsedSparseRow) -> SparseRowHeader {
        assert_eq!(row.entry_tile_f16_offsets.len(), row.entry_count as usize);
        assert!(sparse_offsets_fit_allocation(
            &row.entry_tile_f16_offsets,
            0,
            row.tile_f16_count
        ));
        SparseRowHeader {
            row: row.row,
            entry_count: row.entry_count,
            tile_f16_count: row.tile_f16_count,
        }
    }

    // The reader a row at a time accepts and refuses exactly what the whole
    // header parse does, row for row: over a two-row block and every
    // single-word corruption and truncation of it.
    #[test]
    fn the_row_reader_matches_the_whole_header_parse() {
        let mut block = Vec::new();
        for word in [
            2u32, 3, 112, 0, // header: rows, entries, tile halves, reserved
            8, 0, 2, // row 8: entries 0..2
            9, 2, 1, // row 9: entry 2
            7, 0, 108, 0, // light 7: tiles 0..108
            9, 108, 0, 0, // light 9: no tiles
            4, 108, 4, 0, // light 4: tiles 108..112
        ] {
            block.extend_from_slice(&word.to_le_bytes());
        }
        block.resize(block.len() + 112 * 2, 0);
        let mut cases = vec![block.clone()];
        for word in 0..(block.len() / 4).min(32) {
            for value in [0u32, 1, 2, 3, 108, 112, u32::MAX] {
                let mut changed = block.clone();
                changed[word * 4..word * 4 + 4].copy_from_slice(&value.to_le_bytes());
                cases.push(changed);
            }
        }
        for cut in [0, 4, 15, 16, 20, 40, block.len() - 2] {
            cases.push(block[..cut].to_vec());
        }
        let mut accepted = 0;
        for bytes in &cases {
            let whole = parse_sparse_row_headers(0, bytes);
            let read = read_all(bytes);
            match (&whole, &read) {
                (Ok(whole), Ok(read)) => {
                    accepted += 1;
                    let whole: Vec<_> = whole.iter().map(header).collect();
                    assert_eq!(&whole, read);
                }
                (Err(_), Err(_)) => {}
                _ => panic!("{whole:?} against {read:?}"),
            }
        }
        assert!(accepted > 1, "some corruptions still parse");
        assert_eq!(read_all(&block).unwrap().len(), 2);
    }
}
