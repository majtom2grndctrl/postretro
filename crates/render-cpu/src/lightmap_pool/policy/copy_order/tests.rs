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
        work_left: 0,
        cancelled: false,
    };
    order.begin(BuildOrder::TallestFirst);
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

/// Two pool layers of two blocks each. Target layer 0 builds on the empty
/// spare with nothing in its way. Then neither open layer is empty, and
/// each holds a block of target layer 1 off its rect. With budget, a clear
/// parks layer 0's block and target layer 1 lands there. On a spent
/// budget the clear parks nothing and the build over blocks refuses.
#[test]
fn a_spent_budget_refuses_a_build_over_blocks_and_clears_nothing() {
    let at = |layer, x, y| BlockPlacement { layer, x, y };
    let block = |src, dst| BlockMove {
        src: Some(src),
        dst,
        width: 4,
        height: 4,
    };
    let moves = [
        block(at(0, 4, 0), at(0, 0, 0)),
        block(at(1, 4, 0), at(0, 4, 0)),
        block(at(0, 4, 4), at(1, 0, 0)),
        block(at(1, 0, 0), at(1, 4, 0)),
    ];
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
            work_left,
            cancelled: false,
        };
        order.begin(BuildOrder::TallestFirst);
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
