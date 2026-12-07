// Direct SH compose passes: the promotion-free direct atlas and the promotion
// handoff atlas, plus optional animated-direct addition.
// See: context/lib/rendering_pipeline.md §4 (Promoted static lights), §7.1

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice};
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_render_cpu::frame_uniforms::LightTermMask;
use postretro_render_cpu::sh_compose::{ComposeGridParams, DYNAMIC_COMPOSE_GRID_DIMS_SIZE};
use postretro_render_cpu::sh_volume::LEGACY_SH_PHYSICAL_TILE_STRIDE;

use super::animated_direct_sh_compose::{
    AnimatedDirectShComposePipeline, AnimatedDirectShComposePipelines,
    AnimatedDirectShDebugOverride, AnimatedDirectShPassViews, build_animated_direct_pass,
};
use super::direct_sh_compose_carrier::DirectPromotionStorage;
use super::direct_sh_resources::{DirectAtlasLayout, DirectShResources};
use super::install_pipelines::new_install_compute_pipeline;
use super::mover_channel::{BIND_MOVER_CHANNEL, MOVER_CHANNEL_WGSL};
use super::renderer_types::PromotedBakedLightState;
use super::residency::{ResidencyAllocationState, source_ids};
use super::sh_allocation::{
    ShAllocationKind, buffer_allocation, probe_indirection_storage_payload,
};
#[cfg(test)]
use super::sh_compose_dispatch::should_dispatch as direct_compose_should_dispatch;
use super::sh_compose_dispatch::{
    DynamicComposeDispatch, build_dynamic_compose_grid_upload, should_dispatch,
};
use super::sh_indirection::WGSL_DECODE_HELPER;
use super::sh_residency::ShAllocationLedger;
use super::sh_volume::AnimatedLightBuffers;

pub(super) const BIND_BASE_SAMPLER: u32 = 2;
/// Both passes write the promotion handoff atlas (or Pass A's intermediate) at
/// binding 1 and the promotion-free direct atlas here.
pub(super) const BIND_DIRECT_ATLAS_OUTPUT: u32 = 4;
pub(super) const BIND_DELTA_SUBBLOCKS: u32 = 20;
pub(super) const BIND_AFFINITY_OFFSETS: u32 = 21;
pub(super) const BIND_ANIMATION_DESCRIPTORS: u32 = 22;
pub(super) const BIND_ANIMATION_SAMPLES: u32 = 23;
pub(super) const BIND_AFFINITY_LIGHTS: u32 = 24;
const BIND_SELECTION_WEIGHTS: u32 = 26;
const BIND_DEBUG_OVERRIDE: u32 = 27;
pub(super) const BIND_DELTA_COMPACTION_META: u32 = 28;
/// Bindings 0..=28 are the existing Pass-A contract; append the private
/// per-frame mask instead of changing any established binding.
const BIND_FRAME_LIGHT_TERM_MASK: u32 = 29;
/// Load-derived id-34 indirection words shared by both direct-compose passes.
/// They gate reconstruction and select each pass's stored output slot.
pub(super) const BIND_PROBE_INDIRECTION: u32 = 30;
const DEBUG_OVERRIDE_SIZE: usize = 32;
/// WGSL `DirectComposeParams`: mask at byte 0, the load-fixed
/// `store_promotion_free` flag at byte 4, then two u32 pads.
const DIRECT_COMPOSE_PARAMS_SIZE: usize = 16;
const _: () = assert!(DIRECT_COMPOSE_PARAMS_SIZE == 16);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DirectShDebugOverride {
    pub enabled: bool,
    pub selection_index: u32,
    pub weight: f32,
}

impl Default for DirectShDebugOverride {
    fn default() -> Self {
        Self {
            enabled: false,
            selection_index: 0,
            weight: 0.0,
        }
    }
}

impl DirectShDebugOverride {
    pub fn active(self) -> bool {
        self.enabled && self.weight > 0.0
    }
}

pub(super) struct DirectShComposeDebugOverrides {
    pub(super) promotion: DirectShDebugOverride,
    pub(super) animated: AnimatedDirectShDebugOverride,
}

pub(super) struct DirectShComposeTimestampWrites<'a> {
    pub(super) promotion: Option<wgpu::ComputePassTimestampWrites<'a>>,
    pub(super) animated: Option<wgpu::ComputePassTimestampWrites<'a>>,
}

/// Inputs captured once for both direct-compose passes during scene recording.
/// Keeping them together prevents Pass A's private mask from drifting from
/// Pass B's shared group-0 snapshot.
pub(super) struct DirectShComposeFrameInputs<'a> {
    pub(super) uniform_bind_group: &'a wgpu::BindGroup,
    pub(super) active: bool,
    pub(super) light_term_mask: LightTermMask,
    pub(super) debug_overrides: DirectShComposeDebugOverrides,
    /// Raw `AnimatedBakedLights` states. Binding 26 packs their complementary
    /// effective promotion factors without ever compacting the namespace;
    /// detached states retain the full baked delta.
    pub(super) animated_promotion_states: &'a [PromotedBakedLightState],
    /// Some mover's t′ moved since the last encoded compose (mover state
    /// lighting). Never a light change.
    pub(super) mover_state_changed: bool,
    pub(super) timestamp_writes: DirectShComposeTimestampWrites<'a>,
}

/// The direct-compose passes' device-only half: the promotion pass and the
/// section-45 animated-add pass, built once per renderer (see
/// `InstallPipelines`). Level halves hold clones of these handles.
#[derive(Clone)]
pub(crate) struct DirectShComposePipelines {
    promotion_layout: wgpu::BindGroupLayout,
    promotion: wgpu::ComputePipeline,
    animated: AnimatedDirectShComposePipelines,
}

impl DirectShComposePipelines {
    pub(crate) fn new(
        device: &GpuDevice,
        uniform_bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let promotion_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Direct SH Compose BGL"),
            entries: &promotion_compose_bgl_entries(),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Direct SH Compose Pipeline Layout"),
            bind_group_layouts: &[Some(&promotion_layout)],
            immediate_size: 0,
        });
        let shader_source = [
            include_str!("../shaders/direct_sh_compose.wgsl"),
            "\n",
            MOVER_CHANNEL_WGSL,
            "\n",
            WGSL_DECODE_HELPER,
        ]
        .concat();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Direct SH Compose Shader"),
            source: wgpu::ShaderSource::Wgsl(shader_source.into()),
        });
        let promotion = new_install_compute_pipeline(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("Direct SH Compose Pipeline"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some("compose_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            },
        );
        Self {
            promotion_layout,
            promotion,
            animated: AnimatedDirectShComposePipelines::new(device, uniform_bind_group_layout),
        }
    }

    #[cfg(test)]
    pub(crate) fn promotion_pipeline(&self) -> &wgpu::ComputePipeline {
        &self.promotion
    }
}

