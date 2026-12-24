//! The alignment a new face takes, field by field: scale from the map's own
//! faces of its texture, else the project's face defaults, else
//! TrenchBroom's built-ins; offset and rotation from the project, else
//! built in. Each field records its source, for the report.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::{OnceCell, Ref, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use super::uv::{self, Attributes};
use crate::manifest::FaceDefaults;
use crate::map::document::Document;
use crate::map::style;
use crate::project::Project;

/// TrenchBroom's `BrushFaceAttributes` defaults: offset 0, rotation 0,
/// scale 1.
pub(crate) const BUILT_IN: Attributes = Attributes {
    offset: [0.0; 2],
    rotation: 0.0,
    scale: [1.0; 2],
};

/// A project's `[trenchbroom.face_defaults]` and the manifest that holds
/// them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProjectDefaults {
    pub(crate) manifest: PathBuf,
    pub(crate) defaults: FaceDefaults,
}

impl ProjectDefaults {
    /// The defaults of the project above `map`; `None` outside any project.
    /// A manifest found that the shared reader refuses is the reader's
    /// message.
    pub(crate) fn above(map: &Path) -> Result<Option<Self>, String> {
        Ok(Project::above(map)?.map(|project| Self {
            manifest: project.manifest_path().to_path_buf(),
            defaults: project.manifest().trenchbroom.face_defaults.clone(),
        }))
    }
}

/// Where one field of a new face's alignment came from.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Source {
    /// The most common scale among the map's faces of the texture, names
    /// case aside: `faces` of its `of` faces hold it.
    Map { faces: usize, of: usize },
    /// `[trenchbroom.face_defaults]` in this manifest.
    Project(PathBuf),
    /// TrenchBroom's own default.
    BuiltIn,
}

/// A new face's alignment and the source of each field.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Resolved {
    pub(crate) attributes: Attributes,
    pub(crate) scale: Source,
    pub(crate) offset: Source,
    pub(crate) rotation: Source,
}

/// One run's new-face rule: the project's defaults, the map's scales per
/// texture as read (counted on first use), each texture the run's new
/// faces took, for the report, and each project value a new face would
/// take that TrenchBroom cannot hold or draws otherwise.
pub(crate) struct NewFaces {
    project: Option<ProjectDefaults>,
    tally: OnceCell<Tally>,
    /// Interior so a surface callback that holds only a shared borrow of
    /// the run can still record what it resolved.
    used: RefCell<BTreeMap<String, Resolved>>,
    refusals: RefCell<Vec<String>>,
}

impl NewFaces {
    pub(crate) fn new(project: Option<ProjectDefaults>) -> Self {
        Self {
            project,
            tally: OnceCell::new(),
            used: RefCell::new(BTreeMap::new()),
            refusals: RefCell::new(Vec::new()),
        }
    }

    /// The same project's rule for another map, or this one after an edit.
    pub(crate) fn afresh(&self) -> Self {
        Self::new(self.project.clone())
    }

    /// Why the run refuses: each project value a new face took that
    /// narrows, in the `f32` TrenchBroom holds, to a number that is not
    /// finite, a scale within 0.001 of 0, which TrenchBroom draws as 1, or a
    /// rotation it never brings into `[0, 360)`. Each names the manifest and
    /// the key. A value no new face takes refuses nothing.
    pub(crate) fn refusals(&self) -> Vec<String> {
        self.refusals.borrow().clone()
    }

    /// `value`, narrowed, unless [`NewFaces::refusals`] takes it: then the
    /// refusal is recorded and the built-in stands in, since the run
    /// refuses.
    fn checked<const N: usize>(
        &self,
        key: &str,
        value: [f64; N],
        built_in: [f32; N],
        source: &Source,
        fault: impl Fn(f32) -> Option<&'static str>,
    ) -> [f32; N] {
        let Source::Project(manifest) = source else {
            return value.map(|axis| axis as f32);
        };
        let narrowed = value.map(|axis| axis as f32);
        let Some((typed, reason)) = value
            .iter()
            .zip(narrowed)
            .find_map(|(&typed, narrowed)| Some((typed, fault(narrowed)?)))
        else {
            return narrowed;
        };
        let refusal = format!(
            "{}: [trenchbroom.face_defaults] {key} {} {reason}; a face this run writes would \
             take it",
            manifest.display(),
            style::number(typed)
        );
        let mut refusals = self.refusals.borrow_mut();
        if !refusals.contains(&refusal) {
            refusals.push(refusal);
        }
        built_in
    }

