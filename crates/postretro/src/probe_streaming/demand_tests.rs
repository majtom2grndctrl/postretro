//! Recompute triggers and visibility-path rules, mirroring the lightmap's
//! and SH's: off the portal path nothing drawn reads and drawn residents
//! hold; a camera cell with no baked set keeps the demand in force.

use postretro_visibility::VisibilityPath;

use super::demand::ProbeTier;
use super::test_fixtures::*;

// Demand recomputes only when the cell whose baked set is in force, L, or
// the main view's drawn cells change; time alone recomputes nothing.
#[test]
fn demand_recomputes_only_when_the_cell_lead_or_drawn_cells_change() {
    let fixture = Fixture::new(3, vec![water(&[0]), water(&[1]), water(&[2])]).rows(&[
        (0, 0, 0),
        (0, 1, 20),
        (1, 1, 0),
    ]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut now = 0.0;
    let mut frame = |controller: &mut _, v: &View| {
        now += 0.1;
        step(controller, &set, v, now);
    };
    frame(&mut controller, &view(0, &[0]));
    frame(&mut controller, &view(0, &[0]));
    assert_eq!(controller.recomputes(), 1, "nothing changed");
    frame(&mut controller, &view(0, &[0, 2]));
    assert_eq!(controller.recomputes(), 2, "drawn cells");
    let mut longer = view(0, &[0, 2]);
    longer.lead_metres = 24;
    frame(&mut controller, &longer);
    assert_eq!(controller.recomputes(), 3, "lead L");
    assert_eq!(controller.tier(WATER, 1), Some(ProbeTier::Lead));
    frame(&mut controller, &view(1, &[0, 2]));
    frame(&mut controller, &view(1, &[0, 2]));
    assert_eq!(controller.recomputes(), 4, "camera cell");
}

// Off the portal path in play a frame reads nothing new: drawn residents
// with no other tier are held (no hysteresis runs for them), drawn probes
// not resident are not read but count as misses, and the camera cell's
// baked set still reads. Settling's full demand reads what is drawn on
// every path.
#[test]
fn a_non_portal_frame_reads_nothing_new_and_holds_drawn_residents() {
    let fixture = Fixture::new(4, vec![water(&[0]), water(&[2]), water(&[3])]).rows(&[(0, 0, 0)]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut pools = Pools::new(&controller, 3);
    step(&mut controller, &set, &view(0, &[0, 2]), 0.0);
    pools.fill(&mut controller);
    let mut held = view(0, &[0, 2, 3]);
    held.path = STEP_LIMIT;
    for now in [1.0, 4.0, 9.0] {
        step(&mut controller, &set, &held, now);
        assert_eq!(controller.tier(WATER, 0), Some(ProbeTier::Lead));
        assert_eq!(controller.tier(WATER, 1), Some(ProbeTier::Held));
        assert_eq!(controller.tier(WATER, 2), None);
        assert!(controller.target(WATER, 1).is_none(), "held never reads");
        assert_eq!(controller.wanted(WATER).count(), 0);
        assert!(pools.drain(&mut controller, WATER, &[]).evict.is_empty());
        assert_eq!(controller.counters(WATER).last_frame_drawn_not_resident, 1);
    }
    controller.set_full_demand(true);
    step(&mut controller, &set, &held, 10.0);
    assert_eq!(controller.tier(WATER, 2), Some(ProbeTier::Visible));
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [2]);
}

// Held is the last optional capacity victim: a mandatory install takes a
// hysteresis resident's slot before a held one's.
#[test]
fn held_residents_yield_after_hysteresis_residents() {
    let fixture = Fixture::new(4, vec![water(&[0]), water(&[2]), water(&[3]), water(&[1])])
        .rows(&[(0, 0, 0), (0, 1, 24)])
        .pools(3, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 3);
    let mut pools = Pools::new(&controller, 4);
    step(&mut controller, &set, &view(0, &[0, 2, 3]), 0.0);
    pools.fill(&mut controller);
    assert_eq!(residents(&controller, WATER), [0, 1, 2]);
    // Off the portal path at L 32: probe 1 is held, probe 2 departs, and the
    // band cell's probe 3 turns lead.
    let mut held = view(0, &[0, 2]);
    held.path = STEP_LIMIT;
    held.lead_metres = 32;
    step(&mut controller, &set, &held, 1.0);
    assert_eq!(controller.tier(WATER, 3), Some(ProbeTier::Lead));
    let plan = pools.drain(&mut controller, WATER, &[3]);
    assert_eq!(
        (plan.evict.as_slice(), plan.install.as_slice()),
        (&[2][..], &[3][..])
    );
    assert!(controller.is_resident(WATER, 1));
}

// A solid or exterior camera cell with no baked set keeps the demand in
// force, the reflection-distance reference included.
#[test]
fn a_camera_cell_without_a_baked_set_keeps_the_demand_in_force() {
    let fixture = Fixture::new(10, vec![water(&[0]), world(&[3])]).rows(&[(0, 0, 0), (0, 3, 8)]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    let mut clipped = view(9, &[]);
    clipped.path = VisibilityPath::SolidCellFallback;
    step(&mut controller, &set, &clipped, 0.1);
    assert_eq!(controller.tier(WATER, 0), Some(ProbeTier::Lead));
    // The glossy face is 21 m from cell 0's box (the set in force) and 58 m
    // from cell 9's: the distance reads the cell whose set is in force.
    assert_eq!(controller.tier(WORLD, 1), Some(ProbeTier::Lead));
}