struct DirectShComposePipeline {
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    /// Adapter-bounded rows of the flattened affinity grid for Pass A.
    dispatches: Vec<DynamicComposeDispatch>,
    debug_override_buffer: GpuBuffer,
    /// Pass A has no shared group-0 binding, so this mirrors that group's
    /// frame snapshot in a private uniform.
    light_term_mask_buffer: GpuBuffer,
    /// The delta, compaction, affinity, indirection, grid and mover channel
    /// buffers `bind_group` binds, held so their rows live as long as it does.
    _buffers: [GpuBuffer; 7],
    /// Case 1 writes the promotion-free atlas from Pass A; Case 2 leaves it to
    /// Pass B.
    stores_promotion_free: bool,
    pending_copy_through: bool,
    was_active: bool,
    /// The mask snapshot that produced the currently composed atlas.
    last_composed_mask: LightTermMask,
    last_debug_override_bytes: [u8; DEBUG_OVERRIDE_SIZE],
    /// Present only for section-45 maps. Case 1 retains exactly one pass and
    /// writes both final atlases directly.
    animated_add: Option<AnimatedDirectShComposePipeline>,
}

/// Inputs shared by the promotion compute-pass constructor. They are one
/// level-load transaction: GPU resources, baked inputs, and residency
/// bookkeeping must stay in lockstep when the pass is built.
struct PromotionPassInputs<'a> {
    device: &'a GpuDevice,
    pipelines: &'a DirectShComposePipelines,
    direct: &'a DirectShResources,
    probe_indirection_words: &'a [u32],
    delta: Option<&'a DirectShDeltaVolumesSection>,
    weights_buffer: &'a wgpu::Buffer,
    /// Id 57's table and the frame's mover t′, shared by both passes.
    mover_channel: &'a GpuBuffer,
    direct_delta_present: bool,
    sh_section_present: bool,
    ledger: &'a mut ShAllocationLedger,
}

pub(crate) struct DirectShComposeResources {
    pipeline: Option<DirectShComposePipeline>,
}

impl DirectShComposeResources {
    pub fn disabled() -> Self {
        Self { pipeline: None }
    }

    /// The promotion pipeline this level's compose binds, `None` when disabled.
    #[cfg(test)]
    pub(crate) fn promotion_pipeline(&self) -> Option<&wgpu::ComputePipeline> {
        self.pipeline.as_ref().map(|pass| &pass.pipeline)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &GpuDevice,
        direct: &DirectShResources,
        animation: &AnimatedLightBuffers,
        probe_indirection_words: &[u32],
        delta: Option<&DirectShDeltaVolumesSection>,
        animated_delta: Option<&AnimatedDirectShDeltaVolumesSection>,
        weights_buffer: &wgpu::Buffer,
        mover_channel: &GpuBuffer,
        pipelines: &DirectShComposePipelines,
        sh_section_present: bool,
        ledger: &mut ShAllocationLedger,
    ) -> Self {
        let direct_delta_present = delta.is_some();
        match animated_delta {
            // Case 2 is selected only at level load from section presence.
            Some(animated_delta) => Self::new_case2(
                device,
                direct,
                animation,
                probe_indirection_words,
                delta,
                animated_delta,
                weights_buffer,
                mover_channel,
                pipelines,
                direct_delta_present,
                sh_section_present,
                ledger,
            ),
            // Section 45 absent: Pass A still performs base copy-through so
            // the static-direct mask works even without promotion deltas.
            None => Self::new_case1(PromotionPassInputs {
                device,
                pipelines,
                direct,
                probe_indirection_words,
                delta,
                weights_buffer,
                mover_channel,
                direct_delta_present,
                sh_section_present,
                ledger,
            }),
        }
    }

