// Renderer world-texture install: the main-thread load, and the one
// bind-group path it shares with the upload thread's textures part.
// See: context/lib/boot_sequence.md §2–§3 · context/lib/resource_management.md

use super::renderer_types::FullRenderer;
use super::*;
use crate::render::GpuDevice;

impl Renderer {
    /// Builds one load's material bind groups from baked `.prm` mip sidecars
    /// and stages them for the next `install_level_geometry`, which takes
    /// them into the level set it publishes.
    /// `texture_materials` must be parallel to `texture_names`: each texture's
    /// prefix material and baked glow strength (id 60). Entries beyond its
    /// length fall back to [`TextureMaterial::DEFAULT`], which glows nothing.
    /// Caller drives the order: `install_textures` runs before
    /// `install_level_geometry` because the uploaded diffuse dimensions feed
    /// `normalize_world_uvs`.
    /// See: context/lib/boot_sequence.md §3 (Level Install Order) · context/lib/build_pipeline.md
    pub fn install_textures(
        &mut self,
        texture_names: &[String],
        texture_cache_keys: &TextureCacheKeysSection,
        prm_cache_root: &Path,
        texture_materials: &[TextureMaterial],
    ) {
        let install_started = std::time::Instant::now();
        let surface_depth = self.surface_depth;
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let _installation = queue.installation();
        let queue = queue.raw();
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        // Staged for the next build, whose set takes them.
        let _claim = postretro_memory::scope(
            postretro_memory::Family::Materials,
            full.install_lifetime(false),
        );

        let (loaded, load_timing) = load_textures(
            device,
            queue,
            texture_names,
            texture_cache_keys,
            prm_cache_root,
            texture_materials,
        );
        bind_loaded_textures(
            device,
            queue,
            full,
            surface_depth,
            loaded,
            &load_timing,
            texture_materials,
            install_started.elapsed(),
        );
    }
}

/// What world and model materials bind from the renderer: the material
/// layout, the renderer's add-only sampler maps (read, never written) and the
/// Surface Depth tier the uniforms pack at. The oracle reads it off the live
/// renderer; an off-main build off its dispatch snapshot.
pub(in crate::render) struct MaterialBindContext<'a> {
    pub(in crate::render) texture_bgl: &'a wgpu::BindGroupLayout,
    pub(in crate::render) renderer_samplers: &'a SamplerMaps,
    pub(in crate::render) surface_depth: postretro_render_cpu::surface_depth::SurfaceDepthTier,
}

impl FullRenderer {
    pub(in crate::render) fn material_bind(
        &self,
        surface_depth: postretro_render_cpu::surface_depth::SurfaceDepthTier,
    ) -> MaterialBindContext<'_> {
        MaterialBindContext {
            texture_bgl: &self.texture_bind_group_layout,
            renderer_samplers: &self.samplers,
            surface_depth,
        }
    }
}

/// Stages `loaded` as the next level's materials, logging the install.
/// `before_bind_groups` is the install time already spent, for the log line.
#[allow(clippy::too_many_arguments)]
fn bind_loaded_textures(
    device: &GpuDevice,
    queue: &wgpu::Queue,
    full: &mut FullRenderer,
    surface_depth: postretro_render_cpu::surface_depth::SurfaceDepthTier,
    loaded: Vec<LoadedTexture>,
    load_timing: &TextureLoadTiming,
    texture_materials: &[TextureMaterial],
    before_bind_groups: std::time::Duration,
) {
    let bind_groups_started = std::time::Instant::now();
    let total = || before_bind_groups + bind_groups_started.elapsed();
    let textures = build_level_textures(
        device,
        queue,
        &full.material_bind(surface_depth),
        loaded,
        texture_materials,
    );
    full.pending_textures = Some(textures);
    log_texture_install_timing(load_timing, bind_groups_started.elapsed(), total());
}

