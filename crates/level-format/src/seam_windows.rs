// SeamWindows PRL section (ID 63): per seamless level seam, the seam's own
// cells, its prefetch region, its window, and the pool bound over that window.
// Governing context: context/lib/build_pipeline.md §PRL section IDs

use crate::cluster_directory::{
    ShMandatoryBoundEntry, WHOLE_MAP_WORST_CELL, bound_tail_byte_len, push_bound_tail,
    read_bound_tail,
};
use crate::convex_leaf_codec::{SectionReader, invalid, write_count};
use crate::lightmap_pool::PerPool;
use crate::seams::{SeamMode, SeamsSection};

pub const SEAM_WINDOWS_VERSION: u16 = 1;

const SECTION: &str = "SeamWindows";

/// The id-61 index, three cell counts, the SH entry count and two layer counts.
const MIN_RECORD_SIZE: usize = 7 * 4;

/// One seamless seam's window. The runtime reads the seam's cells here and
/// never derives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeamWindowRecord {
    /// This seam's record in id 61.
    pub seam_index: u32,
    /// The cells the seam's brushes reach into; one they only end flush with is
    /// left out. Empty when they reach into none and an authored region
    /// supplies the window.
    pub seam_cells: Vec<u32>,
    /// Where a player's eye starts the prefetch. Holds every seam cell.
    pub region_cells: Vec<u32>,
    /// The region plus one portal hop. Never empty.
    pub window_cells: Vec<u32>,
    /// Id 49's figures, taken over the window and raised to the union of the
    /// seam cells' sets: the same leads and families, in the same order. A
    /// level that streams no SH has none.
    pub sh_bound: Vec<ShMandatoryBoundEntry>,
    /// Id 58's figures likewise. The compiler writes zeros on a level that
    /// streams no lightmap; the loader does not check that, and reads whatever
    /// is stored.
    pub lightmap_layers: PerPool<u32>,
}

/// On-disk layout (little-endian): `u16 version` (= 1), `u32` record count.
/// Per record, `u32` id-61 index; seam, region and window cells, each a `u32`
/// count then ascending `u32` cell ids; id 49's bound tail; `u32` lightmap
/// layers, `u32` mask layers.
///
/// Records ascend by `seam_index`. The section holds at least one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeamWindowsSection {
    pub records: Vec<SeamWindowRecord>,
}

impl SeamWindowsSection {
    /// The window of id 61's record `seam_index`. `None` for a classic seam,
    /// and for a seamless one whose window holds no camera cell.
    pub fn record_for(&self, seam_index: usize) -> Option<&SeamWindowRecord> {
        let seam_index = u32::try_from(seam_index).ok()?;
        self.records
            .binary_search_by_key(&seam_index, |record| record.seam_index)
            .ok()
            .map(|at| &self.records[at])
    }

    pub fn to_bytes(&self) -> crate::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.byte_len()?);
        out.extend_from_slice(&SEAM_WINDOWS_VERSION.to_le_bytes());
        write_count(&mut out, self.records.len())?;
        for record in &self.records {
            out.extend_from_slice(&record.seam_index.to_le_bytes());
            for cells in record.cell_lists() {
                write_count(&mut out, cells.len())?;
                for cell in cells {
                    out.extend_from_slice(&cell.to_le_bytes());
                }
            }
            if let Err(error) = push_bound_tail(&mut out, &record.sh_bound) {
                return invalid(SECTION, error.to_string());
            }
            out.extend_from_slice(&record.lightmap_layers.lightmap.to_le_bytes());
            out.extend_from_slice(&record.lightmap_layers.mask.to_le_bytes());
        }
        Ok(out)
    }

    fn byte_len(&self) -> crate::Result<usize> {
        let mut len = 2 + 4;
        for record in &self.records {
            len += 4 + 2 * 4;
            len += record
                .cell_lists()
                .iter()
                .map(|cells| 4 + 4 * cells.len())
                .sum::<usize>();
            len += match bound_tail_byte_len(&record.sh_bound) {
                Ok(tail) => tail,
                Err(error) => return invalid(SECTION, error.to_string()),
            };
        }
        Ok(len)
    }

    /// Refuses an unknown version first, so a later layout of any length reads
    /// as a re-bake; then whatever this section alone can disprove.
    /// [`Self::validate_against_level`] holds the rest.
    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        let mut reader = SectionReader::new(data, SECTION);
        let version = reader.u16("version")?;
        if version != SEAM_WINDOWS_VERSION {
            return reader.invalid(format!(
                "version {version} is unknown; this build reads version \
                 {SEAM_WINDOWS_VERSION}; re-bake the level"
            ));
        }
        let count = reader.bounded_count("record count", MIN_RECORD_SIZE)?;
        if count == 0 {
            return reader.invalid("holds no records".to_owned());
        }
        let mut records: Vec<SeamWindowRecord> = Vec::with_capacity(count);
        for index in 0..count {
            let record = read_record(&mut reader, index)?;
            if let Some(previous) = records.last()
                && previous.seam_index >= record.seam_index
            {
                return reader.invalid(format!(
                    "record {index} names seam {} after seam {}; records must ascend",
                    record.seam_index, previous.seam_index
                ));
            }
            records.push(record);
        }
        reader.finish()?;
        Ok(Self { records })
    }

    /// Checks every index and cell id against the sections they name: id 61's
    /// records, the level's `cell_count` runtime cells (which ids 49 and 51
    /// share), and id 49's leads and families.
    pub fn validate_against_level(
        &self,
        seams: &SeamsSection,
        cell_count: usize,
        level_bound: &[ShMandatoryBoundEntry],
    ) -> crate::Result<()> {
        for (index, record) in self.records.iter().enumerate() {
            let Some(seam) = seams.seams.get(record.seam_index as usize) else {
                return invalid(
                    SECTION,
                    format!(
                        "record {index} names seam {} of {} in the Seams section",
                        record.seam_index,
                        seams.seams.len()
                    ),
                );
            };
            if seam.mode != SeamMode::Seamless {
                return invalid(
                    SECTION,
                    format!("record {index} names classic seam `{}`", seam.name),
                );
            }
            // The window holds the other two lists, and all three ascend.
            if let Some(&cell) = record.window_cells.last()
                && cell as usize >= cell_count
            {
                return invalid(
                    SECTION,
                    format!("record {index} names cell {cell} of {cell_count}"),
                );
            }
            record.validate_bound(index, level_bound)?;
        }
        Ok(())
    }
}

