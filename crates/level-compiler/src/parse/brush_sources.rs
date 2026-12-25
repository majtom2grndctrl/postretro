// Each retained world brush named as an author finds it in the source `.map`.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::collections::HashMap;

use shambler::GeoMap;
use shambler::brush::BrushId;

use crate::format::quake_map;
use crate::map_data::{BrushSource, BrushVolume, EntityInfo};

/// One source per retained hull: its entity's position in the file and its
/// position among that entity's brushes, as TrenchBroom numbers them.
pub(super) fn brush_sources(
    geo_map: &GeoMap,
    retained_hulls: &[(BrushId, BrushVolume)],
) -> Vec<Option<BrushSource>> {
    let mut source: HashMap<BrushId, BrushSource> = HashMap::new();
    for (entity, entity_id) in geo_map.entities.iter().enumerate() {
        if let Some(brushes) = geo_map.entity_brushes.get(entity_id) {
            for (brush, brush_id) in brushes.iter().enumerate() {
                source.insert(*brush_id, BrushSource { entity, brush });
            }
        }
    }
    retained_hulls
        .iter()
        .map(|(brush_id, _)| source.get(brush_id).copied())
        .collect()
}

/// One label per source, naming its entity's classname too. Read by the Build
/// Summary's cost lines, which name the source brush an edit changed, and by
/// the leak warning, which names the see-through brush a leak goes through.
pub(super) fn brush_source_labels(
    sources: &[Option<BrushSource>],
    entities: &[EntityInfo],
) -> Vec<String> {
    sources
        .iter()
        .map(|source| match *source {
            Some(BrushSource { entity, brush }) => {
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
/// sorted key-value pairs less editor keys (`_tb_*` and `label`). Folded into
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
                !quake_map::is_editor_key(key)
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

#[cfg(test)]
mod tests {
    use crate::map_format::MapFormat;

    use super::super::parse_map_file;

    fn box_brush(min: [i32; 3], max: [i32; 3]) -> String {
        let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
        format!(
            "{{\n\
             ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) tex 0 0 0 1 1\n\
             ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) tex 0 0 0 1 1\n\
             ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) tex 0 0 0 1 1\n\
             ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) tex 0 0 0 1 1\n\
             ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) tex 0 0 0 1 1\n\
             ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) tex 0 0 0 1 1\n\
             }}"
        )
    }

    /// A worldspawn floor, then a `func_group` and a `switch` carrying
    /// `group_keys` and `switch_keys`: two brush entities whose brushes stay
    /// in the static world, so each owns a digest.
    fn owner_digests(group_keys: &str, switch_keys: &str) -> Vec<u128> {
        static NEXT_INLINE_MAP_ID: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let map = format!(
            "{{\n\"classname\" \"worldspawn\"\n{}\n}}\n\
             {{\n\"classname\" \"func_group\"\n{group_keys}{}\n}}\n\
             {{\n\"classname\" \"switch\"\n\"name\" \"panel\"\n{switch_keys}{}\n}}\n",
            box_brush([0, 0, 0], [256, 256, 16]),
            box_brush([0, 0, 16], [64, 64, 48]),
            box_brush([128, 0, 16], [144, 16, 48]),
        );
        let id = NEXT_INLINE_MAP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "postretro-brush-owner-map-{}-{id}.map",
            std::process::id(),
        ));
        std::fs::write(&path, map).expect("write inline map");
        let result = parse_map_file(&path, MapFormat::IdTech2);
        let _ = std::fs::remove_file(&path);
        result.expect("inline map parses").brush_owner_digests
    }

    // `label` is editor vocabulary: naming a brush entity for map tooling is
    // no edit of its brushes, so the Build Summary must not report one.
    #[test]
    fn brush_owner_digest_ignores_label() {
        let plain = owner_digests("", "");
        let labelled = owner_digests("\"label\" \"east_ledge\"\n", "\"label\" \"door_panel\"\n");
        assert_eq!(plain.len(), 3, "one digest per world hull");
        assert_eq!(labelled, plain);

        // A key the entity means does reach its brushes' digest.
        let rekeyed = owner_digests("\"_reflection_capture\" \"never\"\n", "");
        let moved = rekeyed
            .iter()
            .zip(&plain)
            .filter(|(after, before)| after != before)
            .count();
        assert_eq!(moved, 1, "only the group's brush digest moves");
    }
}
