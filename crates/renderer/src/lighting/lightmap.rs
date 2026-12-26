// Static lightmap GPU resources: the all-resident or streamed cell-block pool
// (or the neutral placeholders), the group-4 bind group, and the group-6
// vertex block table.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

mod bindings;
#[cfg(test)]
mod bound_draw_harness;
mod pool;
#[cfg(test)]
mod pool_sample_harness;
#[cfg(test)]
mod pool_sample_test;
mod stream;
#[cfg(test)]
pub(crate) mod test_fixtures;
#[cfg(test)]
mod tests;
mod upload;

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};
use postretro_level_format::SectionId;
use postretro_level_format::lightmap::LightmapBlockIndex;
use postretro_level_format::shadowmask_atlas::ShadowmaskBlockIndex;
use postretro_level_loader::{LightmapDrainBatch, LightmapDrainOutcome, LightmapLeft};
use postretro_render_cpu::lightmap_pool::{GrowthHold, placeholder_block_table};

use crate::render::residency::{ResidencyAllocation, ResidencyAllocationState, texture_row};
use crate::render::{LIGHTMAP_SHADOWMASK, LIGHTMAP_STATIC_DIRECTION, LIGHTMAP_STATIC_IRRADIANCE};

#[cfg(test)]
pub(crate) use bindings::BIND_EMISSIVE_VOLUME_TABLE;
#[cfg(test)]
pub(crate) use bindings::animated_block_table_bytes;
use bindings::{ANIMATED_BLOCK_TABLE_BYTES, BIND_BLOCK_TABLE, Group4Bindings};
pub(crate) use bindings::{
    bind_group_layout_entries, block_table_bind_group_layout_entries, filtering_sampler_descriptor,
};
pub(crate) use pool::upload_static_pool;
#[cfg(test)]
pub(crate) use postretro_render_cpu::lightmap_pool::StaticPoolPlan;
pub(crate) use postretro_render_cpu::lightmap_pool::{StaticPool, StreamingPoolPlan};
#[cfg(test)]
pub(crate) use postretro_render_cpu::lightmap_pool::{plan_static_pool, plan_streaming_pool};
pub(crate) use stream::WARM_STAGING_TOTAL_BYTES;
use stream::{DrainEffects, LightmapDrainWork, LightmapStreamState};
pub use stream::{
    LIGHTMAP_DRAIN_TIME_BUDGET, LightmapDrainPhase, LightmapPoolResize, LightmapPoolResizeEnd,
    LightmapPoolStep, LightmapPoolStepCause, LightmapResidencyDrainError, LightmapStreamCounters,
};
pub(crate) use upload::upload_placeholder_shadowmask;
pub use upload::{atlas_format_filterable, bc6h_irradiance_filterable};
use upload::{upload_placeholder_direction, upload_placeholder_irradiance};

/// Static lightmap GPU resources for one level install.
///
/// Always allocated. A level with blocks binds the all-resident or streamed
/// pool; a level without them (no id 22, zero blocks, or a pool the device
/// rejected) binds the 1×1 neutral placeholders, so the shader path is
/// identical in every case and the bind group layouts stay independent of
/// map content.
///
/// The bind group layouts are built separately (`bind_group_layout`,
/// `block_table_bind_group_layout`) because the pipeline layout needs them
/// before any level exists.
pub struct LightmapResources {
    pub bind_group: wgpu::BindGroup,
    /// Group 6: the vertex-stage block table. A streamed pool's shrink
    /// replaces it and `bind_group` in one drain, so a pass reads both afresh
    /// each frame and keeps neither.
    pub block_table_bind_group: wgpu::BindGroup,
    /// Whether the level has a mask pool. Rejected or absent shadowmask data,
    /// and placeholder mode, clear it, and the forward pass then reads no owner
    /// mask: no static non-SDF world specular, no union subtraction. A level
    /// with id 42 and no present plane keeps it set: its masks read zero, with
    /// the placeholder bound and no plane to sample.
    pub shadowmask_present: bool,
    /// Static irradiance, static direction and shadowmask meter rows, read
    /// from the textures this set actually binds.
    pub residency: [ResidencyAllocation; 3],
    group4: Group4Bindings,
    block_table_layout: wgpu::BindGroupLayout,
    /// The streamed pool, when the level streams its blocks.
    stream: Option<LightmapStreamState>,
    /// The placeholder a streamed level with no mask pool texture keeps bound
    /// across growth rebinds.
    streamed_shadowmask_placeholder: Option<GpuTexture>,
    /// What the bind groups bind when the level does not stream.
    _held: Option<HeldPool>,
    /// Highest drain generation this set or an earlier level accepted.
    generation_high_water: u64,
}

