// The SH base's gathered volume and depth tiles as one build-cache entry, keyed on its inputs.
// See: context/lib/build_pipeline.md §Build Cache

use std::io::Write;

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::bounce::{BOUNCE_RAYS_PER_PATCH, LATER_BOUNCE_COUNT};
use super::gather::PatchLookup;
use super::layer::{LayerKeys, SH_PATCH_LAYER_STAGE_VERSION};
use super::layer_set::LayerPlan;
use super::ray_record::VolumeListing;
use crate::cache::{CacheKey, StageCache};
use crate::sh_bake::{
    ProbeDepthTiles, ProbeGridLayout, fold_depth_tile_constants, fold_gather_constants,
};

/// Build-cache stage id of the gathered id-34 volume.
pub(crate) const SH_BASE_VOLUME_STAGE_ID: &str = "sh_base_volume";
/// Epoch of the entry's payload and of everything the gather computes that
/// its key does not fold; bump when either changes. The SH ray-chunk memo's
/// key folds this version, so a bump re-keys it too.
/// 3: the entry carries the probe depth tiles and their dropped count.
/// 4: closest-hit ties break by stable triangle id and patch seeds key on
/// the face's stable id; the key folds face ids in place of cell ids.
/// 5: the probe grid anchors to the world lattice and depth-tile ties break
/// by lattice coordinate. Id 34's key reaches the bake-time record and the
/// mover pose and absent-bounce memos, so they re-key too.
/// 6: the entry lists the key input of every layer it sums, so a hit marks
/// them used without keying them again.
/// 7: the entry lists the key input of the SH ray-record manifest its
/// gather left, so a hit marks the records used.
/// 8: the key folds the pre-atlas geometry's component digests, taken once
/// per build, in place of its own field-wise geometry hash. The mover pose
/// and absent-bounce memos fold this version, so they re-key too.
/// 9: the entry lists the key input of every SH ray-chunk memo entry its
/// gather used, so a hit marks them used. The mover memos re-key once.
/// 10: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub(crate) const SH_BASE_VOLUME_STAGE_VERSION: u32 = 10;

/// The key of the gathered volume: every input the sum, the later bounces
/// and the probe gather read.
///
/// - The layer plan in content order, each layer's digest, effective
///   embedded flag and occurrence count, so the summed bounce one with its
///   multiplicity (a duplicate light misses), plus the layers' own epoch.
/// - What every layer key shares: the geometry a layer reads (so patches,
///   occluders and gather hits), the bounce materials, and the patch and
///   shading constants.
/// - Every face's whole stable id, which decides which of two
///   equal-distance hits a later-bounce or gather ray keeps
///   ([`LayerKeys::face_id_fingerprint`]); BVH order decides none.
/// - The probe grid: spacing, origin, cell size, dimensions, miss distance
///   and every probe's validity, which the tree decides and no geometry
///   digest covers.
/// - The fill, with −0.0 read as 0.0 so one fill has one key.
/// - The later bounces' count and rays per patch, the patch lookup, and the
///   gather's own constants ([`fold_gather_constants`]).
/// - The depth tiles' format, selection constants and `tile_cap`
///   ([`fold_depth_tile_constants`]): the probe grid and the gather's hits
///   decide the rest.
/// - The tracer epoch (`ray_traversal::TRACER_EPOCH`): the bounces and the
///   gather take closest hits. The shared layer fingerprint folds it too;
///   folding it here keeps the dependency direct.
///
/// No animated light enters: the descriptors and slot table rebuild every
/// build and the entry stores neither.
pub(crate) fn volume_key(
    layer_keys: &LayerKeys,
    plan: &LayerPlan,
    layout: &ProbeGridLayout,
    probe_spacing: f32,
    bounce_fill: f32,
    tracer_epoch: u32,
    tile_cap: u32,
) -> CacheKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh base volume\0");
    hasher.update(&layer_keys.shared_fingerprint());
    hasher.update(&layer_keys.face_id_fingerprint());
    hasher.update(&SH_PATCH_LAYER_STAGE_VERSION.to_le_bytes());
    hasher.update(&(plan.layers.len() as u64).to_le_bytes());
    for planned in &plan.layers {
        hasher.update(planned.digest.as_bytes());
        hasher.update(&[u8::from(planned.embedded)]);
        hasher.update(&planned.occurrences.to_le_bytes());
    }

    hasher.update(&probe_spacing.to_le_bytes());
    for v in layout.origin.to_array() {
        hasher.update(&v.to_le_bytes());
    }
    for v in layout.cell_size {
        hasher.update(&v.to_le_bytes());
    }
    for v in layout.dims {
        hasher.update(&v.to_le_bytes());
    }
    hasher.update(&layout.far_sentinel.to_le_bytes());
    hasher.update(&(layout.validity.len() as u64).to_le_bytes());
    hasher.update(&layout.validity);

    let fill = if bounce_fill == 0.0 { 0.0 } else { bounce_fill };
    hasher.update(&fill.to_bits().to_le_bytes());
    hasher.update(&LATER_BOUNCE_COUNT.to_le_bytes());
    hasher.update(&BOUNCE_RAYS_PER_PATCH.to_le_bytes());
    hasher.update(&[PatchLookup::PRODUCTION.key_tag()]);
    fold_gather_constants(&mut hasher);
    fold_depth_tile_constants(&mut hasher, tile_cap);
    hasher.update(&tracer_epoch.to_le_bytes());
    CacheKey::new(
        SH_BASE_VOLUME_STAGE_ID,
        SH_BASE_VOLUME_STAGE_VERSION,
        hasher.finalize().as_bytes(),
    )
}

