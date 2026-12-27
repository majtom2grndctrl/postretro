// Reading a sky's PNGs: exactly the texels painted, one image at a time.
// See: context/lib/resource_management.md §4.9, §9

use std::collections::BTreeSet;
use std::io::{self, Cursor};
use std::path::PathBuf;

use png::{ColorType, Decoder, Transformations};
use postretro_level_format::sky::{ORDER_LAST, ORDER_OUTSIDE, SkyImage, SkyImageFormat};

use crate::check::CheckedSky;

/// Beside `name.png`: its normals and its glow.
pub(crate) const NORMALS: &str = "_n";
pub(crate) const GLOW: &str = "_e";

/// Where a mod's sky PNGs are read from.
pub trait SkyImageFiles {
    /// The file `name.png` under the mod's `textures/`; `None` if there is
    /// none.
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
}

/// A mod's `textures/` directory on disk, as the compiler and a development
/// engine's preview both read it.
pub struct ModTextures(pub PathBuf);

impl SkyImageFiles for ModTextures {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(self.0.join(format!("{name}.png"))) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Every image file `skies` could read, there or not: what a cache of their
/// bake must follow.
pub fn image_files(skies: &[CheckedSky]) -> BTreeSet<String> {
    let layers = skies.iter().flat_map(|sky| &sky.layers);
    layers
        .map(|layer| &layer.descriptor)
        .flat_map(|layer| {
            let own = ["", NORMALS, GLOW].map(|beside| format!("{}{beside}", layer.image));
            let helpers = layer.glow.iter().chain(&layer.visible);
            let orders = helpers.flat_map(|helper| helper.orders().iter().cloned());
            own.into_iter().chain(layer.dither.clone()).chain(orders)
        })
        .collect()
}

fn reader(bytes: &[u8]) -> Result<png::Reader<Cursor<&[u8]>>, String> {
    let mut decoder = Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.read_info().map_err(|error| error.to_string())
}

/// A PNG's width and height, with none of its texels decoded.
pub(crate) fn png_size(bytes: &[u8]) -> Result<[u32; 2], String> {
    let info = reader(bytes)?;
    Ok([info.info().width, info.info().height])
}

/// A PNG's texels as a sky holds them. In an order map a clear texel is outside
/// the effect, and painted white is the last value inside it. The caller has
/// bounded its size.
pub fn decode_png(bytes: &[u8], format: SkyImageFormat) -> Result<SkyImage, String> {
    let mut reader = reader(bytes)?;
    let size = reader
        .output_buffer_size()
        .ok_or("its size overflows memory")?;
    let mut painted = vec![0; size];
    let frame = reader
        .next_frame(&mut painted)
        .map_err(|error| error.to_string())?;
    reader.finish().map_err(|error| error.to_string())?;
    painted.truncate(frame.buffer_size());
    Ok(SkyImage {
        format,
        width: frame.width,
        height: frame.height,
        bytes: texels(painted, frame.color_type, format)?,
    })
}

fn texels(painted: Vec<u8>, colour: ColorType, format: SkyImageFormat) -> Result<Vec<u8>, String> {
    // An image already in its own shape passes untouched.
    if (colour, format) == (ColorType::Rgba, SkyImageFormat::Colour) {
        return Ok(painted);
    }
    let rgba: Box<dyn Iterator<Item = [u8; 4]>> = match colour {
        ColorType::Rgba => Box::new(painted.as_chunks().0.iter().copied()),
        ColorType::Rgb => {
            let opaque = |&[red, green, blue]: &[u8; 3]| [red, green, blue, u8::MAX];
            Box::new(painted.as_chunks().0.iter().map(opaque))
        }
        ColorType::GrayscaleAlpha => {
            let grey = |&[shade, alpha]: &[u8; 2]| [shade, shade, shade, alpha];
            Box::new(painted.as_chunks().0.iter().map(grey))
        }
        ColorType::Grayscale => {
            Box::new(painted.iter().map(|&shade| [shade, shade, shade, u8::MAX]))
        }
        ColorType::Indexed => return Err("its palette was not expanded".to_owned()),
    };
    Ok(match format {
        SkyImageFormat::Colour => rgba.flatten().collect(),
        SkyImageFormat::Normal => rgba.flat_map(|[x, y, ..]| [x, y]).collect(),
        SkyImageFormat::Order => rgba.map(order).collect(),
    })
}

/// A grey texel is its own shade; a tinted one, its luma.
fn order([red, green, blue, alpha]: [u8; 4]) -> u8 {
    if alpha == 0 {
        return ORDER_OUTSIDE;
    }
    let luma = 2126 * u32::from(red) + 7152 * u32::from(green) + 722 * u32::from(blue);
    ((luma / 10_000) as u8).min(ORDER_LAST)
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
