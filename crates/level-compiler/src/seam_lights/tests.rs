use std::sync::OnceLock;

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::area_light::{AreaEmitter, EmitterPolygon};
use crate::map_data::MapData;
use crate::pipeline::lightmap_stage::with_reach_verify;
use crate::pipeline::runtime_cells::ShippedCells;
use crate::pipeline::runtime_cells::test_fixtures::{MapText, compile, compile_cached};
use crate::{pack, visibility};

type Box3 = ([f64; 3], [f64; 3]);

/// Map units along X from one pair of rooms to the next: whole probe spacings,
/// so every pair meets the probes alike.
const STRIDE: f64 = 512.0;
/// Every room's depth and height.
const SPAN: f64 = 256.0;
/// The wall between a pair's outer room and its seam, and the doorway in it.
const WALL_X: [f64; 2] = [240.0, 256.0];
const DOORWAY: Box3 = ([WALL_X[0], 96.0, 0.0], [WALL_X[1], 160.0, 224.0]);

/// In the outer room, straight before the doorway.
const BEFORE_DOORWAY: [f64; 3] = [128.0, 128.0, 128.0];
/// At the doorway's sill, with a range too short for any probe.
const AT_SILL: [f64; 3] = [236.0, 128.0, 8.0];
const SILL_RANGE: f64 = 30.0;
/// In the middle of the room and 90 units from a probe in the seam, with a range
/// that ends before any wall, floor or ceiling.
const MID_AIR: [f64; 3] = [230.0, 128.0, 128.0];
const MID_AIR_RANGE: f64 = 100.0;
/// A light's `_falloff_range` that crosses the whole seam.
const FAR: f64 = 700.0;
/// Where the strongest lights of `many` stand along Y.
const STRONG_Y: [f64; 4] = [104.0, 112.0, 120.0, 136.0];

/// Pairs of rooms in a row, each sealed from the next: an outer room, a wall
/// with one doorway, and a room a seam fills up to that doorway.
struct Rooms {
    map: MapText,
    count: usize,
}

const ARGS: [&str; 4] = [
    "--sh-probe-spacing",
    // 64 map units.
    "1.6256",
    "--lightmap-density",
    "0.25",
];

impl Rooms {
    fn new() -> Self {
        Self {
            map: MapText::new(),
            count: 0,
        }
    }

    /// The map with the hall around every pair.
    fn finish(mut self) -> MapText {
        let length = self.count as f64 * STRIDE;
        self.map.hall([length, SPAN, SPAN]);
        self.map
    }

    /// Add a pair whose seam is `name`, and return its places' offset along X.
    fn pair(&mut self, name: &str, mode: &str) -> f64 {
        let at = self.open_pair(name, mode);
        let [near, far] = WALL_X.map(|x| at + x);
        self.map
            .solid([near, 0.0, 0.0], [far, DOORWAY.0[1], SPAN])
            .solid([near, DOORWAY.1[1], 0.0], [far, SPAN, SPAN])
            .solid(
                [near, DOORWAY.0[1], DOORWAY.1[2]],
                [far, DOORWAY.1[1], SPAN],
            );
        at
    }

    /// [`Self::pair`] with no wall or doorway where the seam starts.
    fn open_pair(&mut self, name: &str, mode: &str) -> f64 {
        let at = self.count as f64 * STRIDE;
        self.count += 1;
        let (far, end) = (at + WALL_X[1], at + STRIDE);
        self.map
            .solid([end - 16.0, 0.0, 0.0], [end, SPAN, SPAN])
            .brush_entity(
                "level_seam",
                &[("name", name), ("target", "next"), ("mode", mode)],
                &[([far, 0.0, 0.0], [end - 16.0, SPAN, SPAN])],
            );
        at
    }

    fn light(&mut self, pair: f64, at: [f64; 3], range: f64, extra: &[(&str, &str)]) {
        self.entity("light", pair, at, range, extra);
    }

