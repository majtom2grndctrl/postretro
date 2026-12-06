// Delta SH volumes section (ID 27): per-animated-light octahedral irradiance
// deltas in a sparse, affinity-cell-indexed (CSR) layout. Each animated light's
// baked delta contribution at peak brightness (brightness = 1.0, base color) is
// stored only for the affinity cells it actually touches. Consumed by the
// runtime compose pass that blends animated lights into the irradiance atlas.
//
// See: context/lib/rendering_pipeline.md §4 (Animated SH delta volumes)

use crate::FormatError;
use crate::SectionId;
use crate::le_records::{write_records, write_u32s};
use crate::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
    RUNTIME_SUPPORTED_TILE_DIMENSION,
};
use crate::sh_body::{ShBodyPresence, require_sh_body};
use crate::sh_reconstruct::{Level, stored_delta_tiles};

/// Section-internal version, written as the first byte of the payload. Bumped
/// whenever the on-disk layout changes so the loader can reject stale `.prl`
/// files instead of silently misreading them. Version 7 appends a `u8`
/// body-presence field to the fixed header.
pub const DELTA_SH_VOLUMES_VERSION: u8 = 7;

/// Affinity cell edge length in base SH probes. An affinity cell is a 4×4×4
/// cube of base probes. Locked to the compose pass `@workgroup_size(4,4,4)`.
/// The canonical compiler-side value lives at
/// `crates/level-compiler/src/affinity_grid.rs`; here it is the value stored on
/// disk and validated by the loader so a mismatched bake is rejected.
pub const AFFINITY_FACTOR: u8 = 4;

/// Number of base probes in one affinity cell sub-block: 4 × 4 × 4.
pub const PROBES_PER_CELL: usize = 64;

/// Canonical dense descriptor for a 4×4×4 affinity cell. Phase 1 producers
/// still emit this mask; the post-bake compaction pass will later replace it
/// with the exact id-34 valid-probe mask for every cell.
pub const ALL_VALID_PROBE_MASK: u64 = u64::MAX;

/// Number of f16 channels per octahedral irradiance texel: RGB16F.
pub const DELTA_TILE_TEXEL_F16_COUNT: usize = 3;

/// Default on-disk / GPU-buffer stride of one probe tile in f16 halves:
/// 6 × 6 RGB16F texels.
pub const DEFAULT_DELTA_PROBE_F16_STRIDE: usize = (DEFAULT_IRRADIANCE_TILE_DIMENSION as usize)
    * (DEFAULT_IRRADIANCE_TILE_DIMENSION as usize)
    * DELTA_TILE_TEXEL_F16_COUNT;

/// Default byte stride of one serialized probe tile.
pub const DEFAULT_DELTA_PROBE_BYTES: usize = DEFAULT_DELTA_PROBE_F16_STRIDE * 2;

