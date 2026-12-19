//! Small read-only views of the live pools for passes outside residency.

use super::*;

impl StreamingGpuPools {
    pub(in crate::render::sh_streaming) const fn probe_occlusion_enabled(&self) -> bool {
        self.probe_occlusion_enabled
    }

    pub(in crate::render::sh_streaming) fn depth_moment_view(&self) -> wgpu::TextureView {
        self.depth_moments
            .create_view(&wgpu::TextureViewDescriptor {
                label: Some("Streamed SH Depth Moment Shadow View"),
                dimension: Some(wgpu::TextureViewDimension::D3),
                ..Default::default()
            })
    }
}