/// The build cache as the gathered volume reads and writes it.
pub(crate) struct VolumeCache<'a> {
    pub(crate) cache: &'a StageCache,
    pub(crate) key: CacheKey,
    /// The mover memos' whole-world key ([`super::mover_world_key`]): what
    /// this volume reads, by stable content, so a renumbering that misses
    /// [`Self::key`] keeps it.
    pub(crate) world: [u8; 32],
}

impl VolumeCache<'_> {
    /// The cached volume over `layout`, without its animation tables, its
    /// depth tiles, the key input of each of the `layers` layers it sums, in
    /// plan order, and what its gather's records listed (the ray-record
    /// manifest it left, when it left one, and every ray-chunk memo entry it
    /// used); or `None` on a miss. An entry that does not
    /// decode, decodes to another grid, names a tile no valid probe of
    /// `layout` holds, or lists another layer count, is a miss. Runs
    /// outside any permit.
    pub(crate) fn load(&self, layout: &ProbeGridLayout, layers: usize) -> Option<VolumeEntry> {
        note_cache_io();
        let loaded = self.cache.get(&self.key).and_then(|bytes| {
            #[cfg(test)]
            let _payload = crate::live_bytes::hold_vec("id-34 cache payload", &bytes);
            let loaded = decode_entry(&bytes, layout, layers);
            // The decoded copies beside the raw payload; the stage holds
            // them once it returns.
            #[cfg(test)]
            let _decoded = loaded.as_ref().map(|entry| {
                [
                    crate::live_bytes::hold(
                        "id-34 section",
                        crate::sh_bake::section_heap_bytes(&entry.section),
                    ),
                    crate::live_bytes::hold("probe depth tiles", entry.depth_tiles.heap_bytes()),
                    crate::live_bytes::hold_vec("per-light metadata", &entry.layers),
                    crate::live_bytes::hold_vec(
                        super::ray_record::MEMO_KIND,
                        &entry.listing.chunks,
                    ),
                ]
            });
            if loaded.is_none() {
                log::warn!("[cache] corrupt sh_base_volume entry, re-gathering");
            }
            loaded
        });
        log::info!(
            "[cache] sh_base_volume {}",
            if loaded.is_some() { "hit" } else { "miss" }
        );
        loaded
    }

    /// Write the gathered volume with its animation tables left out, so a
    /// later build rebuilds them from its own light set, then its depth
    /// tiles, then the key input of each layer it summed (`layers`, in
    /// plan order) and what its gather's records list (`listing`). Runs
    /// outside any permit.
    pub(crate) fn store(
        &self,
        section: &mut OctahedralShVolumeSection,
        tiles: &ProbeDepthTiles,
        layers: &[[u8; 32]],
        listing: &VolumeListing,
    ) {
        note_cache_io();
        let descriptors = std::mem::take(&mut section.animation_descriptors);
        let slots = std::mem::take(&mut section.slot_for_map_light);
        match section.try_to_bytes() {
            Ok(volume) => {
                let tile_bytes = tiles.section.to_bytes();
                #[cfg(test)]
                let _encoded = [
                    crate::live_bytes::hold_vec("id-34 encoded copy", &volume),
                    crate::live_bytes::hold_vec("probe depth tiles", &tile_bytes),
                ];
                let len = 8
                    + volume.len()
                    + 8
                    + 8
                    + tile_bytes.len()
                    + 1
                    + listing.manifest.map_or(0, |_| 32)
                    + 8
                    + 32 * listing.chunks.len()
                    + 32 * layers.len();
                self.cache.put_streamed(&self.key, len as u64, |writer| {
                    write_entry(writer, &volume, tiles.dropped, &tile_bytes, listing, layers)
                });
            }
            Err(error) => log::warn!("[cache] sh_base_volume not cached: {error}"),
        }
        section.animation_descriptors = descriptors;
        section.slot_for_map_light = slots;
    }
}

