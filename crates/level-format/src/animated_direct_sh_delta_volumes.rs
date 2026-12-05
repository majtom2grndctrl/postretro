// AnimatedDirectShDeltaVolumes PRL section (ID 45): direct SH deltas for animated baked lights.
// See: context/lib/build_pipeline.md §PRL section IDs

use crate::FormatError;
use crate::SectionId;
use crate::delta_sh_volumes::{
    DELTA_TILE_TEXEL_F16_COUNT, delta_probe_f16_stride, valid_probe_mask_payload_f16_count,
};
use crate::le_records::{write_records, write_u32s};
use crate::octahedral::{DEFAULT_IRRADIANCE_TILE_BORDER, RUNTIME_SUPPORTED_TILE_DIMENSION};
use crate::sh_body::{ShBodyPresence, require_sh_body};
use crate::sh_reconstruct::Level;

/// Section-internal version, written as the first byte of the payload.
/// Version 5 appends a `u8` body-presence field to the fixed header.
pub const ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION: u8 = 5;

/// Animated direct SH delta volumes section (ID 45), version 5.
///
/// This is the direct-lighting counterpart to `DeltaShVolumesSection` (ID 27).
/// Its descriptor-index table and CSR light indices are independently keyed by
/// `AnimatedBakedLights` indices; they do not reference promotion selections.
///
/// On-disk layout (all little-endian):
///
/// ```text
///   u8       version                    (= ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION = 5)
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
///   u32 × affinity_offsets[-1]          affinity_lights (AnimatedBakedLights indices)
///   f16 × Σ(entry e) stored_delta_tiles(cell_levels[cell(e)], valid_probe_masks[cell(e)])
///       × tile_dimension × tile_dimension × 3
///                                       delta_subblocks (absent when
///                                       body_present is 0)
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct AnimatedDirectShDeltaVolumesSection {
    /// Affinity cell edge length in base probes.
    pub affinity_factor: u8,
    /// Affinity grid dimensions in cells along x/y/z.
    pub affinity_dims: [u32; 3],
    /// Full octahedral tile dimension, including border texels.
    pub tile_dimension: u32,
    /// Octahedral wrap border width.
    pub tile_border: u32,
    /// One entry per AnimatedBakedLights index: index into the shared compose
    /// descriptor array. `u32::MAX` is the runtime no-op sentinel.
    pub animation_descriptor_indices: Vec<u32>,
    /// One 64-bit valid-probe descriptor per affinity cell. Bit `local` is the
    /// canonical x-fastest local probe; entry payload tiles retain only kept
    /// bits in that order.
    pub valid_probe_masks: Vec<u64>,
    /// Per affinity-cell coarsening level (0 = L0 dense, 1 = L1 corners,
    /// 2 = L2 brick-mean). `len() == affinity_cell_count`; each byte in `0..=2`.
    /// The kept-probe set is derived from `(level, validity)` via `kept_mask`.
    pub cell_levels: Vec<u8>,
    /// CSR offsets, one per affinity cell plus a trailing total.
    pub affinity_offsets: Vec<u32>,
    /// Flat AnimatedBakedLights indices, grouped by affinity cell. Each value
    /// must be `< animation_descriptor_indices.len()`.
    pub affinity_lights: Vec<u32>,
    /// Flat probe payload, one compact valid-probe RGB16F octahedral tile
    /// sub-block per CSR entry, index-parallel to `affinity_lights`.
    pub delta_subblocks: Vec<u16>,
}

impl AnimatedDirectShDeltaVolumesSection {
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

    /// Number of f16 halves in one probe's octahedral irradiance tile.
    pub fn delta_probe_f16_stride(&self) -> usize {
        delta_probe_f16_stride(self.tile_dimension)
    }

    /// Expected compact payload length in f16 halves, derived from the CSR
    /// entry-to-cell mapping and the section's valid-probe descriptors.
    pub fn expected_delta_subblock_f16_count(&self) -> Option<usize> {
        valid_probe_mask_payload_f16_count(
            &self.affinity_offsets,
            &self.valid_probe_masks,
            &self.cell_levels,
            self.delta_probe_f16_stride(),
        )
    }

