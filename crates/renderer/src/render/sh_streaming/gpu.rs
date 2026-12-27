//! GPU-owned backing for streamed SH residency.
//!
//! This module deliberately owns every `wgpu` handle used by the streamed
//! path. The loader passes decoded bytes only; it never observes a slot,
//! texture, buffer, or bind group.

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};
#[cfg(test)]
use postretro_level_format::delta_sh_volumes::delta_probe_f16_stride;
use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F};
use postretro_level_format::sh_pool_size::{AtlasShape, PHYSICAL_TILE_DIMENSION};
#[cfg(test)]
use postretro_level_format::sh_pool_size::{
    DENSE_FRAGMENTATION_HEADROOM_DENOMINATOR, DENSE_FRAGMENTATION_HEADROOM_NUMERATOR,
};
use postretro_level_loader::{ShStreamBaseMetadata, ShStreamSourceMetadata};
use postretro_render_cpu::sh_compose::{ComposeGridParams, DYNAMIC_COMPOSE_GRID_DIMS_SIZE};
use postretro_render_cpu::sh_volume::{
    BIND_ANIM_DESCRIPTORS, BIND_ANIM_SAMPLES, BIND_BILLBOARD_DIRECT_SCATTER,
    BIND_SCRIPTED_LIGHT_DESCRIPTORS, BIND_SH_ATLAS_SAMPLER, BIND_SH_DEPTH_MOMENTS,
    BIND_SH_GRID_INFO, BIND_SH_TOTAL_ATLAS, DepthTileGridWords, STREAMED_SH_PHYSICAL_TILE_STRIDE,
    ShGridInfoParams, build_grid_info_bytes,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::dense::{ComposedPool, DenseTextures, DirectPools};
use super::direct_compose::{
    DirectSparseReplacement, RetiredDirectSparsePass, StreamingDirectCompose,
};
use super::pool_size::{InitialPool, WholeMapCap};
use super::{PoolGrowthCounters, ShResidencyDrainError, SlotRun, SparseCapacities};
use crate::render::sh_volume::ShVolumeResources;
use postretro_render_cpu::sh_residency::{SparseComposeLayout, SparseComposeLayouts};

mod atlas_shape;
mod bindings;
mod capacity;
#[cfg(test)]
mod clear_cost_measurement;
mod compose_dispatch;
#[cfg(test)]
#[path = "gpu/fluid_lattice_tests.rs"]
mod fluid_lattice_tests;
#[cfg(test)]
mod geometry_tests;
mod growth;
pub(in crate::render::sh_streaming) mod indirect;
mod isolated_tiles;
#[cfg(test)]
#[path = "gpu/load_fixture.rs"]
mod load_fixture;
#[cfg(test)]
pub(in crate::render) use load_fixture::write_nine_cluster_prl;
mod pool_bytes;
#[cfg(any(test, feature = "test-seams"))]
pub(super) mod pool_readback_test_support;
mod setup;
mod upload;
#[cfg(test)]
mod upload_order_fixture;
#[cfg(test)]
mod upload_order_tests;
mod views;
#[cfg(test)]
pub(crate) use upload_order_fixture::UploadOrderSh;

pub(super) use atlas_shape::{AtlasShapeGpu, sh_pool_limits};
#[cfg(test)]
use bindings::sample_bind_group_entries;
use bindings::{create_grid_info, create_sample_bind_groups};
use capacity::preflight_initial_resource_limits;
pub(in crate::render::sh_streaming) use capacity::{
    SparseGrowth, planned_animated_direct_layout, planned_direct_layout,
};
pub(in crate::render::sh_streaming) use growth::{
    DenseGeneration, GenerationSpec, GrowthPlan, GrowthSliceRequest, GrowthSliceTargets,
    MoveRequest, MoveScratch, MoveTargets, ShGeneration, SliceRow, SparseFamilyBuffers, ZeroItem,
    arm_retirement, move_copies, row_copies, row_move_copies, slot_region_count,
};

pub(crate) use crate::render::uploads::StagedUploads;
pub(crate) use crate::render::uploads::StagingPool;
#[cfg(test)]
pub(in crate::render::sh_streaming) use crate::render::uploads::staged_uploads::append_f16_words;
use indirect::{RetiredIndirectSparseResources, StreamingIndirectCompose};
use isolated_tiles::{
    IsolatedUploadPlan, IsolatedUploadSpan, pack_isolated_upload_span, plan_isolated_records,
};
#[cfg(test)]
pub(in crate::render::sh_streaming) use upload::pack_word_request;
pub(in crate::render::sh_streaming) use upload::{
    WORD_SPAN_MAX_GAP, WordRun, bridge_word_runs, capture_moment_texels,
};
mod install_job;
mod stream_job;
pub(in crate::render::sh_streaming) use install_job::ShInstallTargets;
pub(in crate::render::sh_streaming) use stream_job::ShStreamJob;

const BIND_DELTA_SUBBLOCKS: u32 = 20;
const BIND_AFFINITY_OFFSETS: u32 = 21;
const BIND_AFFINITY_LIGHTS: u32 = 24;
const BIND_MOVER_BOUNCE: u32 = 25;
const BIND_PROBE_INDIRECTION: u32 = 26;
const BIND_DELTA_COMPACTION_META: u32 = 27;
const DIRECT_DELTA_SECTION: u32 = 41;
const ANIMATED_DIRECT_DELTA_SECTION: u32 = 45;

/// A sparse family has an independent copy/fence lifetime. Keeping this
/// distinct from the dense atlas retirement prevents a one-row growth from
/// transiently doubling every other streamed SH family.
struct RetiringIndirectGeneration {
    #[cfg_attr(not(test), allow(dead_code))]
    resources: RetiredIndirectSparseResources,
    capacity_bytes: u64,
    complete: Arc<AtomicBool>,
}

struct RetiringDirectSparseGeneration {
    #[cfg_attr(not(test), allow(dead_code))]
    pass: RetiredDirectSparsePass,
    capacity_bytes: u64,
    complete: Arc<AtomicBool>,
}

/// The coupled id-34/id-35 atlas generation. Only displaced dense textures
/// and its grid record live through the fence. Submitted command buffers hold
/// any old bind groups themselves; retaining those here would cross-pin the
/// independently grown CSR families.
struct RetiringDenseGeneration {
    #[allow(dead_code)]
    dense: DenseTextures,
    #[allow(dead_code)]
    grid_info: GpuBuffer,
    capacity_bytes: u64,
    complete: Arc<AtomicBool>,
}

/// Renderer state needed to replace the coupled dense atlas generation.
/// Keeping it together makes the growth transaction's resource boundary
/// explicit without folding its one sizing input into the bundle.
pub(super) struct DenseGrowthInputs<'a> {
    pub(super) device: &'a GpuDevice,
    pub(super) queue: &'a crate::render::uploads::UploadQueue,
    pub(super) base: &'a ShStreamBaseMetadata,
    pub(super) sources: &'a ShStreamSourceMetadata,
    pub(super) probe_occlusion_enabled: bool,
    pub(super) sh: &'a mut ShVolumeResources,
    pub(super) selection_weights: &'a wgpu::Buffer,
}