    fn new_case1(mut inputs: PromotionPassInputs<'_>) -> Self {
        if !inputs.direct.has_direct_base {
            return Self::disabled();
        }
        inputs.delta = inputs
            .delta
            .filter(|delta| !delta.affinity_lights.is_empty());
        let Some(handoff_storage_view) = inputs.direct.handoff_storage_view.as_ref() else {
            return Self::disabled();
        };
        let Some(atlas_storage_view) = inputs.direct.atlas_storage_view.as_ref() else {
            return Self::disabled();
        };
        let Some(layout) = inputs.direct.compose_layout else {
            return Self::disabled();
        };
        let selected_light_count = inputs.delta.map_or(0, |delta| delta.affinity_lights.len());
        let pipeline = build_promotion_pass(
            layout,
            PromotionPassOutputs {
                handoff: handoff_storage_view,
                promotion_free: atlas_storage_view,
                stores_promotion_free: true,
            },
            inputs,
        );

        log::info!(
            "[Renderer] Direct SH compose: {} selected-light CSR entr(y/ies), atlas {}×{}",
            selected_light_count,
            layout.atlas_dimensions[0],
            layout.atlas_dimensions[1],
        );

        Self {
            pipeline: Some(pipeline),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn new_case2(
        device: &GpuDevice,
        direct: &DirectShResources,
        animation: &AnimatedLightBuffers,
        probe_indirection_words: &[u32],
        delta: Option<&DirectShDeltaVolumesSection>,
        animated_delta: &AnimatedDirectShDeltaVolumesSection,
        weights_buffer: &wgpu::Buffer,
        mover_channel: &GpuBuffer,
        pipelines: &DirectShComposePipelines,
        direct_delta_present: bool,
        sh_section_present: bool,
        ledger: &mut ShAllocationLedger,
    ) -> Self {
        let Some(intermediate_storage_view) = direct.intermediate_storage_view.as_ref() else {
            return Self::disabled();
        };
        let Some(intermediate_sampled_view) = direct.intermediate_sampled_view.as_ref() else {
            return Self::disabled();
        };
        let Some(handoff_storage_view) = direct.handoff_storage_view.as_ref() else {
            return Self::disabled();
        };
        let Some(atlas_storage_view) = direct.atlas_storage_view.as_ref() else {
            return Self::disabled();
        };
        let Some(layout) = direct.compose_layout else {
            return Self::disabled();
        };

        // In Case 2, Pass A accepts absent id35/id41 inputs through the
        // existing dummy base and empty CSR buffers, then writes the
        // intermediate that Pass B always consumes. Pass B writes both final
        // atlases, so Pass A leaves the promotion-free output untouched.
        let mut pass_a = build_promotion_pass(
            layout,
            PromotionPassOutputs {
                handoff: intermediate_storage_view,
                promotion_free: atlas_storage_view,
                stores_promotion_free: false,
            },
            PromotionPassInputs {
                device,
                pipelines,
                direct,
                probe_indirection_words,
                delta,
                weights_buffer,
                mover_channel,
                direct_delta_present,
                sh_section_present,
                ledger,
            },
        );
        pass_a.animated_add = Some(build_animated_direct_pass(
            device,
            animation,
            layout,
            probe_indirection_words,
            animated_delta,
            AnimatedDirectShPassViews {
                intermediate_sampled: intermediate_sampled_view,
                base_sampled: &direct.base_atlas_view,
                handoff_storage: handoff_storage_view,
                promotion_free_storage: atlas_storage_view,
            },
            &pipelines.animated,
            mover_channel,
            sh_section_present,
            ledger,
        ));

        log::info!(
            "[Renderer] Direct SH compose: Case 2, {} animated-light CSR entr(y/ies), atlas {}×{}",
            animated_delta.affinity_lights.len(),
            layout.atlas_dimensions[0],
            layout.atlas_dimensions[1],
        );

        Self {
            pipeline: Some(pass_a),
        }
    }

    /// Encode both passes when an input moved. Returns whether it encoded,
    /// so the caller commits the mover-state trigger only after an encode.
    pub fn dispatch_if_needed(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        frame: DirectShComposeFrameInputs<'_>,
    ) -> bool {
        let DirectShComposeFrameInputs {
            uniform_bind_group,
            active,
            light_term_mask: frame_light_term_mask,
            debug_overrides,
            animated_promotion_states,
            mover_state_changed,
            timestamp_writes,
        } = frame;
        let Some(pipeline) = self.pipeline.as_mut() else {
            return false;
        };

        let debug_bytes = debug_override_bytes(debug_overrides.promotion);
        if debug_bytes != pipeline.last_debug_override_bytes {
            queue.write_buffer(&pipeline.debug_override_buffer, 0, &debug_bytes);
            pipeline.last_debug_override_bytes = debug_bytes;
        }
        if let Some(animated_add) = pipeline.animated_add.as_mut() {
            let animated_light_scale_bytes =
                debug_overrides.animated.bytes(animated_promotion_states);
            if animated_light_scale_bytes != animated_add.last_animated_light_scale_bytes {
                queue.write_buffer(
                    &animated_add.animated_light_scale_buffer,
                    0,
                    &animated_light_scale_bytes,
                );
                animated_add.last_animated_light_scale_bytes = animated_light_scale_bytes;
            }
        }

        // The whole atlas recomposes on a mover-state change too; the
        // streamed planner narrows that to the travelling mover's rows.
        if !should_dispatch(
            active,
            pipeline.pending_copy_through,
            pipeline.was_active,
            frame_light_term_mask,
            pipeline.last_composed_mask,
        ) && !mover_state_changed
        {
            return false;
        }

        // Keep Pass A's private input coherent with Pass B's group-0 input.
        // This applies to the initial copy-through too, never relying on the
        // construction-time default mask.
        let light_term_mask_bytes =
            direct_compose_params_bytes(frame_light_term_mask, pipeline.stores_promotion_free);
        queue.write_buffer(&pipeline.light_term_mask_buffer, 0, &light_term_mask_bytes);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Direct SH Compose"),
                timestamp_writes: timestamp_writes.promotion,
            });
            pass.set_pipeline(&pipeline.pipeline);
            for dispatch in &pipeline.dispatches {
                pass.set_bind_group(0, &pipeline.bind_group, &[dispatch.dynamic_offset]);
                pass.dispatch_workgroups(dispatch.workgroup_count, 1, 1);
            }
        }
        if let Some(animated_add) = &pipeline.animated_add {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Animated Direct SH Compose"),
                timestamp_writes: timestamp_writes.animated,
            });
            pass.set_pipeline(&animated_add.pipeline);
            pass.set_bind_group(0, uniform_bind_group, &[]);
            for dispatch in &animated_add.dispatches {
                pass.set_bind_group(1, &animated_add.bind_group, &[dispatch.dynamic_offset]);
                pass.dispatch_workgroups(dispatch.workgroup_count, 1, 1);
            }
        }
        pipeline.pending_copy_through = false;
        pipeline.was_active = active;
        pipeline.last_composed_mask = frame_light_term_mask;
        true
    }
}

/// Pass A's two storage outputs. `handoff` is the final promotion handoff
/// atlas in Case 1 and Pass B's intermediate in Case 2.
struct PromotionPassOutputs<'a> {
    handoff: &'a wgpu::TextureView,
    promotion_free: &'a wgpu::TextureView,
    stores_promotion_free: bool,
}

