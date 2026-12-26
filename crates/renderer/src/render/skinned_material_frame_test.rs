// GPU readback of the skinned mesh's material shading: the production
// `skinned_mesh_material.wgsl` and `material_shading.wgsl` composed with the
// mesh's own declarations, under one selected-static point light, rendered
// to both of the mesh's colour targets. The light loop's record gates are
// source-pinned in `mesh_pass::material_tests`; this proves what each slot does
// to the pixel.
// See: context/lib/rendering_pipeline.md §9

use super::gpu_test_harness::{GpuCtx, gpu_or_skip, wgsl_function, wgsl_item};
use super::loaded_texture::{placeholder_loaded_texture, upload_texture_data};
use super::material_plan::create_mip_character_model_sampler;
use postretro_entities::GlowLevel;
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use postretro_render_cpu::flash_clamp::ModelGlowClamp;
use postretro_render_cpu::model_glow::{AUTHORED_GLOW, PresentedGlow};
use wgpu::util::DeviceExt;

const MESH_WGSL: &str = include_str!("../shaders/skinned_mesh.wgsl");
const MATERIAL_WGSL: &str = include_str!("../shaders/skinned_mesh_material.wgsl");
const SHARED_WGSL: &str = include_str!("../shaders/material_shading.wgsl");
const FALLOFF_WGSL: &str = include_str!("../shaders/light_falloff.wgsl");
const LIGHT_EVAL_WGSL: &str = include_str!("../shaders/light_eval.wgsl");

const TARGET: u32 = 32;
const SLOT: u32 = 8;

/// The harness's bindings and quad, then the mesh's declarations and the
/// composed snippets. `fs_main` is the mesh's shade with the loop reduced to
/// the one record; `fs_legacy` is the pre-material composition. `material_wgsl`
/// is the mesh's material snippet, or a variant a test compares it against.
fn shader_source(material_wgsl: &str) -> String {
    let mut source = String::new();
    for header in [
        "struct CameraUniforms {",
        "struct SkinnedMaterialUniform {",
        "struct GpuLight {",
        "struct VertexOutput {",
    ] {
        source.push_str(wgsl_item(MESH_WGSL, header));
        source.push('\n');
    }
    source.push_str(wgsl_function(MESH_WGSL, "sample_post_retro"));
    source.push('\n');
    source.push_str(wgsl_function(
        LIGHT_EVAL_WGSL,
        "light_eval_cone_attenuation",
    ));
    source.push('\n');
    source.push_str(
        r#"
@group(0) @binding(0) var<uniform> camera: CameraUniforms;
@group(0) @binding(1) var base_texture: texture_2d<f32>;
@group(0) @binding(2) var emissive_texture: texture_2d<f32>;
@group(0) @binding(3) var spec_texture: texture_2d<f32>;
@group(0) @binding(4) var<uniform> material: SkinnedMaterialUniform;
@group(0) @binding(5) var normal_texture: texture_2d<f32>;
@group(0) @binding(6) var aniso_sampler: sampler;
@group(0) @binding(7) var<uniform> harness_light: GpuLight;
struct Harness { specular: u32, _pad0: u32, glow: vec2<u32> };
@group(0) @binding(8) var<uniform> harness: Harness;

// A unit quad in the z = 0 plane facing +Z, filling the target.
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    let corner = vec2<f32>(f32(index & 1u) * 2.0 - 1.0, f32(index >> 1u) * 2.0 - 1.0);
    var out: VertexOutput;
    out.clip_position = vec4<f32>(corner, 0.5, 1.0);
    out.uv = vec2<f32>((corner.x + 1.0) * 0.5, (1.0 - corner.y) * 0.5);
    out.world_normal = vec3<f32>(0.0, 0.0, 1.0);
    out.world_position = vec3<f32>(corner, 0.0);
    out.shadow_bias_scale = 1.0;
    out.world_tangent = vec3<f32>(1.0, 0.0, 0.0);
    out.bitangent_sign = 1.0;
    out.glow = harness.glow;
    return out;
}

struct HarnessOut {
    @location(0) colour: vec4<f32>,
    @location(1) highlight_free: vec4<f32>,
};

// The loop's diffuse for one unshadowed point record at normal `n`.
fn harness_diffuse(world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let to_light = harness_light.position_and_type.xyz - world_pos;
    let dist = length(to_light);
    let L = to_light / max(dist, 0.0001);
    let attenuation = light_eval_falloff(
        dist,
        harness_light.direction_and_range.w,
        bitcast<u32>(harness_light.color_and_falloff_model.w),
    );
    return harness_light.color_and_falloff_model.xyz * attenuation * max(dot(n, L), 0.0);
}

@fragment
fn fs_main(in: VertexOutput) -> HarnessOut {
    let base_color = textureSample(base_texture, aniso_sampler, in.uv);
    let n = normalize(in.world_normal);
    let m = skinned_material(
        in, n, dpdx(in.uv), dpdy(in.uv), dpdx(in.world_position), dpdy(in.world_position),
    );
    var specular = vec3<f32>(0.0);
    if harness.specular != 0u && m.spec.intensity > 0.0 {
        specular = skinned_light_specular(harness_light, 1.0, m);
    }
    let shaded = skinned_compose(base_color, harness_diffuse(in.world_position, m.n), specular, m);
    return HarnessOut(shaded.colour, shaded.highlight_free);
}

@fragment
fn fs_legacy(in: VertexOutput) -> HarnessOut {
    let base_color = textureSample(base_texture, aniso_sampler, in.uv);
    let lit = vec4<f32>(
        base_color.rgb * harness_diffuse(in.world_position, normalize(in.world_normal)),
        base_color.a,
    );
    return HarnessOut(lit, lit);
}
"#,
    );
    source.push_str(FALLOFF_WGSL);
    source.push('\n');
    source.push_str(SHARED_WGSL);
    source.push('\n');
    source.push_str(material_wgsl);
    source
}

