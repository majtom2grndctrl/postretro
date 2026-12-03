// Occluder-tier score over occluding sections: a wall built from many brushes
// shapes cells as the same wall built from one.
// See: context/lib/build_pipeline.md §Compiler pipeline

use glam::DVec3;

use super::classification_test_fixtures::{TierBuild, classification};
use crate::map_data::BrushVolume;
use crate::partition::occluder_classify::test_fixtures::{box_brush, hall};
use crate::partition::occluder_classify::{OccluderClassification, OccluderVerdict};
use crate::partition::occluder_cluster::test_fixtures::facade_rects;

/// The hall every row stands in is this wide along x and this tall.
const HALL_WIDTH_M: f64 = 40.0;
const HALL_HEIGHT_M: f64 = 25.0;

/// Hall depths along z. At `REJECT_DEPTH_M` the crossing plane's slice is
/// only a little larger than the wall's own face's, so its slice credit
/// carries it when it cuts nothing counted and loses when it pays one
/// spanning unit; at `ACCEPT_DEPTH_M` its credit carries it either way.
const REJECT_DEPTH_M: f64 = 48.0;
const ACCEPT_DEPTH_M: f64 = 60.0;

/// The wall: centred along x, `WALL_HEIGHT_M` tall, its slab
/// `WALL_DEPTH_M` deep halfway along the hall. Bays of the 100-bay wall
/// stay wider than the slab, so their broad faces are the wall's.
const WALL_LENGTH_M: f64 = 36.0;
const WALL_HEIGHT_M: f64 = 15.0;
const WALL_DEPTH_M: f64 = 0.3;

/// The crossing occluder runs along z this long, past
/// `OCCLUDER_ABSOLUTE_LENGTH_M` so it occludes alone whatever the wall's
/// openings let through, and stops this far short of the wall.
const CROSSING_LENGTH_M: f64 = 20.5;
const CROSSING_GAP_M: f64 = 2.0;

/// Bay counts each cut-wall row runs.
const BAY_COUNTS: [usize; 2] = [2, 100];

/// How far behind the wall's far face the points stand, and how far either
/// side of the crossing plane.
const BEHIND_M: f64 = 5.0;
const ASIDE_M: f64 = 1.0;

/// Eye height of every point.
const EYE_M: f64 = 1.5;

/// Where the crossing plane runs through a cut wall.
#[derive(Debug, Clone, Copy)]
enum Crossing {
    /// Through the middle of a bay.
    ThroughBay,
    /// Along the seam between two bays.
    Seam,
}

/// Whether the one-brush wall's score accepts the crossing plane before the
/// wall's own face parts the space behind the wall from the occluder's.
#[derive(Debug, Clone, Copy)]
enum Outcome {
    Rejects,
    Accepts,
}

impl Outcome {
    const ALL: [Outcome; 2] = [Outcome::Rejects, Outcome::Accepts];

    fn hall_depth(self) -> f64 {
        match self {
            Outcome::Rejects => REJECT_DEPTH_M,
            Outcome::Accepts => ACCEPT_DEPTH_M,
        }
    }
}

/// A hall holding a wall, as cut brushes and as one brush, and on the near
/// side a second occluder whose plane crosses the wall.
struct Scene {
    name: String,
    /// The hall and the crossing occluder, then the cut wall's brushes.
    cut: Vec<BrushVolume>,
    /// The hall and the crossing occluder, then the one-brush wall.
    one: Vec<BrushVolume>,
    /// Index of the first wall brush in both; the crossing occluder is just
    /// before it.
    wall: usize,
    /// Two points behind the wall, either side of the crossing plane.
    behind: (DVec3, DVec3),
    /// A point in front of the wall, beside the crossing occluder's end.
    front: DVec3,
}

