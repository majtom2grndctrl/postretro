// PRM ("Postretro Mip") texture sidecar file format.
//
// Each `.prm` carries one content-addressed texture bundle with precomputed
// layer-major mip payloads for up to four material slots (diffuse, specular,
// normal, emissive), baked at compile time by `prl-build`. World and model
// sidecars have one layer and are uploaded directly as D2 textures at runtime;
// multi-layer payloads are parseable and feed a downstream D2Array upload path.
// Normal slots may use BC5 block compression (format_tag 3); diffuse and
// specular stay uncompressed. The specular slot is a two-channel "surface map"
// (format_tag 4, `Rg8Unorm`) when the material carries a `_h.png` height
// sibling: R keeps specular intensity, G carries the inverted height byte. A
// `_p.png` smoothness or `_t.png` tint sibling widens it to four-channel
// `Rgba8Unorm` (format_tag 1): B smoothness, A tint.
// Single-channel `R8Unorm` specular remains valid and is what a material
// with none of those siblings still bakes to. Loading is still a header parse plus
// memcpy — BC5 payload bytes are uploaded verbatim. No per-mip headers.
//
// Wire format (little-endian throughout):
//
//   -- header (45 bytes)
//   [u8; 4]  magic                = b"PRM\x02"
//   u8       stage_version        -- equals STAGE_VERSION
//   u8       slot_mask            -- bit 0 diffuse, 1 specular, 2 normal, 3 emissive
//   u8       reserved             = 0
//   [u8; 32] bundle_hash          -- blake3 over a presence mask + per-present-
//                                    input (tag_byte, source_png_file_bytes).
//                                    The compiler owns that digest
//                                    (level-compiler texture_mips/cache.rs);
//                                    the reader only compares it. Its mask is
//                                    not `slot_mask` — a `_h.png` height
//                                    sibling contributes bit 4 and tag 0x04
//                                    there while riding in the specular slot,
//                                    `_p.png` bit 5 and tag 0x05, `_t.png`
//                                    bit 6 and tag 0x06, and each contributes
//                                    nothing at all when absent.
//   u32      total_body_bytes     -- Σ across present slots of
//                                    (12-byte per-slot header + payload_bytes)
//   u16      layer_count          -- shared layer count for every slot, >= 1
//
//   -- per present slot, in wire order diffuse → specular → normal → emissive
//   u8       format_tag           -- 0 Rgba8UnormSrgb, 1 Rgba8Unorm (normal or
//                                    specular slot), 2 R8Unorm,
//                                    3 Bc5RgUnorm (normal slot only),
//                                    4 Rg8Unorm (specular slot only)
//   u8       reserved             = 0
//   u16      width                -- mip 0, >= 1
//   u16      height               -- mip 0, >= 1
//   u8       level_count          -- non-BC5: floor(log2(max(w, h))) + 1
//                                    Bc5RgUnorm: count of leading levels whose
//                                    width AND height are both >= 4 (see bc5_level_count)
//   u8       reserved             = 0
//   u32      payload_bytes        -- total bytes for all levels concatenated
//   [u8; payload_bytes]           -- layer-major mip chains: every level for
//                                    layer 0, then every level for layer 1, etc.
//
// See: context/lib/build_pipeline.md §PRL section IDs · §Baked texture mips

use bitflags::bitflags;
use thiserror::Error;

/// Format epoch of the `.prm` sidecar, matched exactly on read. It bumps for
/// an incompatible layout change, with the magic's fourth byte, and for a
/// change to the baked texel bytes alone, without it; additively-gated slots
/// keep it so old sidecars remain readable.
///
/// 4: mips encode sRGB through libm, so every OS bakes the same bytes; a
/// sidecar baked before that is regenerated, never reused
/// (development_guide.md §3.7).
///
/// 5: a sprite sheet's diffuse mips hold their cut coverage and their light
/// ([`crate::sprite_mips`]).
pub const STAGE_VERSION: u8 = 5;

/// Portable WebGPU/wgpu baseline for `max_texture_array_layers`.
///
/// [`PrmFile::to_bytes`] enforces this ceiling so every array-backed `.prm`
/// remains portable across the engine's supported adapters.
pub const PORTABLE_MAX_TEXTURE_ARRAY_LAYERS: u32 = 256;

/// Cache filename stem for a `.prm` sidecar keyed by `key`. The compile-time
/// writer and runtime-side reader both call this so the addressing contract
/// has a single source of truth. Returns 64 lowercase hex characters;
/// callers append `.prm` themselves.
pub fn cache_filename_for_key(key: &[u8; 32]) -> String {
    // Hand-rolled hex to keep `postretro-level-format` dependency-free.
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in key {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Size of the fixed file header in bytes.
const HEADER_SIZE: usize = 45;

/// Size of each per-slot header in bytes.
const SLOT_HEADER_SIZE: usize = 12;

/// Maximum supported texture dimension (per axis). The renderer's atlas budget
/// is much tighter, but we still cap at 4096 here so a malformed file cannot
/// drive an unbounded allocation.
const MAX_DIMENSION: u16 = 4096;

bitflags! {
    /// Material slots present in a `.prm` bundle. Bits 4–7 are reserved; the
    /// reader rejects files with any reserved bit set or with `slot_mask == 0`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct PrmSlots: u8 {
        const DIFFUSE  = 0b0000_0001;
        const SPECULAR = 0b0000_0010;
        const NORMAL   = 0b0000_0100;
        const EMISSIVE = 0b0000_1000;
    }
}

/// Pixel format of a single slot's mip chain. The integer tag matches the wire
/// encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PrmFormat {
    /// 4 bytes per pixel, sRGB-encoded RGBA. Used for diffuse and emissive color.
    Rgba8UnormSrgb = 0,
    /// 4 bytes per pixel, linear RGBA. Two uses:
    /// - The specular slot's four-channel form, baked when a material has a
    ///   `_p.png` smoothness or `_t.png` tint sibling: R specular intensity, G
    ///   inverted height (as in `Rg8Unorm`), B smoothness as max(p, 1) with 0
    ///   marking no `_p`, A tint as min(t, 254) with 255 marking no `_t`.
    /// - The pre-BC5 normal-map format. The baker now emits `Bc5RgUnorm`
    ///   (tag 3) for every normal slot; tag 1 there stays readable only.
    Rgba8Unorm = 1,
    /// 1 byte per pixel, linear single channel. Used for specular intensity.
    R8Unorm = 2,
    /// BC5 block-compressed two-channel (R, G), 16 bytes per 4×4 texel block.
    /// Permitted only on the normal slot: it stores tangent-space (n.x, n.y)
    /// in the BC5 R/G channels with shader-side reconstruction of n.z. Has no
    /// fixed bytes-per-pixel — payload size is computed block-by-block (see
    /// `expected_payload_bytes`) — and its mip chain is truncated to levels
    /// whose width and height are both ≥ 4 (see `bc5_level_count`).
    Bc5RgUnorm = 3,
    /// 2 bytes per pixel, linear two-channel. The specular slot's "surface
    /// map" form: R is specular intensity (identical in meaning to
    /// `R8Unorm`), G is the material's `_h.png` height sibling baked as
    /// `255 - height`. The byte carries no zero point; the renderer reads
    /// 128 as the surface plane. Under that reading `G = 0` is maximum
    /// raise, so a single-channel slot (WGSL `(r, 0, 0, 1)`) must never be
    /// marched — the renderer gates on this format, not on the G value.
    Rg8Unorm = 4,
}

impl PrmFormat {
    fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Rgba8UnormSrgb),
            1 => Some(Self::Rgba8Unorm),
            2 => Some(Self::R8Unorm),
            3 => Some(Self::Bc5RgUnorm),
            4 => Some(Self::Rg8Unorm),
            _ => None,
        }
    }

    /// Bytes per pixel for linear (non-block-compressed) formats. Not defined
    /// for `Bc5RgUnorm`, which is sized block-by-block; the BC5 branch of
    /// `expected_payload_bytes` never calls this.
    fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Rgba8UnormSrgb | Self::Rgba8Unorm => 4,
            Self::Rg8Unorm => 2,
            Self::R8Unorm => 1,
            // BC5 has no per-pixel size; callers route it through the
            // block-based payload-size path instead. Reaching here is a bug.
            Self::Bc5RgUnorm => {
                unreachable!(
                    "bytes_per_pixel is not defined for Bc5RgUnorm; \
                     callers must route block-compressed formats through \
                     the block-based payload-size path"
                )
            }
        }
    }
}

/// Parsed header fields. The header bytes are validated up front; if this
/// returns `Ok`, the magic and stage version are correct and the slot mask
/// has no reserved bits set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrmHeader {
    pub stage_version: u8,
    pub slot_mask: PrmSlots,
    pub bundle_hash: [u8; 32],
    pub total_body_bytes: u32,
    /// Number of layer-major mip chains in every present slot. World and
    /// model sidecars use one layer; array textures use one complete chain
    /// per layer.
    pub layer_count: u16,
}

