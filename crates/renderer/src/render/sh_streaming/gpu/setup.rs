//! Initial streamed-pool construction and adapter-limit preflight.
//!
//! Every wgpu allocation is preceded by the capacity checks in the shared
//! helpers. The resulting active pool owns dense textures, fixed indirection,
//! and independently growable compose carriers.

use super::upload::stack_moment_texels;
use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;
use crate::render::sh_streaming::requests::MomentTexel;
use postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences;

impl StreamingGpuPools {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::render::sh_streaming) fn new(
        device: &GpuDevice,
        limits: &wgpu::Limits,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        base: &ShStreamBaseMetadata,
        sources: &ShStreamSourceMetadata,
        sparse_compose: std::sync::Arc<SparseComposeLayouts>,
        initial_pool: InitialPool,
        probe_occlusion_enabled: bool,
        sh: &mut ShVolumeResources,
        pipelines: &super::super::StreamingShPipelines,
        selection_weights: &wgpu::Buffer,
    ) -> Result<Self, ShResidencyDrainError> {
        let shape = AtlasShape::for_slots(
            initial_pool.dense_slots,
            initial_pool.whole_map.dense_slots,
            &sh_pool_limits(limits),
        )?;
        preflight_initial_resource_limits(
            base,
            sources,
            &sparse_compose,
            shape,
            &initial_pool.sparse_capacities,
            limits,
        )?;
        Self::new_with_shape(
            device,
            limits,
            queue,
            base,
            sources,
            sparse_compose,
            shape,
            &initial_pool.sparse_capacities,
            initial_pool.whole_map,
            probe_occlusion_enabled,
            sh,
            pipelines,
            selection_weights,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::render::sh_streaming::gpu) fn new_with_shape(
        device: &GpuDevice,
        limits: &wgpu::Limits,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        base: &ShStreamBaseMetadata,
        sources: &ShStreamSourceMetadata,
        sparse_compose: std::sync::Arc<SparseComposeLayouts>,
        shape: AtlasShape,
        sparse_capacities: &SparseCapacities,
        whole_map: WholeMapCap,
        probe_occlusion_enabled: bool,
        sh: &mut ShVolumeResources,
        pipelines: &super::super::StreamingShPipelines,
        selection_weights: &wgpu::Buffer,
    ) -> Result<Self, ShResidencyDrainError> {
        // The first generation's creation, clean (`write_clean_moments`
        // included): the load line reports it.
        let started = std::time::Instant::now();
        let extent = shape.extent();
        let dense = DenseTextures::new(
            device,
            queue,
            base,
            sources,
            sparse_compose.direct.is_some(),
            shape,
            sh,
        )?;
        let direct_compose_required = dense.direct_atlas.is_some();

        let depth_extent = wgpu::Extent3d {
            width: base.grid_dimensions[0].max(1),
            height: base.grid_dimensions[1].max(1),
            depth_or_array_layers: base.grid_dimensions[2].max(1),
        };
        if depth_extent.width > limits.max_texture_dimension_3d
            || depth_extent.height > limits.max_texture_dimension_3d
            || depth_extent.depth_or_array_layers > limits.max_texture_dimension_3d
        {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed SH depth-moment grid exceeds adapter 3D texture limits",
            });
        }
        let depth_moments = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Streamed SH Depth Moments"),
            size: depth_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        // Created clean: what a session clear leaves, so the level's first
        // generation needs none (`session_clear.rs`). Zeroed here, on a load's
        // upload thread, so no frame clears what it binds first.
        for (texture, _) in dense.textures() {
            queue.zero_new_layers(texture, 0..texture.depth_or_array_layers());
        }
        queue.zero_new_layers(&depth_moments, 0..1);
        let moments_started = std::time::Instant::now();
        write_clean_moments(
            queue,
            &depth_moments,
            base.probes.len(),
            base.grid_dimensions,
            sh.depth_tiles.references(),
        )?;
        let clean_moments_ms = moments_started.elapsed().as_secs_f64() * 1000.0;

        let indirection_len = u64::try_from(base.probes.len())
            .ok()
            .and_then(|count| count.checked_mul(u64::from(std::mem::size_of::<u32>() as u32)))
            .ok_or(ShResidencyDrainError::SlotOverflow)?
            .max(4);
        let compose_indirection = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Streamed SH Compose Indirection"),
            size: indirection_len,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        queue.zero_new_buffer(&compose_indirection, 0..indirection_len);

        let grid_info = create_grid_info(
            device,
            base,
            shape,
            probe_occlusion_enabled,
            sh.depth_tiles.grid_words(),
        );
        let indirect_compose = StreamingIndirectCompose::new(
            device,
            limits,
            base,
            sources,
            shape,
            &dense.base_view,
            &dense.total_storage_view,
            &compose_indirection,
            sh,
            pipelines,
            &sparse_compose.indirect,
            sparse_capacities.get(&27).copied(),
        )?;
        indirect_compose.zero_new(queue);
        let direct_compose = dense
            .direct_pools()
            .views(selection_weights)?
            .map(|views| {
                StreamingDirectCompose::new(
                    device,
                    limits,
                    base,
                    sources,
                    shape,
                    views,
                    &compose_indirection,
                    sh,
                    pipelines,
                    &sparse_compose,
                    sparse_capacities,
                )
            })
            .transpose()?;
        if let Some(direct) = &direct_compose {
            direct.zero_new(queue);
        }
        let span_fill =
            crate::render::uploads::span_fill::SpanFill::new(device, &pipelines.span_fill);
        span_fill.zero_new(queue);
        let (bind_group, mesh_bind_group) =
            create_sample_bind_groups(device, sh, &dense, &grid_info, &depth_moments);
        if direct_compose_required {
            log_streamed_direct_pool_bytes(extent, dense.direct_intermediate.is_some());
        }

        let active_capacity_bytes = texture_bytes(dense.base_format, extent)
            .checked_add(texture_bytes(wgpu::TextureFormat::Rgba16Float, extent))
            .and_then(|bytes| {
                dense.direct_format.map_or(Some(bytes), |format| {
                    bytes.checked_add(texture_bytes(format, extent))
                })
            })
            .and_then(|bytes| bytes.checked_add(dense.direct_pools().composed_bytes(extent)?))
            .and_then(|bytes| bytes.checked_add(indirect_compose.active_pool_bytes()))
            .and_then(|bytes| {
                bytes.checked_add(
                    direct_compose
                        .as_ref()
                        .map_or(0, StreamingDirectCompose::active_capacity_bytes),
                )
            })
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let fixed_metadata_bytes = indirection_len
            .checked_add(96)
            .and_then(|bytes| {
                bytes.checked_add(texture_bytes(
                    wgpu::TextureFormat::Rgba16Uint,
                    wgpu::Extent3d {
                        width: base.grid_dimensions[0].max(1),
                        height: base.grid_dimensions[1].max(1),
                        depth_or_array_layers: base.grid_dimensions[2].max(1),
                    },
                ))
            })
            .and_then(|bytes| bytes.checked_add(indirect_compose.fixed_metadata_bytes()))
            .and_then(|bytes| {
                bytes.checked_add(
                    direct_compose
                        .as_ref()
                        .map_or(0, StreamingDirectCompose::fixed_metadata_bytes),
                )
            })
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        // Animation/sample/scripted descriptor buffers are shared immutable
        // ShVolumeResources allocations, already represented by static ledger
        // rows, so the live streaming summary must not charge them again.

        let dense_capacity_bytes = active_capacity_bytes
            .checked_sub(indirect_compose.active_pool_bytes())
            .and_then(|bytes| {
                bytes.checked_sub(
                    direct_compose
                        .as_ref()
                        .map_or(0, StreamingDirectCompose::active_capacity_bytes),
                )
            })
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        log::info!(
            "[Renderer] streamed SH initial dense pool: bytes={dense_capacity_bytes} tiles_per_layer={} layers={} slots={} clean_create_ms={:.2} clean_moments_ms={clean_moments_ms:.2}",
            shape.tiles_per_layer,
            shape.layers,
            shape.slots,
            started.elapsed().as_secs_f64() * 1000.0,
        );
        let mut pools = Self {
            sparse_compose,
            pipelines: pipelines.clone(),
            shape,
            first_shape: shape,
            first_sparse_capacities: SparseCapacities::new(),
            limits: limits.clone(),
            base_format: dense.base_format,
            direct_format: dense.direct_format,
            base: dense.base,
            total: dense.total,
            base_view: dense.base_view,
            total_storage_view: dense.total_storage_view,
            total_sampled_view: dense.total_sampled_view,
            direct_base: dense.direct_base,
            direct_base_view: dense.direct_base_view,
            direct_atlas: dense.direct_atlas,
            direct_handoff: dense.direct_handoff,
            direct_intermediate: dense.direct_intermediate,
            depth_moments,
            compose_indirection,
            grid_info,
            indirect_compose,
            direct_compose,
            has_animated_direct_pass: sources.animated_direct_delta.is_some(),
            bind_group,
            mesh_bind_group,
            retiring_dense: None,
            retiring_indirect: None,
            retiring_direct_promotion: None,
            retiring_direct_animated: None,
            active_capacity_bytes,
            fixed_metadata_bytes,
            whole_resident_scatter_bytes: sh.billboard_direct_scatter.capacity_bytes(),
            whole_map,
            probe_occlusion_enabled,
            sparse_capacities: sparse_capacities.clone(),
            growth: PoolGrowthCounters::default(),
            staging: Some(StagingPool::new(device)),
            upload_scratch: Vec::new(),
            upload_scratch_row: postretro_memory::HostRow::new("sh streaming", "upload scratch"),
            span_fill: Some(span_fill),
            span_fill_min_spans: super::stream_job::DEFAULT_SPAN_FILL_MIN_SPANS,
            spread: None,
            move_scratch: None,
        };
        pools.first_sparse_capacities = pools.sparse_capacities_held();
        Ok(pools)
    }
}

