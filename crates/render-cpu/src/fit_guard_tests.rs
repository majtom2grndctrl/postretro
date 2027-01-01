//! The fit guard's decision: each rule in a table, then a run of random
//! changes against a model of the memory they hold.

use proptest::prelude::*;

use super::*;

fn waiting(key: u32, cause: ChangeCause, transient_bytes: u64) -> WaitingChange<u32> {
    WaitingChange {
        key,
        cause,
        transient_bytes,
        passed_over: false,
    }
}

fn facts(waiting: &[WaitingChange<u32>]) -> FitFacts<'_, u32> {
    FitFacts {
        target_bytes: 100,
        held_bytes: 60,
        owed_bytes: 0,
        in_flight: false,
        leaving: false,
        swap_queued: false,
        beside_empty: false,
        waiting,
    }
}

fn granted(decision: FitDecision<u32>) -> Option<u32> {
    match decision {
        FitDecision::Grant { key, .. } => Some(key),
        _ => None,
    }
}

#[test]
fn a_change_starts_when_its_peak_meets_the_target_and_not_a_byte_past_it() {
    for cause in ChangeCause::ALL {
        let fits = [waiting(1, cause, 40)];
        assert_eq!(
            decide(&facts(&fits)),
            FitDecision::Grant {
                key: 1,
                projected_bytes: 100
            }
        );
        let past = [waiting(1, cause, 41)];
        let expected = match cause {
            ChangeCause::RunningNeed => FitDecision::ReleaseBeside {
                projected_bytes: 101,
            },
            _ => FitDecision::Wait(FitWait::NoRoom),
        };
        assert_eq!(decide(&facts(&past)), expected, "{cause:?}");
        // What a load has yet to allocate counts as held.
        let owed = FitFacts {
            owed_bytes: 1,
            ..facts(&fits)
        };
        assert_eq!(granted(decide(&owed)), None, "{cause:?}");
    }
}

#[test]
fn nothing_starts_beside_a_change_in_flight_or_bytes_on_their_way_out() {
    for cause in ChangeCause::ALL {
        // One that fits, and one that does not: neither is answered.
        for bytes in [1, 1_000] {
            let changes = [waiting(1, cause, bytes)];
            let in_flight = FitFacts {
                in_flight: true,
                ..facts(&changes)
            };
            assert_eq!(decide(&in_flight), FitDecision::Wait(FitWait::InFlight));
            let leaving = FitFacts {
                leaving: true,
                ..facts(&changes)
            };
            assert_eq!(decide(&leaving), FitDecision::Wait(FitWait::Leaving));
        }
    }
    assert_eq!(
        decide(&facts(&[])),
        FitDecision::Wait(FitWait::NothingWaits)
    );
}

#[test]
fn kinds_go_in_one_order_and_a_tie_goes_to_the_fewest_bytes() {
    let mut changes: Vec<_> = ChangeCause::ALL
        .into_iter()
        .enumerate()
        .rev()
        .map(|(key, cause)| waiting(key as u32, cause, 10))
        .collect();
    let mut order = Vec::new();
    while let Some(key) = granted(decide(&facts(&changes))) {
        order.push(key);
        changes.retain(|change| change.key != key);
    }
    assert_eq!(order, [0, 1, 2, 3, 4]);

    let tied = [
        waiting(1, ChangeCause::Shrink, 20),
        waiting(2, ChangeCause::Shrink, 10),
    ];
    assert_eq!(granted(decide(&facts(&tied))), Some(2));
}

#[test]
fn a_change_that_does_not_fit_holds_back_no_other_unless_the_running_level_needs_it() {
    let beside = [
        waiting(1, ChangeCause::FirstAllocation, 41),
        waiting(2, ChangeCause::Regrow, 40),
    ];
    assert_eq!(granted(decide(&facts(&beside))), Some(2));

    let needed = [
        waiting(1, ChangeCause::RunningNeed, 41),
        waiting(2, ChangeCause::Shrink, 1),
    ];
    assert_eq!(
        decide(&facts(&needed)),
        FitDecision::ReleaseBeside {
            projected_bytes: 101
        }
    );
    // Of two needed, the one that fits goes on.
    let two = [
        waiting(1, ChangeCause::RunningNeed, 41),
        waiting(2, ChangeCause::RunningNeed, 40),
    ];
    assert_eq!(granted(decide(&facts(&two))), Some(2));
}

#[test]
fn a_queued_swap_refuses_the_release_and_only_that() {
    let queued = |changes: &[WaitingChange<u32>]| {
        decide(&FitFacts {
            swap_queued: true,
            ..facts(changes)
        })
    };
    assert_eq!(
        queued(&[waiting(1, ChangeCause::RunningNeed, 41)]),
        FitDecision::Wait(FitWait::SwapQueued {
            projected_bytes: 101
        })
    );
    assert_eq!(
        granted(queued(&[waiting(1, ChangeCause::RunningNeed, 40)])),
        Some(1)
    );
}

#[test]
fn a_need_that_does_not_fit_starts_beside_a_level_that_holds_nothing() {
    let decided = |changes: &[WaitingChange<u32>]| {
        decide(&FitFacts {
            beside_empty: true,
            ..facts(changes)
        })
    };
    let needed = [
        waiting(1, ChangeCause::RunningNeed, 41),
        waiting(2, ChangeCause::FirstAllocation, 1),
    ];
    let projected_bytes = 101;
    let grant = FitDecision::Grant {
        key: 1,
        projected_bytes,
    };
    assert_eq!(decided(&needed), grant);
    for cause in ChangeCause::ALL {
        if cause != ChangeCause::RunningNeed {
            let past = decided(&[waiting(1, cause, 41)]);
            assert_eq!(past, FitDecision::Wait(FitWait::NoRoom), "{cause:?}");
        }
    }
}