/// Delta SH volumes section (ID 27), version 7.
///
/// Sparse CSR layout keyed by affinity cell. An affinity cell is a 4×4×4 cube
/// of base SH probes (`affinity_factor`). `affinity_dims = ceil(base_dims / 4)`
/// and `affinity_cell_count = affinity_dims.x * affinity_dims.y *
/// affinity_dims.z`. For each affinity cell, `affinity_offsets` gives the range
/// of entries in `affinity_lights` (the flat list of animated-light indices
/// influencing that cell). `valid_probe_masks` self-describes the valid local
/// probes for every affinity cell, and `cell_levels` its per-cell coarsening
/// level. `delta_subblocks` holds only the tiles for each entry's *kept*
/// probes (the `kept_mask` of `(level, validity)`), index-parallel to
/// `affinity_lights`; its entry length is
/// `stored_delta_tiles(level[cell], valid_probe_masks[cell]) × tile_stride`.
/// In-cell probe order is x-fastest, filtered to kept probes:
/// `local = lx + ly*4 + lz*16`. Each probe payload is one row-major octahedral
/// tile using the same `tile_dimension`, `tile_border`, interior mapping, and
/// wrap-border convention as `OctahedralShVolume`.
///
/// On-disk layout (all little-endian):
///
/// ```text
///   u8       version                    (= DELTA_SH_VOLUMES_VERSION = 7)
///   u8       affinity_factor            (= AFFINITY_FACTOR = 4)
///   u32 × 3  affinity_dims              (affinity cells along x/y/z)
///   u32      animated_light_count
///   u32      tile_dimension             (default 6, border included)
///   u32      tile_border                (default 1)
///   u8       body_present               (1 = delta_subblocks follow,
///                                        0 = omitted; see `sh_body`)
///   u32 × animated_light_count          animation_descriptor_indices
///   u64 × affinity_cell_count            valid_probe_masks
///   u8  × affinity_cell_count            cell_levels (per-cell coarsening level)
///   u32 × (affinity_cell_count + 1)     affinity_offsets (CSR; last = list len)
///   u32 × affinity_offsets[-1]          affinity_lights (flat light indices)
///   f16 × Σ(entry e) stored_delta_tiles(cell_levels[cell(e)], valid_probe_masks[cell(e)])
///       × tile_dimension × tile_dimension × 3
///                                       delta_subblocks (one compact kept-probe
///                                       sub-block per CSR entry; each probe = one
///                                       RGB16F octahedral irradiance tile;
///                                       absent when body_present is 0)
/// ```
///
/// Empty animated-light case: `affinity_offsets = [0; affinity_cell_count + 1]`,
/// `affinity_lights` empty, no probe payload. The "no animation descriptor"
/// sentinel is `u32::MAX`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaShVolumesSection {
    /// Affinity cell edge length in base probes. Stored so the loader can
    /// reject a bake that used a different factor than it expects.
    pub affinity_factor: u8,
    /// Affinity grid dimensions in cells along x/y/z. Product is the affinity
    /// cell count, which fixes `affinity_offsets.len() == count + 1`.
    pub affinity_dims: [u32; 3],
    /// Full octahedral tile dimension, including border texels.
    pub tile_dimension: u32,
    /// Octahedral wrap border width. Committed value 1.
    pub tile_border: u32,
    /// One entry per animated light: index into the SH section's
    /// `animation_descriptors` array. `u32::MAX` means "no descriptor".
    pub animation_descriptor_indices: Vec<u32>,
    /// One 64-bit valid-probe descriptor per affinity cell. Bit `local` is the
    /// canonical x-fastest local probe `lx + ly * 4 + lz * 16`; payload tiles
    /// retain only kept bits in that order.
    pub valid_probe_masks: Vec<u64>,
    /// Per affinity-cell coarsening level (0 = L0 dense, 1 = L1 corners,
    /// 2 = L2 brick-mean). `len() == affinity_cell_count`; each byte in `0..=2`.
    /// The kept-probe set is derived from `(level, validity)` via `kept_mask`.
    pub cell_levels: Vec<u8>,
    /// CSR offsets, one per affinity cell plus a trailing total. Cell `c`'s
    /// light range is `affinity_offsets[c]..affinity_offsets[c + 1]`.
    pub affinity_offsets: Vec<u32>,
    /// Flat list of animated-light indices, grouped by affinity cell. Each value
    /// must be `< animation_descriptor_indices.len()`.
    pub affinity_lights: Vec<u32>,
    /// Flat probe payload, length
    /// `Σ(entry e) stored_delta_tiles(cell_levels[cell(e)], valid_probe_masks[cell(e)]) ×
    /// tile_dimension × tile_dimension × 3`. One compact kept-probe
    /// sub-block per CSR entry, index-parallel to `affinity_lights`, stored as
    /// row-major RGB16F octahedral tiles.
    pub delta_subblocks: Vec<u16>,
}

impl DeltaShVolumesSection {
    /// version(1) + affinity_factor(1) + affinity_dims(12) +
    /// animated_light_count(4) + tile_dimension(4) + tile_border(4) +
    /// body_present(1).
    pub const FIXED_HEADER_SIZE: usize = 1 + 1 + 12 + 4 + 4 + 4 + 1;

    /// Number of affinity cells implied by `affinity_dims`.
    pub fn affinity_cell_count(&self) -> usize {
        self.affinity_dims[0] as usize
            * self.affinity_dims[1] as usize
            * self.affinity_dims[2] as usize
    }

    pub fn delta_probe_f16_stride(&self) -> usize {
        delta_probe_f16_stride(self.tile_dimension)
    }

    /// Expected compact payload length in f16 halves, derived from the CSR
    /// entry-to-cell mapping and the section's self-validating descriptors.
    pub fn expected_delta_subblock_f16_count(&self) -> Option<usize> {
        valid_probe_mask_payload_f16_count(
            &self.affinity_offsets,
            &self.valid_probe_masks,
            &self.cell_levels,
            self.delta_probe_f16_stride(),
        )
    }

    pub fn byte_len(&self) -> usize {
        self.byte_len_with_body(ShBodyPresence::Present)
    }

