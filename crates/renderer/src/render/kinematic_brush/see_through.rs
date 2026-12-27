// The copies of the mover shader that see-through faces draw through, and
// their pipelines, built by the first level that needs them.
// See: context/lib/rendering_pipeline.md §7.2, §7.3, §7.3a

use std::sync::OnceLock;

use postretro_render_cpu::frame_uniforms::SpecularStyle;

use super::beauty::{
    MoverBeautyPipelines, MoverStylePipelines, beauty_targets, mover_colour_pipeline,
};
use super::{SHADER_SOURCE, mover_primitive_state, mover_vertex_layout};
use crate::render::cutout_depth::cutout_depth_shader_source;
use crate::render::cutout_fill::{INDIRECT_AO_EDIT, MARCH_CALL_EDIT, with_cutout_fill};
use crate::render::glossy_floor::{ColourOutputs, highlight_free_format};
use crate::render::gpu_create::GpuCreate;
use crate::render::shader_edits::{ShaderEdit, edited};
use crate::render::sorted_stage::pipeline::GLASS_BLEND;
use crate::render::{GpuDevice, LevelResourceSet, SCENE_COLOR_FORMAT, strip_point_shadow_cube};

/// The mover's shading of a cutout with relief: forward's cutout copy's, term
/// for term (`render/cutout_fill.rs`). The light loops read the fill from two
/// private words, so no loop's signature moves. Each entry takes its own name,
/// so a register screen or a driver capture tells the copy apart.
const CUTOUT_EDITS: [ShaderEdit; 13] = [
    MARCH_CALL_EDIT,
    INDIRECT_AO_EDIT,
    (
        "fn fs_pixel(in: VertexOutput)",
        "fn fs_cutout_pixel(in: VertexOutput)",
    ),
    (
        "fn fs_smooth(in: VertexOutput)",
        "fn fs_cutout_smooth(in: VertexOutput)",
    ),
    (
        "fn fs_pixel_highlight_free(in: VertexOutput)",
        "fn fs_cutout_pixel_highlight_free(in: VertexOutput)",
    ),
    (
        "fn fs_smooth_highlight_free(in: VertexOutput)",
        "fn fs_cutout_smooth_highlight_free(in: VertexOutput)",
    ),
    (
        "struct MoverSurface {\n",
        "var<private> mover_cutout_amount: f32;\nvar<private> mover_cutout_lit: f32;\n\n\
         struct MoverSurface {\n",
    ),
    (
        "    let shade_uv = depth.uv;\n",
        "    let shade_uv = depth.uv;\n    mover_cutout_amount = cutout.amount;\n    \
         mover_cutout_lit = cutout_lit_share(cutout);\n",
    ),
    (
        "    let n = select(depth.normal, n_bump, depth.hit_top);\n",
        "    let n = cutout_shading_normal(\n        \
         select(depth.normal, n_bump, depth.hit_top), n_bump, cutout);\n",
    ),
    (
        "    let direct = dynamic_direct.scale * baked.b;\n",
        "    let direct = dynamic_direct.scale * baked.b * mover_cutout_lit;\n",
    ),
    (
        "    return effective_color * attenuation * max(n_dot_l, 0.0) * depth_visibility;\n",
        "    return effective_color * attenuation * max(n_dot_l, 0.0)\n        \
         * mix(depth_visibility, 1.0, mover_cutout_amount) * mover_cutout_lit;\n",
    ),
    (
        "    return blinn_phong(L, point.view, n, color, spec_exp, spec_int) * (geometry.w * shadow);\n",
        "    return blinn_phong(L, point.view, n, color, spec_exp, spec_int) * (geometry.w * shadow)\n        \
         * mover_cutout_lit;\n",
    ),
    (
        "blinn_phong(L, view, n, drive.color, spec_exp, spec_int) * attenuation;\n",
        "blinn_phong(L, view, n, drive.color, spec_exp, spec_int) * attenuation\n                \
         * mover_cutout_lit;\n",
    ),
];

