// Level seam rows: a seamless seam's brushes cut its cells where open space
// runs on past them, last of the occluder tier's ranks, and the collapse keeps
// those cuts.
// See: context/lib/build_pipeline.md §Compiler pipeline

use super::collapse::{Verdict, collapse_recorded};
use super::test_fixtures::{Cells, MapText, engine};

type Box3 = ([f64; 3], [f64; 3]);

/// A hall 16 m square, one tier leaf with nothing in it.
fn hall() -> MapText {
    let mut map = MapText::new();
    map.hall([640.0, 640.0, 128.0]);
    map
}

fn with_seam(mut map: MapText, mode: &str, brush: Box3) -> Cells {
    map.brush_entity(
        "level_seam",
        &[("name", "lock"), ("target", "next"), ("mode", mode)],
        &[brush],
    );
    Cells::of(&map)
}

/// Whether the west part of the hall and a point at `x` are one cell, under a
/// seam filling the hall from its west wall to `end`.
fn shares_a_cell_with(x: f64, mode: &str, end: f64) -> bool {
    let cells = with_seam(hall(), mode, ([0.0; 3], [end, 640.0, 128.0]));
    cells.cell_at([20.0, 320.0, 60.0]) == cells.cell_at([x, 320.0, 60.0])
}

#[test]
fn a_seams_cells_end_where_its_brush_ends_in_open_space() {
    assert!(!shares_a_cell_with(310.0, "seamless", 300.0));
    assert!(shares_a_cell_with(290.0, "seamless", 300.0));
    assert!(
        shares_a_cell_with(310.0, "classic", 300.0),
        "a classic seam shapes no cell"
    );
}

#[test]
fn a_brush_drawn_a_little_short_of_a_wall_keeps_the_gap_in_the_seam() {
    // 1.27 m of open space past the brush, then 0.76 m.
    assert!(!shares_a_cell_with(630.0, "seamless", 590.0));
    assert!(shares_a_cell_with(630.0, "seamless", 610.0));
}

#[test]
fn space_off_to_one_side_of_a_brush_leaves_its_slack_whole() {
    // A corridor out of the hall, and a brush along it 16 units short of each
    // wall, which ends where the hall begins. The rock behind the walls is deeper
    // than the slack, and is no open space.
    let mut map = hall();
    map.solid([200.0, 0.0, 0.0], [640.0, 200.0, 128.0])
        .solid([200.0, 440.0, 0.0], [640.0, 640.0, 128.0]);
    let cells = with_seam(
        map,
        "seamless",
        ([200.0, 216.0, 0.0], [640.0, 424.0, 128.0]),
    );
    let corridor = cells.cell_at([400.0, 320.0, 60.0]);
    assert_eq!(corridor, cells.cell_at([400.0, 208.0, 60.0]));
    assert_eq!(corridor, cells.cell_at([400.0, 432.0, 60.0]));
    assert_ne!(corridor, cells.cell_at([100.0, 320.0, 60.0]));
}

#[test]
fn a_brushs_top_and_bottom_never_cut() {
    let cells = with_seam(hall(), "seamless", ([0.0, 0.0, 40.0], [640.0, 640.0, 60.0]));
    let at = |z| cells.cell_at([320.0, 320.0, z]);
    assert_eq!(at(50.0), at(120.0));
    assert_eq!(at(50.0), at(5.0));
}

#[test]
fn a_brush_no_player_can_stand_in_cuts_nothing() {
    // Sunk in a pillar, with the open hall ahead of each side.
    let mut map = hall();
    map.solid([300.0, 300.0, 0.0], [340.0, 340.0, 128.0]);
    let cells = with_seam(
        map,
        "seamless",
        ([310.0, 310.0, 0.0], [330.0, 330.0, 128.0]),
    );
    assert_eq!(
        cells.cell_at([100.0, 320.0, 60.0]),
        cells.cell_at([320.0, 100.0, 60.0])
    );
}

#[test]
fn a_door_cuts_before_a_seam_does() {
    // A free-standing door 60 units wide between two posts, and a brush whose
    // side runs through its middle. Cut at the door first, the doorway has
    // only 0.76 m past that side; the rooms before and behind have far more.
    let mut map = hall();
    map.solid([250.0, 320.0, 0.0], [290.0, 328.0, 128.0])
        .solid([350.0, 320.0, 0.0], [390.0, 328.0, 128.0])
        .mover(
            "door",
            &[([290.0, 320.0, 0.0], [350.0, 328.0, 128.0])],
            112.0,
        );
    let cells = with_seam(map, "seamless", ([0.0; 3], [320.0, 640.0, 128.0]));
    let one_cell = |y| cells.cell_at([310.0, y, 60.0]) == cells.cell_at([330.0, y, 60.0]);
    assert!(one_cell(324.0), "the doorway stays whole");
    assert!(!one_cell(160.0));
    assert!(!one_cell(480.0));
}

#[test]
fn the_collapse_keeps_a_seams_cut_though_both_sides_see_each_other() {
    // The hall split at `cut`, judged under a seam that fills it to `end`.
    let verdicts = |cut: f64, end: f64| {
        let hall_to = |x: f64| with_seam(hall(), "seamless", ([0.0; 3], [x, 640.0, 128.0]));
        let cells = hall_to(cut);
        let seams = hall_to(end).partition.seams;
        let on_side = |node: usize| {
            let node = &cells.full_tree().nodes[node];
            let off = engine([cut, 0.0, 0.0]).dot(node.plane_normal) - node.plane_distance;
            node.plane_normal.dot(engine([1.0, 0.0, 0.0])).abs() > 1e-3 && off.abs() < 1e-3
        };
        let (_, record) = collapse_recorded(
            cells.full_tree(),
            cells.partition.tier.clone(),
            &cells.full_exterior,
            &[],
            &seams,
            &[],
            cells.partition.pitch_m,
        );
        let verdicts: Vec<Verdict> = record
            .verdicts
            .into_iter()
            .filter(|&(node, _)| on_side(node))
            .map(|(_, verdict)| verdict)
            .collect();
        verdicts
    };
    assert_eq!(verdicts(300.0, 300.0), [Verdict::Seam]);
    assert_eq!(verdicts(610.0, 610.0), []);
    // A split 0.3 m past the brush, as a wall's plane makes: the brush has only
    // slack there and no cut of its own, so this split ends the seam.
    assert_eq!(verdicts(312.0, 300.0), [Verdict::Seam]);
    let inside = verdicts(300.0, 610.0);
    assert!(
        matches!(inside[..], [Verdict::Seen(_)]),
        "a split inside the brush ends nothing: {inside:?}"
    );
}
