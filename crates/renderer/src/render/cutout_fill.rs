// The cutout fill's shaders and pipelines: cutout copies of forward, the glossy
// overlay and the floor's march, built by the first level that needs them.
// See: context/lib/rendering_pipeline.md §3, §7.2, §7.3 (Surface Depth)

use std::sync::OnceLock;

use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;

use super::forward_pipelines::{forward_pipeline, glossy_forward_pipeline, scene_colour_target};
use super::glossy_floor::{GLOSSY_FLOOR_MARCH_SHADER_SOURCE, cut_entry, march_pipeline};
use super::glossy_overlay::{
    GLOSSY_OVERLAY_SHADER_SOURCE, GLOSSY_STYLES, GlossyOverlayForm, overlay_pipeline, style_index,
};
use super::{GpuDevice, LevelResourceSet, SHADER_SOURCE, strip_point_shadow_cube};

const CUTOUT_FILL_SHADER: &str = include_str!("../shaders/cutout_fill.wgsl");

/// One statement of a composed source, and what a cutout's copy has instead.
type Edit = (&'static str, &'static str);

/// The march's fade, in every shader that marches a cutout, so all of them read
/// one relief. The fill it fades by comes in from the caller, which needs it too:
/// each fragment works it out once.
const MARCH_EDITS: [Edit; 2] = [
    (
        "fn surface_depth_resolve(\n",
        "fn surface_depth_resolve(\n    cutout_amount: f32,\n",
    ),
    (
        "        surface_depth_lod_fade(lod),\n",
        "        cutout_lod_fade(lod, cutout_amount),\n",
    ),
];

/// Forward's shading of a filled pixel: a bar's, lit in the bars' share. The
/// march's own terms leave as the fill takes over, so a whole fill, which skips
/// the march, joins what precedes it. The march's call is the pre-pass's own.
const FORWARD_EDITS: [Edit; 7] = [
    (
        "    let depth = surface_depth_resolve(\n",
        "    let cutout = cutout_fill(ddx, ddy, ddx_world, ddy_world, mesh_n, V, view_distance);\n    \
         let depth = surface_depth_resolve(\n        cutout.amount,\n",
    ),
    (
        "    let shade_uv = depth.uv;\n",
        "    let shade_uv = depth.uv;\n    let cutout_lit = cutout_lit_share(cutout);\n",
    ),
    (
        "    let N_shade = select(depth.normal, N_bump, depth.hit_top);\n",
        "    let N_shade = cutout_shading_normal(\n        \
         select(depth.normal, N_bump, depth.hit_top), N_bump, cutout);\n",
    ),
    (
        "    indirect = indirect * surface_depth_indirect_ao(depth, light_terms);\n",
        "    indirect = indirect * cutout_indirect_ao(\n        \
         surface_depth_indirect_ao(depth, light_terms), cutout, light_terms);\n",
    ),
    (
        "        + static_direct;\n",
        "        + static_direct * cutout_lit;\n",
    ),
    (
        "        specular_sum = world_static_specular(\n",
        "        specular_sum = cutout_lit * world_static_specular(\n",
    ),
    (
        "        total_light = total_light + effective_color * attenuation * NdotL * depth_visibility;\n",
        "        total_light = total_light + effective_color * attenuation * NdotL\n            \
         * mix(depth_visibility, 1.0, cutout.amount) * cutout_lit;\n",
    ),
];

/// The overlay's march, which the floor's shader shares.
const OVERLAY_MARCH_EDIT: Edit = (
    "    return surface_depth_resolve(in.uv, in.world_position, mesh_n, normalize(view_vector),\n",
    "    let cutout = cutout_fill(d.ddx, d.ddy, d.ddx_world, d.ddy_world, mesh_n,\n        \
     normalize(view_vector), length(view_vector));\n    \
     return surface_depth_resolve(cutout.amount, in.uv, in.world_position, mesh_n,\n        \
     normalize(view_vector),\n",
);

/// The floor march's cut, following the pre-pass's: a filled hole has no floor
/// showing through it to take the layer.
const FLOOR_MARCH_EDITS: [Edit; 2] = [
    OVERLAY_MARCH_EDIT,
    (
        "    return sample_post_retro(base_texture, aniso_sampler, uv, d.ddx, d.ddy).a < 0.5;\n",
        "    let view_vector = uniforms.camera_position - in.world_position;\n    \
         let cutout = cutout_fill(d.ddx, d.ddy, d.ddx_world, d.ddy_world,\n        \
         normalize(in.world_normal), normalize(view_vector), length(view_vector));\n    \
         return cutout.amount <= 0.0\n        \
         && sample_post_retro(base_texture, aniso_sampler, uv, d.ddx, d.ddy).a < 0.5;\n",
    ),
];