#[test]
fn a_change_that_did_not_start_lets_the_others_go_first() {
    let mut changes = [
        waiting(1, ChangeCause::Shrink, 10),
        waiting(2, ChangeCause::Regrow, 10),
    ];
    changes[0].passed_over = true;
    assert_eq!(granted(decide(&facts(&changes))), Some(2));
    assert_eq!(granted(decide(&facts(&changes[..1]))), Some(1));
    // Not so a needed growth.
    changes[0].cause = ChangeCause::RunningNeed;
    assert_eq!(granted(decide(&facts(&changes))), Some(1));
}

// Two changes no drain can begin, ahead in the order of one that can.
#[test]
fn every_change_gets_its_turn_beside_others_that_never_start() {
    let mut passed = PassedOver::default();
    let mut turns = Vec::new();
    for _ in 0..24 {
        let mut changes = [
            waiting(1, ChangeCause::Shrink, 10),
            waiting(2, ChangeCause::Shrink, 20),
            waiting(3, ChangeCause::Regrow, 30),
        ];
        passed.mark(&mut changes);
        let key = granted(decide(&facts(&changes))).unwrap();
        passed.note(key);
        turns.push(key);
    }
    assert_eq!(turns[..3], [1, 2, 3], "in order, each once");
    for turns in turns.windows(4) {
        assert!((1..=3).all(|key| turns.contains(&key)), "{turns:?}");
    }
    // One that stopped waiting starts afresh.
    passed.mark(&mut []);
    let mut again = [
        waiting(1, ChangeCause::Shrink, 10),
        waiting(3, ChangeCause::Regrow, 30),
    ];
    passed.mark(&mut again);
    assert!(again.iter().all(|change| !change.passed_over));
}

/// A change's life: waits, runs for a few steps holding both generations, then
/// leaves the old one retiring for a few more.
#[derive(Debug, Clone, Copy)]
struct Life {
    cause: ChangeCause,
    adds: u64,
    frees: u64,
    runs: u32,
    retires: u32,
}

fn life() -> impl Strategy<Value = Life> {
    (
        0..ChangeCause::ALL.len(),
        1..60u64,
        0..60u64,
        1..4u32,
        0..4u32,
    )
        .prop_map(|(cause, adds, frees, runs, retires)| Life {
            cause: ChangeCause::ALL[cause],
            adds,
            frees,
            runs,
            retires,
        })
}

proptest! {
    /// Never two in flight, never past the target, and once nothing else holds
    /// the memory every change that waits has started.
    #[test]
    fn changes_run_alone_within_the_target_and_each_starts_once_room_exists(
        lives in prop::collection::vec(life(), 1..12),
        crowding in 0..300u64,
        crowded_for in 0..30usize,
    ) {
        const TARGET: u64 = 200;
        let mut held = 0u64;
        let mut waits: Vec<usize> = (0..lives.len()).collect();
        let mut running: Option<(usize, u32)> = None;
        let mut retiring: Option<(u64, u32)> = None;
        for step in 0..400 {
            let beside = if step < crowded_for { crowding } else { 0 };
            if let Some((at, left)) = running {
                running = Some((at, left - 1)).filter(|(_, left)| *left > 0);
                if running.is_none() {
                    // Only what the level holds can retire.
                    let old = lives[at].frees.min(held - lives[at].adds);
                    retiring = Some((old, lives[at].retires));
                }
            } else if let Some((old, left)) = retiring {
                retiring = (left > 0).then(|| (old, left - 1));
                if retiring.is_none() {
                    held -= old;
                }
            }
            let changes: Vec<_> = waits
                .iter()
                .map(|&at| waiting(at as u32, lives[at].cause, lives[at].adds))
                .collect();
            let decision = decide(&FitFacts {
                target_bytes: TARGET,
                held_bytes: held + beside,
                owed_bytes: 0,
                in_flight: running.is_some(),
                leaving: retiring.is_some(),
                swap_queued: false,
                beside_empty: false,
                waiting: &changes,
            });
            match decision {
                FitDecision::Grant { key, projected_bytes } => {
                    prop_assert!(running.is_none() && retiring.is_none());
                    let at = key as usize;
                    held += lives[at].adds;
                    prop_assert_eq!(projected_bytes, held + beside);
                    prop_assert!(held + beside <= TARGET);
                    waits.retain(|&waits| waits != at);
                    running = Some((at, lives[at].runs));
                }
                FitDecision::ReleaseBeside { projected_bytes } => {
                    prop_assert!(projected_bytes > TARGET);
                    let needed = changes
                        .iter()
                        .filter(|change| change.cause == ChangeCause::RunningNeed)
                        .map(|change| held + beside + change.transient_bytes);
                    prop_assert_eq!(needed.min(), Some(projected_bytes));
                }
                FitDecision::Wait(FitWait::NoRoom) => prop_assert!(
                    changes.iter().all(|change| held + beside + change.transient_bytes > TARGET)
                ),
                FitDecision::Wait(_) => {}
            }
            // What the levels keep leaves as their play goes on.
            if running.is_none() && retiring.is_none() && step >= crowded_for {
                held = held.saturating_sub(20);
            }
        }
        prop_assert!(waits.is_empty(), "still waiting: {waits:?}");
    }
}
