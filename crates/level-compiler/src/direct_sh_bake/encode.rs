// Emit-side BC6H encode of the direct SH volume (id 35).
// See: context/lib/build_pipeline.md §PRL section IDs

use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F};

use crate::bc6h;

// ---------------------------------------------------------------------------
// Emit-side BC6H encode

/// Byte size of the pre-compression dense RGBA-f32 buffer that
/// [`encode_direct_section_bc6h`] feeds to the BC6H encoder for a section with
/// the given (padded) atlas dimensions: `padded_w · padded_h · 16` bytes (4 f32
/// channels per texel). This is the AC-14 "pre-compression dense" figure, and it
/// is always defined — even on the debug bypass — so the footprint log can report
/// it alongside the post-compression size.
pub fn direct_dense_atlas_byte_size(section: &DirectShVolumeSection) -> usize {
    let (padded_w, padded_h) = bc6h_padded_atlas_dimensions(section.atlas_dimensions);
    section.layer_count as usize * padded_w as usize * padded_h as usize * 16
}

/// Round each atlas axis up to the next multiple of 4 so the BC6H encoder's
/// `≥4 / 4-aligned` rule holds. The LOGICAL atlas geometry (`atlas_dimensions`)
/// is unchanged — only the encoded buffer is padded — mirroring the lightmap
/// atlas builder's power-of-two ≥64 rounding. Empty grids yield `[0, 0]`; the
/// caller short-circuits those.
pub(super) fn bc6h_padded_atlas_dimensions(atlas_dimensions: [u32; 2]) -> (u32, u32) {
    (
        atlas_dimensions[0].div_ceil(4) * 4,
        atlas_dimensions[1].div_ceil(4) * 4,
    )
}

/// Re-encode the lossless `IRRADIANCE_FORMAT_RGBA16F` direct section into the
/// production `IRRADIANCE_FORMAT_BC6H` at-rest section (mirroring
/// `lightmap_bake::CompositedAtlas::encode_section`'s BC6H route).
///
/// The atlas axes (multiples of the tile dimension, 6) are NOT guaranteed
/// 4-aligned, so the encoded buffer is padded up to a multiple of 4 per axis
/// before encoding; the padded fringe carries zeros (decoded but never sampled —
/// the logical tile geometry stays at `atlas_dimensions`). The stored blob is the
/// padded BC6H block payload, carried verbatim in `irradiance_len`.
///
/// When `uncompressed_irradiance` is set (the same debug bypass the lightmap path
/// honors, for A/B + determinism baselines) the RGBA16F section is returned as-is.
/// Empty sections (no probe grid) pass through unchanged — there is nothing to
/// compress. Block rows encode in parallel on `governor`, with the same bytes
/// at any worker count.
pub fn encode_direct_section_bc6h(
    section: &DirectShVolumeSection,
    uncompressed_irradiance: bool,
    governor: &crate::governor::Governor,
) -> DirectShVolumeSection {
    if uncompressed_irradiance || section.grid_dimensions == [0, 0, 0] {
        return section.clone();
    }
    debug_assert_eq!(
        section.irradiance_format, IRRADIANCE_FORMAT_RGBA16F,
        "direct BC6H encode expects the uncompressed RGBA16F section from the bake",
    );

    let aw = section.atlas_dimensions[0];
    let ah = section.atlas_dimensions[1];
    let (padded_w, padded_h) = bc6h_padded_atlas_dimensions(section.atlas_dimensions);
    let source_layer_stride = aw as usize * ah as usize * 8;
    let encoded_layer_len = (padded_w / 4) as usize * (padded_h / 4) as usize * 16;
    let mut bc6h_bytes = Vec::with_capacity(section.layer_count as usize * encoded_layer_len);

    for layer in 0..section.layer_count as usize {
        // Decode one row-major f16×4 RGBA layer into the padded RGBA-f32 buffer
        // the encoder expects (`padded_w · padded_h · 4` floats). The padded
        // fringe stays zero. Source texels are 8 bytes (4 × f16); RGB feeds the
        // encoder, A drops.
        let mut rgba_f32 = vec![0.0f32; padded_w as usize * padded_h as usize * 4];
        let source_layer = layer * source_layer_stride;
        for y in 0..ah {
            for x in 0..aw {
                let src = source_layer + ((y * aw + x) * 8) as usize;
                let dst = ((y * padded_w + x) * 4) as usize;
                for c in 0..4 {
                    let bits = u16::from_le_bytes([
                        section.atlas[src + c * 2],
                        section.atlas[src + c * 2 + 1],
                    ]);
                    rgba_f32[dst + c] = crate::sh_bake::f16_bits_to_f32(bits);
                }
            }
        }
        bc6h_bytes.extend_from_slice(&bc6h::encode_bc6h_rgb_from_f32_rgba_parallel(
            &rgba_f32,
            padded_w,
            padded_h,
            || governor.enter(),
        ));
    }

    DirectShVolumeSection {
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        atlas: bc6h_bytes,
        ..section.clone()
    }
}
