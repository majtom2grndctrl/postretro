//! Adapter-backed fluid surface draw through the production capture recorder,
//! plus the reflection-target lifecycle, tier and pass-count cases.
//! Screen-space reflection correctness cases live in `fluid_reflection_frame_test.rs`.
//! See: context/lib/rendering_pipeline.md §7.3a

use super::{
    ClearColor, FirstPersonPass, FluidSurfaceDraw, Renderer, ShLanding, ShSampleRegionSets,
};
use glam::{Mat4, Vec2, Vec3, Vec4};
use postretro_level_format::environment_volumes::{
    EnvironmentSurfaceFace, EnvironmentSurfaceVertex, EnvironmentVolumeRecord,
};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_LOBE_COUNT, ReflectionProbeClass,
    ReflectionProbeFluidBinding, ReflectionProbeLightShare, ReflectionProbeRecord,
    ReflectionProbesSection,
};
use postretro_level_format::sh_volume::AnimationDescriptor;
use postretro_level_loader::ShDrainBatch;
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_REFLECTION_ALL_TERMS, FLUID_REFLECTION_NO_PROBE, FluidReflectionFragment,
    FluidReflectionLights, REFLECTION_SCREEN_MISS, reflection_box_hit, reflection_fragment,
    reflection_lookup, reflection_mirror,
};
use postretro_render_cpu::fluid_surface::reflection_search::{
    FluidReflectionSearchStatus, reflection_distance_sample, reflection_search,
};
use postretro_render_cpu::fluid_surface::reflection_style::{
    FLUID_REFLECTION_STYLE_SMOOTH, FluidReflectionStyle, FluidTexelAxes,
};
use postretro_render_cpu::fluid_surface::{
    FLUID_PARAMS_WINDOW_BYTES, FLUID_SLOTS_PER_WINDOW, FluidShaderVariant, FluidSurfaceLook,
    slot_window,
};
use postretro_render_cpu::frame_uniforms::LightTermMask;
use postretro_render_cpu::render_extent::{Extent, RenderResolutionPolicy};
use postretro_render_cpu::sh_compose::f16_bits_to_f32;
use postretro_render_cpu::sh_volume::{
    ANIMATION_DESCRIPTOR_SIZE, build_animation_buffers_from_descriptors,
};
use postretro_visibility::{CameraCullVisibility, VisibilityPath, VisibleCells};

pub(super) const SIDE: u32 = 16;
const WHITE: ClearColor = ClearColor {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};
const ALL: VisibleCells = VisibleCells::DrawAll;

pub(super) fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(SIDE, SIDE) {
        Ok(mut renderer) => {
            // The level the fluid installs into: no geometry, no lighting.
            renderer.install_empty_level_for_test();
            Some(renderer)
        }
        Err(error) if error.to_string().contains("requires a GPU adapter") => {
            eprintln!("[FluidSurfaceProof] skipped: no adapter ({error:#})");
            None
        }
        Err(error) => panic!("adapter present but renderer initialization failed: {error:#}"),
    }
}

fn clear_draw(volume_index: u32, opacity: f32) -> FluidSurfaceDraw {
    look_draw(volume_index, FluidSurfaceLook::surface_only(opacity))
}

pub(super) fn look_draw(volume_index: u32, look: FluidSurfaceLook) -> FluidSurfaceDraw {
    FluidSurfaceDraw {
        volume_index,
        params: look.pack(),
    }
}

/// A screen-height quad spanning clip x `x0..x1` at clip depth 0.5 under an
/// identity view-projection, its outward normal toward the capture camera at
/// z = −1, so it is seen from outside its volume.
pub(super) fn fluid_quad(x0: f32, x1: f32) -> EnvironmentVolumeRecord {
    // Texel UVs over one tile of the 64-texel placeholder checkerboard.
    let corner = |x: f32, y: f32| EnvironmentSurfaceVertex {
        position: [x, y, 0.5],
        uv: [(x + 1.0) * 32.0, (y + 1.0) * 32.0],
    };
    EnvironmentVolumeRecord {
        source_entity: 0,
        priority: 0,
        gravity: None,
        push: None,
        fluid: "water".to_string(),
        brushes: Vec::new(),
        surface_faces: vec![EnvironmentSurfaceFace {
            texture_index: 0,
            vertices: vec![
                corner(x0, -1.0),
                corner(x0, 1.0),
                corner(x1, 1.0),
                corner(x1, -1.0),
            ],
        }],
    }
}

pub(super) fn full_screen_fluid() -> EnvironmentVolumeRecord {
    fluid_quad(-1.0, 1.0)
}

/// The same quad wound the other way: its outward normal points away from
/// the camera, so the camera sees it from inside its volume.
fn full_screen_fluid_from_inside() -> EnvironmentVolumeRecord {
    let mut volume = full_screen_fluid();
    volume.surface_faces[0].vertices.reverse();
    volume
}

/// One captured frame's RGBA8 pixels at the renderer's capture extent.
fn capture(renderer: &mut Renderer) -> Vec<u8> {
    capture_from(renderer, Vec3::new(0.0, 0.0, -1.0))
}

/// [`capture`] with the shading camera at `camera`; the identity
/// view-projection still frames the quads, so only lighting, fog and
/// reflection see the move.
pub(super) fn capture_from(renderer: &mut Renderer, camera: Vec3) -> Vec<u8> {
    capture_through(renderer, Mat4::IDENTITY, camera)
}

/// One captured frame under `view_proj`, shaded from `camera`.
pub(super) fn capture_through(renderer: &mut Renderer, view_proj: Mat4, camera: Vec3) -> Vec<u8> {
    renderer
        .capture_frame_indirect(
            CameraCullVisibility {
                cells: &ALL,
                path: VisibilityPath::EmptyWorldFallback,
            },
            &[],
            &[],
            &[],
            ShSampleRegionSets {
                visible_cells: &ALL,
                fog_cells: &[],
                movers: &[],
            },
            None,
            view_proj,
            camera,
            &[],
            &[],
            1.0,
            WHITE,
            true,
            FirstPersonPass::Omit,
            ShLanding::Whole,
            ShDrainBatch::default(),
        )
        .unwrap()
        .frame
        .unwrap()
}

/// Mean red channel of one captured frame over its left and right halves.
fn capture_mean_red_halves(renderer: &mut Renderer) -> (f32, f32) {
    let pixels = capture(renderer);
    let (mut left, mut right) = (0u32, 0u32);
    for (index, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if (index as u32 % SIDE) < SIDE / 2 {
            left += u32::from(px[0]);
        } else {
            right += u32::from(px[0]);
        }
    }
    let half_count = (pixels.len() / 8) as f32;
    (left as f32 / half_count, right as f32 / half_count)
}

fn capture_mean_red(renderer: &mut Renderer) -> f32 {
    let (left, right) = capture_mean_red_halves(renderer);
    (left + right) * 0.5
}

/// `screen_effects.wgsl`'s `soft_knee_tonemap` knee: identity at or below
/// this peak channel.
const CAPTURE_KNEE_START: f32 = 0.98;

/// The capture's encoding of one linear HDR scene colour: the resolve
/// shader's soft-knee tonemap, then the `Rgba8UnormSrgb` capture target's
/// sRGB transfer. Pinned to both by
/// `capture_encode_mirrors_the_soft_knee_tonemap_and_srgb_target`.
pub(super) fn capture_encode(linear: Vec3) -> [u8; 3] {
    let peak = linear.max_element();
    let toned = if peak <= CAPTURE_KNEE_START {
        linear
    } else {
        let width = 1.0 - CAPTURE_KNEE_START;
        let excess = peak - CAPTURE_KNEE_START;
        linear * ((CAPTURE_KNEE_START + width * excess / (excess + width)) / peak)
    };
    toned.to_array().map(linear_to_srgb)
}

fn linear_to_srgb(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let encoded = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

/// World position of capture pixel (`column`, `row`)'s centre on a
/// [`fluid_quad`] face: clip depth 0.5 under the identity view-projection,
/// row 0 at the top.
pub(super) fn pixel_world(column: u32, row: u32) -> Vec3 {
    let step = 2.0 / SIDE as f32;
    Vec3::new(
        (column as f32 + 0.5) * step - 1.0,
        1.0 - (row as f32 + 0.5) * step,
        0.5,
    )
}

/// Every water array layer's distance tile of `section`, decoded to f32, row-major
/// with its border: what the GPU's R16Float distance array holds.
fn distance_tiles(section: &ReflectionProbesSection) -> Vec<Vec<f32>> {
    (0..section.tile_count(ReflectionProbeClass::Water))
        .map(|layer| {
            section
                .distance_tile(ReflectionProbeClass::Water, layer)
                .as_chunks::<2>()
                .0
                .iter()
                .map(|bytes| f16_bits_to_f32(u16::from_le_bytes(*bytes)))
                .collect()
        })
        .collect()
}

/// A probe term as the CPU reference evaluates it: the level's probes, each
/// array layer's uniform capture colour and decoded distance tile, and the
/// row's reflectivity.
pub(super) struct ReferenceProbes<'a> {
    section: &'a ReflectionProbesSection,
    layer_colours: &'a [Vec3],
    distances: Vec<Vec<f32>>,
    reflectivity: f32,
}

impl<'a> ReferenceProbes<'a> {
    pub(super) fn new(
        section: &'a ReflectionProbesSection,
        layer_colours: &'a [Vec3],
        reflectivity: f32,
    ) -> Self {
        Self {
            section,
            layer_colours,
            distances: distance_tiles(section),
            reflectivity,
        }
    }

    /// The distance tile at `layer`, sampled as the GPU's linear-clamp
    /// sampler reads it at level 0.
    fn distance(&self, layer: u32, uv: Vec2) -> f32 {
        reflection_distance_sample(
            &self.distances[layer as usize],
            self.section.water.tile_dimension,
            uv,
        )
    }
}

/// What the capture reads at (`column`, `row`) from the CPU references alone:
/// a smooth-style [`fluid_quad`] fragment drawing the straight-alpha
/// `surface`, its probe term (`reflection_fragment`, with no animated
/// lights, its distance search reading the section's own distance tiles) when
/// `probe` names one, with no screen-space hit (c = 0: a probe-only
/// expectation), blended straight-alpha over the white clear, then
/// [`capture_encode`]d.
pub(super) fn expected_pixel(
    camera: Vec3,
    column: u32,
    row: u32,
    surface: Vec4,
    probe: u32,
    probes: &ReferenceProbes<'_>,
) -> [u8; 3] {
    let fragment = FluidReflectionFragment {
        probe,
        camera,
        world_position: pixel_world(column, row),
        outward: Vec3::NEG_Z,
        light_term_mask: FLUID_REFLECTION_ALL_TERMS,
        reflectivity: probes.reflectivity,
        style: FLUID_REFLECTION_STYLE_SMOOTH,
        texel_uv: Vec2::ZERO,
        axes: FluidTexelAxes::default(),
        time: 0.0,
        texels_per_pixel: 0.0,
        probe_fade: 1.0,
    };
    let out = reflection_fragment(
        surface,
        REFLECTION_SCREEN_MISS,
        &fragment,
        &probes.section.probes,
        [
            probes.section.water.tile_dimension,
            probes.section.tile_border,
        ],
        &FluidReflectionLights::NONE,
        |layer, _| probes.layer_colours[layer as usize],
        |layer, uv| probes.distance(layer, uv),
    );
    capture_encode(out.truncate() * out.w + Vec3::ONE * (1.0 - out.w))
}

/// Whether the pixel at the start of `pixel` reads the encoding of linear 0.5.
/// That value is 187.516 of 255, and an sRGB store may round it either way, so
/// the read allows one step of 188.
fn reads_unlit_half(pixel: &[u8]) -> bool {
    pixel[..3].iter().all(|channel| channel.abs_diff(188) <= 1)
}

/// Whether the whole frame is one colour that reads linear 0.5, so no pixel
/// takes a reflection.
fn is_uniform_unlit_half(pixels: &[u8]) -> bool {
    let pixels = pixels.as_chunks::<4>().0;
    reads_unlit_half(&pixels[0]) && pixels.iter().all(|pixel| pixel[..3] == pixels[0][..3])
}

/// The largest per-channel deviation of `pixels` from `expected` over
/// `columns`, every row, and the pixel it occurs at.
pub(super) fn worst_deviation(
    pixels: &[u8],
    columns: std::ops::Range<u32>,
    expected: impl Fn(u32, u32) -> [u8; 3],
) -> (u8, (u32, u32)) {
    let mut worst = (0, (0, 0));
    for row in 0..SIDE {
        for column in columns.clone() {
            let at = ((row * SIDE + column) * 4) as usize;
            let want = expected(column, row);
            for channel in 0..3 {
                let deviation = pixels[at + channel].abs_diff(want[channel]);
                if deviation > worst.0 {
                    worst = (deviation, (column, row));
                }
            }
        }
    }
    worst
}

