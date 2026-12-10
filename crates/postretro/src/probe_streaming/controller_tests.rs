//! Demand, classes, refusal, settle and the reflection distance, against
//! the rules the controller keeps (demand tiers, slot choice that never reads
//! history, pinned probes, the reflection distance).

use log::Level;
use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_test_log_capture::LogCapture;

use super::demand::ProbeTier;
use super::test_fixtures::*;
use crate::streaming::drain_budget::DrainClass;

// Visible cells and id-51 cells within L are mandatory, the band past
// L optional; reads go fit-set mandatory first, then other drawn probes, then
// the band.
#[test]
fn visible_and_lead_within_l_probes_are_mandatory_and_the_band_is_optional() {
    let fixture = Fixture::new(6, vec![water(&[0]), water(&[1]), water(&[2]), water(&[5])])
        .rows(&[(0, 0, 0), (0, 1, 8), (0, 2, 24)]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[0, 5]), 0.0);
    let tier = |c: &super::controller::ProbeResidencyController, p| c.tier(WATER, p);
    assert_eq!(tier(&controller, 0), Some(ProbeTier::Visible));
    assert_eq!(tier(&controller, 1), Some(ProbeTier::Lead));
    assert_eq!(tier(&controller, 2), Some(ProbeTier::Band));
    assert_eq!(tier(&controller, 3), Some(ProbeTier::Visible));
    let class = |c: &super::controller::ProbeResidencyController, p| {
        c.target(WATER, p).map(|target| target.drain_class)
    };
    assert_eq!(class(&controller, 1), Some(DrainClass::Lead));
    assert_eq!(class(&controller, 2), Some(DrainClass::Prefetch));
    assert_eq!(controller.settle_set(WATER), [0, 1, 3]);
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [0, 1, 3, 2]);

    // L at the baked maximum makes the band lead.
    let mut long = view(0, &[0, 5]);
    long.lead_metres = 32;
    step(&mut controller, &set, &long, 0.1);
    assert_eq!(tier(&controller, 2), Some(ProbeTier::Lead));
}

// Under pressure the band is trimmed first and never takes a slot a
// mandatory probe needs.
#[test]
fn band_is_trimmed_first_and_never_displaces_a_mandatory_probe() {
    let fixture = Fixture::new(
        4,
        vec![
            water(&[0]),
            water(&[1]),
            water(&[1]),
            water(&[3]),
            water(&[3]),
        ],
    )
    .rows(&[(0, 0, 0), (0, 1, 24)])
    .pools(4, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 4);
    let mut pools = Pools::new(&controller, 5);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    pools.fill(&mut controller);
    assert_eq!(residents(&controller, WATER), [0, 1, 2]);

    // Cell 3 comes into view: its two drawn probes and probe 0 are
    // mandatory, so one band slot remains, and band probe 2 is trimmed.
    step(&mut controller, &set, &view(0, &[0, 3]), 1.0);
    assert_eq!(targets(&controller, WATER), [0, 1, 3, 4]);
    assert!(controller.refused(WATER).is_empty());
    let plan = pools.drain(&mut controller, WATER, &[4, 3]);
    assert_eq!(plan.install, [3, 4], "capacity order, not arrival order");
    assert_eq!(plan.evict, [2], "the trimmed band resident yields first");
    assert_eq!(residents(&controller, WATER), [0, 1, 3, 4]);
}

// Demand past the pool refuses only drawn probes outside
// the camera cell's fit set, as misses, logged once per level; refused probes
// count as settled and are never read.
#[test]
fn s18_runtime_overflow_refuses_only_probes_outside_the_fit_set_and_logs_once() {
    let capture = LogCapture::start();
    let fixture = Fixture::new(
        3,
        vec![
            water(&[0]),
            water(&[0]),
            water(&[1]),
            water(&[1]),
            water(&[2]),
        ],
    )
    .rows(&[(0, 0, 0)])
    .pools(3, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 3);
    step(&mut controller, &set, &view(0, &[0, 1, 2]), 0.0);
    assert_eq!(controller.refused(WATER), [3, 4]);
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(controller.settle_set_size(), Some(5));
    assert_eq!(controller.unsettled(), Some(3));
    capture.assert_logged_once(
        Level::Warn,
        "[Probe streaming] the water pool's 3 slots refuse 2 drawn probe(s) outside camera \
         cell 0's fit set",
    );

    let mut pools = Pools::new(&controller, 5);
    pools.fill(&mut controller);
    assert_eq!(
        controller.unsettled(),
        Some(0),
        "refused probes are settled"
    );

    // Another overflowing view logs nothing more.
    step(&mut controller, &set, &view(0, &[0, 2]), 1.0);
    step(&mut controller, &set, &view(0, &[0, 1, 2]), 2.0);
    assert_eq!(controller.counters(WATER).refused, 2);
    capture.assert_logged_once(Level::Warn, "[Probe streaming]");
}

