// Material sampler and bind-group helpers.
// See: context/lib/resource_management.md

use super::*;
use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice};
use postretro_render_cpu::material_plan::{MaterialUniformPlan, mip_lod_max_clamp};
use postretro_render_cpu::surface_depth::{CutoutHoles, SurfaceDepthTier};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MipSamplerFiltering {
    mag_filter: wgpu::FilterMode,
    min_filter: wgpu::FilterMode,
    mipmap_filter: wgpu::MipmapFilterMode,
    anisotropy_clamp: u16,
}

const ANISO_MIP_SAMPLER_FILTERING: MipSamplerFiltering = MipSamplerFiltering {
    mag_filter: wgpu::FilterMode::Linear,
    min_filter: wgpu::FilterMode::Linear,
    mipmap_filter: wgpu::MipmapFilterMode::Linear,
    anisotropy_clamp: POST_RETRO_ANISO_CLAMP,
};

const CHARACTER_MODEL_MIP_SAMPLER_FILTERING: MipSamplerFiltering = MipSamplerFiltering {
    mag_filter: wgpu::FilterMode::Nearest,
    min_filter: wgpu::FilterMode::Linear,
    mipmap_filter: wgpu::MipmapFilterMode::Linear,
    anisotropy_clamp: 1,
};

/// Create the Post Retro filtering pool's sampler: fully Linear min/mag/mip
/// with `anisotropy_clamp = POST_RETRO_ANISO_CLAMP`, with a per-mip-count LOD
/// clamp. wgpu validates that aniso > 1 requires all three filters to be
/// Linear. One sampler per distinct mip count is kept in
/// the renderer's add-only `SamplerMaps::aniso` so world and mover materials bind the
/// clamp that matches their uploaded mip chain. Bound at material binding 5.
pub(crate) fn create_mip_aniso_sampler(device: &GpuDevice, mip_count: u32) -> wgpu::Sampler {
    create_mip_sampler(
        device,
        mip_count,
        "Mip Texture Aniso Sampler",
        ANISO_MIP_SAMPLER_FILTERING,
    )
}

/// Create a character-model sampler with crisp texels when magnified and
/// linearly filtered mip levels when minified. Anisotropy is disabled because
/// wgpu requires all filter modes to be Linear when it is enabled.
pub(crate) fn create_mip_character_model_sampler(
    device: &GpuDevice,
    mip_count: u32,
) -> wgpu::Sampler {
    create_mip_sampler(
        device,
        mip_count,
        "Mip Character Model Sampler",
        CHARACTER_MODEL_MIP_SAMPLER_FILTERING,
    )
}

fn create_mip_sampler(
    device: &GpuDevice,
    mip_count: u32,
    label: &'static str,
    filtering: MipSamplerFiltering,
) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: filtering.mag_filter,
        min_filter: filtering.min_filter,
        mipmap_filter: filtering.mipmap_filter,
        lod_min_clamp: 0.0,
        lod_max_clamp: mip_lod_max_clamp(mip_count),
        anisotropy_clamp: filtering.anisotropy_clamp,
        ..Default::default()
    })
}

/// Bytes per texel of a loaded specular slot that is a Surface Depth surface
/// map, or `None` for a single-channel slot.
///
/// The level compiler bakes two surface maps, both with stored height in G:
/// `Rg8Unorm` for `_h.png` alone, and `Rgba8Unorm` when `_p.png` or `_t.png`
/// widens the slot (G holds the stored mid-gray plane without `_h`, an empty
/// band). The single-channel slot and the 1×1 placeholder expand to
/// `(r, 0, 0, 1)` in WGSL, and under the signed encoding `.g == 0` reads as
/// MAXIMUM RAISE, not flat, so only a format named here may set has-depth or
/// report relief. This is the one definition both decisions read.
pub(crate) fn specular_surface_map_bytes_per_texel(format: wgpu::TextureFormat) -> Option<usize> {
    use postretro_render_cpu::surface_depth::{
        SURFACE_MAP_RG_BYTES_PER_TEXEL, SURFACE_MAP_RGBA_BYTES_PER_TEXEL,
    };
    match format {
        wgpu::TextureFormat::Rg8Unorm => Some(SURFACE_MAP_RG_BYTES_PER_TEXEL),
        wgpu::TextureFormat::Rgba8Unorm => Some(SURFACE_MAP_RGBA_BYTES_PER_TEXEL),
        _ => None,
    }
}

/// Whether a loaded specular slot carries Surface Depth's height channel: any
/// two- or four-channel slot. The shader never marches without it.
pub(crate) fn specular_slot_is_surface_map(format: wgpu::TextureFormat) -> bool {
    specular_surface_map_bytes_per_texel(format).is_some()
}