pub(super) struct StreamingGpuPools {
    /// The residency plan's sparse compose layouts; growth rebuilds carriers
    /// from them without re-deriving them from the manifest.
    sparse_compose: std::sync::Arc<SparseComposeLayouts>,
    /// The renderer's streamed compose pipelines; sparse growth rebinds
    /// against these and builds none.
    pipelines: super::StreamingShPipelines,
    pub(super) shape: AtlasShape,
    /// What each family was created at, before any growth.
    first_shape: AtlasShape,
    first_sparse_capacities: SparseCapacities,
    limits: wgpu::Limits,
    pub(super) base_format: wgpu::TextureFormat,
    pub(super) direct_format: Option<wgpu::TextureFormat>,
    pub(super) base: GpuTexture,
    pub(super) total: GpuTexture,
    pub(super) base_view: wgpu::TextureView,
    pub(super) total_storage_view: wgpu::TextureView,
    pub(super) total_sampled_view: wgpu::TextureView,
    pub(super) direct_base: Option<GpuTexture>,
    pub(super) direct_base_view: Option<wgpu::TextureView>,
    /// The promotion-free direct atlas pool the shared group 3 samples.
    pub(super) direct_atlas: Option<ComposedPool>,
    /// The promotion handoff atlas pool the mesh superset samples.
    pub(super) direct_handoff: Option<ComposedPool>,
    pub(super) direct_intermediate: Option<ComposedPool>,
    pub(super) depth_moments: GpuTexture,
    pub(super) compose_indirection: GpuBuffer,
    pub(super) grid_info: GpuBuffer,
    indirect_compose: StreamingIndirectCompose,
    direct_compose: Option<StreamingDirectCompose>,
    has_animated_direct_pass: bool,
    pub(super) bind_group: wgpu::BindGroup,
    pub(super) mesh_bind_group: wgpu::BindGroup,
    retiring_dense: Option<RetiringDenseGeneration>,
    retiring_indirect: Option<RetiringIndirectGeneration>,
    retiring_direct_promotion: Option<RetiringDirectSparseGeneration>,
    retiring_direct_animated: Option<RetiringDirectSparseGeneration>,
    pub(super) active_capacity_bytes: u64,
    pub(super) fixed_metadata_bytes: u64,
    pub(super) whole_resident_scatter_bytes: u64,
    whole_map: WholeMapCap,
    probe_occlusion_enabled: bool,
    sparse_capacities: SparseCapacities,
    pub(super) growth: PoolGrowthCounters,
    /// Recycled mapped staging for every residency upload batch, created
    /// under the level's claim; it moves to the stream thread when the
    /// level's lane opens.
    staging: Option<StagingPool>,
    /// Reused CPU vector a batch packed by hand writes into: tests only, as
    /// every production batch is built on the stream thread.
    upload_scratch: Vec<u8>,
    /// The retained upload scratch's reservation, as the device ledger's
    /// host row.
    upload_scratch_row: postretro_memory::HostRow,
    /// The span fill an eviction's zeroing dispatches through, with this
    /// level's list buffer. `None` zeroes with a copy per span: the test
    /// reference for its GPU result.
    span_fill: Option<crate::render::uploads::span_fill::SpanFill>,
    /// The fewest one-value spans a request fills rather than copies.
    span_fill_min_spans: usize,
    /// A growth's generation from its arrival to its swap: every write to a
    /// family it grows lands in both (`growth/spread.rs`).
    spread: Option<ShGeneration>,
    /// What a shrink's moves bounce copies through, while it clears
    /// (`growth/move_job.rs`).
    move_scratch: Option<MoveScratch>,
}