impl Scene {
    /// The hall, the crossing occluder at `crossing_x`, and `wall_brushes`
    /// and `one_brush` after it. The occluder stands on the near side of a
    /// wall whose slab starts at `wall_z`, its +x face on `crossing_x`.
    fn new(
        name: String,
        hall_depth: f64,
        crossing_x: f64,
        wall_z: f64,
        cut_wall: Vec<BrushVolume>,
        one_wall: Vec<BrushVolume>,
    ) -> Self {
        let mut base = hall(DVec3::new(HALL_WIDTH_M, HALL_HEIGHT_M, hall_depth));
        base.push(box_brush(
            DVec3::new(
                crossing_x - WALL_DEPTH_M,
                0.0,
                wall_z - CROSSING_GAP_M - CROSSING_LENGTH_M,
            ),
            DVec3::new(crossing_x, WALL_HEIGHT_M, wall_z - CROSSING_GAP_M),
        ));
        let wall = base.len();
        let cut = base.iter().cloned().chain(cut_wall).collect();
        let one = base.into_iter().chain(one_wall).collect();
        let behind_z = wall_z + WALL_DEPTH_M + BEHIND_M;
        Self {
            name,
            cut,
            one,
            wall,
            behind: (
                DVec3::new(crossing_x - ASIDE_M, EYE_M, behind_z),
                DVec3::new(crossing_x + ASIDE_M, EYE_M, behind_z),
            ),
            front: DVec3::new(crossing_x + 3.0 * ASIDE_M, EYE_M, wall_z - ASIDE_M),
        }
    }

    /// The crossing occluder's index.
    fn crossing(&self) -> usize {
        self.wall - 1
    }

    /// The cut wall's brushes.
    fn cut_wall(&self) -> std::ops::Range<usize> {
        self.wall..self.cut.len()
    }

    /// The one-brush version's own brushes.
    fn one_wall(&self) -> std::ops::Range<usize> {
        self.wall..self.one.len()
    }
}

/// Wall extent along x.
fn wall_span() -> (f64, f64) {
    let x0 = (HALL_WIDTH_M - WALL_LENGTH_M) / 2.0;
    (x0, x0 + WALL_LENGTH_M)
}

/// The wall's slab start along z: halfway along the hall.
fn wall_z(hall_depth: f64) -> f64 {
    hall_depth / 2.0
}

/// A wall slab from `x0` to `x1` along x at `z`.
fn wall_piece(x0: f64, x1: f64, z: f64) -> BrushVolume {
    box_brush(
        DVec3::new(x0, 0.0, z),
        DVec3::new(x1, WALL_HEIGHT_M, z + WALL_DEPTH_M),
    )
}

/// The cut-wall row: the wall cut into `bays` equal bays, the crossing plane
/// through the middle bay or along the seam left of it.
fn cut_wall(outcome: Outcome, bays: usize, crossing: Crossing) -> Scene {
    let hall_depth = outcome.hall_depth();
    let z = wall_z(hall_depth);
    let (x0, x1) = wall_span();
    let pitch = WALL_LENGTH_M / bays as f64;
    let middle = bays / 2;
    let crossing_x = match crossing {
        Crossing::ThroughBay => x0 + pitch * (middle as f64 + 0.5),
        Crossing::Seam => x0 + pitch * middle as f64,
    };
    let cut_wall = (0..bays)
        .map(|k| wall_piece(x0 + pitch * k as f64, x0 + pitch * (k + 1) as f64, z))
        .collect();
    Scene::new(
        format!("{outcome:?}: {bays} bays, crossing {crossing:?}"),
        hall_depth,
        crossing_x,
        z,
        cut_wall,
        vec![wall_piece(x0, x1, z)],
    )
}

/// Every cut-wall variant.
fn cut_wall_variants() -> Vec<(Outcome, Scene)> {
    let mut scenes = Vec::new();
    for outcome in Outcome::ALL {
        for bays in BAY_COUNTS {
            for crossing in [Crossing::ThroughBay, Crossing::Seam] {
                scenes.push((outcome, cut_wall(outcome, bays, crossing)));
            }
        }
    }
    scenes
}

/// Assert every brush of `brushes` is exempt alone and one occluding section
/// holds them all.
fn assert_one_occluding_section(
    name: &str,
    classification: &OccluderClassification,
    brushes: impl IntoIterator<Item = usize> + Clone,
) {
    for brush in brushes.clone() {
        assert_ne!(
            classification.verdicts[brush],
            OccluderVerdict::Occludes,
            "{name}: brush {brush} occludes alone"
        );
    }
    let holding = classification
        .clusters
        .iter()
        .flat_map(|cluster| &cluster.sections)
        .filter(|section| {
            section.occludes
                && brushes
                    .clone()
                    .into_iter()
                    .all(|brush| section.members.contains(&brush))
        })
        .count();
    assert_eq!(holding, 1, "{name}: occluding sections holding every piece");
}