    pub fn try_byte_len(&self) -> crate::Result<usize> {
        self.try_byte_len_with_body(ShBodyPresence::Present)
    }

    /// Byte length of the form [`Self::try_to_bytes_with_body`] writes.
    pub fn try_byte_len_with_body(&self, body: ShBodyPresence) -> crate::Result<usize> {
        self.validate_wire_contract()?;
        let body_bytes = if body.is_present() {
            self.delta_subblocks.len() * 2
        } else {
            0
        };
        Ok(Self::FIXED_HEADER_SIZE
            + self.animation_descriptor_indices.len() * 4
            + self.valid_probe_masks.len() * 8
            + self.cell_levels.len()
            + self.affinity_offsets.len() * 4
            + self.affinity_lights.len() * 4
            + body_bytes)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.try_to_bytes()
            .expect("AnimatedDirectShDeltaVolumesSection must satisfy its wire contract")
    }

    /// Encode only a canonical, internally consistent section.
    pub fn try_to_bytes(&self) -> crate::Result<Vec<u8>> {
        self.try_to_bytes_with_body(ShBodyPresence::Present)
    }

    /// Encode with the delta tiles present or omitted. The omitted form keeps
    /// every table the payload length derives from; only the tiles are absent.
    pub fn try_to_bytes_with_body(&self, body: ShBodyPresence) -> crate::Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(self.try_byte_len_with_body(body)?);
        self.write_validated(&mut buf, body)
            .expect("writing to a Vec cannot fail");
        Ok(buf)
    }

    /// Stream the wire bytes [`Self::try_to_bytes`] returns, refusing what it
    /// refuses before writing anything.
    pub fn try_write_to(&self, writer: &mut (impl std::io::Write + ?Sized)) -> crate::Result<()> {
        self.validate_wire_contract()?;
        self.write_validated(writer, ShBodyPresence::Present)?;
        Ok(())
    }

    /// The wire bytes of a section whose contract is already checked.
    fn write_validated(
        &self,
        writer: &mut (impl std::io::Write + ?Sized),
        body: ShBodyPresence,
    ) -> std::io::Result<()> {
        writer.write_all(&[
            ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION,
            self.affinity_factor,
        ])?;
        write_u32s(writer, &self.affinity_dims)?;
        write_u32s(
            writer,
            &[
                self.animation_descriptor_indices.len() as u32,
                self.tile_dimension,
                self.tile_border,
            ],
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

    fn validate_wire_contract(&self) -> crate::Result<()> {
        validate_tile_geometry(self.tile_dimension, self.tile_border)?;

        let affinity_cell_count = (self.affinity_dims[0] as usize)
            .checked_mul(self.affinity_dims[1] as usize)
            .and_then(|count| count.checked_mul(self.affinity_dims[2] as usize))
            .ok_or_else(|| {
                invalid_data(format!(
                    "animated direct sh delta volumes affinity_dims {:?} overflow: cell count exceeds usize",
                    self.affinity_dims
                ))
            })?;
        let expected_offsets_len = affinity_cell_count.checked_add(1).ok_or_else(|| {
            invalid_data(
                "animated direct sh delta volumes affinity offset count exceeds usize".into(),
            )
        })?;
        if self.affinity_offsets.len() != expected_offsets_len {
            return Err(invalid_data(format!(
                "animated direct sh delta volumes affinity_offsets length {}, expected {expected_offsets_len}",
                self.affinity_offsets.len()
            )));
        }
        if self.valid_probe_masks.len() != affinity_cell_count {
            return Err(invalid_data(format!(
                "animated direct sh delta volumes valid_probe_masks length {}, expected {affinity_cell_count}",
                self.valid_probe_masks.len()
            )));
        }
        if self.cell_levels.len() != affinity_cell_count {
            return Err(invalid_data(format!(
                "animated direct sh delta volumes cell_levels length {}, expected {affinity_cell_count}",
                self.cell_levels.len()
            )));
        }
        for (cell, &level) in self.cell_levels.iter().enumerate() {
            if Level::from_u8(level).is_none() {
                return Err(invalid_data(format!(
                    "animated direct sh delta volumes cell_levels[{cell}] entry {level} out of range: level must be 0..=2"
                )));
            }
        }
        if self.affinity_offsets.first().copied() != Some(0) {
            return Err(invalid_data(
                "animated direct sh delta volumes affinity_offsets[0] must be 0".into(),
            ));
        }
        for (index, offsets) in self.affinity_offsets.windows(2).enumerate() {
            if offsets[0] > offsets[1] {
                return Err(invalid_data(format!(
                    "animated direct sh delta volumes affinity_offsets[{index}] ({}) > affinity_offsets[{}] ({}): offsets must be non-decreasing",
                    offsets[0],
                    index + 1,
                    offsets[1],
                )));
            }
        }
        let trailing_total = self
            .affinity_offsets
            .last()
            .copied()
            .expect("validated offset table is non-empty") as usize;
        if trailing_total != self.affinity_lights.len() {
            return Err(invalid_data(format!(
                "animated direct sh delta volumes affinity_offsets trailing total {trailing_total} does not match affinity_lights length {}",
                self.affinity_lights.len()
            )));
        }
        for (entry, &light) in self.affinity_lights.iter().enumerate() {
            if light as usize >= self.animation_descriptor_indices.len() {
                return Err(invalid_data(format!(
                    "animated direct sh delta volumes affinity_lights[{entry}] entry {light} out of range (animated_light_count = {})",
                    self.animation_descriptor_indices.len()
                )));
            }
        }

        delta_probe_f16_stride_checked(self.tile_dimension)?;
        let expected_subblock_count =
            self.expected_delta_subblock_f16_count().ok_or_else(|| {
                invalid_data(
                    "animated direct sh delta volumes delta_subblocks count exceeds usize".into(),
                )
            })?;
        if self.delta_subblocks.len() != expected_subblock_count {
            return Err(invalid_data(format!(
                "animated direct sh delta volumes delta_subblocks length {}, expected {expected_subblock_count}",
                self.delta_subblocks.len()
            )));
        }

        u32::try_from(self.animation_descriptor_indices.len()).map_err(|_| {
            invalid_data("animated direct sh delta volumes animated light count exceeds u32".into())
        })?;
        Ok(())
    }

    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        if data.len() < Self::FIXED_HEADER_SIZE {
            return Err(truncated("header"));
        }

        let mut offset = 0;
        let version = data[offset];
        offset += 1;
        if version != ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION {
            return Err(invalid_data(format!(
                "animated direct sh delta volumes section version {version}, expected \
                 {ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION} — recompile the .prl with the current `prl-build`"
            )));
        }

        let affinity_factor = data[offset];
        offset += 1;
        let affinity_dims = [
            read_u32(data, offset),
            read_u32(data, offset + 4),
            read_u32(data, offset + 8),
        ];
        offset += 12;
        let affinity_cell_count = (affinity_dims[0] as usize)
            .checked_mul(affinity_dims[1] as usize)
            .and_then(|count| count.checked_mul(affinity_dims[2] as usize))
            .ok_or_else(|| {
                invalid_data(format!(
                    "animated direct sh delta volumes affinity_dims {affinity_dims:?} overflow: \
                     cell count exceeds usize"
                ))
            })?;

        let animated_light_count = read_u32(data, offset) as usize;
        offset += 4;
        let tile_dimension = read_u32(data, offset);
        offset += 4;
        let tile_border = read_u32(data, offset);
        offset += 4;
        let body_flag = data[offset];
        offset += 1;
        require_sh_body(
            SectionId::AnimatedDirectShDeltaVolumes,
            u32::from(body_flag),
        )?;
        validate_tile_geometry(tile_dimension, tile_border)?;
        let probe_f16_stride = delta_probe_f16_stride_checked(tile_dimension)?;

        let descriptor_bytes = animated_light_count.checked_mul(4).ok_or_else(|| {
            invalid_data(format!(
                "animated direct sh delta volumes animated_light_count {animated_light_count} \
                 overflows descriptor-index table size"
            ))
        })?;
        if data.len() < offset + descriptor_bytes {
            return Err(truncated("animation descriptor index table"));
        }
        let mut animation_descriptor_indices = Vec::with_capacity(animated_light_count);
        for _ in 0..animated_light_count {
            animation_descriptor_indices.push(read_u32(data, offset));
            offset += 4;
        }

        let masks_bytes = affinity_cell_count.checked_mul(8).ok_or_else(|| {
            invalid_data(format!(
                "animated direct sh delta volumes valid_probe_masks length {affinity_cell_count} \
                 overflows table size"
            ))
        })?;
        if offset
            .checked_add(masks_bytes)
            .is_none_or(|end| data.len() < end)
        {
            return Err(truncated("valid probe mask table"));
        }
        let mut valid_probe_masks = Vec::with_capacity(affinity_cell_count);
        for _ in 0..affinity_cell_count {
            valid_probe_masks.push(read_u64(data, offset));
            offset += 8;
        }

        // One coarsening-level byte per affinity cell, mirroring the mask table.
        if offset
            .checked_add(affinity_cell_count)
            .is_none_or(|end| data.len() < end)
        {
            return Err(truncated("valid probe level table"));
        }
        let mut cell_levels = Vec::with_capacity(affinity_cell_count);
        for _ in 0..affinity_cell_count {
            let level = data[offset];
            if Level::from_u8(level).is_none() {
                return Err(invalid_data(format!(
                    "animated direct sh delta volumes cell_levels entry {level} out of range: \
                     level must be 0..=2"
                )));
            }
            cell_levels.push(level);
            offset += 1;
        }

        let offsets_len = affinity_cell_count.checked_add(1).ok_or_else(|| {
            invalid_data(format!(
                "animated direct sh delta volumes affinity_cell_count {affinity_cell_count} \
                 overflows affinity_offsets length"
            ))
        })?;
        let offsets_bytes = offsets_len.checked_mul(4).ok_or_else(|| {
            invalid_data(format!(
                "animated direct sh delta volumes affinity_offsets length {offsets_len} \
                 overflows table size"
            ))
        })?;
        if data.len() < offset + offsets_bytes {
            return Err(truncated("affinity offsets table"));
        }
        let mut affinity_offsets = Vec::with_capacity(offsets_len);
        for _ in 0..offsets_len {
            affinity_offsets.push(read_u32(data, offset));
            offset += 4;
        }
        if affinity_offsets.first().copied() != Some(0) {
            return Err(invalid_data(
                "animated direct sh delta volumes affinity_offsets[0] must be 0".into(),
            ));
        }
        for index in 0..affinity_offsets.len() - 1 {
            if affinity_offsets[index] > affinity_offsets[index + 1] {
                return Err(invalid_data(format!(
                    "animated direct sh delta volumes affinity_offsets[{index}] ({}) > \
                     affinity_offsets[{}] ({}): offsets must be non-decreasing",
                    affinity_offsets[index],
                    index + 1,
                    affinity_offsets[index + 1],
                )));
            }
        }

        let list_len = *affinity_offsets
            .last()
            .expect("affinity_offsets has at least one entry (cell_count + 1 >= 1)")
            as usize;
        let lights_bytes = list_len.checked_mul(4).ok_or_else(|| {
            invalid_data(format!(
                "animated direct sh delta volumes affinity_lights length {list_len} \
                 overflows list size"
            ))
        })?;
        if data.len() < offset + lights_bytes {
            return Err(truncated("affinity lights list"));
        }
        let mut affinity_lights = Vec::with_capacity(list_len);
        for _ in 0..list_len {
            let light = read_u32(data, offset);
            if (light as usize) >= animated_light_count {
                return Err(invalid_data(format!(
                    "animated direct sh delta volumes affinity_lights entry {light} out of range \
                     (animated_light_count = {animated_light_count})"
                )));
            }
            affinity_lights.push(light);
            offset += 4;
        }

        let subblock_count = valid_probe_mask_payload_f16_count(
            &affinity_offsets,
            &valid_probe_masks,
            &cell_levels,
            probe_f16_stride,
        )
        .ok_or_else(|| {
            invalid_data(format!(
                "animated direct sh delta volumes delta_subblocks count overflow: \
                     CSR entries × valid probe counts × {probe_f16_stride} halves \
                     exceeds usize"
            ))
        })?;
        let subblock_bytes = subblock_count.checked_mul(2).ok_or_else(|| {
            invalid_data(
                "animated direct sh delta volumes delta_subblocks byte size exceeds usize".into(),
            )
        })?;
        if data.len() < offset + subblock_bytes {
            return Err(truncated("delta subblock probe data"));
        }
        let mut delta_subblocks = Vec::with_capacity(subblock_count);
        for _ in 0..subblock_count {
            delta_subblocks.push(read_u16(data, offset));
            offset += 2;
        }
        if offset != data.len() {
            return Err(invalid_data(format!(
                "animated direct sh delta volumes delta sub-block length mismatch: {} trailing byte(s)",
                data.len() - offset
            )));
        }

        let section = Self {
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
        };
        section.validate_wire_contract()?;
        Ok(section)
    }
}