/// A single material slot's layer-major mip payload. `payload` stores one
/// complete mip chain per layer. The current runtime directly uploads world and
/// model slots with `PrmHeader::layer_count == 1` as D2 textures; multi-layer
/// payloads feed a downstream D2Array upload path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrmSlot {
    pub format: PrmFormat,
    pub width: u16,
    pub height: u16,
    pub level_count: u8,
    pub payload: Vec<u8>,
}

/// In-memory representation of a `.prm` file. Round-tripped via `to_bytes` /
/// `from_bytes_partial`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrmFile {
    pub header: PrmHeader,
    /// Slots indexed by wire order: 0 diffuse, 1 specular, 2 normal, 3 emissive. A slot
    /// is `Some` iff the corresponding bit in `header.slot_mask` is set.
    pub slots: [Option<PrmSlot>; 4],
}

/// Errors returned by the `.prm` reader. Header-level errors abort the parse;
/// per-slot errors are isolated so a truncated tail slot does not poison
/// earlier slots.
#[derive(Debug, Error)]
pub enum PrmReadError {
    #[error("bad magic: expected PRM prefix, got {found:?}")]
    BadMagic { found: [u8; 4] },

    #[error("invalid layer_count {layer_count}; must be at least 1")]
    InvalidLayerCount { layer_count: u16 },

    #[error("unsupported .prm magic version byte: {version}")]
    UnsupportedVersion { version: u8 },

    #[error("stage version mismatch: expected {expected}, got {found}")]
    StageVersionMismatch { expected: u8, found: u8 },

    #[error("slot_mask has reserved bits set or is zero: {mask:#010b}")]
    ReservedSlotBitsSet { mask: u8 },

    #[error("slot {slot} invalid dimension: {width}x{height} (must be 1..=4096)")]
    DimensionTooLarge { slot: u8, width: u16, height: u16 },

    #[error("slot {slot} level_count mismatch: expected {expected}, got {found}")]
    LevelCountMismatch { slot: u8, expected: u8, found: u8 },

    #[error("slot {slot} payload_bytes mismatch: expected {expected}, got {found}")]
    PayloadBytesMismatch { slot: u8, expected: u32, found: u32 },

    #[error("total body bytes mismatch: expected {expected}, found {found}")]
    TotalBodyBytesMismatch { expected: u32, found: u32 },

    #[error("file body size {found} does not match declared total_body_bytes {expected}")]
    BodySizeMismatch { expected: u32, found: u32 },

    #[error("file truncated mid-header or mid-payload")]
    Truncated,

    #[error("slot {slot}: unsupported format tag {tag}")]
    UnsupportedFormatTag { slot: u8, tag: u8 },

    #[error("slot {slot} does not permit format {format:?}")]
    FormatNotAllowedForSlot { slot: u8, format: PrmFormat },

    #[error("slot {slot} format {format:?} has no representable mip level at {width}x{height}")]
    EmptyMipChain {
        slot: u8,
        format: PrmFormat,
        width: u16,
        height: u16,
    },

    #[error("slot is not present in the bundle")]
    NotPresent,

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Errors returned by the `.prm` writer (`PrmFile::to_bytes`). These guard the
/// same structural invariants as the reader so the writer cannot emit a file
/// that its exact-version reader rejects.
#[derive(Debug, Error)]
pub enum PrmWriteError {
    #[error("stage version mismatch: expected {expected}, got {found}")]
    StageVersionMismatch { expected: u8, found: u8 },

    #[error("slot {slot} does not permit format {format:?}")]
    FormatNotAllowedForSlot { slot: u8, format: PrmFormat },

    #[error("invalid layer_count {layer_count}; must be at least 1")]
    InvalidLayerCount { layer_count: u16 },

    #[error("layer_count {layer_count} exceeds the portable texture-array limit {portable_max}")]
    LayerCountExceedsPortableLimit { layer_count: u16, portable_max: u32 },

    #[error("slot_mask has reserved bits set or is zero: {mask:#010b}")]
    InvalidSlotMask { mask: u8 },

    #[error(
        "slot {slot} presence does not match slot_mask: declared={declared}, present={present}"
    )]
    SlotPresenceMismatch {
        slot: u8,
        declared: bool,
        present: bool,
    },

    #[error("slot {slot} invalid dimension: {width}x{height} (must be 1..=4096)")]
    DimensionTooLarge { slot: u8, width: u16, height: u16 },

    #[error("slot {slot} level_count mismatch: expected {expected}, got {found}")]
    LevelCountMismatch { slot: u8, expected: u8, found: u8 },

    #[error("slot {slot} format {format:?} has no representable mip level at {width}x{height}")]
    EmptyMipChain {
        slot: u8,
        format: PrmFormat,
        width: u16,
        height: u16,
    },

    #[error("slot {slot} payload_bytes mismatch: expected {expected}, got {found}")]
    PayloadBytesMismatch {
        slot: u8,
        expected: u32,
        found: usize,
    },

    #[error("encoded body is too large for the wire-format u32 length field")]
    BodyTooLarge,
}

/// Number of mip levels for a `(width, height)` chain: `floor(log2(max(w, h))) + 1`.
pub fn expected_level_count(width: u16, height: u16) -> u8 {
    let m = width.max(height).max(1) as u32;
    // `ilog2` is defined for non-zero u32 and returns `floor(log2(x))`.
    (m.ilog2() + 1) as u8
}

/// Number of leading mip levels (level 0 = full dims, halving each level)
/// whose width AND height are both ≥ 4. BC5 requires 4×4 block alignment, so
/// its mip chain is truncated to this prefix; smaller levels are absent.
///
/// Because dimensions only shrink as the level index grows, qualifying levels
/// always form a prefix of the full chain. The single source of truth for the
/// truncated BC5 chain length — both the writer/baker and the reader rely on
/// it agreeing.
pub fn bc5_level_count(width: u16, height: u16) -> u8 {
    let full = expected_level_count(width, height);
    let mut count: u8 = 0;
    for n in 0..full {
        let w_n = (width as u32) >> n;
        let h_n = (height as u32) >> n;
        if w_n >= 4 && h_n >= 4 {
            count += 1;
        } else {
            break;
        }
    }
    count
}

/// Material-slot format contract shared by the reader and writer.
///
/// The linear RGBA normal format remains accepted for pre-BC5 sidecars.
///
/// Slot 1 (specular) accepts all three of its forms: `R8Unorm` for a material
/// with no height, smoothness or tint sibling — which is what every
/// pre-surface-depth `.prm` carries, still read unchanged — `Rg8Unorm` for the
/// two-channel surface map (R specular, G inverted height), and `Rgba8Unorm`
/// for the four-channel form that adds smoothness (B) and tint (A). Each
/// widening is purely additive.
fn format_allowed_for_slot(slot_index: u8, format: PrmFormat) -> bool {
    match slot_index {
        0 | 3 => format == PrmFormat::Rgba8UnormSrgb,
        1 => matches!(
            format,
            PrmFormat::R8Unorm | PrmFormat::Rg8Unorm | PrmFormat::Rgba8Unorm
        ),
        2 => matches!(format, PrmFormat::Rgba8Unorm | PrmFormat::Bc5RgUnorm),
        _ => false,
    }
}

/// Expected payload size in bytes for `layer_count` mip chains. BC5 is block-compressed
/// (16 bytes per 4×4 texel block, two back-to-back BC4 blocks for R and G), so
/// each layer is sized block-by-block; every other format uses a fixed
/// bytes-per-pixel. Layers are complete chains laid out layer-major.
fn expected_payload_bytes(
    format: PrmFormat,
    width: u16,
    height: u16,
    level_count: u8,
    layer_count: u16,
) -> u32 {
    let mut total: u32 = 0;
    match format {
        PrmFormat::Bc5RgUnorm => {
            // Each level: ceil(w/4) * ceil(h/4) blocks, 16 bytes per block.
            // Within the truncated BC5 chain both dims are ≥ 4, but ceil still
            // handles any non-multiple-of-4 level via block padding.
            for n in 0..level_count {
                let w_n = ((width as u32) >> n).max(1);
                let h_n = ((height as u32) >> n).max(1);
                let blocks_w = w_n.div_ceil(4);
                let blocks_h = h_n.div_ceil(4);
                total = total.saturating_add(blocks_w.saturating_mul(blocks_h).saturating_mul(16));
            }
        }
        _ => {
            let bpp = format.bytes_per_pixel();
            for n in 0..level_count {
                let w_n = ((width as u32) >> n).max(1);
                let h_n = ((height as u32) >> n).max(1);
                total = total.saturating_add(bpp.saturating_mul(w_n).saturating_mul(h_n));
            }
        }
    }
    total.saturating_mul(u32::from(layer_count))
}