/// Assert each of `brushes` occludes alone.
fn assert_occlude_alone(
    name: &str,
    classification: &OccluderClassification,
    brushes: impl IntoIterator<Item = usize>,
) {
    for brush in brushes {
        assert_eq!(
            classification.verdicts[brush],
            OccluderVerdict::Occludes,
            "{name}: brush {brush} does not occlude alone"
        );
    }
}

/// True when `a` and `b` locate to one cell.
fn share_cell(build: &TierBuild, (a, b): (DVec3, DVec3)) -> bool {
    build.cell_at(a) == build.cell_at(b)
}

/// Assert the one-brush build keeps `pair` whole where its score rejects the
/// crossing plane and parts it where it accepts, and the cut build matches.
fn assert_cut_matches_one(
    name: &str,
    outcome: Outcome,
    cut: &TierBuild,
    one: &TierBuild,
    pair: (DVec3, DVec3),
) {
    let one_shares = share_cell(one, pair);
    match outcome {
        Outcome::Rejects => assert!(one_shares, "{name}: the one-brush build parts {pair:?}"),
        Outcome::Accepts => assert!(!one_shares, "{name}: the one-brush build keeps {pair:?}"),
    }
    assert_eq!(
        share_cell(cut, pair),
        one_shares,
        "{name}: the cut build shares {pair:?} unlike the one-brush build"
    );
}

#[test]
fn cut_wall_parts_points_behind_it_as_the_one_brush_wall_does() {
    for (outcome, scene) in cut_wall_variants() {
        let name = &scene.name;
        let cut_class = classification(&scene.cut);
        let one_class = classification(&scene.one);
        assert_one_occluding_section(name, &cut_class, scene.cut_wall());
        assert_occlude_alone(name, &one_class, scene.one_wall());
        assert_occlude_alone(name, &cut_class, [scene.crossing()]);
        assert_occlude_alone(name, &one_class, [scene.crossing()]);

        let cut = TierBuild::classified(&scene.cut);
        let one = TierBuild::classified(&scene.one);
        assert_cut_matches_one(name, outcome, &cut, &one, scene.behind);
    }
}

#[test]
fn cut_wall_parts_its_two_sides() {
    for (_, scene) in cut_wall_variants() {
        let build = TierBuild::classified(&scene.cut);
        for behind in [scene.behind.0, scene.behind.1] {
            assert_ne!(
                build.cell_at(scene.front),
                build.cell_at(behind),
                "{}: {} and {behind} share a cell",
                scene.name,
                scene.front
            );
        }
    }
}

#[test]
fn cut_wall_brush_order_changes_no_cell_or_portal() {
    for (_, scene) in cut_wall_variants() {
        let mut reordered = scene.cut.clone();
        reordered.reverse();
        let mid = reordered.len() / 2;
        reordered.rotate_left(mid);
        let build = TierBuild::classified(&scene.cut);
        let rebuilt = TierBuild::classified(&reordered);
        assert_eq!(
            build.interior_cells_and_portals(),
            rebuilt.interior_cells_and_portals(),
            "{}: (interior cells, runtime portals) as authored vs reordered",
            scene.name
        );
        let points = [scene.front, scene.behind.0, scene.behind.1];
        for (i, &a) in points.iter().enumerate() {
            for &b in &points[i + 1..] {
                assert_eq!(
                    share_cell(&build, (a, b)),
                    share_cell(&rebuilt, (a, b)),
                    "{}: {a} and {b} share cells differently once reordered",
                    scene.name
                );
            }
        }
    }
}

// ---- facade with windows ----

