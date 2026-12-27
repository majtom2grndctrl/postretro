//! The sparse families' half of the pool: what a family holds whole, and its
//! capacity at a bound.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeMap;

use super::{ShPoolLimits, ShPoolSizeError, affinity_cell_count, with_headroom_capped};
use crate::SectionId;
use crate::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use crate::delta_sh_volumes::{DeltaShVolumesSection, delta_probe_f16_stride};
use crate::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use crate::sh_pool_cost::SH_SPARSE_F16_WORD_BYTES;
use crate::sh_reconstruct::{Level, stored_delta_tiles};

/// One sparse family's row tables, borrowed from its section or from the
/// loader's stream metadata.
#[derive(Debug, Clone, Copy)]
pub struct ShSparseRows<'a> {
    pub section_id: u32,
    pub affinity_dims: [u32; 3],
    pub tile_dimension: u32,
    pub valid_probe_masks: &'a [u64],
    pub cell_levels: &'a [u8],
    pub affinity_offsets: &'a [u32],
    pub affinity_light_count: usize,
    /// Length of the family's animation-descriptor index table; `None` for a
    /// family that binds none.
    pub descriptor_indices: Option<usize>,
}

impl<'a> ShSparseRows<'a> {
    pub fn indirect(section: &'a DeltaShVolumesSection) -> Self {
        Self {
            section_id: SectionId::DeltaShVolumes as u32,
            affinity_dims: section.affinity_dims,
            tile_dimension: section.tile_dimension,
            valid_probe_masks: &section.valid_probe_masks,
            cell_levels: &section.cell_levels,
            affinity_offsets: &section.affinity_offsets,
            affinity_light_count: section.affinity_lights.len(),
            descriptor_indices: Some(section.animation_descriptor_indices.len()),
        }
    }

    pub fn direct(section: &'a DirectShDeltaVolumesSection) -> Self {
        Self {
            section_id: SectionId::DirectShDeltaVolumes as u32,
            affinity_dims: section.affinity_dims,
            tile_dimension: section.tile_dimension,
            valid_probe_masks: &section.valid_probe_masks,
            cell_levels: &section.cell_levels,
            affinity_offsets: &section.affinity_offsets,
            affinity_light_count: section.affinity_lights.len(),
            descriptor_indices: None,
        }
    }

    pub fn animated_direct(section: &'a AnimatedDirectShDeltaVolumesSection) -> Self {
        Self {
            section_id: SectionId::AnimatedDirectShDeltaVolumes as u32,
            affinity_dims: section.affinity_dims,
            tile_dimension: section.tile_dimension,
            valid_probe_masks: &section.valid_probe_masks,
            cell_levels: &section.cell_levels,
            affinity_offsets: &section.affinity_offsets,
            affinity_light_count: section.affinity_lights.len(),
            descriptor_indices: Some(section.animation_descriptor_indices.len()),
        }
    }

    pub fn family(&self) -> Result<ShSparseFamily, ShPoolSizeError> {
        Ok(ShSparseFamily {
            section_id: self.section_id,
            cell_count: affinity_cell_count(self.affinity_dims)?,
            whole: self.whole_payload()?,
            descriptor_indices: self.descriptor_indices,
        })
    }

    /// Every row's `(entries, tile_f16)` as the allocator places them, each row
    /// once: the family's unique union.
    fn whole_payload(&self) -> Result<(u32, u32), ShPoolSizeError> {
        let malformed = |reason| ShPoolSizeError::Malformed { reason };
        let row_count = usize::try_from(affinity_cell_count(self.affinity_dims)?)
            .map_err(|_| ShPoolSizeError::Overflow)?;
        if self.valid_probe_masks.len() != row_count
            || self.cell_levels.len() != row_count
            || self.affinity_offsets.len()
                != row_count.checked_add(1).ok_or(ShPoolSizeError::Overflow)?
        {
            return Err(malformed(
                "streamed sparse metadata has inconsistent row tables",
            ));
        }
        let entries = *self
            .affinity_offsets
            .last()
            .ok_or(malformed("streamed sparse metadata has no CSR offsets"))?;
        if usize::try_from(entries).ok() != Some(self.affinity_light_count)
            || self
                .affinity_offsets
                .windows(2)
                .any(|pair| pair[0] > pair[1])
        {
            return Err(malformed(
                "streamed sparse metadata has invalid CSR offsets",
            ));
        }

        let stride = u32::try_from(delta_probe_f16_stride(self.tile_dimension))
            .map_err(|_| ShPoolSizeError::Overflow)?;
        let mut tiles = 0_u32;
        for row in 0..row_count {
            let level = Level::from_u8(self.cell_levels[row]).ok_or(malformed(
                "streamed sparse metadata has an invalid reconstruction level",
            ))?;
            let per_entry = u32::try_from(stored_delta_tiles(level, self.valid_probe_masks[row]))
                .map_err(|_| ShPoolSizeError::Overflow)?
                .checked_mul(stride)
                .ok_or(ShPoolSizeError::Overflow)?;
            // The offsets ascend, checked above.
            let row_tiles = (self.affinity_offsets[row + 1] - self.affinity_offsets[row])
                .checked_mul(per_entry)
                .ok_or(ShPoolSizeError::Overflow)?;
            tiles = tiles
                .checked_add(reserved_tile_f16(row_tiles)?)
                .ok_or(ShPoolSizeError::Overflow)?;
        }
        Ok((entries, tiles))
    }
}

