//! Streamed dense atlas pools: id-34/id-35 allocations, composed direct pools, binding-15 views.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuDevice, GpuTexture};
use postretro_level_format::sh_pool_size::AtlasShape;
use postretro_level_loader::{ShStreamBaseMetadata, ShStreamSourceMetadata};

use super::ShResidencyDrainError;
use super::direct_compose::StreamingDirectViews;
use super::gpu::{AtlasShapeGpu, array_view, texture_bytes, texture_format};
use crate::render::sh_volume::ShVolumeResources;

/// Dense SH base/compose textures share a slot geometry and therefore grow as
/// one family. Sparse compose buffers deliberately live elsewhere: expanding
/// this family must not duplicate ids 27, 41, or 45.
pub(super) struct DenseTextures {
    pub(super) base_format: wgpu::TextureFormat,
    pub(super) direct_format: Option<wgpu::TextureFormat>,
    pub(super) base: GpuTexture,
    pub(super) total: GpuTexture,
    pub(super) base_view: wgpu::TextureView,
    pub(super) total_storage_view: wgpu::TextureView,
    pub(super) total_sampled_view: wgpu::TextureView,
    pub(super) direct_base: Option<GpuTexture>,
    pub(super) direct_base_view: Option<wgpu::TextureView>,
    /// The promotion-free direct atlas the shared group 3 samples.
    pub(super) direct_atlas: Option<ComposedPool>,
    /// The promotion handoff atlas the mesh superset samples.
    pub(super) direct_handoff: Option<ComposedPool>,
    /// Pass A's output on id-45 levels, which Pass B reads.
    pub(super) direct_intermediate: Option<ComposedPool>,
}

impl DenseTextures {
    /// Move the generation's rows to the `retiring` lifetime.
    pub(super) fn retire_rows(&self) {
        let pools = [
            &self.direct_atlas,
            &self.direct_handoff,
            &self.direct_intermediate,
        ];
        for texture in [&self.base, &self.total]
            .into_iter()
            .chain(self.direct_base.as_ref())
            .chain(pools.into_iter().flatten().map(|pool| &pool.texture))
        {
            texture.set_lifetime(postretro_memory::Lifetime::Retiring);
        }
    }

    pub(super) fn new(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        base: &ShStreamBaseMetadata,
        sources: &ShStreamSourceMetadata,
        direct_compose_required: bool,
        shape: AtlasShape,
        sh: &mut ShVolumeResources,
    ) -> Result<Self, ShResidencyDrainError> {
        let formats = DenseFormats::of(base, sources, direct_compose_required)?;
        if formats.direct.is_some() {
            sh.direct.enable_streamed_atlas(queue);
        }
        Ok(Self::create(device, formats, shape))
    }

    /// The textures of one generation at `shape`: what a growth's generation
    /// creates on the upload thread. Infallible: [`DenseFormats::of`] made
    /// every check.
    pub(super) fn create(device: &GpuDevice, formats: DenseFormats, shape: AtlasShape) -> Self {
        let DenseFormats {
            base: base_format,
            direct: direct_format,
            composed,
            intermediate,
        } = formats;
        let extent = shape.extent();
        let base_texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Streamed SH Base Atlas Pool"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: base_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let total_texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Streamed SH Total Atlas Pool"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let base_view = array_view(&base_texture, "Streamed SH Base Atlas View");
        let total_storage_view = array_view(&total_texture, "Streamed SH Total Storage View");
        let total_sampled_view = array_view(&total_texture, "Streamed SH Total Sampled View");

        let (direct_base, direct_base_view) = if let Some(format) = direct_format {
            let texture = device.new_texture(&wgpu::TextureDescriptor {
                label: Some("Streamed Direct SH Base Atlas Pool"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = array_view(&texture, "Streamed Direct SH Base Atlas View");
            (Some(texture), Some(view))
        } else {
            (None, None)
        };
        let (direct_atlas, direct_handoff, direct_intermediate) = if composed {
            let intermediate = intermediate
                .then(|| ComposedPool::new(device, extent, "Streamed Direct SH Intermediate"));
            (
                Some(ComposedPool::new(device, extent, "Streamed Direct SH")),
                Some(ComposedPool::new(
                    device,
                    extent,
                    "Streamed Direct SH Promotion Handoff",
                )),
                intermediate,
            )
        } else {
            (None, None, None)
        };

        Self {
            base_format,
            direct_format,
            base: base_texture,
            total: total_texture,
            base_view,
            total_storage_view,
            total_sampled_view,
            direct_base,
            direct_base_view,
            direct_atlas,
            direct_handoff,
            direct_intermediate,
        }
    }

    /// Every texture of the generation, each array layer of which a new
    /// generation's zeroing covers.
    pub(super) fn textures(&self) -> impl Iterator<Item = (&GpuTexture, wgpu::TextureFormat)> {
        let composed = [
            &self.direct_atlas,
            &self.direct_handoff,
            &self.direct_intermediate,
        ];
        [
            (&self.base, self.base_format),
            (&self.total, wgpu::TextureFormat::Rgba16Float),
        ]
        .into_iter()
        .chain(self.direct_base.iter().zip(self.direct_format))
        .chain(
            composed
                .into_iter()
                .flatten()
                .map(|pool| (&pool.texture, wgpu::TextureFormat::Rgba16Float)),
        )
    }

    /// Binding-15 views for the two sample bind groups: the shared group 3
    /// gets the promotion-free direct atlas, the mesh superset the promotion
    /// handoff atlas. A level with id 35 but no id 41/45 composes nothing, so
    /// both sample the base; with no id 35 both keep the whole-load dummy.
    pub(super) fn direct_sample_views<'a>(
        &'a self,
        sh: &'a ShVolumeResources,
    ) -> (&'a wgpu::TextureView, &'a wgpu::TextureView) {
        let shared = self
            .direct_atlas
            .as_ref()
            .map(|pool| &pool.sampled_view)
            .or(self.direct_base_view.as_ref())
            .unwrap_or(&sh.direct.atlas_view);
        let mesh = self
            .direct_handoff
            .as_ref()
            .map(|pool| &pool.sampled_view)
            .or(self.direct_base_view.as_ref())
            .unwrap_or(&sh.direct.handoff_atlas_view);
        (shared, mesh)
    }

    /// This generation's direct pools.
    pub(super) fn direct_pools(&self) -> DirectPools<'_> {
        DirectPools {
            base_view: self.direct_base_view.as_ref(),
            promotion_free: self.direct_atlas.as_ref(),
            handoff: self.direct_handoff.as_ref(),
            intermediate: self.direct_intermediate.as_ref(),
        }
    }
}

/// What a dense generation's textures are: the level's formats and which
/// direct pools it composes. Fixed for the level, so a growth's generation
/// takes the live one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DenseFormats {
    pub(super) base: wgpu::TextureFormat,
    pub(super) direct: Option<wgpu::TextureFormat>,
    /// The direct promotion-free and handoff pools exist.
    pub(super) composed: bool,
    /// Pass A's intermediate pool exists (id 45).
    pub(super) intermediate: bool,
}