/// A probe section over one fluid volume: probe `p` samples layer
/// `layers[p]`, each layer's tile the uniform f16 colour `tiles[layer]`, and
/// `bindings` are (face, probe) pairs of volume 0.
pub(super) fn uniform_probe_section(
    dimension: u32,
    layers: &[u32],
    tiles: &[[u16; 3]],
    bindings: &[(u32, u32)],
) -> ReflectionProbesSection {
    assert_eq!(layers.len(), tiles.len());
    ReflectionProbesSection {
        tile_border: 1,
        atlas_format: IRRADIANCE_FORMAT_RGBA16F,
        world_bindings: Vec::new(),
        probes: layers
            .iter()
            .map(|&layer| ReflectionProbeRecord {
                source_entity: 0,
                box_min: [-8.0; 3],
                box_max: [8.0; 3],
                capture_point: [0.0, 0.0, 0.0],
                water_tile: layer,
                world_tile: postretro_level_format::reflection_probes::REFLECTION_PROBE_NO_TILE,
                lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
            })
            .collect(),
        fluid_bindings: bindings
            .iter()
            .map(|&(face, probe)| ReflectionProbeFluidBinding {
                volume: 0,
                face,
                probe,
            })
            .collect(),
        distance_format:
            postretro_level_format::reflection_probes::REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: postretro_level_format::reflection_probes::ReflectionProbeClassTiles {
            tile_dimension: dimension,
            colour_mip_count: 1,
            colour: tiles
                .iter()
                .flat_map(|&rgb| uniform_rgba16f_tile(dimension, rgb))
                .collect(),
            distances: postretro_level_format::reflection_probes::reflection_probe_zero_distances(
                layers.len(),
                dimension,
            ),
        },
        world: postretro_level_format::reflection_probes::ReflectionProbeClassTiles::EMPTY,
        water_pool_bound: 0,
        world_pool_bound: 0,
        reflection_distance: postretro_level_format::reflection_probes::REFLECTION_DISTANCE_METRES,
        relation: postretro_level_format::reflection_probes::ReflectionProbeRelation::default(),
    }
}

/// Linear RGB of f16 bits, for exact values (0, powers of two, small sums).
pub(super) fn f16_rgb(bits: [u16; 3]) -> Vec3 {
    Vec3::from(bits.map(|half| {
        let exponent = i32::from((half >> 10) & 0x1F) - 15;
        let mantissa = f32::from(half & 0x3FF) / 1024.0;
        if half == 0 {
            0.0
        } else {
            (1.0 + mantissa) * 2f32.powi(exponent)
        }
    }))
}

/// The capture pins the resolve's soft knee and the sRGB target that
/// [`capture_encode`] mirrors.
#[test]
fn capture_encode_mirrors_the_soft_knee_tonemap_and_srgb_target() {
    let shader: String = include_str!("../shaders/screen_effects.wgsl")
        .split_whitespace()
        .collect();
    for line in [
        "letpeak=max(max(color.r,color.g),color.b);",
        "letknee_start=0.98;",
        "ifpeak<=knee_start{returncolor;}",
        "letknee_width=1.0-knee_start;",
        "letexcess=peak-knee_start;",
        "letcompressed_peak=knee_start+knee_width*excess/(excess+knee_width);",
        "returncolor*(compressed_peak/peak);",
        "varcolor=soft_knee_tonemap(scene.rgb);",
    ] {
        assert!(shader.contains(line), "screen_effects.wgsl lost `{line}`");
    }
    let effects: String = include_str!("screen_effects.rs")
        .split_whitespace()
        .collect();
    let capture = &effects[effects
        .find("fncreate_capture_color(")
        .expect("capture target")..];
    let body = &capture[..capture.find("})").expect("descriptor closes")];
    assert!(
        body.contains("format:wgpu::TextureFormat::Rgba8UnormSrgb,"),
        "{body}"
    );
    // Linear 0.5 sits below the knee: 188 of 255.
    assert_eq!(capture_encode(Vec3::splat(0.5)), [188; 3]);
    assert_eq!(f16_rgb([0x3800, 0x3C00, 0x4200]), Vec3::new(0.5, 1.0, 3.0));
}

/// A full-screen face whose UVs span texels 3.5..4.5 of the placeholder,
/// inside its first 8-texel magenta square: shimmer and rings move the sample
/// at most two texels, so every fragment's albedo is linear (1, 0, 1).
pub(super) fn magenta_fluid() -> EnvironmentVolumeRecord {
    let mut volume = full_screen_fluid();
    for vertex in &mut volume.surface_faces[0].vertices {
        vertex.uv = [vertex.position[0], vertex.position[1]].map(|clip| 3.5 + (clip + 1.0) * 0.5);
    }
    volume
}

// Acceptance row 35. The pass builds, binds its material and parameter
// window, and draws: an unlit fluid face (no SH, no lights, zero ambient
// floor) at opacity 0.5 blends black over the white clear to linear 0.5,
// below the tonemap knee, so every pixel reads 188 ± 1. No draw leaves the
// clear untouched. A face lit by the ambient floor reads the capture's
// encoding of today's straight-alpha value within 1/255: its magenta albedo
// at alpha 0.5 over white is (1, 0.5, 1), whose red peak the soft knee
// compresses.
#[test]
fn fluid_surface_blends_over_the_scene_at_its_surface_opacity() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.install_fluid_surfaces(&[full_screen_fluid()], None);

    renderer.set_fluid_surface_draws(&[]);
    let clear = capture_mean_red(&mut renderer);

    renderer.set_fluid_surface_draws(&[clear_draw(0, 0.5)]);
    let half = capture(&mut renderer);

    renderer.set_fluid_surface_draws(&[clear_draw(0, 1.0)]);
    let opaque = capture_mean_red(&mut renderer);

    let (half_low, half_high) = half
        .as_chunks::<4>()
        .0
        .iter()
        .fold((u8::MAX, 0), |(low, high), px| {
            (low.min(px[0]), high.max(px[0]))
        });
    eprintln!(
        "[FluidSurfaceProof] row 35 GPU case ran: clear={clear} half red {half_low}..={half_high} \
         opaque={opaque}"
    );
    // White sits past the knee, so it reads 254, not 255.
    let white = f32::from(capture_encode(Vec3::ONE)[0]);
    assert!(
        (clear - white).abs() < 0.5,
        "the white clear reads its encoding {white}, got {clear}"
    );
    assert!(opaque < 1.0, "an unlit opaque face is black, got {opaque}");
    assert!(
        half_low >= 187 && half_high <= 189,
        "an unlit face at opacity 0.5 over white reads 188 ± 1 red, got {half_low}..={half_high}"
    );

    // Lit by the ambient floor, the face shows its material.
    renderer.install_fluid_surfaces(&[magenta_fluid()], None);
    renderer.set_ambient_floor(1.0);
    renderer.set_fluid_surface_draws(&[clear_draw(0, 0.5)]);
    let lit = capture(&mut renderer);
    let alpha = 0.5;
    let today = Vec3::new(1.0, 0.0, 1.0) * alpha + Vec3::ONE * (1.0 - alpha);
    let want = capture_encode(today);
    let (worst, at) = worst_deviation(&lit, 0..SIDE, |_, _| want);
    eprintln!(
        "[FluidSurfaceProof] row 35 lit GPU case ran: expected {want:?}, worst deviation {worst} \
         at {at:?}"
    );
    assert!(
        worst <= 1,
        "a lit unbound face reads the encoding {want:?} of today's value within 1/255, \
         off by {worst} at {at:?}"
    );
    renderer.set_ambient_floor(0.0);

    // Unloading drops the geometry and closes the pass.
    renderer.release_level_resources();
    renderer.set_fluid_surface_draws(&[clear_draw(0, 1.0)]);
    assert!(!renderer.fluid_test().has_draws());
}

// Each draw reads its own volume's opacity: the parameter row is addressed by
// the draw's first instance, so a second volume must not read the first's.
#[test]
fn fluid_surface_draws_read_each_volumes_own_opacity_slot() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // A dry volume between them takes no slot, so volume 2 is slot 1.
    let dry = EnvironmentVolumeRecord {
        surface_faces: Vec::new(),
        ..fluid_quad(0.0, 1.0)
    };
    renderer.install_fluid_surfaces(&[fluid_quad(-1.0, 0.0), dry, fluid_quad(0.0, 1.0)], None);
    renderer.set_fluid_surface_draws(&[clear_draw(2, 0.5), clear_draw(0, 1.0)]);
    let (left, right) = capture_mean_red_halves(&mut renderer);
    eprintln!("[FluidSurfaceProof] per-volume opacity: left={left} right={right}");
    assert!(left < 1.0, "volume 0 is opaque and unlit, got {left}");
    assert!(
        right > 100.0 && right < 240.0,
        "volume 2 is half transparent, got {right}"
    );
}

// Pin P1: a level whose draws span two params windows gives every volume its
// own row. The first window's last slot and the second window's first slot
// draw in one frame at distinct opacities, each read back from the pixels;
// the second window binds at a dynamic offset that is a multiple of 256.
#[test]
fn fluid_surface_draws_across_two_params_windows_read_their_own_rows() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let last_of_first = FLUID_SLOTS_PER_WINDOW - 1;
    let first_of_second = FLUID_SLOTS_PER_WINDOW;
    assert_eq!(slot_window(last_of_first), (0, FLUID_SLOTS_PER_WINDOW - 1));
    assert_eq!(slot_window(first_of_second), (1, 0));
    let alignment = u64::from(renderer.device.limits().min_uniform_buffer_offset_alignment);
    assert_eq!(FLUID_PARAMS_WINDOW_BYTES % 256, 0);
    assert_eq!(FLUID_PARAMS_WINDOW_BYTES % alignment, 0);

    // What each opacity reads as on the right half from a one-window level
    // (the capture tonemaps, so 0.5 is not mid-grey).
    let mut reference = |opacity: f32| {
        renderer.install_fluid_surfaces(&[fluid_quad(-1.0, 0.0), fluid_quad(0.0, 1.0)], None);
        renderer.set_fluid_surface_draws(&[clear_draw(1, opacity)]);
        capture_mean_red_halves(&mut renderer).1
    };
    let (half, light, dark) = (reference(0.5), reference(0.2), reference(0.9));
    assert!(
        (half - light).abs() > 10.0 && (half - dark).abs() > 10.0,
        "reference opacities must read apart: 0.5={half} 0.2={light} 0.9={dark}"
    );

    // Every volume draws a face, so volume i is slot i. All but the two under
    // test sit off screen.
    let volumes: Vec<EnvironmentVolumeRecord> = (0..=first_of_second + 1)
        .map(|volume| match volume {
            v if v == last_of_first => fluid_quad(-1.0, 0.0),
            v if v == first_of_second => fluid_quad(0.0, 1.0),
            _ => fluid_quad(3.0, 3.5),
        })
        .collect();
    renderer.install_fluid_surfaces(&volumes, None);
    // Slot 0 and the second window's second slot carry other opacities, so a
    // draw that read the wrong window or element would show.
    renderer.set_fluid_surface_draws(&[
        clear_draw(0, 0.2),
        clear_draw(last_of_first, 1.0),
        clear_draw(first_of_second, 0.5),
        clear_draw(first_of_second + 1, 0.9),
    ]);
    let (left, right) = capture_mean_red_halves(&mut renderer);
    eprintln!(
        "[FluidSurfaceProof] P1 two-window GPU case ran: slot {last_of_first} (window 0) \
         left={left}, slot {first_of_second} (window 1, offset {FLUID_PARAMS_WINDOW_BYTES}) \
         right={right} (one-window reference {half})"
    );
    assert!(left < 1.0, "window 0's last slot is opaque, got {left}");
    assert!(
        (right - half).abs() < 2.0,
        "window 1's first slot reads its own 0.5 row ({half}), got {right}"
    );
}

// A fogged fluid seen from outside draws murk over the scene behind it, even
// at surface opacity 0; the eye fog weight scales it, defaulting to 1 before
// any write; from inside the volume, or with fog omitted, it draws nothing.
#[test]
fn fluid_depth_fog_draws_from_outside_and_scales_with_the_eye_weight() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    assert_eq!(
        renderer.full().fluid_surface.scene_inputs().fog_weight(),
        1.0
    );
    // Opacity 0, fog distance 0.5: under the identity camera the path to the
    // cleared far depth is 0.5 at the centre, so transmittance is about 0.05
    // there; the face is unlit, so the murk is black over the white clear.
    let murk = FluidSurfaceLook {
        fog_distance: Some(0.5),
        fog_color: [0.5, 0.5, 0.5],
        ..FluidSurfaceLook::surface_only(0.0)
    };
    renderer.install_fluid_surfaces(&[full_screen_fluid()], None);
    renderer.set_fluid_surface_draws(&[look_draw(0, murk)]);
    let full = capture_mean_red(&mut renderer);

    renderer.set_fluid_fog_weight(0.5);
    renderer.set_fluid_surface_draws(&[look_draw(0, murk)]);
    let half = capture_mean_red(&mut renderer);

    renderer.set_fluid_fog_weight(0.0);
    renderer.set_fluid_surface_draws(&[look_draw(0, murk)]);
    let none = capture_mean_red(&mut renderer);

    // The capture tonemaps and encodes sRGB, so a ~3% linear remainder of the
    // white scene reads near 50 of 255.
    eprintln!("[FluidSurfaceProof] depth fog GPU case ran: weight 1={full} 0.5={half} 0={none}");
    assert!(full < 70.0, "full murk hides the white scene, got {full}");
    assert!(
        half > full + 60.0 && half < none - 30.0,
        "half weight draws half the murk, got {half} between {full} and {none}"
    );
    assert!(none > 250.0, "weight 0 draws no murk, got {none}");

    // Seen from inside, the same fluid draws no fog whatever the weight.
    renderer.set_fluid_fog_weight(1.0);
    renderer.install_fluid_surfaces(&[full_screen_fluid_from_inside()], None);
    renderer.set_fluid_surface_draws(&[look_draw(0, murk)]);
    let inside = capture_mean_red(&mut renderer);
    eprintln!("[FluidSurfaceProof] depth fog seen from inside: {inside}");
    assert!(inside > 250.0, "no fog from inside, got {inside}");
}