/// What a level fixes about one sparse family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShSparseFamily {
    pub section_id: u32,
    /// Rows of the affinity grid.
    pub cell_count: u32,
    /// `(entries, tile_f16)` of every row placed once, without the sentinel.
    pub whole: (u32, u32),
    pub descriptor_indices: Option<usize>,
}

/// One family's capacity, its missing-row sentinel included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShSparsePlan {
    pub capacity: (u32, u32),
    /// The most the family may ever hold.
    pub whole: (u32, u32),
    cell_count: u32,
    descriptor_indices: Option<usize>,
}

impl ShSparsePlan {
    pub(super) fn take_whole_if_it_fits(&mut self, limits: &ShPoolLimits) {
        let whole = Self {
            capacity: self.whole,
            ..*self
        };
        if whole.validate(limits).is_ok() {
            *self = whole;
        }
    }

    pub(super) fn validate(&self, limits: &ShPoolLimits) -> Result<(), ShPoolSizeError> {
        let (entries, tiles) = self.capacity;
        let cells = u64::from(self.cell_count);
        limits.check_storage(u64::from(entries) * 4, "streamed sparse entry pool")?;
        limits.check_storage(
            u64::from(tiles.div_ceil(2)) * SH_SPARSE_F16_WORD_BYTES,
            "streamed sparse delta tile pool",
        )?;
        limits.check_storage(cells.max(1) * 8, "streamed sparse CSR row-pair table")?;
        limits.check_storage(
            (cells * 3 + u64::from(entries)) * 4,
            "streamed sparse compaction table",
        )?;
        if let Some(count) = self.descriptor_indices {
            let bytes = u64::try_from(count.max(1))
                .ok()
                .and_then(|count| count.checked_mul(4))
                .ok_or(ShPoolSizeError::Overflow)?;
            limits.check_storage(bytes, "streamed sparse descriptor index table")?;
        }
        Ok(())
    }
}

/// Each family at its bound with headroom. The bound must name exactly the
/// families the level streams.
pub(super) fn plan_families(
    families: &[ShSparseFamily],
    bound: &BTreeMap<u32, (u32, u32)>,
    limits: &ShPoolLimits,
) -> Result<BTreeMap<u32, ShSparsePlan>, ShPoolSizeError> {
    let mut plans = BTreeMap::new();
    for family in families {
        let &ShSparseFamily {
            section_id,
            cell_count,
            whole,
            descriptor_indices,
        } = family;
        let &worst = bound
            .get(&section_id)
            .ok_or(ShPoolSizeError::MissingFamily { section_id })?;
        let padded = with_sentinel((
            with_headroom_capped(worst.0, whole.0),
            with_headroom_capped(worst.1, whole.1),
        ))?;
        let unpadded = with_sentinel((worst.0.min(whole.0), worst.1.min(whole.1)))?;
        let (entry_limit, tile_limit) = sparse_device_limits(cell_count, limits);
        let prior = plans.insert(
            section_id,
            ShSparsePlan {
                capacity: (
                    padded.0.min(entry_limit).max(unpadded.0),
                    padded.1.min(tile_limit).max(unpadded.1),
                ),
                whole: with_sentinel(whole)?,
                cell_count,
                descriptor_indices,
            },
        );
        if prior.is_some() {
            return Err(ShPoolSizeError::Malformed {
                reason: "streamed sparse metadata duplicates a section id",
            });
        }
    }
    match bound.keys().find(|&id| !plans.contains_key(id)) {
        Some(&section_id) => Err(ShPoolSizeError::ExtraFamily { section_id }),
        None => Ok(plans),
    }
}

/// The most `(entries, tile_f16)` a family of `rows` affinity rows can hold.
/// The compaction table includes three immutable words per affinity row plus
/// one word per entry. It therefore bounds entries before the entry buffer;
/// tile backing is packed into whole u32 words. Both obey buffer and binding
/// limits, including a lowered test grant.
pub fn sparse_device_limits(rows: u32, limits: &ShPoolLimits) -> (u32, u32) {
    let words = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size)
        / 4;
    let prefix = u64::from(rows) * 3;
    (
        words.saturating_sub(prefix).min(u64::from(u32::MAX)) as u32,
        words.saturating_mul(2).min(u64::from(u32::MAX - 1)) as u32,
    )
}

/// The GPU carrier packs two f16 halves per u32. Rows may contain an odd
/// number of halves, but their allocation must leave one padding half so the
/// following row can start on an even word boundary.
pub fn reserved_tile_f16(tile_f16: u32) -> Result<u32, ShPoolSizeError> {
    tile_f16
        .checked_add(tile_f16 & 1)
        .ok_or(ShPoolSizeError::Overflow)
}

/// Add the allocator's missing-row sentinel, one entry and one word, and round
/// tiles up to whole words.
pub fn with_sentinel((entries, tiles): (u32, u32)) -> Result<(u32, u32), ShPoolSizeError> {
    let entries = entries.checked_add(1).ok_or(ShPoolSizeError::Overflow)?;
    let tiles = reserved_tile_f16(tiles)?
        .checked_add(2)
        .ok_or(ShPoolSizeError::Overflow)?;
    Ok((entries, tiles))
}