/// A decoded volume entry: id 34 without animation tables, its depth tiles,
/// each summed layer's key input, and what its gather's records listed.
pub(crate) struct VolumeEntry {
    pub(crate) section: OctahedralShVolumeSection,
    pub(crate) depth_tiles: ProbeDepthTiles,
    pub(crate) layers: Vec<[u8; 32]>,
    pub(crate) listing: VolumeListing,
}

/// The entry: `u64` id-34 length, the id-34 bytes, `u64` dropped count,
/// `u64` id-59 length, the id-59 bytes, a byte saying whether a ray-record
/// manifest follows and its 32-byte key input when one does, a `u64` count
/// of ray-chunk memo entries and each one's 32-byte key input, then each
/// summed layer's 32-byte key input to the end.
fn write_entry(
    writer: &mut dyn Write,
    volume: &[u8],
    dropped: u64,
    tiles: &[u8],
    listing: &VolumeListing,
    layers: &[[u8; 32]],
) -> std::io::Result<()> {
    writer.write_all(&(volume.len() as u64).to_le_bytes())?;
    writer.write_all(volume)?;
    writer.write_all(&dropped.to_le_bytes())?;
    writer.write_all(&(tiles.len() as u64).to_le_bytes())?;
    writer.write_all(tiles)?;
    writer.write_all(&[u8::from(listing.manifest.is_some())])?;
    if let Some(manifest) = listing.manifest {
        writer.write_all(&manifest)?;
    }
    writer.write_all(&(listing.chunks.len() as u64).to_le_bytes())?;
    for input in &listing.chunks {
        writer.write_all(input)?;
    }
    for input in layers {
        writer.write_all(input)?;
    }
    Ok(())
}

fn decode_entry(bytes: &[u8], layout: &ProbeGridLayout, layers: usize) -> Option<VolumeEntry> {
    let read_u64 = |at: usize| {
        bytes
            .get(at..at + 8)
            .map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes")))
    };
    let volume_len = usize::try_from(read_u64(0)?).ok()?;
    let volume_end = 8usize.checked_add(volume_len)?;
    let section = OctahedralShVolumeSection::from_bytes(bytes.get(8..volume_end)?)
        .ok()
        .filter(|section| fits(section, layout))?;
    let dropped = read_u64(volume_end)?;
    let tiles_len = usize::try_from(read_u64(volume_end + 8)?).ok()?;
    let tiles_start = volume_end.checked_add(16)?;
    let tiles_end = tiles_start.checked_add(tiles_len)?;
    let tiles = ProbeDepthTilesSection::from_bytes(bytes.get(tiles_start..tiles_end)?).ok()?;
    tiles
        .validate_against_lattice(layout.dims, |probe| layout.validity[probe as usize] != 0)
        .ok()?;
    let (&has_manifest, rest) = bytes.get(tiles_end..)?.split_first()?;
    let (manifest, rest) = match has_manifest {
        0 => (None, rest),
        1 => {
            let (manifest, rest) = rest.split_first_chunk::<32>()?;
            (Some(*manifest), rest)
        }
        _ => return None,
    };
    let (chunk_count, rest) = rest.split_first_chunk::<8>()?;
    let chunk_bytes = usize::try_from(u64::from_le_bytes(*chunk_count))
        .ok()?
        .checked_mul(32)?;
    if rest.len() != chunk_bytes.checked_add(layers.checked_mul(32)?)? {
        return None;
    }
    let (chunks, rest) = rest.split_at(chunk_bytes);
    Some(VolumeEntry {
        section,
        depth_tiles: ProbeDepthTiles {
            section: tiles,
            dropped,
        },
        layers: rest.as_chunks::<32>().0.to_vec(),
        listing: VolumeListing {
            manifest,
            chunks: chunks.as_chunks::<32>().0.to_vec(),
        },
    })
}

/// Whether a decoded entry is the pre-encode volume of `layout`'s grid, with
/// no animation table: the shape the key promises.
fn fits(section: &OctahedralShVolumeSection, layout: &ProbeGridLayout) -> bool {
    let origin = layout.origin.to_array().map(|v| v as f32);
    section.grid_dimensions == layout.dims
        && section.grid_origin == origin
        && section.cell_size == layout.cell_size
        && section.irradiance_format == IRRADIANCE_FORMAT_RGBA16F
        && section.animation_descriptors.is_empty()
        && section.slot_for_map_light.is_empty()
}

/// Count one volume cache read or write, and whether this thread holds a
/// governor permit while making it.
fn note_cache_io() {
    #[cfg(test)]
    {
        let under_permit = crate::governor::permits_held_on_this_thread() > 0;
        crate::bake_counters::bump(|counts| {
            counts.volume_cache_io += 1;
            counts.volume_cache_io_under_permit += u64::from(under_permit);
        });
    }
}
