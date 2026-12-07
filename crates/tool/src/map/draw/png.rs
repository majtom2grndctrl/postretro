//! A drawing as PNG bytes: the rasterized canvas, 8-bit RGB, encoded with
//! the workspace `png` crate at fixed settings so reruns match byte for
//! byte.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::Drawing;
use super::raster::Canvas;

pub(crate) fn encode(drawing: &Drawing) -> Result<Vec<u8>, String> {
    let canvas = Canvas::of(drawing);
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, drawing.width, drawing.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    // Encoder settings are fixed so reruns give the same bytes. A `png` crate
    // upgrade may change the bytes (and the render golden); that is expected,
    // not a bug.
    encoder.set_compression(png::Compression::Balanced);
    let mut writer = encoder
        .write_header()
        .map_err(|error| format!("PNG encoding failed: {error}"))?;
    writer
        .write_image_data(&canvas.pixels)
        .map_err(|error| format!("PNG encoding failed: {error}"))?;
    writer
        .finish()
        .map_err(|error| format!("PNG encoding failed: {error}"))?;
    Ok(bytes)
}
