// Fluid reflection pass: each reflecting fluid fragment's ray marched across the
// frame's opaque depth into the reflection target, before the fluid pass
// composites it over the probe term. Submodules: the target's lifetime and
// group 5 binding (`reflection_pass/target.rs`) and the per-frame uniform,
// draws and pass (`reflection_pass/frame.rs`).
// See: context/lib/rendering_pipeline.md §7.3a, §10

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};
use bytemuck::{Pod, Zeroable};
pub(crate) use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionMarch as FluidReflectionMarchTuning;
use postretro_render_cpu::fluid_surface::reflection_quality::{
    FluidReflectionQuality, reflection_target_extent,
};
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;

// The parent's imports included: the reflection pass reads the installed
// level's buffers and shares its vertex streams and primitive state.
use super::*;

mod frame;
mod target;
use target::FluidReflectionTarget;
pub(super) use target::{LentReflectionTarget, build_lent_reflection_target};

const REFLECTION_SHADER_SOURCE: &str = concat!(
    include_str!("../../shaders/fluid_reflection_pass.wgsl"),
    "\n",
    include_str!("../../shaders/fluid_motion.wgsl"),
    "\n",
    include_str!("../../shaders/fluid_reflection_ray.wgsl"),
    "\n",
    include_str!("../../shaders/reflection_probe_slot.wgsl"),
    "\n",
    include_str!("../../shaders/screen_march.wgsl"),
    "\n",
);

/// Pipeline group of the pass's own inputs: scene depth, scene colour and
/// the reflection uniform.
pub(crate) const FLUID_REFLECTION_INPUTS_GROUP: u32 = 2;
/// Pipeline group of the fluid pass's group 4 buffers this pass reads: the
/// parameter window and the probe table, never the probe arrays.
pub(crate) const FLUID_REFLECTION_PROBE_GROUP: u32 = 3;
/// Groups the reflection pipeline layout composes, in order: 0 camera, 1
/// world material, 2 the pass's inputs, 3 the parameter window and probe
/// table.
#[cfg(test)]
pub(crate) const FLUID_REFLECTION_BIND_GROUP_COUNT: usize = 4;

/// The target holds premultiplied (c × SSR, c): bilinear filtering then
/// interpolates both linearly, so a footprint straddling a written and a
/// cleared texel lands between the probe-only and the SSR composite.
pub(crate) const FLUID_REFLECTION_TARGET_FORMAT: wgpu::TextureFormat =
    wgpu::TextureFormat::Rgba16Float;
// The march's per-ray inputs (`FluidReflectionMarchTuning`, render-cpu's
// `FluidReflectionMarch`): each screen-space tier's preset sets them, from
// render-cpu's preset table, and the diagnostics panel's "SDF / Fog Quality"
// section overrides them live on the active preset, never player-facing.
// Changing one writes the reflection uniform on its next upload and nothing
// else: no bind group, target or pipeline.

/// The reflection uniform (group 2 binding 2), the shader's
/// `FluidReflectionInputs` member for member.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct FluidReflectionUniform {
    pub reflection_style: u32,
    pub step_budget: u32,
    pub thickness: f32,
    pub stride: f32,
    pub target_scale: [f32; 2],
    /// Padding to the uniform's 32 bytes; carries nothing.
    pub spare: [f32; 2],
}
pub(crate) const FLUID_REFLECTION_UNIFORM_BYTES: u64 =
    std::mem::size_of::<FluidReflectionUniform>() as u64;

/// Group 2: scene depth and scene colour, both read by `textureLoad` at full
/// resolution and neither attached by this pass, and the reflection uniform.
pub(crate) fn fluid_reflection_inputs_bind_group_layout_entries() -> [wgpu::BindGroupLayoutEntry; 3]
{
    [
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: NonZeroU64::new(FLUID_REFLECTION_UNIFORM_BYTES),
            },
            count: None,
        },
    ]
}