// A mid-level drift re-resolve rewrites only the drift buffer. The next
// frame still draws at the same opacity, and a later frame with unchanged
// opacities uploads no parameter rows.
#[test]
fn fluid_drift_re_resolve_keeps_draws_and_uploads_no_parameter_rows() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.install_fluid_surfaces(&[full_screen_fluid()], None);
    let draws = [clear_draw(0, 0.5)];
    renderer.set_fluid_surface_draws(&draws);
    let before = capture_mean_red(&mut renderer);
    assert_eq!(renderer.fluid_test().param_uploads(), Some(1));

    renderer.set_fluid_surface_drift(&[Vec3::new(3.0, 0.0, 0.0)]);
    renderer.set_fluid_surface_draws(&draws);
    let after = capture_mean_red(&mut renderer);
    renderer.set_fluid_surface_draws(&draws);
    let later = capture_mean_red(&mut renderer);

    eprintln!("[FluidSurfaceProof] re-resolve: before={before} after={after} later={later}");
    assert!(
        (after - before).abs() < 2.0 && (later - before).abs() < 2.0,
        "the pool keeps its opacity across a re-resolve: {before} → {after} → {later}"
    );
    assert_eq!(
        renderer.fluid_test().param_uploads(),
        Some(1),
        "unchanged opacities upload no parameter rows"
    );
}

fn scene_inputs_extent(renderer: &Renderer) -> (Extent, u32) {
    let (view, builds) = renderer.full().fluid_surface.scene_inputs().scene_depth();
    let texture = view.texture();
    (Extent::new(texture.width(), texture.height()), builds)
}

// Pin P4, widened (fluid-ssr-reflections row 20), the adapter twin of
// `fluid_scene_inputs_are_built_at_init_and_rebuilt_only_with_the_scene_targets`.
// Group 5 is built at exactly these points and no others:
//   - full init, with no level, over the placeholder;
//   - the scene-target rebuild, with or without a level;
//   - a fluid install or a tier change that creates or drops the reflection
//     target, or resizes it (medium to high: a new view), and the capture's
//     fraction override, which resizes it as a tier change would;
//   - unload, which rebinds the placeholder.
// A level with no probe-bound face, the tier it already holds, a change
// between two screen-space tiers with one fraction (high, very high and
// ultra), and a tier change with no such level build nothing. The frame after a resize draws fog
// over the new depth.
#[test]
fn fluid_scene_inputs_follow_the_scene_depth_across_resizes_with_and_without_a_level() {
    use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (extent, built) = scene_inputs_extent(&renderer);
    assert_eq!(built, 1, "full init builds group 5 once");
    assert_eq!(
        extent,
        renderer.scene_extent(),
        "built at full init, no level"
    );
    let target = |renderer: &Renderer| renderer.full().fluid_surface.reflection_target_extent();
    let builds = |renderer: &Renderer| scene_inputs_extent(renderer).1;
    let mut expected = built;

    renderer.record_surface_size(40, 24);
    renderer.commit_extents().expect("the surface changed");
    expected += 1;
    assert_eq!(
        scene_inputs_extent(&renderer),
        (Extent::new(40, 24), expected),
        "the scene-target rebuild, without a level"
    );
    // A tier change with no level installed builds nothing.
    renderer.set_reflection_quality(FluidReflectionQuality::Low);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    assert_eq!(builds(&renderer), expected, "a tier change with no level");

    renderer.install_fluid_surfaces(&[full_screen_fluid()], None);
    assert_eq!(
        builds(&renderer),
        expected,
        "a level with no probe-bound face leaves group 5 alone"
    );
    assert_eq!(target(&renderer), None, "and allocates no target");
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    assert_eq!(builds(&renderer), expected, "nor does a tier change on it");

    let probes = uniform_probe_section(8, &[0], &[[0, 0x3800, 0]], &[(0, 0)]);
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&probes));
    expected += 1;
    assert_eq!(
        builds(&renderer),
        expected,
        "a fluid install that creates the target rebinds group 5 to it, once"
    );
    assert_eq!(target(&renderer), Some((40, 24)));

    // Tier changes on a probe-bound level: a resize rebuilds group 5 over the
    // new view, the tier it holds builds nothing, Off drops the target over
    // the placeholder, and leaving Off creates it again.
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    expected += 1;
    assert_eq!(builds(&renderer), expected, "high to medium resizes");
    assert_eq!(target(&renderer), Some((20, 12)));
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    assert_eq!(builds(&renderer), expected, "the tier it holds");
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    expected += 1;
    assert_eq!(builds(&renderer), expected, "medium to high resizes");
    assert_eq!(target(&renderer), Some((40, 24)));
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    expected += 1;
    assert_eq!(builds(&renderer), expected, "Off drops the target");
    assert_eq!(target(&renderer), None);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    expected += 1;
    assert_eq!(builds(&renderer), expected, "leaving Off creates it");
    assert_eq!(target(&renderer), Some((40, 24)));
    // High, very high and ultra share a fraction: no target, no group 5.
    for quality in [
        FluidReflectionQuality::VeryHigh,
        FluidReflectionQuality::Ultra,
        FluidReflectionQuality::High,
    ] {
        renderer.set_reflection_quality(quality);
        assert_eq!(builds(&renderer), expected, "{quality:?}: one fraction");
        assert_eq!(target(&renderer), Some((40, 24)), "{quality:?}");
    }
    // The capture's fraction override resizes as a tier change would, once;
    // the fraction it holds builds nothing; the next tier change resets it.
    assert!(renderer.set_reflection_target_fraction(0.3));
    expected += 1;
    assert_eq!(builds(&renderer), expected, "the override resizes");
    assert_eq!(
        target(&renderer),
        Some((12, 8)),
        "ceil(40·0.3), ceil(24·0.3)"
    );
    assert!(renderer.set_reflection_target_fraction(0.3));
    assert_eq!(builds(&renderer), expected, "the fraction it holds");
    assert!(!renderer.set_reflection_target_fraction(0.0));
    assert!(!renderer.set_reflection_target_fraction(1.5));
    assert!(!renderer.set_reflection_target_fraction(f32::NAN));
    assert_eq!(builds(&renderer), expected, "a rejected fraction");
    renderer.set_reflection_quality(FluidReflectionQuality::VeryHigh);
    expected += 1;
    assert_eq!(builds(&renderer), expected, "a tier change resets it");
    assert_eq!(target(&renderer), Some((40, 24)));
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    assert_eq!(builds(&renderer), expected);

    renderer.set_render_resolution(RenderResolutionPolicy::Fixed { divisor: 2 });
    renderer.record_surface_size(64, 48);
    renderer.commit_extents().expect("both extents changed");
    // The live target's group and the prebuilt placeholder group a release
    // rebinds.
    expected += 2;
    let scene = renderer.scene_extent();
    assert_eq!(scene, Extent::new(32, 24));
    assert_eq!(
        scene_inputs_extent(&renderer),
        (scene, expected),
        "the scene-target rebuild, with a level"
    );
    assert_eq!(target(&renderer), Some((32, 24)), "the target follows");

    // Capture pins divisor 1, one more scene rebuild; the fogged frame after
    // it draws over the new depth, and drawing builds nothing.
    let murk = FluidSurfaceLook {
        fog_distance: Some(0.5),
        ..FluidSurfaceLook::surface_only(0.0)
    };
    renderer.set_fluid_surface_draws(&[look_draw(0, murk)]);
    let pixels = capture(&mut renderer);
    // The live target's group and the prebuilt placeholder group.
    expected += 2;
    let scene = renderer.scene_extent();
    assert_eq!(scene, Extent::new(64, 48));
    assert_eq!(pixels.len(), (64 * 48 * 4) as usize);
    let mean_red = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| f32::from(px[0]))
        .sum::<f32>()
        / (64.0 * 48.0);
    assert_eq!(scene_inputs_extent(&renderer), (scene, expected));
    assert_eq!(target(&renderer), Some((64, 48)));
    assert!(
        mean_red < 70.0,
        "fog draws after the resize, got {mean_red}"
    );
    capture(&mut renderer);
    assert_eq!(builds(&renderer), expected, "a frame builds nothing");

    let target_builds = renderer.full().fluid_surface.reflection_target_builds();
    renderer.release_level_resources();
    assert_eq!(
        scene_inputs_extent(&renderer),
        (scene, expected),
        "unload rebinds group 5 to its prebuilt placeholder group, building none"
    );
    assert_eq!(target(&renderer), None, "and releases the target");
    assert_eq!(
        renderer.full().fluid_surface.reflection_target_builds(),
        target_builds,
        "release builds no target"
    );
    eprintln!(
        "[FluidSurfaceProof] P4 scene-inputs GPU case ran: group 5 at {}x{} after {expected} \
         builds (full init, two scene-target rebuilds and capture's, install, five tier \
         changes, a fraction override, unload), mean red {mean_red}",
        scene.width, scene.height,
    );
}

/// Mean RGB of one captured frame over its left and right halves.
fn mean_rgb_halves(pixels: &[u8]) -> ([f32; 3], [f32; 3]) {
    let (mut left, mut right) = ([0u32; 3], [0u32; 3]);
    for (index, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let half = if (index as u32 % SIDE) < SIDE / 2 {
            &mut left
        } else {
            &mut right
        };
        for channel in 0..3 {
            half[channel] += u32::from(px[channel]);
        }
    }
    let count = (pixels.len() / 8) as f32;
    (
        left.map(|sum| sum as f32 / count),
        right.map(|sum| sum as f32 / count),
    )
}

/// One RGBA16F probe tile `dimension`² of the uniform linear colour `rgb`.
fn uniform_rgba16f_tile(dimension: u32, rgb: [u16; 3]) -> Vec<u8> {
    let texel = [rgb[0], rgb[1], rgb[2], 0x3C00];
    (0..dimension * dimension)
        .flat_map(|_| texel.iter().flat_map(|half| half.to_le_bytes()))
        .collect()
}

/// The shading camera high off the faces' outward (−Z) side, about 72° from
/// the normal at the centre: a grazing view. The identity view-projection
/// still frames the quads.
pub(super) const GRAZING: Vec3 = Vec3::new(0.0, 3.0, -0.5);

/// An unlit face at opacity 0.5: black at half coverage, so today's value
/// over the white clear is linear 0.5.
const UNLIT_HALF: Vec4 = Vec4::new(0.0, 0.0, 0.0, 0.5);

/// The linear scene colour the CPU references give a smooth-style fragment
/// of probe 0 at the centre column of `row`, before the capture encodes it.
fn reference_linear(
    row: u32,
    section: &ReflectionProbesSection,
    colours: &[Vec3],
    reflectivity: f32,
) -> Vec3 {
    let fragment = FluidReflectionFragment {
        probe: 0,
        camera: GRAZING,
        world_position: pixel_world(SIDE / 2, row),
        outward: Vec3::NEG_Z,
        light_term_mask: FLUID_REFLECTION_ALL_TERMS,
        reflectivity,
        style: FLUID_REFLECTION_STYLE_SMOOTH,
        texel_uv: Vec2::ZERO,
        axes: FluidTexelAxes::default(),
        time: 0.0,
        texels_per_pixel: 0.0,
        probe_fade: 1.0,
    };
    let distances = distance_tiles(section);
    let out = reflection_fragment(
        UNLIT_HALF,
        REFLECTION_SCREEN_MISS,
        &fragment,
        &section.probes,
        [section.water.tile_dimension, section.tile_border],
        &FluidReflectionLights::NONE,
        |layer, _| colours[layer as usize],
        |layer, uv| {
            reflection_distance_sample(&distances[layer as usize], section.water.tile_dimension, uv)
        },
    );
    out.truncate() * out.w + Vec3::ONE * (1.0 - out.w)
}

