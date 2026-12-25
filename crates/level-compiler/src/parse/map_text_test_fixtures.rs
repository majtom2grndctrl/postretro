// Map text for the map-group tests, built entity by entity.
// See: context/lib/build_pipeline.md §Map groups

use std::fmt::Write as _;

use glam::DVec3;
use log::Level;
use postretro_test_log_capture::LogCapture;

use super::quake_to_engine;
use super::tests::parse_inline_map;
use crate::map_data::{MapData, MapKinematicMover};
use crate::map_format::MapFormat;

/// A `.map` built entity by entity, on a one-brush world.
pub(crate) struct MapText {
    text: String,
    entities: usize,
}

impl MapText {
    pub(crate) fn new() -> Self {
        let mut map = Self {
            text: String::new(),
            entities: 0,
        };
        map.brush_entity(&[("classname", "worldspawn")], [0, 0, -512]);
        map
    }

    /// A TrenchBroom group, inside `parent` when it is not blank.
    pub(crate) fn group(&mut self, id: &str, name: &str, parent: &str) -> &mut Self {
        self.container("_tb_group", id, name, &[("_tb_group", parent)])
    }

    pub(crate) fn container(
        &mut self,
        kind: &str,
        id: &str,
        name: &str,
        extra: &[(&str, &str)],
    ) -> &mut Self {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", kind),
            ("_tb_id", id),
            ("_tb_name", name),
        ];
        keys.extend(extra.iter().filter(|(_, value)| !value.is_empty()));
        self.point_entity(&keys)
    }

    pub(crate) fn point_entity(&mut self, keys: &[(&str, &str)]) -> &mut Self {
        self.entity(keys, None)
    }

    /// An entity holding one 32-unit cube around `at`.
    pub(crate) fn brush_entity(&mut self, keys: &[(&str, &str)], at: [i32; 3]) -> &mut Self {
        self.entity(keys, Some(at))
    }

    pub(crate) fn entity(
        &mut self,
        keys: &[(&str, &str)],
        brush_at: Option<[i32; 3]>,
    ) -> &mut Self {
        writeln!(self.text, "// entity {}\n{{", self.entities).unwrap();
        for (key, value) in keys {
            writeln!(self.text, "\"{key}\" \"{value}\"").unwrap();
        }
        if let Some([x, y, z]) = brush_at {
            let (x0, x1, y0, y1, z0, z1) = (x - 16, x + 16, y - 16, y + 16, z - 16, z + 16);
            writeln!(self.text, "{{").unwrap();
            for plane in [
                format!("( {x} {y} {z0} ) ( {x1} {y} {z0} ) ( {x} {y1} {z0} )"),
                format!("( {x} {y} {z1} ) ( {x} {y1} {z1} ) ( {x1} {y} {z1} )"),
                format!("( {x0} {y} {z} ) ( {x0} {y1} {z} ) ( {x0} {y} {z1} )"),
                format!("( {x1} {y} {z} ) ( {x1} {y} {z1} ) ( {x1} {y1} {z} )"),
                format!("( {x} {y0} {z} ) ( {x} {y0} {z1} ) ( {x1} {y0} {z} )"),
                format!("( {x} {y1} {z} ) ( {x1} {y1} {z} ) ( {x} {y1} {z1} )"),
            ] {
                writeln!(self.text, "{plane} tex 0 0 0 1 1").unwrap();
            }
            writeln!(self.text, "}}").unwrap();
        }
        writeln!(self.text, "}}").unwrap();
        self.entities += 1;
        self
    }

    pub(crate) fn mover(&mut self, name: &str, path: &str, at: [i32; 3], group: &str) -> &mut Self {
        self.brush_entity(
            &keys(
                &[
                    ("classname", "kinematic_mover"),
                    ("name", name),
                    ("path", path),
                ],
                group,
            ),
            at,
        )
    }

    pub(crate) fn waypoint(
        &mut self,
        name: &str,
        next: &str,
        at: [i32; 3],
        group: &str,
    ) -> &mut Self {
        let origin = origin(at);
        self.point_entity(&keys(
            &[
                ("classname", "kinematic_waypoint"),
                ("name", name),
                ("next", next),
                ("origin", &origin),
            ],
            group,
        ))
    }

    /// A brush region that names teleport destinations.
    pub(crate) fn region(
        &mut self,
        classname: &str,
        extra: &[(&str, &str)],
        group: &str,
    ) -> &mut Self {
        let mut authored = vec![("classname", classname)];
        authored.extend(extra);
        self.brush_entity(&keys(&authored, group), [0, 256, 0])
    }

    /// A `teleport_destination` at engine height `at` map units.
    pub(crate) fn destination(&mut self, name: &str, at: i32, group: &str) -> &mut Self {
        let origin = origin([0, 0, at]);
        self.point_entity(&keys(
            &[
                ("classname", "teleport_destination"),
                ("name", name),
                ("origin", &origin),
            ],
            group,
        ))
    }

    /// A door group: its mover, its two waypoints, and a dynamic light. The
    /// mover opens to `open` map units up.
    pub(crate) fn door(&mut self, group: &str, open: i32) -> &mut Self {
        self.waypoint("closed", "open", [0, 0, 0], group)
            .waypoint("open", "", [0, 0, open], group)
            .mover("door", "closed", [0, 0, 0], group)
            .light(&[], open, group)
    }

    pub(crate) fn light(&mut self, extra: &[(&str, &str)], at: i32, group: &str) -> &mut Self {
        let origin = origin([0, 0, at]);
        let mut authored = vec![
            ("classname", "light_dynamic"),
            ("light", "300"),
            ("_color", "255 255 255"),
            ("_falloff_range", "512"),
            ("origin", &origin),
        ];
        authored.extend(extra);
        self.point_entity(&keys(&authored, group))
    }

    pub(crate) fn error(&self) -> String {
        match self.parse() {
            Ok(_) => panic!("the map must fail"),
            Err(error) => error.to_string(),
        }
    }

    /// Parse, and return with it every warning but the missing player start.
    pub(crate) fn parse_with_warnings(&self) -> (MapData, Vec<String>) {
        let capture = LogCapture::start();
        let map = self.parse().expect("the map must parse");
        let warnings = capture
            .records()
            .into_iter()
            .filter(|record| {
                record.level <= Level::Warn && !record.message.contains("player_spawn")
            })
            .map(|record| record.message)
            .collect();
        (map, warnings)
    }

    pub(crate) fn parse(&self) -> anyhow::Result<MapData> {
        parse_inline_map(&self.text)
    }
}

