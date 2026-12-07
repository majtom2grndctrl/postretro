// Ghost-only depth target, seeded from scene depth each frame with ghosts:
// the depth each ghost's depth-only draw writes its nearest surface to.
// See: context/lib/rendering_pipeline.md §7.9

use super::pipeline_layout::prepass_attachment_extent;
use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuDevice, GpuTexture};

/// The ghost-only depth attachment, at the scene extent. Recreated with the
/// other scene targets, never per frame. The tracked texture is held beside
/// its view so its ledger row lives as long as the view keeps it.
pub(super) struct GhostDepthTarget {
    _texture: GpuTexture,
    view: wgpu::TextureView,
}

impl GhostDepthTarget {
    pub(super) fn new(device: &GpuDevice, width: u32, height: u32) -> Self {
        // Claimed here, not by the caller: the scene-target rebuild on resize
        // opens no family of its own.
        let _claim = postretro_memory::family(postretro_memory::Family::SceneTargets);
        let texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Ghost Depth Texture"),
            size: prepass_attachment_extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: super::DEPTH_FORMAT,
            // COPY_DST: each frame with ghosts seeds it from scene depth.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            _texture: texture,
        }
    }

    pub(super) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Copy the opaque scene's depth into this target, so every ghost draw
    /// depth-tests against the whole opaque scene. Both targets
    /// are built at one extent, and depth copies cover the whole subresource.
    pub(super) fn seed_from_scene_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_depth: &wgpu::Texture,
    ) {
        let destination = self.view.texture();
        debug_assert_eq!(scene_depth.size(), destination.size());
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: scene_depth,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            wgpu::TexelCopyTextureInfo {
                texture: destination,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            destination.size(),
        );
    }
}

#[cfg(test)]
#[path = "ghost_depth_tests.rs"]
mod tests;