// Acceptance row 33 (P3). A full-screen face bound to a probe whose capture
// is a uniform colour R, with a distance tile holding 0 (no surface) so the
// lookup is the box hit's, with no animated lights, read at a fixed grazing
// view in smooth style, reads the capture's encoding of F·R + (1−F)·(surface
// over clear) within 2/255 at every pixel, F being the CPU Fresnel reference
// at that pixel's view angle. R is bright enough in red that the lower rows
// cross the soft knee while the upper rows stay below it, and dim enough in
// luminance that bloom extracts nothing. At reflectivity 0 every pixel reads
// the encoding of today's value.
#[test]
fn a_uniform_capture_reads_its_fresnel_composite_in_the_capture_encoding() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    // f16 (3, 0.25, 0.5).
    let r_bits = [0x4200, 0x3400, 0x3800];
    let section = uniform_probe_section(8, &[0], &[r_bits], &[(0, 0)]);
    // The distance tile holds 0 everywhere: at every pixel the search sees
    // no surface and ends at the box hit, so the lookup is box projection's.
    assert!(section.water.distances.iter().all(|&byte| byte == 0));
    let tile = [section.water.tile_dimension, section.tile_border];
    let probe = &section.probes[0];
    for row in 0..SIDE {
        for column in 0..SIDE {
            let origin = pixel_world(column, row);
            let ray = reflection_mirror((GRAZING - origin).normalize(), Vec3::NEG_Z);
            let (box_min, box_max) = (Vec3::from(probe.box_min), Vec3::from(probe.box_max));
            let capture_point = Vec3::from(probe.capture_point);
            let search =
                reflection_search(origin, ray, box_min, box_max, capture_point, tile, |_| 0.0);
            assert_eq!(search.status, FluidReflectionSearchStatus::BeyondBox);
            assert_eq!(search.weight, 1.0);
            assert_eq!(
                search.lookup,
                reflection_lookup(
                    reflection_box_hit(origin, ray, box_min, box_max),
                    capture_point,
                    ray
                )
            );
        }
    }
    let colours = [f16_rgb(r_bits)];
    assert_eq!(colours[0], Vec3::new(3.0, 0.25, 0.5));
    let pool = full_screen_fluid();
    renderer.install_fluid_surfaces(std::slice::from_ref(&pool), Some(&section));

    // The view crosses the knee, and bloom (luminance threshold) sees nothing.
    let top = reference_linear(0, &section, &colours, 1.0);
    let bottom = reference_linear(SIDE - 1, &section, &colours, 1.0);
    assert!(
        top.max_element() < CAPTURE_KNEE_START && bottom.max_element() > 1.0,
        "the view crosses the knee: top {top}, bottom {bottom}"
    );
    assert!(
        bottom.dot(Vec3::new(0.2126, 0.7152, 0.0722)) < super::bloom::BLOOM_THRESHOLD,
        "bloom extracts nothing: {bottom}"
    );

    for reflectivity in [1.0, 0.0] {
        let look = FluidSurfaceLook {
            surface_reflectivity: reflectivity,
            has_bound_face: true,
            ..FluidSurfaceLook::surface_only(0.5)
        };
        renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
        let pixels = capture_from(&mut renderer, GRAZING);
        let reference = ReferenceProbes::new(&section, &colours, reflectivity);
        let (worst, at) = worst_deviation(&pixels, 0..SIDE, |column, row| {
            expected_pixel(GRAZING, column, row, UNLIT_HALF, 0, &reference)
        });
        let centre = ((SIDE / 2 * SIDE + SIDE / 2) * 4) as usize;
        eprintln!(
            "[FluidSurfaceProof] row 33 GPU case ran: reflectivity {reflectivity}, worst \
             deviation {worst} at {at:?}, centre {:?}, top-left {:?}, bottom-left {:?}",
            &pixels[centre..centre + 3],
            &pixels[..3],
            &pixels[((SIDE - 1) * SIDE * 4) as usize..][..3],
        );
        assert!(
            worst <= 2,
            "reflectivity {reflectivity}: off the encoded composite by {worst} at {at:?}"
        );
        if reflectivity > 0.0 {
            assert!(
                !reads_unlit_half(&pixels),
                "the probe term shows: {:?}",
                &pixels[..4]
            );
        } else {
            assert!(
                is_uniform_unlit_half(&pixels),
                "reflectivity 0 reads today's linear 0.5 everywhere"
            );
        }
    }
    renderer.release_level_resources();
}

// Id 54 version 3 stores each probe's colour mips in sequence, which the
// probe array uploads layer-major. A two-mip section whose 4² mips hold a
// third colour installs (two probes, swapped layers, so a chain read out of
// order would show) and water, sampling level 0 only, draws the same frame
// as the one-mip section.
#[test]
fn a_two_mip_probe_section_installs_and_water_reads_mip_zero() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let mut pool = fluid_quad(-1.0, -0.5);
    pool.surface_faces
        .extend(fluid_quad(-0.5, 0.0).surface_faces);
    let (green, red, blue) = ([0, 0x4000, 0], [0x4000, 0, 0x3800], [0, 0, 0x4000]);
    let one_mip = uniform_probe_section(8, &[1, 0], &[red, green], &[(0, 0), (1, 1)]);
    let mut two_mips = one_mip.clone();
    two_mips.water.colour_mip_count = 2;
    two_mips.water.colour = [red, green]
        .iter()
        .flat_map(|&rgb| {
            let mut chain = uniform_rgba16f_tile(8, rgb);
            chain.extend(uniform_rgba16f_tile(4, blue));
            chain
        })
        .collect();
    let look = FluidSurfaceLook {
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.5)
    };
    let mut frame = |section: Option<&ReflectionProbesSection>| {
        renderer.install_fluid_surfaces(std::slice::from_ref(&pool), section);
        renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
        capture_from(&mut renderer, GRAZING)
    };
    let today = frame(None);
    let one = frame(Some(&one_mip));
    let two = frame(Some(&two_mips));
    assert_eq!(renderer.fluid_test().probe_array_layers(), Some(2));
    assert!(one != today, "the bound faces reflect their probes");
    assert!(one == two, "water reads level 0 whatever the chain holds");
}

// Acceptance row 34. One volume, three faces in one draw: the left quarter
// binds probe 0, the next quarter probe 1, the right half nothing. The
// probes sample distinct uniform captures, stored in swapped layers so the
// layer comes from the probe table. Each bound face reads the encoding of
// its own probe's composite within 2/255; the unbound face reads today's
// value, exactly the frame drawn with no section 54. Seen from inside the
// volume every face reads today's value. The probe array is level-scoped: a
// level without the section binds the 1-layer dummy, and unload drops it.
#[test]
fn probe_bound_faces_read_their_own_probes_and_an_unbound_face_in_the_draw_reads_today() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let mut pool = fluid_quad(-1.0, -0.5);
    pool.surface_faces
        .extend(fluid_quad(-0.5, 0.0).surface_faces);
    pool.surface_faces
        .extend(fluid_quad(0.0, 1.0).surface_faces);
    // Probe 0 is green (layer 1), probe 1 red with some blue (layer 0).
    let (green, red) = ([0, 0x4000, 0], [0x4000, 0, 0x3800]);
    let section = uniform_probe_section(8, &[1, 0], &[red, green], &[(0, 0), (1, 1)]);
    let colours = [f16_rgb(red), f16_rgb(green)];
    let reference = ReferenceProbes::new(&section, &colours, 1.0);
    let look = FluidSurfaceLook {
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.5)
    };

    renderer.install_fluid_surfaces(std::slice::from_ref(&pool), None);
    assert_eq!(renderer.fluid_test().probe_array_layers(), Some(1));
    renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
    let today = capture_from(&mut renderer, GRAZING);

    renderer.install_fluid_surfaces(std::slice::from_ref(&pool), Some(&section));
    assert_eq!(renderer.fluid_test().probe_array_layers(), Some(2));
    renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
    let pixels = capture_from(&mut renderer, GRAZING);
    let face_probe = |column: u32| match column {
        0..4 => 0,
        4..8 => 1,
        _ => FLUID_REFLECTION_NO_PROBE,
    };
    let expected = |column, row| {
        expected_pixel(
            GRAZING,
            column,
            row,
            UNLIT_HALF,
            face_probe(column),
            &reference,
        )
    };
    let (probe_0, at_0) = worst_deviation(&pixels, 0..4, expected);
    let (probe_1, at_1) = worst_deviation(&pixels, 4..8, expected);
    let (unbound, at_unbound) = worst_deviation(&pixels, 8..SIDE, expected);
    let (unbound_today, _) = worst_deviation(&pixels, 8..SIDE, |column, row| {
        let at = ((row * SIDE + column) * 4) as usize;
        [today[at], today[at + 1], today[at + 2]]
    });
    let centre = |column: u32| {
        let at = ((SIDE / 2 * SIDE + column) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    };
    eprintln!(
        "[FluidSurfaceProof] row 34 GPU case ran: probe 0 {:?} worst {probe_0} at {at_0:?}, \
         probe 1 {:?} worst {probe_1} at {at_1:?}, unbound {:?} worst {unbound} at \
         {at_unbound:?} (vs the no-section frame {unbound_today})",
        centre(1),
        centre(5),
        centre(12)
    );
    assert!(
        probe_0 <= 2 && probe_1 <= 2,
        "each face reads its own probe"
    );
    assert!(
        centre(1)[1] > centre(1)[0] + 20 && centre(5)[0] > centre(5)[1] + 20,
        "probe 0 reads green, probe 1 red: {:?} {:?}",
        centre(1),
        centre(5)
    );
    assert!(
        unbound <= 1 && unbound_today == 0,
        "the unbound face reads today's value"
    );

    // The same faces seen from inside their volume (from +Z) reflect nothing.
    let below = Vec3::new(0.0, 3.0, 1.5);
    renderer.install_fluid_surfaces(std::slice::from_ref(&pool), None);
    renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
    let today_below = capture_from(&mut renderer, below);
    renderer.install_fluid_surfaces(std::slice::from_ref(&pool), Some(&section));
    renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
    let bound_below = capture_from(&mut renderer, below);
    assert!(
        bound_below == today_below,
        "from below every face reads today's value"
    );

    renderer.release_level_resources();
    assert_eq!(renderer.fluid_test().probe_array_layers(), None);
}

// Two fluid pipelines, one frame. Three volumes draw in the order
// unbound-by-reflectivity, reflecting, unbound, so the pass switches from the
// reflection-free pipeline to the reflecting one and back: volume 1 binds the
// probe at reflectivity 0, volume 0 binds it at reflectivity 1, volume 2
// binds nothing. The reflecting volume reads its probe's composite within
// 2/255; both others are byte-equal to the frame drawn with no section 54.
// Under an isolating mask (specular off) every draw takes the reflection-free
// pipeline and the whole frame is byte-equal to the no-section frame.
#[test]
fn a_draw_set_mixing_reflecting_and_reflection_free_volumes_draws_each_right() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let volumes = [
        fluid_quad(-1.0, -0.5),
        fluid_quad(-0.5, 0.0),
        fluid_quad(0.0, 1.0),
    ];
    let green = [0, 0x4000, 0];
    let mut section = uniform_probe_section(8, &[0], &[green], &[(0, 0)]);
    section.fluid_bindings.push(ReflectionProbeFluidBinding {
        volume: 1,
        face: 0,
        probe: 0,
    });
    let colours = [f16_rgb(green)];
    let reference = ReferenceProbes::new(&section, &colours, 1.0);
    let bound = |reflectivity: f32| FluidSurfaceLook {
        surface_reflectivity: reflectivity,
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.5)
    };
    let probed = [
        look_draw(1, bound(0.0)),
        look_draw(0, bound(1.0)),
        look_draw(2, FluidSurfaceLook::surface_only(0.5)),
    ];
    let unprobed = [
        look_draw(1, FluidSurfaceLook::surface_only(0.5)),
        look_draw(0, FluidSurfaceLook::surface_only(0.5)),
        look_draw(2, FluidSurfaceLook::surface_only(0.5)),
    ];
    let mut isolating = LightTermMask::ALL;
    isolating.set_enabled(LightTermMask::SPECULAR, false);

    for mask in [LightTermMask::ALL, isolating] {
        renderer.set_light_term_mask(mask);
        renderer.install_fluid_surfaces(&volumes, None);
        renderer.set_fluid_surface_draws(&unprobed);
        let today = capture_from(&mut renderer, GRAZING);

        renderer.install_fluid_surfaces(&volumes, Some(&section));
        renderer.set_fluid_surface_draws(&probed);
        let pixels = capture_from(&mut renderer, GRAZING);
        let variants = renderer.fluid_test().frame_variants(mask);
        let today_at = |column: u32, row: u32| {
            let at = ((row * SIDE + column) * 4) as usize;
            [today[at], today[at + 1], today[at + 2]]
        };
        let (free, free_at) = worst_deviation(&pixels, 4..SIDE, today_at);
        let centre = |column: u32| {
            let at = ((SIDE / 2 * SIDE + column) * 4) as usize;
            [pixels[at], pixels[at + 1], pixels[at + 2]]
        };
        if mask == LightTermMask::ALL {
            assert_eq!(
                variants,
                [
                    FluidShaderVariant::ReflectionFree,
                    FluidShaderVariant::Reflecting,
                    FluidShaderVariant::ReflectionFree,
                ]
            );
            let (reflecting, reflecting_at) = worst_deviation(&pixels, 0..4, |column, row| {
                expected_pixel(GRAZING, column, row, UNLIT_HALF, 0, &reference)
            });
            eprintln!(
                "[FluidSurfaceProof] two-pipeline GPU case ran: variants {variants:?}, \
                 reflecting {:?} worst {reflecting} at {reflecting_at:?}, reflection-free {:?} \
                 {:?} off the no-section frame by {free} at {free_at:?}",
                centre(1),
                centre(5),
                centre(12)
            );
            assert!(reflecting <= 2, "the reflecting volume reads its probe");
            assert!(
                centre(1)[1] > centre(1)[0] + 20,
                "the probe term shows: {:?}",
                centre(1)
            );
        } else {
            assert!(
                variants
                    .iter()
                    .all(|&variant| variant == FluidShaderVariant::ReflectionFree),
                "{variants:?}"
            );
            eprintln!(
                "[FluidSurfaceProof] two-pipeline GPU case ran: mask {:#x}, variants \
                 {variants:?}, frame equal to the no-section frame: {}",
                mask.bits(),
                pixels == today
            );
            assert!(
                pixels == today,
                "an isolating mask draws every volume as today"
            );
        }
        assert_eq!(free, 0, "reflection-free volumes read today's value");
    }
    renderer.set_light_term_mask(LightTermMask::ALL);
    renderer.release_level_resources();
}

