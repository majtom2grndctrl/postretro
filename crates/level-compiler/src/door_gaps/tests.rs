use glam::DVec3;

use super::*;
use crate::map_data::MapData;
use crate::pipeline::runtime_cells::test_fixtures::{MapText, prism_brush};

/// A box in the doorway's own frame, map units: x across the doorway, y
/// through it, z up.
type Box3 = ([f64; 3], [f64; 3]);

/// Corners in order, counter-clockwise.
type Polygon = Vec<[f64; 2]>;

/// Where the doorway's own origin stands in the map.
const AT: [f64; 2] = [512.0, 256.0];

const EIGHTH_TURN: f64 = std::f64::consts::FRAC_PI_4;

/// A doorway and its movers, built square to the map's axes or turned.
#[derive(Clone, Default)]
struct Scene {
    solids: Vec<Box3>,
    /// Upright prisms: a counter-clockwise plan, then the height range.
    prisms: Vec<(Polygon, [f64; 2])>,
    movers: Vec<(&'static str, Vec<Box3>)>,
    /// Solids, or the one mover named, of any outline seen through the
    /// doorway, from the front of the depth range to its back.
    outlined: Vec<(Option<&'static str>, Polygon, [f64; 2])>,
    /// Upright movers over a counter-clockwise plan, and their height range.
    prism_movers: Vec<(&'static str, Polygon, [f64; 2])>,
    /// How the movers leave their first waypoint, along x and y: up when
    /// `None`.
    slides: Option<[f64; 2]>,
}

fn plan(&(min, max): &Box3) -> Vec<[f64; 2]> {
    vec![
        [min[0], min[1]],
        [max[0], min[1]],
        [max[0], max[1]],
        [min[0], max[1]],
    ]
}

/// A brush over the counter-clockwise convex `outline`, x across and z up.
fn outline_brush(
    outline: &[[f64; 2]],
    [front, back]: [f64; 2],
    place: impl Fn([f64; 2]) -> [f64; 2],
) -> String {
    let point = |x: f64, y: f64, z: f64| {
        let [x, y] = place([x, y]);
        format!("( {x} {y} {z} )")
    };
    let side = |a: String, b: String, c: String| format!("{a} {b} {c} wall 0 0 0 1 1");
    let ends = outline.iter().zip(outline.iter().cycle().skip(1));
    let mut sides: Vec<String> = ends
        .map(|(a, b)| {
            side(
                point(a[0], back, a[1]),
                point(a[0], front, a[1]),
                point(b[0], back, b[1]),
            )
        })
        .collect();
    for (y, turn) in [(front, 1.0), (back, -1.0)] {
        sides.push(side(
            point(0.0, y, 0.0),
            point(0.0, y, 64.0),
            point(64.0 * turn, y, 0.0),
        ));
    }
    format!("{{\n{}\n}}", sides.join("\n"))
}

impl Scene {
    fn outlined_solid(mut self, outline: &[[f64; 2]]) -> Self {
        self.outlined.push((None, outline.to_vec(), WALL));
        self
    }

    fn outlined_mover(mut self, name: &'static str, outline: &[[f64; 2]]) -> Self {
        self.outlined
            .push((Some(name), outline.to_vec(), [4.0, 12.0]));
        self
    }

    fn sliding(mut self, along: [f64; 2]) -> Self {
        self.slides = Some(along);
        self
    }

    fn solid(mut self, min: [f64; 3], max: [f64; 3]) -> Self {
        self.solids.push((min, max));
        self
    }

    fn solids(mut self, boxes: &[Box3]) -> Self {
        self.solids.extend_from_slice(boxes);
        self
    }

    fn mover(mut self, name: &'static str, boxes: &[Box3]) -> Self {
        self.movers.push((name, boxes.to_vec()));
        self
    }

    /// The door warnings of the scene turned by `turn` radians, parsed as
    /// `prl-build` parses it.
    fn warnings(&self, turn: f64) -> Vec<String> {
        let (sin, cos) = if turn == 0.0 {
            (0.0, 1.0)
        } else {
            turn.sin_cos()
        };
        let place = |[x, y]: [f64; 2]| [AT[0] + x * cos - y * sin, AT[1] + x * sin + y * cos];
        let brush = |b: &Box3| prism_brush(&plan(b), [b.0[2], b.1[2]], place);
        let mut map = MapText::new();
        map.solid_brushes(self.solids.iter().map(brush).collect());
        map.solid_brushes(
            self.prisms
                .iter()
                .map(|(plan, z)| prism_brush(plan, *z, place))
                .collect(),
        );
        let mut movers: Vec<(&str, Vec<String>)> = self
            .movers
            .iter()
            .map(|(name, boxes)| (*name, boxes.iter().map(brush).collect()))
            .collect();
        for (name, plan, z) in &self.prism_movers {
            movers.push((name, vec![prism_brush(plan, *z, place)]));
        }
        for (mover, outline, y) in &self.outlined {
            let brush = outline_brush(outline, *y, place);
            match mover {
                Some(name) => movers.push((name, vec![brush])),
                None => {
                    map.solid_brushes(vec![brush]);
                }
            }
        }
        let at = |x: f64, y: f64, z: f64| {
            let [x, y] = place([x, y]);
            DVec3::new(x, y, z)
        };
        let path = match self.slides {
            Some([x, y]) => [at(32.0, 8.0, 64.0), at(32.0 + x, 8.0 + y, 64.0)],
            None => [at(32.0, 8.0, 64.0), at(32.0, 8.0, 192.0)],
        };
        for (name, brushes) in &movers {
            map.mover_brushes(name, brushes, path);
        }
        let map_data = map.parse();
        assert_eq!(map_data.kinematic_movers.len(), movers.len());
        let doors = check(&map_data.brush_volumes, &map_data.kinematic_movers, |_| {
            false
        });
        doors
            .iter()
            .map(|door| {
                let name = &map_data.kinematic_movers[door.mover_index].name;
                warning(door, name, MapFormat::IdTech2)
            })
            .collect()
    }

    /// Asserts one warning per name of `movers`, in order, square to the
    /// axes and turned 45°, each with `gaps` gaps.
    #[track_caller]
    fn warns(&self, movers: &[&str], gaps: usize) {
        for turn in [0.0, EIGHTH_TURN] {
            let warnings = self.warnings(turn);
            assert_eq!(warnings.len(), movers.len(), "turned {turn}: {warnings:#?}");
            for (warning, name) in warnings.iter().zip(movers) {
                assert!(warning.contains(&format!("'{name}'")), "{warning}");
                assert_eq!(warning.matches(" near (").count(), gaps, "{warning}");
            }
        }
    }

    #[track_caller]
    fn is_silent(&self) {
        for turn in [0.0, EIGHTH_TURN] {
            let warnings = self.warnings(turn);
            assert!(warnings.is_empty(), "turned {turn}: {warnings:#?}");
        }
    }
}

/// The doorway every scene stands in unless it says otherwise: 64 across,
/// 112 tall, through a wall 16 thick between two rooms 160 tall.
const W: f64 = 64.0;
const H: f64 = 112.0;
const WALL: [f64; 2] = [0.0, 16.0];
const CEILING: f64 = 160.0;
/// A door filling that doorway.
const FLUSH: Box3 = ([0.0, 4.0, 0.0], [W, 12.0, H]);

/// Floor and ceiling of both rooms.
fn rooms() -> Scene {
    Scene::default()
        .solid([-256.0, -256.0, -16.0], [320.0, 512.0, 0.0])
        .solid([-256.0, -256.0, CEILING], [320.0, 512.0, CEILING + 16.0])
}

fn doorway() -> Scene {
    let [front, back] = WALL;
    rooms()
        .solid([-256.0, front, 0.0], [0.0, back, CEILING])
        .solid([W, front, 0.0], [320.0, back, CEILING])
        .solid([0.0, front, H], [W, back, CEILING])
}

/// `FLUSH` drawn in from its frame by `left`, `right`, `below` and `above`.
fn door([left, right, below, above]: [f64; 4]) -> Box3 {
    let (min, max) = FLUSH;
    (
        [min[0] + left, min[1], min[2] + below],
        [max[0] - right, max[1], max[2] - above],
    )
}

fn hung(insets: [f64; 4]) -> Scene {
    doorway().mover("door", &[door(insets)])
}

// ---- what warns ----

#[test]
fn a_one_unit_gap_warns_wherever_it_lies() {
    hung([0.0, 0.0, 1.0, 0.0]).warns(&["door"], 1);
    hung([0.0, 0.0, 1.0, 1.0]).warns(&["door"], 2);
    hung([0.0, 1.0, 1.0, 0.0]).warns(&["door"], 2);
    hung([1.0, 1.0, 1.0, 1.0]).warns(&["door"], 4);
    hung([0.0, 0.0, 0.25, 0.0]).warns(&["door"], 1);
}

#[test]
fn a_warning_names_the_door_and_each_gap_in_map_units() {
    let warnings = hung([1.0, 0.0, 0.5, 0.0]).warnings(0.0);
    // The middle of each gap, in the map's frame.
    assert_eq!(
        warnings,
        [
            "[Compiler] Door gap: closed, kinematic_mover 'door' leaves a narrow gap you can \
             see straight through, so what is behind it keeps drawing. Gaps, in map units: \
             0.5 below it near (544.5, 264, 0.25); 1 on its -x side near (512.5, 264, 56.25). \
             Extend the door or its frame until they meet, or overlap them."
        ]
    );
    let all_round = &hung([1.0, 2.0, 0.5, 1.5]).warnings(0.0)[0];
    for gap in [
        "0.5 below it near (543.5, 264, 0.25)",
        "1.5 above it near (543.5, 264, 111.25)",
        "1 on its -x side near (512.5, 264, 55.5)",
        "2 on its +x side near (575, 264, 55.5)",
    ] {
        assert!(all_round.contains(gap), "no {gap:?} in {all_round}");
    }
    let turned = hung([1.0, 0.0, 0.0, 0.0]).warnings(EIGHTH_TURN);
    assert!(turned[0].contains("1 on its -x -y side"), "{}", turned[0]);
}

#[test]
fn a_door_into_a_closet_a_metre_deep_warns() {
    hung([0.0, 0.0, 1.0, 0.0])
        .solid([-256.0, 55.0, 0.0], [320.0, 71.0, CEILING])
        .warns(&["door"], 1);
}

/// `FLUSH` over a 1-unit gap, as four brushes meeting edge to edge.
fn quartered(below: f64) -> Vec<Box3> {
    let (min, max) = door([0.0, 0.0, below, 0.0]);
    let (x, z) = (27.0, 50.0);
    vec![
        (min, [x, max[1], z]),
        ([x, min[1], min[2]], [max[0], max[1], z]),
        ([min[0], min[1], z], [x, max[1], max[2]]),
        ([x, min[1], z], max),
    ]
}

/// The doorway with a slot 3 units clear of `FLUSH`'s faces cut 8 units up
/// into its lintel.
fn slotted_lintel() -> Scene {
    let [front, back] = WALL;
    let (min, max) = FLUSH;
    rooms()
        .solid([-256.0, front, 0.0], [0.0, back, CEILING])
        .solid([W, front, 0.0], [320.0, back, CEILING])
        .solid([0.0, front, H], [W, min[1] - 3.0, CEILING])
        .solid([0.0, max[1] + 3.0, H], [W, back, CEILING])
        .solid([0.0, min[1] - 3.0, H + 8.0], [W, max[1] + 3.0, CEILING])
}

/// `FLUSH` reaching 5 units up into that slot.
fn in_slot(below: f64) -> Box3 {
    door([0.0, 0.0, below, -5.0])
}

#[test]
fn a_gap_below_warns_whatever_the_door_is_made_of_or_hung_in() {
    doorway()
        .mover("quartered", &quartered(1.0))
        .warns(&["quartered"], 1);

    let batten = |z: f64| ([0.0, 2.0, z], [W, 4.0, z + 8.0]);
    doorway()
        .mover(
            "battened",
            &[door([0.0, 0.0, 1.0, 0.0]), batten(20.0), batten(80.0)],
        )
        .warns(&["battened"], 1);

    slotted_lintel()
        .mover("slotted", &[in_slot(1.0)])
        .warns(&["slotted"], 1);

    // Two units in front of the wall, over its opening's sides and top.
    doorway()
        .mover(
            "in_front",
            &[([-4.0, -10.0, 1.0], [W + 4.0, -2.0, H + 4.0])],
        )
        .warns(&["in_front"], 1);
}

#[test]
fn a_gap_no_wider_than_parse_noise_is_not_reported_as_zero() {
    let doors = DoorGaps {
        mover_index: 0,
        gaps: vec![Gap {
            toward: DVec3::NEG_Y,
            width_m: 2.0e-5,
            at: DVec3::ZERO,
        }],
    };
    let warning = warning(&doors, "door", MapFormat::IdTech2);
    assert!(warning.contains("under 0.01 below it near"), "{warning}");
}

#[test]
fn two_doors_in_one_doorway_each_warn() {
    // Front and back of a wall 24 thick, both a unit off the floor.
    let deep = |x: [f64; 2], z: [f64; 2]| ([x[0], 0.0, z[0]], [x[1], 24.0, z[1]]);
    let doorway = rooms().solids(&[
        deep([-256.0, 0.0], [0.0, CEILING]),
        deep([W, 320.0], [0.0, CEILING]),
        deep([0.0, W], [H, CEILING]),
    ]);
    let leaf = |y: f64, below: f64| [([0.0, y, below], [W, y + 6.0, H])];
    doorway
        .clone()
        .mover("front", &leaf(2.0, 1.0))
        .mover("back", &leaf(16.0, 1.0))
        .warns(&["front", "back"], 1);
    // One that meets the floor hides the room for both.
    doorway
        .mover("front", &leaf(2.0, 1.0))
        .mover("back", &leaf(16.0, 0.0))
        .is_silent();
}

/// An eight-sided hatch in a matching hole 64 square, its corners cut 19
/// along each side, `clear` units clear of the hole all round.
fn eight_sided(clear: f64) -> Scene {
    let [front, back] = WALL;
    let (size, cut) = (64.0, 19.0);
    // How far a corner slides along its straight side as both sides move in.
    let slid = clear * (std::f64::consts::SQRT_2 - 1.0);
    let (near, far) = (clear, size - clear);
    let (low, high) = (cut + slid, size - cut - slid);
    rooms()
        .solid([-256.0, front, 0.0], [0.0, back, CEILING])
        .solid([size, front, 0.0], [320.0, back, CEILING])
        .solid([0.0, front, size], [size, back, CEILING])
        .outlined_solid(&[[0.0, 0.0], [cut, 0.0], [0.0, cut]])
        .outlined_solid(&[[size - cut, 0.0], [size, 0.0], [size, cut]])
        .outlined_solid(&[[size, size - cut], [size, size], [size - cut, size]])
        .outlined_solid(&[[0.0, size - cut], [cut, size], [0.0, size]])
        .outlined_mover(
            "hatch",
            &[
                [low, near],
                [high, near],
                [far, low],
                [far, high],
                [high, far],
                [low, far],
                [near, high],
                [near, low],
            ],
        )
}

#[test]
fn a_door_of_any_outline_is_judged_upright_and_straight_across_its_gaps() {
    eight_sided(0.0).is_silent();
    // Three units wide on the slant too, though 4.24 along either axis.
    for turn in [0.0, EIGHTH_TURN] {
        let warnings = eight_sided(3.0).warnings(turn);
        assert_eq!(warnings.len(), 1, "turned {turn}");
        let gaps = warnings[0].matches(" near (").count();
        assert_eq!(gaps, 4, "{warnings:?}");
        let widths = ["3 below", "3 above"].map(|gap| warnings[0].contains(gap));
        assert_eq!(widths, [true; 2], "{warnings:?}");
        assert_eq!(warnings[0].matches("3 on its").count(), 2, "{warnings:?}");
    }
    eight_sided(4.0).is_silent();

    // A leaf whose sides both lean 16 over its height, in a frame to match.
    let leaning = |below: f64| {
        let lean = |z: f64| 16.0 * z / H;
        let [front, back] = WALL;
        rooms()
            .solid([-256.0, front, 0.0], [0.0, back, CEILING])
            .solid([48.0, front, 0.0], [320.0, back, CEILING])
            .solid([0.0, front, H], [48.0, back, CEILING])
            .outlined_solid(&[[0.0, 0.0], [16.0, H], [0.0, H]])
            .outlined_solid(&[[32.0, 0.0], [48.0, 0.0], [48.0, H]])
            .outlined_mover(
                "leaf",
                &[
                    [lean(below), below],
                    [32.0 + lean(below), below],
                    [48.0, H],
                    [16.0, H],
                ],
            )
    };
    leaning(0.0).is_silent();
    leaning(1.0).warns(&["leaf"], 1);
}

#[test]
fn only_the_near_part_of_a_wall_running_across_the_view_bounds_the_doorway() {
    // A wall that starts at one jamb and crosses behind the whole doorway.
    let mut scene = hung([0.0, 0.0, 1.0, 0.0]);
    scene.prisms.push((
        vec![[0.0, 16.0], [200.0, 216.0], [189.0, 227.0], [-11.0, 27.0]],
        [0.0, CEILING],
    ));
    scene.warns(&["door"], 1);
}

#[test]
fn a_door_deeper_than_tall_with_a_unit_clear_all_round_warns_once() {
    let depth = 256.0;
    // A wall across the room in front, nearer than the block is deep.
    let scene = rooms()
        .solid([-256.0, -216.0, 0.0], [320.0, -200.0, CEILING])
        .solid([-256.0, 0.0, 0.0], [0.0, depth, 160.0])
        .solid([200.0, 0.0, 0.0], [320.0, depth, 160.0])
        .solid([0.0, 0.0, 144.0], [200.0, depth, 160.0])
        .mover("block", &[([1.0, 0.0, 1.0], [199.0, depth, 143.0])]);
    scene.warns(&["block"], 4);
    // Pushed back into the room behind, it is still no door drawn aside.
    scene.sliding([0.0, depth]).warns(&["block"], 4);
}

#[test]
fn a_block_square_in_plan_warns_whichever_way_it_faces() {
    // 64 square, its middle in a wall 16 thick, a unit off the floor.
    let square = ([0.0, -24.0, 1.0], [W, 40.0, H]);
    doorway().mover("block", &[square]).warns(&["block"], 1);
    let scene = doorway();
    let mut across = Scene::default();
    let turned = |&(min, max): &Box3| ([min[1], min[0], min[2]], [max[1], max[0], max[2]]);
    across.solids = scene.solids.iter().map(turned).collect();
    across
        .mover("block", &[turned(&square)])
        .warns(&["block"], 1);
}

#[test]
fn a_door_with_tapered_faces_warns() {
    let mut scene = doorway();
    let tapered = vec![[0.0, 4.0], [W, 6.0], [W, 10.0], [0.0, 12.0]];
    scene.prism_movers.push(("tapered", tapered, [1.0, H]));
    scene.warns(&["tapered"], 1);
}

#[test]
fn a_wedge_is_as_wide_as_its_mouth() {
    // A flush door with one upper corner cut at 45°, `cut` along each side.
    let bevelled = |cut: f64| {
        doorway().outlined_mover(
            "bevelled",
            &[[0.0, 0.0], [W, 0.0], [W, H], [cut, H], [0.0, H - cut]],
        )
    };
    bevelled(5.0).warns(&["bevelled"], 1);
    for cut in [6.0, 8.0, 10.0, 16.0] {
        bevelled(cut).is_silent();
    }
}

#[test]
fn three_units_reads_as_a_gap_and_four_as_an_opening() {
    hung([0.0, 0.0, 3.0, 0.0]).warns(&["door"], 1);
    hung([0.0, 0.0, 4.0, 0.0]).is_silent();
}

/// A door standing in the middle of a wall 40 thick, its edges 6 units
/// inside a groove 8 units clear of each face, round both jambs and the
/// lintel.
fn grooved(below: f64) -> Scene {
    let (wall, groove) = ([0.0, 40.0], [8.0, 32.0]);
    let slab = |x: [f64; 2], y: [f64; 2], z: [f64; 2]| ([x[0], y[0], z[0]], [x[1], y[1], z[1]]);
    rooms()
        .solids(&[
            // Either side of the groove, then the groove's far end.
            slab([-256.0, 0.0], [wall[0], groove[0]], [0.0, CEILING]),
            slab([-256.0, 0.0], [groove[1], wall[1]], [0.0, CEILING]),
            slab([-256.0, -8.0], groove, [0.0, CEILING]),
            slab([W, 320.0], [wall[0], groove[0]], [0.0, CEILING]),
            slab([W, 320.0], [groove[1], wall[1]], [0.0, CEILING]),
            slab([W + 8.0, 320.0], groove, [0.0, CEILING]),
            slab([0.0, W], [wall[0], groove[0]], [H, CEILING]),
            slab([0.0, W], [groove[1], wall[1]], [H, CEILING]),
            slab([-8.0, W + 8.0], groove, [H + 8.0, CEILING]),
        ])
        .mover(
            "grooved",
            &[([-6.0, 16.0, below], [W + 6.0, 24.0, H + 6.0])],
        )
}

#[test]
fn clearance_on_a_doors_faces_is_no_gap_and_hides_none() {
    grooved(1.0).warns(&["grooved"], 1);
    grooved(0.0).is_silent();
    pocket_leaves(8.0, 1.0).warns(&["left", "right"], 1);
}

// ---- what never warns ----

#[test]
fn a_flush_door_is_silent() {
    hung([0.0; 4]).is_silent();
    doorway().mover("quartered", &quartered(0.0)).is_silent();
    slotted_lintel()
        .mover("slotted", &[in_slot(0.0)])
        .is_silent();
    let trim = ([0.0, 2.0, 0.0], [W, 4.0, 6.0]);
    doorway().mover("trimmed", &[FLUSH, trim]).is_silent();
}

#[test]
fn a_flush_door_beside_a_small_vent_is_silent() {
    // A vent 2 units wide and 4 tall, 1 unit of wall between it and the door.
    let [front, back] = WALL;
    rooms()
        .solid([-256.0, front, 0.0], [-3.0, back, CEILING])
        .solid([-1.0, front, 0.0], [0.0, back, CEILING])
        .solid([-3.0, front, 0.0], [-1.0, back, 40.0])
        .solid([-3.0, front, 44.0], [-1.0, back, CEILING])
        .solid([W, front, 0.0], [320.0, back, CEILING])
        .solid([0.0, front, H], [W, back, CEILING])
        .mover("door", &[FLUSH])
        .is_silent();
}

#[test]
fn a_door_drawn_open_is_silent() {
    // Up into a slot over the doorway, then aside into a pocket, most of them
    // a unit short of the floor once closed.
    let [front, back] = WALL;
    let (near, far) = (2.0, 14.0);
    let tall = 240.0;
    Scene::default()
        .solid([-256.0, -256.0, -16.0], [320.0, 512.0, 0.0])
        .solid([-256.0, -256.0, tall], [320.0, 512.0, tall + 16.0])
        .solid([-256.0, front, 0.0], [0.0, back, tall])
        .solid([W, front, 0.0], [320.0, back, tall])
        .solid([0.0, front, H], [W, near, tall])
        .solid([0.0, far, H], [W, back, tall])
        .mover("raised", &[([0.0, 4.0, H + 1.0], [W, 12.0, 2.0 * H])])
        .is_silent();

    // Pockets a little and a lot deeper than the door, on either side.
    for (spare, below) in [(6.0, 1.0), (16.0, 1.0), (16.0, 0.0), (56.0, 1.0)] {
        for side in [1.0, -1.0] {
            // The scene drawn with its pocket at -x, or mirrored.
            let mirrored = |x: f64| if side > 0.0 { x } else { W - x };
            let slab = |x: [f64; 2], y: [f64; 2], z: [f64; 2]| {
                let x = x.map(mirrored);
                ([x[0].min(x[1]), y[0], z[0]], [x[0].max(x[1]), y[1], z[1]])
            };
            let end = -W - spare;
            rooms()
                .solids(&[
                    slab([-256.0, end], WALL, [0.0, CEILING]),
                    slab([end, 0.0], [front, near], [0.0, CEILING]),
                    slab([end, 0.0], [far, back], [0.0, CEILING]),
                    slab([end, 0.0], [near, far], [H, CEILING]),
                    slab([W, 320.0], WALL, [0.0, CEILING]),
                    slab([0.0, W], WALL, [H, CEILING]),
                ])
                .mover("aside", &[slab([-W - 2.0, -2.0], [4.0, 12.0], [below, H])])
                .sliding([side * (W + 2.0), 0.0])
                .is_silent();

            // A block 64 square in a wall 72 thick, drawn aside the same way.
            let wall = [0.0, 72.0];
            rooms()
                .solids(&[
                    slab([-256.0, end], wall, [0.0, CEILING]),
                    slab([end, 0.0], [0.0, 2.0], [0.0, CEILING]),
                    slab([end, 0.0], [70.0, 72.0], [0.0, CEILING]),
                    slab([end, 0.0], [2.0, 70.0], [H, CEILING]),
                    slab([W, 320.0], wall, [0.0, CEILING]),
                    slab([0.0, W], wall, [H, CEILING]),
                ])
                .mover("block", &[slab([-W - 2.0, -2.0], [4.0, 68.0], [below, H])])
                .sliding([side * (W + 2.0), 0.0])
                .is_silent();
        }
    }
}

#[test]
fn a_mover_seen_through_between_its_own_parts_is_silent() {
    // A unit clear of the frame all round.
    let (min, max) = door([1.0; 4]);
    let part = |x: [f64; 2], z: [f64; 2]| ([x[0], min[1], z[0]], [x[1], max[1], z[1]]);
    let (across, tall) = ([min[0], max[0]], [min[2], max[2]]);

    let mut portcullis: Vec<Box3> = (0..7)
        .map(|bar| min[0] + 9.0 * f64::from(bar) + 2.0)
        .map(|x| part([x, x + 4.0], tall))
        .collect();
    portcullis.push(part(across, [20.0, 24.0]));
    portcullis.push(part(across, [90.0, 94.0]));
    doorway().mover("portcullis", &portcullis).is_silent();

    let window = [
        part(across, [min[2], 60.0]),
        part(across, [76.0, max[2]]),
        part([min[0], 24.0], [60.0, 76.0]),
        part([40.0, max[0]], [60.0, 76.0]),
    ];
    doorway().mover("windowed", &window).is_silent();

    // A car open at both ends, in a shaft between two doorways.
    let car = |x: [f64; 2], z: [f64; 2]| ([x[0], 1.0, z[0]], [x[1], 95.0, z[1]]);
    rooms()
        .solid([-256.0, 0.0, 0.0], [0.0, 96.0, CEILING])
        .solid([96.0, 0.0, 0.0], [320.0, 96.0, CEILING])
        .solid([0.0, 0.0, H], [96.0, 96.0, CEILING])
        .mover(
            "car",
            &[
                car([1.0, 95.0], [1.0, 5.0]),
                car([1.0, 95.0], [107.0, 111.0]),
                car([1.0, 5.0], [5.0, 107.0]),
                car([91.0, 95.0], [5.0, 107.0]),
            ],
        )
        .is_silent();
}

#[test]
fn a_wide_gap_on_any_side_reads_as_open() {
    hung([0.0, 8.0, 0.0, 0.0]).is_silent();
    hung([0.0, 8.0, 1.0, 0.0]).is_silent();
}

#[test]
fn leaves_of_one_doorway_bound_each_other() {
    let leaf = |x: [f64; 2]| [([x[0], 4.0, 0.0], [x[1], 12.0, H])];
    doorway()
        .mover("left", &leaf([0.0, 31.0]))
        .mover("right", &leaf([32.0, W]))
        .warns(&["left", "right"], 1);
    doorway()
        .mover("left", &leaf([0.0, 32.0]))
        .mover("right", &leaf([32.0, W]))
        .is_silent();
    pocket_leaves(2.0, 0.0).is_silent();
    pocket_leaves(2.0, 1.0).warns(&["left", "right"], 1);
}

/// Two leaves meeting mid-doorway, each with its outer edge still 4 units
/// inside the pocket it slides into, `clearance` clear of the pocket's faces
/// and `below` clear of the floor.
fn pocket_leaves(clearance: f64, below: f64) -> Scene {
    let pocket = [8.0, 16.0 + 2.0 * clearance];
    let back = pocket[1] + 8.0;
    let mut scene = rooms().solid([0.0, 0.0, H], [W, back, CEILING]);
    for [outer, end, jamb] in [[-256.0, -40.0, 0.0], [320.0, W + 40.0, W]] {
        let between = |a: f64, b: f64| (a.min(b), a.max(b));
        let (x0, x1) = between(outer, jamb);
        let (e0, e1) = between(outer, end);
        let (p0, p1) = between(end, jamb);
        scene = scene.solids(&[
            ([x0, 0.0, 0.0], [x1, pocket[0], CEILING]),
            ([x0, pocket[1], 0.0], [x1, back, CEILING]),
            ([e0, pocket[0], 0.0], [e1, pocket[1], CEILING]),
            ([p0, pocket[0], H], [p1, pocket[1], CEILING]),
        ]);
    }
    let y = [pocket[0] + clearance, pocket[1] - clearance];
    scene
        .mover("left", &[([-4.0, y[0], below], [32.0, y[1], H])])
        .mover("right", &[([32.0, y[0], below], [W + 4.0, y[1], H])])
}

#[test]
fn a_lift_in_its_shaft_and_a_free_standing_panel_are_silent() {
    // A platform a unit clear of a shaft with one landing, docked there.
    rooms()
        .solid([-256.0, 0.0, 0.0], [0.0, 96.0, CEILING])
        .solid([96.0, 0.0, 0.0], [320.0, 96.0, CEILING])
        .solid([-256.0, 96.0, 0.0], [320.0, 112.0, CEILING])
        .mover("lift", &[([1.0, 1.0, 1.0], [95.0, 95.0, 9.0])])
        .is_silent();
    // A closed car filling a shaft whose landing is narrower than it.
    rooms()
        .solid([-256.0, 0.0, 0.0], [0.0, 96.0, CEILING])
        .solid([96.0, 0.0, 0.0], [320.0, 96.0, CEILING])
        .solid([-256.0, 96.0, 0.0], [320.0, 112.0, CEILING])
        .solid([-256.0, -16.0, 0.0], [16.0, 0.0, CEILING])
        .solid([80.0, -16.0, 0.0], [320.0, 0.0, CEILING])
        .mover("closed_car", &[([1.0, 1.0, 1.0], [95.0, 95.0, H])])
        .is_silent();

    rooms()
        .mover("panel", &[door([0.0, 0.0, 1.0, 0.0])])
        .is_silent();
}

#[test]
fn a_see_through_door_or_frame_is_silent() {
    // An opaque door a unit off the floor, then the same with one brush at a
    // time worn as a fence: the door, a jamb, or the floor of both rooms.
    let mut map = MapText::new();
    let brush = |b: &Box3| prism_brush(&plan(b), [b.0[2], b.1[2]], |p| p);
    map.solid_brushes(doorway().solids.iter().map(brush).collect());
    map.mover_brushes(
        "door",
        &[brush(&door([0.0, 0.0, 1.0, 0.0]))],
        [DVec3::new(32.0, 8.0, 56.0), DVec3::new(32.0, 8.0, 184.0)],
    );
    let warned = |wear: &dyn Fn(&mut MapData)| {
        let mut map_data = map.parse();
        wear(&mut map_data);
        let is_fence = |brush: &BrushVolume| brush.sides[0].texture == "fence";
        check(
            &map_data.brush_volumes,
            &map_data.kinematic_movers,
            is_fence,
        )
        .len()
    };
    let fence = |brush: &mut BrushVolume| brush.sides[0].texture = "fence".into();
    let [floor, jamb] = [0, 2];

    assert_eq!(warned(&|_| ()), 1);
    assert_eq!(
        warned(&|map| fence(&mut map.kinematic_movers[0].brush_volumes[0])),
        0
    );
    assert_eq!(warned(&|map| fence(&mut map.brush_volumes[floor])), 0);
    assert_eq!(warned(&|map| fence(&mut map.brush_volumes[jamb])), 0);
}

#[test]
fn a_mover_that_never_travels_is_not_judged() {
    let mut map = MapText::new();
    let brush = |b: &Box3| prism_brush(&plan(b), [b.0[2], b.1[2]], |p| p);
    map.solid_brushes(doorway().solids.iter().map(brush).collect());
    map.mover_brushes(
        "door",
        &[brush(&door([0.0, 0.0, 1.0, 0.0]))],
        [DVec3::new(32.0, 8.0, 56.0), DVec3::new(32.0, 8.0, 184.0)],
    );
    let map_data = map.parse();
    let judged =
        |movers: &[MapKinematicMover]| check(&map_data.brush_volumes, movers, |_| false).len();
    assert_eq!(judged(&map_data.kinematic_movers), 1);
    let mut still = map_data.kinematic_movers.clone();
    still[0].nodes.truncate(1);
    assert_eq!(judged(&still), 0);
}

#[test]
fn a_slanted_gap_is_measured_between_its_slanted_edges() {
    // A door with its upper corner cut at 45°, and a frame cut to match a
    // unit off it: no gap runs along an axis.
    let outline = |owner, corners: &[[f64; 2]]| {
        Outline::new(owner, corners.iter().map(|&c| DVec2::from(c)).collect()).unwrap()
    };
    let view = |frame_corner: f64| View {
        through: DVec3::Z,
        plane: [DVec3::X, DVec3::Y],
        depth: 0.0,
        face: Rect {
            min: DVec2::ZERO,
            max: DVec2::new(1.0, 2.0),
        },
        outlines: vec![
            outline(
                Owner::Mover,
                &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.5], [0.5, 2.0], [0.0, 2.0]],
            ),
            outline(
                Owner::Bound,
                &[[-1.0, -1.0], [2.0, -1.0], [2.0, 0.0], [-1.0, 0.0]],
            ),
            outline(
                Owner::Bound,
                &[[-1.0, 2.0], [2.0, 2.0], [2.0, 3.0], [-1.0, 3.0]],
            ),
            outline(
                Owner::Bound,
                &[[-1.0, 0.0], [0.0, 0.0], [0.0, 2.0], [-1.0, 2.0]],
            ),
            outline(
                Owner::Bound,
                &[[1.0, 0.0], [2.0, 0.0], [2.0, 2.0], [1.0, 2.0]],
            ),
            outline(
                Owner::Bound,
                &[[1.0, frame_corner], [1.0, 2.0], [frame_corner - 1.0, 2.0]],
            ),
        ],
    };
    assert!(view(1.5).gaps().is_none(), "flush along the slant");
    let gaps = view(1.52).gaps().expect("a gap along the slant");
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    let straight_across = 0.02 / std::f64::consts::SQRT_2;
    assert!(
        (gaps[0].width_m - straight_across).abs() < 1.0e-9,
        "{gaps:?}"
    );
}