impl SeamWindowRecord {
    fn cell_lists(&self) -> [&[u32]; 3] {
        [&self.seam_cells, &self.region_cells, &self.window_cells]
    }

    /// The runtime swaps a pool between id 49's bound and this one at one
    /// lead, so the two must describe the same leads and the same pools.
    fn validate_bound(
        &self,
        index: usize,
        level_bound: &[ShMandatoryBoundEntry],
    ) -> crate::Result<()> {
        let leads = |entries: &[ShMandatoryBoundEntry]| -> Vec<u32> {
            entries.iter().map(|entry| entry.lead).collect()
        };
        if leads(&self.sh_bound) != leads(level_bound) {
            return invalid(
                SECTION,
                format!(
                    "record {index} bounds leads {:?}, but the ClusterDirectory section bounds {:?}",
                    leads(&self.sh_bound),
                    leads(level_bound)
                ),
            );
        }
        let families = |entry: &ShMandatoryBoundEntry| -> Vec<u32> {
            entry
                .families
                .iter()
                .map(|family| family.resource_index)
                .collect()
        };
        for (entry, level) in self.sh_bound.iter().zip(level_bound) {
            if families(entry) != families(level) {
                return invalid(
                    SECTION,
                    format!(
                        "record {index} bounds SH families {:?} at lead {}, but the \
                         ClusterDirectory section bounds {:?}",
                        families(entry),
                        entry.lead,
                        families(level)
                    ),
                );
            }
            let whole_map = entry.worst_cell == WHOLE_MAP_WORST_CELL;
            if whole_map != (level.worst_cell == WHOLE_MAP_WORST_CELL)
                || !(whole_map || self.window_cells.binary_search(&entry.worst_cell).is_ok())
            {
                return invalid(
                    SECTION,
                    format!(
                        "record {index} names worst cell {} at lead {}, outside its window",
                        entry.worst_cell, entry.lead
                    ),
                );
            }
        }
        Ok(())
    }
}

fn read_record(reader: &mut SectionReader<'_>, index: usize) -> crate::Result<SeamWindowRecord> {
    let seam_index = reader.u32(&format!("record {index} seam index"))?;
    let mut cells = |list: &str| read_cells(reader, &format!("record {index} {list} cells"));
    let seam_cells = cells("seam")?;
    let region_cells = cells("region")?;
    let window_cells = cells("window")?;
    if window_cells.is_empty() {
        return reader.invalid(format!("record {index} has an empty window"));
    }
    for (inner, outer, names) in [
        (&seam_cells, &region_cells, ["seam", "region"]),
        (&region_cells, &window_cells, ["region", "window"]),
    ] {
        if let Some(cell) = inner.iter().find(|cell| outer.binary_search(cell).is_err()) {
            let [inner, outer] = names;
            return reader.invalid(format!(
                "record {index} {inner} cell {cell} is outside its {outer}"
            ));
        }
    }
    let sh_bound = reader.embedded(&format!("record {index} SH bound"), read_bound_tail)?;
    let lightmap_layers = PerPool {
        lightmap: reader.u32(&format!("record {index} lightmap layers"))?,
        mask: reader.u32(&format!("record {index} mask layers"))?,
    };
    Ok(SeamWindowRecord {
        seam_index,
        seam_cells,
        region_cells,
        window_cells,
        sh_bound,
        lightmap_layers,
    })
}

fn read_cells(reader: &mut SectionReader<'_>, what: &str) -> crate::Result<Vec<u32>> {
    let count = reader.bounded_count(&format!("{what} count"), 4)?;
    let mut cells = Vec::with_capacity(count);
    for _ in 0..count {
        cells.push(reader.u32(what)?);
    }
    if let Some(pair) = cells.windows(2).find(|pair| pair[0] >= pair[1]) {
        return reader.invalid(format!(
            "{what} must ascend: {} follows {}",
            pair[1], pair[0]
        ));
    }
    Ok(cells)
}

#[cfg(test)]
mod tests;
