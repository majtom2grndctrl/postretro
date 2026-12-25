//! The shared model cache's key, derived on the load pool: blake3 over the
//! content of every file a model's parse and upload read, plus every
//! install-time parameter that shapes the upload, in a versioned key.
//! See: context/plans/done/level-load-pipeline/index.md (Model cache) · context/lib/resource_management.md §7

use postretro_model::gltf_loader::ModelSources;
use postretro_render_cpu::material_plan::model_materials_shape_surface_depth;
use postretro_render_cpu::surface_depth::{SurfaceDepthQuality, SurfaceDepthTier};
use postretro_render_cpu::texture_prep::ModelSidecars;

use crate::render::ModelContentKey;

/// The key format's version, hashed into every key and stamped on it. Bump
/// it whenever what the key covers, or how the parse and upload turn those
/// inputs into a model (the glTF loader, the material plan, the uniform
/// packing, `Material::Default`), changes: every older entry then misses.
pub(crate) const MODEL_CONTENT_KEY_VERSION: u32 = 4;

/// Every install-time parameter that shapes a model upload beyond its files.
///
/// Today none does, and this says so explicitly rather than by omission:
/// models render at their authored scale with no import scale or pivot
/// (`resource_management.md` §7); model materials bind `Material::Default`,
/// a constant the key version covers; and their uniforms pack flat at every
/// Surface Depth tier, because a model never reads its specular slot's
/// surface map (models never march). The Surface Depth tier enters the key
/// only while the model uniform plan says it shapes those bytes
/// ([`Self::at_tier`]).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ModelInstallParams {
    /// The Surface Depth tier, when it shapes model materials; `None` while
    /// it cannot.
    surface_depth: Option<SurfaceDepthTier>,
    /// The Surface Depth tier a model built under these parameters binds its
    /// materials at: the tier they were derived from. Not hashed: it shapes
    /// the upload only through `surface_depth`, which carries it whenever
    /// it does.
    build_tier: SurfaceDepthTier,
}

/// Equal when the key is: `build_tier` is not hashed, so two parameter sets
/// that differ only there name the same cache entry.
impl PartialEq for ModelInstallParams {
    fn eq(&self, other: &Self) -> bool {
        self.surface_depth == other.surface_depth
    }
}

impl ModelInstallParams {
    /// The parameters a load dispatched at the `surface_depth` tier builds
    /// its models at.
    pub(crate) fn at_tier(surface_depth: SurfaceDepthTier) -> Self {
        Self {
            surface_depth: model_materials_shape_surface_depth().then_some(surface_depth),
            build_tier: surface_depth,
        }
    }

    /// The tier a model built under these parameters binds its materials
    /// at, so a build and the key it is entered under agree.
    pub(crate) fn build_tier(self) -> SurfaceDepthTier {
        self.build_tier
    }

    /// Parameters with an explicit Surface Depth input, whatever the slot
    /// policy says: the key's tests show a parameter change misses.
    #[cfg(test)]
    pub(crate) fn with_surface_depth(surface_depth: Option<SurfaceDepthTier>) -> Self {
        Self {
            surface_depth,
            build_tier: surface_depth.unwrap_or_default(),
        }
    }

    fn hash_into(self, hasher: &mut blake3::Hasher) {
        let quality: u8 = match self.surface_depth.map(|tier| tier.quality) {
            None => 0,
            Some(SurfaceDepthQuality::Off) => 1,
            Some(SurfaceDepthQuality::On) => 2,
        };
        hasher.update(b"params");
        hasher.update(&[quality]);
        if let Some(tier) = self.surface_depth {
            hasher.update(&tier.range.to_le_bytes());
        }
    }
}

