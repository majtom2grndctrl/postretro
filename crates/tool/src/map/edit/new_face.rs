//! The alignment a new face takes, field by field: scale from the map's own
//! faces of its texture, else the project's face defaults, else
//! TrenchBroom's built-ins; offset and rotation from the project, else
//! built in. Each field records its source, for the report.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::uv::{self, Attributes, from_f32};
use crate::manifest::FaceDefaults;
use crate::map::document::Document;
use crate::map::style;
use crate::map::verbs::json::{Fields, Json};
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
    /// The defaults of the project above `map`, found by walking up from
    /// the map's folder whatever the working directory. `None` outside any
    /// project. A manifest found that the shared reader refuses is the
    /// reader's message.
    pub(crate) fn above(map: &Path) -> Result<Option<Self>, String> {
        let folder = map
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let Ok(start) = std::fs::canonicalize(folder) else {
            return Ok(None);
        };
        Ok(Project::discover_if_any(&start)?.map(|project| Self {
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
/// texture as read (counted on first use), and each texture the run's new
/// faces took, for the report.
pub(crate) struct NewFaces {
    project: Option<ProjectDefaults>,
    tally: OnceCell<Tally>,
    /// Interior so a surface callback that holds only a shared borrow of
    /// the run can still record what it resolved.
    used: RefCell<BTreeMap<String, Resolved>>,
}

impl NewFaces {
    pub(crate) fn new(project: Option<ProjectDefaults>) -> Self {
        Self {
            project,
            tally: OnceCell::new(),
            used: RefCell::new(BTreeMap::new()),
        }
    }

    /// The alignment a new face of `texture` takes. `read` is the map as
    /// read, the same document on every call: the tally counts it once and
    /// never sees a face the run writes, so every new face of one texture
    /// takes one scale whatever the order of operations.
    pub(crate) fn resolve(&self, read: &Document, texture: &str) -> Resolved {
        let tally = self.tally.get_or_init(|| Tally::of(read));
        let project = self.project.as_ref();
        let (scale, scale_source) = match tally.most_common(texture) {
            Some((scale, faces, of)) => (scale, Source::Map { faces, of }),
            None => from_project(project, |defaults| defaults.scale)
                .map(|(scale, source)| (scale.map(|axis| axis as f32), source))
                .unwrap_or((BUILT_IN.scale, Source::BuiltIn)),
        };
        let (offset, offset_source) = from_project(project, |defaults| defaults.offset)
            .map(|(offset, source)| (offset.map(|axis| axis as f32), source))
            .unwrap_or((BUILT_IN.offset, Source::BuiltIn));
        let (rotation, rotation_source) = from_project(project, |defaults| defaults.rotation)
            .map(|(rotation, source)| (rotation as f32, source))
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
    /// it, with its alignment and sources, as `--json` reports them.
    pub(crate) fn report_json(&self) -> Json {
        let used = self.used.borrow();
        Json::Array(
            used.iter()
                .map(|(texture, resolved)| {
                    let attributes = &resolved.attributes;
                    Fields::new()
                        .with("texture", texture.as_str())
                        .with(
                            "scale",
                            source_json(numbers(&attributes.scale), &resolved.scale),
                        )
                        .with(
                            "offset",
                            source_json(numbers(&attributes.offset), &resolved.offset),
                        )
                        .with(
                            "rotation",
                            source_json(
                                Json::Number(text(attributes.rotation)),
                                &resolved.rotation,
                            ),
                        )
                        .build()
                })
                .collect(),
        )
    }

    /// The same as text, one line per texture; empty when the run made no
    /// new face.
    pub(crate) fn report_text(&self) -> String {
        let used = self.used.borrow();
        let mut out = String::new();
        if used.is_empty() {
            return out;
        }
        out.push_str("new faces:\n");
        for (texture, resolved) in used.iter() {
            let attributes = &resolved.attributes;
            let pair = |values: &[f32; 2]| format!("{} {}", text(values[0]), text(values[1]));
            let _ = writeln!(
                out,
                "  {texture}: scale {} {}; offset {} {}; rotation {} {}",
                pair(&attributes.scale),
                source_text(&resolved.scale),
                pair(&attributes.offset),
                source_text(&resolved.offset),
                text(attributes.rotation),
                source_text(&resolved.rotation),
            );
        }
        out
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

/// An `f32` field as TrenchBroom prints it.
fn text(value: f32) -> String {
    style::number(from_f32(value))
}

fn numbers(values: &[f32; 2]) -> Json {
    Json::Array(
        values
            .iter()
            .map(|&value| Json::Number(text(value)))
            .collect(),
    )
}

fn source_json(value: Json, source: &Source) -> Json {
    let fields = Fields::new().with("value", value);
    match source {
        Source::Map { faces, of } => fields
            .with("source", "map")
            .with("faces", *faces)
            .with("of", *of),
        Source::Project(manifest) => fields
            .with("source", "project")
            .with("file", manifest.display().to_string()),
        Source::BuiltIn => fields.with("source", "built-in"),
    }
    .build()
}

fn source_text(source: &Source) -> String {
    match source {
        Source::Map { faces, of } => format!("from the map ({faces} of {of} faces)"),
        Source::Project(manifest) => format!("from {}", manifest.display()),
        Source::BuiltIn => "built in".to_string(),
    }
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
        let mut by_texture: HashMap<String, Scales> = HashMap::new();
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
            let scales = by_texture
                .entry(face.surface.texture.to_lowercase())
                .or_default();
            scales.faces += 1;
            *scales.counts.entry(key).or_default() += 1;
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

    /// Research DA-1: the tally reads the map as read, so faces the run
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
