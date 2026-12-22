// Class pass: which map textures are see-through, by their own diffuse alpha,
// before the tree is built; and the brushes that wear one.
// See: context/lib/build_pipeline.md §Compiler pipeline · resource_management.md §4.8

use std::collections::{HashMap, HashSet};
use std::path::Path;

use postretro_level_format::surface_class::{SurfaceClass, SurfaceClassSection, TextureSurface};

use crate::map_data::{BrushVolume, MapData};
use crate::texture_mips::{TextureIndex, normalize_map_texture_name};

/// The largest 8-bit alpha that is a hole: under one half, the pre-pass's cut.
const HOLE_ALPHA_MAX: u8 = 127;

/// The class and rules of every texture on a static or mover brush side, by
/// normalized name: every spelling of one texture shares one entry.
pub(crate) struct SurfaceClasses {
    /// The see-through textures alone; any other name is opaque.
    see_through: HashMap<String, TextureSurface>,
}

impl SurfaceClasses {
    /// Class each texture on `map_data`'s brush sides. It judges no texture
    /// file: a diffuse that is missing or does not decode reads opaque, and
    /// the material stage says what it says about it today.
    pub(crate) fn of_map(map_data: &MapData, textures: &TextureIndex) -> Self {
        let brushes = map_data.brush_volumes.iter().chain(
            map_data
                .kinematic_movers
                .iter()
                .flat_map(|mover| &mover.brush_volumes),
        );
        let spellings: HashSet<&str> = brushes
            .flat_map(|brush| &brush.sides)
            .map(|side| side.texture.as_str())
            .collect();
        let names: HashSet<String> = spellings
            .into_iter()
            .map(normalize_map_texture_name)
            .collect();
        let see_through = names
            .into_iter()
            .filter_map(|name| {
                let surface = classify(&name, textures);
                surface.is_see_through().then_some((name, surface))
            })
            .collect();
        Self { see_through }
    }

    /// The surface of the texture a map spells `name`.
    pub(crate) fn surface(&self, name: &str) -> TextureSurface {
        self.see_through
            .get(&normalize_map_texture_name(name))
            .copied()
            .unwrap_or_default()
    }

    /// One flag per brush of `brushes`: true when any of its sides wears a
    /// see-through texture.
    pub(crate) fn see_through_brushes(&self, brushes: &[BrushVolume]) -> Vec<bool> {
        if self.see_through.is_empty() {
            return vec![false; brushes.len()];
        }
        let mut by_spelling: HashMap<&str, bool> = HashMap::new();
        brushes
            .iter()
            .map(|brush| {
                brush.sides.iter().any(|side| {
                    *by_spelling
                        .entry(&side.texture)
                        .or_insert_with(|| self.surface(&side.texture).is_see_through())
                })
            })
            .collect()
    }

    /// The class table over `texture_names`, in their order.
    pub(crate) fn section(&self, texture_names: &[String]) -> SurfaceClassSection {
        SurfaceClassSection {
            textures: texture_names
                .iter()
                .map(|name| self.surface(name))
                .collect(),
        }
    }
}

/// The surface of the texture normalized `name`.
fn classify(name: &str, textures: &TextureIndex) -> TextureSurface {
    let has_hole = textures
        .diffuse(name)
        .and_then(|path| diffuse_has_hole(&path))
        .unwrap_or(false);
    TextureSurface::with_default_rules(if has_hole {
        SurfaceClass::Cutout
    } else {
        SurfaceClass::Opaque
    })
}

/// Whether any texel of the image at `path` is a hole; `None` when it does not
/// read or decode. Alpha is taken at 8 bits, as the material bake stores it.
fn diffuse_has_hole(path: &Path) -> Option<bool> {
    let image = image::load_from_memory(&std::fs::read(path).ok()?).ok()?;
    if !image.color().has_alpha() {
        return Some(false);
    }
    Some(
        image
            .to_rgba8()
            .pixels()
            .any(|pixel| pixel.0[3] <= HOLE_ALPHA_MAX),
    )
}

#[cfg(test)]
#[path = "surface_classes_tests.rs"]
mod tests;