// The refused set, and which admitted probes reside, do not depend on
// the order reads land in, nor on what was resident before the pose.
#[test]
fn s18_refused_and_resident_sets_do_not_depend_on_read_order_or_history() {
    let fixture = Fixture::new(
        5,
        vec![
            water(&[0]),
            water(&[0]),
            water(&[1]),
            water(&[1]),
            water(&[2]),
            water(&[3]),
            water(&[4]),
        ],
    )
    .rows(&[(0, 0, 0), (3, 3, 0), (4, 4, 0)])
    .pools(3, 0);
    let set = fixture.residency_set();
    let pose = view(0, &[0, 1, 2]);
    let orders: [&[u32]; 3] = [&[0, 1, 2, 3, 4], &[4, 3, 2, 1, 0], &[2, 4, 0, 3, 1]];
    let mut outcomes = Vec::new();
    for (run, order) in orders.iter().enumerate() {
        let mut controller = fixture.controller();
        let mut pools = Pools::new(&controller, 7);
        // Each run arrives from a different history.
        let before = view(3 + (run as u32 % 2), &[3 + (run as u32 % 2)]);
        step(&mut controller, &set, &before, 0.0);
        pools.fill(&mut controller);
        step(&mut controller, &set, &pose, 1.0);
        for &probe in order.iter() {
            pools.drain(&mut controller, WATER, &[probe]);
        }
        let admitted: Vec<u32> = residents(&controller, WATER)
            .into_iter()
            .filter(|&p| controller.target(WATER, p).is_some())
            .collect();
        outcomes.push((controller.refused(WATER), admitted));
    }
    assert_eq!(outcomes[0], (vec![3, 4], vec![0, 1, 2]));
    assert!(
        outcomes.iter().all(|outcome| *outcome == outcomes[0]),
        "{outcomes:?}"
    );
}

