// Near-camera dissolve: a world mesh breaks up through the screen door before
// the near plane can cut it open and show its inside.
// See: context/lib/rendering_pipeline.md §9 (Near-camera dissolve)
//
// Binding-agnostic: appended with `screen_door.wgsl` after the consumer's own
// source. CPU twin: `postretro_render_cpu::near_dissolve`; a test pins the
// constants and the body.

// View depths, metres: gone at the first, whole from the second.
const NEAR_DISSOLVE_GONE: f32 = 0.11;
const NEAR_DISSOLVE_WHOLE: f32 = 0.2;

fn near_dissolve_keep_share(view_depth: f32) -> f32 {
    return clamp(
        (view_depth - NEAR_DISSOLVE_GONE) / (NEAR_DISSOLVE_WHOLE - NEAR_DISSOLVE_GONE),
        0.0,
        1.0,
    );
}

fn near_dissolve_cuts(pixel: vec2<u32>, view_depth: f32) -> bool {
    return near_dissolve_keep_share(view_depth) <= screen_door_threshold(pixel);
}