/// Group 3: the fluid pass's group 4 entries for the parameter window, the
/// probe table and the water pool's slot map, at their own bindings, over the
/// same buffers. The probe colour and distance arrays stay out: the pass
/// reads no capture. The vertex stage resolves the face's probe through the
/// map, as the fluid pass's does.
pub(crate) fn fluid_reflection_probe_bind_group_layout_entries() -> [wgpu::BindGroupLayoutEntry; 3]
{
    let [
        window,
        _probe_array,
        probe_table,
        _probe_distance,
        _probe_sums,
        probe_slots,
    ] = fluid_params_bind_group_layout_entries();
    [window, probe_table, probe_slots]
}

/// Every BGL entry set the reflection pipeline layout composes, in group
/// order, from the builders the layout is created from.
#[cfg(test)]
pub(crate) fn fluid_reflection_pipeline_bind_group_layout_entries()
-> [Vec<wgpu::BindGroupLayoutEntry>; FLUID_REFLECTION_BIND_GROUP_COUNT] {
    [
        uniform_bind_group_layout_entries().to_vec(),
        material_bind_group_layout_entries().to_vec(),
        fluid_reflection_inputs_bind_group_layout_entries().to_vec(),
        fluid_reflection_probe_bind_group_layout_entries().to_vec(),
    ]
}

/// The reflection pipeline, its inputs, and the target with its placeholder.
/// The pipeline and placeholder exist from full init, at every tier; the
/// target exists only while a level with a probe-bound fluid face is
/// installed at a tier that runs the screen-space layer (medium and above).
pub(crate) struct FluidReflectionPass {
    pipeline: wgpu::RenderPipeline,
    inputs_layout: wgpu::BindGroupLayout,
    probe_layout: wgpu::BindGroupLayout,
    /// Written only when the style, the march or the target scale changes.
    uniform_buffer: GpuBuffer,
    inputs_bind_group: wgpu::BindGroup,
    reflection_style: FluidReflectionStyle,
    /// The active preset's march, with any dev override over it; a tier
    /// change resets it to the new tier's preset.
    tuning: FluidReflectionMarchTuning,
    /// The active preset's target fraction per axis, with any capture
    /// override over it; `None` at a tier that runs no screen-space layer.
    /// A tier change resets it to the new tier's preset.
    fraction: Option<f32>,
    /// The scene extent the inputs were last built over.
    scene_extent: (u32, u32),
    /// The player's tier: whether a target may exist. Kept here, with its
    /// preset's fraction, so every target creation, the scene-target
    /// rebuild's included, sizes by the current tier.
    quality: FluidReflectionQuality,
    /// The uniform as last written.
    uploaded: FluidReflectionUniform,
    /// 1×1, zero-initialised: c = 0 wherever group 5 binds it. Held beside
    /// `placeholder_view` so the ledger row lives as long as the view keeps
    /// the texture's memory.
    _placeholder: GpuTexture,
    placeholder_view: wgpu::TextureView,
    target: Option<FluidReflectionTarget>,
    /// Target creations so far; tests read it.
    #[cfg(test)]
    target_builds: u32,
    /// Uniform writes so far; tests read it.
    #[cfg(test)]
    uploads: u32,
    /// Reflection passes recorded so far; tests read it. A cell, because the
    /// pass records through a shared borrow of the renderer.
    #[cfg(test)]
    pass_records: std::cell::Cell<u32>,
    /// The scene depth and colour the inputs were last built over; tests
    /// compare them with the current scene targets.
    #[cfg(test)]
    inputs_views: (wgpu::TextureView, wgpu::TextureView),
}

fn create_inputs_bind_group(
    device: &GpuDevice,
    layout: &wgpu::BindGroupLayout,
    scene_depth: &wgpu::TextureView,
    scene_color: &wgpu::TextureView,
    uniform_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Fluid Reflection Inputs Bind Group (group 2)"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(scene_depth),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(scene_color),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform_buffer.as_entire_binding(),
            },
        ],
    })
}

fn texture_extent(view: &wgpu::TextureView) -> (u32, u32) {
    let size = view.texture().size();
    (size.width, size.height)
}