/// `source` with the fill beside it, the march's edits and `edits` made. Panics,
/// at the build that composes it, if `source` no longer holds an edited statement
/// exactly once.
fn with_cutout_fill(source: &str, edits: &[Edit]) -> String {
    let mut composed = format!("{source}\n{CUTOUT_FILL_SHADER}\n");
    for (statement, replacement) in MARCH_EDITS.iter().chain(edits) {
        assert_eq!(
            composed.matches(statement).count(),
            1,
            "a cutout's shader edits one `{statement}`"
        );
        composed = composed.replace(statement, replacement);
    }
    composed
}

/// A cutout shader that reads the fill and hands it to the march itself: the
/// pre-pass.
pub(crate) fn cutout_march_source(source: &str) -> String {
    with_cutout_fill(source, &[])
}

/// Forward's source as a cutout with relief shades, for an adapter with or
/// without cube-array shadows.
pub(crate) fn cutout_forward_source(cube_array_supported: bool) -> String {
    let source = with_cutout_fill(SHADER_SOURCE, &FORWARD_EDITS);
    if cube_array_supported {
        source
    } else {
        strip_point_shadow_cube(&source)
    }
}

/// The glossy overlay's source for the same cutouts: it reflects from the texel
/// and about the normal its march finds, which must be forward's.
pub(crate) fn cutout_overlay_source() -> String {
    with_cutout_fill(GLOSSY_OVERLAY_SHADER_SOURCE, &[OVERLAY_MARCH_EDIT])
}

pub(crate) fn cutout_floor_march_source() -> String {
    with_cutout_fill(GLOSSY_FLOOR_MARCH_SHADER_SOURCE, &FLOOR_MARCH_EDITS)
}

/// The pipelines that draw a cutout with relief, in three groups by what a level
/// needs. Every such cutout takes them, not only one whose walls can close a
/// hole: the pre-pass fades the march of them all alike, and forward tests its
/// depth `Equal`. They live with the renderer, so a second level builds none.
///
/// Every level build calls [`Self::prepare`] before its set can publish: on the
/// upload thread in play, so no frame waits for one. They are not built at full
/// init with the shared forms, because few levels have such a texture and each
/// form is a whole forward shader. A frame reads what a level build left; the
/// groups do not depend on the reflection tier or style, so changing either
/// compiles nothing.
pub(crate) struct CutoutFillPipelines {
    forward_layout: wgpu::PipelineLayout,
    overlay_layout: wgpu::PipelineLayout,
    floor_march_layout: wgpu::PipelineLayout,
    cube_array_supported: bool,
    /// Shared by the groups' forward forms.
    forward_shader: OnceLock<wgpu::ShaderModule>,
    /// Any level with such a cutout.
    one_output: OnceLock<wgpu::RenderPipeline>,
    /// A level with glossy faces and a matte cutout, indexed by whether the
    /// frame runs the floor layer.
    masked: OnceLock<[wgpu::RenderPipeline; 2]>,
    /// A level with a glossy cutout.
    glossy: OnceLock<GlossyCutoutPipelines>,
}

struct GlossyCutoutPipelines {
    /// Indexed by whether the frame runs the floor layer.
    written: [wgpu::RenderPipeline; 2],
    /// Indexed `[floor][style]`. A cutout with relief always marches, so the
    /// overlay's other forms never draw one.
    overlay: [[wgpu::RenderPipeline; 2]; 2],
    /// Indexed by style.
    floor_march: [wgpu::RenderPipeline; 2],
}

impl CutoutFillPipelines {
    /// Holds the three layouts and builds nothing.
    pub(in crate::render) fn new(
        forward_layout: wgpu::PipelineLayout,
        overlay_layout: wgpu::PipelineLayout,
        floor_march_layout: wgpu::PipelineLayout,
        cube_array_supported: bool,
    ) -> Self {
        Self {
            forward_layout,
            overlay_layout,
            floor_march_layout,
            cube_array_supported,
            forward_shader: OnceLock::new(),
            one_output: OnceLock::new(),
            masked: OnceLock::new(),
            glossy: OnceLock::new(),
        }
    }

