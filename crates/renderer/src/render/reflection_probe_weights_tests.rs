//! Source gates for the two weights on a reflection stack: the install fade
//! each reflecting reader's vertex stage takes from its map entry, and the
//! glossy overlay's reflection distance. Each WGSL function is pinned to its
//! render-cpu reference on both sides, each weight lands on F, the stack's
//! weight, and water reads no reflection distance.
//! See: context/lib/rendering_pipeline.md §7.3a (Per-probe sums, Glossy world faces)

use postretro_render_cpu::glossy_reflection::GLOSSY_REFLECTION_BAND_EPSILON;
use postretro_render_cpu::reflection_probe_pool::REFLECTION_PROBE_FADE_RATE;

use super::gpu_test_harness::{wgsl_const_line, wgsl_function, wgsl_item};

const SLOT_WGSL: &str = include_str!("../shaders/reflection_probe_slot.wgsl");
const OVERLAY_WGSL: &str = include_str!("../shaders/glossy_overlay.wgsl");
const FLUID_WGSL: &str = include_str!("../shaders/fluid_surface.wgsl");
const FADE_CPU: &str = include_str!("../../../render-cpu/src/reflection_probe_pool/fade.rs");
const GLOSSY_CPU: &str = include_str!("../../../render-cpu/src/glossy_reflection.rs");

/// `source` with comments and whitespace gone.
fn squashed(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<String>()
        .split_whitespace()
        .collect()
}

// The install fade's constant and bodies are the CPU's: the entry's install
// time against the scene clock, clamped to [0, 1], 0 for a probe not
// resident. It reads nothing else.
#[test]
fn the_wgsl_install_fade_is_the_cpu_reference() {
    assert_eq!(
        squashed(wgsl_const_line(SLOT_WGSL, "REFLECTION_PROBE_FADE_RATE")),
        format!("constREFLECTION_PROBE_FADE_RATE:f32={REFLECTION_PROBE_FADE_RATE:.1};")
    );
    assert_eq!(
        squashed(wgsl_function(SLOT_WGSL, "reflection_probe_fade")),
        "fnreflection_probe_fade(probe:u32,time:f32)->f32{\
         ifprobe>=arrayLength(&reflection_probe_slots){return0.0;}\
         letentry=reflection_probe_slots[probe];\
         returnselect(0.0,clamp((time-entry.installed)*REFLECTION_PROBE_FADE_RATE,0.0,1.0),\
         (entry.slot&REFLECTION_PROBE_SLOT_RESIDENT)!=0u);}"
    );
    assert_eq!(
        squashed(wgsl_function(FADE_CPU, "probe_install_fade")),
        "fnprobe_install_fade(installed:f32,scene_time:f32)->f32{\
         ((scene_time-installed)*REFLECTION_PROBE_FADE_RATE).clamp(0.0,1.0)}"
    );
    assert_eq!(
        squashed(wgsl_function(FADE_CPU, "resolve_probe_fade")),
        "fnresolve_probe_fade(map:&[ProbeSlotEntry],probe:u32,scene_time:f32)->f32{\
         matchmap.get(probeasusize){\
         Some(entry)ifentry.slot&PROBE_SLOT_RESIDENT!=0=>{\
         probe_install_fade(entry.installed,scene_time)}\
         _=>0.0,}}"
    );
}

// The reflection distance's fade and the overlay's stack weight are the
// CPU's: a smoothstep from the fade start to the distance on the
// camera-to-fragment distance, from the world table's header, times the
// vertex stage's install fade. Neither reads a direction, Fresnel, s, a
// distance tile or a probe colour.
#[test]
fn the_wgsl_reflection_distance_and_stack_weight_are_the_cpu_reference() {
    let epsilon = squashed(wgsl_const_line(
        OVERLAY_WGSL,
        "GLOSSY_REFLECTION_BAND_EPSILON",
    ));
    let literal = epsilon
        .strip_prefix("constGLOSSY_REFLECTION_BAND_EPSILON:f32=")
        .and_then(|value| value.strip_suffix(';'))
        .expect("an f32 literal");
    assert_eq!(
        literal.parse::<f32>().expect("parses"),
        GLOSSY_REFLECTION_BAND_EPSILON
    );
    assert_eq!(
        squashed(wgsl_function(
            OVERLAY_WGSL,
            "glossy_reflection_distance_fade"
        )),
        "fnglossy_reflection_distance_fade(camera_distance:f32,reach:vec4<f32>)->f32{\
         lett=clamp((camera_distance-reach.y)/max(reach.x-reach.y,\
         GLOSSY_REFLECTION_BAND_EPSILON),0.0,1.0);\
         return1.0-t*t*(3.0-2.0*t);}"
    );
    assert_eq!(
        squashed(wgsl_function(GLOSSY_CPU, "glossy_reflection_distance_fade")),
        "fnglossy_reflection_distance_fade(camera_distance:f32,reflection_distance:f32,\
         fade_start:f32,)->f32{\
         lett=((camera_distance-fade_start)\
         /(reflection_distance-fade_start).max(GLOSSY_REFLECTION_BAND_EPSILON))\
         .clamp(0.0,1.0);\
         1.0-t*t*(3.0-2.0*t)}"
    );
    assert_eq!(
        squashed(wgsl_function(OVERLAY_WGSL, "glossy_overlay_stack")),
        "fnglossy_overlay_stack(in:GlossyVertexOutput)->f32{\
         returnin.probe_fade*glossy_reflection_distance_fade(\
         distance(uniforms.camera_position,in.world_position),fluid_probes.reach);}"
    );
    assert_eq!(
        squashed(wgsl_function(GLOSSY_CPU, "glossy_stack_weight")),
        "fnglossy_stack_weight(probe_fade:f32,camera:Vec3,fragment:Vec3,\
         header:&FluidProbeTableHeader,)->f32{\
         probe_fade*glossy_reflection_distance_fade(camera.distance(fragment),\
         header.reflection_distance,header.reflection_fade_start,)}"
    );
}

