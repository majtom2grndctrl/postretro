// Section 54 read for streaming: the records prefix decoded without a tile byte, and the layout that locates each class's fixed-size tiles for positional reads.
// See: context/lib/resource_management.md §5.3 · build_pipeline.md §PRL section IDs (id 54)

use std::ops::Range;

use super::wire::{
    decode_prefix, negative_or_non_finite_distance_texel, prefix_counts, prefix_len,
};
use super::{ReflectionProbeClass, ReflectionProbesError, ReflectionProbesSection};

/// Bytes of a version-4 header: the `u16` version, fifteen `u32` fields and
/// the `f32` reflection distance.
pub const REFLECTION_PROBE_HEADER_BYTES: usize = 2 + 4 * 16;

/// One class's tiles as stored: a colour region of `count` chains, then a
/// distance region of `count` tiles, every tile the same size, so tile `i`
/// is read by offset arithmetic. Offsets are section-relative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReflectionProbeTileRegion {
    pub colour_start: u64,
    pub chain_bytes: u64,
    pub distance_start: u64,
    pub distance_bytes: u64,
    pub count: u32,
}

impl ReflectionProbeTileRegion {
    fn at(start: u64, count: usize, chain_bytes: usize, distance_bytes: usize) -> Self {
        let count_u64 = count as u64;
        let distance_start = start + count_u64 * chain_bytes as u64;
        Self {
            colour_start: start,
            chain_bytes: chain_bytes as u64,
            distance_start,
            distance_bytes: distance_bytes as u64,
            count: count as u32,
        }
    }

    /// One past the region's last byte.
    pub fn end(&self) -> u64 {
        self.distance_start + u64::from(self.count) * self.distance_bytes
    }

    /// Tile `tile`'s whole colour chain and its distance tile,
    /// section-relative; `None` past the region.
    pub fn tile_ranges(&self, tile: u32) -> Option<(Range<u64>, Range<u64>)> {
        if tile >= self.count {
            return None;
        }
        let tile = u64::from(tile);
        let colour = self.colour_start + tile * self.chain_bytes;
        let distance = self.distance_start + tile * self.distance_bytes;
        Some((
            colour..colour + self.chain_bytes,
            distance..distance + self.distance_bytes,
        ))
    }

    /// Bytes one tile's record moves: its chain plus its distance tile.
    pub fn tile_bytes(&self) -> u64 {
        self.chain_bytes + self.distance_bytes
    }
}

/// Where each class's tiles sit in a section, decoded from its records
/// prefix alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReflectionProbeTileLayout {
    regions: [ReflectionProbeTileRegion; 2],
}

impl ReflectionProbeTileLayout {
    pub fn region(&self, class: ReflectionProbeClass) -> &ReflectionProbeTileRegion {
        &self.regions[class_index(class)]
    }

    /// The first tile byte: the records prefix's length.
    pub fn tiles_start(&self) -> u64 {
        self.regions[0].colour_start
    }

    /// One past the last tile byte: the section's length.
    pub fn tiles_end(&self) -> u64 {
        self.regions[1].end()
    }
}

fn class_index(class: ReflectionProbeClass) -> usize {
    match class {
        ReflectionProbeClass::Water => 0,
        ReflectionProbeClass::World => 1,
    }
}

impl ReflectionProbesSection {
    /// Bytes of the records prefix a section whose header is `header` (at
    /// least [`REFLECTION_PROBE_HEADER_BYTES`]) opens with: the header,
    /// records, bindings and relation, everything before the tile regions.
    /// The counts are unbounded here; the caller checks the result against
    /// the section's length before reading it.
    pub fn records_prefix_len(header: &[u8]) -> Result<u64, ReflectionProbesError> {
        prefix_len(prefix_counts(header)?)
            .ok_or_else(|| ReflectionProbesError::Invalid("records prefix length overflows".into()))
    }

    /// Decode a section's records prefix (exactly [`Self::records_prefix_len`]
    /// bytes) of a section `section_len` bytes long. It refuses everything
    /// [`Self::from_bytes`] refuses but the tile bytes, which it never sees,
    /// and requires the class regions to fill the rest of the section
    /// exactly. The section holds each class's edge and mip count and no
    /// tile byte; the layout locates each tile for a positional read.
    pub fn from_records_prefix(
        prefix: &[u8],
        section_len: u64,
    ) -> Result<(Self, ReflectionProbeTileLayout), ReflectionProbesError> {
        let head = decode_prefix(prefix)?;
        let mut start = prefix.len() as u64;
        let mut region = |class| {
            let (count, chain, distance) = head.class_region(class);
            let region = ReflectionProbeTileRegion::at(start, count, chain, distance);
            start = region.end();
            region
        };
        let regions = [
            region(ReflectionProbeClass::Water),
            region(ReflectionProbeClass::World),
        ];
        if start != section_len {
            return Err(ReflectionProbesError::Invalid(format!(
                "tile regions end at byte {start} of a {section_len}-byte section"
            )));
        }
        Ok((
            head.into_records_only(),
            ReflectionProbeTileLayout { regions },
        ))
    }
}

/// Whether a streamed distance tile holds only stored distances: what the
/// whole-section decoder checks of every distance region, checked of one tile
/// when it is read alone.
pub fn reflection_probe_distance_tile_valid(bytes: &[u8]) -> bool {
    bytes.len().is_multiple_of(2) && negative_or_non_finite_distance_texel(bytes).is_none()
}

#[cfg(test)]
#[path = "stream_layout_tests.rs"]
mod tests;