/// One material's uniform plan from the facts of its loaded specular slot:
/// its format (has-depth), its uploaded mip count (the base-mip clamp) and its
/// measured relief. [`build_material_bind_group`] plans every material here.
/// The carve is the texture's, not the prefix's: a translucent pane has its
/// own, and a cutout has no distance fade.
pub(crate) fn material_uniform_plan(
    material: TextureMaterial,
    specular_format: wgpu::TextureFormat,
    specular_mip_count: u32,
    surface_relief: postretro_render_cpu::surface_depth::SurfaceReliefLevels,
) -> MaterialUniformPlan {
    MaterialUniformPlan {
        surface_depth: material.surface_depth(),
        ..MaterialUniformPlan::new(
            material.material,
            material.emissive_strength,
            specular_slot_is_surface_map(specular_format),
            specular_mip_count,
            surface_relief,
        )
    }
}

/// One material's group-1 bind group together with the uniform buffer behind
/// its binding 3, and the GPU-free plan that produced that buffer's contents.
///
/// The handle is retained because the player's Surface Depth switch is applied
/// by REWRITING these buffers (`Renderer::set_surface_depth`), never by
/// rebuilding bind groups — gameplay must not allocate
/// (`resource_management.md` §8.2) — and never by growing the 128-byte group-0
/// `Uniforms` ABI.
///
/// Ownership is unchanged: the renderer owns the buffer, it lives in the
/// level's `gpu_textures` vector, and it dies with the level. No reference
/// counting, nothing to release by hand.
pub(crate) struct MaterialBinding {
    pub(crate) bind_group: wgpu::BindGroup,
    pub(crate) uniform_buffer: GpuBuffer,
    pub(crate) uniform_plan: MaterialUniformPlan,
    /// `uniform_plan`'s [`MaterialUniformPlan::can_march`], which resolves a
    /// whole uniform and does not change with the player's level. Passes ask it
    /// per bucket per frame.
    pub(crate) can_march: bool,
    /// The Surface Depth tier the uniform was packed at (tests).
    #[cfg(test)]
    pub(crate) built_at: SurfaceDepthTier,
}

pub(crate) fn build_material_bind_group(
    device: &GpuDevice,
    texture_bind_group_layout: &wgpu::BindGroupLayout,
    loaded: &LoadedTexture,
    material_sampler: &wgpu::Sampler,
    material: TextureMaterial,
    surface_depth: SurfaceDepthTier,
    label_prefix: &str,
) -> MaterialBinding {
    // Surface Depth's has-depth flag is decided HERE, from what actually
    // loaded, not from the material prefix: only a two- or four-channel
    // specular slot is a surface map. A prefix that wants depth but whose
    // `.prm` has no `_h.png`, `_p.png` or `_t.png` sibling binds the
    // single-channel specular (or the 1x1 black placeholder) and must skip the
    // march entirely: the placeholder's all-zero G would read as maximum
    // raise. A four-channel slot without `_h` stores the plane in G, so its
    // band is empty and it packs flat. The base mip is clamped to the slot's
    // own uploaded chain so the shader's `textureLoad` level can never go out
    // of range.
    //
    // Both facts are recorded in the retained plan rather than folded away, so
    // a later quality rewrite re-derives from the same loaded truth.
    let uniform_plan = MaterialUniformPlan {
        // Only a cutout's low alpha is a hole; glass keeps low alpha too.
        cutout_holes: if material.cutout {
            loaded.cutout_holes
        } else {
            CutoutHoles::NONE
        },
        ..material_uniform_plan(
            material,
            loaded.specular_texture.format(),
            loaded.specular_texture.mip_level_count(),
            // Measured at load from the bytes uploaded to that slot, every mip.
            loaded.surface_relief,
        )
    };
    if uniform_plan.specular_is_surface_map {
        // Report what the uniform packs, not a re-derivation of it: a flat
        // prefix, an empty band or the switch at `Off` packs no band at all.
        let packed = uniform_plan.surface_depth_uniform(surface_depth);
        if packed.has_depth {
            let raw = uniform_plan.surface_relief.at(packed.base_mip);
            log::debug!(
                "[Loader] {label_prefix} surface depth band: peak {:+.4}, trough {:+.4} \
                 (raw {:+.4} / {:+.4} at mip {}, {} levels per direction)",
                packed.relief.peak_raise,
                packed.relief.trough,
                raw.peak_raise,
                raw.trough,
                packed.base_mip,
                packed.depth.quantize_levels,
            );
        } else {
            log::debug!("[Loader] {label_prefix} surface depth: flat");
        }
    }
    build_material_bind_group_with_plan(
        device,
        texture_bind_group_layout,
        loaded,
        material_sampler,
        uniform_plan,
        surface_depth,
        label_prefix,
    )
}