// At equal cell-graph state, frames at any time in one cell
// change no demand, rank or eviction, and recompute nothing.
#[test]
fn s20_frames_within_one_cell_change_no_demand_rank_or_eviction() {
    let fixture = Fixture::new(4, vec![water(&[0]), world(&[1]), water(&[2]), mixed(&[3])])
        .rows(&[(0, 0, 0), (0, 1, 8), (0, 2, 24), (0, 3, 30)]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut pools = Pools::new(&controller, 4);
    let pose = view(0, &[0, 1]);
    step(&mut controller, &set, &pose, 0.0);
    pools.fill(&mut controller);
    let snapshot = |c: &super::controller::ProbeResidencyController| {
        ReflectionProbeClass::ALL.map(|class| {
            (
                c.target_classes(class).collect::<Vec<_>>(),
                (0..4).map(|p| c.tier(class, p)).collect::<Vec<_>>(),
                residents(c, class),
            )
        })
    };
    let first = snapshot(&controller);
    for frame in 1..50 {
        step(&mut controller, &set, &pose, frame as f64 * 0.1);
        for class in ReflectionProbeClass::ALL {
            let plan = pools.drain(&mut controller, class, &[]);
            assert!(plan.evict.is_empty() && plan.install.is_empty());
        }
        assert_eq!(snapshot(&controller), first, "frame {frame}");
    }
    assert_eq!(controller.recomputes(), 1);
}

// Hysteresis runs from when a probe left demand, never from
// when the camera entered its cell.
#[test]
fn s20_hysteresis_runs_from_leaving_demand_not_from_entering_the_cell() {
    let fixture = Fixture::new(3, vec![water(&[0]), water(&[2])]).rows(&[(0, 0, 0)]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut pools = Pools::new(&controller, 2);
    step(&mut controller, &set, &view(0, &[0, 2]), 0.0);
    pools.fill(&mut controller);
    assert!(controller.is_resident(WATER, 1));
    // The camera stays in cell 0; at 5 s cell 2 leaves the drawn set.
    for (now, evicted) in [(5.0, false), (6.9, false), (7.0, true)] {
        step(&mut controller, &set, &view(0, &[0]), now);
        let plan = pools.drain(&mut controller, WATER, &[]);
        assert_eq!(plan.evict == [1], evicted, "at {now} s: {plan:?}");
    }
    assert!(controller.is_resident(WATER, 0));
}

// An install's slot is the lowest free one, whatever the probe,
// its cell or the camera's.
#[test]
fn s20_an_installs_slot_depends_only_on_which_slots_are_free() {
    let fixture = Fixture::new(4, (0..4).map(|cell| water(&[cell])).collect());
    let set = fixture.residency_set();
    let mut landed = Vec::new();
    for (camera, newcomer) in [(0, 3), (3, 0)] {
        let mut controller = fixture.controller();
        let mut pools = Pools::new(&controller, 4);
        let others: Vec<u32> = (0..4).filter(|&p| p != newcomer).collect();
        step(&mut controller, &set, &view(camera, &others), 0.0);
        pools.fill(&mut controller);
        // Free the middle slot of the three.
        let middle = pools.maps.water.holder(1).unwrap();
        let kept: Vec<u32> = others.iter().copied().filter(|&p| p != middle).collect();
        step(&mut controller, &set, &view(camera, &kept), 1.0);
        step(&mut controller, &set, &view(camera, &kept), 3.0);
        pools.drain(&mut controller, WATER, &[]);
        let mut with_newcomer = kept.clone();
        with_newcomer.push(newcomer);
        with_newcomer.sort_unstable();
        step(&mut controller, &set, &view(camera, &with_newcomer), 3.1);
        pools.drain(&mut controller, WATER, &[newcomer]);
        landed.push(pools.maps.water.slot_of(newcomer));
    }
    assert_eq!(landed, [Some(1), Some(1)]);
}

// A cell only the planar mirror draws adds no probe to demand or to
// the settle set, in play and in settling.
#[test]
fn a_mirror_only_cell_adds_no_probe_to_demand_or_the_settle_set() {
    let fixture = Fixture::new(3, vec![water(&[0]), water(&[2]), world(&[2])]).rows(&[(0, 0, 0)]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut mirrored = view(0, &[0]);
    mirrored.mirror = vec![2];
    for (now, settling) in [(0.0, false), (1.0, true)] {
        controller.set_full_demand(settling);
        step(&mut controller, &set, &mirrored, now);
        assert_eq!(controller.tier(WATER, 1), None, "settling {settling}");
        assert_eq!(controller.tier(WORLD, 2), None, "settling {settling}");
        assert_eq!(controller.settle_set(WATER), [0]);
        assert!(controller.settle_set(WORLD).is_empty());
        assert_eq!(
            controller.counters(WATER).last_frame_drawn_not_resident,
            u32::from(!settling)
        );
    }
    // The same cell drawn by the main view is demanded.
    step(&mut controller, &set, &view(0, &[0, 2]), 2.0);
    assert_eq!(controller.tier(WATER, 1), Some(ProbeTier::Visible));
}

// Controller half: a world probe whose faces all lie past the
// reflection distance of the camera cell's box is never demanded, drawn,
// pinned or in lead, and is not in the settle set; water ignores the distance.
#[test]
fn a_world_probe_past_the_reflection_distance_is_never_demanded_and_water_ignores_it() {
    let mut fixture = Fixture::new(
        6,
        vec![
            world(&[5]), // lead cell, 41 m away
            world(&[4]), // pinned cell, 31 m away
            world(&[5]), // drawn
            water(&[5]), // lead cell
            world(&[2]), // drawn, 11 m away
        ],
    )
    .rows(&[(0, 0, 0), (0, 5, 8)]);
    fixture.pinned_cells = vec![4];
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[2, 5]), 0.0);
    for probe in 0..3 {
        assert_eq!(controller.tier(WORLD, probe), None, "probe {probe}");
    }
    assert_eq!(controller.tier(WATER, 3), Some(ProbeTier::Visible));
    assert_eq!(controller.tier(WORLD, 4), Some(ProbeTier::Visible));
    assert_eq!(
        controller.settle_set(WORLD),
        [4],
        "a world probe whose faces all lie past the reflection distance is not in the settle set"
    );
    assert_eq!(
        controller.tables().fit_set(&set, 0, WORLD),
        Vec::<u32>::new()
    );
    assert_eq!(controller.tables().fit_set(&set, 0, WATER), [3]);
    // A drawn probe past the distance draws at weight 0: not a miss.
    assert_eq!(controller.counters(WORLD).last_frame_drawn_not_resident, 1);
}

// Controller half: along a walked cell path, on every frame,
// the crossing frame included, every world probe with a bound face within
// the reflection distance of the camera cell's box is mandatory demand, and
// none past it is demanded.
#[test]
fn s12_every_world_probe_within_the_distance_is_demanded_on_every_frame_of_a_walk() {
    let cells = 8u32;
    let mut probes: Vec<FixtureProbe> = (0..cells).map(|cell| world(&[cell])).collect();
    probes.push(world(&[1, 6]));
    let rows: Vec<(u32, u32, u32)> = (0..cells)
        .flat_map(|camera| {
            (0..cells).map(move |cell| (camera, cell, (camera.abs_diff(cell) * 10).min(32)))
        })
        .collect();
    let fixture = Fixture::new(cells, probes.clone()).rows(&rows);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    for (frame, camera) in (0..cells).chain((0..cells).rev()).enumerate() {
        let mut walk = view(camera, &[camera]);
        walk.lead_metres = 32;
        step(&mut controller, &set, &walk, frame as f64 * 0.5);
        for (id, probe) in probes.iter().enumerate() {
            let within = probe
                .world_faces
                .iter()
                .any(|face| cell_box(camera).distance_to(face) <= 24.0);
            let tier = controller.tier(WORLD, id as u32);
            assert_eq!(
                tier.is_some_and(ProbeTier::is_mandatory),
                within,
                "frame {frame}, camera cell {camera}, probe {id}: {tier:?}"
            );
            assert!(within || tier.is_none());
        }
    }
}

// Controller half: a probe binding water and glossy faces
// resides in each pool on its own: a full world pool refuses its world slot
// while its water slot installs, and glossy faces past the distance leave
// the water slot demanded.
#[test]
fn s11_a_mixed_probes_classes_reside_independently() {
    let fixture = Fixture::new(6, vec![world(&[0]), mixed(&[3]), world(&[0]), mixed(&[5])])
        .rows(&[(0, 0, 0)])
        .pools(5, 2);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WORLD), 2);
    let mut pools = Pools::new(&controller, 4);
    step(&mut controller, &set, &view(0, &[0, 3, 5]), 0.0);
    // Probe 1's world slot is refused: the fit-set probes fill the pool.
    assert_eq!(controller.refused(WORLD), [1]);
    assert!(controller.refused(WATER).is_empty());
    // Probe 3's glossy face is 41 m off: only its water slot is demanded.
    assert_eq!(controller.tier(WORLD, 3), None);
    assert_eq!(controller.tier(WATER, 3), Some(ProbeTier::Visible));
    // Water drains first, while the world pool is still empty, and then
    // the world pool fills; neither waits on the other.
    let water = pools.drain(&mut controller, WATER, &[1, 3]);
    assert_eq!(water.install, [1, 3]);
    let world = pools.drain(&mut controller, WORLD, &[0, 1, 2]);
    assert_eq!(world.install, [0, 2]);
    assert_eq!(world.dropped, [1]);
    assert!(controller.is_resident(WATER, 1) && !controller.is_resident(WORLD, 1));
    assert_eq!(controller.unsettled(), Some(0));
}

