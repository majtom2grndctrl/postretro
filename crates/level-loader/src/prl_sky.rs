// The level's Sky section: read and checked, its images decoded one at a time as they are asked for.
// See: context/lib/resource_management.md §4.8 · build_pipeline.md §PRL section IDs

use std::collections::BTreeMap;

use postretro_level_format::SectionId;
use postretro_level_format::sky::{
    MAX_SKY_IMAGE_BYTES, SkyControl, SkyImage, SkyLayer, SkyRecord, SkySection, SkyTexture,
    StoredSkyImage, skip_tiles,
};
use postretro_level_format::surface_class::SurfaceClassSection;

use crate::PrlLoadError;
use crate::prl_container::PrlContainer;
use crate::prl_loader::{section_validation, section_validation_from_error};

/// Id 65, its image bytes still as stored; `None` for a level with no sky. A
/// sky texture in `classes` with no section, or one the section does not map,
/// refuses the level.
pub(crate) fn read_sky(
    container: &PrlContainer,
    classes: &SurfaceClassSection,
) -> Result<Option<SkySection>, PrlLoadError> {
    let Some(data) = container.read_section(SectionId::Sky as u32)? else {
        let worn = classes.sky_textures().count();
        if worn > 0 {
            return Err(section_validation(
                "Sky",
                format!("the level has {worn} sky texture(s) and no Sky section"),
            ));
        }
        return Ok(None);
    };
    let refused = |err| section_validation_from_error("Sky", err);
    let section = SkySection::from_bytes(data).map_err(refused)?;
    section.validate_against_level(classes).map_err(refused)?;
    log::info!(
        "[PRL] Sky: {} skies, {} controls, {} images",
        section.skies.len(),
        section.controls.len(),
        section.images.len()
    );
    Ok(Some(section))
}

/// A level's skies as they draw: every image a layer names was decoded and
/// handed over, by its place in the section's table.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedSkies {
    pub controls: Vec<SkyControl>,
    pub skies: Vec<SkyRecord>,
    /// Which sky each sky texture shows, in texture order.
    pub textures: Vec<SkyTexture>,
}

/// Decodes `section`'s images and gives each to `take` with its index, holding
/// no more than one. A damaged image costs the layers that name it, each with a
/// warning, as a missing one does in a build. The texels are gone once `take`
/// is done with them; drop the section after, and nothing of an image is left.
pub fn decode_skies(section: &SkySection, mut take: impl FnMut(u16, SkyImage)) -> DecodedSkies {
    let mut lost = BTreeMap::<u16, String>::new();
    let mut decoded_bytes = 0;
    for (index, stored) in (0..).zip(&section.images) {
        match decode_within(stored, decoded_bytes) {
            Ok(image) => {
                decoded_bytes += stored.decoded_bytes();
                take(index, image);
            }
            Err(reason) => {
                lost.insert(index, reason);
            }
        }
    }
    let mut skies = section.skies.clone();
    for sky in &mut skies {
        let layers = std::mem::take(&mut sky.layers);
        for (place, layer) in (1..).zip(layers) {
            match unusable(&layer, section, &lost) {
                None => sky.layers.push(layer),
                Some(reason) => log::warn!(
                    "[PRL] sky '{}', layer {place}: {reason}; the layer is dropped",
                    sky.name
                ),
            }
        }
    }
    DecodedSkies {
        controls: section.controls.clone(),
        skies,
        textures: section.textures.clone(),
    }
}

fn decode_within(stored: &StoredSkyImage, already: u64) -> Result<SkyImage, String> {
    let total = already + stored.decoded_bytes();
    if total > MAX_SKY_IMAGE_BYTES {
        return Err(format!(
            "it takes the level's sky images to {total} bytes, past {MAX_SKY_IMAGE_BYTES}"
        ));
    }
    stored.decode().map_err(|damage| damage.to_string())
}

/// Why `layer` cannot draw.
fn unusable(
    layer: &SkyLayer,
    section: &SkySection,
    lost: &BTreeMap<u16, String>,
) -> Option<String> {
    for (image, _) in layer.images() {
        if let Some(reason) = lost.get(&image) {
            return Some(format!("image {image} is damaged: {reason}"));
        }
    }
    let size = |image: u16| {
        let image = &section.images[usize::from(image)];
        [image.width, image.height].map(u32::from)
    };
    let [width, height] = size(layer.colour);
    for image in [layer.normal, layer.glow_image].into_iter().flatten() {
        let [w, h] = size(image);
        if [w, h] != [width, height] {
            return Some(format!(
                "image {image} is {w} by {h}, but the image it lies on is {width} by {height}"
            ));
        }
    }
    let tiles = skip_tiles(width, height);
    (layer.skip.len() != tiles).then(|| {
        format!(
            "its skip map holds {} tiles, but its image has {tiles}",
            layer.skip.len()
        )
    })
}

#[cfg(test)]
#[path = "prl_sky_tests.rs"]
mod tests;
