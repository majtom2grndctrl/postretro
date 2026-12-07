// What each streamed SH pool family holds on the device, read from its own textures and
// buffers, for the memory snapshot's pool rows.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use super::*;
use crate::render::sh_streaming::INDIRECT_DELTA_ID;
use crate::render::texture_bytes::texture_resource_bytes;

/// One sparse family's active generation: the entry buffer with its
/// compaction entry tail, and the f16 tile buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct SparseActiveBytes {
    pub(in crate::render::sh_streaming) entries: u64,
    pub(in crate::render::sh_streaming) tiles: u64,
}

impl StreamingGpuPools {
    /// Bytes of the active dense generation's textures, each read from the
    /// texture: base, total, direct base and every composed direct atlas.
    pub(in crate::render::sh_streaming) fn dense_active_bytes(&self) -> u64 {
        let composed = [
            &self.direct_atlas,
            &self.direct_handoff,
            &self.direct_intermediate,
        ]
        .into_iter()
        .flatten()
        .map(|pool| &pool.texture);
        [
            Some(&self.base),
            Some(&self.total),
            self.direct_base.as_ref(),
        ]
        .into_iter()
        .flatten()
        .chain(composed)
        .map(|texture| texture_resource_bytes(texture).bytes)
        .sum()
    }

    /// Bytes the retiring dense generation holds, its grid uniform included.
    pub(in crate::render::sh_streaming) fn dense_retiring_bytes(&self) -> u64 {
        self.retiring_dense
            .as_ref()
            .map_or(0, |retiring| retiring.capacity_bytes)
    }

    /// One sparse family's active bytes, split into its entries and tiles;
    /// zero for a family the level has no source for.
    pub(in crate::render::sh_streaming) fn sparse_active_bytes(
        &self,
        section_id: u32,
    ) -> SparseActiveBytes {
        let (total, tiles) = match section_id {
            INDIRECT_DELTA_ID => (
                self.indirect_compose.active_pool_bytes(),
                self.indirect_compose.active_tile_bytes(),
            ),
            DIRECT_DELTA_SECTION | ANIMATED_DIRECT_DELTA_SECTION => self
                .direct_compose
                .as_ref()
                .and_then(|direct| direct.sparse_active_bytes(section_id))
                .unwrap_or((0, 0)),
            _ => (0, 0),
        };
        SparseActiveBytes {
            // The tile buffer is one of the buffers `total` sums, so this
            // never saturates; if the two reads ever disagreed, an empty
            // entries row beats one wrapped to near `u64::MAX`.
            entries: total.saturating_sub(tiles),
            tiles,
        }
    }

    /// Bytes one sparse family's retiring generation holds.
    pub(in crate::render::sh_streaming) fn sparse_retiring_bytes(&self, section_id: u32) -> u64 {
        let retiring = match section_id {
            INDIRECT_DELTA_ID => self.retiring_indirect.as_ref().map(|r| r.capacity_bytes),
            DIRECT_DELTA_SECTION => self
                .retiring_direct_promotion
                .as_ref()
                .map(|r| r.capacity_bytes),
            ANIMATED_DIRECT_DELTA_SECTION => self
                .retiring_direct_animated
                .as_ref()
                .map(|r| r.capacity_bytes),
            _ => None,
        };
        retiring.unwrap_or(0)
    }
}