// Runtime: pinned probes are mandatory from every camera cell,
// count in every fit set and so in the bound, and are never refused.
#[test]
fn s16_pinned_probes_are_mandatory_from_every_camera_cell_without_refusal() {
    let mut fixture = Fixture::new(4, vec![water(&[3]), world(&[3]), water(&[0]), water(&[1])]);
    fixture.pinned_cells = vec![3];
    let set = fixture.residency_set();
    // The compiler's bound: the largest fit set over camera cells.
    let tables = fixture.tables();
    let bound = |class| {
        (0..4)
            .map(|camera| tables.fit_set(&set, camera, class).len() as u32)
            .max()
            .unwrap()
    };
    fixture.bounds.water = bound(WATER);
    fixture.bounds.world = bound(WORLD);
    assert_eq!((fixture.bounds.water, fixture.bounds.world), (2, 1));
    let mut controller = fixture.controller();
    for camera in 0..4 {
        step(
            &mut controller,
            &set,
            &view(camera, &[camera]),
            camera as f64,
        );
        for (class, probe) in [(WATER, 0), (WORLD, 1)] {
            let tier = controller.tier(class, probe);
            assert!(
                tier.is_some_and(ProbeTier::is_mandatory),
                "{camera}: {tier:?}"
            );
        }
        if camera < 3 {
            assert_eq!(controller.tier(WATER, 0), Some(ProbeTier::Pinned));
        }
        assert!(
            controller
                .tables()
                .fit_set(&set, camera, WATER)
                .contains(&0)
        );
        assert!(controller.refused(WATER).is_empty() && controller.refused(WORLD).is_empty());
    }
}