fn build_promotion_pass(
    layout: DirectAtlasLayout,
    outputs: PromotionPassOutputs<'_>,
    inputs: PromotionPassInputs<'_>,
) -> DirectShComposePipeline {
    let PromotionPassInputs {
        device,
        pipelines,
        direct,
        probe_indirection_words,
        delta,
        weights_buffer,
        mover_channel,
        direct_delta_present,
        sh_section_present,
        ledger,
    } = inputs;
    let storage = DirectPromotionStorage::new(delta, layout.grid_dimensions);
    // The instrumentation covers both cases. The promotion pass binds only
    // id-41 storage; runtime weights and Case 2's id-45 pass are excluded.
    #[cfg(feature = "dev-tools")]
    storage.log_footprint();
    let DirectPromotionStorage { buffers, payloads } = storage;

    let delta_subblocks_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Delta Subblocks (f16)"),
        contents: &payloads.delta_subblocks.contents,
        usage: payloads.delta_subblocks.allocation.usage,
    });
    let delta_compaction_meta_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Delta Compaction Meta"),
        contents: &payloads.compaction_metadata.contents,
        usage: payloads.compaction_metadata.allocation.usage,
    });
    let affinity_offsets_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Affinity Offsets"),
        contents: &payloads.affinity_offsets.contents,
        usage: payloads.affinity_offsets.allocation.usage,
    });
    let affinity_lights_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Affinity Lights"),
        contents: &payloads.affinity_lights.contents,
        usage: payloads.affinity_lights.allocation.usage,
    });
    let probe_indirection = probe_indirection_storage_payload(
        ShAllocationKind::DirectComposeProbeIndirection,
        probe_indirection_words,
    );
    let delta_sources = source_ids([direct_delta_present.then_some(41)]);
    let probe_sources = source_ids([sh_section_present.then_some(34)]);
    let grid_sources = source_ids([
        direct.has_direct_base.then_some(35),
        (!direct.has_direct_base && sh_section_present).then_some(34),
        direct_delta_present.then_some(41),
    ]);
    ledger.record_buffer(
        payloads.delta_subblocks.allocation,
        &delta_sources,
        !direct_delta_present,
        if direct_delta_present {
            ResidencyAllocationState::Data
        } else {
            ResidencyAllocationState::Dummy
        },
    );
    ledger.record_buffer(
        payloads.compaction_metadata.allocation,
        &delta_sources,
        !direct_delta_present,
        if direct_delta_present {
            ResidencyAllocationState::Data
        } else {
            ResidencyAllocationState::Dummy
        },
    );
    ledger.record_buffer(
        payloads.affinity_offsets.allocation,
        &delta_sources,
        !direct_delta_present,
        if direct_delta_present {
            ResidencyAllocationState::Data
        } else {
            ResidencyAllocationState::Dummy
        },
    );
    ledger.record_buffer(
        payloads.affinity_lights.allocation,
        &delta_sources,
        !direct_delta_present,
        if direct_delta_present {
            ResidencyAllocationState::Data
        } else {
            ResidencyAllocationState::Dummy
        },
    );
    ledger.record_buffer(
        probe_indirection.allocation,
        &probe_sources,
        true,
        if sh_section_present {
            ResidencyAllocationState::Data
        } else {
            ResidencyAllocationState::Dummy
        },
    );
    let probe_indirection_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Probe Indirection"),
        contents: &probe_indirection.contents,
        usage: probe_indirection.allocation.usage,
    });

    let device_limits = device.limits();
    // Level data cannot reach the `expect` below. `layout` exists only for a
    // volume that passed `check_sh_volume`, whose compose-grid check runs
    // this builder's arithmetic (`dynamic_compose_grid_fits`, held equal by
    // `dynamic_compose_grid_fits_matches_the_upload_builder`) over
    // ceil(grid / 4); the loader pins id 35's grid to id 34's and id 41's
    // `affinity_dims` to ceil(grid / 4) (`DirectShDeltaAffinityDimsMismatch`).
    let grid_upload = build_dynamic_compose_grid_upload(
        ComposeGridParams {
            grid_dimensions: layout.grid_dimensions,
            atlas_dimensions: layout.atlas_dimensions,
            tile_dimension: layout.tile_dimension,
            tile_border: layout.tile_border,
            atlas_tiles_per_row: layout.atlas_tiles_per_row,
            tiles_per_layer: layout.tiles_per_layer,
            atlas_layer_count: layout.atlas_layer_count,
            affinity_dims: buffers.affinity_dims,
            // Both legacy compact-atlas tail words repeat the stored-tile
            // atlas geometry. The fixed 64-byte prefix remains unchanged.
            compact_atlas_tiles_per_row: layout.atlas_tiles_per_row,
            compact_atlas_tiles_per_layer: layout.tiles_per_layer,
        },
        LEGACY_SH_PHYSICAL_TILE_STRIDE,
        device_limits.max_compute_workgroups_per_dimension,
        device_limits.min_uniform_buffer_offset_alignment,
        device_limits.max_buffer_size,
    )
    .expect("validated SH affinity dimensions must fit adapter-bounded compose ranges");
    let grid_allocation = buffer_allocation(
        ShAllocationKind::DirectComposeGrid,
        &grid_upload.bytes,
        wgpu::BufferUsages::UNIFORM,
    );
    ledger.record_buffer(
        grid_allocation,
        &grid_sources,
        grid_sources.is_empty(),
        ResidencyAllocationState::Data,
    );
    let grid_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Grid Dims"),
        contents: &grid_upload.bytes,
        usage: grid_allocation.usage,
    });
    let debug_override_bytes = debug_override_bytes(DirectShDebugOverride::default());
    let debug_override_allocation = buffer_allocation(
        ShAllocationKind::DirectComposeDebugOverride,
        &debug_override_bytes,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    ledger.record_buffer(
        debug_override_allocation,
        &[],
        true,
        ResidencyAllocationState::Data,
    );
    let debug_override_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Debug Override"),
        contents: &debug_override_bytes,
        usage: debug_override_allocation.usage,
    });
    let initial_light_term_mask_bytes =
        direct_compose_params_bytes(LightTermMask::ALL, outputs.stores_promotion_free);
    let light_term_mask_allocation = buffer_allocation(
        ShAllocationKind::DirectComposeLightTermMask,
        &initial_light_term_mask_bytes,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    ledger.record_buffer(
        light_term_mask_allocation,
        &[],
        true,
        ResidencyAllocationState::Data,
    );
    let light_term_mask_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Direct SH Compose Frame Light-Term Mask"),
        contents: &initial_light_term_mask_bytes,
        usage: light_term_mask_allocation.usage,
    });

    // Non-filtering (nearest) sampler for the BC6H base atlas point-fetch.
    let base_sampler = nearest_sampler(device, "Direct SH Compose Base Atlas Sampler");
    let bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Direct SH Compose Bind Group"),
        layout: &pipelines.promotion_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&direct.base_atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: BIND_BASE_SAMPLER,
                resource: wgpu::BindingResource::Sampler(&base_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(outputs.handoff),
            },
            wgpu::BindGroupEntry {
                binding: BIND_DIRECT_ATLAS_OUTPUT,
                resource: wgpu::BindingResource::TextureView(outputs.promotion_free),
            },
            wgpu::BindGroupEntry {
                binding: 18,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &grid_buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(DYNAMIC_COMPOSE_GRID_DIMS_SIZE as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: BIND_DELTA_SUBBLOCKS,
                resource: delta_subblocks_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_DELTA_COMPACTION_META,
                resource: delta_compaction_meta_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_AFFINITY_OFFSETS,
                resource: affinity_offsets_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_AFFINITY_LIGHTS,
                resource: affinity_lights_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_SELECTION_WEIGHTS,
                resource: weights_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_DEBUG_OVERRIDE,
                resource: debug_override_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_FRAME_LIGHT_TERM_MASK,
                resource: light_term_mask_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_PROBE_INDIRECTION,
                resource: probe_indirection_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_MOVER_CHANNEL,
                resource: mover_channel.as_entire_binding(),
            },
        ],
    });

    DirectShComposePipeline {
        pipeline: pipelines.promotion.clone(),
        bind_group,
        dispatches: grid_upload.dispatches,
        debug_override_buffer,
        light_term_mask_buffer,
        _buffers: [
            delta_subblocks_buffer,
            delta_compaction_meta_buffer,
            affinity_offsets_buffer,
            affinity_lights_buffer,
            probe_indirection_buffer,
            grid_buffer,
            mover_channel.clone(),
        ],
        stores_promotion_free: outputs.stores_promotion_free,
        pending_copy_through: true,
        was_active: false,
        last_composed_mask: LightTermMask::ALL,
        last_debug_override_bytes: debug_override_bytes,
        animated_add: None,
    }
}