/// What a frame binds: each slot `None` binds the production placeholder.
#[derive(Clone, Copy)]
struct Slots {
    specular: Option<[u8; 4]>,
    emissive: Option<[u8; 4]>,
    normal: Option<[u8; 4]>,
    emissive_strength: f32,
    smooth_style: bool,
    record_specular: bool,
    /// The instance's glow as its record packs it; `None` declares none.
    glow: Option<GlowLevel>,
}

const BARE: Slots = Slots {
    specular: None,
    emissive: None,
    normal: None,
    emissive_strength: 0.0,
    smooth_style: false,
    record_specular: true,
    glow: None,
};

const ALBEDO: [u8; 4] = [128, 128, 128, 255];

fn flat_texture(
    ctx: &GpuCtx,
    format: wgpu::TextureFormat,
    texel: [u8; 4],
    channels: usize,
) -> wgpu::TextureView {
    let bytes: Vec<u8> = (0..SLOT * SLOT)
        .flat_map(|_| texel[..channels].to_vec())
        .collect();
    upload_texture_data(
        &ctx.device,
        &ctx.queue,
        format,
        &[(SLOT, SLOT, bytes.as_slice())],
        "skinned material slot",
    )
    .1
}

/// Group-0 bytes: eye at (0, 0, 3), the style bit, everything else zero.
fn camera_bytes(smooth_style: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; 128];
    for (i, value) in [0.0f32, 0.0, 3.0].iter().enumerate() {
        bytes[64 + i * 4..68 + i * 4].copy_from_slice(&value.to_ne_bytes());
    }
    let flags: u32 = if smooth_style { 4 } else { 0 };
    bytes[124..128].copy_from_slice(&flags.to_ne_bytes());
    bytes
}

/// A white point record at (0.3, 0.2, 1.5), linear falloff over 10 units.
fn light_bytes() -> Vec<u8> {
    let words: [f32; 16] = [
        0.3,
        0.2,
        1.5,
        f32::from_bits(0),
        1.0,
        1.0,
        1.0,
        f32::from_bits(0),
        0.0,
        0.0,
        -1.0,
        10.0,
        0.0,
        0.0,
        0.0,
        0.0,
    ];
    words.iter().flat_map(|w| w.to_ne_bytes()).collect()
}