    /// The alignment a new face of `texture` takes. `read` is the map as
    /// read, the same document on every call: the tally counts it once and
    /// never sees a face the run writes, so every new face of one texture
    /// takes one scale whatever the order of operations.
    pub(crate) fn resolve(&self, read: &Document, texture: &str) -> Resolved {
        let tally = self.tally.get_or_init(|| Tally::of(read));
        let project = self.project.as_ref();
        let past_largest = |value: f32| (!value.is_finite()).then_some(uv::PAST_LARGEST);
        let (scale, scale_source) = match tally.most_common(texture) {
            Some((scale, faces, of)) => (scale, Source::Map { faces, of }),
            None => from_project(project, |defaults| defaults.scale)
                .map(|(scale, source)| {
                    let drawn_otherwise = |value: f32| {
                        past_largest(value).or_else(|| {
                            uv::draws_as_one(value)
                                .then_some("lies within 0.001 of 0, which TrenchBroom draws as 1")
                        })
                    };
                    let scale =
                        self.checked("scale", scale, BUILT_IN.scale, &source, drawn_otherwise);
                    (scale, source)
                })
                .unwrap_or((BUILT_IN.scale, Source::BuiltIn)),
        };
        let (offset, offset_source) = from_project(project, |defaults| defaults.offset)
            .map(|(offset, source)| {
                let offset = self.checked("offset", offset, BUILT_IN.offset, &source, past_largest);
                (offset, source)
            })
            .unwrap_or((BUILT_IN.offset, Source::BuiltIn));
        let (rotation, rotation_source) = from_project(project, |defaults| defaults.rotation)
            .map(|(rotation, source)| {
                let [rotation] = self.checked(
                    "rotation",
                    [rotation],
                    [BUILT_IN.rotation],
                    &source,
                    uv::rotation_fault,
                );
                (rotation, source)
            })
            .unwrap_or((BUILT_IN.rotation, Source::BuiltIn));
        let resolved = Resolved {
            attributes: Attributes {
                offset,
                rotation,
                scale,
            },
            scale: scale_source,
            offset: offset_source,
            rotation: rotation_source,
        };
        let mut used = self.used.borrow_mut();
        if !used.contains_key(texture) {
            used.insert(texture.to_string(), resolved.clone());
        }
        resolved
    }

    /// Each texture the run's new faces took, by name as the run spelled
    /// it, with its alignment and sources, for the report.
    pub(crate) fn used(&self) -> Ref<'_, BTreeMap<String, Resolved>> {
        self.used.borrow()
    }
}

/// A field's value from the project, when it sets one, with its source.
/// The caller narrows it to `f32`, as TrenchBroom holds the fields.
fn from_project<T>(
    project: Option<&ProjectDefaults>,
    pick: impl Fn(&FaceDefaults) -> Option<T>,
) -> Option<(T, Source)> {
    let project = project?;
    Some((
        pick(&project.defaults)?,
        Source::Project(project.manifest.clone()),
    ))
}

/// Each texture's scales among a map's faces, names case aside.
struct Tally(HashMap<String, Scales>);

#[derive(Default)]
struct Scales {
    /// Faces of the texture with a readable scale.
    faces: usize,
    /// Each scale held, by value as `f32` bits, and how many faces hold it.
    counts: HashMap<[u32; 2], usize>,
}

impl Tally {
    fn of(document: &Document) -> Self {
        // By each face's own spelling first: a map spells few names and
        // holds many faces.
        let mut by_spelling: HashMap<&str, Scales> = HashMap::new();
        let faces = document
            .entities
            .iter()
            .flat_map(|entity| &entity.brushes)
            .flat_map(|brush| &brush.faces);
        for face in faces {
            let Some(scale) = uv::scale(&face.surface) else {
                continue;
            };
            // A held scale within 0.001 of 0 reads as 1, as TrenchBroom
            // draws it.
            let key = scale.map(|axis| uv::drawn_scale(axis).to_bits());
            let scales = by_spelling.entry(&face.surface.texture).or_default();
            scales.faces += 1;
            *scales.counts.entry(key).or_default() += 1;
        }
        let mut by_texture: HashMap<String, Scales> = HashMap::new();
        for (spelling, held) in by_spelling {
            let scales = by_texture.entry(spelling.to_lowercase()).or_default();
            scales.faces += held.faces;
            for (key, faces) in held.counts {
                *scales.counts.entry(key).or_default() += faces;
            }
        }
        Self(by_texture)
    }