// A pinned world probe whose faces lie past the reflection distance of
// camera cell C is in neither C's fit set nor C's demand.
#[test]
fn s19_a_pinned_world_probe_past_the_distance_is_never_demanded() {
    let mut fixture = Fixture::new(6, vec![world(&[5])]);
    fixture.pinned_cells = vec![5];
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    assert_eq!(controller.tier(WORLD, 0), None);
    assert!(controller.tables().fit_set(&set, 0, WORLD).is_empty());
    step(&mut controller, &set, &view(3, &[3]), 1.0);
    assert_eq!(controller.tier(WORLD, 0), Some(ProbeTier::Pinned));
    assert_eq!(controller.tables().fit_set(&set, 3, WORLD), [0]);
}

// At a settle pose drawing more probes than the pool holds, the
// fit set takes slots first, the refused drawn excess counts as settled,
// logged once, and no mandatory probe is evicted for it.
#[test]
fn s17_a_drawn_probe_refused_for_capacity_counts_as_settled() {
    let capture = LogCapture::start();
    let fixture = Fixture::new(3, vec![water(&[0]), water(&[0]), water(&[1]), water(&[1])])
        .rows(&[(0, 0, 0)])
        .pools(3, 0);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut pools = Pools::new(&controller, 4);
    controller.set_full_demand(true);
    step(&mut controller, &set, &view(0, &[0, 1]), 0.0);
    assert_eq!(controller.unsettled(), Some(3));
    assert_eq!(controller.settle_set_size(), Some(4));
    // The refused probe's read, had it landed, is discarded.
    let plan = pools.drain(&mut controller, WATER, &[3, 2, 1, 0]);
    assert_eq!(plan.install, [0, 1, 2]);
    assert_eq!(plan.dropped, [3]);
    assert!(plan.evict.is_empty());
    assert_eq!(controller.unsettled(), Some(0));
    capture.assert_logged_once(Level::Warn, "refuse 1 drawn probe(s)");
}

