//! Source gates for the level-id → slot resolve and the world pool's 2×2
//! placement: the WGSL twins of render-cpu `reflection_probe_pool`, pinned on
//! both sides, and every probe reader resolving its face's probe in its
//! vertex stage alone.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §7.3a

use postretro_render_cpu::reflection_probe_pool::{
    PROBE_SLOT_MASK, PROBE_SLOT_RESIDENT, PROBE_TAP_SNAP, WORLD_SLOTS_PER_LAYER,
};

use super::gpu_test_harness::{wgsl_const_line, wgsl_function};

const SLOT_WGSL: &str = include_str!("../shaders/reflection_probe_slot.wgsl");
const OVERLAY_WGSL: &str = include_str!("../shaders/glossy_overlay.wgsl");
const SLOTS_CPU: &str = include_str!("../../../render-cpu/src/reflection_probe_pool/slots.rs");
const PLACEMENT_CPU: &str =
    include_str!("../../../render-cpu/src/reflection_probe_pool/placement.rs");

/// `source` with comments and whitespace gone.
fn squashed(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<String>()
        .split_whitespace()
        .collect()
}

fn wgsl_u32(line: &str) -> u32 {
    let literal = squashed(line);
    let value = literal
        .split('=')
        .nth(1)
        .and_then(|value| value.strip_suffix("u;"))
        .unwrap_or_else(|| panic!("a u32 literal: {line}"));
    match value.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => value.parse(),
    }
    .unwrap_or_else(|_| panic!("`{line}` parses"))
}

// The resolve's constants and body are the CPU's: a resident entry names its
// slot, anything else (non-resident, the no-probe id, an id past the map)
// resolves to no probe, which the fragment reads exactly as unbound.
#[test]
fn the_wgsl_slot_resolve_is_the_cpu_reference() {
    assert_eq!(
        wgsl_u32(wgsl_const_line(SLOT_WGSL, "REFLECTION_PROBE_SLOT_RESIDENT")),
        PROBE_SLOT_RESIDENT
    );
    assert_eq!(
        wgsl_u32(wgsl_const_line(SLOT_WGSL, "REFLECTION_PROBE_SLOT_MASK")),
        PROBE_SLOT_MASK
    );
    assert_eq!(
        squashed(wgsl_function(SLOT_WGSL, "reflection_probe_slot")),
        "fnreflection_probe_slot(probe:u32)->u32{\
         ifprobe>=arrayLength(&reflection_probe_slots){returnFLUID_REFLECTION_NO_PROBE;}\
         letentry=reflection_probe_slots[probe].slot;\
         returnselect(FLUID_REFLECTION_NO_PROBE,entry&REFLECTION_PROBE_SLOT_MASK,\
         (entry&REFLECTION_PROBE_SLOT_RESIDENT)!=0u);}"
    );
    assert_eq!(
        squashed(wgsl_function(SLOTS_CPU, "resolve_probe_slot")),
        "fnresolve_probe_slot(map:&[ProbeSlotEntry],probe:u32)->u32{\
         matchmap.get(probeasusize){\
         Some(entry)ifentry.slot&PROBE_SLOT_RESIDENT!=0=>entry.slot&PROBE_SLOT_MASK,\
         _=>FLUID_REFLECTION_NO_PROBE,}}"
    );
}