/// `level` as a frame outside the limiter presents it: unchanged.
pub(super) fn presented(level: GlowLevel) -> PresentedGlow {
    let mut clamp = ModelGlowClamp::default();
    clamp.begin_frame(None);
    clamp.present((), EmissiveFlashSource::DARK, level)
}

/// Both targets' pixels as `(colour, highlight_free)`.
fn render(ctx: &GpuCtx, slots: Slots, entry: &str) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
    render_with(ctx, slots, entry, MATERIAL_WGSL)
}

/// [`render`] with `material_wgsl` in place of the mesh's material snippet.
fn render_with(
    ctx: &GpuCtx,
    slots: Slots,
    entry: &str,
    material_wgsl: &str,
) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
    let device = &ctx.device;
    let placeholder = placeholder_loaded_texture(device, &ctx.queue);
    let base = flat_texture(ctx, wgpu::TextureFormat::Rgba8UnormSrgb, ALBEDO, 4);
    let specular = slots
        .specular
        .map(|t| flat_texture(ctx, wgpu::TextureFormat::Rgba8Unorm, t, 4))
        .unwrap_or_else(|| placeholder.specular_view.clone());
    let emissive = slots
        .emissive
        .map(|t| flat_texture(ctx, wgpu::TextureFormat::Rgba8UnormSrgb, t, 4))
        .unwrap_or_else(|| placeholder.emissive_view.clone());
    let normal = slots
        .normal
        .map(|t| flat_texture(ctx, wgpu::TextureFormat::Rg8Unorm, t, 2))
        .unwrap_or_else(|| placeholder.normal_view.clone());
    let sampler = create_mip_character_model_sampler(device, 1);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("skinned_material_frame_test shader"),
        source: wgpu::ShaderSource::Wgsl(shader_source(material_wgsl).into()),
    });
    let uniform = |label: &str, contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage: wgpu::BufferUsages::UNIFORM,
        })
    };
    let camera = uniform("camera", &camera_bytes(slots.smooth_style));
    let material = uniform(
        "material",
        &postretro_render_cpu::material_plan::model_material_uniform_plan(slots.emissive_strength)
            .uniform_bytes(postretro_render_cpu::surface_depth::SurfaceDepthQuality::On),
    );
    let light = uniform("light", &light_bytes());
    let mut harness_bytes = vec![0u8; 16];
    harness_bytes[..4].copy_from_slice(&u32::from(slots.record_specular).to_ne_bytes());
    let glow = slots.glow.map_or([0; 2], |level| presented(level).pack());
    harness_bytes[8..16].copy_from_slice(bytemuck::cast_slice(&glow));
    let harness = uniform("harness", &harness_bytes);
    let target_format = wgpu::TextureFormat::Rgba32Float;
    let target_state = Some(wgpu::ColorTargetState {
        format: target_format,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("skinned_material_frame_test pipeline"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[target_state.clone(), target_state],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let layout = pipeline.get_bind_group_layout(0);
    // `fs_legacy` reads only the albedo, and `vs_main` the harness; an auto
    // layout drops what neither does.
    let resources: Vec<(u32, wgpu::BindingResource)> = vec![
        (0, camera.as_entire_binding()),
        (1, wgpu::BindingResource::TextureView(&base)),
        (2, wgpu::BindingResource::TextureView(&emissive)),
        (3, wgpu::BindingResource::TextureView(&specular)),
        (4, material.as_entire_binding()),
        (5, wgpu::BindingResource::TextureView(&normal)),
        (6, wgpu::BindingResource::Sampler(&sampler)),
        (7, light.as_entire_binding()),
        (8, harness.as_entire_binding()),
    ];
    let used: &[u32] = if entry == "fs_legacy" {
        &[1, 6, 7, 8]
    } else {
        &[0, 1, 2, 3, 4, 5, 6, 7, 8]
    };
    let entries: Vec<wgpu::BindGroupEntry> = resources
        .into_iter()
        .filter(|(binding, _)| used.contains(binding))
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
        .collect();
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("skinned_material_frame_test bind group"),
        layout: &layout,
        entries: &entries,
    });
    let targets: [wgpu::Texture; 2] = std::array::from_fn(|_| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("skinned_material_frame_test target"),
            size: wgpu::Extent3d {
                width: TARGET,
                height: TARGET,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    });
    let views: Vec<_> = targets
        .iter()
        .map(|t| t.create_view(&Default::default()))
        .collect();
    let row_bytes = (TARGET * 16).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readbacks: Vec<_> = (0..2)
        .map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("skinned_material_frame_test readback"),
                size: u64::from(row_bytes * TARGET),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        })
        .collect();
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let attachments: Vec<_> = views
            .iter()
            .map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            })
            .collect();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("skinned_material_frame_test pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..4, 0..1);
    }
    for (target, readback) in targets.iter().zip(&readbacks) {
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_bytes),
                    rows_per_image: Some(TARGET),
                },
            },
            wgpu::Extent3d {
                width: TARGET,
                height: TARGET,
                depth_or_array_layers: 1,
            },
        );
    }
    ctx.queue.submit([encoder.finish()]);
    for readback in &readbacks {
        readback.slice(..).map_async(wgpu::MapMode::Read, |result| {
            result.expect("map skinned_material_frame_test readback");
        });
    }
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll skinned_material_frame_test device");
    let mut read = readbacks.iter().map(|readback| {
        let bytes = readback
            .slice(..)
            .get_mapped_range()
            .expect("buffer mapped for readback");
        let mut pixels = Vec::with_capacity((TARGET * TARGET) as usize);
        for row in bytes.chunks(row_bytes as usize) {
            for texel in row[..(TARGET * 16) as usize].as_chunks::<16>().0 {
                pixels.push(std::array::from_fn(|c| {
                    f32::from_ne_bytes(texel[c * 4..c * 4 + 4].try_into().unwrap())
                }));
            }
        }
        pixels
    });
    let colour = read.next().unwrap();
    let highlight_free = read.next().unwrap();
    (colour, highlight_free)
}