    /// Byte length of the form [`Self::to_bytes_with_body`] writes.
    pub fn byte_len_with_body(&self, body: ShBodyPresence) -> usize {
        let body_bytes = if body.is_present() {
            self.delta_subblocks.len() * 2
        } else {
            0
        };
        Self::FIXED_HEADER_SIZE
            + self.animation_descriptor_indices.len() * 4
            + self.valid_probe_masks.len() * 8
            + self.cell_levels.len()
            + self.affinity_offsets.len() * 4
            + self.affinity_lights.len() * 4
            + body_bytes
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_bytes_with_body(ShBodyPresence::Present)
    }

    /// Encode with the delta tiles present or omitted. The omitted form keeps
    /// every table the payload length derives from; only the tiles are absent.
    pub fn to_bytes_with_body(&self, body: ShBodyPresence) -> Vec<u8> {
        let mut buf = Vec::with_capacity(self.byte_len_with_body(body));
        self.write_to_with_body(&mut buf, body)
            .expect("writing to a Vec cannot fail");
        buf
    }

    /// Stream the wire bytes [`Self::to_bytes`] returns.
    pub fn write_to(&self, writer: &mut (impl std::io::Write + ?Sized)) -> std::io::Result<()> {
        self.write_to_with_body(writer, ShBodyPresence::Present)
    }

    /// Stream the wire bytes [`Self::to_bytes_with_body`] returns.
    pub fn write_to_with_body(
        &self,
        writer: &mut (impl std::io::Write + ?Sized),
        body: ShBodyPresence,
    ) -> std::io::Result<()> {
        debug_assert_eq!(self.affinity_offsets.len(), self.affinity_cell_count() + 1);
        debug_assert_eq!(self.valid_probe_masks.len(), self.affinity_cell_count());
        debug_assert_eq!(self.cell_levels.len(), self.affinity_cell_count());
        debug_assert_eq!(
            self.expected_delta_subblock_f16_count(),
            Some(self.delta_subblocks.len())
        );

        writer.write_all(&[DELTA_SH_VOLUMES_VERSION, self.affinity_factor])?;
        write_u32s(writer, &self.affinity_dims)?;

        let light_count = self.animation_descriptor_indices.len() as u32;
        write_u32s(
            writer,
            &[light_count, self.tile_dimension, self.tile_border],
        )?;
        writer.write_all(&[body.flag()])?;
        write_u32s(writer, &self.animation_descriptor_indices)?;
        write_records(writer, &self.valid_probe_masks, |mask| mask.to_le_bytes())?;
        writer.write_all(&self.cell_levels)?;

        write_u32s(writer, &self.affinity_offsets)?;
        write_u32s(writer, &self.affinity_lights)?;
        if body.is_present() {
            write_records(writer, &self.delta_subblocks, |half| half.to_le_bytes())?;
        }
        Ok(())
    }

    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        if data.len() < Self::FIXED_HEADER_SIZE {
            return Err(truncated("header"));
        }