#[cfg(test)]
impl StreamingGpuPools {
    /// Every texture and buffer creation leaves unwritten that the first
    /// drain or compose binds.
    fn unwritten_at_creation(&self) -> (Vec<wgpu::Texture>, Vec<wgpu::Buffer>) {
        let textures = self
            .live_atlases()
            .iter()
            .chain([&self.depth_moments])
            .map(|texture| (**texture).clone())
            .collect();
        let sparse = [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
            .into_iter()
            .filter_map(|section_id| self.live_sparse_family(section_id))
            .flat_map(|family| [family.row_pairs, family.lights, family.tiles]);
        let direct = self.direct_compose.iter();
        let grids = direct
            .flat_map(StreamingDirectCompose::grid_buffers)
            .chain([self.indirect_compose.grid_buffer()]);
        let span_list = self.span_fill.iter().map(|fill| fill.list());
        let buffers = sparse
            .chain([self.compose_indirection.clone()])
            .chain(grids.chain(span_list).cloned())
            .map(|buffer| (*buffer).clone())
            .collect();
        (textures, buffers)
    }
}

#[cfg(test)]
impl crate::render::sh_streaming::ShResidencyState {
    /// [`StreamingGpuPools::unwritten_at_creation`] of the level's pools.
    pub(in crate::render) fn unwritten_at_creation(
        &self,
    ) -> (Vec<wgpu::Texture>, Vec<wgpu::Buffer>) {
        let gpu = self.gpu.as_ref().expect("the level streams");
        gpu.unwritten_at_creation()
    }
}

/// Logs the streamed direct pool pair once per load, at its initial size: a
/// growth reallocates every dense pool at the grown extent.
fn log_streamed_direct_pool_bytes(extent: wgpu::Extent3d, has_intermediate: bool) {
    let pool_bytes = texture_bytes(wgpu::TextureFormat::Rgba16Float, extent);
    let intermediate_bytes = if has_intermediate { pool_bytes } else { 0 };
    log::info!(
        "[Renderer] streamed direct SH pools: direct (promotion-free) {pool_bytes} B, promotion handoff {pool_bytes} B, compose intermediate {intermediate_bytes} B ({}x{}x{} Rgba16Float)",
        extent.width,
        extent.height,
        extent.depth_or_array_layers,
    );
}

/// The depth-moment texels a session clear leaves, written at creation: zero
/// moments under the invalid word, G the tile reference for each probe that
/// has one (`capture_moment_texels`). Every other texel, and every buffer
/// the pool creates, is zero already, which is what a clear leaves there.
/// Writes only the tiled probes' texels.
pub(super) fn write_clean_moments(
    queue: &dyn crate::render::queue_writes::QueueWrites,
    depth_moments: &wgpu::Texture,
    dense_probes: usize,
    grid: [u32; 3],
    references: &ProbeDepthTileReferences,
) -> Result<(), ShResidencyDrainError> {
    if references.entry_count() == 0 {
        return Ok(());
    }
    let total = grid
        .iter()
        .try_fold(1u32, |count, &axis| count.checked_mul(axis))
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let probes = u32::try_from(dense_probes).unwrap_or(u32::MAX).min(total);
    let mut cursor = references.cursor();
    let texels: Vec<MomentTexel> = (0..probes)
        .filter_map(|dense| {
            let second = cursor.second_channel(dense, 0);
            (second != 0).then_some((dense, [0, second, 0, 0]))
        })
        .collect();
    for span in stack_moment_texels(&texels, grid)? {
        let row_bytes =
            u32::try_from(span.row_bytes()).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: depth_moments,
                mip_level: 0,
                origin: span.origin,
                aspect: wgpu::TextureAspect::All,
            },
            &span.bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_bytes),
                rows_per_image: Some(span.rows),
            },
            wgpu::Extent3d {
                width: row_bytes / 8,
                height: span.rows,
                depth_or_array_layers: 1,
            },
        );
    }
    Ok(())
}