fn largest_difference(a: &[[f32; 4]], b: &[[f32; 4]]) -> f32 {
    a.iter()
        .zip(b)
        .flat_map(|(x, y)| (0..3).map(move |c| (x[c] - y[c]).abs()))
        .fold(0.0, f32::max)
}

fn srgb_to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

// A model with no siblings shades as before the material work, to the bit,
// on both targets.
#[test]
fn a_model_without_siblings_matches_the_pre_material_shading_exactly() {
    let Some(ctx) =
        gpu_or_skip("a_model_without_siblings_matches_the_pre_material_shading_exactly")
    else {
        return;
    };
    let (legacy, _) = render(&ctx, BARE, "fs_legacy");
    for smooth_style in [false, true] {
        let (colour, highlight_free) = render(
            &ctx,
            Slots {
                smooth_style,
                ..BARE
            },
            "fs_main",
        );
        assert_eq!(colour, legacy, "colour, smooth {smooth_style}");
        assert_eq!(
            highlight_free, legacy,
            "highlight-free, smooth {smooth_style}"
        );
    }
}

// Specular R = 0 draws no highlight; R > 0 draws one that the highlight-free
// target leaves out; a record outside the selected-static range draws none.
#[test]
fn specular_intensity_draws_a_highlight_the_highlight_free_target_excludes() {
    let Some(ctx) =
        gpu_or_skip("specular_intensity_draws_a_highlight_the_highlight_free_target_excludes")
    else {
        return;
    };
    let (legacy, _) = render(&ctx, BARE, "fs_legacy");
    let dark = Slots {
        specular: Some([0, 0, 0, 255]),
        ..BARE
    };
    let (colour, free) = render(&ctx, dark, "fs_main");
    assert_eq!(colour, legacy, "R = 0 draws no highlight");
    assert_eq!(free, legacy);

    // R = 1, smoothness 0.8 (exponent ≈ 1219 → tight), untinted.
    let shiny = Slots {
        specular: Some([255, 0, 204, 255]),
        ..BARE
    };
    for smooth_style in [false, true] {
        let (colour, free) = render(
            &ctx,
            Slots {
                smooth_style,
                ..shiny
            },
            "fs_main",
        );
        assert_eq!(
            free, legacy,
            "the highlight-free target excludes the highlight"
        );
        let lift = largest_difference(&colour, &legacy);
        assert!(
            lift > 0.05,
            "R > 0 draws a highlight (smooth {smooth_style}): {lift}"
        );
        for (c, l) in colour.iter().zip(&legacy) {
            for channel in 0..3 {
                assert!(c[channel] >= l[channel], "a highlight only adds light");
            }
        }
    }
    let gated = Slots {
        record_specular: false,
        ..shiny
    };
    assert_eq!(
        render(&ctx, gated, "fs_main").0,
        legacy,
        "a non-selected record draws none"
    );
}