/// One model's cache key: [`MODEL_CONTENT_KEY_VERSION`] and a blake3 digest
/// over
///
/// - the glTF document's bytes;
/// - every buffer it references, external `.bin` files and `data:` URIs
///   alike, in buffer-index order, each length-prefixed;
/// - whether the load binds a clip library, then that library's document and
///   every buffer it references, likewise. A static model's named library is
///   neither read nor keyed;
/// - each primitive's material key of the mesh the loader selects, in
///   primitive order: the bundle key over that material's base-color PNG and
///   every sibling beside it, which names the sidecar the material reads (the
///   PNGs shape nothing else), so an added, removed or edited sibling misses;
/// - each distinct material sidecar the upload reads (`<key>.prm`): its key,
///   whether it could be read, and its bytes;
/// - `params`.
///
/// Exactly what the parse and the material prep read, and nothing else: no
/// path enters it. The loader resolves every reference relative to the
/// document and the key covers what each resolves to, so identical content
/// under another handle or directory is the same model. Reads no file: the
/// caller read `sources` and `sidecars` once, and a miss parses and prepares
/// from those same bytes.
pub(crate) fn model_content_key(
    sources: &ModelSources,
    sidecars: &ModelSidecars,
    params: ModelInstallParams,
) -> ModelContentKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro-model-content-key");
    hasher.update(&MODEL_CONTENT_KEY_VERSION.to_le_bytes());
    hasher.update(b"document");
    hasher.update(&sources.document_digest());
    let buffers: Vec<&[u8]> = sources.buffers().collect();
    hasher.update(b"buffers");
    hasher.update(&(buffers.len() as u64).to_le_bytes());
    for buffer in buffers {
        hasher.update(&(buffer.len() as u64).to_le_bytes());
        hasher.update(buffer);
    }
    hasher.update(b"library");
    match sources.library() {
        Some(library) => {
            hasher.update(&[1]);
            hasher.update(&library.document_digest());
            let buffers: Vec<&[u8]> = library.buffers().collect();
            hasher.update(&(buffers.len() as u64).to_le_bytes());
            for buffer in buffers {
                hasher.update(&(buffer.len() as u64).to_le_bytes());
                hasher.update(buffer);
            }
        }
        None => {
            hasher.update(&[0]);
        }
    }
    let material_keys = sources.material_keys();
    hasher.update(b"materials");
    hasher.update(&(material_keys.len() as u64).to_le_bytes());
    for key in material_keys {
        hasher.update(&(key.len() as u64).to_le_bytes());
        hasher.update(key.as_bytes());
    }
    hasher.update(b"sidecars");
    for (key, bytes) in sidecars.contents() {
        hasher.update(&key);
        match bytes {
            Some(bytes) => {
                hasher.update(&[1]);
                hasher.update(&(bytes.len() as u64).to_le_bytes());
                hasher.update(bytes);
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    params.hash_into(&mut hasher);
    ModelContentKey::new(MODEL_CONTENT_KEY_VERSION, *hasher.finalize().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest_of(params: ModelInstallParams) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        params.hash_into(&mut hasher);
        *hasher.finalize().as_bytes()
    }

    // `build_tier` is the tier a build binds at, not a keyed input: two
    // parameter sets that differ only there are equal and hash alike, so they
    // name one cache entry. The build tier itself is the dispatch tier.
    #[test]
    fn install_params_differing_only_in_build_tier_are_equal() {
        let off = ModelInstallParams {
            surface_depth: None,
            build_tier: SurfaceDepthQuality::Off.into(),
        };
        let on = ModelInstallParams {
            surface_depth: None,
            build_tier: SurfaceDepthQuality::On.into(),
        };
        assert_eq!(off, on);
        assert_eq!(digest_of(off), digest_of(on));
        assert_ne!(off.build_tier(), on.build_tier());

        let keyed = ModelInstallParams {
            surface_depth: Some(SurfaceDepthQuality::On.into()),
            build_tier: SurfaceDepthQuality::On.into(),
        };
        assert_ne!(off, keyed, "a keyed input still separates parameter sets");
        assert_ne!(digest_of(off), digest_of(keyed));
    }

    #[test]
    fn install_params_at_tier_build_at_the_dispatch_tier() {
        for quality in [SurfaceDepthQuality::Off, SurfaceDepthQuality::On] {
            let tier = SurfaceDepthTier {
                quality,
                range: 2.0,
            };
            assert_eq!(ModelInstallParams::at_tier(tier).build_tier(), tier);
        }
    }
}
