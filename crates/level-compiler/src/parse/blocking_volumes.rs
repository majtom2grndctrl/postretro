//! `blocking_volume` authoring: an invisible wall for bodies, peeled before BSP.
//! See: context/lib/build_pipeline.md §Custom FGD, §PRL section IDs (BlockingVolumes, id 66)

use std::collections::HashMap;

use anyhow::{Result, bail};
use glam::DVec3;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};
use shambler::GeoMap;
use shambler::brush::BrushId;

use super::teleporters::{optional, region_brushes, region_centre};
use crate::format::quake_map;
use crate::map_format::MapFormat;

pub(super) const BLOCKING_VOLUME: &str = "blocking_volume";

/// One entity's brushes and whom they stop. Every error names the entity's
/// place in the file and, where it has one, its position in map units: the
/// authored origin, else the centre of its brushes.
pub(super) fn resolve_blocking_volume(
    geo_map: &GeoMap,
    brush_ids: &[BrushId],
    props: &HashMap<String, String>,
    format: MapFormat,
    entity_index: usize,
) -> Result<BlockingVolumeRecord> {
    let origin = optional(props, "origin").filter(|raw| super::parse_origin(raw).is_some());
    let entity = match origin {
        Some(origin) => quake_map::entity_source_label(entity_index, BLOCKING_VOLUME, origin),
        None => format!("entity {entity_index} '{BLOCKING_VOLUME}'"),
    };
    let brushes = region_brushes(
        geo_map,
        brush_ids,
        format.units_to_meters(),
        BLOCKING_VOLUME,
        &entity,
    )?;
    let blocks = match optional(props, "blocks") {
        None => BlockedBodies::EVERYONE,
        Some("players") => BlockedBodies::PLAYERS,
        Some("npcs") => BlockedBodies::NPCS,
        Some(other) => {
            let centre = match origin {
                Some(_) => String::new(),
                None => format!(" {}", centred_at(region_centre(&brushes), format)),
            };
            bail!(
                "{entity}{centre} `blocks` must be `players` or `npcs`, or blank to stop both, \
                 got `{other}`"
            );
        }
    };
    Ok(BlockingVolumeRecord { blocks, brushes })
}

/// How a mapper finds a brush entity with no origin: `centre`, an engine
/// position, in map units.
pub(super) fn centred_at(centre: DVec3, format: MapFormat) -> String {
    format!("centred at {}", in_map_units(centre, format))
}

