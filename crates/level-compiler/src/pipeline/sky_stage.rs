// Which drawn faces show a sky, and the Sky section they get.
// See: context/lib/build_pipeline.md §Compiler pipeline · resource_management.md §4.9

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sky::{SkySection, SkyTexture};
use postretro_level_format::surface_class::{SurfaceClassSection, TextureSurface};
use postretro_sky::place::reach_warnings;
use postretro_sky::{Assembled, SkyDocument, SkyFigures, SkyImageFiles};

use crate::cache::StageCache;
use crate::geometry::GeometryResult;
use crate::map_data::{LightType, MapLight, ShadowType};
use crate::mod_skies::mod_skies;
use crate::ray_traversal::flag_sky_faces;
use crate::reporter::{Timings, WallSpan};
use crate::sky_bake::{ModTextures, bake_skies};
use crate::surface_classes::SurfaceClasses;
use crate::texture_mips::normalize_map_texture_name;
use crate::{Args, content_root_for_map, resolve_texture_root};

/// Reading, checking and baking the skies a map's faces wear. Listed only when
/// a drawn face wears a texture that names one.
pub(super) const SKIES_ROW: &str = "Skies";

/// The level's skies, before TextureNames is complete.
#[derive(Default)]
pub(super) struct LevelSkies {
    /// Its texture map is empty until [`Self::settle`].
    section: SkySection,
    /// The section's sky for each texture that shows one, by normalized name.
    shown: BTreeMap<String, u16>,
    lines: Vec<String>,
}

/// The faces that show one sky.
#[derive(Default)]
struct Wearers {
    faces: usize,
    corners: Vec<[f32; 3]>,
}

pub(super) fn run_sky_stage(
    args: &Args,
    geometry: &GeometryResult,
    classes: &SurfaceClasses,
    cache: Option<&StageCache>,
    timings: &mut Timings,
) -> LevelSkies {
    let started = Instant::now();
    let worn = drawn_textures(geometry, classes);
    if worn.is_empty() {
        return LevelSkies::default();
    }
    let skies = LevelSkies::bake(
        geometry,
        classes,
        &worn,
        mod_skies(&content_root_for_map(&args.input)).as_ref(),
        &ModTextures(resolve_texture_root(&args.input)),
        args.section_codec,
        cache,
    );
    timings.row(SKIES_ROW, WallSpan::since(started));
    skies
}

/// The normalized names of the textures that name a sky and that a static face
/// draws. One on movers or buried faces alone is not here.
fn drawn_textures(geometry: &GeometryResult, classes: &SurfaceClasses) -> BTreeSet<String> {
    if classes.skies().is_empty() {
        return BTreeSet::new();
    }
    let drawn: BTreeSet<u32> = geometry
        .geometry
        .faces
        .iter()
        .map(|f| f.texture_index)
        .collect();
    drawn
        .into_iter()
        .filter_map(|texture| sky_texture(geometry, classes, texture))
        .collect()
}

fn sky_texture(
    geometry: &GeometryResult,
    classes: &SurfaceClasses,
    texture: u32,
) -> Option<String> {
    let name = geometry.texture_names.names.get(texture as usize)?;
    let name = normalize_map_texture_name(name);
    classes.skies().contains_key(&name).then_some(name)
}

impl LevelSkies {
    #[allow(clippy::too_many_arguments)]
    fn bake(
        geometry: &GeometryResult,
        classes: &SurfaceClasses,
        worn: &BTreeSet<String>,
        document: Option<&SkyDocument>,
        files: &dyn SkyImageFiles,
        codec: BlockCodec,
        cache: Option<&StageCache>,
    ) -> Self {
        let choices: Vec<_> = worn
            .iter()
            .map(|name| (name, &classes.skies()[name]))
            .collect();
        for (_, choice) in &choices {
            if !document.is_some_and(|document| document.lists(&choice.sky)) {
                log::warn!(
                    "[prl-build] {} sky = \"{}\" names no sky the mod lists; the texture draws \
                     its own PNG as a wall",
                    choice.place,
                    choice.sky
                );
            }
        }
        let wanted: BTreeSet<&str> = choices.iter().map(|(_, choice)| &*choice.sky).collect();
        let (checked, warnings) = document.map_or_else(Default::default, |document| {
            document.check(|name| wanted.contains(name))
        });
        for warning in warnings {
            log::warn!("[prl-build] {warning}");
        }
        let Assembled {
            mut section,
            skies: said,
            warnings,
        } = if checked.is_empty() {
            Assembled::default()
        } else {
            bake_skies(&checked, files, codec, cache)
        };
        for warning in warnings {
            log::warn!("[prl-build] {warning}");
        }

        let place = |sky: &str| section.skies.iter().position(|held| held.name == sky);
        let shown: BTreeMap<String, u16> = choices
            .iter()
            .filter_map(|(name, choice)| Some(((*name).clone(), place(&choice.sky)? as u16)))
            .collect();
        let wearers = wearers(geometry, &shown, section.skies.len());
        let mut lines = Vec::new();
        if !section.skies.is_empty() {
            let stored: usize = section.images.iter().map(|image| image.stored.len()).sum();
            lines.push(format!(
                "Skies: {} sky(s), {} image(s) of {stored} stored bytes",
                section.skies.len(),
                section.images.len()
            ));
        }
        for (at, (said, wearers)) in said.iter().zip(&wearers).enumerate() {
            section.skies[at].anchor = middle(&wearers.corners);
            let sky = &section.skies[at];
            for warning in reach_warnings(sky, &said.layers, &wearers.corners) {
                log::warn!("[prl-build] {warning}");
            }
            lines.push(format!(
                "  {}: {}; {} layer(s) dropped; {} face(s)",
                sky.name,
                SkyFigures::of(&section, at),
                said.dropped_layers,
                wearers.faces
            ));
        }
        Self {
            section,
            shown,
            lines,
        }
    }

