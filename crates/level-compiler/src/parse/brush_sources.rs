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