/// The mover's shading of a pane: the same terms, the colour leaving
/// premultiplied. A highlight and a glow sit on the glass at full strength
/// however clear it is, so the alpha scales neither.
const GLASS_EDITS: [ShaderEdit; 5] = [
    (
        "fn fs_pixel(in: VertexOutput)",
        "fn fs_glass_pixel(in: VertexOutput)",
    ),
    (
        "fn fs_smooth(in: VertexOutput)",
        "fn fs_glass_smooth(in: VertexOutput)",
    ),
    // The pixel loop folds an untinted highlight into the light the alpha
    // scales; `highlight` holds it apart.
    ("                total = total + term;\n", ""),
    (
        "mover_pixel_shade(base_color.rgb, s.lighting, dynamic, emissive, s.spec_texel),",
        "base_color.rgb * (s.lighting + dynamic.lit) * base_color.a + emissive + highlight,",
    ),
    (
        "mover_smooth_shade(base_color.rgb, s.lighting, dynamic, emissive, s.spec_texel),",
        "base_color.rgb * (s.lighting + dynamic.diffuse) * base_color.a + emissive\n                \
         + dynamic.specular * spec_color,",
    ),
];

/// The static cutout sweep's varyings where the mover's `vs_main` writes them.
const CUTOUT_DEPTH_EDITS: [ShaderEdit; 1] = [(
    "    @location(1) world_position: vec3<f32>,\n    @location(2) world_normal: vec3<f32>,\n",
    "    @location(4) world_position: vec3<f32>,\n    @location(1) world_normal: vec3<f32>,\n",
)];

/// The mover shader as a cutout with relief shades, for an adapter with or
/// without cube-array shadows.
pub(crate) fn cutout_mover_source(cube_array_supported: bool) -> String {
    for_adapter(
        with_cutout_fill(SHADER_SOURCE, &CUTOUT_EDITS),
        cube_array_supported,
    )
}

/// The mover shader as a pane shades, for the same two adapters.
pub(crate) fn glass_mover_source(cube_array_supported: bool) -> String {
    for_adapter(
        edited(
            SHADER_SOURCE.to_owned(),
            &GLASS_EDITS,
            "the mover's glass shader",
        ),
        cube_array_supported,
    )
}

/// The fragment half of a cutout mover's depth: the static sweep's own text, so
/// a gate and a fence cut and fill alike. Its vertex half is the mover shader's
/// `vs_main`, which its colour draw runs too.
pub(crate) fn cutout_mover_depth_source() -> String {
    edited(
        cutout_depth_shader_source(),
        &CUTOUT_DEPTH_EDITS,
        "the mover's cutout depth shader",
    )
}

fn for_adapter(source: String, cube_array_supported: bool) -> String {
    if cube_array_supported {
        source
    } else {
        strip_point_shadow_cube(&source)
    }
}

/// The fragment entry a cutout with relief draws through.
pub(crate) const fn cutout_fragment_entry(
    style: SpecularStyle,
    outputs: ColourOutputs,
) -> &'static str {
    match (style, outputs) {
        (SpecularStyle::Pixel, ColourOutputs::Colour) => "fs_cutout_pixel",
        (SpecularStyle::Smooth, ColourOutputs::Colour) => "fs_cutout_smooth",
        (SpecularStyle::Pixel, ColourOutputs::HighlightFree) => "fs_cutout_pixel_highlight_free",
        (SpecularStyle::Smooth, ColourOutputs::HighlightFree) => "fs_cutout_smooth_highlight_free",
    }
}

/// The fragment entry a pane draws through. The sorted stage follows the floor
/// layer, so glass has no highlight-free form.
pub(crate) const fn glass_fragment_entry(style: SpecularStyle) -> &'static str {
    match style {
        SpecularStyle::Pixel => "fs_glass_pixel",
        SpecularStyle::Smooth => "fs_glass_smooth",
    }
}