/// `section` with every distance texel holding the f16 inverse distance
/// `bits`.
fn with_uniform_distance(
    mut section: ReflectionProbesSection,
    bits: u16,
) -> ReflectionProbesSection {
    for texel in section.water.distances.as_chunks_mut::<2>().0 {
        *texel = bits.to_le_bytes();
    }
    section
}

// Pin P11, level change with probes bound. Level A (section 54, three 16²
// tiles, distance tiles holding 0) draws its probe's capture. Unload leaves
// no probe or distance texture. Level B has fluid and no section 54: it
// binds only the 1×1 one-layer dummies, and its face, even drawn as a mirror
// claiming a bound face, reads exactly today's value, so nothing of A's
// samples. Level A2 is A with distance tiles placing every fragment far
// behind a stored surface: every fragment lies in the capture shadow and
// reads today's value, so A2 binds its own distance array, not A's. Level B2
// brings its own section (two 8² tiles, distances 0) whose layer 0 differs
// from A's: its face reads B2's capture, not A's colour and not A2's
// shadowing distances, and both its arrays are B2's size. Unload leaves no
// probe or distance texture again.
#[test]
fn a_level_change_binds_only_the_new_levels_probes_and_unload_leaves_none() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let pool = full_screen_fluid();
    let mirror = FluidSurfaceLook {
        surface_reflectivity: 50.0,
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.5)
    };
    // The probe array's and the distance array's (width, height, layers).
    let size = |renderer: &Renderer| {
        let surface = renderer.fluid_test();
        let extent = |size: wgpu::Extent3d| (size.width, size.height, size.depth_or_array_layers);
        let probes = surface.probe_array_size().map(extent);
        let distances = surface.probe_distance_size().map(extent);
        assert_eq!(
            probes, distances,
            "the distance array matches the probe array"
        );
        probes
    };
    let draw = |renderer: &mut Renderer, section: Option<&ReflectionProbesSection>| {
        renderer.install_fluid_surfaces(std::slice::from_ref(&pool), section);
        renderer.set_fluid_surface_draws(&[look_draw(0, mirror)]);
        capture_from(renderer, GRAZING)
    };
    let worst = |pixels: &[u8], section: &ReflectionProbesSection, colours: &[Vec3]| {
        let reference = ReferenceProbes::new(section, colours, 50.0);
        worst_deviation(pixels, 0..SIDE, |column, row| {
            expected_pixel(GRAZING, column, row, UNLIT_HALF, 0, &reference)
        })
    };

    // Level A: red, green, blue layers; the face binds probe 0 (layer 0, red).
    let a_tiles = [[0x3800, 0, 0], [0, 0x3800, 0], [0, 0, 0x3800]];
    let a = uniform_probe_section(16, &[0, 1, 2], &a_tiles, &[(0, 0)]);
    let a_pixels = draw(&mut renderer, Some(&a));
    assert_eq!(size(&renderer), Some((16, 16, 3)));
    let (a_worst, a_at) = worst(&a_pixels, &a, &a_tiles.map(f16_rgb));
    assert!(
        a_worst <= 2,
        "level A reads its capture: off by {a_worst} at {a_at:?}"
    );
    assert!(
        a_pixels[0] > a_pixels[1] + 20,
        "level A reflects red: {:?}",
        &a_pixels[..4]
    );

    renderer.release_level_resources();
    assert_eq!(size(&renderer), None, "unload leaves no probe texture");

    // Level B: fluid, no section 54, in a fresh level set.
    renderer.install_empty_level_for_test();
    let b_pixels = draw(&mut renderer, None);
    assert_eq!(size(&renderer), Some((1, 1, 1)), "B binds only the dummy");
    assert!(
        is_uniform_unlit_half(&b_pixels),
        "B draws fluid as today: linear 0.5 everywhere, got {:?}",
        &b_pixels[..4]
    );

    // Level A2: A's colours, its distance tiles 4 (inverse metres) in every
    // texel. Every fragment of the quad lies at least 0.5 m (L1) from the
    // capture point, so h ≥ 4 · 0.5 − 1 = 1, far past the fade margin.
    renderer.release_level_resources();
    renderer.install_empty_level_for_test();
    let a2 = with_uniform_distance(a.clone(), 0x4400);
    assert_eq!(f16_bits_to_f32(0x4400), 4.0);
    let a2_pixels = draw(&mut renderer, Some(&a2));
    assert_eq!(size(&renderer), Some((16, 16, 3)));
    let (a2_worst, a2_at) = worst(&a2_pixels, &a2, &a_tiles.map(f16_rgb));
    assert!(
        a2_worst <= 1,
        "level A2 draws no probe term in its capture shadow: off by {a2_worst} at {a2_at:?}"
    );
    assert!(
        a2_pixels == b_pixels,
        "level A2 reads today's value everywhere: {:?}",
        &a2_pixels[..4]
    );

    // Level B2: its own blue layer 0 and a yellow layer 1; the face binds
    // probe 0.
    renderer.release_level_resources();
    renderer.install_empty_level_for_test();
    let b2_tiles = [[0, 0, 0x3800], [0x3800, 0x3800, 0]];
    let b2 = uniform_probe_section(8, &[0, 1], &b2_tiles, &[(0, 0)]);
    let b2_pixels = draw(&mut renderer, Some(&b2));
    assert_eq!(size(&renderer), Some((8, 8, 2)), "B2 binds its own array");
    let (b2_worst, b2_at) = worst(&b2_pixels, &b2, &b2_tiles.map(f16_rgb));
    assert!(
        b2_worst <= 2,
        "B2 reads its own capture: off by {b2_worst} at {b2_at:?}"
    );
    assert!(
        b2_pixels[2] > b2_pixels[0] + 20,
        "B2 reflects its blue, not A's red nor A2's shadow: {:?}",
        &b2_pixels[..4]
    );

    renderer.release_level_resources();
    assert_eq!(size(&renderer), None, "unload leaves no probe texture");
    eprintln!(
        "[FluidSurfaceProof] P11 level-change GPU case ran: A {:?} worst {a_worst}, B {:?}, \
         A2 (shadowing distances) {:?} worst {a2_worst}, B2 {:?} worst {b2_worst}",
        &a_pixels[..3],
        &b_pixels[..3],
        &a2_pixels[..3],
        &b2_pixels[..3]
    );
}

/// Descriptor record 0 for a flat light of `base_color`, on or off, as the
/// light bridge writes it into the descriptor mirror.
fn flat_descriptor(base_color: [f32; 3], start_active: bool) -> [u8; ANIMATION_DESCRIPTOR_SIZE] {
    let (bytes, _, _) = build_animation_buffers_from_descriptors(&[AnimationDescriptor {
        base_color,
        start_active: u32::from(start_active),
        ..AnimationDescriptor::default()
    }]);
    bytes[..ANIMATION_DESCRIPTOR_SIZE]
        .try_into()
        .expect("one descriptor record")
}

// Live lighting on an adapter. A probe's one share entry names roster light 0
// at reference (1, 1, 1) holding half the capture's light in every lobe. With
// the light's descriptor on at its reference the face reads its capture, as a
// probe with no lights does; switched off, it reads darker by exactly its
// share: the pixels of a capture of half the brightness with no lights. The
// descriptor reaches the GPU through the frame's one flush, which the capture
// recorder runs before the fluid pass.
#[test]
fn a_probe_reads_darker_by_its_lights_share_when_its_descriptor_switches_off() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let dimension = 8;
    let probes = |green: u16, light: ReflectionProbeLightShare| {
        let mut lights = [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE];
        lights[0] = light;
        ReflectionProbesSection {
            tile_border: 1,
            atlas_format: IRRADIANCE_FORMAT_RGBA16F,
            world_bindings: Vec::new(),
            probes: vec![ReflectionProbeRecord {
                source_entity: 0,
                box_min: [-8.0; 3],
                box_max: [8.0; 3],
                capture_point: [0.0, 0.0, 0.0],
                water_tile: 0,
                world_tile: postretro_level_format::reflection_probes::REFLECTION_PROBE_NO_TILE,
                lights,
            }],
            fluid_bindings: vec![ReflectionProbeFluidBinding {
                volume: 0,
                face: 0,
                probe: 0,
            }],
            distance_format:
                postretro_level_format::reflection_probes::REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
            water: postretro_level_format::reflection_probes::ReflectionProbeClassTiles {
                tile_dimension: dimension,
                colour_mip_count: 1,
                colour: uniform_rgba16f_tile(dimension, [0, green, 0]),
                distances:
                    postretro_level_format::reflection_probes::reflection_probe_zero_distances(
                        1, dimension,
                    ),
            },
            world: postretro_level_format::reflection_probes::ReflectionProbeClassTiles::EMPTY,
            water_pool_bound: 0,
            world_pool_bound: 0,
            reflection_distance:
                postretro_level_format::reflection_probes::REFLECTION_DISTANCE_METRES,
            relation: postretro_level_format::reflection_probes::ReflectionProbeRelation::default(),
        }
    };
    let half_share = ReflectionProbeLightShare {
        roster_index: 0,
        reference: [1.0; 3],
        shares: [[0.5; 3]; REFLECTION_PROBE_LOBE_COUNT],
    };
    // f16 1.0 and 0.5: linear green 1 and 0.5.
    let (one, half) = (0x3C00, 0x3800);
    let look = FluidSurfaceLook {
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.5)
    };
    let grazing = Vec3::new(0.0, 3.0, -0.5);
    let pool = full_screen_fluid();
    let draw = |renderer: &mut Renderer, section: &ReflectionProbesSection| {
        renderer.install_fluid_surfaces(std::slice::from_ref(&pool), Some(section));
        renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
        mean_rgb_halves(&capture_from(renderer, grazing)).0
    };

    let unlit = draw(
        &mut renderer,
        &probes(one, ReflectionProbeLightShare::UNUSED),
    );
    let reference_half = draw(
        &mut renderer,
        &probes(half, ReflectionProbeLightShare::UNUSED),
    );

    let animation = &mut renderer.level_mut().sh_volume_resources.animation;
    animation.write_record_for_test(0, &flat_descriptor([1.0; 3], true));
    let on = draw(&mut renderer, &probes(one, half_share));

    let animation = &mut renderer.level_mut().sh_volume_resources.animation;
    animation.write_record_for_test(0, &flat_descriptor([1.0; 3], false));
    let off = draw(&mut renderer, &probes(one, half_share));

    eprintln!(
        "[FluidSurfaceProof] live-lighting GPU case ran: no lights {unlit:?}, light on {on:?}, \
         light off {off:?}, half capture {reference_half:?}"
    );
    assert!(
        unlit[1] > reference_half[1] + 10.0,
        "half the capture reads darker: {unlit:?} vs {reference_half:?}"
    );
    for channel in 0..3 {
        assert!(
            (on[channel] - unlit[channel]).abs() <= 0.5,
            "a light at its reference leaves the capture: {on:?} vs {unlit:?}"
        );
        assert!(
            (off[channel] - reference_half[channel]).abs() <= 1.0,
            "switched off, the face loses the light's share: {off:?} vs {reference_half:?}"
        );
    }
}