/// One load's world materials over `loaded`: one sampler per new mip count,
/// one bind group per texture, or the placeholder slot when the level has
/// none. Every distinct `mip_count` needs a sampler with matching
/// `lod_max_clamp`; the renderer's add-only map serves the ones it holds (the
/// `1` entry seeded in `Renderer::new` covers placeholders), and the rest are
/// created into the materials' own map, which merges into the renderer's
/// when their set publishes. Shared by the main-thread install and the
/// upload thread's textures part.
pub(in crate::render) fn build_level_textures(
    device: &GpuDevice,
    queue: &dyn crate::render::queue_writes::QueueWrites,
    bind: &MaterialBindContext<'_>,
    loaded: Vec<LoadedTexture>,
    texture_materials: &[TextureMaterial],
) -> LevelTextures {
    let mut samplers = SamplerMaps::default();
    let mut gpu_textures: Vec<GpuMaterial> = Vec::with_capacity(loaded.len());
    for (idx, tex) in loaded.iter().enumerate() {
        let aniso_sampler = samplers.aniso(bind.renderer_samplers, device, tex.mip_count);
        let material = texture_materials
            .get(idx)
            .copied()
            .unwrap_or(TextureMaterial::DEFAULT);
        let binding = build_material_bind_group(
            device,
            bind.texture_bgl,
            tex,
            &aniso_sampler,
            material,
            bind.surface_depth,
            &format!("Material {idx}"),
        );
        gpu_textures.push(binding.into());
    }

    if gpu_textures.is_empty() {
        // No textures referenced by the level — keep the placeholder slot
        // so the world pipeline still has a bind group bound.
        let mut textures = placeholder_level_textures(device, queue, bind);
        textures.stored_texture_materials = texture_materials.to_vec();
        log::info!("[Renderer] Textures installed: 1 (placeholder fallback)");
        return textures;
    }

    log::info!("[Renderer] Textures installed: {}", gpu_textures.len());
    LevelTextures {
        loaded_textures: loaded,
        gpu_textures,
        surface_depth: bind.surface_depth,
        stored_texture_materials: texture_materials.to_vec(),
        samplers,
    }
}

/// One placeholder material slot, for a level that references no texture or
/// a geometry install with no staged or kept materials.
pub(in crate::render) fn placeholder_level_textures(
    device: &GpuDevice,
    queue: &dyn crate::render::queue_writes::QueueWrites,
    bind: &MaterialBindContext<'_>,
) -> LevelTextures {
    let placeholder = placeholder_loaded_texture(device, queue);
    let aniso_sampler = bind
        .renderer_samplers
        .aniso
        .get(&1)
        .expect("mip_count 1 aniso sampler is seeded at Renderer::new");
    let binding = build_material_bind_group(
        device,
        bind.texture_bgl,
        &placeholder,
        aniso_sampler,
        TextureMaterial::DEFAULT,
        bind.surface_depth,
        "Placeholder Material",
    );
    LevelTextures {
        loaded_textures: vec![placeholder],
        gpu_textures: vec![binding.into()],
        surface_depth: bind.surface_depth,
        stored_texture_materials: Vec::new(),
        samplers: SamplerMaps::default(),
    }
}

/// Log-only phase split of the `texture_upload` stage, in the renderer's own
/// line because it never sees app-side timing types (same shape as
/// `[Renderer] Geometry install timing:`). `bind_groups` covers the sampler pool
/// and one material bind group per texture, after the files are read, parsed
/// and uploaded; `other` is the remainder of `total`.
fn log_texture_install_timing(
    load: &TextureLoadTiming,
    bind_groups: std::time::Duration,
    total: std::time::Duration,
) {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let other = total.saturating_sub(load.read + load.parse + load.create_write + bind_groups);
    log::info!(
        "[Renderer] Texture install timing: total={:.1}ms, read={:.1}ms, parse={:.1}ms, \
         create_write={:.1}ms, bind_groups={:.1}ms, other={:.1}ms \
         ({} sidecar read(s), {:.1} MiB)",
        ms(total),
        ms(load.read),
        ms(load.parse),
        ms(load.create_write),
        ms(bind_groups),
        ms(other),
        load.files_read,
        load.bytes_read as f64 / (1024.0 * 1024.0),
    );
}

#[cfg(test)]
#[path = "renderer_textures_tests.rs"]
pub(super) mod tests;