pub(super) fn checked_cell_count(dimensions: [u32; 3]) -> Result<u32, ShResidencyDrainError> {
    dimensions.into_iter().try_fold(1u32, |count, dimension| {
        count
            .checked_mul(dimension)
            .ok_or(ShResidencyDrainError::SlotOverflow)
    })
}

pub(super) fn compose_origin_bytes(origin: [f32; 3], cell_size: [f32; 3]) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    for (index, value) in origin.into_iter().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (index, value) in cell_size.into_iter().enumerate() {
        let offset = 16 + index * 4;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// A storage buffer created unwritten, so pool creation and growth never
/// build a CPU payload the size of the pool. Its owner has the upload thread
/// zero it (`zero_new_buffer`); one it leaves out, wgpu clears inside the
/// first frame to bind it.
pub(super) fn buffer_with_zeroes(
    device: &GpuDevice,
    label: &'static str,
    byte_len: usize,
) -> GpuBuffer {
    device.new_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: byte_len.max(4).next_multiple_of(4) as u64,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

pub(super) fn validate_storage_buffer_size(
    limits: &wgpu::Limits,
    byte_len: u64,
    reason: &'static str,
) -> Result<(), ShResidencyDrainError> {
    if byte_len > limits.max_buffer_size || byte_len > limits.max_storage_buffer_binding_size {
        return Err(ShResidencyDrainError::GpuCapacity { reason });
    }
    Ok(())
}

pub(in crate::render::sh_streaming) fn compose_bgl_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let storage = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: wgpu::TextureFormat::Rgba16Float,
                view_dimension: wgpu::TextureViewDimension::D2Array,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 18,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(DYNAMIC_COMPOSE_GRID_DIMS_SIZE as u64),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 19,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        storage(BIND_DELTA_SUBBLOCKS),
        storage(BIND_AFFINITY_OFFSETS),
        storage(22),
        storage(23),
        storage(BIND_AFFINITY_LIGHTS),
        storage(BIND_MOVER_BOUNCE),
        storage(BIND_PROBE_INDIRECTION),
        storage(BIND_DELTA_COMPACTION_META),
    ]
}