pub(crate) fn origin([x, y, z]: [i32; 3]) -> String {
    format!("{x} {y} {z}")
}

/// `authored` with the group key, when the entity is in one.
pub(crate) fn keys<'a>(authored: &[(&'a str, &'a str)], group: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut keys = authored.to_vec();
    if !group.is_empty() {
        keys.push(("_tb_group", group));
    }
    keys
}

pub(crate) fn height_in_map_units(metres: f64) -> i32 {
    (metres / MapFormat::IdTech2.units_to_meters()).round() as i32
}

/// A mover's path as node names, each with its engine height in map units.
pub(crate) fn path(mover: &MapKinematicMover) -> Vec<(&str, i32)> {
    mover
        .nodes
        .iter()
        .map(|node| (node.name.as_str(), height_in_map_units(node.origin.y)))
        .collect()
}

pub(crate) fn paths(map: &MapData) -> Vec<Vec<(&str, i32)>> {
    map.kinematic_movers.iter().map(path).collect()
}

#[track_caller]
pub(crate) fn assert_mentions(message: &str, parts: &[&str]) {
    for part in parts {
        assert!(message.contains(part), "missing `{part}` in: {message}");
    }
}

/// Three copies of a sliding door, the last turned a quarter turn, with how far
/// each opens in engine space. Every name repeats across the copies, so a
/// lookup over the whole map would open them all the first one's way.
pub(crate) fn three_sliding_doors() -> (MapData, [DVec3; 3]) {
    let slides = [[64, 0, 0], [64, 0, 0], [0, 64, 0]];
    let mut map = MapText::new();
    for (copy, (id, [dx, dy, dz])) in ["1", "2", "3"].into_iter().zip(slides).enumerate() {
        let x = copy as i32 * 256;
        map.group(id, "sliding_door", "")
            .waypoint("closed", "open", [x, 0, 0], id)
            .waypoint("open", "", [x + dx, dy, dz], id)
            .mover("door", "closed", [x, 0, 0], id);
    }
    let opens = slides.map(|slide| {
        let slide = DVec3::from_array(slide.map(f64::from));
        quake_to_engine(slide) * MapFormat::IdTech2.units_to_meters()
    });
    (map.parse().expect("three copies parse"), opens)
}