/// The pipelines of see-through movers, in three groups by what a level's
/// movers wear. They live with the renderer, so a second level builds none.
///
/// Every level build calls [`Self::prepare`] before its set can publish, as it
/// does the static cutouts' copies: on the upload thread in play, so no frame
/// waits for one. Each group holds every style and form, so changing either
/// compiles nothing.
pub(crate) struct SeeThroughMoverPipelines {
    beauty_layout: wgpu::PipelineLayout,
    cutout_depth_layout: wgpu::PipelineLayout,
    /// The mover shader: the vertex half of the cutout depth pipeline.
    mover_shader: wgpu::ShaderModule,
    depth_format: wgpu::TextureFormat,
    highlight_free_format: wgpu::TextureFormat,
    cube_array_supported: bool,
    /// A level with a cutout mover face.
    cutout_depth: OnceLock<wgpu::RenderPipeline>,
    /// A level with one whose texture has relief.
    carved_cutout: OnceLock<MoverBeautyPipelines>,
    /// A level with a glass mover face.
    glass: OnceLock<MoverStylePipelines>,
}

/// What a level's movers wear, by the group of pipelines it asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct SeeThroughNeeds {
    pub(super) cutout: bool,
    pub(super) carved_cutout: bool,
    pub(super) glass: bool,
}

