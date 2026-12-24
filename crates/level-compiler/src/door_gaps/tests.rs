use glam::DVec3;

use super::*;
use crate::pipeline::runtime_cells::test_fixtures::{MapText, prism_brush};

/// A box in the doorway's own frame, map units: x across the doorway, y
/// through it, z up.
type Box3 = ([f64; 3], [f64; 3]);

/// Where the doorway's own origin stands in the map.
const AT: [f64; 2] = [512.0, 256.0];

const EIGHTH_TURN: f64 = std::f64::consts::FRAC_PI_4;

/// A doorway and its movers, built square to the map's axes or turned.
#[derive(Clone, Default)]
struct Scene {
    solids: Vec<Box3>,
    /// Upright prisms: a counter-clockwise plan, then the height range.
    prisms: Vec<(Vec<[f64; 2]>, [f64; 2])>,
    movers: Vec<(&'static str, Vec<Box3>)>,
}

fn plan(&(min, max): &Box3) -> Vec<[f64; 2]> {
    vec![
        [min[0], min[1]],
        [max[0], min[1]],
        [max[0], max[1]],
        [min[0], max[1]],
    ]
}

impl Scene {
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
        for (name, boxes) in &self.movers {
            let brushes: Vec<String> = boxes.iter().map(brush).collect();
            let [x, y] = place([32.0, 8.0]);
            let stand = DVec3::new(x, y, 64.0);
            map.mover_brushes(name, &brushes, [stand, stand + DVec3::Z * 128.0]);
        }
        let map_data = map.parse();
        assert_eq!(map_data.kinematic_movers.len(), self.movers.len());
        let doors = check(
            &map_data.brush_volumes,
            &map_data.kinematic_movers,
            &map_data.kinematic_waypoints,
        );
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
                assert!(warning.contains(&format!("`{name}`")), "{warning}");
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
            "[Compiler] Door gap: closed, kinematic_mover `door` leaves a narrow gap you can \
             see straight through, so what is behind it keeps drawing. Gaps, in map units: \
             0.5 below it near (544.5, 264, 0.25); 1 on its -x side near (512.5, 264, 56.25). \
             Extend the door or its frame until they meet, or overlap them."
        ]
    );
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
    rooms()
        .solid([-256.0, 0.0, 0.0], [0.0, depth, 160.0])
        .solid([200.0, 0.0, 0.0], [320.0, depth, 160.0])
        .solid([0.0, 0.0, 144.0], [200.0, depth, 160.0])
        .mover("block", &[([1.0, 0.0, 1.0], [199.0, depth, 143.0])])
        .warns(&["block"], 4);
}

#[test]
fn three_units_reads_as_a_gap_and_four_as_an_opening() {
    hung([0.0, 0.0, 3.0, 0.0]).warns(&["door"], 1);
    hung([0.0, 0.0, 4.0, 0.0]).is_silent();
}

/// A door standing in the middle of a wall 40 thick, its edges `overlap`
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
    // Up into a slot over the doorway, then aside into a pocket: either way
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

    rooms()
        .solid([-256.0, front, 0.0], [-W - 6.0, back, CEILING])
        .solid([-W - 6.0, front, 0.0], [0.0, near, CEILING])
        .solid([-W - 6.0, far, 0.0], [0.0, back, CEILING])
        .solid([-W - 6.0, near, H], [0.0, far, CEILING])
        .solid([W, front, 0.0], [320.0, back, CEILING])
        .solid([0.0, front, H], [W, back, CEILING])
        .mover("aside", &[([-W - 2.0, 4.0, 1.0], [-2.0, 12.0, H])])
        .is_silent();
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
fn a_mover_that_never_travels_is_not_judged() {
    let mut map = MapText::new();
    let brush = |b: &Box3| prism_brush(&plan(b), [b.0[2], b.1[2]], |p| p);
    map.solid_brushes(doorway().solids.iter().map(brush).collect());
    map.mover_brushes(
        "door",
        &[brush(&door([0.0, 0.0, 1.0, 0.0]))],
        [DVec3::new(32.0, 8.0, 56.0), DVec3::new(32.0, 8.0, 184.0)],
    );
    let mut map_data = map.parse();
    let judged = |waypoints: &[MapKinematicWaypoint]| {
        check(
            &map_data.brush_volumes,
            &map_data.kinematic_movers,
            waypoints,
        )
        .len()
    };
    assert_eq!(judged(&map_data.kinematic_waypoints), 1);
    let mut still = std::mem::take(&mut map_data.kinematic_waypoints);
    for waypoint in &mut still {
        waypoint.next.clear();
    }
    let map_data = &map_data;
    assert!(check(&map_data.brush_volumes, &map_data.kinematic_movers, &still).is_empty());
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
    assert!((gaps[0].width_m - 0.02).abs() < 1.0e-5, "{gaps:?}");
}
