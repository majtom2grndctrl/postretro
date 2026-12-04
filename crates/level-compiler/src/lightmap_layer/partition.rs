// Per-light partition payload: the sparse texel record and its cache codec.
// See: context/lib/build_pipeline.md §Build Cache

#[cfg(test)]
use crate::lightmap_bake::light_texel_contribution_and_visibility_with;
#[cfg(test)]
use crate::map_data::MapLight;
#[cfg(test)]
use crate::texel_footprint::TexelSite;

/// One analytically reached atlas texel from a single light.
///
/// The target atlas layer is stored once in [`LightmapLayer`]. Presence records
/// the analytic-coverage predicate, including fully occluded and NaN samples;
/// absence means the light had no direct term. The unshadowed contribution and
/// direction are reconstructed from the prepared atlas when the partition is
/// folded, leaving only the raw visibility in the cache payload.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LayerTexel {
    /// Within-layer linear atlas texel index (`y * atlas_width + x`). The atlas
    /// layer is carried by `LightmapLayer.target_layer`, so this index is NOT a
    /// global index across layers.
    pub idx: u32,
    /// Raw per-light visibility at this analytically covered texel, filtered
    /// over the receiver footprint unless `--no-penumbra-floor`.
    pub raw_visibility: f32,
}

/// One texel's sparse record: `visibility` runs only where `light` has a
/// direct term at `site`, and its raw value is the record. The chart walk
/// records every texel through here, so the sparse-writer tests pin the
/// production step.
#[cfg(test)]
pub(super) fn bake_sparse_layer_texel(
    idx: u32,
    light: &MapLight,
    site: &TexelSite,
    visibility: impl FnOnce() -> f32,
) -> Option<LayerTexel> {
    let (_, _, raw_visibility) =
        light_texel_contribution_and_visibility_with(light, site.world_p, site.normal, visibility);
    raw_visibility.map(|raw_visibility| LayerTexel {
        idx,
        raw_visibility,
    })
}

/// One atlas location covered by a light before visibility is sampled.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CoveredChartTexel {
    pub idx: u32,
    pub layer: u32,
}

// Pins the fixed codec stride: `to_bytes`/`from_bytes` cast the blob directly
// via bytemuck; any field change that shifts the stride breaks the on-disk format.
const _: () = assert!(std::mem::size_of::<LayerTexel>() == 8);

/// Whether a raw visibility record is visible: above zero, or NaN, which
/// the fold reads as visible (`NaN <= 0` is false). A record at or below
/// zero adds nothing to the fold and admits no shadowmask owner.
pub(crate) fn record_is_visible(raw_visibility: f32) -> bool {
    raw_visibility > 0.0 || raw_visibility.is_nan()
}

/// One light's contribution across the shared atlas.
///
/// Sparse over analytic light reach for exactly one atlas array layer.
#[derive(Debug, Clone, PartialEq)]
pub struct LightmapLayer {
    pub atlas_width: u32,
    pub atlas_height: u32,
    /// Shared atlas array layer count. Every partition in this build bakes
    /// against the same atlas layout.
    pub layer_count: u32,
    /// Atlas array layer shared by every texel record in this partition.
    pub target_layer: u32,
    /// Analytically reached texels in strictly increasing within-layer order.
    pub texels: Vec<LayerTexel>,
}

/// Fixed-layout header preceding the texel block in a layer blob: atlas
/// dimensions, the array layer count, target layer, and texel count, five
/// native-endian `u32`s (20 bytes).
pub(super) const LAYER_HEADER_BYTES: usize = 5 * std::mem::size_of::<u32>();

impl LightmapLayer {
    /// Whether no record on the layer is visible ([`record_is_visible`]):
    /// folding or filling such a partition changes no byte, so the fused
    /// walk skips both.
    pub(crate) fn holds_no_visible_record(&self) -> bool {
        !self
            .texels
            .iter()
            .any(|texel| record_is_visible(texel.raw_visibility))
    }

    /// Serialize to a fixed-layout native-endian byte blob for the cache.
    ///
    /// A 20-byte header (`atlas_width`, `atlas_height`, `layer_count`,
    /// `target_layer`, texel `count`, native `u32`s) followed by the
    /// `[LayerTexel]` block copied
    /// verbatim via `bytemuck::cast_slice`. The blob is compiler-internal and
    /// dev-local (never shipped, never read across architectures, matching the
    /// layer cache), so native-endian is fine and lets the body be a bulk memory
    /// copy instead of a per-field encode.
    pub fn to_bytes(&self) -> Vec<u8> {
        let texel_bytes = bytemuck::cast_slice::<LayerTexel, u8>(&self.texels);
        let mut out = Vec::with_capacity(LAYER_HEADER_BYTES + texel_bytes.len());
        out.extend_from_slice(&self.atlas_width.to_ne_bytes());
        out.extend_from_slice(&self.atlas_height.to_ne_bytes());
        out.extend_from_slice(&self.layer_count.to_ne_bytes());
        out.extend_from_slice(&self.target_layer.to_ne_bytes());
        out.extend_from_slice(&(self.texels.len() as u32).to_ne_bytes());
        out.extend_from_slice(texel_bytes);
        out
    }

    /// Deserialize a layer blob. A decode failure (truncated or format-skewed
    /// payload that still passed the `StageCache` length/hash check) returns
    /// `None` so the caller treats it as a miss and re-bakes. The cache's own
    /// length/hash validation catches bit-rot; this catches format skew.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < LAYER_HEADER_BYTES {
            log::warn!("[Compiler] corrupt lightmap layer (truncated header), re-baking");
            return None;
        }
        // Header is 5 native-endian u32s; the slice lengths are fixed above, so
        // the `try_into`s cannot fail.
        let atlas_width = u32::from_ne_bytes(bytes[0..4].try_into().unwrap());
        let atlas_height = u32::from_ne_bytes(bytes[4..8].try_into().unwrap());
        let layer_count = u32::from_ne_bytes(bytes[8..12].try_into().unwrap());
        let target_layer = u32::from_ne_bytes(bytes[12..16].try_into().unwrap());
        let count = u32::from_ne_bytes(bytes[16..20].try_into().unwrap()) as usize;

        let payload = &bytes[LAYER_HEADER_BYTES..];
        // A count that overflows means the blob is malformed; the codec's contract
        // is "malformed blob → cache miss → re-bake, never panic."
        let Some(expected) = count.checked_mul(std::mem::size_of::<LayerTexel>()) else {
            log::warn!("[Compiler] corrupt lightmap layer (count {count} overflows), re-baking");
            return None;
        };
        if payload.len() != expected {
            log::warn!(
                "[Compiler] corrupt lightmap layer (body {} bytes, expected {}), re-baking",
                payload.len(),
                expected
            );
            return None;
        }

        // `pod_collect_to_vec` bulk-copies the payload into an aligned
        // `Vec<LayerTexel>`, tolerating the source `&[u8]`'s arbitrary
        // alignment — a borrowed `cast_slice::<u8, LayerTexel>` would panic on
        // a misaligned slice. Single memcpy — no per-field deserialization.
        let texels = bytemuck::pod_collect_to_vec::<u8, LayerTexel>(payload);

        Some(Self {
            atlas_width,
            atlas_height,
            layer_count,
            target_layer,
            texels,
        })
    }
}