/// [`build_material_bind_group`] over a uniform plan the caller decided: a
/// skinned model's ([`postretro_render_cpu::material_plan::model_material_uniform_plan`]),
/// which never reads the slot's surface map.
pub(crate) fn build_material_bind_group_with_plan(
    device: &GpuDevice,
    texture_bind_group_layout: &wgpu::BindGroupLayout,
    loaded: &LoadedTexture,
    material_sampler: &wgpu::Sampler,
    uniform_plan: MaterialUniformPlan,
    surface_depth: SurfaceDepthTier,
    label_prefix: &str,
) -> MaterialBinding {
    let uniform_bytes = uniform_plan.uniform_bytes(surface_depth);
    let uniform_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{label_prefix} Uniform")),
        contents: &uniform_bytes,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(&format!("{label_prefix} Bind Group")),
        layout: texture_bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&loaded.diffuse_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&loaded.emissive_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&loaded.specular_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&loaded.normal_view),
            },
            // Each draw binds its material-specific sampler at this shared
            // slot: world materials use the Post Retro anisotropic sampler,
            // while skinned models use their nearest-magnification sampler.
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::Sampler(material_sampler),
            },
        ],
    });
    MaterialBinding {
        bind_group,
        uniform_buffer,
        uniform_plan,
        can_march: uniform_plan.can_march(),
        #[cfg(test)]
        built_at: surface_depth,
    }
}

/// [`rewrite_material_surface_depth`] for each of a level's materials.
pub(crate) fn rewrite_level_surface_depth(
    queue: &crate::render::uploads::UploadQueue,
    materials: &[GpuMaterial],
    tier: SurfaceDepthTier,
) {
    for material in materials {
        rewrite_material_surface_depth(
            queue,
            &material.uniform_buffer,
            material.uniform_plan,
            tier,
        );
    }
}

/// Rewrite one material's uniform buffer for a new Surface Depth setting.
///
/// `queue.write_buffer` resolves on the queue timeline ahead of the frames
/// recorded after it, so the change is live on the next presented frame with
/// no level reload, no bind-group rebuild, and no allocation.
pub(crate) fn rewrite_material_surface_depth(
    queue: &crate::render::uploads::UploadQueue,
    uniform_buffer: &wgpu::Buffer,
    uniform_plan: MaterialUniformPlan,
    tier: SurfaceDepthTier,
) {
    queue.write_buffer(uniform_buffer, 0, &uniform_plan.uniform_bytes(tier));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Has-depth comes from the slot's format: the two- and four-channel
    /// surface maps the bake writes, each read at its own stride. No other
    /// format, the sRGB four-channel diffuse format included, opens the gate.
    #[test]
    fn only_two_and_four_channel_surface_maps_set_the_has_depth_flag() {
        for (format, stride) in [
            (wgpu::TextureFormat::Rg8Unorm, 2),
            (wgpu::TextureFormat::Rgba8Unorm, 4),
        ] {
            assert!(specular_slot_is_surface_map(format), "{format:?}");
            assert_eq!(
                specular_surface_map_bytes_per_texel(format),
                Some(stride),
                "{format:?}"
            );
        }
        for other in [
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureFormat::Bc4RUnorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Bc5RgUnorm,
        ] {
            assert!(
                !specular_slot_is_surface_map(other),
                "{other:?} is not a Surface Depth surface map"
            );
            assert_eq!(specular_surface_map_bytes_per_texel(other), None);
        }
    }

    // A `glass` texture with a height map stays flat until the level bakes it
    // translucent; Surface Depth `Off` flattens it again.
    #[test]
    fn glass_height_map_marches_only_on_a_translucent_texture() {
        use postretro_render_cpu::surface_depth::{
            SurfaceDepthQuality, SurfaceRelief, SurfaceReliefLevels,
        };
        use postretro_render_data::material::Material;
        let plan = |translucent, format| {
            material_uniform_plan(
                TextureMaterial {
                    material: Material::Glass,
                    emissive_strength: 0.0,
                    cutout: false,
                    translucent,
                },
                format,
                5,
                SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE),
            )
        };
        let surface_map = wgpu::TextureFormat::Rg8Unorm;
        assert!(!plan(false, surface_map).can_march());
        assert!(!plan(true, wgpu::TextureFormat::R8Unorm).can_march());
        let cracked = plan(true, surface_map);
        assert!(cracked.can_march());
        assert_eq!(cracked.shininess, Material::Glass.shininess());
        assert_eq!(
            cracked.uniform_bytes(SurfaceDepthQuality::Off),
            plan(false, surface_map).uniform_bytes(SurfaceDepthQuality::On)
        );
    }

    #[test]
    fn character_model_sampler_uses_nearest_magnification_and_linear_minification() {
        assert_eq!(
            CHARACTER_MODEL_MIP_SAMPLER_FILTERING,
            MipSamplerFiltering {
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 1,
            }
        );
    }

    #[test]
    fn character_model_sampler_filtering_is_distinct_from_world_anisotropic_filtering() {
        assert_ne!(
            CHARACTER_MODEL_MIP_SAMPLER_FILTERING,
            ANISO_MIP_SAMPLER_FILTERING
        );
    }
}