impl PrmFile {
    /// Serialize the file to bytes. Slots are written in wire order
    /// (diffuse, specular, normal, emissive); only those marked present in
    /// `header.slot_mask` are emitted. `header.total_body_bytes` is recomputed
    /// from the actual slot payloads, so callers may leave it as `0`.
    ///
    /// Validation mirrors the reader: slot-mask presence, slot formats,
    /// dimensions, mip count, and payload size must all hold. The writer also
    /// enforces the portable array-layer ceiling; the reader stays permissive
    /// so tools can inspect structurally valid device-specific/future files.
    pub fn to_bytes(&self) -> Result<Vec<u8>, PrmWriteError> {
        if self.header.stage_version != STAGE_VERSION {
            return Err(PrmWriteError::StageVersionMismatch {
                expected: STAGE_VERSION,
                found: self.header.stage_version,
            });
        }
        if self.header.layer_count == 0 {
            return Err(PrmWriteError::InvalidLayerCount { layer_count: 0 });
        }
        if u32::from(self.header.layer_count) > PORTABLE_MAX_TEXTURE_ARRAY_LAYERS {
            return Err(PrmWriteError::LayerCountExceedsPortableLimit {
                layer_count: self.header.layer_count,
                portable_max: PORTABLE_MAX_TEXTURE_ARRAY_LAYERS,
            });
        }

        let raw_mask = self.header.slot_mask.bits();
        if self.header.slot_mask.is_empty() || raw_mask & !PrmSlots::all().bits() != 0 {
            return Err(PrmWriteError::InvalidSlotMask { mask: raw_mask });
        }

        // Validate the complete in-memory representation before emitting any
        // bytes. The normal slot is wire index 2.
        for (i, bit) in [
            PrmSlots::DIFFUSE,
            PrmSlots::SPECULAR,
            PrmSlots::NORMAL,
            PrmSlots::EMISSIVE,
        ]
        .iter()
        .enumerate()
        {
            let declared = self.header.slot_mask.contains(*bit);
            let present = self.slots[i].is_some();
            if declared != present {
                return Err(PrmWriteError::SlotPresenceMismatch {
                    slot: i as u8,
                    declared,
                    present,
                });
            }
            let Some(slot) = &self.slots[i] else {
                continue;
            };

            if !format_allowed_for_slot(i as u8, slot.format) {
                return Err(PrmWriteError::FormatNotAllowedForSlot {
                    slot: i as u8,
                    format: slot.format,
                });
            }
            if slot.width == 0
                || slot.height == 0
                || slot.width > MAX_DIMENSION
                || slot.height > MAX_DIMENSION
            {
                return Err(PrmWriteError::DimensionTooLarge {
                    slot: i as u8,
                    width: slot.width,
                    height: slot.height,
                });
            }

            let expected_levels = match slot.format {
                PrmFormat::Bc5RgUnorm => bc5_level_count(slot.width, slot.height),
                _ => expected_level_count(slot.width, slot.height),
            };
            if expected_levels == 0 {
                return Err(PrmWriteError::EmptyMipChain {
                    slot: i as u8,
                    format: slot.format,
                    width: slot.width,
                    height: slot.height,
                });
            }
            if slot.level_count != expected_levels {
                return Err(PrmWriteError::LevelCountMismatch {
                    slot: i as u8,
                    expected: expected_levels,
                    found: slot.level_count,
                });
            }

            let expected_payload = expected_payload_bytes(
                slot.format,
                slot.width,
                slot.height,
                slot.level_count,
                self.header.layer_count,
            );
            if slot.payload.len() != expected_payload as usize {
                return Err(PrmWriteError::PayloadBytesMismatch {
                    slot: i as u8,
                    expected: expected_payload,
                    found: slot.payload.len(),
                });
            }
        }

        // Recompute total_body_bytes from present slots so writers don't have
        // to keep it in sync manually.
        let mut total_body: u32 = 0;
        for (i, bit) in [
            PrmSlots::DIFFUSE,
            PrmSlots::SPECULAR,
            PrmSlots::NORMAL,
            PrmSlots::EMISSIVE,
        ]
        .iter()
        .enumerate()
        {
            if self.header.slot_mask.contains(*bit) {
                let slot = self.slots[i]
                    .as_ref()
                    .expect("slot presence was validated above");
                let slot_bytes =
                    u32::try_from(slot.payload.len()).map_err(|_| PrmWriteError::BodyTooLarge)?;
                total_body = total_body
                    .checked_add(SLOT_HEADER_SIZE as u32)
                    .and_then(|total| total.checked_add(slot_bytes))
                    .ok_or(PrmWriteError::BodyTooLarge)?;
            }
        }

        let mut buf = Vec::with_capacity(HEADER_SIZE + total_body as usize);

        // -- header --
        buf.extend_from_slice(b"PRM\x02");
        buf.push(self.header.stage_version);
        buf.push(self.header.slot_mask.bits());
        buf.push(0); // reserved
        buf.extend_from_slice(&self.header.bundle_hash);
        buf.extend_from_slice(&total_body.to_le_bytes());
        buf.extend_from_slice(&self.header.layer_count.to_le_bytes());
        debug_assert_eq!(buf.len(), HEADER_SIZE);

        // -- per-slot --
        for (i, bit) in [
            PrmSlots::DIFFUSE,
            PrmSlots::SPECULAR,
            PrmSlots::NORMAL,
            PrmSlots::EMISSIVE,
        ]
        .iter()
        .enumerate()
        {
            if !self.header.slot_mask.contains(*bit) {
                continue;
            }
            let slot = self.slots[i]
                .as_ref()
                .expect("slot presence was validated above");
            buf.push(slot.format as u8);
            buf.push(0); // reserved
            buf.extend_from_slice(&slot.width.to_le_bytes());
            buf.extend_from_slice(&slot.height.to_le_bytes());
            buf.push(slot.level_count);
            buf.push(0); // reserved
            let payload_bytes = slot.payload.len() as u32;
            buf.extend_from_slice(&payload_bytes.to_le_bytes());
            buf.extend_from_slice(&slot.payload);
        }

        Ok(buf)
    }

    /// Parse a `.prm` byte slice. The header is validated first; if it fails,
    /// every slot result is `Err(NotPresent)` (caller should consult the
    /// header error). Otherwise each slot is parsed independently — a
    /// truncated tail slot returns `Err(Truncated)` without invalidating
    /// earlier slots, which matters because the renderer wants to fall back
    /// to placeholders per-slot rather than discard the whole bundle.
    ///
    /// Slot positions in the returned array follow wire order: 0 diffuse,
    /// 1 specular, 2 normal, 3 emissive. Absent slots are `Err(NotPresent)`.
    pub fn from_bytes_partial(
        data: &[u8],
    ) -> (
        Result<PrmHeader, PrmReadError>,
        [Result<PrmSlot, PrmReadError>; 4],
    ) {
        let header = match parse_header(data) {
            Ok(h) => h,
            Err(e) => {
                return (
                    Err(e),
                    [
                        Err(PrmReadError::NotPresent),
                        Err(PrmReadError::NotPresent),
                        Err(PrmReadError::NotPresent),
                        Err(PrmReadError::NotPresent),
                    ],
                );
            }
        };

        // Walk body, advancing `cursor` through each present slot.
        let body = &data[HEADER_SIZE..];
        let mut cursor: usize = 0;
        let mut slot_results: [Result<PrmSlot, PrmReadError>; 4] = [
            Err(PrmReadError::NotPresent),
            Err(PrmReadError::NotPresent),
            Err(PrmReadError::NotPresent),
            Err(PrmReadError::NotPresent),
        ];

        // Track expected total for the cross-check at the end. We only run
        // that check if every present slot parsed successfully; otherwise the
        // per-slot error already carries the actionable information.
        let mut expected_total: u32 = 0;
        let mut all_present_ok = true;

        for (i, bit) in [
            PrmSlots::DIFFUSE,
            PrmSlots::SPECULAR,
            PrmSlots::NORMAL,
            PrmSlots::EMISSIVE,
        ]
        .iter()
        .enumerate()
        {
            if !header.slot_mask.contains(*bit) {
                continue;
            }
            let (result, consumed) = parse_slot(body, cursor, i as u8, header.layer_count);
            match &result {
                Ok(slot) => {
                    expected_total = expected_total
                        .saturating_add(SLOT_HEADER_SIZE as u32)
                        .saturating_add(slot.payload.len() as u32);
                }
                Err(_) => {
                    all_present_ok = false;
                }
            }
            slot_results[i] = result;
            cursor = cursor.saturating_add(consumed);
        }

        // Two-way check: (1) recomputed body size from parsed slots must equal
        // `total_body_bytes`; (2) actual buffer length must also match — catches
        // writers that padded or truncated without adjusting the header field.
        let header_result = if all_present_ok && expected_total != header.total_body_bytes {
            Err(PrmReadError::TotalBodyBytesMismatch {
                expected: expected_total,
                found: header.total_body_bytes,
            })
        } else if all_present_ok && (body.len() as u32) != header.total_body_bytes {
            Err(PrmReadError::BodySizeMismatch {
                expected: header.total_body_bytes,
                found: body.len() as u32,
            })
        } else {
            Ok(header)
        };

        (header_result, slot_results)
    }
}