pub(super) fn texture_format(format: u32) -> Result<wgpu::TextureFormat, ShResidencyDrainError> {
    match format {
        IRRADIANCE_FORMAT_BC6H => Ok(wgpu::TextureFormat::Bc6hRgbUfloat),
        IRRADIANCE_FORMAT_RGBA16F => Ok(wgpu::TextureFormat::Rgba16Float),
        _ => Err(ShResidencyDrainError::GpuCapacity {
            reason: "streamed SH metadata has an unsupported atlas format",
        }),
    }
}

pub(super) fn array_view(texture: &wgpu::Texture, label: &str) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(label),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub(super) fn texture_bytes(format: wgpu::TextureFormat, extent: wgpu::Extent3d) -> u64 {
    match format {
        wgpu::TextureFormat::Bc6hRgbUfloat => {
            u64::from(extent.width.div_ceil(4))
                * u64::from(extent.height.div_ceil(4))
                * u64::from(extent.depth_or_array_layers)
                * 16
        }
        wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba16Uint => {
            u64::from(extent.width)
                * u64::from(extent.height)
                * u64::from(extent.depth_or_array_layers)
                * 8
        }
        _ => 0,
    }
}

fn copy_texture(
    encoder: &mut wgpu::CommandEncoder,
    source: &wgpu::Texture,
    destination: &wgpu::Texture,
    extent: wgpu::Extent3d,
) {
    encoder.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            texture: source,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyTextureInfo {
            texture: destination,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        extent,
    );
}

fn copy_buffer(
    encoder: &mut wgpu::CommandEncoder,
    source: &wgpu::Buffer,
    destination: &wgpu::Buffer,
) {
    let size = source.size().min(destination.size());
    if size != 0 {
        encoder.copy_buffer_to_buffer(source, 0, destination, 0, size);
    }
}

