// The direct SH section memo: id 35 as assembled, keyed on its per-light entry keys in light order and the grid.
// See: context/lib/build_pipeline.md §Build Cache (Direct probe-point bakes)

use postretro_level_format::direct_sh_volume::{DIRECT_SH_VOLUME_VERSION, DirectShVolumeSection};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;

use super::{TILE_BORDER, TILE_DIMENSION, probe_direct_tile_constants};
use crate::cache::{CacheKey, StageCache};
use crate::probe_light_memo::LightEntries;
use crate::sh_bake::ProbeGridLayout;

/// Build-cache stage id of the direct SH section memo.
pub(crate) const DIRECT_SH_SECTION_STAGE_ID: &str = "direct_sh_section";
/// Epoch of the entry's payload and of the assembly its key does not fold:
/// the per-probe sum of the lights' terms, the cosine lobe, the tile pack
/// and the atlas layout. Bump when any of them changes.
pub(crate) const DIRECT_SH_SECTION_STAGE_VERSION: u32 = 1;

/// The memo over one build's id-35 assembly. The entry holds the assembled
/// section only: no per-light value, record or hit list. A hit stands in for
/// every per-light entry its key names, so it marks them used.
pub(crate) struct SectionMemo<'a> {
    cache: &'a StageCache,
    key: CacheKey,
    entries: &'a LightEntries,
}

impl<'a> SectionMemo<'a> {
    /// The memo for the section assembled from `entries` over `layout`, its
    /// affinity grid `affinity_dims` wide.
    pub(crate) fn new(
        cache: &'a StageCache,
        entries: &'a LightEntries,
        layout: &ProbeGridLayout,
        affinity_dims: [u32; 3],
    ) -> Self {
        let keys: Vec<&CacheKey> = entries.keys().collect();
        Self {
            cache,
            key: section_key(&keys, layout, affinity_dims),
            entries,
        }
    }

    /// The stored section, or `None` on a miss. A hit marks every per-light
    /// entry the key names used, so a sweep spares them as if read. An entry
    /// that does not decode, or does not lie on `layout`, misses with a
    /// warning.
    pub(crate) fn load(&self, layout: &ProbeGridLayout) -> Option<DirectShVolumeSection> {
        let loaded = self.cache.get(&self.key).and_then(|bytes| {
            let decoded = DirectShVolumeSection::from_bytes(&bytes)
                .ok()
                .filter(|section| lies_on(section, layout));
            if decoded.is_none() {
                log::warn!("[cache] corrupt {DIRECT_SH_SECTION_STAGE_ID} entry, assembling afresh");
            }
            decoded
        });
        match loaded {
            Some(_) => {
                for key in self.entries.keys() {
                    self.cache.mark_used(key);
                }
                log::info!("[cache] {DIRECT_SH_SECTION_STAGE_ID} hit");
            }
            None => log::info!("[cache] {DIRECT_SH_SECTION_STAGE_ID} miss"),
        }
        loaded
    }

    /// File the assembled section, streamed from it in place.
    pub(crate) fn store(&self, section: &DirectShVolumeSection) {
        match section.try_byte_len() {
            Ok(len) => self.cache.put_streamed(&self.key, len as u64, |writer| {
                section.try_write_to(writer).map_err(std::io::Error::other)
            }),
            Err(error) => {
                log::warn!("[cache] {DIRECT_SH_SECTION_STAGE_ID} not cached: {error}")
            }
        }
    }
}

/// Whether a decoded `section` is the one an assembly over `layout` emits:
/// its grid, tile shape and format.
fn lies_on(section: &DirectShVolumeSection, layout: &ProbeGridLayout) -> bool {
    let origin = layout.origin.to_array().map(|v| v as f32);
    section.grid_dimensions == layout.dims
        && section.grid_origin.map(f32::to_bits) == origin.map(f32::to_bits)
        && section.cell_size.map(f32::to_bits) == layout.cell_size.map(f32::to_bits)
        && section.tile_dimension == TILE_DIMENSION
        && section.tile_border == TILE_BORDER
        && section.irradiance_format == IRRADIANCE_FORMAT_RGBA16F
}

/// The memo's key: each keyed light's entry key in light order, which names
/// its payload, its cells by world lattice with their valid probes, and so
/// the CSR the sum walks; the grid the section lies on, every probe's
/// validity included (an unreached valid probe packs a zero tile, while an invalid
/// one does not); the affinity grid the cells index; and the tile constants.
/// The entry keys fold the tracer epoch and every per-light input, so the
/// memo re-keys through them. A light reaching no cell adds nothing to the
/// section and names no entry.
fn section_key(
    entry_keys: &[&CacheKey],
    layout: &ProbeGridLayout,
    affinity_dims: [u32; 3],
) -> CacheKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"direct sh section\0");
    hasher.update(&(entry_keys.len() as u64).to_le_bytes());
    for key in entry_keys {
        hasher.update(key.digest_bytes());
    }
    hasher.update(b"grid\0");
    for value in layout.origin.to_array() {
        hasher.update(&value.to_bits().to_le_bytes());
    }
    for value in layout.lattice_min {
        hasher.update(&value.to_le_bytes());
    }
    for value in layout.dims.into_iter().chain(affinity_dims) {
        hasher.update(&value.to_le_bytes());
    }
    for value in layout.cell_size {
        hasher.update(&value.to_bits().to_le_bytes());
    }
    hasher.update(&(layout.validity.len() as u64).to_le_bytes());
    hasher.update(&layout.validity);
    hasher.update(b"tiles\0");
    hasher.update(&probe_direct_tile_constants());
    hasher.update(&IRRADIANCE_FORMAT_RGBA16F.to_le_bytes());
    hasher.update(&DIRECT_SH_VOLUME_VERSION.to_le_bytes());
    CacheKey::new(
        DIRECT_SH_SECTION_STAGE_ID,
        DIRECT_SH_SECTION_STAGE_VERSION,
        hasher.finalize().as_bytes(),
    )
}

#[cfg(test)]
mod tests;
