// Class pass: which map textures are see-through, by their own diffuse alpha
// and the mod's `materials.toml`, before the tree is built; and the brushes
// that wear one.
// See: context/lib/build_pipeline.md §Compiler pipeline · resource_management.md §4.8, §4.9

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use postretro_level_format::surface_class::{
    SeeThroughRules, SurfaceClass, SurfaceClassSection, SurfaceRule, TextureSurface,
};

use crate::cache::StageCache;
use crate::diffuse_alpha::DiffuseAlphas;
use crate::map_data::{BrushVolume, MapData, MapKinematicMover};
use crate::materials_toml::{AuthoredRule, AuthoredSurface, MaterialEntry, MaterialsToml};
use crate::mover_light_gate::mover_labels;
use crate::texture_mips::{TextureIndex, normalize_map_texture_name};

/// The class and rules of every texture on a static or mover brush side, by
/// normalized name: every spelling of one texture shares one entry. The
/// default holds none, so every texture is opaque.
#[derive(Default)]
pub(crate) struct SurfaceClasses {
    /// The see-through textures alone, in name order; any other name is opaque.
    see_through: BTreeMap<String, SeeThroughTexture>,
    /// The sky each texture names, by the same names. None of these is
    /// see-through, whatever its alpha.
    skies: BTreeMap<String, SkyChoice>,
}

/// The sky a texture's `materials.toml` table names.
pub(crate) struct SkyChoice {
    pub(crate) sky: String,
    /// The file, line and table that name it, as a warning opens.
    pub(crate) place: String,
}

/// One see-through texture, as the Build Summary reports it.
struct SeeThroughTexture {
    surface: TextureSurface,
    source: ClassSource,
    wearers: Wearers,
}

/// What made a texture see-through.
#[derive(Clone, Copy)]
enum ClassSource {
    Alpha,
    MaterialsToml,
}

/// How many brushes wear a texture on some side.
#[derive(Clone, Copy, Default)]
struct Wearers {
    static_brushes: usize,
    mover_brushes: usize,
}

impl SurfaceClasses {
    /// Class each texture on `map_data`'s brush sides. It judges no texture
    /// file: a diffuse that is missing or does not decode reads opaque in
    /// silence, and the material stage says what it says about it.
    ///
    /// Only the alpha facts go through `cache`. Class and rules resolve on
    /// every build, so an edit to `materials.toml` needs no invalidation and a
    /// warm build repeats each warning.
    pub(crate) fn of_map(
        map_data: &MapData,
        textures: &TextureIndex,
        materials: &MaterialsToml,
        cache: Option<&StageCache>,
    ) -> Self {
        let mut alphas = DiffuseAlphas::new(cache);
        let mut see_through = BTreeMap::new();
        let mut skies = BTreeMap::new();
        for (name, wearers) in worn_textures(map_data) {
            // Before its alpha is read: a sky texture with holes is no cutout.
            if let Some(choice) = sky_choice(&name, materials) {
                skies.insert(name, choice);
                continue;
            }
            if let Some((surface, source)) = classify(&name, textures, materials, &mut alphas) {
                see_through.insert(
                    name,
                    SeeThroughTexture {
                        surface,
                        source,
                        wearers,
                    },
                );
            }
        }
        alphas.log_cache_use();
        Self { see_through, skies }
    }

    /// Classes naming each texture of `see_through` at its default rules.
    #[cfg(test)]
    pub(crate) fn for_test(see_through: &[(&str, SurfaceClass)]) -> Self {
        let see_through = see_through
            .iter()
            .map(|&(name, class)| {
                let texture = SeeThroughTexture {
                    surface: TextureSurface::with_default_rules(class),
                    source: ClassSource::MaterialsToml,
                    wearers: Wearers::default(),
                };
                (normalize_map_texture_name(name), texture)
            })
            .collect();
        Self {
            see_through,
            ..Self::default()
        }
    }

    /// Every worn texture that names a sky, by normalized name, whether or not
    /// the mod has that sky.
    pub(crate) fn skies(&self) -> &BTreeMap<String, SkyChoice> {
        &self.skies
    }