fn delta_probe_f16_stride_checked(tile_dimension: u32) -> crate::Result<usize> {
    (tile_dimension as usize)
        .checked_mul(tile_dimension as usize)
        .and_then(|stride| stride.checked_mul(DELTA_TILE_TEXEL_F16_COUNT))
        .ok_or_else(|| {
            invalid_data(format!(
                "animated direct sh delta volumes tile_dimension {tile_dimension} overflows probe tile stride"
            ))
        })
}

fn validate_tile_geometry(tile_dimension: u32, tile_border: u32) -> crate::Result<()> {
    if tile_border != DEFAULT_IRRADIANCE_TILE_BORDER {
        return Err(invalid_data(format!(
            "animated direct sh delta volumes tile_border {tile_border}, expected {DEFAULT_IRRADIANCE_TILE_BORDER}"
        )));
    }
    if tile_dimension != RUNTIME_SUPPORTED_TILE_DIMENSION {
        return Err(invalid_data(format!(
            "animated direct sh delta volumes tile_dimension {tile_dimension} is not supported by this runtime, which is pinned to N={RUNTIME_SUPPORTED_TILE_DIMENSION}"
        )));
    }
    if tile_dimension <= tile_border.saturating_mul(2) {
        return Err(invalid_data(format!(
            "animated direct sh delta volumes tile_dimension {tile_dimension} leaves no interior texels with border {tile_border}"
        )));
    }
    Ok(())
}

