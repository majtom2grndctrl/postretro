// The registered font families: which file draws a requested weight and style,
// and the warning when the request has no exact match.
// See: context/lib/ui.md §5

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use cosmic_text::fontdb;
use postretro_scripting_core::ui::descriptor::{FontStyle, FontWeight};

/// Who supplied a registered family. A mod's files replace the engine's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FontSource {
    Engine,
    Mod,
}

/// One registered font file.
#[derive(Debug)]
pub(super) struct Face {
    /// The only name this face carries in the font database, and no other face
    /// shares it. Asking for it leaves the text stack one candidate, so neither
    /// a host copy of the family nor a sibling file can answer instead.
    pub(super) alias: String,
    /// The weights this face draws. One weight, unless a plain path names a
    /// variable file.
    pub(super) weights: RangeInclusive<FontWeight>,
    pub(super) id: fontdb::ID,
}

impl Face {
    fn nearest_weight(&self, wanted: FontWeight) -> FontWeight {
        wanted.clamp(*self.weights.start(), *self.weights.end())
    }
}

/// A family's files, already in the font database. `normal` is never empty.
#[derive(Debug)]
pub(super) struct FamilyFaces {
    pub(super) normal: Vec<Face>,
    pub(super) italic: Vec<Face>,
}

#[derive(Debug)]
struct Family {
    source: FontSource,
    faces: FamilyFaces,
    /// Requests already warned about since the last theme install.
    warned: HashSet<(FontWeight, FontStyle)>,
}

#[derive(Debug, Default)]
pub(super) struct FaceTable {
    families: HashMap<String, Family>,
}

impl FaceTable {
    pub(super) fn contains(&self, family: &str) -> bool {
        self.families.contains_key(family)
    }

    /// Install a family, and return the face ids it leaves unused: those of an
    /// earlier registration from the same source. An engine family a mod
    /// replaces keeps its faces, which still supply characters others lack.
    pub(super) fn insert(
        &mut self,
        family: &str,
        source: FontSource,
        faces: FamilyFaces,
    ) -> Vec<fontdb::ID> {
        let replaced = self.families.insert(
            family.to_string(),
            Family {
                source,
                faces,
                warned: HashSet::new(),
            },
        );
        match replaced {
            Some(old) if old.source == source => old
                .faces
                .normal
                .iter()
                .chain(&old.faces.italic)
                .map(|face| face.id)
                .collect(),
            _ => Vec::new(),
        }
    }

    pub(super) fn rearm_warnings(&mut self) {
        for family in self.families.values_mut() {
            family.warned.clear();
        }
    }

    /// The alias and weight that draw `family` at this weight and style. `None`
    /// for a family nobody registered. Style decides first, then the nearest
    /// weight, a tie going to the heavier.
    pub(super) fn pick(
        &mut self,
        family: &str,
        weight: FontWeight,
        style: FontStyle,
    ) -> Option<(&str, FontWeight)> {
        let entry = self.families.get_mut(family)?;
        let faces = &entry.faces;
        let (side, drawn_style) = match style {
            FontStyle::Italic if !faces.italic.is_empty() => (&faces.italic, FontStyle::Italic),
            FontStyle::Italic | FontStyle::Normal => (&faces.normal, FontStyle::Normal),
        };
        let (face, drawn_weight) = side
            .iter()
            .map(|face| (face, face.nearest_weight(weight)))
            .min_by_key(|(_, near)| (near.get().abs_diff(weight.get()), Reverse(*near)))?;

        let exact = drawn_weight == weight && drawn_style == style;
        if !exact && entry.warned.insert((weight, style)) {
            let slanted = if drawn_style == style {
                ""
            } else {
                ", slanted"
            };
            log::warn!(
                "[UI] font '{family}' has no {} {} file; drawing {} {}{slanted} instead",
                style.as_str(),
                weight.get(),
                drawn_style.as_str(),
                drawn_weight.get(),
            );
        }
        Some((&face.alias, drawn_weight))
    }
}