    /// The surface of the texture a map spells `name`. One that names a sky
    /// reads opaque here: whether that sky bakes is settled later.
    pub(crate) fn surface(&self, name: &str) -> TextureSurface {
        self.see_through
            .get(&normalize_map_texture_name(name))
            .map(|texture| texture.surface)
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

    /// The brushes of `brushes` that are not see-through, in order.
    pub(crate) fn opaque_brushes<'a>(
        &self,
        brushes: &'a [BrushVolume],
    ) -> impl Iterator<Item = &'a BrushVolume> {
        brushes
            .iter()
            .zip(self.see_through_brushes(brushes))
            .filter_map(|(brush, see_through)| (!see_through).then_some(brush))
    }

    /// `movers` as light meets them: every mover, in order, without its
    /// see-through brushes. Whatever treats a mover as an occluder or a seal
    /// reads this list, and one mover may hold no brush in it. Borrowed when
    /// no mover brush is see-through.
    pub(crate) fn light_blocking_movers<'a>(
        &self,
        movers: &'a [MapKinematicMover],
    ) -> Cow<'a, [MapKinematicMover]> {
        if movers.iter().all(|mover| {
            self.opaque_brushes(&mover.brush_volumes).count() == mover.brush_volumes.len()
        }) {
            return Cow::Borrowed(movers);
        }
        let mut blocking = movers.to_vec();
        for (kept, mover) in blocking.iter_mut().zip(movers) {
            kept.brush_volumes = self.opaque_brushes(&mover.brush_volumes).cloned().collect();
        }
        Cow::Owned(blocking)
    }

    /// The first see-through texture `brush` wears, by normalized name: what
    /// a report calls the reason the brush seals nothing. `None` for an opaque
    /// brush.
    pub(crate) fn see_through_texture(&self, brush: &BrushVolume) -> Option<String> {
        brush
            .sides
            .iter()
            .map(|side| normalize_map_texture_name(&side.texture))
            .find(|name| self.see_through.contains_key(name))
    }

    /// Warn once of each of `brushes` that wears a sky texture and a
    /// see-through one: it seals nothing, so its sky side lets in no sunlight.
    /// `labels` names the brushes.
    pub(crate) fn warn_see_through_skies(&self, brushes: &[BrushVolume], labels: &[String]) {
        if self.skies.is_empty() {
            return;
        }
        for (brush, label) in brushes.iter().zip(labels) {
            let Some(clear) = self.see_through_texture(brush) else {
                continue;
            };
            let mut worn = brush.sides.iter();
            let sky = worn.find_map(|side| {
                let name = normalize_map_texture_name(&side.texture);
                self.skies.contains_key(&name).then_some(name)
            });
            if let Some(sky) = sky {
                log::warn!(
                    "[prl-build] {label} wears the sky texture '{sky}' and the see-through \
                     texture '{clear}', so it seals nothing and no sunlight enters through its \
                     sky side. Split it into two brushes"
                );
            }
        }
    }

    /// Warn once of each mover that wears a sky texture: a mover shows no sky.
    pub(crate) fn warn_sky_movers(&self, movers: &[MapKinematicMover]) {
        for (mover, label) in movers.iter().zip(mover_labels(movers)) {
            let worn: BTreeSet<String> = mover
                .brush_volumes
                .iter()
                .flat_map(|brush| &brush.sides)
                .map(|side| normalize_map_texture_name(&side.texture))
                .filter(|name| self.skies.contains_key(name))
                .map(|name| format!("'{name}'"))
                .collect();
            if worn.is_empty() {
                continue;
            }
            let worn = Vec::from_iter(worn).join(", ");
            log::warn!(
                "[prl-build] {label} wears sky texture(s) {worn}, but a mover cannot show a \
                 sky: it draws each texture's own PNG as an opaque wall"
            );
        }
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

    /// The Build Summary's block: each see-through texture, in name order.
    pub(crate) fn lines(&self) -> Vec<String> {
        if self.see_through.is_empty() {
            return vec!["See-through textures: none".to_string()];
        }
        let mut lines = vec![format!(
            "See-through textures: {} texture(s)",
            self.see_through.len()
        )];
        lines.extend(self.see_through.iter().map(|(name, texture)| {
            let class = match texture.surface.class() {
                SurfaceClass::Opaque => "opaque",
                SurfaceClass::Cutout => "cutout",
                SurfaceClass::Translucent => "translucent",
                SurfaceClass::Sky => "sky",
            };
            let source = match texture.source {
                ClassSource::Alpha => "alpha holes",
                ClassSource::MaterialsToml => "materials.toml",
            };
            format!(
                "  {name}: {class}, from {source}; shots {}, sight {}; {} static brush(es), \
                 {} mover brush(es)",
                rule_word(texture.surface.shots()),
                rule_word(texture.surface.sight()),
                texture.wearers.static_brushes,
                texture.wearers.mover_brushes,
            )
        }));
        lines
    }
}

fn rule_word(rule: SurfaceRule) -> &'static str {
    match rule {
        SurfaceRule::Pass => "pass",
        SurfaceRule::Stop => "stop",
    }
}