        let mut o = 0;
        let version = data[o];
        o += 1;
        if version != DELTA_SH_VOLUMES_VERSION {
            return Err(FormatError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "delta sh volumes section version {version}, expected \
                     {DELTA_SH_VOLUMES_VERSION} — recompile the .prl with the current `prl-build`"
                ),
            )));
        }

        let affinity_factor = data[o];
        o += 1;

        let affinity_dims = [
            read_u32(data, o),
            read_u32(data, o + 4),
            read_u32(data, o + 8),
        ];
        o += 12;

        let affinity_cell_count = (affinity_dims[0] as usize)
            .checked_mul(affinity_dims[1] as usize)
            .and_then(|n| n.checked_mul(affinity_dims[2] as usize))
            .ok_or_else(|| {
                invalid_data(format!(
                    "delta sh volumes affinity_dims {affinity_dims:?} overflow: \
                     cell count exceeds usize"
                ))
            })?;

        let animated_light_count = read_u32(data, o) as usize;
        o += 4;

        let tile_dimension = read_u32(data, o);
        o += 4;
        let tile_border = read_u32(data, o);
        o += 4;
        let body_flag = data[o];
        o += 1;
        require_sh_body(SectionId::DeltaShVolumes, u32::from(body_flag))?;
        validate_tile_geometry(tile_dimension, tile_border)?;
        let probe_f16_stride = delta_probe_f16_stride_checked(tile_dimension)?;

        let index_bytes = animated_light_count.checked_mul(4).ok_or_else(|| {
            invalid_data(format!(
                "delta sh volumes animated_light_count {animated_light_count} \
                 overflow: index table size exceeds usize"
            ))
        })?;
        if data.len() < o + index_bytes {
            return Err(truncated("animation descriptor index table"));
        }
        let mut animation_descriptor_indices = Vec::with_capacity(animated_light_count);
        for _ in 0..animated_light_count {
            animation_descriptor_indices.push(read_u32(data, o));
            o += 4;
        }

        let masks_bytes = affinity_cell_count.checked_mul(8).ok_or_else(|| {
            invalid_data(format!(
                "delta sh volumes valid_probe_masks length {affinity_cell_count} overflow: \
                 table size exceeds usize"
            ))
        })?;
        if o.checked_add(masks_bytes)
            .is_none_or(|end| data.len() < end)
        {
            return Err(truncated("valid probe mask table"));
        }
        let mut valid_probe_masks = Vec::with_capacity(affinity_cell_count);
        for _ in 0..affinity_cell_count {
            valid_probe_masks.push(read_u64(data, o));
            o += 8;
        }

        // One coarsening-level byte per affinity cell, mirroring the mask table.
        if o.checked_add(affinity_cell_count)
            .is_none_or(|end| data.len() < end)
        {
            return Err(truncated("valid probe level table"));
        }
        let mut cell_levels = Vec::with_capacity(affinity_cell_count);
        for _ in 0..affinity_cell_count {
            let level = data[o];
            if Level::from_u8(level).is_none() {
                return Err(invalid_data(format!(
                    "delta sh volumes cell_levels entry {level} out of range: level must be 0..=2"
                )));
            }
            cell_levels.push(level);
            o += 1;
        }

        // CSR offsets: one per cell plus a trailing total.
        let offsets_len = affinity_cell_count + 1;
        let offsets_bytes = offsets_len.checked_mul(4).ok_or_else(|| {
            invalid_data(format!(
                "delta sh volumes affinity_offsets length {offsets_len} overflow: \
                 table size exceeds usize"
            ))
        })?;
        if data.len() < o + offsets_bytes {
            return Err(truncated("affinity offsets table"));
        }
        let mut affinity_offsets = Vec::with_capacity(offsets_len);
        for _ in 0..offsets_len {
            affinity_offsets.push(read_u32(data, o));
            o += 4;
        }

        // Validate that offsets are non-decreasing. A non-monotonic offset would
        // allow the compose shader's `affinity_offsets[cell]..affinity_offsets[cell+1]`
        // range to overflow or index out of bounds on corrupt/adversarial input.
        for k in 0..affinity_offsets.len() - 1 {
            if affinity_offsets[k] > affinity_offsets[k + 1] {
                return Err(invalid_data(format!(
                    "delta sh volumes affinity_offsets[{k}] ({}) > affinity_offsets[{}] ({}): \
                     offsets must be non-decreasing",
                    affinity_offsets[k],
                    k + 1,
                    affinity_offsets[k + 1],
                )));
            }
        }

        if affinity_offsets.first().copied() != Some(0) {
            return Err(invalid_data(format!(
                "delta sh volumes affinity_offsets[0] ({}) must be 0",
                affinity_offsets[0],
            )));
        }

        // The trailing offset is the total CSR entry count = affinity_lights len.
        let list_len = *affinity_offsets
            .last()
            .expect("affinity_offsets has at least one entry (cell_count + 1 >= 1)")
            as usize;

        let lights_bytes = list_len.checked_mul(4).ok_or_else(|| {
            invalid_data(format!(
                "delta sh volumes affinity_lights length {list_len} overflow: \
                 list size exceeds usize"
            ))
        })?;
        if data.len() < o + lights_bytes {
            return Err(truncated("affinity lights list"));
        }
        let mut affinity_lights = Vec::with_capacity(list_len);
        for _ in 0..list_len {
            let light = read_u32(data, o);
            if (light as usize) >= animated_light_count {
                return Err(invalid_data(format!(
                    "delta sh volumes affinity_lights entry {light} out of range \
                     (animated_light_count = {animated_light_count})"
                )));
            }
            affinity_lights.push(light);
            o += 4;
        }

        let subblock_count = valid_probe_mask_payload_f16_count(
            &affinity_offsets,
            &valid_probe_masks,
            &cell_levels,
            probe_f16_stride,
        )
        .ok_or_else(|| {
            invalid_data(format!(
                "delta sh volumes delta_subblocks count overflow: \
                     CSR entries × valid probe counts × {probe_f16_stride} halves \
                     exceeds usize"
            ))
        })?;
        let subblock_bytes = subblock_count.checked_mul(2).ok_or_else(|| {
            invalid_data("delta sh volumes delta_subblocks byte size exceeds usize".to_string())
        })?;
        if data.len() < o + subblock_bytes {
            return Err(truncated("delta subblock probe data"));
        }
        let mut delta_subblocks = Vec::with_capacity(subblock_count);
        for _ in 0..subblock_count {
            delta_subblocks.push(read_u16(data, o));
            o += 2;
        }
        if o != data.len() {
            return Err(invalid_data(format!(
                "delta sh volumes delta sub-block length mismatch: {} trailing byte(s)",
                data.len() - o
            )));
        }

        Ok(Self {
            affinity_factor,
            affinity_dims,
            tile_dimension,
            tile_border,
            animation_descriptor_indices,
            valid_probe_masks,
            cell_levels,
            affinity_offsets,
            affinity_lights,
            delta_subblocks,
        })
    }
}

