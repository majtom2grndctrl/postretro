// Billboard pass state: shader source, pipeline, layouts, shared sampler and
// optional-slot placeholders.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_foundation::ParticleBlend;
use postretro_render_cpu::smoke::{DEFAULT_PIXELS_PER_METER, SPRITE_INSTANCE_SIZE};

use super::bindings::{
    STORAGE_DYNAMIC_OFFSET_ALIGNMENT, align_up_to_dynamic_offset, build_instance_bind_group,
    sprite_instance_bind_group_layout_entries, sprite_sheet_bind_group_layout_entries,
};
use super::grid::SpriteGrid;
use crate::render::glossy_floor::{ColourOutputs, highlight_free_format};
use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};

// `sh_sample.wgsl` reads `sh_total_atlas`, `sh_depth_moments`, and `sh_grid`,
// declared in `billboard.wgsl`; WGSL resolves module-scope names regardless of
// textual order, so appending after is safe. The helper owns the SH
// reconstruction + 8-corner blend symbols (`sh_irradiance`,
// `sample_sh_indirect_corners_depth_aware`, `sample_sh_indirect_corners_without_depth`)
// — billboard must not redeclare them. See rendering_pipeline.md §8.
// `curve_eval.wgsl` and `fluid_reflection_lights.wgsl` read an animated light's
// live value, `light_falloff.wgsl` is the bake's falloff, and `hg_phase.wgsl` is
// fog's phase function.
pub(in crate::render) const BILLBOARD_SHADER_SOURCE: &str = concat!(
    include_str!("../../shaders/billboard.wgsl"),
    "\n",
    include_str!("../../shaders/sh_indirection.wgsl"),
    "\n",
    include_str!("../../shaders/sh_sample.wgsl"),
    "\n",
    include_str!("../../shaders/curve_eval.wgsl"),
    "\n",
    include_str!("../../shaders/fluid_reflection_lights.wgsl"),
    "\n",
    include_str!("../../shaders/light_falloff.wgsl"),
    "\n",
    include_str!("../../shaders/hg_phase.wgsl"),
);

/// Neutral optional-slot texels for the shared sprite D2-array placeholders.
/// The specular mask is fully enabled (R = 1.0); the normal is a flat RG
/// encoding with an opaque alpha channel.
pub(super) const SPRITE_SPECULAR_PLACEHOLDER_PIXEL: [u8; 1] = [255];
pub(super) const SPRITE_NORMAL_PLACEHOLDER_PIXEL: [u8; 4] = [128, 128, 255, 255];

/// Create one renderer-owned D2-array fallback layer for an optional glint
/// input. Every sprite bind group always supplies bindings 3 and 4; collections
/// without a `NORMAL` slot select these neutral views instead of failing load.
fn create_sprite_placeholder_array(
    device: &GpuDevice,
    queue: &dyn crate::render::queue_writes::QueueWrites,
    label: &str,
    format: wgpu::TextureFormat,
    pixel: &[u8],
) -> (GpuTexture, wgpu::TextureView) {
    let bytes_per_texel = match format {
        wgpu::TextureFormat::R8Unorm => 1,
        wgpu::TextureFormat::Rgba8Unorm => 4,
        _ => unreachable!("sprite glint placeholders use uncompressed unorm formats"),
    };
    assert_eq!(pixel.len(), bytes_per_texel);
    let texture = device.new_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        pixel,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bytes_per_texel as u32),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(label),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        mip_level_count: Some(1),
        array_layer_count: Some(1),
        ..Default::default()
    });
    (texture, view)
}

const ADDITIVE_BLEND: wgpu::BlendState = {
    let add = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState {
        color: add,
        alpha: add,
    }
};

/// What tells one sprite pipeline from another.
struct SpritePipeline<'a> {
    label: &'a str,
    vertex_entry: &'a str,
    fragment_entry: &'a str,
    targets: &'a [Option<wgpu::ColorTargetState>],
    depth_format: wgpu::TextureFormat,
    writes_depth: bool,
}

