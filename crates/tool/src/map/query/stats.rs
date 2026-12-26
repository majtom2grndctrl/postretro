//! `stats` and `textures`: counts over one map.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;

use postretro_level_format::fog_volumes::MAX_FOG_VOLUMES;

use super::ls::class_counts;
use crate::map::index::Index;
use crate::map::verbs::json::{Fields, Json};
use crate::map::view::View;

const REFLECTION_CLASS: &str = "reflection_volume";

/// The entities (view indices) the engine counts against its fog cap, in
/// file order. The build makes no fog of a volume without brushes, nor of a
/// lamp or tube that has some.
pub(crate) fn fog_volumes(view: &View<'_>) -> Vec<usize> {
    (0..view.entities.len())
        .filter(|&entity| {
            let entity = view.entity(entity);
            match entity.classname() {
                "fog_volume" => !entity.brushes.is_empty(),
                "fog_lamp" | "fog_tube" => entity.brushes.is_empty(),
                _ => false,
            }
        })
        .collect()
}

pub(crate) fn stats(index: &Index<'_>) -> Fields {
    let view = &index.view;
    let reflections = (0..view.entities.len())
        .filter(|&entity| view.entity(entity).classname() == REFLECTION_CLASS)
        .count();
    let fog = fog_volumes(view).len();
    Fields::new()
        .with("brushes", view.brushes.len())
        .with("faces", view.faces.len())
        .with("entities", class_counts(index))
        .with("reflection_volumes", reflections)
        .with(
            "fog_volumes",
            Fields::new()
                .with("count", fog)
                .with("cap", MAX_FOG_VOLUMES)
                .with("over_cap", fog > MAX_FOG_VOLUMES),
        )
}

/// Each texture the given faces carry, once, with its face count, sorted
/// by name.
pub(crate) fn textures(
    index: &Index<'_>,
    faces: impl Iterator<Item = usize>,
) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for face in faces {
        *counts.entry(index.face_texture(face)).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(texture, count)| (texture.to_string(), count))
        .collect()
}

pub(crate) fn texture_rows(file: &str, rows: Vec<(String, usize)>) -> Vec<Json> {
    rows.into_iter()
        .map(|(texture, faces)| {
            Fields::new()
                .with("file", file)
                .with("texture", texture)
                .with("faces", faces)
                .build()
        })
        .collect()
}