    /// Marks in `classes`, which follows `texture_names`, every texture that
    /// shows a sky, and gives back the section that maps them to theirs; `None`
    /// when no face shows one.
    pub(super) fn settle(
        &mut self,
        texture_names: &[String],
        classes: &mut SurfaceClassSection,
    ) -> Option<&SkySection> {
        if self.shown.is_empty() {
            return None;
        }
        let shown = |name| self.shown.get(&normalize_map_texture_name(name)).copied();
        self.section.textures = (0..)
            .zip(texture_names)
            .filter_map(|(texture, name)| Some((texture, shown(name)?)))
            .map(|(texture, sky)| SkyTexture { texture, sky })
            .collect();
        for texture in &self.section.textures {
            classes.textures[texture.texture as usize] = TextureSurface::Sky;
        }
        Some(&self.section)
    }

    /// Flags in `geometry` the faces that show a sky, so every bake after this
    /// lets the sun in by them, and warns of each sun that stays out. `labels`
    /// names `lights`.
    pub(super) fn flag_faces(
        &self,
        geometry: &mut GeometryResult,
        lights: &[MapLight],
        labels: &[String],
    ) {
        if self.shown.is_empty() {
            return;
        }
        flag_sky_faces(geometry, |name| {
            self.shown.contains_key(&normalize_map_texture_name(name))
        });
        if geometry.sky.is_empty() {
            return;
        }
        for (light, label) in lights.iter().zip(labels) {
            if light.light_type == LightType::Directional
                && light.shadow_type == ShadowType::Sdf
                && !light.is_dynamic
            {
                log::warn!(
                    "[prl-build] {label} has _shadow_type sdf, so its shadows trace in play, \
                     where a sky face is a wall: no sunlight enters through the level's sky. \
                     Remove _shadow_type to let it in"
                );
            }
        }
    }

    /// The Build Summary's block: nothing for a level with no sky.
    pub(super) fn lines(&self) -> &[String] {
        &self.lines
    }
}

/// The faces of each of `skies` skies, `shown` naming each texture's.
fn wearers(geometry: &GeometryResult, shown: &BTreeMap<String, u16>, skies: usize) -> Vec<Wearers> {
    let mut wearers: Vec<Wearers> = std::iter::repeat_with(Wearers::default)
        .take(skies)
        .collect();
    let names = geometry.texture_names.names.iter();
    let of_texture: Vec<Option<u16>> = names
        .map(|name| shown.get(&normalize_map_texture_name(name)).copied())
        .collect();
    let section = &geometry.geometry;
    for (face, range) in section.faces.iter().zip(&geometry.face_index_ranges) {
        let sky = of_texture
            .get(face.texture_index as usize)
            .copied()
            .flatten();
        let Some(sky) = sky else { continue };
        let wearer = &mut wearers[usize::from(sky)];
        wearer.faces += 1;
        let first = range.index_offset as usize;
        let indices = &section.indices[first..first + range.index_count as usize];
        let corner = |&index: &u32| section.vertices[index as usize].position;
        wearer.corners.extend(indices.iter().map(corner));
    }
    wearers
}

/// The centre of the bounds of `corners`.
fn middle(corners: &[[f32; 3]]) -> [f32; 3] {
    [0, 1, 2].map(|axis| {
        let along = corners.iter().map(|corner| corner[axis]);
        let low = along.clone().fold(f32::INFINITY, f32::min);
        let high = along.fold(f32::NEG_INFINITY, f32::max);
        low * 0.5 + high * 0.5
    })
}

#[cfg(test)]
#[path = "sky_stage_tests.rs"]
mod tests;