// Glow adds strength × texel to every pixel, highlight or not, on both
// targets; at strength 0 the texel adds nothing.
#[test]
fn emissive_adds_strength_times_texel_on_both_targets() {
    let Some(ctx) = gpu_or_skip("emissive_adds_strength_times_texel_on_both_targets") else {
        return;
    };
    let (legacy, _) = render(&ctx, BARE, "fs_legacy");
    let texel = [255, 128, 0, 255];
    let glow = Slots {
        emissive: Some(texel),
        emissive_strength: 2.0,
        ..BARE
    };
    let (colour, free) = render(&ctx, glow, "fs_main");
    let expected = texel.map(srgb_to_linear);
    for target in [&colour, &free] {
        for (c, l) in target.iter().zip(&legacy) {
            for channel in 0..3 {
                let added = c[channel] - l[channel];
                assert!(
                    (added - 2.0 * expected[channel]).abs() < 2e-3,
                    "channel {channel}: added {added}, expected {}",
                    2.0 * expected[channel]
                );
            }
        }
    }
    let unlit = Slots {
        emissive_strength: 0.0,
        ..glow
    };
    assert_eq!(render(&ctx, unlit, "fs_main").0, legacy);
}

/// The material's glow as it read before an instance could declare one.
const EMISSIVE_BEFORE_GLOW: &str = r#"fn skinned_emissive(in: VertexOutput, ddx: vec2<f32>, ddy: vec2<f32>) -> vec3<f32> {
    var emissive = vec3<f32>(0.0);
    if material.emissive_strength > 0.0 {
        emissive = sample_post_retro(emissive_texture, aniso_sampler, in.uv, ddx, ddy).rgb
            * material.emissive_strength;
    }
    return emissive;
}"#;

/// A lit, shiny surface whose material glows at `strength`.
fn glowing(strength: f32) -> Slots {
    Slots {
        specular: Some([255, 0, 204, 255]),
        emissive: Some([255, 128, 40, 255]),
        emissive_strength: strength,
        ..BARE
    }
}

// An instance that declares no glow draws the same bits as before instances
// could, on both targets.
#[test]
fn an_undeclared_glow_matches_the_shading_before_glow_exactly() {
    let Some(ctx) = gpu_or_skip("an_undeclared_glow_matches_the_shading_before_glow_exactly")
    else {
        return;
    };
    let before = MATERIAL_WGSL.replace(
        wgsl_function(MATERIAL_WGSL, "skinned_emissive"),
        EMISSIVE_BEFORE_GLOW,
    );
    assert_ne!(before, MATERIAL_WGSL);
    for strength in [0.0, 0.37, 2.0, 17.0, 64.0] {
        for smooth_style in [false, true] {
            let slots = Slots {
                smooth_style,
                ..glowing(strength)
            };
            assert_eq!(
                render(&ctx, slots, "fs_main"),
                render_with(&ctx, slots, "fs_main", &before),
                "strength {strength}, smooth {smooth_style}"
            );
        }
    }
}

