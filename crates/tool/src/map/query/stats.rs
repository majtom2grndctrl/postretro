//! `stats` and `textures`: counts over one map.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;

use postretro_level_format::fog_volumes::MAX_FOG_VOLUMES;

use super::ls::class_counts;
use crate::map::index::Index;
use crate::map::verbs::json::{Fields, Json};

/// Classes the engine counts against its fog cap, together.
const FOG_CLASSES: [&str; 3] = ["fog_volume", "fog_lamp", "fog_tube"];
const REFLECTION_CLASS: &str = "reflection_volume";

pub(crate) fn stats(index: &Index<'_>) -> Fields {
    let view = &index.view;
    let count = |classes: &[&str]| {
        (0..view.entities.len())
            .filter(|&entity| classes.contains(&view.entity(entity).classname()))
            .count()
    };
    let fog = count(&FOG_CLASSES);
    Fields::new()
        .with("brushes", view.brushes.len())
        .with("faces", view.faces.len())
        .with("entities", class_counts(index))
        .with("reflection_volumes", count(&[REFLECTION_CLASS]))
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
