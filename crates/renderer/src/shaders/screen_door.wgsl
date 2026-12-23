// The 4×4 screen-door threshold every dithered draw keeps pixels by.
// See: context/lib/rendering_pipeline.md §8
//
// Binding-agnostic: appended after a consumer's own source.

// 4×4 ordered (Bayer) threshold of the scene-color pixel, centered in its
// sixteenth. CPU twin: `ghost_instance::screen_door_threshold`.
fn screen_door_threshold(pixel: vec2<u32>) -> f32 {
    let a = (pixel.x ^ pixel.y) & 3u;
    let b = pixel.y & 3u;
    let index = ((a & 1u) << 3u) | ((b & 1u) << 2u) | ((a >> 1u) << 1u) | (b >> 1u);
    return (f32(index) + 0.5) / 16.0;
}