/// `value` (in `[0, 2)`, positive or zero) as f16 bits, mantissa truncated.
fn f16_bits(value: f32) -> u16 {
    if value <= 0.0 {
        return 0;
    }
    let bits = value.to_bits();
    let exponent = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    ((exponent as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// One RGBA16F probe tile `dimension`² whose red follows the tile's `u` and
/// green its `v`, so every lookup direction reads its own colour.
fn gradient_rgba16f_tile(dimension: u32) -> Vec<u8> {
    let last = (dimension - 1) as f32;
    (0..dimension)
        .flat_map(|row| (0..dimension).map(move |column| (column, row)))
        .flat_map(|(column, row)| {
            [
                f16_bits(column as f32 / last),
                f16_bits(row as f32 / last),
                0,
                0x3C00,
            ]
        })
        .flat_map(|half| half.to_le_bytes())
        .collect()
}

/// Largest per-channel spread of the pixels in each 8 × 8 block of a
/// 16 × 16 capture: the four water texel cells of [`coarse_quad`].
fn cell_block_spreads(pixels: &[u8]) -> [u8; 4] {
    let mut spreads = [0u8; 4];
    for (block, spread) in spreads.iter_mut().enumerate() {
        let (bx, by) = ((block as u32 % 2) * 8, (block as u32 / 2) * 8);
        for channel in 0..3 {
            let values = (by..by + 8).flat_map(|y| {
                (bx..bx + 8).map(move |x| pixels[((y * SIDE + x) * 4) as usize + channel])
            });
            let (low, high) = values.fold((u8::MAX, 0), |(low, high), v| (low.min(v), high.max(v)));
            *spread = (*spread).max(high - low);
        }
    }
    spreads
}

/// A full-screen face two texels on a side: each water texel cell covers an
/// 8 × 8 pixel block, far below the fade threshold, so every cell moves.
fn coarse_quad() -> EnvironmentVolumeRecord {
    let mut volume = full_screen_fluid();
    for vertex in &mut volume.surface_faces[0].vertices {
        vertex.uv = vertex.uv.map(|texel| texel / 32.0);
    }
    volume
}

// Acceptance rows 26 and 27 on an adapter. A renderer no manifest has spoken
// to (frame capture's) draws pixel style: every pixel of one water texel cell
// reads one reflection, so each cell's block holds one value. Smooth varies
// per pixel inside the same blocks. The style uploads on change through the
// scene uniform, and switching back restores the pixel frame.
#[test]
fn pixel_style_reflects_once_per_water_texel_cell_and_smooth_per_pixel() {
    use postretro_render_cpu::fluid_surface::reflection_style::{
        FLUID_REFLECTION_STYLE_PIXEL, FLUID_REFLECTION_STYLE_SMOOTH, FluidReflectionStyle,
    };
    let Some(mut renderer) = renderer() else {
        return;
    };
    assert_eq!(
        renderer.fluid_reflection_style(),
        FluidReflectionStyle::Pixel
    );
    let uploaded = |renderer: &Renderer| {
        renderer
            .full()
            .fluid_surface
            .scene_inputs()
            .uploaded()
            .reflection_style
    };
    assert_eq!(uploaded(&renderer), FLUID_REFLECTION_STYLE_PIXEL);

    let pool = coarse_quad();
    let dimension = 16;
    let probes = ReflectionProbesSection {
        tile_border: 1,
        atlas_format: IRRADIANCE_FORMAT_RGBA16F,
        world_bindings: Vec::new(),
        probes: vec![ReflectionProbeRecord {
            source_entity: 0,
            box_min: [-8.0; 3],
            box_max: [8.0; 3],
            capture_point: [0.0, 0.0, 0.0],
            water_tile: 0,
            world_tile: postretro_level_format::reflection_probes::REFLECTION_PROBE_NO_TILE,
            lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
        }],
        fluid_bindings: vec![ReflectionProbeFluidBinding {
            volume: 0,
            face: 0,
            probe: 0,
        }],
        distance_format:
            postretro_level_format::reflection_probes::REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: postretro_level_format::reflection_probes::ReflectionProbeClassTiles {
            tile_dimension: dimension,
            colour_mip_count: 1,
            colour: gradient_rgba16f_tile(dimension),
            distances: postretro_level_format::reflection_probes::reflection_probe_zero_distances(
                1, dimension,
            ),
        },
        world: postretro_level_format::reflection_probes::ReflectionProbeClassTiles::EMPTY,
        water_pool_bound: 0,
        world_pool_bound: 0,
        reflection_distance: postretro_level_format::reflection_probes::REFLECTION_DISTANCE_METRES,
        relation: postretro_level_format::reflection_probes::ReflectionProbeRelation::default(),
    };
    // A mirror (reflectivity 50) at zero opacity: the output is the
    // reflection alone.
    let look = FluidSurfaceLook {
        surface_reflectivity: 50.0,
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.0)
    };
    let grazing = Vec3::new(0.0, 3.0, -0.5);
    renderer.install_fluid_surfaces(std::slice::from_ref(&pool), Some(&probes));
    renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
    let pixel = capture_from(&mut renderer, grazing);
    let pixel_spreads = cell_block_spreads(&pixel);

    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
    let smooth = capture_from(&mut renderer, grazing);
    assert_eq!(uploaded(&renderer), FLUID_REFLECTION_STYLE_SMOOTH);
    let smooth_spreads = cell_block_spreads(&smooth);

    renderer.set_fluid_reflection_style(FluidReflectionStyle::Pixel);
    renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
    let restored = capture_from(&mut renderer, grazing);
    assert_eq!(uploaded(&renderer), FLUID_REFLECTION_STYLE_PIXEL);
    eprintln!(
        "[FluidSurfaceProof] reflection style GPU case ran: pixel cell spreads \
         {pixel_spreads:?}, smooth {smooth_spreads:?}"
    );
    assert!(
        pixel_spreads.iter().all(|&spread| spread <= 1),
        "each pixel-style cell holds one reflection: {pixel_spreads:?}"
    );
    assert!(
        smooth_spreads.iter().all(|&spread| spread >= 4),
        "smooth varies per pixel inside each cell: {smooth_spreads:?}"
    );
    assert!(
        pixel
            .iter()
            .zip(&restored)
            .all(|(a, b)| a.abs_diff(*b) <= 1),
        "switching back restores the pixel frame"
    );
    renderer.release_level_resources();
}

/// A horizontal water face at engine height 0, outward +Y, spanning
/// `±half` metres on x and z.
fn horizontal_fluid(half: f32) -> EnvironmentVolumeRecord {
    let corner = |x: f32, z: f32| EnvironmentSurfaceVertex {
        position: [x, 0.0, z],
        uv: [x * 4.0, z * 4.0],
    };
    let mut volume = full_screen_fluid();
    volume.surface_faces[0].vertices = vec![
        corner(-half, -half),
        corner(-half, half),
        corner(half, half),
        corner(half, -half),
    ];
    volume
}

/// The near-wall room of row A6, engine metres: the probe box's walls at
/// x ±10 and z −10, its ceiling at y 6, the pool floor 1 m under the water,
/// and a near wall at z 5, 3 m in front of the capture point and 5 m inside
/// the box's z 10 face. Each plane is (axis, coordinate).
const NEAR_WALL_ROOM: [(usize, f32); 6] = [
    (0, -10.0),
    (0, 10.0),
    (2, -10.0),
    (2, 5.0),
    (1, 6.0),
    (1, -1.0),
];

/// The distance the near-wall room holds from `capture` along unit `dir`: the
/// nearest plane ahead.
fn near_wall_room_distance(capture: Vec3, dir: Vec3) -> f32 {
    NEAR_WALL_ROOM
        .iter()
        .filter_map(|&(axis, at)| {
            let t = (at - capture[axis]) / dir[axis];
            (dir[axis].abs() > 1.0e-6 && t > 0.0).then_some(t)
        })
        .fold(f32::INFINITY, f32::min)
}

/// A distance tile `dimension`² for the near-wall room seen from `capture`,
/// in the capture's octahedral mapping and shared border rule: per interior
/// texel 1/(t·|d|₁) toward its centre direction, f16 little-endian.
fn near_wall_distance_tile(capture: Vec3, dimension: u32) -> Vec<u8> {
    use postretro_level_format::octahedral::{
        irradiance_interior_texel_direction, irradiance_tile_source_texel,
    };
    use postretro_render_cpu::sh_volume::f32_to_f16_bits;
    (0..dimension)
        .flat_map(|y| (0..dimension).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let [ix, iy] = irradiance_tile_source_texel(x, y, dimension, 1);
            let dir = Vec3::from(irradiance_interior_texel_direction(ix, iy, dimension, 1));
            let t = near_wall_room_distance(capture, dir);
            f32_to_f16_bits(1.0 / (t * dir.abs().element_sum())).to_le_bytes()
        })
        .collect()
}

/// One RGBA16F probe tile `dimension`² striped smoothly along both tile
/// axes: red is `0.4 + 0.4·sin` of `u` and green of `v`, `STRIPES` periods
/// across the tile, so a lookup a fraction of a texel off reads another
/// colour, bilinear filtering stays smooth, and nothing reaches the bloom
/// threshold.
fn striped_rgba16f_tile(dimension: u32) -> Vec<u8> {
    const STRIPES: f32 = 2.0;
    let stripe = |texel: u32| {
        let phase = (texel as f32 + 0.5) / dimension as f32 * STRIPES * std::f32::consts::TAU;
        f16_bits(0.4 + 0.4 * phase.sin())
    };
    (0..dimension)
        .flat_map(|row| (0..dimension).map(move |column| (column, row)))
        .flat_map(|(column, row)| [stripe(column), stripe(row), 0, 0x3C00])
        .flat_map(|half| half.to_le_bytes())
        .collect()
}

/// Channel `channel` of an RGBA16F tile, decoded to f32, row-major.
fn rgba16f_channel(tile: &[u8], channel: usize) -> Vec<f32> {
    tile.as_chunks::<8>()
        .0
        .iter()
        .map(|texel| {
            f16_bits_to_f32(u16::from_le_bytes([
                texel[2 * channel],
                texel[2 * channel + 1],
            ]))
        })
        .collect()
}

/// World position of capture pixel (`column`, `row`)'s centre on the plane
/// y = 0, seen through `view_proj`.
fn pixel_on_water(view_proj: Mat4, column: u32, row: u32) -> Vec3 {
    let step = 2.0 / SIDE as f32;
    let ndc = Vec2::new(
        (column as f32 + 0.5) * step - 1.0,
        1.0 - (row as f32 + 0.5) * step,
    );
    let inverse = view_proj.inverse();
    let near = inverse.project_point3(ndc.extend(0.0));
    let far = inverse.project_point3(ndc.extend(1.0));
    let dir = far - near;
    near + dir * (-near.y / dir.y)
}

// Acceptance row A6. A probe whose distance tile holds a near wall: a pool
// at engine height 0, seen from 2 m up looking down and ahead, in a room
// whose wall 3 m ahead of the capture point stands 5 m inside the probe's
// box. The capture is striped over the tile, so a pixel's colour
// names the texel it sampled. Drawn as a mirror at zero opacity, each pixel
// is the probe's capture alone, toward the distance search's lookup: the
// GPU frame matches the CPU reference (`reflection_fragment`, its distance
// read through `reflection_distance_sample`) within 2/255 at every pixel.
// Not vacuous: the CPU search hits the near wall at most pixels, and there
// the frame differs from the same probe with no distances (box projection).
#[test]
fn a_near_wall_distance_tile_samples_the_texel_the_cpu_search_looks_up() {
    use postretro_render_cpu::fluid_surface::face_normal;
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let pool = horizontal_fluid(9.0);
    assert_eq!(face_normal(&pool.surface_faces[0]), Some(Vec3::Y));
    let camera = Vec3::new(0.0, 2.0, 0.0);
    let view_proj =
        glam::camera::rh::proj::directx::perspective(60f32.to_radians(), 1.0, 0.1, 100.0)
            * glam::camera::rh::view::look_at_mat4(camera, Vec3::new(0.0, 0.0, 1.5), Vec3::Y);
    let capture_point = Vec3::new(0.0, 0.002, 2.0);
    let dimension = 64;
    let near_wall = ReflectionProbesSection {
        tile_border: 1,
        atlas_format: IRRADIANCE_FORMAT_RGBA16F,
        world_bindings: Vec::new(),
        probes: vec![ReflectionProbeRecord {
            source_entity: 0,
            box_min: [-10.0, -1.0, -10.0],
            box_max: [10.0, 6.0, 10.0],
            capture_point: capture_point.to_array(),
            water_tile: 0,
            world_tile: postretro_level_format::reflection_probes::REFLECTION_PROBE_NO_TILE,
            lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
        }],
        fluid_bindings: vec![ReflectionProbeFluidBinding {
            volume: 0,
            face: 0,
            probe: 0,
        }],
        distance_format:
            postretro_level_format::reflection_probes::REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: postretro_level_format::reflection_probes::ReflectionProbeClassTiles {
            tile_dimension: dimension,
            colour_mip_count: 1,
            colour: striped_rgba16f_tile(dimension),
            distances: near_wall_distance_tile(capture_point, dimension),
        },
        world: postretro_level_format::reflection_probes::ReflectionProbeClassTiles::EMPTY,
        water_pool_bound: 0,
        world_pool_bound: 0,
        reflection_distance: postretro_level_format::reflection_probes::REFLECTION_DISTANCE_METRES,
        relation: postretro_level_format::reflection_probes::ReflectionProbeRelation::default(),
    };
    let mut box_only = near_wall.clone();
    box_only.water.distances =
        postretro_level_format::reflection_probes::reflection_probe_zero_distances(1, dimension);
    // A mirror at zero opacity: the output is the reflection alone.
    let look = FluidSurfaceLook {
        surface_reflectivity: 50.0,
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.0)
    };
    let draw = |renderer: &mut Renderer, section: &ReflectionProbesSection| {
        renderer.install_fluid_surfaces(std::slice::from_ref(&pool), Some(section));
        renderer.set_fluid_surface_draws(&[look_draw(0, look)]);
        capture_through(renderer, view_proj, camera)
    };

    let red = rgba16f_channel(&near_wall.water.colour, 0);
    let green = rgba16f_channel(&near_wall.water.colour, 1);
    let tile = [near_wall.water.tile_dimension, near_wall.tile_border];
    let reference = |section: &ReflectionProbesSection, column: u32, row: u32| {
        let distances = distance_tiles(section);
        let fragment = FluidReflectionFragment {
            probe: 0,
            camera,
            world_position: pixel_on_water(view_proj, column, row),
            outward: Vec3::Y,
            light_term_mask: FLUID_REFLECTION_ALL_TERMS,
            reflectivity: 50.0,
            style: FLUID_REFLECTION_STYLE_SMOOTH,
            texel_uv: Vec2::ZERO,
            axes: FluidTexelAxes::default(),
            time: 0.0,
            texels_per_pixel: 0.0,
            probe_fade: 1.0,
        };
        let out = reflection_fragment(
            Vec4::ZERO,
            REFLECTION_SCREEN_MISS,
            &fragment,
            &section.probes,
            tile,
            &FluidReflectionLights::NONE,
            |_, uv| {
                Vec3::new(
                    reflection_distance_sample(&red, dimension, uv),
                    reflection_distance_sample(&green, dimension, uv),
                    0.0,
                )
            },
            |layer, uv| reflection_distance_sample(&distances[layer as usize], dimension, uv),
        );
        capture_encode(out.truncate() * out.w + Vec3::ONE * (1.0 - out.w))
    };

    // Where the CPU search lands: on the near wall at most pixels.
    let distances = distance_tiles(&near_wall);
    let mut hits = 0;
    for row in 0..SIDE {
        for column in 0..SIDE {
            let origin = pixel_on_water(view_proj, column, row);
            assert!(
                origin.x.abs() < 9.0 && origin.z.abs() < 9.0,
                "pixel ({column}, {row}) lies on the pool: {origin}"
            );
            let ray = reflection_mirror((camera - origin).normalize(), Vec3::Y);
            let search = reflection_search(
                origin,
                ray,
                Vec3::from(near_wall.probes[0].box_min),
                Vec3::from(near_wall.probes[0].box_max),
                capture_point,
                tile,
                |uv| reflection_distance_sample(&distances[0], dimension, uv),
            );
            assert_eq!(search.weight, 1.0, "no capture shadow in an empty room");
            if search.status == FluidReflectionSearchStatus::Hit {
                hits += 1;
            }
        }
    }

    let pixels = draw(&mut renderer, &near_wall);
    let box_pixels = draw(&mut renderer, &box_only);
    let (worst, at) = worst_deviation(&pixels, 0..SIDE, |column, row| {
        reference(&near_wall, column, row)
    });
    let (box_worst, box_at) = worst_deviation(&box_pixels, 0..SIDE, |column, row| {
        reference(&box_only, column, row)
    });
    // Pixels where the near wall's reference and box projection's read
    // texels far enough apart that a 2/255 match tells them apart, and where
    // the GPU's two frames differ too.
    let distinct = (0..SIDE * SIDE)
        .filter(|&index| {
            let (column, row) = (index % SIDE, index / SIDE);
            let (wall, plain) = (
                reference(&near_wall, column, row),
                reference(&box_only, column, row),
            );
            (0..3).any(|channel| wall[channel].abs_diff(plain[channel]) > 4)
        })
        .collect::<Vec<_>>();
    let moved = distinct
        .iter()
        .filter(|&&index| {
            let at = index as usize * 4;
            (0..3).any(|channel| pixels[at + channel] != box_pixels[at + channel])
        })
        .count();
    eprintln!(
        "[FluidSurfaceProof] row A6 near-wall GPU case ran: CPU search hits {hits}/{} pixels, \
         worst deviation {worst} at {at:?} (box projection frame: {box_worst} at {box_at:?}), \
         {} pixels read texels apart from box projection's, {moved} of them moved on the GPU",
        SIDE * SIDE,
        distinct.len()
    );
    renderer.release_level_resources();
    assert!(
        hits * 2 > SIDE * SIDE,
        "the search hits the near wall at most pixels: {hits}"
    );
    assert!(
        distinct.len() * 4 > (SIDE * SIDE) as usize && moved == distinct.len(),
        "the near wall moves a quarter of the frame off box projection: {} distinct, {moved} \
         moved",
        distinct.len()
    );
    assert!(
        box_worst <= 2,
        "the box-projection frame matches its reference: {box_worst} at {box_at:?}"
    );
    assert!(
        worst <= 2,
        "the GPU samples the texel the CPU search looks up: off by {worst} at {at:?}"
    );
}