pub fn delta_probe_f16_stride(tile_dimension: u32) -> usize {
    tile_dimension as usize * tile_dimension as usize * DELTA_TILE_TEXEL_F16_COUNT
}

/// Compute the compact payload size from CSR entry ranges, one valid-probe
/// descriptor per cell, and one coarsening level per cell. This is the shared
/// on-disk identity for all three sparse delta sections: per cell, the stored
/// tile count is the [`kept_mask`](crate::sh_reconstruct::kept_mask) popcount
/// of `(level, validity)`, not the raw validity popcount. Returns `None` on an
/// out-of-range level byte, a `cell_levels`/`valid_probe_masks` length
/// mismatch, or arithmetic overflow.
pub fn valid_probe_mask_payload_f16_count(
    affinity_offsets: &[u32],
    valid_probe_masks: &[u64],
    cell_levels: &[u8],
    probe_f16_stride: usize,
) -> Option<usize> {
    if affinity_offsets.len().checked_sub(1)? != valid_probe_masks.len() {
        return None;
    }
    if cell_levels.len() != valid_probe_masks.len() {
        return None;
    }

    affinity_offsets
        .windows(2)
        .zip(valid_probe_masks)
        .zip(cell_levels)
        .try_fold(0usize, |total, ((offsets, &mask), &level)| {
            let entry_count = usize::try_from(offsets[1].checked_sub(offsets[0])?).ok()?;
            let kept_probe_count = stored_delta_tiles(Level::from_u8(level)?, mask);
            let cell_payload_count = entry_count
                .checked_mul(kept_probe_count)?
                .checked_mul(probe_f16_stride)?;
            total.checked_add(cell_payload_count)
        })
}

fn delta_probe_f16_stride_checked(tile_dimension: u32) -> crate::Result<usize> {
    (tile_dimension as usize)
        .checked_mul(tile_dimension as usize)
        .and_then(|n| n.checked_mul(DELTA_TILE_TEXEL_F16_COUNT))
        .ok_or_else(|| {
            invalid_data(format!(
                "delta sh volumes tile_dimension {tile_dimension} overflows probe tile stride"
            ))
        })
}

fn validate_tile_geometry(tile_dimension: u32, tile_border: u32) -> crate::Result<()> {
    if tile_border != DEFAULT_IRRADIANCE_TILE_BORDER {
        return Err(invalid_data(format!(
            "delta sh volumes tile_border {tile_border}, expected {DEFAULT_IRRADIANCE_TILE_BORDER}"
        )));
    }
    // The header stores N so a re-bake can change tile resolution without a
    // format break; reject only what *this runtime* cannot sample yet.
    if tile_dimension != RUNTIME_SUPPORTED_TILE_DIMENSION {
        return Err(invalid_data(format!(
            "delta sh volumes tile_dimension {tile_dimension} is not supported by this runtime, which is pinned to N={RUNTIME_SUPPORTED_TILE_DIMENSION}"
        )));
    }
    if tile_dimension <= tile_border.saturating_mul(2) {
        return Err(invalid_data(format!(
            "delta sh volumes tile_dimension {tile_dimension} leaves no interior texels with border {tile_border}"
        )));
    }
    Ok(())
}

fn truncated(what: &str) -> FormatError {
    FormatError::Io(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        format!("delta sh volumes section truncated: {what}"),
    ))
}

fn invalid_data(msg: String) -> FormatError {
    FormatError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, msg))
}

