// The pre-encode composited lightmap atlas: the byte-identity seam between the oracle and the layer compositor.
// See: context/lib/build_pipeline.md §Build Cache

use glam::Vec3;

/// The pre-encode (pre-BC6H) lightmap atlas: the full per-texel `(irradiance,
/// direction, coverage)` buffers exactly as the per-texel bake leaves them after
/// edge dilation, before any irradiance/direction byte encoding.
///
/// This is the **byte-identity comparison seam** for the incremental-bake cache:
/// both the monolithic oracle ([`super::reference::bake_monolithic_atlas`], the
/// uncached, unlayered walk over the shared texel sampler) and the per-light
/// layer compositor ([`crate::lightmap_layer::composite_layers`]) yield a
/// `CompositedAtlas`, and the cache's exactness gate asserts the two are equal
/// here — before the lossy BC6H encode. Equality at this seam means the warm
/// composite reproduces the cold bake bit-for-bit.
#[derive(Debug, Clone, PartialEq)]
pub struct CompositedAtlas {
    /// RGBA f32, 4 floats per texel (alpha is always 1.0 on covered texels).
    /// Layer-major: layer 0's texels, then layer 1's, and so on.
    pub irradiance: Vec<f32>,
    /// One dominant-direction unit vector per texel. Layer-major.
    pub direction: Vec<Vec3>,
    /// Per-texel coverage flag (logical OR across contributing charts/layers).
    /// Layer-major.
    pub coverage: Vec<bool>,
    /// Per texel: inside a transposed chart's placed padded rect. Dilation
    /// and the direction reduction walk such a texel's neighbours in the
    /// chart's own order, so a transposed chart's floats sum exactly as they
    /// would untransposed. Layer-major.
    pub transposed: Vec<bool>,
    pub atlas_width: u32,
    pub atlas_height: u32,
    /// Number of atlas array layers. The three buffers above are sized
    /// `layer_count × atlas_width × atlas_height`; a texel at layer `l`, `(x, y)`
    /// lives at `l × (atlas_width × atlas_height) + y × atlas_width + x`.
    pub layer_count: u32,
}

/// Total texel count for a `layer_count`-layer atlas of `atlas_w × atlas_h`.
///
/// Promotes each dimension to `usize` before multiplying: multi-layer atlases
/// can exceed u32 texels, so a u32 product could under-size their buffers.
pub(super) fn composited_atlas_texel_count(atlas_w: u32, atlas_h: u32, layer_count: u32) -> usize {
    atlas_w as usize * atlas_h as usize * layer_count as usize
}

impl CompositedAtlas {
    /// Allocate a zero-initialized atlas sized for
    /// `layer_count × atlas_w × atlas_h` texels. Matches the monolithic bake's
    /// initial state: irradiance `0.0`, direction `Vec3::Y`, coverage `false`.
    pub fn zeroed(atlas_w: u32, atlas_h: u32, layer_count: u32) -> Self {
        let texels = composited_atlas_texel_count(atlas_w, atlas_h, layer_count);
        Self {
            irradiance: vec![0f32; texels * 4],
            direction: vec![Vec3::Y; texels],
            coverage: vec![false; texels],
            transposed: vec![false; texels],
            atlas_width: atlas_w,
            atlas_height: atlas_h,
            layer_count,
        }
    }
}