impl FluidReflectionPass {
    /// Build the pipeline over the shared camera and world-material layouts,
    /// the inputs over the current scene depth and colour, and the
    /// placeholder, at full init and at every tier.
    pub fn new(
        device: &GpuDevice,
        camera_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
        scene_depth: &wgpu::TextureView,
        scene_color: &wgpu::TextureView,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Fluid Reflection Shader"),
            source: wgpu::ShaderSource::Wgsl(REFLECTION_SHADER_SOURCE.into()),
        });
        let inputs_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Fluid Reflection Inputs BGL (group 2)"),
            entries: &fluid_reflection_inputs_bind_group_layout_entries(),
        });
        let probe_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Fluid Reflection Probe Table BGL (group 3)"),
            entries: &fluid_reflection_probe_bind_group_layout_entries(),
        });
        // Same group order as `fluid_reflection_pipeline_bind_group_layout_entries`.
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Fluid Reflection Pipeline Layout"),
            bind_group_layouts: &[
                Some(camera_bgl),
                Some(material_bgl),
                Some(&inputs_layout),
                Some(&probe_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Fluid Reflection Pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_reflection"),
                buffers: &fluid_vertex_buffer_layouts(),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: fluid_primitive_state(),
            depth_stencil: Some(fluid_reflection_depth_stencil_state()),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_reflection"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FLUID_REFLECTION_TARGET_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let placeholder = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Fluid Reflection Target Placeholder"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FLUID_REFLECTION_TARGET_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let placeholder_view = placeholder.create_view(&wgpu::TextureViewDescriptor::default());
        let scene_extent = texture_extent(scene_color);
        // The default tier's preset: its march is the default tuning.
        let quality = FluidReflectionQuality::default();
        let preset = quality.preset();
        let tuning = FluidReflectionMarchTuning::default();
        let initial = FluidReflectionUniform {
            reflection_style: FluidReflectionStyle::default().uniform_value(),
            step_budget: tuning.step_budget,
            thickness: tuning.thickness,
            stride: tuning.stride(scene_extent),
            target_scale: [0.0; 2],
            spare: [0.0; 2],
        };
        let uniform_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Fluid Reflection Uniform"),
            contents: bytemuck::bytes_of(&initial),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let inputs_bind_group = create_inputs_bind_group(
            device,
            &inputs_layout,
            scene_depth,
            scene_color,
            &uniform_buffer,
        );
        Self {
            pipeline,
            inputs_layout,
            probe_layout,
            uniform_buffer,
            inputs_bind_group,
            reflection_style: FluidReflectionStyle::default(),
            tuning,
            fraction: preset.map(|preset| preset.fraction),
            scene_extent,
            quality,
            uploaded: initial,
            _placeholder: placeholder,
            placeholder_view,
            target: None,
            #[cfg(test)]
            target_builds: 0,
            #[cfg(test)]
            uploads: 0,
            #[cfg(test)]
            pass_records: std::cell::Cell::new(0),
            #[cfg(test)]
            inputs_views: (scene_depth.clone(), scene_color.clone()),
        }
    }

    /// Follow recreated scene targets: a live target is recreated first, at
    /// the kept tier's fraction of the new extent, then the inputs rebuild
    /// over the new depth and colour. Returns the superseded target: the
    /// caller rebuilds group 5 over the new one, then drops it, as
    /// `set_reflection_target` does.
    #[must_use]
    fn resize(
        &mut self,
        device: &GpuDevice,
        scene_depth: &wgpu::TextureView,
        scene_color: &wgpu::TextureView,
    ) -> Option<FluidReflectionTarget> {
        self.scene_extent = texture_extent(scene_color);
        let superseded = self.target.take();
        if superseded.is_some()
            && let Some(extent) = self.tier_target_extent()
        {
            self.create_target(device, extent);
        }
        self.inputs_bind_group = create_inputs_bind_group(
            device,
            &self.inputs_layout,
            scene_depth,
            scene_color,
            &self.uniform_buffer,
        );
        #[cfg(test)]
        {
            self.inputs_views = (scene_depth.clone(), scene_color.clone());
        }
        superseded
    }

    /// The target extent the active preset's fraction calls for at the
    /// current scene extent; `None` at Off and Low.
    fn tier_target_extent(&self) -> Option<(u32, u32)> {
        self.fraction
            .map(|fraction| reflection_target_extent(self.scene_extent, fraction))
    }

    /// Take `quality` and reset the active preset to its own: its march and
    /// its fraction, or no fraction at a tier that runs no screen-space
    /// layer, whose march stays as it was (no pass reads it).
    fn apply_preset(&mut self, quality: FluidReflectionQuality) {
        self.quality = quality;
        let preset = quality.preset();
        if let Some(preset) = preset {
            self.tuning = preset.march;
        }
        self.fraction = preset.map(|preset| preset.fraction);
    }

    /// The live target's extent; `None` with only the placeholder.
    fn live_target_extent(&self) -> Option<(u32, u32)> {
        self.target.as_ref().map(|target| target.extent)
    }

    fn create_target(&mut self, device: &GpuDevice, extent: (u32, u32)) {
        self.target = Some(FluidReflectionTarget::new(device, extent));
        #[cfg(test)]
        {
            self.target_builds += 1;
        }
    }

    /// What group 5 binds: the target, or the placeholder without one.
    pub(super) fn bound_view(&self) -> &wgpu::TextureView {
        self.target
            .as_ref()
            .map_or(&self.placeholder_view, |target| &target.view)
    }

    /// The target's extent over the scene's per axis; 0 without a target.
    fn target_scale(&self) -> [f32; 2] {
        self.target.as_ref().map_or([0.0; 2], |target| {
            [
                target.extent.0 as f32 / self.scene_extent.0.max(1) as f32,
                target.extent.1 as f32 / self.scene_extent.1.max(1) as f32,
            ]
        })
    }

    /// The uniform as the next upload writes it.
    fn pending(&self) -> FluidReflectionUniform {
        FluidReflectionUniform {
            reflection_style: self.reflection_style.uniform_value(),
            step_budget: self.tuning.step_budget,
            thickness: self.tuning.thickness,
            stride: self.tuning.stride(self.scene_extent),
            target_scale: self.target_scale(),
            spare: [0.0; 2],
        }
    }

    /// Write the uniform if the style, the march or the target scale
    /// changed since it last uploaded.
    fn upload(&mut self, queue: &crate::render::uploads::UploadQueue) {
        let uniform = self.pending();
        if uniform == self.uploaded {
            return;
        }
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        self.uploaded = uniform;
        #[cfg(test)]
        {
            self.uploads += 1;
        }
    }

    /// The group-3 layout a level's probe table binds under.
    pub(super) fn probe_layout(&self) -> &wgpu::BindGroupLayout {
        &self.probe_layout
    }
}

/// Group 3 over one level's parameter window, probe table and water slot
/// map, built at install for a level with a probe-bound face.
pub(super) fn probe_bind_group(
    device: &GpuDevice,
    probe_layout: &wgpu::BindGroupLayout,
    params_buffer: &wgpu::Buffer,
    probe_table: wgpu::BindGroupEntry<'_>,
    probe_slots: wgpu::BindGroupEntry<'_>,
) -> wgpu::BindGroup {
    device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Fluid Reflection Probe Table Bind Group (group 3)"),
        layout: probe_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: params_buffer,
                    offset: 0,
                    size: NonZeroU64::new(FLUID_PARAMS_WINDOW_BYTES),
                }),
            },
            probe_table,
            probe_slots,
        ],
    })
}

/// Depth tested and written against the pass's own depth, never scene depth:
/// the nearest fluid surface owns each texel, whatever order draws arrive in.
pub(crate) fn fluid_reflection_depth_stencil_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

#[cfg(test)]
pub(crate) fn composed_reflection_shader_source() -> &'static str {
    REFLECTION_SHADER_SOURCE
}