impl SeeThroughMoverPipelines {
    /// Holds the layouts and builds no pipeline. `groups` are the camera, the
    /// world material and the mover instances.
    pub(super) fn new(
        device: &GpuDevice,
        beauty_layout: &wgpu::PipelineLayout,
        groups: [&wgpu::BindGroupLayout; 3],
        mover_shader: &wgpu::ShaderModule,
        depth_format: wgpu::TextureFormat,
        cube_array_supported: bool,
    ) -> Self {
        let [camera, material, instances] = groups;
        // Its material fills a hole of the opaque depth layout, so a pass goes
        // from that layout to this one and never back: wgpu-core 30 rebinds no
        // higher group when an entry goes to `None` (`ghost_pipeline.rs`).
        let cutout_depth_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Kinematic Brush Cutout Depth Pipeline Layout"),
            bind_group_layouts: &[Some(camera), Some(material), None, Some(instances)],
            immediate_size: 0,
        });
        Self {
            beauty_layout: beauty_layout.clone(),
            cutout_depth_layout,
            mover_shader: mover_shader.clone(),
            depth_format,
            highlight_free_format: highlight_free_format(device.features()),
            cube_array_supported,
            cutout_depth: OnceLock::new(),
            carved_cutout: OnceLock::new(),
            glass: OnceLock::new(),
        }
    }

    /// Build what `level`'s movers need and no earlier level built.
    pub(in crate::render) fn prepare(&self, device: &GpuDevice, level: &LevelResourceSet) {
        self.prepare_for(
            device,
            level.kinematic.see_through_needs(&level.gpu_textures),
        );
    }

    pub(super) fn prepare_for(&self, device: &GpuDevice, needs: SeeThroughNeeds) {
        if needs == SeeThroughNeeds::default() {
            return;
        }
        let started = std::time::Instant::now();
        let held = self.held();
        if needs.cutout {
            self.cutout_depth
                .get_or_init(|| self.build_cutout_depth(device));
        }
        if needs.carved_cutout {
            self.carved_cutout
                .get_or_init(|| self.build_carved_cutout(device));
        }
        if needs.glass {
            self.glass.get_or_init(|| self.build_glass(device));
        }
        let built = self.held() - held;
        if built > 0 {
            log::info!(
                "[Renderer] See-through movers: {built} pipeline(s) in {:.1}ms",
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    /// Every pipeline, whatever a level's movers wear.
    #[cfg(test)]
    pub(in crate::render) fn prepare_all(&self, device: &GpuDevice) {
        self.prepare_for(
            device,
            SeeThroughNeeds {
                cutout: true,
                carved_cutout: true,
                glass: true,
            },
        );
    }

    /// Pipelines built so far.
    pub(in crate::render) fn held(&self) -> usize {
        usize::from(self.cutout_depth.get().is_some())
            + 4 * usize::from(self.carved_cutout.get().is_some())
            + 2 * usize::from(self.glass.get().is_some())
    }

    pub(super) fn cutout_depth(&self) -> Option<&wgpu::RenderPipeline> {
        self.cutout_depth.get()
    }

    pub(super) fn carved_cutout(
        &self,
        style: SpecularStyle,
        outputs: ColourOutputs,
    ) -> Option<&wgpu::RenderPipeline> {
        self.carved_cutout
            .get()
            .map(|pipelines| pipelines.for_style(style, outputs))
    }

    pub(super) fn glass(&self, style: SpecularStyle) -> Option<&wgpu::RenderPipeline> {
        self.glass.get().map(|pipelines| match style {
            SpecularStyle::Pixel => &pipelines.pixel,
            SpecularStyle::Smooth => &pipelines.smooth,
        })
    }

    /// The opaque movers' depth and raster state, with the material bound and a
    /// fragment stage that drops holes.
    fn build_cutout_depth(&self, device: &GpuDevice) -> wgpu::RenderPipeline {
        let sweep = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kinematic Brush Cutout Depth Shader"),
            source: wgpu::ShaderSource::Wgsl(cutout_mover_depth_source().into()),
        });
        device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Kinematic Brush Cutout Depth Pipeline"),
            layout: Some(&self.cutout_depth_layout),
            vertex: wgpu::VertexState {
                module: &self.mover_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(mover_vertex_layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: mover_primitive_state(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth_format,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &sweep,
                entry_point: Some("fs_main"),
                targets: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn build_carved_cutout(&self, device: &GpuDevice) -> MoverBeautyPipelines {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kinematic Brush Cutout Shader"),
            source: wgpu::ShaderSource::Wgsl(cutout_mover_source(self.cube_array_supported).into()),
        });
        MoverBeautyPipelines::new(|style, outputs| {
            let label = match (style, outputs) {
                (SpecularStyle::Pixel, ColourOutputs::Colour) => {
                    "Kinematic Brush Cutout Pipeline (pixel)"
                }
                (SpecularStyle::Smooth, ColourOutputs::Colour) => {
                    "Kinematic Brush Cutout Pipeline (smooth)"
                }
                (SpecularStyle::Pixel, ColourOutputs::HighlightFree) => {
                    "Kinematic Brush Cutout Pipeline (pixel, highlight-free)"
                }
                (SpecularStyle::Smooth, ColourOutputs::HighlightFree) => {
                    "Kinematic Brush Cutout Pipeline (smooth, highlight-free)"
                }
            };
            mover_colour_pipeline(
                device,
                &self.beauty_layout,
                &shader,
                self.depth_format,
                label,
                cutout_fragment_entry(style, outputs),
                &beauty_targets(outputs, self.highlight_free_format),
                wgpu::CompareFunction::Equal,
            )
        })
    }

    /// Blended over what is behind, as a static pane is.
    fn build_glass(&self, device: &GpuDevice) -> MoverStylePipelines {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kinematic Brush Glass Shader"),
            source: wgpu::ShaderSource::Wgsl(glass_mover_source(self.cube_array_supported).into()),
        });
        let build = |style, label| {
            mover_colour_pipeline(
                device,
                &self.beauty_layout,
                &shader,
                self.depth_format,
                label,
                glass_fragment_entry(style),
                &[Some(wgpu::ColorTargetState {
                    format: SCENE_COLOR_FORMAT,
                    blend: Some(GLASS_BLEND),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                wgpu::CompareFunction::Less,
            )
        };
        MoverStylePipelines {
            pixel: build(
                SpecularStyle::Pixel,
                "Kinematic Brush Glass Pipeline (pixel)",
            ),
            smooth: build(
                SpecularStyle::Smooth,
                "Kinematic Brush Glass Pipeline (smooth)",
            ),
        }
    }
}

#[cfg(test)]
#[path = "see_through_tests.rs"]
mod tests;