    /// `texture`'s most common scale, with the faces holding it and the
    /// texture's face count; `None` for a texture the map lacks, or a tie.
    fn most_common(&self, texture: &str) -> Option<([f32; 2], usize, usize)> {
        let scales = self.0.get(&texture.to_lowercase())?;
        let most = scales.counts.values().copied().max()?;
        let mut leaders = scales.counts.iter().filter(|(_, count)| **count == most);
        let (bits, _) = leaders.next()?;
        if leaders.next().is_some() {
            return None;
        }
        Some((bits.map(f32::from_bits), most, scales.faces))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::test_maps::{map, parse, plain, worldspawn};

    /// A box whose faces all take `texture` at `scale`, in Valve 220.
    fn faces_at(texture: &str, scale: &str, min: f64) -> String {
        plain([min; 3], [min + 64.0; 3])
            .replace(" wall ", &format!(" {texture} "))
            .replace("] 0 1 1", &format!("] 0 {scale}"))
    }

    fn project(defaults: FaceDefaults) -> Option<ProjectDefaults> {
        Some(ProjectDefaults {
            manifest: PathBuf::from("/game/postretro.toml"),
            defaults,
        })
    }

    #[test]
    fn scale_follows_the_maps_most_common_case_aside_and_by_value() {
        let document = parse(&map(&[worldspawn(&[
            faces_at("STONE/A", "2 2", 0.0),
            faces_at("stone/a", "2.0 2.0", 64.0),
            faces_at("stone/a", "1 1", 128.0),
        ])]));
        let rule = NewFaces::new(None);
        let resolved = rule.resolve(&document, "stone/a");
        assert_eq!(resolved.attributes.scale, [2.0, 2.0]);
        assert_eq!(resolved.scale, Source::Map { faces: 12, of: 18 });
        assert_eq!(resolved.offset, Source::BuiltIn);
        assert_eq!(resolved.rotation, Source::BuiltIn);
    }

    #[test]
    fn a_tie_or_a_texture_the_map_lacks_takes_the_project_then_the_built_in() {
        let document = parse(&map(&[worldspawn(&[
            faces_at("stone/a", "2 2", 0.0),
            faces_at("stone/a", "1 1", 64.0),
        ])]));
        let defaults = FaceDefaults {
            scale: Some([4.0, 4.0]),
            offset: Some([16.0, 0.0]),
            rotation: None,
        };
        let rule = NewFaces::new(project(defaults));
        for texture in ["stone/a", "metal/b"] {
            let resolved = rule.resolve(&document, texture);
            assert_eq!(resolved.attributes.scale, [4.0, 4.0], "{texture}");
            assert_eq!(
                resolved.scale,
                Source::Project(PathBuf::from("/game/postretro.toml"))
            );
            assert_eq!(resolved.attributes.offset, [16.0, 0.0]);
            assert_eq!(
                (resolved.attributes.rotation, resolved.rotation),
                (0.0, Source::BuiltIn)
            );
        }
        let outside = NewFaces::new(None).resolve(&document, "metal/b");
        assert_eq!(outside.attributes, BUILT_IN);
        assert_eq!(outside.scale, Source::BuiltIn);
    }

    /// A held scale within 0.001 of 0 counts as 1, the scale TrenchBroom
    /// draws: with it, `1 1` leads `2 2` twelve faces to six; read as held,
    /// the three scales would tie and no map scale would win.
    #[test]
    fn the_tally_counts_a_scale_drawn_as_1_as_1() {
        let document = parse(&map(&[worldspawn(&[
            faces_at("stone/a", "0.0005 -0.0009", 0.0),
            faces_at("stone/a", "1 1", 64.0),
            faces_at("stone/a", "2 2", 128.0),
        ])]));
        let resolved = NewFaces::new(None).resolve(&document, "stone/a");
        assert_eq!(resolved.attributes.scale, [1.0, 1.0]);
        assert_eq!(resolved.scale, Source::Map { faces: 12, of: 18 });
    }

    /// The tally reads the map as read, so faces the run
    /// writes never shift it.
    #[test]
    fn the_tally_counts_the_map_once_as_read() {
        let read = parse(&map(&[worldspawn(&[faces_at("stone/a", "2 2", 0.0)])]));
        let rule = NewFaces::new(None);
        assert_eq!(rule.resolve(&read, "stone/a").attributes.scale, [2.0, 2.0]);
        let changed = parse(&map(&[worldspawn(&[
            faces_at("stone/a", "1 1", 0.0),
            faces_at("stone/a", "1 1", 64.0),
        ])]));
        assert_eq!(
            rule.resolve(&changed, "stone/a").attributes.scale,
            [2.0, 2.0]
        );
    }
}