fn truncated(what: &str) -> FormatError {
    FormatError::Io(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        format!("animated direct sh delta volumes section truncated: {what}"),
    ))
}

fn invalid_data(message: String) -> FormatError {
    FormatError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message,
    ))
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn read_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

fn read_u64(data: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
        data[offset + 4],
        data[offset + 5],
        data[offset + 6],
        data[offset + 7],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SectionId;
    use crate::delta_sh_volumes::{
        AFFINITY_FACTOR, ALL_VALID_PROBE_MASK, DEFAULT_DELTA_PROBE_F16_STRIDE, PROBES_PER_CELL,
    };
    use crate::octahedral::DEFAULT_IRRADIANCE_TILE_DIMENSION;

    fn sample_subblock(seed: u16) -> Vec<u16> {
        sample_probe_tiles(seed, PROBES_PER_CELL)
    }

    fn sample_probe_tiles(seed: u16, probe_count: usize) -> Vec<u16> {
        (0..probe_count * DEFAULT_DELTA_PROBE_F16_STRIDE)
            .map(|index| seed.wrapping_add(index as u16))
            .collect()
    }

    #[test]
    fn byte_len_matches_animated_direct_sh_delta_payload() {
        let mut delta_subblocks = sample_subblock(1);
        delta_subblocks.extend(sample_subblock(100));
        let section = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [2, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![7, u32::MAX],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK; 2],
            cell_levels: vec![0; 2],
            affinity_offsets: vec![0, 2, 2],
            affinity_lights: vec![0, 1],
            delta_subblocks,
        };
        assert_eq!(
            section.try_byte_len().unwrap(),
            section.try_to_bytes().unwrap().len()
        );

        let restored = AnimatedDirectShDeltaVolumesSection::from_bytes(&section.to_bytes())
            .expect("valid animated direct deltas must decode");

        assert_eq!(restored, section);
        assert_eq!(
            restored.expected_delta_subblock_f16_count(),
            Some(2 * PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE),
            "all-valid descriptors retain the legacy dense-64 payload length"
        );
    }

    #[test]
    fn valid_probe_masks_compact_mixed_cells_and_allow_all_invalid_entries() {
        let mixed_mask = (1u64 << 1) | (1u64 << 8) | (1u64 << 62);
        let payload = sample_probe_tiles(300, mixed_mask.count_ones() as usize);
        let section = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [2, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0, u32::MAX],
            valid_probe_masks: vec![mixed_mask, 0],
            cell_levels: vec![0, 0],
            affinity_offsets: vec![0, 1, 2],
            affinity_lights: vec![0, 1],
            delta_subblocks: payload.clone(),
        };

        let restored = AnimatedDirectShDeltaVolumesSection::from_bytes(&section.to_bytes())
            .expect("a compact mixed/all-invalid descriptor must decode");

        assert_eq!(restored, section);
        assert_eq!(
            restored.expected_delta_subblock_f16_count(),
            Some(3 * DEFAULT_DELTA_PROBE_F16_STRIDE)
        );
        assert_eq!(restored.delta_subblocks, payload);
    }

    #[test]
    fn animated_direct_sh_delta_volumes_rejects_mismatched_section_version() {
        let mut bytes = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: Vec::new(),
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 0],
            affinity_lights: Vec::new(),
            delta_subblocks: Vec::new(),
        }
        .to_bytes();
        bytes[0] = ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION - 1;

        let error = AnimatedDirectShDeltaVolumesSection::from_bytes(&bytes)
            .expect_err("the old section version must require a recompile");

        assert!(error.to_string().contains("recompile the .prl"));
    }

    #[test]
    fn animated_direct_sh_delta_volumes_rejects_truncated_valid_probe_mask_table() {
        let mut bytes = Vec::new();
        bytes.push(ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION);
        bytes.push(AFFINITY_FACTOR);
        for value in [
            1u32,
            1,
            1,
            0,
            DEFAULT_IRRADIANCE_TILE_DIMENSION,
            DEFAULT_IRRADIANCE_TILE_BORDER,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.push(ShBodyPresence::Present.flag());

        let error = AnimatedDirectShDeltaVolumesSection::from_bytes(&bytes)
            .expect_err("one required valid-probe descriptor must be present");

        assert!(error.to_string().contains("valid probe mask table"));
    }

    #[test]
    fn animated_direct_sh_delta_volumes_rejects_mask_driven_payload_length_mismatch() {
        let mask = (1u64 << 0) | (1u64 << 63);
        let section = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![mask],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_probe_tiles(40, mask.count_ones() as usize),
        };
        let mut bytes = section.to_bytes();
        bytes.truncate(bytes.len() - 2);

        let error = AnimatedDirectShDeltaVolumesSection::from_bytes(&bytes)
            .expect_err("payload length must follow the mask-derived identity");

        assert!(error.to_string().contains("delta subblock probe data"));
    }

    #[test]
    fn animated_direct_sh_delta_volumes_header_preserves_mirrored_field_order() {
        let section = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [2, 3, 4],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![9],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK; 24],
            cell_levels: vec![0; 24],
            affinity_offsets: vec![0; 25],
            affinity_lights: Vec::new(),
            delta_subblocks: Vec::new(),
        };

        let bytes = section.to_bytes();
        let mut expected = vec![ANIMATED_DIRECT_SH_DELTA_VOLUMES_VERSION, AFFINITY_FACTOR];
        for value in [
            2u32,
            3,
            4,
            1,
            DEFAULT_IRRADIANCE_TILE_DIMENSION,
            DEFAULT_IRRADIANCE_TILE_BORDER,
        ] {
            expected.extend_from_slice(&value.to_le_bytes());
        }
        expected.push(ShBodyPresence::Present.flag());
        expected.extend_from_slice(&9u32.to_le_bytes());
        // The 24 valid-probe masks are followed immediately by the 24 per-cell
        // level bytes, before the CSR offsets table.
        for _ in 0..24 {
            expected.extend_from_slice(&ALL_VALID_PROBE_MASK.to_le_bytes());
        }
        expected.extend_from_slice(&[0u8; 24]);

        assert_eq!(&bytes[..expected.len()], expected.as_slice());
    }

    #[test]
    fn animated_direct_sh_delta_volumes_rejects_out_of_range_affinity_light() {
        let section = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_subblock(3),
        };
        let mut bytes = section.to_bytes();
        // header + descriptor_indices(4) + masks(8) + cell_levels(1) +
        // offsets(2×4) → affinity_lights start.
        let affinity_light_offset =
            AnimatedDirectShDeltaVolumesSection::FIXED_HEADER_SIZE + 4 + 8 + 1 + 8;
        bytes[affinity_light_offset..affinity_light_offset + 4]
            .copy_from_slice(&1u32.to_le_bytes());

        let error = AnimatedDirectShDeltaVolumesSection::from_bytes(&bytes)
            .expect_err("out-of-range AnimatedBakedLights index must be rejected");

        assert!(error.to_string().contains("out of range"));
    }

    #[test]
    fn animated_direct_sh_delta_volumes_rejects_trailing_bytes() {
        let section = AnimatedDirectShDeltaVolumesSection {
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
        bytes.push(0);

        let error = AnimatedDirectShDeltaVolumesSection::from_bytes(&bytes)
            .expect_err("section payload must be consumed exactly");

        assert!(error.to_string().contains("trailing byte"));
    }

    #[test]
    fn animated_direct_sh_delta_volumes_pack_rejects_invalid_csr_shapes() {
        let valid = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK],
            cell_levels: vec![0],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: sample_subblock(7),
        };

        let mut cases = Vec::new();
        let mut bad_offset_len = valid.clone();
        bad_offset_len.affinity_offsets.pop();
        cases.push(bad_offset_len);
        let mut bad_mask_len = valid.clone();
        bad_mask_len.valid_probe_masks.clear();
        cases.push(bad_mask_len);
        let mut bad_cell_levels_len = valid.clone();
        bad_cell_levels_len.cell_levels.clear();
        cases.push(bad_cell_levels_len);
        let mut bad_cell_level_value = valid.clone();
        bad_cell_level_value.cell_levels = vec![3];
        cases.push(bad_cell_level_value);
        let mut bad_first_offset = valid.clone();
        bad_first_offset.affinity_offsets[0] = 1;
        cases.push(bad_first_offset);
        let mut non_monotonic = valid.clone();
        non_monotonic.affinity_dims = [2, 1, 1];
        non_monotonic.affinity_offsets = vec![0, 1, 0];
        non_monotonic.affinity_lights.clear();
        non_monotonic.delta_subblocks.clear();
        cases.push(non_monotonic);
        let mut bad_trailing_offset = valid.clone();
        bad_trailing_offset.affinity_offsets[1] = 0;
        cases.push(bad_trailing_offset);
        let mut bad_subblock_len = valid;
        bad_subblock_len.delta_subblocks.pop();
        cases.push(bad_subblock_len);

        for section in cases {
            assert!(
                section.try_to_bytes().is_err(),
                "invalid constructible CSR must not serialize"
            );
        }
    }

    #[test]
    fn mixed_level_round_trip_including_l2_brick() {
        use crate::sh_reconstruct::{Level, stored_delta_tiles};

        // Cell 0 is L1 (three valid corners + a non-corner); cell 1 is L2 over
        // 0b1111 (a single kept representative slot).
        let cell0_mask = (1u64 << 0) | (1u64 << 3) | (1u64 << 12) | (1u64 << 5);
        let cell1_mask = 0b1111u64;
        let levels = vec![Level::L1.to_u8(), Level::L2.to_u8()];
        let masks = vec![cell0_mask, cell1_mask];
        let offsets = vec![0u32, 1, 2];
        let stride = DEFAULT_DELTA_PROBE_F16_STRIDE;

        let kept0 = stored_delta_tiles(Level::L1, cell0_mask);
        let kept1 = stored_delta_tiles(Level::L2, cell1_mask);
        assert_eq!(kept0, 3);
        assert_eq!(kept1, 1);
        let payload = sample_probe_tiles(555, kept0 + kept1);

        let section = AnimatedDirectShDeltaVolumesSection {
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

        let restored =
            AnimatedDirectShDeltaVolumesSection::from_bytes(&section.to_bytes()).unwrap();
        assert_eq!(restored, section);
        assert_eq!(
            valid_probe_mask_payload_f16_count(&offsets, &masks, &levels, stride),
            Some(payload.len()),
        );
    }

    #[test]
    fn rejects_previous_rgba_delta_subblock_length() {
        let section = AnimatedDirectShDeltaVolumesSection {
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

        let err = AnimatedDirectShDeltaVolumesSection::from_bytes(&bytes).unwrap_err();
        assert!(err.to_string().contains("delta sub-block length mismatch"));
    }

    #[test]
    fn rejects_out_of_range_cell_level() {
        // cell_levels byte sits after the fixed header, the descriptor-index
        // table (4) and the one u64 mask (8).
        let section = AnimatedDirectShDeltaVolumesSection {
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
        let cell_level_offset = AnimatedDirectShDeltaVolumesSection::FIXED_HEADER_SIZE + 4 + 8;
        bytes[cell_level_offset] = 3;

        let err = AnimatedDirectShDeltaVolumesSection::from_bytes(&bytes).unwrap_err();
        assert!(
            err.to_string().contains("level"),
            "expected level error: {err}"
        );
    }

    #[test]
    fn animated_direct_sh_delta_volumes_section_id_is_45() {
        assert_eq!(SectionId::AnimatedDirectShDeltaVolumes as u32, 45);
        assert_eq!(
            SectionId::from_u32(45),
            Some(SectionId::AnimatedDirectShDeltaVolumes)
        );
    }

    #[test]
    fn animated_direct_delta_body_flag_writes_present_and_omitted_forms() {
        let section = AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [2, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: vec![4, u32::MAX],
            valid_probe_masks: vec![ALL_VALID_PROBE_MASK; 2],
            cell_levels: vec![0; 2],
            affinity_offsets: vec![0, 1, 2],
            affinity_lights: vec![1, 0],
            delta_subblocks: [sample_subblock(3), sample_subblock(70)].concat(),
        };
        let present = section
            .try_to_bytes_with_body(ShBodyPresence::Present)
            .unwrap();
        let omitted = section
            .try_to_bytes_with_body(ShBodyPresence::Omitted)
            .unwrap();
        assert_eq!(present, section.to_bytes());
        assert_eq!(
            section
                .try_byte_len_with_body(ShBodyPresence::Present)
                .unwrap(),
            present.len()
        );
        assert_eq!(
            section
                .try_byte_len_with_body(ShBodyPresence::Omitted)
                .unwrap(),
            omitted.len()
        );

        // No tail: the body runs to the end of the present form.
        let body_start = omitted.len();
        crate::sh_body::assert_sh_body_wire_forms(
            SectionId::AnimatedDirectShDeltaVolumes,
            &present,
            &omitted,
            body_start..present.len(),
            |bytes| {
                assert_eq!(
                    AnimatedDirectShDeltaVolumesSection::from_bytes(bytes)?,
                    section
                );
                Ok(())
            },
        );
    }
}