    fn entity(
        &mut self,
        classname: &str,
        pair: f64,
        [x, y, z]: [f64; 3],
        range: f64,
        extra: &[(&str, &str)],
    ) {
        let (origin, range) = (format!("{} {y} {z}", pair + x), range.to_string());
        let mut keys = vec![
            ("origin", origin.as_str()),
            ("light", "300"),
            ("_falloff_range", range.as_str()),
        ];
        keys.extend_from_slice(extra);
        self.map.point_entity(classname, &keys);
    }

    /// A door that fills the pair's doorway where the level starts.
    fn door(&mut self, pair: f64, name: &str) {
        let place = |[x, y, z]: [f64; 3]| [pair + x, y, z];
        self.map
            .mover(name, &[(place(DOORWAY.0), place(DOORWAY.1))], SPAN);
    }
}

/// The warnings about a seam's outside lights that `build` logs.
fn logged_by(build: impl FnOnce()) -> Vec<String> {
    let capture = LogCapture::start();
    build();
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn && record.message.contains("straight into it"))
        .map(|record| record.message)
        .collect()
}

/// Every warning about a seam's outside lights from one build that holds every
/// case, one pair of rooms each. Each room is in range of its neighbours'
/// lights, with a solid wall between.
fn warnings() -> &'static [String] {
    static WARNINGS: OnceLock<Vec<String>> = OnceLock::new();
    WARNINGS.get_or_init(|| {
        let mut rooms = Rooms::new();
        let seamless = "seamless";
        let at = rooms.pair("through", seamless);
        rooms.light(at, BEFORE_DOORWAY, FAR, &[]);
        let at = rooms.pair("floor_only", seamless);
        rooms.light(at, AT_SILL, SILL_RANGE, &[]);
        let at = rooms.open_pair("probe_only", seamless);
        rooms.light(at, MID_AIR, MID_AIR_RANGE, &[]);
        let at = rooms.pair("inside", seamless);
        rooms.light(at, [376.0, 128.0, 128.0], FAR, &[]);
        // Flush on its wall.
        rooms.light(at, [WALL_X[1], 40.0, 128.0], FAR, &[]);
        let at = rooms.open_pair("on_edge", seamless);
        rooms.light(at, [WALL_X[1], 128.0, 128.0], FAR, &[]);
        let at = rooms.pair("out_of_reach", seamless);
        rooms.light(at, BEFORE_DOORWAY, 100.0, &[]);
        // Inside the wall beside the doorway.
        rooms.light(at, [248.0, 40.0, 128.0], FAR, &[]);
        rooms.entity("light_dynamic", at, BEFORE_DOORWAY, FAR, &[]);
        let at = rooms.pair("classic", "classic");
        rooms.light(at, BEFORE_DOORWAY, FAR, &[]);
        let at = rooms.pair("shut", seamless);
        rooms.light(at, BEFORE_DOORWAY, FAR, &[]);
        rooms.door(at, "shut_door");
        let at = rooms.pair("shut_probe", seamless);
        rooms.light(at, MID_AIR, MID_AIR_RANGE, &[]);
        rooms.door(at, "shut_probe_door");
        // A mover before the seam that closes no opening of it, so a player can
        // cross with it anywhere.
        let at = rooms.open_pair("lift_before", seamless);
        rooms.light(at, MID_AIR, MID_AIR_RANGE, &[]);
        let lift = ([at + 236.0, 96.0, 96.0], [at + 240.0, 160.0, 160.0]);
        rooms.map.mover("lift", &[lift], 32.0);
        let at = rooms.pair("flicker", seamless);
        rooms.light(at, BEFORE_DOORWAY, FAR, &[("style", "1")]);
        let at = rooms.pair("sdf", seamless);
        rooms.light(at, BEFORE_DOORWAY, FAR, &[("_shadow_type", "sdf")]);
        let at = rooms.pair("many", seamless);
        rooms.light(at, AT_SILL, SILL_RANGE, &[]);
        for y in STRONG_Y {
            rooms.light(at, [128.0, y, 128.0], FAR, &[]);
        }
        rooms.light(at, MID_AIR, MID_AIR_RANGE, &[]);
        // Sealed on both sides, in range of lights in both neighbours.
        rooms.pair("sealed_off", seamless);

        let map = rooms.finish();
        logged_by(|| drop(compile(&map, &ARGS)))
    })
}