/// A strip facade with windows in place of the cut wall, the crossing plane
/// through a window; the one-brush version fills the windows.
fn windowed_facade(outcome: Outcome) -> Scene {
    let hall_depth = outcome.hall_depth();
    let z = wall_z(hall_depth);
    let (x0, x1) = wall_span();
    let strips: Vec<BrushVolume> = facade_rects(WALL_LENGTH_M, WALL_HEIGHT_M)
        .into_iter()
        .map(|[a0, a1, y0, y1]| {
            box_brush(
                DVec3::new(x0 + a0, y0, z),
                DVec3::new(x0 + a1, y1, z + WALL_DEPTH_M),
            )
        })
        .collect();
    // The window nearest the middle of the facade, by its centre.
    let window = crate::partition::occluder_cluster::test_fixtures::facade_windows(
        WALL_LENGTH_M,
        WALL_HEIGHT_M,
    )
    .into_iter()
    .min_by(|a, b| {
        let mid = |w: &[f64; 4]| ((w[0] + w[1]) / 2.0 - WALL_LENGTH_M / 2.0).abs();
        mid(a).total_cmp(&mid(b))
    })
    .expect("the facade has windows");
    // The occluder's two planes both lie inside the window's span.
    let crossing_x = x0 + (window[0] + window[1] + WALL_DEPTH_M) / 2.0;
    assert!(crossing_x - WALL_DEPTH_M > x0 + window[0] && crossing_x < x0 + window[1]);
    Scene::new(
        format!("{outcome:?}: windowed facade"),
        hall_depth,
        crossing_x,
        z,
        strips,
        vec![wall_piece(x0, x1, z)],
    )
}

#[test]
fn facade_crossing_through_a_window_bounds_cells_as_the_filled_facade() {
    for outcome in Outcome::ALL {
        let scene = windowed_facade(outcome);
        let name = &scene.name;
        let cut_class = classification(&scene.cut);
        let one_class = classification(&scene.one);
        assert_one_occluding_section(name, &cut_class, scene.cut_wall());
        assert_occlude_alone(name, &one_class, scene.one_wall());
        assert_occlude_alone(name, &cut_class, [scene.crossing()]);

        let cut = TierBuild::classified(&scene.cut);
        let one = TierBuild::classified(&scene.one);
        assert_cut_matches_one(name, outcome, &cut, &one, scene.behind);
    }
}

// ---- L of two cut-wall arms ----

/// Bays in each arm of the L.
const L_ARM_BAYS: usize = 4;

/// Length of the L's second arm, running back from the first arm's -x end.
const L_SECOND_ARM_M: f64 = 16.0;

/// An L: the cut wall's arm along x, and a second arm along z from its -x
/// end, running behind it; the crossing plane crosses the first arm through
/// a bay. The one-brush version builds each arm as one brush.
fn cut_wall_l(outcome: Outcome) -> (Scene, [std::ops::Range<usize>; 2], (DVec3, DVec3)) {
    let hall_depth = outcome.hall_depth();
    let z = wall_z(hall_depth);
    let (x0, x1) = wall_span();
    let pitch = WALL_LENGTH_M / L_ARM_BAYS as f64;
    let crossing_x = x0 + pitch * (L_ARM_BAYS as f64 / 2.0 + 0.5);
    let second = |z0: f64, z1: f64| {
        box_brush(
            DVec3::new(x0, 0.0, z0),
            DVec3::new(x0 + WALL_DEPTH_M, WALL_HEIGHT_M, z1),
        )
    };
    let back = z + WALL_DEPTH_M;
    let second_pitch = L_SECOND_ARM_M / L_ARM_BAYS as f64;
    let cut_wall: Vec<BrushVolume> = (0..L_ARM_BAYS)
        .map(|k| wall_piece(x0 + pitch * k as f64, x0 + pitch * (k + 1) as f64, z))
        .chain((0..L_ARM_BAYS).map(|k| {
            second(
                back + second_pitch * k as f64,
                back + second_pitch * (k + 1) as f64,
            )
        }))
        .collect();
    let one_wall = vec![wall_piece(x0, x1, z), second(back, back + L_SECOND_ARM_M)];
    let scene = Scene::new(
        format!("{outcome:?}: L of cut-wall arms"),
        hall_depth,
        crossing_x,
        z,
        cut_wall,
        one_wall,
    );
    let arms = [
        scene.wall..scene.wall + L_ARM_BAYS,
        scene.wall + L_ARM_BAYS..scene.wall + 2 * L_ARM_BAYS,
    ];
    // Either side of the second arm, behind the first.
    let beside = scene.behind.0.z;
    let across_second = (
        DVec3::new(x0 / 2.0, EYE_M, beside),
        DVec3::new(x0 + WALL_DEPTH_M + ASIDE_M, EYE_M, beside),
    );
    (scene, arms, across_second)
}