/// A probe-bound water look at reflectivity 1: the reflecting variant at every
/// tier but Off.
fn reflecting_look() -> FluidSurfaceLook {
    FluidSurfaceLook {
        surface_reflectivity: 1.0,
        has_bound_face: true,
        ..FluidSurfaceLook::surface_only(0.5)
    }
}

/// The level section binding the full-screen quad's one face to one probe.
fn one_probe_section() -> ReflectionProbesSection {
    uniform_probe_section(8, &[0], &[[0, 0x3800, 0]], &[(0, 0)])
}

fn reflection_pass_records(renderer: &Renderer) -> u32 {
    renderer.full().fluid_surface.reflection_pass_records()
}

fn reflection_target_builds(renderer: &Renderer) -> u32 {
    renderer.full().fluid_surface.reflection_target_builds()
}

fn reflection_target(renderer: &Renderer) -> Option<(u32, u32)> {
    renderer.full().fluid_surface.reflection_target_extent()
}

/// Group 5 and the reflection pass's inputs hold the current scene depth,
/// scene colour and target (or placeholder), with the matching scale in both
/// uniforms: no build references a superseded one (P2).
fn assert_reflection_bindings_current(renderer: &Renderer, context: &str) {
    let full = renderer.full();
    let fluid = &full.fluid_surface;
    let inputs = fluid.scene_inputs();
    assert!(
        inputs.scene_depth().0 == &full.depth_view,
        "{context}: group 5 holds the current scene depth"
    );
    assert!(
        inputs.bound_reflection_target() == fluid.reflection_bound_view(),
        "{context}: group 5 holds the current target or placeholder"
    );
    let (depth, colour) = fluid.reflection_inputs_views();
    assert!(
        depth == &full.depth_view,
        "{context}: the reflection inputs hold the current scene depth"
    );
    assert!(
        colour == full.screen_effects.scene_color_view(),
        "{context}: the reflection inputs hold the current scene colour"
    );
    let scene = renderer.scene_extent();
    let scale = fluid
        .reflection_target_extent()
        .map_or([0.0; 2], |(width, height)| {
            [
                width as f32 / scene.width as f32,
                height as f32 / scene.height as f32,
            ]
        });
    assert_eq!(
        inputs.pending().ssr_scale,
        scale,
        "{context}: group 5 scale"
    );
    assert_eq!(
        fluid.reflection_pending_uniform().target_scale,
        scale,
        "{context}: reflection pass scale"
    );
}

/// Only the 1×1 placeholder: no target, group 5 bound to the placeholder,
/// scale 0 in both uniforms.
fn assert_placeholder_only(renderer: &Renderer, context: &str) {
    assert_eq!(reflection_target(renderer), None, "{context}: no target");
    let bound = renderer.full().fluid_surface.reflection_bound_view();
    assert_eq!(
        (bound.texture().width(), bound.texture().height()),
        (1, 1),
        "{context}: the placeholder is bound"
    );
    assert_reflection_bindings_current(renderer, context);
}

// fluid-ssr-reflections row 19, placeholder cases and Off ↔ tier (P5, P6). With no
// level, a level with no fluid volumes, and a fluid level with no
// probe-bound face, every tier allocates only the 1×1 placeholder and
// builds no group 5, even drawing; a probe-bound level installed at Off
// does too. On that level Off → medium creates the target and rebinds group
// 5 once; the tier it holds builds nothing; medium → Off rebinds the
// placeholder and releases the target before the next frame, which records
// no reflection pass and draws every volume reflection-free.
#[test]
fn the_reflection_target_exists_only_on_a_probe_bound_level_above_off() {
    use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
    let Some(mut renderer) = renderer() else {
        return;
    };
    let probes = one_probe_section();
    let draws = [look_draw(0, reflecting_look())];
    let group_5 = |renderer: &Renderer| scene_inputs_extent(renderer).1;
    let (built, targets) = (group_5(&renderer), reflection_target_builds(&renderer));
    assert_placeholder_only(&renderer, "full init");

    for quality in FluidReflectionQuality::ALL {
        renderer.set_reflection_quality(quality);
        renderer.release_level_resources();
        assert_placeholder_only(&renderer, &format!("{quality:?}, no level"));
        capture(&mut renderer);
        renderer.install_empty_level_for_test();
        renderer.install_fluid_surfaces(&[], None);
        assert_placeholder_only(&renderer, &format!("{quality:?}, no fluid volumes"));
        capture(&mut renderer);
        renderer.install_fluid_surfaces(&[full_screen_fluid()], None);
        assert_placeholder_only(&renderer, &format!("{quality:?}, no probe-bound face"));
        renderer.set_fluid_surface_draws(&draws);
        capture(&mut renderer);
        assert_placeholder_only(&renderer, &format!("{quality:?}, after a frame"));
    }
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&probes));
    assert_placeholder_only(&renderer, "a probe-bound level at Off");
    renderer.set_fluid_surface_draws(&draws);
    capture(&mut renderer);
    assert_eq!(
        group_5(&renderer),
        built,
        "no placeholder case builds group 5"
    );
    assert_eq!(
        reflection_target_builds(&renderer),
        targets,
        "no placeholder case creates a target"
    );
    assert_eq!(reflection_pass_records(&renderer), 0);

    // Off → medium on the probe-bound level.
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    assert_eq!(reflection_target(&renderer), Some((SIDE / 2, SIDE / 2)));
    assert_eq!(group_5(&renderer), built + 1, "group 5 rebinds once");
    assert_eq!(reflection_target_builds(&renderer), targets + 1);
    assert_reflection_bindings_current(&renderer, "Off to medium");
    // P5: the tier it holds, from the renderer or the pass.
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    {
        let Renderer { device, full, .. } = &mut renderer;
        let full = full.as_mut().unwrap();
        full.fluid_surface.set_reflection_quality(
            full.level
                .as_ref()
                .and_then(|level| level.fluid_surfaces.as_ref()),
            device,
            FluidReflectionQuality::Medium,
        );
    }
    assert_eq!(
        group_5(&renderer),
        built + 1,
        "the tier it holds builds nothing"
    );
    assert_eq!(reflection_target_builds(&renderer), targets + 1);
    let records = reflection_pass_records(&renderer);
    capture(&mut renderer);
    assert_eq!(reflection_pass_records(&renderer), records + 1);

    // P6: medium → Off between frames.
    let live = renderer
        .full()
        .fluid_surface
        .reflection_bound_view()
        .clone();
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    assert_placeholder_only(&renderer, "medium to Off");
    assert!(
        renderer
            .full()
            .fluid_surface
            .scene_inputs()
            .bound_reflection_target()
            != &live,
        "group 5 no longer holds the released target"
    );
    assert_eq!(group_5(&renderer), built + 2, "group 5 rebinds once");
    assert_eq!(
        reflection_target_builds(&renderer),
        targets + 1,
        "Off creates nothing"
    );
    capture(&mut renderer);
    assert_eq!(
        reflection_pass_records(&renderer),
        records + 1,
        "the next frame records no reflection pass"
    );
    let variants = renderer.fluid_test().frame_variants(LightTermMask::ALL);
    assert_eq!(variants, [FluidShaderVariant::ReflectionFree]);
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    assert_eq!(group_5(&renderer), built + 2);
    eprintln!(
        "[FluidSurfaceProof] reflection target lifecycle GPU case ran: placeholder at every \
         tier on three levels, Off → medium {:?}, medium → Off placeholder, {} group 5 builds",
        Some((SIDE / 2, SIDE / 2)),
        group_5(&renderer)
    );
}

// fluid-ssr-reflections rows 1, 2 and 19, the low tier: the probe term
// alone. On a probe-bound level, high → low rebinds group 5 to the
// placeholder before the next frame and releases the target (P6); the frame
// records no reflection pass, yet its probe-bound draw keeps the reflecting
// variant, with group 5's scale 0 so the placeholder reads c = 0. Low → Off
// → low allocates and rebinds nothing, Off alone turning the draw
// reflection-free. Low → medium creates the target at medium's fraction and
// the next frame records the pass. A probe-bound level installed at low
// allocates only the placeholder.
#[test]
fn the_low_tier_draws_the_reflecting_variant_over_the_placeholder_and_records_no_pass() {
    use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
    let Some(mut renderer) = renderer() else {
        return;
    };
    let probes = one_probe_section();
    let draws = [look_draw(0, reflecting_look())];
    let group_5 = |renderer: &Renderer| scene_inputs_extent(renderer).1;
    let variants = |renderer: &Renderer| renderer.fluid_test().frame_variants(LightTermMask::ALL);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&probes));
    renderer.set_fluid_surface_draws(&draws);
    assert_eq!(reflection_target(&renderer), Some((SIDE, SIDE)));
    let records = reflection_pass_records(&renderer);
    capture(&mut renderer);
    assert_eq!(
        reflection_pass_records(&renderer),
        records + 1,
        "high draws"
    );
    let (built, targets) = (group_5(&renderer), reflection_target_builds(&renderer));

    // P6: high → low between frames.
    let live = renderer
        .full()
        .fluid_surface
        .reflection_bound_view()
        .clone();
    renderer.set_reflection_quality(FluidReflectionQuality::Low);
    assert_placeholder_only(&renderer, "high to low");
    assert!(
        renderer
            .full()
            .fluid_surface
            .scene_inputs()
            .bound_reflection_target()
            != &live,
        "group 5 no longer holds the released target"
    );
    assert_eq!(group_5(&renderer), built + 1, "group 5 rebinds once");
    assert_eq!(
        reflection_target_builds(&renderer),
        targets,
        "low creates nothing"
    );
    capture(&mut renderer);
    assert_eq!(
        reflection_pass_records(&renderer),
        records + 1,
        "low records no reflection pass"
    );
    assert_eq!(variants(&renderer), [FluidShaderVariant::Reflecting]);
    assert_placeholder_only(&renderer, "a frame at low");

    // Low → Off → low: placeholder throughout, nothing built.
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    assert_placeholder_only(&renderer, "low to Off");
    capture(&mut renderer);
    assert_eq!(variants(&renderer), [FluidShaderVariant::ReflectionFree]);
    renderer.set_reflection_quality(FluidReflectionQuality::Low);
    assert_placeholder_only(&renderer, "Off to low");
    capture(&mut renderer);
    assert_eq!(variants(&renderer), [FluidShaderVariant::Reflecting]);
    assert_eq!(group_5(&renderer), built + 1, "Off and low rebind nothing");
    assert_eq!(reflection_target_builds(&renderer), targets);
    assert_eq!(reflection_pass_records(&renderer), records + 1);

    // Low → medium creates the target.
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    let medium = FluidReflectionQuality::Medium.target_extent((SIDE, SIDE));
    assert_eq!(reflection_target(&renderer), medium);
    assert_eq!(group_5(&renderer), built + 2, "group 5 rebinds once");
    assert_eq!(reflection_target_builds(&renderer), targets + 1);
    assert_reflection_bindings_current(&renderer, "low to medium");
    capture(&mut renderer);
    assert_eq!(
        reflection_pass_records(&renderer),
        records + 2,
        "medium draws"
    );

    // A probe-bound level installed at low.
    renderer.set_reflection_quality(FluidReflectionQuality::Low);
    renderer.release_level_resources();
    renderer.install_empty_level_for_test();
    let built = group_5(&renderer);
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&probes));
    assert_placeholder_only(&renderer, "a probe-bound install at low");
    assert_eq!(group_5(&renderer), built, "the install rebinds nothing");
    assert_eq!(reflection_target_builds(&renderer), targets + 1);
    renderer.set_fluid_surface_draws(&draws);
    capture(&mut renderer);
    assert_eq!(variants(&renderer), [FluidShaderVariant::Reflecting]);
    assert_eq!(reflection_pass_records(&renderer), records + 2);
    eprintln!(
        "[FluidSurfaceProof] low-tier lifecycle GPU case ran: high → low placeholder, \
         low ↔ Off nothing built, low → medium {medium:?}, install at low placeholder, \
         {} group 5 builds",
        group_5(&renderer)
    );
}