#[cfg(test)]
impl LightmapResources {
    /// The textures an all-resident level binds.
    pub(crate) fn held_textures(&self) -> &[GpuTexture] {
        self._held.as_ref().map_or(&[], |held| &held._textures)
    }
}

/// The textures and block table groups 4 and 6 bind for an all-resident pool
/// or the neutral placeholders, held beside the groups so their ledger rows
/// live as long as the groups do. A streamed pool's state holds its own, and
/// its growth replaces them, so a streamed set holds none here.
struct HeldPool {
    _textures: [GpuTexture; 3],
    _table: GpuBuffer,
}

/// Build the lightmap bind group layout. Callable before resources exist so
/// the pipeline layout can be assembled up front.
pub fn bind_group_layout(device: &GpuDevice) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Lightmap Bind Group Layout"),
        entries: &bind_group_layout_entries(),
    })
}

/// Build the group-6 block-table layout. Callable before resources exist.
pub fn block_table_bind_group_layout(device: &GpuDevice) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Lightmap Block Table Bind Group Layout"),
        entries: &block_table_bind_group_layout_entries(),
    })
}

impl LightmapResources {
    /// Builds one coherent group-4/group-6 resource set. Its independently
    /// constructed static, animated, and layout inputs are intentionally kept
    /// explicit at this renderer boundary rather than wrapped in a one-use
    /// parameter type.
    ///
    /// `pool` is the plan `plan_static_pool` or `plan_streaming_pool` made,
    /// or `StaticPool::Absent` before any level; the animated atlas was built
    /// against the same plan. The all-resident
    /// upload owns the GPU-only payloads and drops them once the pool holds
    /// their texels; the level keeps only the block indices. A streamed pool
    /// starts empty and rejects drain generations at or below
    /// `generation_floor`, the previous set's
    /// [`generation_high_water`](Self::generation_high_water).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        index: Option<&LightmapBlockIndex>,
        shadowmask: Option<&ShadowmaskBlockIndex>,
        pool: &StaticPool,
        payloads: postretro_level_loader::GpuLightingPayloads,
        bind_group_layout: &wgpu::BindGroupLayout,
        block_table_bind_group_layout: &wgpu::BindGroupLayout,
        animated_atlas_view: &wgpu::TextureView,
        animated_direction_view: &wgpu::TextureView,
        animated_block_table: &[u8],
        emissive_volume_table: &GpuBuffer,
        generation_floor: u64,
    ) -> Self {
        debug_assert_eq!(animated_block_table.len(), ANIMATED_BLOCK_TABLE_BYTES);
        let group4 = Group4Bindings {
            layout: bind_group_layout.clone(),
            // Nearest sampler for the octahedral direction texture (binding
            // 1): linear interpolation of octahedral-encoded unit vectors
            // does not commute with slerp, so direction must stay nearest.
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Lightmap Sampler (Nearest)"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Nearest,
                mipmap_filter: wgpu::MipmapFilterMode::Nearest,
                ..Default::default()
            }),
            // Linear sampler for the irradiance pool, the animated atlas and
            // the BC5 shadowmask pool. Turns baked penumbra ramps into continuous
            // gradients under magnification. Always used — Rgba16Float
            // linear-filterability is a hard runtime requirement;
            // non-filterable adapters are rejected at init (see
            // `atlas_format_filterable`). See rendering_pipeline.md §4.
            filtering_sampler: device.create_sampler(&filtering_sampler_descriptor()),
            animated_atlas_view: animated_atlas_view.clone(),
            animated_direction_view: animated_direction_view.clone(),
            animated_block_table: device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Animated LM Block Table"),
                contents: animated_block_table,
                usage: wgpu::BufferUsages::UNIFORM,
            }),
            emissive_volume_table: emissive_volume_table.clone(),
        };

        let mut stream = None;
        let mut streamed_shadowmask_placeholder = None;
        // Whether a real mask pool texture binds, not the placeholder.
        let mut mask_pool_bound = false;
        let (irradiance_tex, direction_tex, shadowmask_tex, table_buffer) = match pool {
            StaticPool::Blocks(plan) => {
                let textures = upload_static_pool(device, queue, plan, &payloads.blocks);
                mask_pool_bound = textures.shadowmask.is_some();
                log::info!(
                    "[Renderer] Lightmap pools: {} cell block(s) on {} lightmap layer(s) and {} \
                     mask layer(s) of {}², shadowmask {}",
                    plan.extents.len(),
                    plan.pool.layer_count,
                    plan.masks.as_ref().map_or(0, |masks| masks.layer_count),
                    postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE,
                    if mask_pool_bound {
                        "resident"
                    } else {
                        "placeholder"
                    },
                );
                (
                    textures.irradiance,
                    textures.direction,
                    textures
                        .shadowmask
                        .unwrap_or_else(|| upload_placeholder_shadowmask(device, queue)),
                    table_buffer(device, &plan.table_bytes()),
                )
            }
            StaticPool::Streaming(plan) => {
                let mut state = LightmapStreamState::new(device, queue, plan, generation_floor);
                state.warm_staging(device);
                mask_pool_bound = state.shadowmask().is_some();
                let shadowmask = match state.shadowmask() {
                    Some(shadowmask) => shadowmask.clone(),
                    None => streamed_shadowmask_placeholder
                        .insert(upload_placeholder_shadowmask(device, queue))
                        .clone(),
                };
                let bound = (
                    state.irradiance().clone(),
                    state.direction().clone(),
                    shadowmask,
                    state.table().clone(),
                );
                stream = Some(state);
                bound
            }
            StaticPool::Absent | StaticPool::Empty | StaticPool::Rejected => (
                upload_placeholder_irradiance(device, queue),
                upload_placeholder_direction(device, queue),
                upload_placeholder_shadowmask(device, queue),
                table_buffer(device, &placeholder_block_table()),
            ),
        };
        // The pool now holds every all-resident texel; the payloads end here.
        drop(payloads);
        let shadowmask_present = pool.static_specular_mask_present();

        let lightmap_state = match pool {
            StaticPool::Blocks(_) | StaticPool::Streaming(_) => ResidencyAllocationState::Data,
            StaticPool::Rejected => ResidencyAllocationState::Fallback,
            StaticPool::Absent | StaticPool::Empty => ResidencyAllocationState::Dummy,
        };
        // Id 42 with no present plane has masks that read zero and nothing to
        // hold, so its placeholder is a dummy, not a refused pool's fallback.
        let shadowmask_state = if mask_pool_bound {
            ResidencyAllocationState::Data
        } else if shadowmask_present || shadowmask.is_none() || matches!(pool, StaticPool::Empty) {
            ResidencyAllocationState::Dummy
        } else {
            ResidencyAllocationState::Fallback
        };
        let lightmap_sources = section_source(SectionId::Lightmap, index.is_some());
        let shadowmask_sources = section_source(SectionId::ShadowmaskAtlas, shadowmask.is_some());
        let residency = [
            texture_row(
                LIGHTMAP_STATIC_IRRADIANCE,
                &irradiance_tex,
                &lightmap_sources,
                lightmap_state,
            ),
            texture_row(
                LIGHTMAP_STATIC_DIRECTION,
                &direction_tex,
                &lightmap_sources,
                lightmap_state,
            ),
            texture_row(
                LIGHTMAP_SHADOWMASK,
                &shadowmask_tex,
                &shadowmask_sources,
                shadowmask_state,
            ),
        ];

        let bind_group = group4.bind(device, &irradiance_tex, &direction_tex, &shadowmask_tex);
        let block_table_bind_group =
            bind_block_table(device, block_table_bind_group_layout, &table_buffer);
        let held = stream.is_none().then(|| HeldPool {
            _textures: [irradiance_tex, direction_tex, shadowmask_tex],
            _table: table_buffer,
        });

        Self {
            bind_group,
            block_table_bind_group,
            shadowmask_present,
            residency,
            group4,
            block_table_layout: block_table_bind_group_layout.clone(),
            _held: held,
            generation_high_water: stream
                .as_ref()
                .map_or(generation_floor, LightmapStreamState::generation_high_water),
            stream,
            streamed_shadowmask_placeholder,
        }
    }

    /// The generation floor the next level install hands its streamed pool.
    pub(crate) fn generation_high_water(&self) -> u64 {
        self.stream
            .as_ref()
            .map_or(self.generation_high_water, |stream| {
                stream.generation_high_water()
            })
    }

    /// Wait for the streamed pools' repack chain out on the planning worker,
    /// if one is. Only the synchronous preload and harnesses call this.
    pub(crate) fn settle_stream_plan(&mut self) -> bool {
        self.stream
            .as_mut()
            .is_some_and(LightmapStreamState::settle_plan)
    }

    pub(crate) fn streams(&self) -> bool {
        self.stream.is_some()
    }

    /// Whether the streamed pools have no upload thread to grow on yet.
    pub(crate) fn stream_needs_uploads(&self) -> bool {
        self.stream
            .as_ref()
            .is_some_and(LightmapStreamState::needs_uploads)
    }

    /// Grow the streamed pools on the renderer's upload thread.
    pub(crate) fn attach_stream_uploads(&mut self, uploads: crate::render::UploadSubmitter) {
        if let Some(stream) = self.stream.as_mut() {
            stream.attach_uploads(uploads);
        }
    }

    /// Build the streamed pools' batches on the renderer's stream thread.
    pub(crate) fn attach_stream(
        &mut self,
        thread: &crate::render::stream_thread::StreamThread,
        rank: &crate::render::stream_thread::LaneRank,
    ) {
        if let Some(stream) = self.stream.as_mut() {
            stream.attach_stream(thread, rank);
        }
    }

    /// What the streamed pools' last drain did that the frame bounds.
    pub(crate) fn last_drain_work(&self) -> Option<LightmapDrainWork> {
        self.stream.as_ref().map(LightmapStreamState::drain_work)
    }

    /// Drop the streamed pools' batches out, and what they replaced: no later
    /// drain lands or releases any. A generation a refused drain swapped in
    /// binds here, so nothing still reads the one that goes.
    pub(crate) fn drop_stream_batches(&mut self, device: &GpuDevice) {
        if let Some(stream) = self.stream.as_mut() {
            let effects = stream.drop_batches();
            self.bind_replaced(device, effects);
        }
    }

    /// When the streamed pools' batches land.
    pub(crate) fn set_stream_landing_policy(
        &mut self,
        policy: crate::render::uploads::stream_landing::LandingPolicy,
    ) {
        if let Some(stream) = self.stream.as_mut() {
            stream.set_landing_policy(policy);
        }
    }

    /// How a size change of the streamed pools holds the level, and whether
    /// one sized apart may begin, from now on.
    pub(crate) fn hold_stream_growth(&mut self, hold: GrowthHold) {
        if let Some(stream) = self.stream.as_mut() {
            stream.hold_growth(hold);
        }
    }

    pub(crate) fn permit_stream_growth(&mut self, permitted: bool) {
        if let Some(stream) = self.stream.as_mut() {
            stream.permit_growth(permitted);
        }
    }

    /// The streamed pools while they can change size: `None` for a level that
    /// does not stream, and once its streaming declined.
    pub(crate) fn resizable_stream(&self) -> Option<&LightmapStreamState> {
        self.stream.as_ref().filter(|stream| stream.may_resize())
    }

    pub(crate) fn resizable_stream_mut(&mut self) -> Option<&mut LightmapStreamState> {
        self.stream.as_mut().filter(|stream| stream.may_resize())
    }

    /// Counters of the streamed pool, `None` when the level does not stream.
    pub(crate) fn stream_counters(&self) -> Option<LightmapStreamCounters> {
        self.stream.as_ref().map(LightmapStreamState::counters)
    }

    /// Whether a streamed pool leaves wanted blocks out for want of device
    /// room; `None` when the level does not stream.
    pub(crate) fn stream_past_device_limit(&self) -> Option<bool> {
        self.stream
            .as_ref()
            .map(LightmapStreamState::past_device_limit)
    }

    /// Staging buffers the streamed drain's pool has created; `None` when
    /// the level does not stream its blocks.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn stream_staging_buffers_created(&self) -> Option<u64> {
        self.stream
            .as_ref()
            .map(LightmapStreamState::staging_buffers_created)
    }

    /// The streamed pools as memory pool rows; none when the level does not
    /// stream its blocks.
    pub(crate) fn stream_pool_rows(
        &self,
        read: postretro_memory::HighWaterRead,
    ) -> Vec<postretro_memory::Pool> {
        self.stream
            .as_ref()
            .map_or_else(Vec::new, |stream| stream.pool_rows(read))
    }

    /// Bytes of both pools' replaced generations awaiting release.
    pub(crate) fn retiring_bytes(&self) -> u64 {
        self.stream
            .as_ref()
            .map_or(0, LightmapStreamState::retiring_bytes)
    }

    /// Execute one streamed drain. When either pool's generation is replaced,
    /// group 4 rebinds over both pools' live textures and the static meter rows
    /// follow them; group 6 rebinds with it where the block table went too.
    /// Returns whether the byte meter changed. An error carries no flag, but a
    /// retirement the drain released before failing stands, so
    /// [`Self::retiring_bytes`] shows it.
    pub(crate) fn drain_streaming(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        batch: LightmapDrainBatch,
    ) -> Result<(LightmapDrainOutcome, bool), LightmapResidencyDrainError> {
        let stream = self
            .stream
            .as_mut()
            .ok_or(LightmapResidencyDrainError::NotStreaming)?;
        let (outcome, effects) = stream.drain(device, queue, batch)?;
        self.bind_replaced(device, effects);
        Ok((outcome, effects.meter_changed))
    }

    /// [`LightmapStreamState::advance_awaited_resize`], bound as a drain's.
    /// Returns whether the byte meter changed.
    pub(crate) fn advance_awaited_resize(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        left: LightmapLeft,
    ) -> Result<bool, LightmapResidencyDrainError> {
        let Some(stream) = self.resizable_stream_mut() else {
            return Ok(false);
        };
        let effects = stream.advance_awaited_resize(device, queue, left)?;
        self.bind_replaced(device, effects);
        Ok(effects.meter_changed)
    }

    /// Put streamed pools a drain has reached back as the level's install left
    /// them, in new textures and a new block table. Returns whether it had to:
    /// the meter rows follow. The old textures live until the GPU is done with
    /// them. Whatever was asked of the pools' sizes is forgotten either way.
    pub(crate) fn restore_first_generation(
        &mut self,
        device: &GpuDevice,
        writes: &dyn crate::render::queue_writes::QueueWrites,
    ) -> bool {
        let Some(stream) = self.stream.as_mut() else {
            return false;
        };
        if stream.is_as_installed() {
            stream.forget_requests();
            return false;
        }
        *stream = stream.rebuilt(device, writes);
        let everything = DrainEffects {
            pool_replaced: true,
            table_replaced: true,
            meter_changed: true,
        };
        self.bind_replaced(device, everything);
        true
    }

    /// Rebind what a drain or a restore replaced, all of it before anything
    /// draws: group 4 over both pools' live textures, their static meter rows
    /// following, and group 6 over the live block table. A drain that swapped
    /// and was then refused leaves both groups on what they held, which still
    /// agrees; the next one that succeeds rebinds both.
    fn bind_replaced(&mut self, device: &GpuDevice, effects: DrainEffects) {
        let Some(stream) = self.stream.as_ref() else {
            return;
        };
        if effects.table_replaced {
            self.block_table_bind_group =
                bind_block_table(device, &self.block_table_layout, stream.table());
        }
        if !effects.pool_replaced {
            return;
        }
        let [irradiance_row, direction_row, shadowmask_row] = &mut self.residency;
        refresh_row(irradiance_row, stream.irradiance());
        refresh_row(direction_row, stream.direction());
        if let Some(shadowmask) = stream.shadowmask() {
            refresh_row(shadowmask_row, shadowmask);
        }
        // With no mask pool texture the install's placeholder stays bound.
        let shadowmask = stream
            .shadowmask()
            .or(self.streamed_shadowmask_placeholder.as_ref())
            .expect("a streamed pool without a mask texture keeps its placeholder");
        self.bind_group =
            self.group4
                .bind(device, stream.irradiance(), stream.direction(), shadowmask);
    }

    #[cfg(test)]
    pub(crate) fn streamed_table(&self) -> Option<&wgpu::Buffer> {
        self.stream.as_ref().map(|stream| &**stream.table())
    }

    #[cfg(test)]
    pub(crate) fn stream_state(&self) -> Option<&LightmapStreamState> {
        self.stream.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn stream_state_mut(&mut self) -> Option<&mut LightmapStreamState> {
        self.stream.as_mut()
    }
}

fn bind_block_table(
    device: &GpuDevice,
    layout: &wgpu::BindGroupLayout,
    table: &GpuBuffer,
) -> wgpu::BindGroup {
    device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Lightmap Block Table Bind Group"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: BIND_BLOCK_TABLE,
            resource: table.as_entire_binding(),
        }],
    })
}

fn table_buffer(device: &GpuDevice, table: &[u8]) -> GpuBuffer {
    // `COPY_DST` leaves room for per-entry residency writes; only a streamed
    // pool's drains write it after install.
    device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Lightmap Block Table"),
        contents: table,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
}

/// Re-read a meter row's bytes and shape from the texture now bound in its
/// place; its name, sources and state stand.
fn refresh_row(row: &mut ResidencyAllocation, texture: &wgpu::Texture) {
    let fresh = texture_row(row.name, texture, &[], row.state);
    row.bytes = fresh.bytes;
    row.shape = fresh.shape;
}

/// A row cites its section whenever the level supplied it, as the SH ledger's
/// rows do — including a Fallback row whose section was rejected.
fn section_source(section: SectionId, section_present: bool) -> Vec<u16> {
    if section_present {
        vec![section as u16]
    } else {
        Vec::new()
    }
}