// The world tap's placement is the CPU's: four slots a layer, row-major, the
// tile-local texel snapped to 1/256 and moved by the slot's whole-texel
// origin over the layer edge.
#[test]
fn the_wgsl_world_slot_placement_is_the_cpu_reference() {
    assert_eq!(
        wgsl_u32(wgsl_const_line(
            OVERLAY_WGSL,
            "GLOSSY_PROBE_SLOTS_PER_LAYER"
        )),
        WORLD_SLOTS_PER_LAYER
    );
    let snap = squashed(wgsl_const_line(OVERLAY_WGSL, "GLOSSY_PROBE_TAP_SNAP"));
    assert_eq!(
        snap,
        format!("constGLOSSY_PROBE_TAP_SNAP:f32={PROBE_TAP_SNAP:.1};")
    );
    assert_eq!(
        squashed(wgsl_function(OVERLAY_WGSL, "glossy_probe_slot_uv")),
        "fnglossy_probe_slot_uv(uv:vec2<f32>,edge:u32,slot:u32)->vec2<f32>{\
         letplace=slot%GLOSSY_PROBE_SLOTS_PER_LAYER;\
         letorigin=vec2<f32>(f32(place%2u),f32(place/2u))*f32(edge);\
         lettexel=floor(uv*f32(edge)*GLOSSY_PROBE_TAP_SNAP+vec2<f32>(0.5))\
         /GLOSSY_PROBE_TAP_SNAP;\
         return(texel+origin)/f32(2u*edge);}"
    );
    for (function, body) in [
        (
            "world_slot_position",
            "fnworld_slot_position(slot:u32)->[u32;2]{\
             letplace=slot%WORLD_SLOTS_PER_LAYER;[place%2,place/2]}",
        ),
        (
            "snapped_tile_texel",
            "fnsnapped_tile_texel(uv:Vec2,edge:u32)->Vec2{\
             (uv*edgeasf32*PROBE_TAP_SNAP+Vec2::splat(0.5)).floor()/PROBE_TAP_SNAP}",
        ),
        (
            "world_slot_uv",
            "fnworld_slot_uv(uv:Vec2,edge:u32,slot:u32)->Vec2{\
             letorigin=Vec2::from(world_slot_origin(slot,edge).map(|texel|texelasf32));\
             (snapped_tile_texel(uv,edge)+origin)/world_layer_edge(edge)asf32}",
        ),
    ] {
        assert_eq!(
            squashed(wgsl_function(PLACEMENT_CPU, function)),
            body,
            "CPU `{function}` drifted"
        );
    }
}

// Every probe reader composes the resolve and calls it once, in its vertex
// stage, on the face's level probe id from its binding stream; no fragment
// entry and no other function reads the map.
#[test]
fn every_probe_reader_resolves_its_faces_probe_in_its_vertex_stage_alone() {
    use super::fluid_surface::{composed_reflection_shader_source, composed_shader_source};
    let readers = [
        ("fluid", composed_shader_source(), "vs_main"),
        (
            "fluid reflection pass",
            composed_reflection_shader_source(),
            "vs_reflection",
        ),
        (
            "glossy overlay",
            super::glossy_overlay::GLOSSY_OVERLAY_SHADER_SOURCE,
            "vs_main",
        ),
        (
            "glossy floor march",
            super::glossy_floor::GLOSSY_FLOOR_MARCH_SHADER_SOURCE,
            "vs_main",
        ),
    ];
    for (reader, source, vertex) in readers {
        assert!(source.contains(SLOT_WGSL), "{reader} composes the resolve");
        let code = squashed(source);
        assert_eq!(
            code.matches("reflection_probe_slot(").count(),
            2,
            "{reader}: declared, and called once"
        );
        assert!(
            squashed(wgsl_function(source, vertex))
                .contains("out.probe=reflection_probe_slot(in.probe);"),
            "{reader}: its vertex stage resolves the bound id"
        );
        assert_eq!(
            code.matches("reflection_probe_slots").count(),
            5,
            "{reader}: declared, and read by the resolve and the install fade alone"
        );
        assert!(
            code.matches("reflection_probe_fade(").count() <= 2,
            "{reader}: the fade is declared, and called at most once"
        );
        let fade_calls = code.matches("reflection_probe_fade(in.probe,").count();
        let vertex_calls = squashed(wgsl_function(source, vertex))
            .matches("reflection_probe_fade(in.probe,")
            .count();
        assert_eq!(
            fade_calls, vertex_calls,
            "{reader}: only its vertex stage reads the fade"
        );
    }
}