// A declared glow multiplies the material's strength and tints the texel, on
// both targets alike, and leaves the lit surface and its highlight alone.
#[test]
fn a_declared_glow_scales_and_tints_the_glow_alone_on_both_targets() {
    let Some(ctx) = gpu_or_skip("a_declared_glow_scales_and_tints_the_glow_alone_on_both_targets")
    else {
        return;
    };
    let bytes = [255u8, 128, 40];
    let texel = bytes.map(srgb_to_linear);
    // A device may decode sRGB half a code off; software drivers do.
    let decode_slack = bytes.map(|byte| (srgb_to_linear(byte) - srgb_to_linear(byte - 1)) / 2.0);
    let (lit, lit_free) = render(&ctx, glowing(0.0), "fs_main");
    assert_ne!(lit, lit_free, "the surface has a highlight to leave alone");
    let declared = |material: f32, strength: f32, color: [f32; 3]| {
        let slots = Slots {
            glow: Some(GlowLevel { strength, color }),
            ..glowing(material)
        };
        render(&ctx, slots, "fs_main")
    };
    // The last asks for 180, past the 64 a strength may reach.
    for (material, strength, color, product) in [
        (2.0f32, 1.5f32, [1.0f32, 1.0, 1.0], 3.0f32),
        (2.0, 0.25, [0.5, 1.0, 0.0], 0.5),
        (9.0, 20.0, [0.25, 0.0, 1.0], 64.0),
    ] {
        let (colour, free) = declared(material, strength, color);
        for (target, unlit) in [(&colour, &lit), (&free, &lit_free)] {
            for (pixel, base) in target.iter().zip(unlit) {
                for channel in 0..3 {
                    let added = pixel[channel] - base[channel];
                    let glow = color[channel] * product;
                    let expected = texel[channel] * glow;
                    let slack = decode_slack[channel] * glow;
                    assert!(
                        (added - expected).abs() <= 2e-3 + expected * 2e-3 + slack,
                        "{material} × {strength}, channel {channel}: added {added}, \
                         expected {expected}"
                    );
                }
                assert_eq!(pixel[3], base[3]);
            }
        }
    }
    // `AUTHORED_GLOW` draws what declaring none does; 0 is dark, and undeclared
    // is not.
    let authored = render(&ctx, glowing(2.0), "fs_main");
    assert_eq!(
        declared(2.0, AUTHORED_GLOW.strength, AUTHORED_GLOW.color),
        authored
    );
    assert_eq!(declared(2.0, 0.0, [1.0; 3]), (lit, lit_free));
    assert_ne!(declared(2.0, 0.0, [1.0; 3]), authored);
}

// An authored normal slot tilts the shading normal: diffuse changes, and the
// highlight moves.
#[test]
fn a_normal_slot_changes_the_shading() {
    let Some(ctx) = gpu_or_skip("a_normal_slot_changes_the_shading") else {
        return;
    };
    let shiny = Slots {
        specular: Some([255, 0, 204, 255]),
        ..BARE
    };
    let (flat, flat_free) = render(&ctx, shiny, "fs_main");
    // Tangent-space (0.5, 0, 0.87): tilted toward +X.
    let tilted = Slots {
        normal: Some([191, 128, 0, 0]),
        ..shiny
    };
    let (bumped, bumped_free) = render(&ctx, tilted, "fs_main");
    assert!(
        largest_difference(&flat_free, &bumped_free) > 0.02,
        "diffuse reads the normal"
    );
    assert!(
        largest_difference(&flat, &bumped) > 0.05,
        "the highlight reads the normal"
    );
    // A neutral authored normal (8×8, not the 1×1 placeholder) lands within
    // decode precision of the vertex normal.
    let neutral = Slots {
        normal: Some([128, 128, 0, 0]),
        ..shiny
    };
    let (_, neutral_free) = render(&ctx, neutral, "fs_main");
    assert!(largest_difference(&flat_free, &neutral_free) < 0.01);
}
