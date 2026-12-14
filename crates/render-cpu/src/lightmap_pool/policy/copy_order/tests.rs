use super::*;

/// A one-layer pool whose block moves within its layer: the target layer
/// builds on the empty spare, with nothing in its way, then moves off it.
/// A budget spent before that build, as a step that emptied a layer can
/// spend it, must not refuse a build that searches nothing.
#[test]
fn a_target_layer_with_nothing_in_its_way_builds_on_a_spent_budget() {
    let at = |layer, x, y| BlockPlacement { layer, x, y };
    let moves = [BlockMove {
        src: Some(at(0, 0, 0)),
        dst: at(0, 4, 0),
        width: 4,
        height: 4,
    }];
    let input = CopyOrderInput {
        moves: &moves,
        layers: 1,
        edge: 64,
        cancel: None,
    };
    let mut scratch = CopyOrderScratch::default();
    let mut copies = Vec::new();
    let mut order = Order {
        input,
        s: &mut scratch,
        copies: &mut copies,
        built_over: 0,
        moved: 0,
        parked: 0,
        work_left: 0,
        cancelled: false,
    };
    assert!(order.begin(BuildOrder::TallestFirst));
    assert!(order.run(), "a build with nothing in the way cannot fail");
    let copy = |src, dst| PoolCopy {
        src,
        dst,
        width: 4,
        height: 4,
    };
    assert_eq!(
        copies,
        [
            copy(at(0, 0, 0), at(1, 4, 0)),
            copy(at(1, 4, 0), at(0, 4, 0)),
        ]
    );
    assert_eq!(scratch.homes, [0]);
}

/// Two pool layers of 8² holding two 4² blocks each, every block bound
/// elsewhere: the second target layer lands only once a clear parks a block.
fn clearing_moves() -> [BlockMove; 4] {
    let at = |layer, x, y| BlockPlacement { layer, x, y };
    let block = |src, dst| BlockMove {
        src: Some(src),
        dst,
        width: 4,
        height: 4,
    };
    [
        block(at(0, 4, 0), at(0, 0, 0)),
        block(at(1, 4, 0), at(0, 4, 0)),
        block(at(0, 4, 4), at(1, 0, 0)),
        block(at(1, 0, 0), at(1, 4, 0)),
    ]
}

/// Two pool layers of two blocks each. Target layer 0 builds on the empty
/// spare with nothing in its way. Then neither open layer is empty, and
/// each holds a block of target layer 1 off its rect. With budget, a clear
/// parks layer 0's block and target layer 1 lands there. On a spent
/// budget the clear parks nothing and the build over blocks refuses.
#[test]
fn a_spent_budget_refuses_a_build_over_blocks_and_clears_nothing() {
    let moves = clearing_moves();
    let input = CopyOrderInput {
        moves: &moves,
        layers: 2,
        edge: 8,
        cancel: None,
    };
    let run = |work_left| {
        let mut scratch = CopyOrderScratch::default();
        let mut copies = Vec::new();
        let mut order = Order {
            input,
            s: &mut scratch,
            copies: &mut copies,
            built_over: 0,
            moved: 0,
            parked: 0,
            work_left,
            cancelled: false,
        };
        assert!(order.begin(BuildOrder::TallestFirst));
        let placed = order.run();
        let parked = scratch.hops.iter().filter(|hop| hop.parked).count();
        (placed, parked, copies.len())
    };

    assert_eq!(
        run(WORK_PER_BLOCK * moves.len()),
        (true, 1, 7),
        "with budget, a clear parks one block and every target layer lands"
    );
    assert_eq!(
        run(0),
        (false, 0, 2),
        "a spent budget parks nothing after target layer 0's two landings"
    );
}

/// The cancel contract, on an order that lands two target layers with a
/// clear between: the flag set before the order, or raised at any one of its
/// checks, mid-landing and mid-clear among them, stops it at that check. No
/// order is found, the copies are as they were, and no planner work runs
/// after the check. The order's last check follows its last hop, so a flag
/// raised at any point before the order ends finds none; that holds too for
/// an order that builds nothing on the spare.
#[test]
fn a_dropped_order_stops_at_its_next_check_and_finds_none() {
    use super::super::worker_chain::{cancel_interval, worker_work};
    let at = |layer, x, y| BlockPlacement { layer, x, y };
    let moves = clearing_moves();
    let flag = AtomicBool::new(false);
    let input = CopyOrderInput {
        moves: &moves,
        layers: 2,
        edge: 8,
        cancel: Some(&flag),
    };
    let earlier = PoolCopy {
        src: at(0, 0, 0),
        dst: at(1, 0, 0),
        width: 4,
        height: 4,
    };
    let mut scratch = CopyOrderScratch::default();
    let mut copies = vec![earlier];

    let before = worker_work()[1];
    cancel_interval::start(None);
    let found = plan_copy_order(input, &mut scratch, &mut copies);
    assert!(
        found.is_ok_and(|stats| stats.parked > 0),
        "the order clears a layer: {found:?}"
    );
    let checks = worker_work()[1] - before;
    assert_eq!(
        cancel_interval::since_last(),
        0,
        "no work after the last check"
    );
    copies.truncate(1);

    flag.store(true, Ordering::Release);
    cancel_interval::start(None);
    assert_eq!(
        plan_copy_order(input, &mut scratch, &mut copies),
        Err(NoCopyOrder)
    );
    assert_eq!(copies, [earlier], "set before: the copies as they were");
    assert_eq!(cancel_interval::most(), 0, "set before: no work");

    for trip in 1..=checks {
        flag.store(false, Ordering::Release);
        cancel_interval::start(Some(trip));
        assert_eq!(
            plan_copy_order(input, &mut scratch, &mut copies),
            Err(NoCopyOrder),
            "the flag at check {trip} of {checks}"
        );
        assert_eq!(copies, [earlier], "the flag at check {trip}");
        assert_eq!(
            cancel_interval::after_trip(),
            0,
            "the flag at check {trip}: no work after it"
        );
    }
    // Unset again, the scratch a dropped order left plans the same order.
    flag.store(false, Ordering::Release);
    assert_eq!(plan_copy_order(input, &mut scratch, &mut copies), found);

    // A block already at its target rect: target layer 0 builds where it
    // sits, nothing lands on the spare, and no hop runs. The order still
    // ends on a check, so a flag raised at it finds none.
    let landed = [BlockMove {
        src: Some(at(0, 0, 0)),
        dst: at(0, 0, 0),
        width: 4,
        height: 4,
    }];
    let input = CopyOrderInput {
        moves: &landed,
        layers: 1,
        edge: 8,
        cancel: Some(&flag),
    };
    let mut copies = Vec::new();
    let before = worker_work()[1];
    cancel_interval::start(None);
    let found = plan_copy_order(input, &mut scratch, &mut copies);
    assert!(found.is_ok() && copies.is_empty(), "{found:?}, {copies:?}");
    assert_eq!(scratch.homes, [0], "nothing builds on the spare");
    assert_eq!(
        cancel_interval::since_last(),
        0,
        "no work after the last check"
    );
    let checks = worker_work()[1] - before;
    for trip in 1..=checks {
        flag.store(false, Ordering::Release);
        cancel_interval::start(Some(trip));
        assert_eq!(
            plan_copy_order(input, &mut scratch, &mut copies),
            Err(NoCopyOrder),
            "nothing on the spare, the flag at check {trip} of {checks}"
        );
        assert!(copies.is_empty());
        assert_eq!(cancel_interval::after_trip(), 0);
    }
}