fn sprite_pipeline(
    device: &GpuDevice,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    form: SpritePipeline<'_>,
) -> wgpu::RenderPipeline {
    device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(form.label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(form.vertex_entry),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: form.depth_format,
            depth_write_enabled: Some(form.writes_depth),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(form.fragment_entry),
            targets: form.targets,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// GPU resources for the billboard sprite pass.
pub struct SmokePass {
    pub(super) pipeline: wgpu::RenderPipeline,
    /// The cutout sprites' pipelines, by [`ColourOutputs`].
    pub(super) cutout_pipelines: [wgpu::RenderPipeline; 2],

    /// Group 1 layout: sprite-frame array + sampler + draw-params uniform +
    /// optional slots + pixel-grid uniform.
    /// Retained so per-collection bind groups can be built post-init as
    /// `register_collection` is called.
    pub(super) sheet_bind_group_layout: wgpu::BindGroupLayout,

    /// Group 6 layout: the sprite instance storage buffer, declared with
    /// `has_dynamic_offset: true` so each collection draws from its own
    /// 256-byte-aligned region of the single shared buffer. Retained so the
    /// per-frame bind group can be rebuilt when the buffer grows.
    pub(super) instance_bind_group_layout: wgpu::BindGroupLayout,
    /// Single shared upload target for *all* collections' packed sprite
    /// instances this frame. Grown on demand when a frame's total live-sprite
    /// footprint (padded per collection for dynamic-offset alignment) exceeds
    /// the current capacity. Replaces the old fixed 4096-sprite-per-collection
    /// buffer that silently truncated overflow.
    pub(super) instance_buffer: GpuBuffer,
    /// Current byte capacity of `instance_buffer`.
    pub(super) instance_buffer_capacity: usize,
    /// Byte size of the window the current group-6 bind group binds (its
    /// explicit `size`). Monotonically non-decreasing — it only ever grows to
    /// the largest single-collection region seen so far, so the bind group is
    /// rebuilt rarely. wgpu derives `maximum_dynamic_offset = capacity - window`
    /// from this, so `capacity` must stay `>= last_offset + window` every frame.
    pub(super) instance_window: u64,
    /// Group-6 bind group over a `instance_window`-sized window of
    /// `instance_buffer`, bound with a per-collection dynamic offset at draw
    /// time. Rebuilt only when the buffer grows or the window grows (the dynamic
    /// offset, not a new bind group, selects each collection's region within a
    /// frame).
    pub(super) instance_bind_group: wgpu::BindGroup,

    // The registered collections (sprite sheets and their uploaded asset
    // arrays) are level resources: each level set holds its own
    // [`SmokeLevelCollections`].
    /// Shared trilinear sampler for sprite-frame arrays. They hold only the
    /// levels that draw, so it clamps none.
    pub(super) sampler: wgpu::Sampler,
    /// Shared 1×1/one-layer `R8Unorm` fallback with R = 1.0 for missing
    /// specular masks. Kept alive alongside its view for all collection bind
    /// groups that need the optional-slot degradation path.
    #[allow(dead_code)]
    specular_placeholder_texture: GpuTexture,
    pub(super) specular_placeholder_view: wgpu::TextureView,
    /// Shared 1×1/one-layer flat normal fallback with RG = 0.5. This is only
    /// selected when a collection has no normal map, so it cannot accidentally
    /// make one glint.
    #[allow(dead_code)]
    normal_placeholder_texture: GpuTexture,
    pub(super) normal_placeholder_view: wgpu::TextureView,
    /// The grid of every sprite with the pixel look.
    pub(super) grid: SpriteGrid,
}

impl SmokePass {
    /// Build the billboard pipeline. `bgls` carries the renderer-owned bind
    /// group layouts shared with the forward pass (camera, lighting, SH volume).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &GpuDevice,
        queue: &wgpu::Queue,
        depth_format: wgpu::TextureFormat,
        camera_bgl: &wgpu::BindGroupLayout,
        lighting_bgl: &wgpu::BindGroupLayout,
        sh_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Billboard Shader"),
            source: wgpu::ShaderSource::Wgsl(BILLBOARD_SHADER_SOURCE.into()),
        });

        // Group 1: sprite-frame array (binding 0) + sampler (binding 1)
        // + draw-params uniform (binding 2) + optional specular/normal arrays
        // (bindings 3/4) + pixel-grid uniform (binding 5). Entries built from the GPU-free
        // `sprite_sheet_bind_group_layout_entries` so the billboard vertex
        // storage-buffer budget (`billboard_pipeline_vertex_storage_buffer_count`)
        // reads from the same source of truth this layout is created from.
        let sheet_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Sprite Sheet BGL"),
                entries: &sprite_sheet_bind_group_layout_entries(),
            });

        // Group 6: sprite instance storage buffer. `has_dynamic_offset: true`
        // lets each collection draw from its own 256-byte-aligned region of the
        // single shared buffer — the dynamic offset rebases `sprites[0]` in the
        // shader to that collection's first instance.
        //
        // `min_binding_size` is the per-instance stride (shader-side floor): with
        // a dynamic offset and `array<SpriteInstance>` (runtime-sized), it tells
        // wgpu the bound window must cover at least one instance. The bound
        // window we actually pass (`build_instance_bind_group`'s explicit `size`)
        // is `frame_max_region` ≥ 256 B, more than one stride, so it is always
        // satisfied.
        //
        // NOTE: `min_binding_size` does NOT gate the dynamic offset in wgpu
        // (verified through wgpu-core 30).
        // The maximum legal dynamic offset is derived solely from the bound
        // window: `maximum_dynamic_offset = buffer.size - bound_size`
        // (`min_binding_size` is validated separately and does not feed it). So
        // the real dynamic-offset gate is the explicit window passed in
        // `build_instance_bind_group`, sized and reserved by `upload_instances` — NOT
        // this field. Binding the whole buffer (`as_entire_binding`) would make
        // `bound_size == buffer.size`, forcing `maximum_dynamic_offset == 0` and
        // rejecting every collection past offset 0.
        let instance_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Sprite Instance BGL"),
                entries: &sprite_instance_bind_group_layout_entries(),
            });

        // Pipeline layout: group 0 (camera), 1 (sheet), 2 (lighting),
        // 3 (SH volume), then groups 4 and 5 are unused by this pipeline
        // (group 6 sits after). wgpu allows a sparse layout — we simply
        // pass placeholder slots as `None` for the unused groups.
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Billboard Pipeline Layout"),
            bind_group_layouts: &[
                Some(camera_bgl),
                Some(&sheet_bind_group_layout),
                Some(lighting_bgl),
                Some(sh_bgl),
                // Groups 4 and 5 are declared as None so the pipeline layout
                // only references the groups the shader actually binds.
                None,
                None,
                Some(&instance_bind_group_layout),
            ],
            immediate_size: 0,
        });

        // Additive: sprites are occluded by geometry but not by each other, and
        // accumulate without darkening the scene behind them.
        let pipeline = sprite_pipeline(
            device,
            &pipeline_layout,
            &shader,
            SpritePipeline {
                label: "Billboard Pipeline",
                vertex_entry: "vs_main",
                fragment_entry: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::render::SCENE_COLOR_FORMAT,
                    blend: Some(ADDITIVE_BLEND),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                depth_format,
                writes_depth: false,
            },
        );
        // Cutout: opaque where the art covers, so it writes what every opaque
        // pass writes.
        let cutout_targets = [
            crate::render::SCENE_COLOR_FORMAT,
            highlight_free_format(device.features()),
        ]
        .map(|format| Some(wgpu::ColorTargetState::from(format)));
        let cutout_pipelines = [
            (
                ColourOutputs::Colour,
                "Billboard Cutout Pipeline",
                "fs_cutout",
            ),
            (
                ColourOutputs::HighlightFree,
                "Billboard Cutout Highlight-Free Pipeline",
                "fs_cutout_highlight_free",
            ),
        ]
        .map(|(outputs, label, fragment_entry)| {
            sprite_pipeline(
                device,
                &pipeline_layout,
                &shader,
                SpritePipeline {
                    label,
                    vertex_entry: "vs_cutout",
                    fragment_entry,
                    targets: &cutout_targets[..1 + outputs as usize],
                    depth_format,
                    writes_depth: true,
                },
            )
        });

        // Single shared instance storage buffer for all collections. Sized for
        // a modest initial frame footprint and grown on demand by `upload_instances`
        // when a frame's padded total exceeds it — no per-collection cap.
        let instance_buffer_capacity = align_up_to_dynamic_offset(1024 * SPRITE_INSTANCE_SIZE);
        let instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Sprite Instance Buffer"),
            size: instance_buffer_capacity as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Seed the window at one storage-alignment unit (256 B): strictly less
        // than the initial capacity (1024 instances), so `maximum_dynamic_offset =
        // capacity - window > 0` even before any growth, and a multiple of the
        // 256-byte storage alignment (invariant 3). `upload_instances` grows it
        // monotonically to each frame's `frame_max_region` as needed; the first
        // frame is valid because `upload_instances` raises the window to at least
        // that frame's `frame_max_region` and grows capacity to keep
        // `capacity >= last_offset + window` before recording any draw.
        let instance_window = STORAGE_DYNAMIC_OFFSET_ALIGNMENT as u64;
        let instance_bind_group = build_instance_bind_group(
            device,
            &instance_bind_group_layout,
            &instance_buffer,
            instance_window,
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Sprite Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let (specular_placeholder_texture, specular_placeholder_view) =
            create_sprite_placeholder_array(
                device,
                queue,
                "Sprite Specular Placeholder Array",
                wgpu::TextureFormat::R8Unorm,
                &SPRITE_SPECULAR_PLACEHOLDER_PIXEL,
            );
        let (normal_placeholder_texture, normal_placeholder_view) = create_sprite_placeholder_array(
            device,
            queue,
            "Sprite Normal Placeholder Array",
            wgpu::TextureFormat::Rgba8Unorm,
            &SPRITE_NORMAL_PLACEHOLDER_PIXEL,
        );

        Self {
            pipeline,
            cutout_pipelines,
            sheet_bind_group_layout,
            instance_bind_group_layout,
            instance_buffer,
            instance_buffer_capacity,
            instance_window,
            instance_bind_group,
            sampler,
            specular_placeholder_texture,
            specular_placeholder_view,
            normal_placeholder_texture,
            normal_placeholder_view,
            grid: SpriteGrid::new(device, DEFAULT_PIXELS_PER_METER),
        }
    }

    /// The group-1 sprite-sheet layout, shared by the billboard ghost pipeline
    /// so a collection's one bind group serves both passes.
    pub(in crate::render) fn sheet_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.sheet_bind_group_layout
    }

    /// The pipeline the planar mirror draws its sprites of `blend` through
    /// (`rendering_pipeline.md` §7.3a).
    pub(in crate::render) fn mirror_pipeline(&self, blend: ParticleBlend) -> &wgpu::RenderPipeline {
        match blend {
            ParticleBlend::Additive => &self.pipeline,
            ParticleBlend::Cutout => &self.cutout_pipelines[ColourOutputs::Colour as usize],
        }
    }

    /// The group-6 sprite-instance layout, so another instance store (the
    /// planar mirror's) binds into this pipeline.
    pub(in crate::render) fn instance_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.instance_bind_group_layout
    }
}