/// Sparse growth has one active and at most one retiring generation per
/// family. A retirement in one CSR family must never block growth in either
/// sibling family: their tickets retain only their own four backing buffers.
fn sparse_family_has_retiring_generation(
    section_id: u32,
    indirect_retiring: bool,
    promotion_retiring: bool,
    animated_retiring: bool,
) -> bool {
    match section_id {
        27 => indirect_retiring,
        DIRECT_DELTA_SECTION => promotion_retiring,
        ANIMATED_DIRECT_DELTA_SECTION => animated_retiring,
        _ => true,
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ShResidencyDrainError> {
    bytes
        .get(offset..offset + 4)
        .map(|word| u32::from_le_bytes(word.try_into().expect("four-byte slice")))
        .ok_or(ShResidencyDrainError::MalformedChunk {
            cluster_id: 0,
            reason: "streamed GPU upload reads a truncated u32",
        })
}

/// Little-endian upload bytes of `words`. Uploads carry whole cluster
/// payloads, so the little-endian host path is one copy, not a per-word loop.
pub(super) fn u32_bytes(words: &[u32]) -> Vec<u8> {
    if cfg!(target_endian = "little") {
        return bytemuck::cast_slice(words).to_vec();
    }
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

const MAX_COALESCED_WRITE_BYTES: usize = 1024 * 1024;

pub(in crate::render::sh_streaming) struct BufferWrite {
    pub(in crate::render::sh_streaming) offset: u64,
    pub(in crate::render::sh_streaming) bytes: Vec<u8>,
}

pub(in crate::render::sh_streaming) fn coalesce_buffer_writes(
    mut writes: Vec<BufferWrite>,
) -> Result<Vec<BufferWrite>, ShResidencyDrainError> {
    writes.retain(|write| !write.bytes.is_empty());
    writes.sort_by_key(|write| write.offset);
    let mut merged: Vec<BufferWrite> = Vec::new();
    for write in writes {
        if let Some(last) = merged.last_mut() {
            let end = last
                .offset
                .checked_add(last.bytes.len() as u64)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            if write.offset < end {
                return Err(ShResidencyDrainError::SlotOverflow);
            }
            if write.offset == end
                && last.bytes.len().saturating_add(write.bytes.len()) <= MAX_COALESCED_WRITE_BYTES
            {
                last.bytes.extend_from_slice(&write.bytes);
                continue;
            }
        }
        merged.push(write);
    }
    Ok(merged)
}

/// Whether a sparse row of `bytes` and `copies` starts a new record: the
/// open one would pass the batch's record cap. A batch with no cap never
/// starts one.
pub(in crate::render::sh_streaming) fn would_close_record(
    uploads: &StagedUploads,
    bytes: u64,
    copies: u32,
) -> bool {
    uploads.would_pass_record_cap(bytes, copies)
}

pub(in crate::render::sh_streaming) fn stage_buffer_writes(
    uploads: &mut StagedUploads,
    buffer: &wgpu::Buffer,
    writes: &[BufferWrite],
) -> Result<(), ShResidencyDrainError> {
    for write in writes {
        uploads.write_buffer(buffer, write.offset, &write.bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_indirect_compose_layout_fits_requested_compute_limits() {
        let entries = compose_bgl_entries();
        let storage_count = entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.ty,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { .. },
                        ..
                    }
                )
            })
            .count();
        assert_eq!(storage_count, 8);
        let grid = entries
            .iter()
            .find(|entry| entry.binding == 18)
            .expect("streamed indirect compose must retain binding 18");
        assert!(matches!(
            grid.ty,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: Some(size),
            } if size.get() == DYNAMIC_COMPOSE_GRID_DIMS_SIZE as u64
        ));
        assert!(
            DYNAMIC_COMPOSE_GRID_DIMS_SIZE as u64
                <= wgpu::Limits::default().max_uniform_buffer_binding_size
        );
    }

    #[test]
    fn adjacent_sparse_writes_merge_without_filling_live_gaps() {
        // Regression: per-row Metal staging allocations stalled streamed first-frame install.
        let merged = coalesce_buffer_writes(vec![
            BufferWrite {
                offset: 8,
                bytes: vec![3, 4],
            },
            BufferWrite {
                offset: 0,
                bytes: vec![1, 2],
            },
            BufferWrite {
                offset: 2,
                bytes: vec![5, 6],
            },
        ])
        .unwrap();
        assert_eq!(merged.len(), 2);
        assert_eq!(
            (merged[0].offset, merged[0].bytes.as_slice()),
            (0, &[1, 2, 5, 6][..])
        );
        assert_eq!(
            (merged[1].offset, merged[1].bytes.as_slice()),
            (8, &[3, 4][..])
        );
        assert!(
            coalesce_buffer_writes(vec![
                BufferWrite {
                    offset: 0,
                    bytes: vec![0; 8],
                },
                BufferWrite {
                    offset: 4,
                    bytes: vec![0; 4],
                },
            ])
            .is_err()
        );
    }

    #[test]
    fn sparse_retirement_pressure_is_scoped_to_the_replaced_family() {
        // An in-flight id-27 copy blocks only a second id-27 replacement;
        // independent id-41/id-45 backing pools can still grow.
        assert!(sparse_family_has_retiring_generation(
            27, true, false, false
        ));
        assert!(!sparse_family_has_retiring_generation(
            DIRECT_DELTA_SECTION,
            true,
            false,
            false,
        ));
        assert!(!sparse_family_has_retiring_generation(
            ANIMATED_DIRECT_DELTA_SECTION,
            true,
            false,
            false,
        ));

        // The symmetric cases protect the coupled dense generation from
        // hidden references inside sparse retirement tickets: each direct
        // family receives its own independent wait slot.
        assert!(!sparse_family_has_retiring_generation(
            27, false, true, true
        ));
        assert!(sparse_family_has_retiring_generation(
            DIRECT_DELTA_SECTION,
            false,
            true,
            false,
        ));
        assert!(sparse_family_has_retiring_generation(
            ANIMATED_DIRECT_DELTA_SECTION,
            false,
            false,
            true,
        ));
    }
}
