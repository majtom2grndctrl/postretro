use super::*;

/// Every probe droppable.
fn all(count: usize) -> Vec<bool> {
    vec![true; count]
}

fn run(
    sets: &[(u32, &[u32])],
    ceiling: usize,
    droppable: &[bool],
    area: &[f64],
) -> Result<ClassDrops, Overfull> {
    drop_to_ceiling(&ClassSets {
        sets: sets.to_vec(),
        ceiling,
        droppable,
        area,
    })
}

// AC 1: an over-full cell drops its smallest bound area first, only until
// it fits; the worst cell is the largest pre-drop set.
#[test]
fn an_over_full_cell_drops_its_smallest_probes_until_it_fits() {
    let area = [4.0, 1.0, 3.0, 2.0];
    let drops = run(&[(0, &[0, 1, 2, 3])], 2, &all(4), &area).unwrap();
    assert_eq!(drops.dropped, vec![1, 3]);
    assert_eq!(drops.worst, Some((0, 4)));
}

// AC 1: areas within the placement tolerance tie, and a tie keeps the
// earlier probe (fluid entity, then face order), dropping the later.
#[test]
fn a_tie_within_tolerance_drops_the_later_probe() {
    let exact = run(&[(0, &[0, 1, 2])], 2, &all(3), &[1.0, 1.0, 5.0]).unwrap();
    assert_eq!(exact.dropped, vec![1]);
    // Probe 0 is a hair larger than probe 1, inside the tolerance: still
    // the later of the tied pair drops.
    let near = run(&[(0, &[0, 1, 2])], 2, &all(3), &[1.0 + 1.0e-7, 1.0, 5.0]).unwrap();
    assert_eq!(near.dropped, vec![1]);
    // Past the tolerance the smaller drops whatever its place.
    let apart = run(&[(0, &[0, 1, 2])], 2, &all(3), &[1.0, 1.1, 5.0]).unwrap();
    assert_eq!(apart.dropped, vec![0]);
}

// Only probes in an over-full cell's set are candidates: a smaller probe
// held only by cells that fit keeps its slot.
#[test]
fn only_probes_in_over_full_cells_can_drop() {
    let area = [0.5, 3.0, 2.0, 4.0];
    let drops = run(&[(0, &[0, 1]), (1, &[1, 2, 3])], 2, &all(4), &area).unwrap();
    assert_eq!(drops.dropped, vec![2]);
    assert_eq!(drops.worst, Some((1, 3)));
}

// A probe the class must keep never drops, however small.
#[test]
fn a_kept_by_rule_probe_never_drops() {
    let drops = run(
        &[(0, &[0, 1, 2])],
        2,
        &[false, true, true],
        &[0.1, 5.0, 3.0],
    )
    .unwrap();
    assert_eq!(drops.dropped, vec![2]);
}

// One drop fixes every cell holding it, and a cell that fits after an
// earlier drop takes no more.
#[test]
fn one_drop_fixes_every_cell_that_holds_it() {
    // Probe 2 sits in both over-full cells and is the smallest.
    let area = [5.0, 6.0, 1.0, 7.0, 2.0];
    let drops = run(&[(0, &[0, 1, 2]), (1, &[2, 3, 4])], 2, &all(5), &area).unwrap();
    assert_eq!(drops.dropped, vec![2]);
}

// AC 2, AC 3: kept-by-rule probes alone past the ceiling refuse, naming the
// lowest such cell and its held probes.
#[test]
fn kept_by_rule_probes_alone_past_the_ceiling_refuse_the_lowest_cell() {
    let droppable = [false, false, false, true];
    let refused = run(
        &[(1, &[3]), (3, &[0, 1, 2, 3]), (5, &[0, 1, 2])],
        2,
        &droppable,
        &[1.0; 4],
    )
    .unwrap_err();
    assert_eq!(
        refused,
        Overfull {
            camera_cell: 3,
            held: vec![0, 1, 2]
        }
    );
}

#[test]
fn sets_within_the_ceiling_drop_nothing_and_name_no_worst_cell() {
    let drops = run(&[(0, &[0, 1]), (1, &[2])], 2, &all(3), &[1.0; 3]).unwrap();
    assert_eq!(drops, ClassDrops::default());
}

#[test]
fn the_worst_cell_ties_to_the_lowest_cell() {
    let drops = run(
        &[(1, &[0, 1, 2]), (4, &[3, 4, 5])],
        2,
        &all(6),
        &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
    )
    .unwrap();
    assert_eq!(drops.worst, Some((1, 3)));
    assert_eq!(drops.dropped, vec![0, 3]);
}