// fluid-ssr-reflections row 19, P3 and P4. Raising the tier with no level, then on a
// level with no fluid volumes, allocates nothing; the probe-bound level that
// then installs creates its target at the current tier and rebuilds group 5
// once. Level A at medium draws; unload rebinds the placeholder and drops
// A's target; level B, with no fluid, allocates only the placeholder; level
// C, with fluid, creates its own target at medium.
#[test]
fn raising_the_tier_with_no_fluid_level_allocates_nothing_until_one_installs() {
    use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
    let Some(mut renderer) = renderer() else {
        return;
    };
    let probes = one_probe_section();
    let group_5 = |renderer: &Renderer| scene_inputs_extent(renderer).1;
    let built = group_5(&renderer);

    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    assert_placeholder_only(&renderer, "Off to high with no level");
    renderer.install_fluid_surfaces(&[], None);
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    assert_placeholder_only(&renderer, "Off to medium on a level with no fluid");
    assert_eq!(group_5(&renderer), built);
    assert_eq!(reflection_target_builds(&renderer), 0);

    // Level A.
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&probes));
    assert_eq!(reflection_target(&renderer), Some((SIDE / 2, SIDE / 2)));
    assert_eq!(
        group_5(&renderer),
        built + 1,
        "the install rebuilds group 5 once"
    );
    assert_eq!(reflection_target_builds(&renderer), 1);
    assert_reflection_bindings_current(&renderer, "level A at medium");
    renderer.set_fluid_surface_draws(&[look_draw(0, reflecting_look())]);
    capture(&mut renderer);
    assert_eq!(reflection_pass_records(&renderer), 1, "level A draws");
    let level_a = renderer
        .full()
        .fluid_surface
        .reflection_bound_view()
        .clone();

    renderer.release_level_resources();
    assert_placeholder_only(&renderer, "unload");
    assert_eq!(
        group_5(&renderer),
        built + 1,
        "unload rebinds the prebuilt placeholder group, building none"
    );
    // Level B, no fluid.
    renderer.install_empty_level_for_test();
    renderer.install_fluid_surfaces(&[], None);
    assert_placeholder_only(&renderer, "level B, no fluid");
    assert_eq!(group_5(&renderer), built + 1);
    // Level C, fluid with a probe-bound face.
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&probes));
    assert_eq!(reflection_target(&renderer), Some((SIDE / 2, SIDE / 2)));
    assert_eq!(group_5(&renderer), built + 2);
    assert_eq!(
        reflection_target_builds(&renderer),
        2,
        "C creates its own target"
    );
    assert!(
        renderer
            .full()
            .fluid_surface
            .scene_inputs()
            .bound_reflection_target()
            != &level_a,
        "no bind group holds level A's target"
    );
    assert_reflection_bindings_current(&renderer, "level C at medium");
    eprintln!(
        "[FluidSurfaceProof] P3/P4 reflection tier GPU case ran: no target before the fluid \
         install, A and C each own a medium target, {} group 5 builds",
        group_5(&renderer)
    );
}

// fluid-ssr-reflections row 19, resume with Off stored: the tier is kept in boot state,
// so a full init with Off kept hands the rebuilt pass Off, and the first
// fluid install, probe-bound, allocates only the placeholder and records no
// reflection pass. Raising the tier afterwards creates the target.
#[test]
fn full_init_with_off_stored_allocates_only_the_placeholder_at_the_first_fluid_install() {
    use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    renderer.finish_full_init().expect("full init rebuilds");
    // The rebuilt renderer holds no level set; the fluid installs into one.
    renderer.install_empty_level_for_test();
    assert_eq!(renderer.reflection_quality(), FluidReflectionQuality::Off);
    assert_eq!(
        renderer.full().fluid_surface.kept_reflection_quality(),
        FluidReflectionQuality::Off,
        "full init consults the kept tier"
    );
    assert_eq!(
        scene_inputs_extent(&renderer).1,
        1,
        "group 5 built at full init alone"
    );
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&one_probe_section()));
    assert_placeholder_only(&renderer, "first fluid install at Off");
    assert_eq!(scene_inputs_extent(&renderer).1, 1);
    assert_eq!(reflection_target_builds(&renderer), 0);
    renderer.set_fluid_surface_draws(&[look_draw(0, reflecting_look())]);
    capture(&mut renderer);
    assert_eq!(reflection_pass_records(&renderer), 0);

    renderer.set_reflection_quality(FluidReflectionQuality::High);
    assert_eq!(reflection_target(&renderer), Some((SIDE, SIDE)));
    assert_eq!(scene_inputs_extent(&renderer).1, 2);
    capture(&mut renderer);
    assert_eq!(reflection_pass_records(&renderer), 1);
    eprintln!(
        "[FluidSurfaceProof] resume-with-Off GPU case ran: placeholder at the first install, \
         target {:?} once raised",
        reflection_target(&renderer)
    );
}

// fluid-ssr-reflections row 21 on an adapter, P1 and P2. Each tier resolves at its
// per-axis fraction of the scene extent, rounded up and at least 1×1, with
// group 5 and the reflection inputs bound over the current target at the
// matching scale. A tier and a render resolution changed on one tick: the
// setter runs on tick N, frame N+1's start commits the extents and rebuilds
// the scene targets, and the frame binds one target at the new tier's
// fraction of the new scene extent, with no stale depth, colour or target.
#[test]
fn each_tier_resolves_at_its_fraction_and_one_tick_tier_and_resolution_bind_one_target() {
    use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.record_surface_size(42, 26);
    renderer.commit_extents().expect("the surface changed");
    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&one_probe_section()));
    let scene = (42, 26);
    for (quality, expected) in [
        (FluidReflectionQuality::Medium, (21, 13)),
        (FluidReflectionQuality::High, (42, 26)),
        (FluidReflectionQuality::VeryHigh, (42, 26)),
        (FluidReflectionQuality::Ultra, (42, 26)),
    ] {
        renderer.set_reflection_quality(quality);
        assert_eq!(reflection_target(&renderer), Some(expected), "{quality:?}");
        assert_eq!(quality.target_extent(scene), Some(expected));
        assert_reflection_bindings_current(&renderer, &format!("{quality:?} at 42x26"));
    }
    for quality in [FluidReflectionQuality::Off, FluidReflectionQuality::Low] {
        renderer.set_reflection_quality(quality);
        assert_placeholder_only(&renderer, &format!("{quality:?} at 42x26"));
    }
    renderer.set_reflection_quality(FluidReflectionQuality::High);

    // One tick: tier high → medium, render resolution native → half, surface
    // resized. Then frame N+1's start.
    renderer.set_reflection_quality(FluidReflectionQuality::Medium);
    renderer.set_render_resolution(RenderResolutionPolicy::Fixed { divisor: 2 });
    renderer.record_surface_size(64, 48);
    renderer.commit_extents().expect("both extents changed");
    assert_eq!(renderer.scene_extent(), Extent::new(32, 24));
    assert_eq!(reflection_target(&renderer), Some((16, 12)));
    assert_reflection_bindings_current(&renderer, "tier and resolution on one tick");
    assert_eq!(
        renderer
            .full()
            .fluid_surface
            .scene_inputs()
            .pending()
            .ssr_scale,
        [0.5, 0.5]
    );

    // The frame draws over them: capture pins divisor 1 at the 64x48
    // surface, one more coherent rebuild, and records the reflection pass
    // without a validation error.
    renderer.set_fluid_surface_draws(&[look_draw(0, reflecting_look())]);
    let records = reflection_pass_records(&renderer);
    let pixels = capture(&mut renderer);
    assert_eq!(pixels.len(), 64 * 48 * 4);
    assert_eq!(reflection_target(&renderer), Some((32, 24)));
    assert_reflection_bindings_current(&renderer, "the captured frame");
    assert_eq!(reflection_pass_records(&renderer), records + 1);
    eprintln!(
        "[FluidSurfaceProof] tier-fraction and one-tick P1/P2 GPU case ran: medium, high, \
         very high and ultra at 42x26 → 21x13, 42x26, 42x26, 42x26; off and low \
         placeholder; medium at half of 64x48 → 16x12; captured at 32x24"
    );
}

// fluid-ssr-reflections row 1. The reflection pass records only on a frame with a
// reflecting draw at medium, high, very high or ultra, exactly once per
// frame. No level, a level with no fluid volumes, a fluid level with no
// probe-bound face, Off, Low (whose draw still takes the reflecting
// variant), a frame whose draw
// does not reflect (reflectivity 0), a frame with no fluid
// draw and an isolating mask record none (P9).
#[test]
fn the_reflection_pass_records_once_per_reflecting_frame_and_never_at_off() {
    use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
    let Some(mut renderer) = renderer() else {
        return;
    };
    let reflecting = [look_draw(0, reflecting_look())];
    let frame = |renderer: &mut Renderer, context: &str, recorded: u32| {
        let before = reflection_pass_records(renderer);
        capture(renderer);
        assert_eq!(
            reflection_pass_records(renderer) - before,
            recorded,
            "{context}"
        );
    };
    frame(&mut renderer, "no level", 0);
    renderer.install_fluid_surfaces(&[], None);
    frame(&mut renderer, "a level with no fluid volumes", 0);
    renderer.install_fluid_surfaces(&[full_screen_fluid()], None);
    renderer.set_fluid_surface_draws(&reflecting);
    frame(&mut renderer, "a fluid level with no probe-bound face", 0);

    renderer.install_fluid_surfaces(&[full_screen_fluid()], Some(&one_probe_section()));
    renderer.set_fluid_surface_draws(&reflecting);
    for quality in [
        FluidReflectionQuality::Medium,
        FluidReflectionQuality::High,
        FluidReflectionQuality::VeryHigh,
        FluidReflectionQuality::Ultra,
    ] {
        renderer.set_reflection_quality(quality);
        frame(
            &mut renderer,
            &format!("a reflecting draw at {quality:?}"),
            1,
        );
    }
    renderer.set_reflection_quality(FluidReflectionQuality::Off);
    frame(&mut renderer, "Off", 0);
    renderer.set_reflection_quality(FluidReflectionQuality::Low);
    frame(&mut renderer, "Low", 0);
    assert_eq!(
        renderer.fluid_test().frame_variants(LightTermMask::ALL),
        [FluidShaderVariant::Reflecting],
        "Low draws the reflecting variant"
    );
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    renderer.set_fluid_surface_draws(&[look_draw(
        0,
        FluidSurfaceLook {
            surface_reflectivity: 0.0,
            ..reflecting_look()
        },
    )]);
    frame(&mut renderer, "no reflecting draw", 0);
    renderer.set_fluid_surface_draws(&[]);
    frame(&mut renderer, "no fluid draw", 0);
    renderer.set_fluid_surface_draws(&reflecting);
    let mut isolating = LightTermMask::ALL;
    isolating.set_enabled(LightTermMask::SPECULAR, false);
    renderer.set_light_term_mask(isolating);
    frame(&mut renderer, "an isolating mask", 0);
    renderer.set_light_term_mask(LightTermMask::ALL);
    frame(&mut renderer, "the mask restored", 1);
    eprintln!(
        "[FluidSurfaceProof] reflection pass-count GPU case ran: {} passes over 13 frames",
        reflection_pass_records(&renderer)
    );
    assert_eq!(reflection_pass_records(&renderer), 5);
}