fn warning_of(seam: &str) -> Option<&'static str> {
    let about = format!("[Compiler] Seam `{seam}`: ");
    let mut found = warnings().iter().filter(|text| text.starts_with(&about));
    let first = found.next();
    assert!(found.next().is_none(), "one warning a seam");
    first.map(String::as_str)
}

/// `(faces, probes)` for each light `seam`'s warning names.
fn reaches(seam: &str) -> Vec<(usize, usize)> {
    let count = |text: &str| text.split(' ').next().unwrap().parse().unwrap();
    warning_of(seam)
        .unwrap_or_else(|| panic!("`{seam}` warns: {:#?}", warnings()))
        .split(" reaches ")
        .skip(1)
        .map(|text| {
            let (faces, probes) = text.split_once(" and ").unwrap();
            (count(faces), count(probes))
        })
        .collect()
}

#[test]
fn a_light_outside_a_seam_that_shines_in_draws_one_warning_naming_it() {
    let [(faces, probes)] = reaches("through")[..] else {
        panic!("one light: {:?}", warning_of("through"));
    };
    assert!(faces > 0 && probes > 0, "{faces} faces, {probes} probes");
    let warning = warning_of("through").unwrap();
    assert!(
        warning.contains("'light' at origin \"128 128 128\""),
        "{warning}"
    );
}

#[test]
fn a_light_that_reaches_only_a_face_or_only_a_probe_still_warns() {
    let floor = reaches("floor_only");
    assert!(matches!(floor[..], [(1.., 0)]), "{floor:?}");
    let probe = reaches("probe_only");
    assert!(matches!(probe[..], [(0, 1..)]), "{probe:?}");
}

#[test]
fn lights_in_a_seam_or_on_its_edge_draw_no_warning() {
    assert_eq!(warning_of("inside"), None);
    assert_eq!(warning_of("on_edge"), None);
}

#[test]
fn lights_that_stop_short_are_buried_or_bake_nothing_draw_no_warning() {
    assert_eq!(warning_of("out_of_reach"), None);
}

#[test]
fn a_wall_stops_a_neighbours_light() {
    assert_eq!(warning_of("sealed_off"), None);
}

#[test]
fn a_classic_seam_draws_no_warning() {
    assert_eq!(warning_of("classic"), None);
}

// The bakes leave doors out: the lightmap keeps the light behind a shut one,
// while the engine scales the light at a probe by what the door lets by.
#[test]
fn a_shut_door_stops_a_light_at_probes_and_not_on_faces() {
    let shut = reaches("shut");
    assert!(matches!(shut[..], [(1.., 0)]), "{shut:?}");
    assert_eq!(warning_of("shut_probe"), None);
}

#[test]
fn a_mover_that_closes_no_opening_of_the_seam_stops_nothing() {
    let lift = reaches("lift_before");
    assert!(matches!(lift[..], [(0, 1..)]), "{lift:?}");
}

#[test]
fn an_animated_light_warns_as_a_steady_one_does() {
    let flicker = reaches("flicker");
    assert!(matches!(flicker[..], [(1.., 1..)]), "{flicker:?}");
}

// Direct SH leaves an `sdf`-shadowed light out, so it lights no probe.
#[test]
fn a_light_with_a_traced_shadow_warns_of_the_faces_it_reaches() {
    let sdf = reaches("sdf");
    assert!(matches!(sdf[..], [(1.., 0)]), "{sdf:?}");
}

#[test]
fn a_long_list_of_lights_is_cut_with_the_weakest_left_out() {
    let warning = warning_of("many").unwrap();
    assert!(warning.contains("`many`: 6 lights outside it"), "{warning}");
    assert!(warning.contains("; and 2 more. "), "{warning}");
    assert_eq!(reaches("many").len(), MAX_LIGHTS_LISTED);
    for y in STRONG_Y {
        assert!(
            warning.contains(&format!(" {y} 128\" reaches")),
            "{warning}"
        );
    }
}