#[test]
fn l_of_cut_walls_bounds_cells_as_two_single_brushes() {
    for outcome in Outcome::ALL {
        let (scene, arms, across_second) = cut_wall_l(outcome);
        let name = &scene.name;
        let cut_class = classification(&scene.cut);
        let one_class = classification(&scene.one);
        for arm in arms {
            assert_one_occluding_section(name, &cut_class, arm);
        }
        assert_occlude_alone(name, &one_class, scene.one_wall());
        assert_occlude_alone(name, &cut_class, [scene.crossing()]);

        let cut = TierBuild::classified(&scene.cut);
        let one = TierBuild::classified(&scene.one);
        for (a, b) in [(scene.front, scene.behind.0), across_second] {
            assert_ne!(
                cut.cell_at(a),
                cut.cell_at(b),
                "{name}: {a} and {b} share a cell across an arm"
            );
        }
        assert_cut_matches_one(name, outcome, &cut, &one, scene.behind);
    }
}

// ---- occluders that all occlude alone ----

/// Exempt pillars standing apart along the crossing plane, behind the wall.
/// Counted, each would make the plane pay one spanning unit, and together
/// more than `CROSS_SECTION_WEIGHT`, its largest slice credit.
const PILLARS: usize = 10;
const PILLAR_M: f64 = 0.6;
const PILLAR_HEIGHT_M: f64 = 2.0;
const PILLAR_PITCH_M: f64 = 2.5;

/// The one-brush wall where its score accepts the crossing plane, every
/// occluder occluding alone; with `pillars`, the exempt pillars too.
fn all_alone(pillars: bool) -> (Vec<BrushVolume>, Scene) {
    let scene = cut_wall(Outcome::Accepts, 2, Crossing::ThroughBay);
    let mut brushes = scene.one.clone();
    if pillars {
        let crossing_x = scene.behind.0.x + ASIDE_M;
        let z0 = wall_z(ACCEPT_DEPTH_M) + WALL_DEPTH_M + 1.0;
        brushes.extend((0..PILLARS).map(|k| {
            let z = z0 + PILLAR_PITCH_M * k as f64;
            box_brush(
                DVec3::new(crossing_x - PILLAR_M / 2.0 - WALL_DEPTH_M / 2.0, 0.0, z),
                DVec3::new(
                    crossing_x + PILLAR_M / 2.0 - WALL_DEPTH_M / 2.0,
                    PILLAR_HEIGHT_M,
                    z + PILLAR_M,
                ),
            )
        }));
    }
    (brushes, scene)
}

/// Interior cells and runtime portals of the all-alone fixture, recorded
/// from the build before occluding sections were counted.
const ALL_ALONE_CELLS_AND_PORTALS: (usize, usize) = (10, 19);

#[test]
fn all_alone_fixture_matches_the_reference() {
    let (brushes, scene) = all_alone(false);
    let classified = classification(&brushes);
    assert!(
        classified
            .clusters
            .iter()
            .flat_map(|cluster| &cluster.sections)
            .all(|section| !section.occludes),
        "no section occludes"
    );
    assert_occlude_alone(&scene.name, &classified, [scene.crossing(), scene.wall]);
    assert_eq!(
        TierBuild::classified(&brushes).interior_cells_and_portals(),
        ALL_ALONE_CELLS_AND_PORTALS
    );
}

#[test]
fn exempt_pillars_across_the_crossing_plane_leave_cells_and_portals_as_without_them() {
    let (without, _) = all_alone(false);
    let (with, _) = all_alone(true);
    let classified = classification(&with);
    for (pillar, verdict) in classified
        .verdicts
        .iter()
        .enumerate()
        .take(with.len())
        .skip(without.len())
    {
        assert_ne!(
            *verdict,
            OccluderVerdict::Occludes,
            "pillar {pillar} occludes alone"
        );
    }
    assert!(
        classified.occluding_sections().is_empty(),
        "the pillars form no occluding section"
    );
    assert_eq!(
        TierBuild::classified(&with).interior_cells_and_portals(),
        TierBuild::classified(&without).interior_cells_and_portals(),
        "(interior cells, runtime portals) with the pillars vs without"
    );
}