/// An engine position as an `origin` key would hold it, quoted.
pub(super) fn in_map_units(engine: DVec3, format: MapFormat) -> String {
    let at = quake_map::engine_to_map_units(engine, format);
    // Whole thousandths hide the metre round trip, and adding zero turns a
    // negative zero positive.
    let [x, y, z] = at.to_array().map(|v| (v * 1000.0).round() / 1000.0 + 0.0);
    format!("\"{x} {y} {z}\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_data::MapData;
    use crate::parse::parse_map_file;

    const UNIT: f32 = 0.0254;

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

    /// `keys` are `"key" "value"` lines, each ending in a newline.
    fn volume(keys: &str, brushes: &[String]) -> String {
        let brushes: String = brushes.iter().map(|brush| format!("{brush}\n")).collect();
        format!("{{\n\"classname\" \"{BLOCKING_VOLUME}\"\n{keys}{brushes}}}\n")
    }

    /// A worldspawn box, entity 0, then `entities` from entity 1.
    fn parse(entities: &[String]) -> Result<MapData> {
        let dir = tempfile::tempdir().expect("create map directory");
        let path = dir.path().join("inline.map");
        let world = box_brush([256, 256, 0], [384, 384, 128]);
        let map = format!(
            "{{\n\"classname\" \"worldspawn\"\n{world}\n}}\n{}",
            entities.concat()
        );
        std::fs::write(&path, map).expect("write inline map");
        parse_map_file(&path, MapFormat::IdTech2)
    }

    fn error(entity: String) -> String {
        parse(&[entity])
            .expect_err("the entity must fail the build")
            .to_string()
    }

    /// 64 x 32 x 16 map units, centred at (32, 16, 8).
    fn slab() -> String {
        box_brush([0, 0, 0], [64, 32, 16])
    }

    #[test]
    fn blocks_names_whom_a_volume_stops_and_absent_or_blank_stops_both() {
        for (keys, blocks) in [
            ("", BlockedBodies::EVERYONE),
            ("\"blocks\" \"\"\n", BlockedBodies::EVERYONE),
            ("\"blocks\" \"  \"\n", BlockedBodies::EVERYONE),
            ("\"blocks\" \"players\"\n", BlockedBodies::PLAYERS),
            ("\"blocks\" \"npcs\"\n", BlockedBodies::NPCS),
        ] {
            let map = parse(&[volume(keys, &[slab()])]).expect("the volume parses");
            assert_eq!(map.blocking_volumes.len(), 1, "{keys:?}");
            assert_eq!(map.blocking_volumes[0].blocks, blocks, "{keys:?}");
        }
    }

    #[test]
    fn each_entity_is_one_record_of_all_its_brushes_in_engine_metres() {
        let map = parse(&[
            volume(
                "\"blocks\" \"npcs\"\n",
                &[slab(), box_brush([64, 0, 0], [128, 32, 32])],
            ),
            volume("", &[slab()]),
        ])
        .expect("the volumes parse");
        let [first, second] = map.blocking_volumes.as_slice() else {
            panic!("two entities, two records: {:?}", map.blocking_volumes);
        };
        assert_eq!(first.blocks, BlockedBodies::NPCS, "map entity order");
        assert_eq!(second.blocks, BlockedBodies::EVERYONE);
        assert_eq!((first.brushes.len(), second.brushes.len()), (2, 1));

        // Map (x, y, z) is engine (-y, z, -x).
        let brush = &first.brushes[1];
        assert_eq!(brush.aabb_min, [-32.0 * UNIT, 0.0, -128.0 * UNIT]);
        assert_eq!(brush.aabb_max, [0.0, 32.0 * UNIT, -64.0 * UNIT]);
        assert_eq!(brush.planes.len(), 6);
    }

    // A brush entity the compiler does not recognise is dropped with its
    // brushes, so the control is a class whose brushes do join the world.
    #[test]
    fn a_volume_is_not_world_geometry_and_not_a_map_entity() {
        let volume = parse(&[volume("", &[slab()])]).expect("the volume parses");
        assert_eq!(volume.brush_volumes.len(), 1, "worldspawn's box alone");
        assert!(volume.map_entities.is_empty());

        let group = format!("{{\n\"classname\" \"func_group\"\n{}\n}}\n", slab());
        let group = parse(&[group]).expect("the group parses");
        assert_eq!(group.brush_volumes.len(), 2);
        assert!(group.blocking_volumes.is_empty());
    }

    #[test]
    fn an_unknown_blocks_value_fails_naming_the_entity_and_its_origin() {
        for value in ["player", "all", "Players", "players npcs", "0"] {
            let error = error(volume(
                &format!("\"origin\" \"8 16 24\"\n\"blocks\" \"{value}\"\n"),
                &[slab()],
            ));
            assert!(
                error.contains("entity 1 'blocking_volume' at origin \"8 16 24\""),
                "{error}"
            );
            assert!(error.contains(&format!("got `{value}`")), "{error}");
        }
    }

    #[test]
    fn an_unknown_blocks_value_without_an_origin_names_the_centre_of_all_brushes() {
        // The two boxes together span (-64, 0, 0) to (64, 32, 16).
        let error = error(volume(
            "\"blocks\" \"all\"\n",
            &[slab(), box_brush([-64, 0, 0], [0, 32, 16])],
        ));
        assert!(
            error.contains("entity 1 'blocking_volume' centred at \"0 16 8\""),
            "{error}"
        );
    }

    #[test]
    fn a_volume_without_brushes_fails_naming_its_origin_or_its_place_in_the_file() {
        let placed = error(volume("\"origin\" \"8 16 24\"\n", &[]));
        assert!(
            placed.contains("entity 1 'blocking_volume' at origin \"8 16 24\" has no brushes"),
            "{placed}"
        );
        let nowhere = error(volume("", &[]));
        assert!(
            nowhere.contains("entity 1 'blocking_volume' has no brushes"),
            "{nowhere}"
        );
    }

    #[test]
    fn a_brush_that_encloses_nothing_fails_naming_the_entity_and_brush() {
        // The sides at x = 64 and x = 0 face away from each other.
        let inside_out = box_brush([64, 0, 0], [0, 32, 16]);
        // Two sides back to back on the slanted plane x + y = 64: the bounds
        // are 64 units on every axis, the space between the sides is none.
        let sheet = "{\n\
             ( 64 0 0 ) ( 64 0 1 ) ( 63 1 0 ) tex 0 0 0 1 1\n\
             ( 64 0 0 ) ( 63 1 0 ) ( 64 0 1 ) tex 0 0 0 1 1\n\
             ( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) tex 0 0 0 1 1\n\
             ( 64 0 0 ) ( 64 0 1 ) ( 64 1 0 ) tex 0 0 0 1 1\n\
             ( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) tex 0 0 0 1 1\n\
             ( 0 0 64 ) ( 0 1 64 ) ( 1 0 64 ) tex 0 0 0 1 1\n\
             }"
        .to_owned();
        for (brush, fault) in [(inside_out, "no usable vertices"), (sheet, "zero volume")] {
            let error = error(volume("", &[slab(), brush]));
            assert!(
                error.contains("entity 1 'blocking_volume' brush 1") && error.contains(fault),
                "{error}"
            );
        }
    }
}
