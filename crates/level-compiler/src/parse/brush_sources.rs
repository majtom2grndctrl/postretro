// Each retained world brush named as an author finds it in the source `.map`.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::collections::HashMap;

use shambler::GeoMap;
use shambler::brush::BrushId;

use crate::map_data::{BrushVolume, EntityInfo};

/// One label per retained hull: its entity's position in the file and
/// classname, and its position among that entity's brushes, as TrenchBroom
/// numbers them. Read by the Build Summary's cost lines, which name the
/// source brush an edit changed.
pub(super) fn brush_source_labels(
    geo_map: &GeoMap,
    retained_hulls: &[(BrushId, BrushVolume)],
    entities: &[EntityInfo],
) -> Vec<String> {
    let mut source: HashMap<BrushId, (usize, usize)> = HashMap::new();
    for (entity_index, entity_id) in geo_map.entities.iter().enumerate() {
        if let Some(brushes) = geo_map.entity_brushes.get(entity_id) {
            for (brush_index, brush_id) in brushes.iter().enumerate() {
                source.insert(*brush_id, (entity_index, brush_index));
            }
        }
    }
    retained_hulls
        .iter()
        .map(|(brush_id, _)| match source.get(brush_id) {
            Some(&(entity, brush)) => {
                let classname = entities
                    .get(entity)
                    .map_or("unknown", |info| info.classname.as_str());
                format!("entity {entity} '{classname}' brush {brush}")
            }
            None => "an unnamed brush".to_owned(),
        })
        .collect()
}

/// One digest per retained hull of what its owning entity says about it:
/// the entity's classname and, for any entity but worldspawn or a light, its
/// sorted key-value pairs less the editor's `_tb_` bookkeeping. Folded into
/// the brush content record the Build Summary tells edited brushes from
/// re-cut ones by, so an edit to a brush entity's keys reads as an edit of
/// its brushes. Worldspawn's keys are scene-wide settings, and an area
/// light's keys are the light's, which the Summary names as a changed light.
pub(super) fn brush_owner_digests(
    geo_map: &GeoMap,
    retained_hulls: &[(BrushId, BrushVolume)],
) -> Vec<u128> {
    let mut owner: HashMap<BrushId, u128> = HashMap::new();
    for entity_id in geo_map.entities.iter() {
        let Some(brushes) = geo_map.entity_brushes.get(entity_id) else {
            continue;
        };
        let mut pairs: Vec<(&str, &str)> = geo_map
            .entity_properties
            .get(entity_id)
            .map(|props| {
                props
                    .iter()
                    .map(|p| (p.key.as_str(), p.value.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        let classname_only = pairs.iter().any(|&(key, value)| {
            key == "classname" && (value == "worldspawn" || value.starts_with("light"))
        });
        pairs.retain(|&(key, _)| {
            if classname_only {
                key == "classname"
            } else {
                !key.starts_with("_tb_")
            }
        });
        pairs.sort_unstable();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro brush owner v1\0");
        for (key, value) in pairs {
            for text in [key, value] {
                hasher.update(&(text.len() as u64).to_le_bytes());
                hasher.update(text.as_bytes());
            }
        }
        let digest = u128::from_le_bytes(
            hasher.finalize().as_bytes()[..16]
                .try_into()
                .expect("sixteen bytes"),
        );
        for brush_id in brushes {
            owner.insert(*brush_id, digest);
        }
    }
    retained_hulls
        .iter()
        .map(|(brush_id, _)| owner.get(brush_id).copied().unwrap_or(0))
        .collect()
}