/// Parse the 45-byte header. The whole file is rejected on any header error.
fn parse_header(data: &[u8]) -> Result<PrmHeader, PrmReadError> {
    if data.len() < HEADER_SIZE {
        return Err(PrmReadError::Truncated);
    }

    let mut magic = [0u8; 4];
    magic.copy_from_slice(&data[0..4]);
    if &magic[0..3] != b"PRM" {
        return Err(PrmReadError::BadMagic { found: magic });
    }
    if magic[3] != 0x02 {
        return Err(PrmReadError::UnsupportedVersion { version: magic[3] });
    }

    let stage_version = data[4];
    if stage_version != STAGE_VERSION {
        return Err(PrmReadError::StageVersionMismatch {
            expected: STAGE_VERSION,
            found: stage_version,
        });
    }

    let raw_mask = data[5];
    // PrmSlots::from_bits returns None if bits 4–7 are set; we also
    // reject `0` because a `.prm` with no slots is meaningless.
    let slot_mask = match PrmSlots::from_bits(raw_mask) {
        Some(m) if !m.is_empty() => m,
        _ => return Err(PrmReadError::ReservedSlotBitsSet { mask: raw_mask }),
    };

    // data[6] is reserved; not validated to leave room for future extension.

    let mut bundle_hash = [0u8; 32];
    bundle_hash.copy_from_slice(&data[7..39]);

    let total_body_bytes = u32::from_le_bytes([data[39], data[40], data[41], data[42]]);
    let layer_count = u16::from_le_bytes([data[43], data[44]]);
    if layer_count == 0 {
        return Err(PrmReadError::InvalidLayerCount { layer_count });
    }
    // Parsing is deliberately not capped at the portable writer limit. This
    // keeps inspection and future device-specific consumers possible; upload
    // paths must validate against their actual device before allocation.

    Ok(PrmHeader {
        stage_version,
        slot_mask,
        bundle_hash,
        total_body_bytes,
        layer_count,
    })
}