// With both sections in the cache the walk has nothing to bake, and must still
// read the lights' records.
#[test]
fn a_warm_build_warns_as_the_cold_one_did() {
    let mut rooms = Rooms::new();
    let at = rooms.pair("through", "seamless");
    rooms.light(at, BEFORE_DOORWAY, FAR, &[]);
    let map = rooms.finish();
    let cache = tempfile::tempdir().unwrap();
    let build = || drop(compile_cached(&map, &ARGS, cache.path()));
    let cold = logged_by(build);
    assert_eq!(cold.len(), 1, "{cold:?}");

    let logs = LogCapture::start();
    // Unit tests run the reach cull's verify mode, which reads no memo.
    with_reach_verify(false, build);
    logs.assert_logged_once(Level::Info, "[cache] lightmap_section hit");
    logs.assert_logged_once(Level::Info, "[cache] shadowmask_atlas hit");
    logs.assert_logged_once(Level::Warn, &cold[0]);
}

/// A hall 512 map units long whose far half is the seam, and the seam's cells.
fn half_hall() -> (MapData, ShippedCells, Vec<Vec<u32>>) {
    let mut map = MapText::new();
    map.hall([STRIDE, SPAN, SPAN]).brush_entity(
        "level_seam",
        &[("name", "half"), ("target", "next"), ("mode", "seamless")],
        &[([WALL_X[1], 0.0, 0.0], [STRIDE, SPAN, SPAN])],
    );
    map.light([10.0, 10.0, 10.0], FAR);
    let map_data = map.parse();
    let pitch_m = crate::partition::resolve_cell_pitch(map_data.cell_grid_pitch_m).unwrap();
    let shipped = ShippedCells::of_map(&map_data, pitch_m).expect("the map partitions");
    let cells = &shipped.runtime.cells;
    let vis = visibility::encode_vis(&cells.tree, &cells.exterior_cells);
    let portals = pack::encode_portals(&shipped.runtime.portals).unwrap();
    let records = pack::encode_cells(&vis.leaves_section, &portals, &cells.exterior_cells).unwrap();
    let own = crate::seam_windows::seam_own_cells(&map_data.seams, &records, &cells.hulls).unwrap();
    (map_data, shipped, own)
}

// A sun's origin is only where its icon stands, and an area light's centre can
// lie inside the lamp it covers.
#[test]
fn a_sun_is_always_outside_and_an_area_light_stands_where_all_its_polygons_do() {
    let (map_data, shipped, own) = half_hall();
    let tree = &shipped.runtime.cells.tree;
    let metres = |[x, y, z]: [f64; 3]| {
        crate::format::quake_map::map_units_to_engine(
            DVec3::new(x, y, z),
            crate::map_format::MapFormat::IdTech2,
        )
    };
    let panel = |x: f64| {
        let corners = [[x, 100.0], [x + 16.0, 100.0], [x + 16.0, 116.0], [x, 116.0]];
        let corners = corners.map(|[x, y]| metres([x, y, 200.0]));
        EmitterPolygon::new(corners.to_vec(), DVec3::ZERO)
    };
    let mut sun = map_data.lights[0].clone();
    sun.light_type = LightType::Directional;
    sun.origin = metres([384.0, 128.0, 128.0]);
    let area = |panels: &[f64]| {
        let mut light = map_data.lights[0].clone();
        let emitter = AreaEmitter::new(panels.iter().map(|&x| panel(x)).collect()).unwrap();
        light.light_type = LightType::Area;
        light.origin = emitter.centroid;
        light.area = Some(emitter);
        light
    };
    let (within, across) = (area(&[300.0, 400.0]), area(&[200.0, 400.0]));
    let lights = [(0, &sun), (1, &within), (2, &across)];
    let found = SeamLights::find(&map_data.seams, own, tree, &lights).unwrap();
    let outside: Vec<usize> = found.seams[0].outside.keys().copied().collect();
    assert_eq!(outside, [0, 2]);
}