/// Every texture on a static or mover brush side, by normalized name, with the
/// brushes that wear it. A texture on fluids alone is not here.
fn worn_textures(map_data: &MapData) -> BTreeMap<String, Wearers> {
    let statics = map_data.brush_volumes.iter().map(|brush| (brush, false));
    let movers = map_data
        .kinematic_movers
        .iter()
        .flat_map(|mover| &mover.brush_volumes)
        .map(|brush| (brush, true));
    let brushes: Vec<(&BrushVolume, bool)> = statics.chain(movers).collect();
    // Few spellings on many sides: normalize each once.
    let mut spellings: HashMap<&str, String> = HashMap::new();
    for side in brushes.iter().flat_map(|(brush, _)| &brush.sides) {
        spellings
            .entry(&side.texture)
            .or_insert_with(|| normalize_map_texture_name(&side.texture));
    }
    let mut worn: BTreeMap<String, Wearers> = BTreeMap::new();
    for (brush, on_mover) in brushes {
        let names: BTreeSet<&String> = brush
            .sides
            .iter()
            .map(|side| &spellings[side.texture.as_str()])
            .collect();
        for name in names {
            if !worn.contains_key(name) {
                worn.insert(name.clone(), Wearers::default());
            }
            let wearers = worn.get_mut(name).expect("inserted above");
            if on_mover {
                wearers.mover_brushes += 1;
            } else {
                wearers.static_brushes += 1;
            }
        }
    }
    worn
}

/// The sky `materials` gives the texture normalized `name`, warning once if its
/// table also sets a key that a sky overrules.
fn sky_choice(name: &str, materials: &MaterialsToml) -> Option<SkyChoice> {
    let entry = materials.entry(name)?;
    let sky = entry.sky.as_ref()?;
    let place = format!(
        "{}:{}: [\"{}\"]",
        materials.path().display(),
        sky.line,
        entry.key
    );
    let overruled: Vec<&str> = [
        ("surface", entry.surface.is_some()),
        ("shots", entry.shots.is_some()),
        ("sight", entry.sight.is_some()),
    ]
    .into_iter()
    .filter_map(|(key, set)| set.then_some(key))
    .collect();
    if !overruled.is_empty() {
        log::warn!(
            "[prl-build] {place} sky wins over {}, which it ignores: a sky face is a wall that \
             stops movement, shots and sight. Remove one or the other",
            overruled.join(", ")
        );
    }
    Some(SkyChoice {
        sky: sky.name.clone(),
        place,
    })
}

/// The surface of the texture normalized `name`, and what set its class;
/// `None` for an opaque one.
fn classify(
    name: &str,
    textures: &TextureIndex,
    materials: &MaterialsToml,
    alphas: &mut DiffuseAlphas<'_>,
) -> Option<(TextureSurface, ClassSource)> {
    let alpha = alphas.read(&textures.diffuse(name)?)?;
    let entry = materials.entry(name);
    let (class, source) = match entry.and_then(|entry| entry.surface) {
        Some(AuthoredSurface::Translucent) => {
            (SurfaceClass::Translucent, ClassSource::MaterialsToml)
        }
        Some(AuthoredSurface::Opaque) => (SurfaceClass::Opaque, ClassSource::MaterialsToml),
        None if alpha.has_hole() => (SurfaceClass::Cutout, ClassSource::Alpha),
        None => {
            if alpha.is_partial() {
                log::warn!(
                    "[prl-build] texture '{name}' is partly clear (lowest alpha {} of 255) but \
                     has no hole, so it compiles opaque. Set surface = \"translucent\" for it in \
                     {} to blend it, or surface = \"opaque\" to keep it solid",
                    alpha.0,
                    materials.path().display()
                );
            }
            (SurfaceClass::Opaque, ClassSource::Alpha)
        }
    };
    let with_rules: fn(SeeThroughRules) -> TextureSurface = match class {
        SurfaceClass::Opaque | SurfaceClass::Sky => {
            if let Some(entry) = entry {
                warn_ignored_rules(entry, materials);
            }
            return None;
        }
        SurfaceClass::Cutout => TextureSurface::Cutout,
        SurfaceClass::Translucent => TextureSurface::Translucent,
    };
    let defaults = TextureSurface::with_default_rules(class);
    let authored = |rule: fn(&MaterialEntry) -> Option<AuthoredRule>, default| {
        entry.and_then(rule).map_or(default, |rule| rule.rule)
    };
    let rules = SeeThroughRules {
        shots: authored(|entry| entry.shots, defaults.shots()),
        sight: authored(|entry| entry.sight, defaults.sight()),
    };
    Some((with_rules(rules), source))
}

/// Warn of each rule `entry` sets on a texture that compiled opaque.
fn warn_ignored_rules(entry: &MaterialEntry, materials: &MaterialsToml) {
    for (key, rule) in [("shots", entry.shots), ("sight", entry.sight)] {
        let Some(rule) = rule else { continue };
        log::warn!(
            "[prl-build] {}:{}: [\"{}\"] {key} is ignored: the texture is opaque, and an opaque \
             texture always stops shots and sight. Remove the key, or make the texture \
             see-through with surface = \"translucent\" or alpha holes",
            materials.path().display(),
            rule.line,
            entry.key,
        );
    }
}

#[cfg(test)]
#[path = "surface_classes_tests.rs"]
mod tests;