fn read_u32(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn read_u16(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn read_u64(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes([
        data[at],
        data[at + 1],
        data[at + 2],
        data[at + 3],
        data[at + 4],
        data[at + 5],
        data[at + 6],
        data[at + 7],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build one affinity cell's 64-probe octahedral tile payload with
    /// deterministic contents derived from `seed`.
    fn sample_subblock(seed: u16) -> Vec<u16> {
        sample_probe_tiles(seed, PROBES_PER_CELL)
    }

    fn sample_probe_tiles(seed: u16, probe_count: usize) -> Vec<u16> {
        let stride = DEFAULT_DELTA_PROBE_F16_STRIDE;
        let mut out = Vec::with_capacity(probe_count * stride);
        for probe in 0..probe_count {
            for half_index in 0..stride {
                let half = seed.wrapping_add((probe * stride + half_index) as u16);
                out.push(half);
            }
        }
        out
    }

    fn empty_section(affinity_dims: [u32; 3]) -> DeltaShVolumesSection {
        let cell_count = (affinity_dims[0] * affinity_dims[1] * affinity_dims[2]) as usize;
        DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: Vec::new(),
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK; cell_count],
            cell_levels: vec![0u8; cell_count],
            affinity_offsets: vec![0; cell_count + 1],
            affinity_lights: Vec::new(),
            delta_subblocks: Vec::new(),
        }
    }

    #[test]
    fn round_trip_empty_section() {
        let section = empty_section([2, 1, 1]);
        let bytes = section.to_bytes();
        let restored = DeltaShVolumesSection::from_bytes(&bytes).unwrap();
        assert_eq!(section, restored);
        // All CSR offsets zero, no lights, no probe payload.
        assert!(restored.affinity_offsets.iter().all(|&o| o == 0));
        assert!(restored.affinity_lights.is_empty());
        assert!(restored.delta_subblocks.is_empty());
    }

    #[test]
    fn byte_len_matches_single_light_delta_payload() {
        // One affinity cell, one animated light touching it.
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![7],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_subblock(100),
        };
        let bytes = section.to_bytes();
        assert_eq!(section.byte_len(), bytes.len());
        let restored = DeltaShVolumesSection::from_bytes(&bytes).unwrap();
        assert_eq!(section, restored);
        assert_eq!(
            restored.expected_delta_subblock_f16_count(),
            Some(PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE),
            "an all-valid descriptor retains the legacy dense-64 payload length"
        );
    }

    #[test]
    fn valid_probe_masks_compact_mixed_cells_and_allow_all_invalid_entries() {
        // Cell 0 retains locals 0, 5, and 63 in canonical x-fastest order;
        // cell 1 has a retained CSR entry but no valid probes, so it carries no
        // payload tiles at all.
        let mixed_mask = (1u64 << 0) | (1u64 << 5) | (1u64 << 63);
        let payload = sample_probe_tiles(400, mixed_mask.count_ones() as usize);
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [2, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![mixed_mask, 0],
            cell_levels: vec![0, 0],
            affinity_offsets: vec![0, 1, 2],
            affinity_lights: vec![0, 0],
            delta_subblocks: payload.clone(),
        };

        let restored = DeltaShVolumesSection::from_bytes(&section.to_bytes()).unwrap();

        assert_eq!(restored, section);
        assert_eq!(
            restored.expected_delta_subblock_f16_count(),
            Some(3 * DEFAULT_DELTA_PROBE_F16_STRIDE)
        );
        assert_eq!(restored.delta_subblocks, payload);
    }

    #[test]
    fn round_trip_multiple_lights_multiple_cells() {
        // Three affinity cells, three animated lights, varied per-cell ranges:
        //   cell 0 → lights [0, 2]
        //   cell 1 → (empty)
        //   cell 2 → light [1]
        let mut delta_subblocks = sample_subblock(1);
        delta_subblocks.extend(sample_subblock(50));
        delta_subblocks.extend(sample_subblock(200));

        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [3, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0, 3, u32::MAX],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK; 3],
            cell_levels: vec![0; 3],
            affinity_offsets: vec![0, 2, 2, 3],
            affinity_lights: vec![0, 2, 1],
            delta_subblocks,
        };
        let bytes = section.to_bytes();
        let restored = DeltaShVolumesSection::from_bytes(&bytes).unwrap();
        assert_eq!(section, restored);
    }

    #[test]
    fn default_probe_stride_matches_committed_tile_geometry() {
        assert_eq!(
            DEFAULT_DELTA_PROBE_F16_STRIDE,
            delta_probe_f16_stride(DEFAULT_IRRADIANCE_TILE_DIMENSION),
        );
        assert_eq!(
            DEFAULT_DELTA_PROBE_BYTES,
            DEFAULT_DELTA_PROBE_F16_STRIDE * 2
        );
    }

    #[test]
    fn rejects_truncated_header() {
        let err = DeltaShVolumesSection::from_bytes(&[]).unwrap_err();
        assert!(matches!(err, FormatError::Io(_)));
    }

    #[test]
    fn rejects_mismatched_section_version() {
        let section = empty_section([1, 1, 1]);
        let mut bytes = section.to_bytes();
        bytes[0] = 99;
        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("version"), "expected version error: {msg}");
        assert!(
            msg.contains("recompile the .prl"),
            "expected named recompile error: {msg}"
        );
    }

    #[test]
    fn rejects_truncated_valid_probe_mask_table() {
        let mut bytes = empty_section([1, 1, 1]).to_bytes();
        // Fixed header ends immediately before the one required u64 mask.
        bytes.truncate(DeltaShVolumesSection::FIXED_HEADER_SIZE);

        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();

        assert!(err.to_string().contains("valid probe mask table"));
    }

    #[test]
    fn rejects_mask_driven_payload_length_mismatch() {
        let mask = (1u64 << 1) | (1u64 << 4);
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![mask],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_probe_tiles(12, mask.count_ones() as usize),
        };
        let mut bytes = section.to_bytes();
        bytes.truncate(bytes.len() - 2);

        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();

        assert!(err.to_string().contains("delta subblock probe data"));
    }

    #[test]
    fn rejects_truncated_probe_data() {
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_subblock(5),
        };
        let bytes = section.to_bytes();
        let truncated_bytes = &bytes[..bytes.len() - 4];
        let err = DeltaShVolumesSection::from_bytes(truncated_bytes).unwrap_err();
        assert!(matches!(err, FormatError::Io(_)));
    }

    #[test]
    fn rejects_offsets_length_mismatch() {
        // affinity_dims implies 2 cells → offsets must be length 3. Serialize a
        // valid 2-cell section, then truncate the offsets table so the trailing
        // offset / lights region is short.
        let section = empty_section([2, 1, 1]);
        let mut bytes = section.to_bytes();
        // Drop the final 4 bytes (the trailing CSR total), leaving an offsets
        // table that cannot be fully read.
        bytes.truncate(bytes.len() - 4);
        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        assert!(matches!(err, FormatError::Io(_)));
    }

    #[test]
    fn rejects_non_monotonic_offsets() {
        // Three affinity cells, one animated light. Serialize a valid section,
        // then corrupt an intermediate offset so it is larger than the next,
        // making the offsets non-monotonic. The loader must reject this without
        // panicking.
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [3, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK; 3],
            cell_levels: vec![0; 3],
            // Valid monotonic offsets: cell 0 → [0,1), cells 1&2 → empty.
            affinity_offsets: vec![0, 1, 1, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_subblock(7),
        };
        let mut bytes = section.to_bytes();

        // Locate the affinity_offsets table in the serialized bytes and corrupt
        // index 1 so it is larger than index 2, breaking the monotonic invariant.
        // Fixed header + animation_descriptor_indices(4×1) +
        // valid_probe_masks(8×3) + cell_levels(1×3).
        let offsets_start = DeltaShVolumesSection::FIXED_HEADER_SIZE + 4 + 3 * 8 + 3;
        // offsets[1] lives at offsets_start + 1×4; write a value larger than offsets[2].
        let corrupt_offset: u32 = 99;
        let off = offsets_start + 4;
        bytes[off..off + 4].copy_from_slice(&corrupt_offset.to_le_bytes());

        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("non-decreasing"),
            "expected non-decreasing error: {msg}"
        );
    }

    #[test]
    fn rejects_out_of_range_light_index() {
        // Single light declared, but the CSR list references light index 5.
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![5],
            delta_subblocks: sample_subblock(9),
        };
        let bytes = section.to_bytes();
        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("out of range"), "expected range error: {msg}");
    }

    #[test]
    fn rejects_unsupported_tile_border() {
        let section = empty_section([1, 1, 1]);
        let mut bytes = section.to_bytes();
        // tile_border is the u32 immediately after tile_dimension in the fixed header.
        let tile_border_offset = 1 + 1 + 12 + 4 + 4;
        bytes[tile_border_offset..tile_border_offset + 4].copy_from_slice(&2u32.to_le_bytes());
        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("tile_border"),
            "expected tile-border error: {msg}"
        );
    }

    #[test]
    fn rejects_unsupported_tile_dimension() {
        let section = empty_section([1, 1, 1]);
        let mut bytes = section.to_bytes();
        // tile_dimension follows animated_light_count in the fixed header.
        let tile_dimension_offset = 1 + 1 + 12 + 4;
        bytes[tile_dimension_offset..tile_dimension_offset + 4]
            .copy_from_slice(&8u32.to_le_bytes());
        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        let msg = err.to_string();
        // The error is a runtime-capability limit (the format permits other N),
        // not a "format violation" — the wording must say so.
        assert!(
            msg.contains("tile_dimension") && msg.contains("not supported by this runtime"),
            "expected runtime-capability tile-dimension error: {msg}"
        );
    }

    #[test]
    fn mixed_level_round_trip_including_l2_brick() {
        use crate::sh_reconstruct::{Level, stored_delta_tiles};

        // Cell 0 is L1: validity carries three valid corners (locals 0, 3, 12)
        // plus a non-corner (local 5). The kept set is the three valid corners.
        // Cell 1 is L2 over 0b1111: the kept set is the single lowest-set valid
        // bit carrying the brick-mean tile.
        let cell0_mask = (1u64 << 0) | (1u64 << 3) | (1u64 << 12) | (1u64 << 5);
        let cell1_mask = 0b1111u64;
        let levels = vec![Level::L1.to_u8(), Level::L2.to_u8()];
        let masks = vec![cell0_mask, cell1_mask];
        let offsets = vec![0u32, 1, 2];
        let stride = DEFAULT_DELTA_PROBE_F16_STRIDE;

        let kept0 = stored_delta_tiles(Level::L1, cell0_mask);
        let kept1 = stored_delta_tiles(Level::L2, cell1_mask);
        assert_eq!(kept0, 3, "L1 keeps the three valid corners");
        assert_eq!(kept1, 1, "L2 keeps a single representative slot");
        let payload = sample_probe_tiles(555, kept0 + kept1);

        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [2, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: masks.clone(),
            cell_levels: levels.clone(),
            affinity_offsets: offsets.clone(),
            affinity_lights: vec![0, 0],
            delta_subblocks: payload.clone(),
        };

        let restored = DeltaShVolumesSection::from_bytes(&section.to_bytes()).unwrap();
        assert_eq!(restored, section);
        assert_eq!(
            valid_probe_mask_payload_f16_count(&offsets, &masks, &levels, stride),
            Some(payload.len()),
            "level-aware payload identity must equal the stored payload length"
        );
    }

    #[test]
    fn rejects_previous_rgba_delta_subblock_length() {
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_subblock(5),
        };
        let mut bytes = section.to_bytes();
        bytes.extend(std::iter::repeat_n(
            0u8,
            PROBES_PER_CELL
                * DEFAULT_IRRADIANCE_TILE_DIMENSION as usize
                * DEFAULT_IRRADIANCE_TILE_DIMENSION as usize
                * 2,
        ));

        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        assert!(err.to_string().contains("delta sub-block length mismatch"));
    }

    #[test]
    fn rejects_out_of_range_cell_level() {
        // A valid single-cell section; the cell_levels byte sits immediately
        // after the one u64 mask: fixed header + descriptor indices (4) +
        // masks (8).
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_subblock(11),
        };
        let mut bytes = section.to_bytes();
        let cell_level_offset = DeltaShVolumesSection::FIXED_HEADER_SIZE + 4 + 8;
        bytes[cell_level_offset] = 3;

        let err = DeltaShVolumesSection::from_bytes(&bytes).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("level"), "expected level error: {msg}");
    }

    #[test]
    fn delta_body_flag_writes_present_and_omitted_forms() {
        let section = DeltaShVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [2, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0, u32::MAX],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK; 2],
            cell_levels: vec![0; 2],
            affinity_offsets: vec![0, 2, 2],
            affinity_lights: vec![0, 1],
            delta_subblocks: [sample_subblock(1), sample_subblock(50)].concat(),
        };
        let present = section.to_bytes_with_body(ShBodyPresence::Present);
        let omitted = section.to_bytes_with_body(ShBodyPresence::Omitted);
        assert_eq!(present, section.to_bytes());
        assert_eq!(
            section.byte_len_with_body(ShBodyPresence::Present),
            present.len()
        );
        assert_eq!(
            section.byte_len_with_body(ShBodyPresence::Omitted),
            omitted.len()
        );

        // No tail: the body runs to the end of the present form.
        let body_start = omitted.len();
        crate::sh_body::assert_sh_body_wire_forms(
            SectionId::DeltaShVolumes,
            &present,
            &omitted,
            body_start..present.len(),
            |bytes| {
                assert_eq!(DeltaShVolumesSection::from_bytes(bytes)?, section);
                Ok(())
            },
        );
    }
}