pub(super) fn nearest_sampler(device: &GpuDevice, label: &str) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

fn promotion_compose_bgl_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
        texture_bgl_entry(0),
        sampler_bgl_entry(BIND_BASE_SAMPLER),
        storage_texture_bgl_entry(1),
        storage_texture_bgl_entry(BIND_DIRECT_ATLAS_OUTPUT),
        dynamic_compose_grid_bgl_entry(),
        storage_bgl_entry(BIND_DELTA_SUBBLOCKS),
        storage_bgl_entry(BIND_DELTA_COMPACTION_META),
        storage_bgl_entry(BIND_AFFINITY_OFFSETS),
        storage_bgl_entry(BIND_AFFINITY_LIGHTS),
        storage_bgl_entry(BIND_SELECTION_WEIGHTS),
        uniform_bgl_entry(BIND_DEBUG_OVERRIDE),
        direct_compose_params_bgl_entry(),
        storage_bgl_entry(BIND_PROBE_INDIRECTION),
        storage_bgl_entry(BIND_MOVER_CHANNEL),
    ]
}

fn direct_compose_params_bgl_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: BIND_FRAME_LIGHT_TERM_MASK,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(DIRECT_COMPOSE_PARAMS_SIZE as u64),
        },
        count: None,
    }
}

pub(super) fn texture_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn sampler_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
        count: None,
    }
}

pub(super) fn storage_texture_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba16Float,
            view_dimension: wgpu::TextureViewDimension::D2Array,
        },
        count: None,
    }
}

pub(super) fn uniform_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn dynamic_compose_grid_bgl_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 18,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(DYNAMIC_COMPOSE_GRID_DIMS_SIZE as u64),
        },
        count: None,
    }
}

pub(super) fn storage_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn debug_override_bytes(value: DirectShDebugOverride) -> [u8; DEBUG_OVERRIDE_SIZE] {
    let mut bytes = [0u8; DEBUG_OVERRIDE_SIZE];
    bytes[0..4].copy_from_slice(&(value.enabled as u32).to_ne_bytes());
    bytes[4..8].copy_from_slice(&value.selection_index.to_ne_bytes());
    bytes[16..20].copy_from_slice(&value.weight.clamp(0.0, 1.0).to_ne_bytes());
    bytes
}