// ---- a tiled shell over the width limit ----

/// Tile and wall-piece size, metres: each piece is exempt alone, so the
/// floor and each outer wall occlude only as a cluster section.
const TILE_M: f64 = 6.5;

/// A sealed hall over the grid-first limit, about 4.5 pitches long and two
/// wide inside, built as a generated prefab hall is: a floor of tiles, outer
/// walls cut into pieces, one ceiling slab, and two free-standing walls long
/// enough to occlude alone.
fn tiled_hall() -> Vec<BrushVolume> {
    let pitch = crate::pipeline::runtime_cells::quake_pitch_m();
    let (tiles_x, tiles_z) = (18, 8);
    let (length, width, height) = (tiles_x as f64 * TILE_M, tiles_z as f64 * TILE_M, 12.0);
    assert!(length > 3.0 * pitch, "over the grid-first limit");
    let t = 0.5;
    let mut brushes = Vec::new();
    for i in 0..tiles_x {
        for k in 0..tiles_z {
            let (x, z) = (i as f64 * TILE_M, k as f64 * TILE_M);
            brushes.push(box_brush(
                DVec3::new(x, -t, z),
                DVec3::new(x + TILE_M, 0.0, z + TILE_M),
            ));
        }
    }
    brushes.push(box_brush(
        DVec3::new(-t, height, -t),
        DVec3::new(length + t, height + t, width + t),
    ));
    for i in 0..tiles_x {
        let x = i as f64 * TILE_M;
        brushes.push(box_brush(
            DVec3::new(x, 0.0, -t),
            DVec3::new(x + TILE_M, height, 0.0),
        ));
        brushes.push(box_brush(
            DVec3::new(x, 0.0, width),
            DVec3::new(x + TILE_M, height, width + t),
        ));
    }
    for k in 0..tiles_z {
        let z = k as f64 * TILE_M;
        brushes.push(box_brush(
            DVec3::new(-t, 0.0, z),
            DVec3::new(0.0, height, z + TILE_M),
        ));
        brushes.push(box_brush(
            DVec3::new(length, 0.0, z),
            DVec3::new(length + t, height, z + TILE_M),
        ));
    }
    // Corner posts close the shell where the cut walls meet.
    for (x, z) in [(-t, -t), (length, -t), (-t, width), (length, width)] {
        brushes.push(box_brush(
            DVec3::new(x, -t, z),
            DVec3::new(x + t, height, z + t),
        ));
    }
    brushes.push(box_brush(
        DVec3::new(8.0, 0.0, 20.0),
        DVec3::new(30.0, 7.0, 20.4),
    ));
    brushes.push(box_brush(
        DVec3::new(70.0, 0.0, 30.0),
        DVec3::new(70.4, 7.0, 51.0),
    ));
    brushes
}

#[test]
fn a_tiled_hall_over_the_width_limit_has_no_more_cells_with_sections_counted() {
    // Counting the tiled shell's sections with the cap applied last gave a
    // prefab hall more cells; with the grid applied first the shell no longer
    // reorders the hall.
    let brushes = tiled_hall();
    let classification = classification(&brushes);
    let sections = classification.occluding_sections();
    assert!(
        sections.len() >= 3,
        "the tiled floor and cut walls occlude as sections: {}",
        sections.len()
    );
    let pitch = crate::pipeline::runtime_cells::quake_pitch_m();
    let counted = TierBuild::capped(&brushes, &classification, &sections, pitch);
    let uncounted = TierBuild::capped(&brushes, &classification, &[], pitch);
    let (with, without) = (
        counted.cells.interior_cell_count(),
        uncounted.cells.interior_cell_count(),
    );
    eprintln!("tiled hall interior cells: {with} with sections counted, {without} without");
    assert!(
        with <= without,
        "{with} interior cells with sections counted against {without} without"
    );
    assert_eq!(
        (with, without),
        (26, 26),
        "tiled hall interior cells (with sections counted, without) moved from the pin"
    );
}