/// Parse one slot starting at `body[offset..]`. Returns the parsed slot (or
/// per-slot error) and the number of bytes consumed; consumed bytes advance
/// the cursor even on error when the header was valid, so subsequent slots
/// remain addressable.
fn parse_slot(
    body: &[u8],
    offset: usize,
    slot_index: u8,
    layer_count: u16,
) -> (Result<PrmSlot, PrmReadError>, usize) {
    if offset.saturating_add(SLOT_HEADER_SIZE) > body.len() {
        return (
            Err(PrmReadError::Truncated),
            body.len().saturating_sub(offset),
        );
    }

    let tag = body[offset];
    let format = match PrmFormat::from_tag(tag) {
        Some(f) => f,
        None => {
            // Unknown format tag: we can't compute payload_bytes without a
            // known bytes-per-pixel, so consume the rest of the body to
            // prevent cascading parse errors on subsequent slots.
            return (
                Err(PrmReadError::UnsupportedFormatTag {
                    slot: slot_index,
                    tag,
                }),
                body.len().saturating_sub(offset),
            );
        }
    };
    // body[offset+1] reserved
    let width = u16::from_le_bytes([body[offset + 2], body[offset + 3]]);
    let height = u16::from_le_bytes([body[offset + 4], body[offset + 5]]);
    let level_count = body[offset + 6];
    // body[offset+7] reserved
    let payload_bytes = u32::from_le_bytes([
        body[offset + 8],
        body[offset + 9],
        body[offset + 10],
        body[offset + 11],
    ]);

    if !format_allowed_for_slot(slot_index, format) {
        let consumed = SLOT_HEADER_SIZE.saturating_add(payload_bytes as usize);
        let consumed = consumed.min(body.len().saturating_sub(offset));
        return (
            Err(PrmReadError::FormatNotAllowedForSlot {
                slot: slot_index,
                format,
            }),
            consumed,
        );
    }

    // Dimension sanity bound. Zero dimensions are rejected because a zero-size payload is always malformed.
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        let consumed = SLOT_HEADER_SIZE.saturating_add(payload_bytes as usize);
        let consumed = consumed.min(body.len().saturating_sub(offset));
        return (
            Err(PrmReadError::DimensionTooLarge {
                slot: slot_index,
                width,
                height,
            }),
            consumed,
        );
    }

    // BC5 chains are truncated to levels with both dims ≥ 4; every other
    // format uses the full floor(log2(max))+1 chain.
    let expected_levels = match format {
        PrmFormat::Bc5RgUnorm => bc5_level_count(width, height),
        _ => expected_level_count(width, height),
    };
    if expected_levels == 0 {
        let consumed = SLOT_HEADER_SIZE.saturating_add(payload_bytes as usize);
        let consumed = consumed.min(body.len().saturating_sub(offset));
        return (
            Err(PrmReadError::EmptyMipChain {
                slot: slot_index,
                format,
                width,
                height,
            }),
            consumed,
        );
    }
    if level_count != expected_levels {
        let consumed = SLOT_HEADER_SIZE.saturating_add(payload_bytes as usize);
        let consumed = consumed.min(body.len().saturating_sub(offset));
        return (
            Err(PrmReadError::LevelCountMismatch {
                slot: slot_index,
                expected: expected_levels,
                found: level_count,
            }),
            consumed,
        );
    }

    let expected_payload = expected_payload_bytes(format, width, height, level_count, layer_count);
    if payload_bytes != expected_payload {
        let consumed = SLOT_HEADER_SIZE.saturating_add(payload_bytes as usize);
        let consumed = consumed.min(body.len().saturating_sub(offset));
        return (
            Err(PrmReadError::PayloadBytesMismatch {
                slot: slot_index,
                expected: expected_payload,
                found: payload_bytes,
            }),
            consumed,
        );
    }

    let payload_start = offset + SLOT_HEADER_SIZE;
    let payload_end = payload_start + payload_bytes as usize;
    if payload_end > body.len() {
        // Payload itself is truncated; consume the rest of the buffer to keep
        // the cursor monotonic but signal Truncated.
        return (
            Err(PrmReadError::Truncated),
            body.len().saturating_sub(offset),
        );
    }

    let payload = body[payload_start..payload_end].to_vec();
    let slot = PrmSlot {
        format,
        width,
        height,
        level_count,
        payload,
    };
    (Ok(slot), SLOT_HEADER_SIZE + payload_bytes as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prm_test_fixtures::{
        SINGLE_LAYER_DIFFUSE_PAYLOAD, SINGLE_LAYER_NORMAL_PAYLOAD, SINGLE_LAYER_SPECULAR_PAYLOAD,
    };

    /// Build a fully-populated `PrmFile` with four slots at modest sizes.
    fn make_four_slot_file() -> PrmFile {
        // Pick dimensions whose mip math is easy to reason about. The normal
        // slot uses the legacy Rgba8Unorm format here to exercise reader
        // parsing of pre-BC5 files — it is not what prl-build now emits for
        // normals (see the BC5 baker tests for current output).
        let diffuse = make_slot(PrmFormat::Rgba8UnormSrgb, 4, 4);
        let specular = make_slot(PrmFormat::R8Unorm, 2, 2);
        let normal = make_slot(PrmFormat::Rgba8Unorm, 8, 8);
        let emissive = make_slot(PrmFormat::Rgba8UnormSrgb, 2, 2);
        PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE
                    | PrmSlots::SPECULAR
                    | PrmSlots::NORMAL
                    | PrmSlots::EMISSIVE,
                bundle_hash: [0xAB; 32],
                total_body_bytes: 0, // recomputed by to_bytes
                layer_count: 1,
            },
            slots: [Some(diffuse), Some(specular), Some(normal), Some(emissive)],
        }
    }

    fn make_slot(format: PrmFormat, width: u16, height: u16) -> PrmSlot {
        let level_count = expected_level_count(width, height);
        fill_slot(format, width, height, level_count)
    }

    /// BC5-aware fixture: uses the truncated `bc5_level_count` chain and sizes
    /// the payload to match the block-based `expected_payload_bytes`.
    fn make_bc5_slot(width: u16, height: u16) -> PrmSlot {
        let level_count = bc5_level_count(width, height);
        fill_slot(PrmFormat::Bc5RgUnorm, width, height, level_count)
    }

    fn fill_slot(format: PrmFormat, width: u16, height: u16, level_count: u8) -> PrmSlot {
        let payload_bytes = expected_payload_bytes(format, width, height, level_count, 1) as usize;
        let mut payload = Vec::with_capacity(payload_bytes);
        // Fill with a recognisable pattern keyed on the byte index so
        // accidental swaps between slots show up in equality asserts.
        for i in 0..payload_bytes {
            payload.push((i as u8).wrapping_mul(7));
        }
        PrmSlot {
            format,
            width,
            height,
            level_count,
            payload,
        }
    }

    fn make_layered_slot(
        format: PrmFormat,
        width: u16,
        height: u16,
        level_count: u8,
        layer_count: u16,
    ) -> PrmSlot {
        let bytes_per_layer =
            expected_payload_bytes(format, width, height, level_count, 1) as usize;
        let mut payload = Vec::with_capacity(bytes_per_layer * usize::from(layer_count));
        for layer in 0..layer_count {
            payload.extend(
                (0..bytes_per_layer)
                    .map(|index| (index as u8).wrapping_add((layer as u8).wrapping_mul(31))),
            );
        }
        PrmSlot {
            format,
            width,
            height,
            level_count,
            payload,
        }
    }

    fn make_one_slot_file(slot_index: usize, slot: PrmSlot, layer_count: u16) -> PrmFile {
        let slot_mask = match slot_index {
            0 => PrmSlots::DIFFUSE,
            1 => PrmSlots::SPECULAR,
            2 => PrmSlots::NORMAL,
            3 => PrmSlots::EMISSIVE,
            _ => panic!("invalid material slot index {slot_index}"),
        };
        let mut slots = [None, None, None, None];
        slots[slot_index] = Some(slot);
        PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask,
                bundle_hash: [slot_index as u8; 32],
                total_body_bytes: 0,
                layer_count,
            },
            slots,
        }
    }

    #[test]
    fn stage_version_is_5() {
        assert_eq!(STAGE_VERSION, 5);
    }

    #[test]
    fn header_layout_writes_layer_count_after_total_body_bytes() {
        let slot = make_layered_slot(PrmFormat::Rgba8UnormSrgb, 1, 1, 1, 2);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE,
                bundle_hash: [0x7A; 32],
                total_body_bytes: 0,
                layer_count: 2,
            },
            slots: [Some(slot.clone()), None, None, None],
        };

        let bytes = file.to_bytes().expect("layered fixture should serialize");
        let expected_body = SLOT_HEADER_SIZE as u32 + slot.payload.len() as u32;
        assert_eq!(HEADER_SIZE, 45);
        assert_eq!(&bytes[0..4], b"PRM\x02");
        assert_eq!(bytes[6], 0, "the existing reserved byte stays at offset 6");
        assert_eq!(&bytes[39..43], &expected_body.to_le_bytes());
        assert_eq!(&bytes[43..45], &2u16.to_le_bytes());
    }

    #[test]
    fn single_layer_world_bundle_preserves_legacy_slot_payload_bytes() {
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL,
                bundle_hash: [0xD2; 32],
                total_body_bytes: 0,
                layer_count: 1,
            },
            slots: [
                Some(PrmSlot {
                    format: PrmFormat::Rgba8UnormSrgb,
                    width: 2,
                    height: 1,
                    level_count: 2,
                    payload: vec![
                        0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B,
                    ],
                }),
                Some(PrmSlot {
                    format: PrmFormat::R8Unorm,
                    width: 2,
                    height: 1,
                    level_count: 2,
                    payload: vec![0x20, 0x21, 0x22],
                }),
                Some(PrmSlot {
                    format: PrmFormat::Bc5RgUnorm,
                    width: 4,
                    height: 4,
                    level_count: 1,
                    payload: vec![
                        0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B,
                        0x3C, 0x3D, 0x3E, 0x3F,
                    ],
                }),
                None,
            ],
        };

        let bytes = file.to_bytes().expect("single-layer bundle serializes");
        assert_eq!(&bytes[0..4], b"PRM\x02");
        assert_eq!(bytes[4], 5, "golden exercises the v5 header");
        assert_eq!(&bytes[43..45], &1u16.to_le_bytes());

        // Strip the file header before comparing the committed legacy payload
        // bytes. Offsets are fixed by this deliberately small three-slot
        // fixture: each preceding slot occupies its 12-byte slot header plus
        // its byte-literal payload. Do not derive the expected regions from
        // `to_bytes` or `slot_levels`; those are the behavior under test.
        let body = &bytes[HEADER_SIZE..];
        assert_eq!(&body[12..24], SINGLE_LAYER_DIFFUSE_PAYLOAD);
        assert_eq!(&body[36..39], SINGLE_LAYER_SPECULAR_PAYLOAD);
        assert_eq!(&body[51..67], SINGLE_LAYER_NORMAL_PAYLOAD);

        // D2/single-layer upload remains a GPU/review gate: a headless unit
        // test cannot observe a TextureView's dimension.
    }

    #[test]
    fn round_trip_four_slots() {
        let file = make_four_slot_file();
        let bytes = file.to_bytes().expect("valid fixture should serialize");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("header parse should succeed");

        assert_eq!(header.stage_version, STAGE_VERSION);
        assert_eq!(
            header.slot_mask,
            PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL | PrmSlots::EMISSIVE
        );
        assert_eq!(header.bundle_hash, [0xAB; 32]);

        for (i, expected) in file.slots.iter().enumerate() {
            let got = slots[i].as_ref().expect("slot should parse");
            let expected = expected.as_ref().unwrap();
            assert_eq!(got, expected, "slot {i} mismatch");
        }
    }

    #[test]
    fn multi_layer_slot_round_trips_layer_major_payload() {
        let layer_count = 3;
        let level_count = expected_level_count(4, 2);
        let diffuse = make_layered_slot(PrmFormat::Rgba8UnormSrgb, 4, 2, level_count, layer_count);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE,
                bundle_hash: [0x3C; 32],
                total_body_bytes: 0,
                layer_count,
            },
            slots: [Some(diffuse.clone()), None, None, None],
        };

        let bytes = file.to_bytes().expect("layered fixture should serialize");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("layered header should parse");
        let parsed = slots[0].as_ref().expect("layered diffuse should parse");

        assert_eq!(header.layer_count, layer_count);
        assert_eq!(parsed.level_count, level_count);
        assert_eq!(parsed.payload, diffuse.payload);
    }

    /// Surface-depth wire-tag pin. The four pre-existing tags must keep their
    /// numbers or every `.prm` on disk reinterprets its slots, and the new
    /// two-channel surface map must be tag 4. `from_tag` and the `repr(u8)`
    /// discriminant are checked together because `to_bytes` writes the
    /// discriminant while the reader goes through `from_tag`.
    #[test]
    fn format_tags_are_stable_and_rg8_is_tag_four() {
        for (tag, format) in [
            (0u8, PrmFormat::Rgba8UnormSrgb),
            (1, PrmFormat::Rgba8Unorm),
            (2, PrmFormat::R8Unorm),
            (3, PrmFormat::Bc5RgUnorm),
            (4, PrmFormat::Rg8Unorm),
        ] {
            assert_eq!(PrmFormat::from_tag(tag), Some(format), "tag {tag}");
            assert_eq!(format as u8, tag, "discriminant for {format:?}");
        }
        assert_eq!(PrmFormat::from_tag(5), None);
    }

    /// The specular slot's two-channel surface-map form must survive a full
    /// write → read cycle with its format, dimensions, level count, and every
    /// payload byte intact, and must land as wire tag 4 in the slot header.
    #[test]
    fn rg8_specular_slot_round_trips() {
        let diffuse = make_slot(PrmFormat::Rgba8UnormSrgb, 8, 8);
        let specular = make_slot(PrmFormat::Rg8Unorm, 8, 8);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE | PrmSlots::SPECULAR,
                bundle_hash: [0x5C; 32],
                total_body_bytes: 0,
                layer_count: 1,
            },
            slots: [Some(diffuse.clone()), Some(specular.clone()), None, None],
        };

        let bytes = file.to_bytes().expect("Rg8Unorm specular must serialize");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("header parses");
        assert_eq!(header.slot_mask, PrmSlots::DIFFUSE | PrmSlots::SPECULAR);
        assert_eq!(slots[0].as_ref().expect("diffuse parses"), &diffuse);
        let parsed = slots[1].as_ref().expect("Rg8Unorm specular parses");
        assert_eq!(parsed, &specular);
        assert_eq!(parsed.format, PrmFormat::Rg8Unorm);
        // Two bytes per texel across the whole chain.
        assert_eq!(
            parsed.payload.len() as u32,
            expected_payload_bytes(PrmFormat::Rg8Unorm, 8, 8, parsed.level_count, 1),
        );

        // The diffuse slot header precedes the specular one; the specular
        // slot's format_tag byte must be 4 on the wire.
        let diffuse_block = SLOT_HEADER_SIZE + diffuse.payload.len();
        assert_eq!(bytes[HEADER_SIZE + diffuse_block], 4);
    }

    /// Widening slot 1 is additive only: `Rg8Unorm` is legal there and
    /// nowhere else, `Rgba8Unorm` joins it there without leaving the normal
    /// slot or reaching the colour slots, and `R8Unorm` stays legal there so
    /// every pre-surface-depth sidecar keeps parsing.
    #[test]
    fn surface_map_formats_are_legal_only_on_the_specular_slot() {
        assert!(format_allowed_for_slot(1, PrmFormat::Rg8Unorm));
        assert!(format_allowed_for_slot(1, PrmFormat::R8Unorm));
        assert!(format_allowed_for_slot(1, PrmFormat::Rgba8Unorm));
        assert!(format_allowed_for_slot(2, PrmFormat::Rgba8Unorm));
        for slot_index in [0u8, 3] {
            assert!(
                !format_allowed_for_slot(slot_index, PrmFormat::Rgba8Unorm),
                "Rgba8Unorm must not be accepted on slot {slot_index}"
            );
        }
        for slot_index in [0u8, 2, 3] {
            assert!(
                !format_allowed_for_slot(slot_index, PrmFormat::Rg8Unorm),
                "Rg8Unorm must not be accepted on slot {slot_index}"
            );
        }
    }

    /// A `.prm` written before the surface-map format existed — single-channel
    /// `R8Unorm` specular, tag 2 — must still parse byte-for-byte unchanged.
    /// This is the compatibility promise the whole additive design rests on.
    #[test]
    fn pre_surface_depth_r8_specular_file_still_parses() {
        let diffuse = make_slot(PrmFormat::Rgba8UnormSrgb, 4, 4);
        let specular = make_slot(PrmFormat::R8Unorm, 4, 4);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE | PrmSlots::SPECULAR,
                bundle_hash: [0x11; 32],
                total_body_bytes: 0,
                layer_count: 1,
            },
            slots: [Some(diffuse.clone()), Some(specular.clone()), None, None],
        };
        let bytes = file.to_bytes().expect("legacy fixture serializes");
        // Wire tag 2 on the specular slot, untouched by the widening.
        let diffuse_block = SLOT_HEADER_SIZE + diffuse.payload.len();
        assert_eq!(bytes[HEADER_SIZE + diffuse_block], 2);
        assert_eq!(bytes[4], STAGE_VERSION);

        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        assert_eq!(
            header.expect("legacy header parses").stage_version,
            STAGE_VERSION
        );
        assert_eq!(
            slots[1].as_ref().expect("legacy specular parses"),
            &specular
        );
    }

    #[test]
    fn existing_three_slot_file_parses_with_absent_emissive() {
        let diffuse = make_slot(PrmFormat::Rgba8UnormSrgb, 4, 4);
        let specular = make_slot(PrmFormat::R8Unorm, 2, 2);
        let normal = make_slot(PrmFormat::Rgba8Unorm, 8, 8);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL,
                bundle_hash: [0x3A; 32],
                total_body_bytes: 0,
                layer_count: 1,
            },
            slots: [Some(diffuse), Some(specular), Some(normal), None],
        };
        let bytes = file.to_bytes().expect("three-slot fixture serializes");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        assert_eq!(
            header.expect("three-slot header parses").slot_mask,
            PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL,
        );
        assert!(matches!(slots[3], Err(PrmReadError::NotPresent)));
    }

    /// Per-slot fallback isolation regression guard: truncating the specular
    /// slot must surface `Truncated` for that slot only, leaving the diffuse
    /// slot (parsed earlier) intact. The normal slot (which followed the
    /// corrupted specular slot) will also fail with `Truncated`, but the
    /// load-bearing assertion here is that the diffuse slot survives.
    #[test]
    fn specular_truncation_isolated() {
        let file = make_four_slot_file();
        let mut bytes = file.to_bytes().expect("valid fixture should serialize");

        // Locate the specular slot in the body. After the header, slot order
        // is diffuse → specular → normal. Diffuse is the first slot, so its
        // payload runs through SLOT_HEADER_SIZE + diffuse_payload_bytes after
        // the file header.
        let diffuse_payload = file.slots[0].as_ref().unwrap().payload.len();
        let specular_start = HEADER_SIZE + SLOT_HEADER_SIZE + diffuse_payload;

        // Chop bytes off mid-specular-payload to force a per-slot truncation
        // without disturbing the diffuse slot.
        let specular_payload_len = file.slots[1].as_ref().unwrap().payload.len();
        // Cut 1 byte into the specular payload so it ends mid-payload.
        let truncate_at = specular_start + SLOT_HEADER_SIZE + (specular_payload_len / 2).max(1);
        bytes.truncate(truncate_at);

        let (header_result, slots) = PrmFile::from_bytes_partial(&bytes);
        // The header itself parsed fine; the total-body cross-check will
        // disagree, but that's a header-result quibble — we don't assert on
        // it here. What matters is per-slot isolation.
        let _ = header_result;

        assert!(slots[0].is_ok(), "diffuse should still parse cleanly");
        assert!(
            matches!(slots[1], Err(PrmReadError::Truncated)),
            "specular should report Truncated, got {:?}",
            slots[1]
        );
        // The normal slot follows the (now-truncated) specular slot, so it
        // can't be located either; that's expected.
        assert!(
            slots[2].is_err(),
            "normal cannot be located after corruption"
        );
    }

    #[test]
    fn slot_mask_zero_is_rejected() {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"PRM\x02");
        bytes[4] = STAGE_VERSION;
        bytes[5] = 0; // slot_mask == 0
        bytes[43..45].copy_from_slice(&1u16.to_le_bytes());
        // bundle_hash and total_body_bytes stay zero.
        let (header_result, _) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(
                header_result,
                Err(PrmReadError::ReservedSlotBitsSet { mask: 0 })
            ),
            "expected ReservedSlotBitsSet {{ mask: 0 }}, got {header_result:?}"
        );
    }

    #[test]
    fn emissive_slot_bit_is_accepted() {
        let emissive = make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::EMISSIVE,
                bundle_hash: [0xE0; 32],
                total_body_bytes: 0,
                layer_count: 1,
            },
            slots: [None, None, None, Some(emissive.clone())],
        };
        let bytes = file.to_bytes().expect("emissive-only fixture serializes");
        let (header_result, slots) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(header_result, Ok(ref header) if header.slot_mask == PrmSlots::EMISSIVE),
            "emissive-only header must parse, got {header_result:?}"
        );
        assert_eq!(slots[3].as_ref().expect("emissive parses"), &emissive);
    }

    #[test]
    fn high_reserved_slot_bits_are_rejected() {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"PRM\x02");
        bytes[4] = STAGE_VERSION;
        bytes[5] = 0b0001_0000;
        bytes[43..45].copy_from_slice(&1u16.to_le_bytes());
        let (header_result, _) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(
                header_result,
                Err(PrmReadError::ReservedSlotBitsSet { mask: 0b0001_0000 })
            ),
            "bits 4–7 must stay reserved, got {header_result:?}"
        );
    }

    #[test]
    fn bad_magic_is_rejected() {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"NOPE");
        let (header_result, slots) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(header_result, Err(PrmReadError::BadMagic { found }) if found == *b"NOPE"),
            "expected BadMagic, got {header_result:?}"
        );
        // Slots fall back to NotPresent when the header fails outright.
        for s in &slots {
            assert!(matches!(s, Err(PrmReadError::NotPresent)));
        }
    }

    #[test]
    fn pre_layer_count_magic_version_is_rejected_before_stage_guard() {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[0..3].copy_from_slice(b"PRM");
        bytes[3] = 0x01; // pre-layer-count magic version byte
        bytes[4] = 2; // old stage version; the magic check must win first.
        bytes[5] = PrmSlots::DIFFUSE.bits();
        bytes[43..45].copy_from_slice(&1u16.to_le_bytes());
        let (header_result, _) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(
                header_result,
                Err(PrmReadError::UnsupportedVersion { version: 0x01 })
            ),
            "expected UnsupportedVersion {{ version: 0x01 }}, got {header_result:?}"
        );
    }

    #[test]
    fn layer_count_zero_is_rejected() {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"PRM\x02");
        bytes[4] = STAGE_VERSION;
        bytes[5] = PrmSlots::DIFFUSE.bits();
        // bytes 43..45 stay zero, which is invalid.

        let (header_result, _) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(
                header_result,
                Err(PrmReadError::InvalidLayerCount { layer_count: 0 })
            ),
            "expected InvalidLayerCount {{ layer_count: 0 }}, got {header_result:?}"
        );
    }

    #[test]
    fn writer_rejects_layer_count_zero() {
        let mut file = make_four_slot_file();
        file.header.layer_count = 0;

        assert!(
            matches!(
                file.to_bytes(),
                Err(PrmWriteError::InvalidLayerCount { layer_count: 0 })
            ),
            "writer must not emit a .prm the reader will reject"
        );
    }

    #[test]
    fn writer_accepts_portable_layer_count_boundary() {
        let layer_count = PORTABLE_MAX_TEXTURE_ARRAY_LAYERS as u16;
        let slot = make_layered_slot(PrmFormat::Rgba8UnormSrgb, 1, 1, 1, layer_count);
        let file = make_one_slot_file(0, slot, layer_count);

        assert!(
            file.to_bytes().is_ok(),
            "the portable maximum layer count must remain writable"
        );
    }

    #[test]
    fn writer_rejects_layer_count_above_portable_boundary() {
        let layer_count = PORTABLE_MAX_TEXTURE_ARRAY_LAYERS as u16 + 1;
        let slot = make_layered_slot(PrmFormat::Rgba8UnormSrgb, 1, 1, 1, layer_count);
        let file = make_one_slot_file(0, slot, layer_count);

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::LayerCountExceedsPortableLimit {
                layer_count: 257,
                portable_max: PORTABLE_MAX_TEXTURE_ARRAY_LAYERS,
            })
        ));
    }

    #[test]
    fn reader_remains_permissive_above_portable_writer_boundary() {
        let portable_layers = PORTABLE_MAX_TEXTURE_ARRAY_LAYERS as u16;
        let slot = make_layered_slot(PrmFormat::Rgba8UnormSrgb, 1, 1, 1, portable_layers);
        let file = make_one_slot_file(0, slot, portable_layers);
        let mut bytes = file
            .to_bytes()
            .expect("portable-boundary fixture serializes");

        let future_layers = portable_layers + 1;
        let payload_bytes = u32::from(future_layers) * 4;
        let total_body_bytes = SLOT_HEADER_SIZE as u32 + payload_bytes;
        bytes[39..43].copy_from_slice(&total_body_bytes.to_le_bytes());
        bytes[43..45].copy_from_slice(&future_layers.to_le_bytes());
        bytes[HEADER_SIZE + 8..HEADER_SIZE + 12].copy_from_slice(&payload_bytes.to_le_bytes());
        bytes.extend_from_slice(&[0xF1, 0xF2, 0xF3, 0xFF]);

        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        assert_eq!(
            header
                .expect("structurally valid future file remains inspectable")
                .layer_count,
            future_layers
        );
        assert!(slots[0].is_ok());
    }

    // Regression: slot-mask/data mismatches and malformed layered payloads
    // previously serialized into files rejected by the reader.
    #[test]
    fn writer_rejects_declared_slot_without_payload() {
        let mut file = make_four_slot_file();
        file.slots[0] = None;

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::SlotPresenceMismatch {
                slot: 0,
                declared: true,
                present: false,
            })
        ));
    }

    #[test]
    fn writer_rejects_payload_for_undeclared_slot() {
        let mut file = make_four_slot_file();
        file.header.slot_mask.remove(PrmSlots::EMISSIVE);

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::SlotPresenceMismatch {
                slot: 3,
                declared: false,
                present: true,
            })
        ));
    }

    #[test]
    fn writer_rejects_empty_slot_mask() {
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::empty(),
                bundle_hash: [0; 32],
                total_body_bytes: 0,
                layer_count: 1,
            },
            slots: [None, None, None, None],
        };

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::InvalidSlotMask { mask: 0 })
        ));
    }

    #[test]
    fn writer_rejects_invalid_slot_dimensions() {
        let mut file = make_four_slot_file();
        file.slots[0].as_mut().unwrap().width = 0;

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::DimensionTooLarge {
                slot: 0,
                width: 0,
                height: 4,
            })
        ));
    }

    // Regression: sub-4 BC5 normals produced an empty zero-mip slot that the
    // legacy D2 uploader later indexed as if mip 0 existed.
    #[test]
    fn writer_rejects_zero_mip_bc5_normal_slot() {
        let slot = PrmSlot {
            format: PrmFormat::Bc5RgUnorm,
            width: 2,
            height: 2,
            level_count: 0,
            payload: Vec::new(),
        };
        let file = make_one_slot_file(2, slot, 1);

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::EmptyMipChain {
                slot: 2,
                format: PrmFormat::Bc5RgUnorm,
                width: 2,
                height: 2,
            })
        ));
    }

    #[test]
    fn reader_rejects_zero_mip_bc5_normal_slot() {
        let mut bytes = vec![0u8; HEADER_SIZE + SLOT_HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"PRM\x02");
        bytes[4] = STAGE_VERSION;
        bytes[5] = PrmSlots::NORMAL.bits();
        bytes[39..43].copy_from_slice(&(SLOT_HEADER_SIZE as u32).to_le_bytes());
        bytes[43..45].copy_from_slice(&1u16.to_le_bytes());
        bytes[HEADER_SIZE] = PrmFormat::Bc5RgUnorm as u8;
        bytes[HEADER_SIZE + 2..HEADER_SIZE + 4].copy_from_slice(&2u16.to_le_bytes());
        bytes[HEADER_SIZE + 4..HEADER_SIZE + 6].copy_from_slice(&2u16.to_le_bytes());
        // level_count and payload_bytes remain zero.

        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        assert!(header.is_ok(), "the malformed slot stays isolated");
        assert!(matches!(
            slots[2],
            Err(PrmReadError::EmptyMipChain {
                slot: 2,
                format: PrmFormat::Bc5RgUnorm,
                width: 2,
                height: 2,
            })
        ));
    }

    #[test]
    fn writer_rejects_format_inappropriate_level_count() {
        let mut normal = make_bc5_slot(8, 8);
        normal.level_count = expected_level_count(8, 8);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::NORMAL,
                bundle_hash: [0xB5; 32],
                total_body_bytes: 0,
                layer_count: 1,
            },
            slots: [None, None, Some(normal), None],
        };

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::LevelCountMismatch {
                slot: 2,
                expected: 2,
                found: 4,
            })
        ));
    }

    #[test]
    fn writer_rejects_single_chain_payload_for_multiple_layers() {
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE,
                bundle_hash: [0x42; 32],
                total_body_bytes: 0,
                layer_count: 2,
            },
            slots: [
                Some(make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1)),
                None,
                None,
                None,
            ],
        };

        assert!(matches!(
            file.to_bytes(),
            Err(PrmWriteError::PayloadBytesMismatch {
                slot: 0,
                expected: 8,
                found: 4,
            })
        ));
    }

    // Regression: the writer emitted PRM\x02 with an arbitrary stage byte,
    // producing files rejected by its exact-stage reader.
    #[test]
    fn writer_rejects_stage_version_mismatch() {
        let mut file = make_four_slot_file();
        let mismatched = STAGE_VERSION.wrapping_add(1);
        file.header.stage_version = mismatched;

        assert!(
            matches!(
                file.to_bytes(),
                Err(PrmWriteError::StageVersionMismatch {
                    expected: STAGE_VERSION,
                    found,
                }) if found == mismatched
            ),
            "writer must not emit a .prm its reader will reject"
        );
    }

    #[test]
    fn stage_version_mismatch_is_rejected() {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"PRM\x02");
        bytes[4] = STAGE_VERSION.wrapping_add(1);
        bytes[5] = PrmSlots::DIFFUSE.bits();
        bytes[43..45].copy_from_slice(&1u16.to_le_bytes());
        let (header_result, _) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(
                header_result,
                Err(PrmReadError::StageVersionMismatch { .. })
            ),
            "expected StageVersionMismatch, got {header_result:?}"
        );
    }

    #[test]
    fn cache_filename_for_key_is_lowercase_hex_64_chars() {
        let mut key = [0u8; 32];
        key[0] = 0xAB;
        key[1] = 0xCD;
        key[30] = 0xEF;
        key[31] = 0x0F;
        let s = cache_filename_for_key(&key);
        assert_eq!(s.len(), 64);
        assert!(s.starts_with("abcd"));
        assert!(s.ends_with("ef0f"));
        assert!(
            s.chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "expected lowercase hex only, got {s}"
        );
    }

    #[test]
    fn expected_level_count_matches_floor_log2_plus_one() {
        assert_eq!(expected_level_count(1, 1), 1);
        assert_eq!(expected_level_count(2, 1), 2);
        assert_eq!(expected_level_count(4, 4), 3);
        assert_eq!(expected_level_count(8, 4), 4);
        assert_eq!(expected_level_count(1024, 1024), 11);
    }

    /// `bc5_level_count` truncates the chain at the last level whose width AND
    /// height are both ≥ 4 (BC5 needs 4×4 block alignment). Sub-4 levels drop.
    #[test]
    fn bc5_level_count_drops_sub_four_levels() {
        assert_eq!(bc5_level_count(8, 8), 2); // 8×8, 4×4
        assert_eq!(bc5_level_count(4, 4), 1); // 4×4 only; 2×2 drops
        assert_eq!(bc5_level_count(16, 16), 3); // 16×16, 8×8, 4×4
        assert_eq!(bc5_level_count(8, 4), 1); // next level 4×2 has h < 4
        assert_eq!(bc5_level_count(256, 256), 7); // down to 4×4
    }

    /// `expected_payload_bytes` for BC5 sums ceil(w/4)*ceil(h/4) blocks * 16 per
    /// level over the truncated chain.
    #[test]
    fn expected_payload_bytes_bc5_is_block_based() {
        // 8×8, level_count 2: l0 ceil(8/4)*ceil(8/4)=4 blocks, l1
        // ceil(4/4)^2=1 block → 5 blocks * 16 = 80 bytes.
        assert_eq!(
            expected_payload_bytes(PrmFormat::Bc5RgUnorm, 8, 8, 2, 1),
            80
        );
        // 16×16, level_count 3: l0 4*4=16, l1 2*2=4, l2 1*1=1 → 21 blocks * 16
        // = 336 bytes.
        assert_eq!(
            expected_payload_bytes(PrmFormat::Bc5RgUnorm, 16, 16, 3, 1),
            336
        );
        // 4×4, level_count 1: 1 block * 16 = 16 bytes.
        assert_eq!(
            expected_payload_bytes(PrmFormat::Bc5RgUnorm, 4, 4, 1, 1),
            16
        );
        assert_eq!(
            expected_payload_bytes(PrmFormat::Bc5RgUnorm, 8, 8, 2, 3),
            240
        );
    }

    /// A BC5 normal slot with a truncated chain and block-sized payload must
    /// round-trip through `to_bytes` / `from_bytes_partial` unchanged.
    #[test]
    fn bc5_normal_slot_round_trips() {
        let normal = make_bc5_slot(8, 8);
        let file = PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::NORMAL,
                bundle_hash: [0x5C; 32],
                total_body_bytes: 0, // recomputed by to_bytes
                layer_count: 1,
            },
            slots: [None, None, Some(normal.clone()), None],
        };

        let bytes = file.to_bytes().expect("valid BC5 fixture should serialize");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("header parse should succeed");

        assert_eq!(header.slot_mask, PrmSlots::NORMAL);
        let got = slots[2].as_ref().expect("normal slot should parse");
        assert_eq!(got, &normal, "BC5 normal slot should round-trip equal");
        assert_eq!(got.format, PrmFormat::Bc5RgUnorm);
        assert_eq!(got.level_count, 2, "8×8 BC5 truncates to 2 levels");
    }

    #[test]
    fn writer_and_reader_accept_each_slot_format_contract() {
        let accepted = [
            (0, make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1)),
            (1, make_slot(PrmFormat::R8Unorm, 1, 1)),
            // The specular slot's two-channel surface-map form (R specular,
            // G inverted height). Additive: the R8Unorm row above stays accepted.
            (1, make_slot(PrmFormat::Rg8Unorm, 1, 1)),
            // The four-channel form a `_p` or `_t` sibling bakes (B smoothness,
            // A tint). Additive too.
            (1, make_slot(PrmFormat::Rgba8Unorm, 1, 1)),
            // Legacy linear RGBA normals remain readable and writable.
            (2, make_slot(PrmFormat::Rgba8Unorm, 1, 1)),
            (2, make_bc5_slot(4, 4)),
            (3, make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1)),
        ];

        for (slot_index, slot) in accepted {
            let expected_format = slot.format;
            let file = make_one_slot_file(slot_index, slot, 1);
            let bytes = file
                .to_bytes()
                .unwrap_or_else(|error| panic!("slot {slot_index} should serialize: {error}"));
            let (header, slots) = PrmFile::from_bytes_partial(&bytes);
            assert!(header.is_ok());
            assert_eq!(
                slots[slot_index]
                    .as_ref()
                    .unwrap_or_else(|error| panic!("slot {slot_index} should parse: {error}"))
                    .format,
                expected_format
            );
        }
    }

    #[test]
    fn writer_rejects_semantically_incompatible_formats_for_each_slot() {
        let rejected = [
            (0, make_slot(PrmFormat::R8Unorm, 1, 1)),
            (0, make_bc5_slot(4, 4)),
            (0, make_slot(PrmFormat::Rg8Unorm, 1, 1)),
            (1, make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1)),
            (1, make_bc5_slot(4, 4)),
            (2, make_slot(PrmFormat::R8Unorm, 1, 1)),
            (2, make_slot(PrmFormat::Rg8Unorm, 1, 1)),
            (3, make_slot(PrmFormat::R8Unorm, 1, 1)),
            (3, make_bc5_slot(4, 4)),
            (3, make_slot(PrmFormat::Rg8Unorm, 1, 1)),
        ];

        for (slot_index, slot) in rejected {
            let format = slot.format;
            let file = make_one_slot_file(slot_index, slot, 1);
            assert!(
                matches!(
                    file.to_bytes(),
                    Err(PrmWriteError::FormatNotAllowedForSlot { slot, format: found })
                        if usize::from(slot) == slot_index && found == format
                ),
                "writer must reject {format:?} on slot {slot_index}"
            );
        }
    }

    // Regression: hand-authored bytes bypassed writer-side material semantics
    // and reached runtime with a format incompatible with the bound slot.
    #[test]
    fn reader_rejects_semantically_incompatible_formats_for_each_slot() {
        let canonical = [
            (
                0,
                make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1),
                PrmFormat::R8Unorm,
            ),
            (
                1,
                make_slot(PrmFormat::R8Unorm, 1, 1),
                PrmFormat::Rgba8UnormSrgb,
            ),
            (
                2,
                make_slot(PrmFormat::Rgba8Unorm, 1, 1),
                PrmFormat::R8Unorm,
            ),
            (
                2,
                make_slot(PrmFormat::Rgba8Unorm, 1, 1),
                PrmFormat::Rg8Unorm,
            ),
            (
                3,
                make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1),
                PrmFormat::R8Unorm,
            ),
            (
                0,
                make_slot(PrmFormat::Rgba8UnormSrgb, 1, 1),
                PrmFormat::Rg8Unorm,
            ),
        ];

        for (slot_index, valid_slot, invalid_format) in canonical {
            let mut bytes = make_one_slot_file(slot_index, valid_slot, 1)
                .to_bytes()
                .expect("canonical fixture serializes");
            bytes[HEADER_SIZE] = invalid_format as u8;

            let (header, slots) = PrmFile::from_bytes_partial(&bytes);
            assert!(header.is_ok(), "the malformed slot stays isolated");
            assert!(
                matches!(
                    &slots[slot_index],
                    Err(PrmReadError::FormatNotAllowedForSlot { slot, format })
                        if usize::from(*slot) == slot_index && *format == invalid_format
                ),
                "reader must reject {invalid_format:?} on slot {slot_index}, got {:?}",
                slots[slot_index]
            );
        }
    }

    /// Mutating `total_body_bytes` in the header (slot-sum vs. declared mismatch)
    /// must return `TotalBodyBytesMismatch`.
    #[test]
    fn mutated_total_body_bytes_header_field_is_rejected() {
        let file = make_four_slot_file();
        let mut bytes = file.to_bytes().expect("valid fixture should serialize");

        // `total_body_bytes` is a little-endian u32 at header bytes 39..43.
        let original = u32::from_le_bytes([bytes[39], bytes[40], bytes[41], bytes[42]]);
        let mutated = original.wrapping_add(7);
        bytes[39..43].copy_from_slice(&mutated.to_le_bytes());

        let (header_result, _) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(
                header_result,
                Err(PrmReadError::TotalBodyBytesMismatch { .. })
            ),
            "expected TotalBodyBytesMismatch, got {header_result:?}"
        );
    }

    /// Appending stray bytes beyond what the header declares must return
    /// `BodySizeMismatch` (actual buffer length != declared total_body_bytes).
    #[test]
    fn stray_trailing_bytes_produce_body_size_mismatch() {
        let file = make_four_slot_file();
        let mut bytes = file.to_bytes().expect("valid fixture should serialize");

        // Append 16 stray bytes — the header still declares the original size.
        bytes.extend_from_slice(&[0xFFu8; 16]);

        let (header_result, _) = PrmFile::from_bytes_partial(&bytes);
        assert!(
            matches!(header_result, Err(PrmReadError::BodySizeMismatch { .. })),
            "expected BodySizeMismatch, got {header_result:?}"
        );
    }

    /// A hand-crafted header with `slot_mask = DIFFUSE` and an empty body (no
    /// slot bytes at all) must fail. The implementation returns `BodySizeMismatch`
    /// at the header layer because `total_body_bytes` is declared non-zero but
    /// the buffer contains no body bytes at all.
    #[test]
    fn empty_body_with_diffuse_slot_fails_body_size_mismatch() {
        // Build just a header claiming one diffuse slot with a non-zero
        // total_body_bytes (matching what a real diffuse slot would require),
        // but supply no body bytes at all.
        let diffuse_slot = make_slot(PrmFormat::Rgba8UnormSrgb, 4, 4);
        let declared_body = SLOT_HEADER_SIZE as u32 + diffuse_slot.payload.len() as u32;

        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"PRM\x02");
        bytes[4] = STAGE_VERSION;
        bytes[5] = PrmSlots::DIFFUSE.bits();
        // bundle_hash stays zero.
        bytes[39..43].copy_from_slice(&declared_body.to_le_bytes());
        bytes[43..45].copy_from_slice(&1u16.to_le_bytes());
        // No body bytes appended — total length is exactly HEADER_SIZE.

        let (header_result, slots) = PrmFile::from_bytes_partial(&bytes);
        // The implementation may either fail at the header layer (BodySizeMismatch)
        // or at the slot layer (Truncated). Both are acceptable contracts; what
        // matters is that the parse does not succeed.
        let header_ok = header_result.is_ok();
        let diffuse_ok = slots[0].is_ok();
        assert!(
            !header_ok || !diffuse_ok,
            "empty body with declared diffuse slot must not fully succeed; \
             header={header_result:?} diffuse={:?}",
            slots[0]
        );
    }
}