pub(super) fn direct_compose_params_bytes(
    mask: LightTermMask,
    stores_promotion_free: bool,
) -> [u8; DIRECT_COMPOSE_PARAMS_SIZE] {
    let mut bytes = [0u8; DIRECT_COMPOSE_PARAMS_SIZE];
    bytes[0..4].copy_from_slice(&mask.bits().to_ne_bytes());
    bytes[4..8].copy_from_slice(&u32::from(stores_promotion_free).to_ne_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::delta_sh_volumes::DELTA_TILE_TEXEL_F16_COUNT;

    #[cfg(feature = "dev-tools")]
    use log::Level;
    #[cfg(feature = "dev-tools")]
    use postretro_level_format::delta_sh_volumes::{
        AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE, PROBES_PER_CELL,
    };
    #[cfg(feature = "dev-tools")]
    use postretro_level_format::octahedral::{
        DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
    };
    #[cfg(feature = "dev-tools")]
    use postretro_render_cpu::sh_compose::ComposeStorageFootprint;
    #[cfg(feature = "dev-tools")]
    use postretro_test_log_capture::LogCapture;

    #[cfg(feature = "dev-tools")]
    fn direct_delta_fixture() -> DirectShDeltaVolumesSection {
        DirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            valid_probe_masks: vec![u64::MAX],
            cell_levels: vec![0u8; 1],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: vec![0; PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE],
        }
    }

    #[test]
    fn direct_compose_schedules_load_active_and_zero_transition() {
        assert!(direct_compose_should_dispatch(
            false,
            true,
            false,
            LightTermMask::ALL,
            LightTermMask::ALL,
        ));
        assert!(direct_compose_should_dispatch(
            true,
            false,
            false,
            LightTermMask::ALL,
            LightTermMask::ALL,
        ));
        assert!(direct_compose_should_dispatch(
            false,
            false,
            true,
            LightTermMask::ALL,
            LightTermMask::ALL,
        ));
        assert!(!direct_compose_should_dispatch(
            false,
            false,
            false,
            LightTermMask::ALL,
            LightTermMask::ALL,
        ));
    }

    #[test]
    fn all_delta_compose_shaders_derive_rgb_stride_and_select_odd_half_parity() {
        assert_eq!(DELTA_TILE_TEXEL_F16_COUNT, 3);
        let shaders = [
            ("id 41", include_str!("../shaders/direct_sh_compose.wgsl")),
            ("id 27", include_str!("../shaders/sh_compose.wgsl")),
            (
                "id 45",
                include_str!("../shaders/animated_direct_sh_compose.wgsl"),
            ),
        ];

        for (label, source) in shaders {
            assert!(
                source.contains("let texel_f16_count = grid.delta_probe_f16_stride")
                    && source.contains("/ (grid.tile_dimension * grid.tile_dimension);")
                    && source.contains("+ texel_index * texel_f16_count;"),
                "{label} must derive its texel multiplier from the format-fed probe stride",
            );
            assert!(
                source.contains("(half_base & 1u) != 0u")
                    && source.contains("vec3<f32>(first.x, first.y, second.x)")
                    && source.contains("vec3<f32>(first.y, second.x, second.y)"),
                "{label} must select RGB halves by packed-word parity",
            );
            assert!(
                !source.contains("texel_index * 4u"),
                "{label} must not retain the old RGBA texel stride",
            );
        }
    }

    #[test]
    fn delta_loader_and_upload_paths_add_no_payload_clone() {
        let loader = [
            include_str!("../../../level-loader/src/prl_loader/mod.rs"),
            include_str!("../../../level-loader/src/prl_loader/cell_draw_index.rs"),
            include_str!("../../../level-loader/src/prl_loader/cluster_directory.rs"),
            include_str!("../../../level-loader/src/prl_loader/entities.rs"),
            include_str!("../../../level-loader/src/prl_loader/geometry.rs"),
            include_str!("../../../level-loader/src/prl_loader/lighting.rs"),
            include_str!("../../../level-loader/src/prl_loader/lighting_sh.rs"),
            include_str!("../../../level-loader/src/prl_loader/spatial.rs"),
            include_str!("../../../level-loader/src/prl_loader/validation.rs"),
        ]
        .concat();
        for decode in [
            "DeltaShVolumesSection::from_bytes(&data)?",
            "AnimatedDirectShDeltaVolumesSection::from_bytes(&data)",
            "DirectShDeltaVolumesSection::from_bytes(&data)",
        ] {
            assert!(
                loader.contains(decode),
                "loader must decode through {decode}"
            );
        }
        for forbidden in [
            "delta_subblocks.clone()",
            "delta_subblocks.to_vec()",
            "delta_subblocks.to_owned()",
        ] {
            assert!(
                !loader.contains(forbidden),
                "the loader must not re-own a decoded delta payload via {forbidden}",
            );
        }

        let compose_builder = include_str!("../../../render-cpu/src/sh_compose.rs");
        let compose_builder_production = compose_builder
            .split("\n#[cfg(test)]\nmod tests")
            .next()
            .expect("render-cpu compose source has a production prefix");
        assert!(
            !compose_builder_production.contains("pub delta_subblocks: Vec<u16>"),
            "compose builders must return metadata without re-owning the format payload",
        );
        for forbidden in [
            ".delta_subblocks.clone()",
            ".delta_subblocks.to_vec()",
            ".delta_subblocks.to_owned()",
        ] {
            assert!(
                !compose_builder_production.contains(forbidden),
                "compose builders must not create an intermediate payload via {forbidden}",
            );
        }

        for (label, source, borrowed_payload) in [
            (
                "id 41",
                include_str!("direct_sh_compose_carrier.rs"),
                "delta.map_or(&[], |delta| delta.delta_subblocks.as_slice())",
            ),
            (
                "id 27",
                include_str!("sh_compose.rs"),
                "delta.map_or(&[], |delta| delta.delta_subblocks.as_slice())",
            ),
            (
                "id 45",
                include_str!("animated_direct_sh_compose.rs"),
                "animated_delta.delta_subblocks.as_slice()",
            ),
        ] {
            let production = source
                .split("\n#[cfg(test)]\nmod tests")
                .next()
                .expect("renderer source has a production prefix");
            assert!(
                production.contains(borrowed_payload),
                "{label} renderer must pass the borrowed format payload to the shared allocation description",
            );
            for forbidden in [
                "buffers.delta_subblocks",
                "delta_subblocks.clone()",
                "delta_subblocks.to_vec()",
                "delta_subblocks.to_owned()",
            ] {
                assert!(
                    !production.contains(forbidden),
                    "{label} renderer must not add an intermediate payload via {forbidden}",
                );
            }
        }
        assert!(
            include_str!("sh_allocation.rs").contains("u16_slice_to_bytes(delta_subblocks)"),
            "the shared allocation description must stage bytes from borrowed f16 payloads"
        );
    }

    #[test]
    fn direct_compose_mask_change_and_return_to_all_re_dirty() {
        // Ordering T1: the predicate compares against the last composed mask,
        // including when the newly selected value is the all-on default.
        let mut static_direct_off = LightTermMask::ALL;
        static_direct_off.set_enabled(LightTermMask::BAKED_DIRECT_STATIC, false);

        assert!(direct_compose_should_dispatch(
            false,
            false,
            false,
            static_direct_off,
            LightTermMask::ALL,
        ));
        assert!(direct_compose_should_dispatch(
            false,
            false,
            false,
            LightTermMask::ALL,
            static_direct_off,
        ));
    }

    #[test]
    fn direct_compose_mask_change_stays_dirty_until_a_world_dispatch_records_it() {
        // Ordering T8: a skipped non-world frame cannot consume this dirty state.
        let mut animated_direct_off = LightTermMask::ALL;
        animated_direct_off.set_enabled(LightTermMask::BAKED_DIRECT_ANIMATED, false);
        let last_composed_mask = LightTermMask::ALL;

        // A non-world frame does not call dispatch_if_needed, so this unchanged
        // stored value must still make the next world frame dispatch.
        assert!(direct_compose_should_dispatch(
            false,
            false,
            false,
            animated_direct_off,
            last_composed_mask,
        ));
        assert!(direct_compose_should_dispatch(
            false,
            false,
            false,
            animated_direct_off,
            last_composed_mask,
        ));
        assert!(!direct_compose_should_dispatch(
            false,
            false,
            false,
            animated_direct_off,
            animated_direct_off,
        ));
    }

    #[test]
    fn debug_override_bytes_encodes_fields_at_correct_offsets() {
        let bytes = debug_override_bytes(DirectShDebugOverride {
            enabled: true,
            selection_index: 7,
            weight: 0.5,
        });
        assert_eq!(bytes.len(), DEBUG_OVERRIDE_SIZE);
        assert_eq!(u32::from_ne_bytes(bytes[0..4].try_into().unwrap()), 1);
        assert_eq!(u32::from_ne_bytes(bytes[4..8].try_into().unwrap()), 7);
        assert!((f32::from_ne_bytes(bytes[16..20].try_into().unwrap()) - 0.5).abs() < f32::EPSILON);
        assert!(bytes[8..16].iter().all(|&byte| byte == 0));
        assert!(bytes[20..32].iter().all(|&byte| byte == 0));
    }

    #[cfg(feature = "dev-tools")]
    #[test]
    fn direct_promotion_logs_id_41_bound_storage_once() {
        let section = direct_delta_fixture();
        let storage = DirectPromotionStorage::new(Some(&section), [4, 4, 4]);
        assert_eq!(
            storage.footprint(),
            ComposeStorageFootprint {
                delta_subblocks_bytes: 13_824,
                delta_compaction_meta_bytes: 16,
                affinity_offsets_bytes: 8,
                affinity_lights_bytes: 4,
                animation_descriptor_indices_bytes: 0,
            }
        );
        let capture = LogCapture::start();

        storage.log_footprint();

        capture.assert_logged_once(
            Level::Info,
            "[Renderer] DIRECT SH compose id-41 promotion @group(0) storage footprint:",
        );
        capture.assert_not_logged(Level::Info, "SH compose @group(1) storage footprint:");
    }

    #[cfg(feature = "dev-tools")]
    #[test]
    fn direct_promotion_case_2_stub_logs_actual_bound_sizes_once() {
        // Case 2 may have id 45 without id 41. Its promotion pass still binds
        // two four-byte dummy payloads and the dense zeroed offsets table.
        let storage = DirectPromotionStorage::new(None, [5, 2, 1]);
        assert_eq!(
            storage.footprint(),
            ComposeStorageFootprint {
                delta_subblocks_bytes: 4,
                delta_compaction_meta_bytes: 24,
                affinity_offsets_bytes: 16,
                affinity_lights_bytes: 4,
                animation_descriptor_indices_bytes: 0,
            }
        );
        let capture = LogCapture::start();

        storage.log_footprint();

        capture.assert_logged_once(
            Level::Info,
            "DIRECT SH compose id-41 promotion @group(0) storage footprint: delta_subblocks 0.00 MiB (4 B), delta_compaction_meta 0.00 MiB (24 B), affinity_offsets 0.00 MiB (16 B), affinity_lights 0.00 MiB (4 B), animation_descriptor_indices 0.00 MiB (0 B) - total 0.00 MiB (48 B)",
        );
    }

    #[test]
    fn base_only_direct_compose_uses_empty_csr_and_static_mask_copy_through() {
        // Regression: without id 41 or id 45, Pass A must remain available so
        // clearing bit 3 writes zero instead of exposing the immutable base.
        let storage = DirectPromotionStorage::new(None, [1, 1, 1]);
        assert_eq!(storage.payloads.delta_subblocks.contents, vec![0; 4]);
        assert_eq!(storage.buffers.affinity_offsets, vec![0, 0]);
        assert!(storage.buffers.affinity_lights.is_empty());

        let mut static_direct_off = LightTermMask::ALL;
        static_direct_off.set_enabled(LightTermMask::BAKED_DIRECT_STATIC, false);
        let params = direct_compose_params_bytes(static_direct_off, true);
        assert_eq!(
            u32::from_ne_bytes(params[0..4].try_into().unwrap())
                & LightTermMask::BAKED_DIRECT_STATIC.bits(),
            0
        );

        let source = include_str!("../shaders/direct_sh_compose.wgsl");
        assert!(source.contains("if (output_is_stored && use_baked_direct_static)"));
        assert!(source.contains("accum[texel_index] = vec4<f32>(0.0);"));
    }

    #[test]
    fn direct_sh_compose_shader_parses_and_exports_compose_main() {
        let source = [
            include_str!("../shaders/direct_sh_compose.wgsl"),
            "\n",
            super::MOVER_CHANNEL_WGSL,
            "\n",
            super::WGSL_DECODE_HELPER,
        ]
        .concat();
        let module = naga::front::wgsl::parse_str(&source)
            .expect("direct_sh_compose.wgsl should parse as WGSL");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("direct_sh_compose.wgsl should validate");
        assert!(
            module
                .entry_points
                .iter()
                .any(|entry| entry.name == "compose_main"
                    && entry.stage == naga::ShaderStage::Compute)
        );
    }

    #[test]
    fn direct_compose_binds_one_combined_delta_compaction_meta_buffer() {
        let entries = promotion_compose_bgl_entries();
        assert!(entries.iter().any(|entry| {
            entry.binding == BIND_DELTA_COMPACTION_META
                && matches!(
                    &entry.ty,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        ..
                    }
                )
        }));
        assert!(entries.iter().any(|entry| {
            entry.binding == BIND_PROBE_INDIRECTION
                && matches!(
                    &entry.ty,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        ..
                    }
                )
        }));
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
        // Six id-41/base inputs plus the mover channel table (binding 25),
        // within the eight-buffer wall.
        assert_eq!(storage_count, 7);

        let grid = entries
            .iter()
            .find(|entry| entry.binding == 18)
            .expect("Pass A must retain GridDims at binding 18");
        let wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset,
            min_binding_size,
        } = &grid.ty
        else {
            panic!("Pass A GridDims must remain a uniform buffer");
        };
        assert_eq!(*ty, wgpu::BufferBindingType::Uniform);
        assert!(*has_dynamic_offset);
        assert_eq!(
            min_binding_size.map(std::num::NonZeroU64::get),
            Some(DYNAMIC_COMPOSE_GRID_DIMS_SIZE as u64),
        );
    }

    #[test]
    fn direct_compose_appends_a_sixteen_byte_private_frame_mask_uniform() {
        // Ordering T4/T11: Pass A receives the same captured frame mask as the
        // group-0 reader used by Pass B and the world path.
        let entries = promotion_compose_bgl_entries();
        let entry = entries
            .iter()
            .find(|entry| entry.binding == BIND_FRAME_LIGHT_TERM_MASK)
            .expect("Pass A must bind its private per-frame mask input");
        let wgpu::BindingType::Buffer {
            ty,
            min_binding_size,
            ..
        } = &entry.ty
        else {
            panic!("Pass A frame mask must be a uniform buffer");
        };
        assert_eq!(*ty, wgpu::BufferBindingType::Uniform);
        assert_eq!(
            min_binding_size.map(std::num::NonZeroU64::get),
            Some(DIRECT_COMPOSE_PARAMS_SIZE as u64),
        );

        let bytes = direct_compose_params_bytes(LightTermMask::BAKED_DIRECT_STATIC, false);
        assert_eq!(bytes.len(), DIRECT_COMPOSE_PARAMS_SIZE);
        assert_eq!(u32::from_ne_bytes(bytes[0..4].try_into().unwrap()), 0x08);
        assert!(bytes[4..].iter().all(|&byte| byte == 0));
        let case_1 = direct_compose_params_bytes(LightTermMask::BAKED_DIRECT_STATIC, true);
        assert_eq!(u32::from_ne_bytes(case_1[4..8].try_into().unwrap()), 1);
        assert!(case_1[8..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn direct_compose_uses_indirection_to_gate_stored_slot_reconstruction() {
        let source = include_str!("../shaders/direct_sh_compose.wgsl");
        assert!(
            source.contains("let output_is_stored = stored_slot.write;")
                && source.contains("@group(0) @binding(30) var<storage, read> probe_indirection")
                && source.contains("let node_edge = 1u << brick_indirection.scale;")
                && source.contains("fn l1_node_corner_probe")
                && source.contains("stored_indirection = decode_sh_probe_indirection")
                && source.matches("&& node_origin_writer").count() >= 2
                && source.contains(
                    "brick_indirection.level == 2u && local_probe == 0u && node_origin_writer"
                ),
            "direct SH compose must derive stored-slot writes from id-34 indirection"
        );
        assert!(
            !source.contains("enable f16"),
            "direct delta payloads remain Rgba16Float read through f32 unpacking"
        );
    }

    #[test]
    fn direct_compose_uses_private_mask_for_static_base_and_dynamic_subtraction() {
        let source = include_str!("../shaders/direct_sh_compose.wgsl");
        assert!(source.contains("@group(0) @binding(29) var<uniform> direct_compose_params"));
        assert!(source.contains(
            "let use_baked_direct_static = (direct_compose_params.light_term_mask & LIGHT_TERM_BAKED_DIRECT_STATIC) != 0u;"
        ));
        assert!(source.contains("if (output_is_stored && use_baked_direct_static)"));
        assert!(source.contains(
            "let required_terms = LIGHT_TERM_BAKED_DIRECT_STATIC | LIGHT_TERM_DYNAMIC_DIRECT;"
        ));
        assert!(source.contains(
            "if ((direct_compose_params.light_term_mask & required_terms) != required_terms)"
        ));
        assert!(source.contains(
            "let use_promotion_subtraction = use_baked_direct_static && use_dynamic_direct;"
        ));
    }

    #[test]
    fn static_direct_off_with_dynamic_on_skips_dense_and_coarsened_promotion() {
        // A negative SH delta exposes the original failure: subtracting it
        // from an already-zero accumulator produces a positive coefficient
        // that survives the final clamp. Keep a nonzero promotion weight in
        // this reference case so both compose paths must be blocked by bit 3.
        let mut static_off_dynamic_on = LightTermMask::ALL;
        static_off_dynamic_on.set_enabled(LightTermMask::BAKED_DIRECT_STATIC, false);
        assert!(static_off_dynamic_on.contains(LightTermMask::DYNAMIC_DIRECT));
        let use_baked_direct_static =
            static_off_dynamic_on.contains(LightTermMask::BAKED_DIRECT_STATIC);
        let use_dynamic_direct = static_off_dynamic_on.contains(LightTermMask::DYNAMIC_DIRECT);
        let use_promotion_subtraction = use_baked_direct_static && use_dynamic_direct;
        let promotion_weight = 0.75_f32;

        for coarsened in [false, true] {
            let mut accum = if use_baked_direct_static { 1.0 } else { 0.0 };
            if use_promotion_subtraction && promotion_weight > 0.0 {
                let delta = if coarsened { -0.5 } else { -0.25 };
                accum -= delta * promotion_weight;
            }
            assert_eq!(accum.max(0.0), 0.0);
        }

        let source = include_str!("../shaders/direct_sh_compose.wgsl");
        let dense_start = source
            .find("    if (level == 0u) {")
            .expect("shader must retain the dense L0 path");
        let coarsened_start = source[dense_start..]
            .find("    } else if (use_promotion_subtraction) {")
            .map(|offset| dense_start + offset)
            .expect("bit 3 and bit 5 must uniformly guard the coarsened path");
        let output_start = source[coarsened_start..]
            .find("\n    if (output_is_stored) {")
            .map(|offset| coarsened_start + offset)
            .expect("shader must retain its output-store path");
        let dense_path = &source[dense_start..coarsened_start];
        let coarsened_path = &source[coarsened_start..output_start];

        assert!(
            dense_path.contains("if (output_is_stored && use_promotion_subtraction && local_probe_is_kept(cell_index, local_probe))")
                && dense_path.contains("read_delta_texel("),
            "the combined bit-3/bit-5 and sparse kept-probe guards must wrap dense L0 delta reads",
        );
        assert!(
            coarsened_path.starts_with("    } else if (use_promotion_subtraction) {")
                && coarsened_path.contains("read_delta_texel(")
                && coarsened_path.contains("reconstruct_l1_shared_texel("),
            "the uniform combined guard must wrap coarsened reads and reconstruction",
        );
    }

    #[test]
    fn direct_coarsened_compose_uses_one_brick_workgroup_and_kept_shared_tiles() {
        let source = include_str!("../shaders/direct_sh_compose.wgsl");

        assert!(source.contains("@builtin(workgroup_id) workgroup"));
        assert!(source.contains("var<workgroup> shared_kept_tiles"));
        assert!(source.contains(
            "return grid.affinity_dims.x * grid.affinity_dims.y * grid.affinity_dims.z * 3u"
        ));
        assert!(source.contains("countOneBits(kept_probe_mask_word"));
        assert!(source.contains("if (level == 0u)"));
        assert!(source.contains("if (level == 1u && local_probe_is_kept"));
        assert!(source.contains("if (level == 2u)"));
        assert!(
            source.contains("fn slot_tile_origin(slot: u32)")
                && !source.contains("fn atlas_tile_origin(")
                && source.contains("fn l1_node_corner_probe")
                && source.matches("&& node_origin_writer").count() >= 2
                && source.contains("brick_indirection.level == 2u && local_probe == 0u")
                && source.contains("select(0.0, 1.0, stored_slot.valid)"),
            "Pass A must read and write only id-34 shared stored slots"
        );
    }
}