    /// Build what `level`'s materials need and no earlier level built.
    pub(in crate::render) fn prepare(&self, device: &GpuDevice, level: &LevelResourceSet) {
        let (mut matte, mut glossy) = (false, false);
        for bucket in 0..level.gpu_textures.len() as u32 {
            if level.bucket_is_carved_cutout(bucket) {
                let reflects = level.glossy.is_some() && level.bucket_is_glossy(bucket);
                glossy |= reflects;
                matte |= !reflects;
            }
        }
        if !matte && !glossy {
            return;
        }
        let started = std::time::Instant::now();
        let held = self.held();
        self.one_output.get_or_init(|| {
            forward_pipeline(
                device,
                &self.forward_layout,
                self.forward_shader(device),
                "Cutout Fill Pipeline",
                "fs_main",
                &[scene_colour_target()],
            )
        });
        if matte && level.glossy.is_some() {
            self.masked.get_or_init(|| {
                self.forward_forms(
                    device,
                    [
                        "Cutout Fill Pipeline (static diffuse masked)",
                        "Cutout Fill Pipeline (static diffuse masked, highlight-free)",
                    ],
                    false,
                )
            });
        }
        if glossy {
            self.glossy.get_or_init(|| self.glossy_pipelines(device));
        }
        let built = self.held() - held;
        if built > 0 {
            log::info!(
                "[Renderer] Cutout fill: {built} pipeline(s) in {:.1}ms",
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    /// Pipelines built so far.
    fn held(&self) -> usize {
        usize::from(self.one_output.get().is_some())
            + self.masked.get().map_or(0, |masked| masked.len())
            + self.glossy.get().map_or(0, |glossy| {
                glossy.written.len()
                    + glossy.overlay.iter().flatten().count()
                    + glossy.floor_march.len()
            })
    }

    fn forward_shader(&self, device: &GpuDevice) -> &wgpu::ShaderModule {
        self.forward_shader.get_or_init(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Cutout Fill Shader"),
                source: wgpu::ShaderSource::Wgsl(
                    cutout_forward_source(self.cube_array_supported).into(),
                ),
            })
        })
    }

    /// Forward's two forms on a level with glossy faces: without the floor
    /// layer's highlight-free colour, then with it.
    fn forward_forms(
        &self,
        device: &GpuDevice,
        labels: [&str; 2],
        written: bool,
    ) -> [wgpu::RenderPipeline; 2] {
        std::array::from_fn(|floor| {
            glossy_forward_pipeline(
                device,
                &self.forward_layout,
                self.forward_shader(device),
                &scene_colour_target(),
                labels[floor],
                written,
                floor == 1,
            )
        })
    }

    fn glossy_pipelines(&self, device: &GpuDevice) -> GlossyCutoutPipelines {
        let overlay = cutout_overlay_source();
        let floor_march = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cutout Fill Glossy Floor March Shader"),
            source: wgpu::ShaderSource::Wgsl(cutout_floor_march_source().into()),
        });
        let march = GlossyOverlayForm::March;
        GlossyCutoutPipelines {
            written: self.forward_forms(
                device,
                [
                    "Cutout Fill Pipeline (static diffuse)",
                    "Cutout Fill Pipeline (static diffuse, highlight-free)",
                ],
                true,
            ),
            overlay: [GlossyOverlayForm::entry, GlossyOverlayForm::floor_entry].map(|entry| {
                GLOSSY_STYLES.map(|style| {
                    overlay_pipeline(device, &self.overlay_layout, &overlay, entry(march, style))
                })
            }),
            floor_march: GLOSSY_STYLES.map(|style| {
                march_pipeline(
                    device,
                    &self.floor_march_layout,
                    &floor_march,
                    cut_entry(style),
                )
            }),
        }
    }

    /// Forward with its one output: a level without glossy faces, reflection
    /// quality off, and the planar mirror.
    pub(in crate::render) fn one_output(&self) -> Option<&wgpu::RenderPipeline> {
        self.one_output.get()
    }

    /// Forward for a matte cutout on a level drawing glossy faces.
    pub(in crate::render) fn masked(&self, floor_layer: bool) -> Option<&wgpu::RenderPipeline> {
        self.masked
            .get()
            .map(|forms| &forms[usize::from(floor_layer)])
    }

    /// Forward for a glossy cutout.
    pub(in crate::render) fn written(&self, floor_layer: bool) -> Option<&wgpu::RenderPipeline> {
        self.glossy
            .get()
            .map(|glossy| &glossy.written[usize::from(floor_layer)])
    }

    pub(in crate::render) fn overlay(
        &self,
        style: FluidReflectionStyle,
        floor_layer: bool,
    ) -> Option<&wgpu::RenderPipeline> {
        self.glossy
            .get()
            .map(|glossy| &glossy.overlay[usize::from(floor_layer)][style_index(style)])
    }

    pub(in crate::render) fn floor_march(
        &self,
        style: FluidReflectionStyle,
    ) -> Option<&wgpu::RenderPipeline> {
        self.glossy
            .get()
            .map(|glossy| &glossy.floor_march[style_index(style)])
    }
}

#[cfg(test)]
#[path = "cutout_fill_tests.rs"]
mod tests;