// Misses: a drawn probe of its class not resident counts once per episode in
// play, and never while settling.
#[test]
fn misses_count_drawn_probes_not_resident_once_per_episode_in_play() {
    let fixture = Fixture::new(2, vec![water(&[0])]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    let mut pools = Pools::new(&controller, 1);
    controller.set_full_demand(true);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    assert_eq!(controller.counters(WATER).misses, 0, "settling counts none");
    controller.set_full_demand(false);
    step(&mut controller, &set, &view(0, &[0]), 0.1);
    step(&mut controller, &set, &view(0, &[0]), 0.2);
    assert_eq!(controller.counters(WATER).misses, 1);
    assert_eq!(controller.counters(WATER).last_frame_drawn_not_resident, 1);
    pools.fill(&mut controller);
    step(&mut controller, &set, &view(0, &[0]), 0.3);
    assert_eq!(controller.counters(WATER).last_frame_drawn_not_resident, 0);
    // Out of view past hysteresis, then back: a fresh episode.
    step(&mut controller, &set, &view(1, &[1]), 1.0);
    step(&mut controller, &set, &view(1, &[1]), 3.0);
    pools.drain(&mut controller, WATER, &[]);
    step(&mut controller, &set, &view(0, &[0]), 3.1);
    assert_eq!(controller.counters(WATER).misses, 2);
}

// Regression: a first frame in an exterior cell with no baked set used that
// cell as the reflection-distance reference, so world pins reflected from a
// box spanning the map, and the refusal warning blamed the level's bound.
// Before any camera cell with a set, water demands pins and world nothing;
// once one is held, a later exterior frame keeps it.
//
// Regressions: the drawn world probes that gap leaves undemanded were
// counted nowhere, and the no-cell warning spent the refusal warning's flag,
// so a later camera cell's fit-set overflow never logged its bound.
#[test]
fn a_first_exterior_frame_demands_water_pins_only_and_blames_no_bound() {
    let capture = LogCapture::start();
    let mut fixture = Fixture::new(
        4,
        vec![
            world(&[3]),
            water(&[3]),
            water(&[3]),
            water(&[3]),
            world(&[0]),
        ],
    )
    .rows(&[(0, 0, 0), (1, 1, 0), (2, 2, 0)])
    .pools(2, 2);
    fixture.pinned_cells = vec![3];
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    assert_eq!(controller.tables().slots(WATER), 2);
    let mut exterior = view(3, &[3]);
    exterior.path = postretro_visibility::VisibilityPath::ExteriorCellFallback;
    step(&mut controller, &set, &exterior, 0.0);
    for probe in [1, 2, 3] {
        assert_eq!(controller.tier(WATER, probe), Some(ProbeTier::Pinned));
    }
    assert_eq!(controller.tier(WORLD, 0), None);
    assert_eq!(controller.tier(WORLD, 4), None);
    assert_eq!(controller.refused(WATER), [3]);
    // World probe 0 is drawn in cell 3 and left undemanded.
    assert_eq!(controller.undemanded_without_cell(), 1);
    // A recompute still with no cell (more drawn cells) recounts, warns no
    // more.
    let mut wider = view(3, &[0, 3]);
    wider.path = postretro_visibility::VisibilityPath::ExteriorCellFallback;
    step(&mut controller, &set, &wider, 0.5);
    assert_eq!(controller.undemanded_without_cell(), 2);
    capture.assert_logged_once(
        Level::Warn,
        "[Probe streaming] with no camera cell yet (solid or exterior), the water pool's 2 \
         slots refuse 1 probe(s)",
    );
    capture.assert_logged_once(
        Level::Warn,
        "[Probe streaming] with no camera cell yet (solid or exterior), 1 drawn world probe(s) \
         are not demanded",
    );
    capture.assert_not_logged(Level::Warn, "2 drawn world probe(s) are not demanded");
    capture.assert_not_logged(Level::Warn, "bound is past its pool");

    // A real camera cell, whose water fit set (the three pinned probes)
    // overflows two slots: the bound warning still logs, and nothing is
    // undemanded for want of a cell. Then the exterior again: cell 0 stays in
    // force.
    step(&mut controller, &set, &view(0, &[0]), 1.0);
    assert_eq!(controller.undemanded_without_cell(), 0);
    capture.assert_logged_once(
        Level::Warn,
        "camera cell 0's fit set: 1 probe(s) refused as misses, 1 of them in the fit set; the \
         level's water bound is past its pool",
    );
    step(&mut controller, &set, &exterior, 2.0);
    assert_eq!(controller.undemanded_without_cell(), 0);
    assert_eq!(controller.tier(WORLD, 0), Some(ProbeTier::Pinned));
    assert_eq!(controller.tier(WORLD, 4), Some(ProbeTier::Lead));
}