impl DenseFormats {
    pub(super) fn of(
        base: &ShStreamBaseMetadata,
        sources: &ShStreamSourceMetadata,
        direct_compose_required: bool,
    ) -> Result<Self, ShResidencyDrainError> {
        let direct = sources
            .direct
            .as_ref()
            .map(|direct| texture_format(direct.irradiance_format))
            .transpose()?;
        if direct_compose_required && direct.is_none() {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct compose has no id-35 base atlas",
            });
        }
        Ok(Self {
            base: texture_format(base.irradiance_format)?,
            direct,
            composed: direct_compose_required,
            intermediate: direct_compose_required && sources.animated_direct_delta.is_some(),
        })
    }
}

/// One generation's direct pools, borrowed from the dense textures being
/// built or from the live streamed pools they became.
pub(super) struct DirectPools<'a> {
    pub(super) base_view: Option<&'a wgpu::TextureView>,
    pub(super) promotion_free: Option<&'a ComposedPool>,
    pub(super) handoff: Option<&'a ComposedPool>,
    pub(super) intermediate: Option<&'a ComposedPool>,
}

impl<'a> DirectPools<'a> {
    /// The direct compose views over these pools, `None` when the generation
    /// composes no direct SH.
    pub(super) fn views(
        self,
        selection_weights: &'a wgpu::Buffer,
    ) -> Result<Option<StreamingDirectViews<'a>>, ShResidencyDrainError> {
        let (Some(promotion_free), Some(handoff)) = (self.promotion_free, self.handoff) else {
            return Ok(None);
        };
        Ok(Some(StreamingDirectViews {
            base: self.base_view.ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct compose lost its id-35 base view",
            })?,
            intermediate: self.intermediate,
            promotion_free,
            handoff,
            selection_weights,
        }))
    }

    /// Bytes of the Rgba16Float composed pools allocated at `extent`, `None`
    /// on overflow.
    pub(super) fn composed_bytes(&self, extent: wgpu::Extent3d) -> Option<u64> {
        let pools = [self.promotion_free, self.handoff, self.intermediate]
            .into_iter()
            .flatten()
            .count();
        texture_bytes(wgpu::TextureFormat::Rgba16Float, extent)
            .checked_mul(u64::try_from(pools).ok()?)
    }
}

/// One streamed Rgba16Float compose target: written through its storage view
/// by compose, sampled through its sampled view.
pub(super) struct ComposedPool {
    pub(super) texture: GpuTexture,
    pub(super) storage_view: wgpu::TextureView,
    pub(super) sampled_view: wgpu::TextureView,
}

impl ComposedPool {
    fn new(device: &GpuDevice, extent: wgpu::Extent3d, label: &str) -> Self {
        let texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some(&format!("{label} Atlas Pool")),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let storage_view = array_view(&texture, &format!("{label} Storage View"));
        let sampled_view = array_view(&texture, &format!("{label} Sampled View"));
        Self {
            texture,
            storage_view,
            sampled_view,
        }
    }
}