// Each reflecting reader's vertex stage takes its face's install fade from
// the map with the scene clock, beside its slot, and passes it flat: one
// weight per face. The SSR pass needs none: its layer reaches the screen only
// through the fluid composite's F.
#[test]
fn every_reflecting_reader_takes_its_faces_fade_in_its_vertex_stage() {
    use super::fluid_surface::{composed_reflection_shader_source, composed_shader_source};
    for (reader, source) in [
        ("fluid", composed_shader_source()),
        (
            "glossy overlay",
            super::glossy_overlay::GLOSSY_OVERLAY_SHADER_SOURCE,
        ),
        (
            "glossy floor march",
            super::glossy_floor::GLOSSY_FLOOR_MARCH_SHADER_SOURCE,
        ),
    ] {
        assert!(
            squashed(wgsl_function(source, "vs_main"))
                .contains("out.probe_fade=reflection_probe_fade(in.probe,uniforms.time);"),
            "{reader}: its vertex stage takes the fade"
        );
        assert!(
            squashed(source).contains("@interpolate(flat)probe_fade:f32"),
            "{reader}: flat across the face"
        );
    }
    assert!(
        !squashed(composed_reflection_shader_source()).contains("reflection_probe_fade(in."),
        "the SSR pass reads no fade"
    );
    // The fade rides one more flat location, no binding: both varyings stay
    // within the device default.
    for (reader, source, output, locations) in [
        (
            "fluid",
            composed_shader_source(),
            "struct VertexOutput {",
            8,
        ),
        (
            "glossy",
            include_str!("../shaders/glossy_surface.wgsl"),
            "struct GlossyVertexOutput {",
            7,
        ),
    ] {
        let count = wgsl_item(source, output).matches("@location(").count();
        assert_eq!(count, locations, "{reader}");
        assert!(count <= wgpu::Limits::default().max_inter_stage_shader_variables as usize);
    }
}

// The fade multiplies water's F, so the probe term, the screen-space layer
// and the planar fill scale together; at weight 0 the face keeps its surface
// as an unbound face does. Water never reads the reflection distance: its
// table's reach is declared for the shared layout alone.
#[test]
fn waters_stack_takes_the_fade_on_f_and_never_the_reflection_distance() {
    let reflecting = squashed(wgsl_function(FLUID_WGSL, "fs_main_reflecting"));
    assert!(
        reflecting.contains(
            "if!fluid_reflection_gate(in.probe,outward,V,uniforms.light_term_mask,reflectivity)\
             ||in.probe_fade<=0.0{returnsurface;}"
        ),
        "{reflecting}"
    );
    assert!(reflecting.contains(
        "letfresnel=fluid_reflection_fresnel(dot(view,outward),reflectivity)*band*in.probe_fade;"
    ));
    assert_eq!(reflecting.matches("probe_fade").count(), 2);
    let fluid = squashed(super::fluid_surface::composed_shader_source());
    assert!(
        !fluid.contains(".reach"),
        "water reads no reflection distance"
    );
    assert!(!fluid.contains("glossy_reflection_distance_fade"));
}

// The glossy stack weight multiplies F in both composites, the probe term's
// and the floor layer's, and the zero-weight early-out takes it with the
// texel's mask, so a fragment on its probe's install frame or past the
// distance reads nothing more.
#[test]
fn the_glossy_stack_weight_lands_on_f_for_both_layers() {
    for (function, fresnel) in [
        (
            "glossy_overlay_delta",
            "letfresnel=glossy_fresnel(texel,dot(surface.view,surface.outward))*stack;",
        ),
        (
            "glossy_overlay_floor_delta",
            "letfresnel=glossy_fresnel(texel,dot(surface.view,surface.outward))*stack;",
        ),
    ] {
        let body = squashed(wgsl_function(OVERLAY_WGSL, function));
        assert!(body.contains(fresnel), "{function}: {body}");
        assert_eq!(body.matches("stack").count(), 2, "{function}: {body}");
    }
    for function in ["glossy_overlay_shade", "glossy_overlay_shade_floor"] {
        let body = squashed(wgsl_function(OVERLAY_WGSL, function));
        assert!(
            body.contains("letstack=glossy_overlay_stack(in);iftexel.mask*stack<=0.0{"),
            "{function}: {body}"
        );
    }
    assert_eq!(
        squashed(OVERLAY_WGSL)
            .matches("glossy_overlay_stack(in)")
            .count(),
        2,
        "the stack weight is read once per shading entry"
    );
}
