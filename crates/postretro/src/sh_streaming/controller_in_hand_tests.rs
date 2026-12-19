//! The in-hand cap's one rule at the controller seam: the open placement
//! rides, and every other ready cluster, rider or offer, is taken in the
//! order the renderer tries them while it fits, a lone cluster on an empty
//! stream apart. A seeded mix drives the rule through class flips, yields,
//! blocked returns and clusters over the cap.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::in_hand::MAX_SH_IN_HAND_BYTES;
use super::stream_tests::{
    MIB, hand_off, hand_off_within_cap, ids, independent, ready_all, reply_placed, view,
};
use super::tests::{controller, hinted_topology};
use super::*;

/// An optional cluster over the cap, its placement open, yields to
/// mandatory work it holds out; back to wait, it is held while that work
/// is in hand, rides alone once the stream is empty, and the optional
/// offers behind it resume once it lands. Uncharged throughout.
#[test]
fn an_optional_cluster_over_the_cap_yields_then_rides_alone() {
    let cap = MAX_SH_IN_HAND_BYTES;
    let big = cap + 8 * MIB;
    let mut c = independent(3);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[big, 0, 0]);
    // Out of view: optional (hysteresis).
    view(&mut c, &[], 0.1);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0], "alone on an empty stream");
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        open_placement: Some(0),
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[0].placing);

    // M arrives: the open placement leaves it no room, so it is named.
    view(&mut c, &[1], 0.2);
    ready_all(&mut c, &[0, 4 * MIB, 0]);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0], 0), "the placement rides");
    assert!(batch.mandatory_cap_held, "named for the renderer to yield");
    assert!(c.states[1].cap_held);
    // The renderer yields: the big cluster waits, its placement undone.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[0].waiting && !c.states[0].placing);

    // M takes the room; an optional offer read meanwhile waits behind the
    // big rider, in today's order.
    view(&mut c, &[1, 2], 0.3);
    ready_all(&mut c, &[0, 0, 2 * MIB]);
    view(&mut c, &[1], 0.4);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 4 * MIB), "M alone");
    assert!(!batch.mandatory_cap_held);
    assert!(c.states[0].cap_held && c.states[2].cap_held);
    reply_placed(&mut c, &batch, &[]);
    // M in hand: the stream is not empty, so nothing over the cap goes.
    let (batch, _) = hand_off_within_cap(&mut c);
    assert!(batch.ready.is_empty());
    reply_placed(&mut c, &batch, &[1]);

    // M landed: the big rider goes alone, uncharged; the offer behind it
    // stays held.
    assert_eq!(c.in_hand_bytes(), 0);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0], 0), "alone, riding");
    assert!(c.states[2].cap_held);
    reply_placed(&mut c, &batch, &[]);
    assert_eq!(c.in_hand_bytes(), big);
    let (batch, _) = hand_off(&mut c);
    assert!(
        batch.ready.is_empty(),
        "nothing beside it while it is in hand"
    );
    reply_placed(&mut c, &batch, &[0]);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!(
        (ids(&batch), charged),
        (vec![2], 2 * MIB),
        "optional offers resume"
    );
}

/// An optional rider the cap holds back that turns mandatory does not ride
/// past the cap: it is taken in today's order like any other cluster, held
/// while the placed bytes leave it no room, and rides, uncharged, once
/// they land.
#[test]
fn a_held_optional_rider_turned_mandatory_waits_for_room() {
    let mut c = independent(3);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c, &[10 * MIB, 8 * MIB, 0]);
    // Out of view, 1 is optional (hysteresis).
    view(&mut c, &[0], 0.1);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [0], "the budget's first item");
    reply_placed(&mut c, &batch, &[]);
    // 1 is handed and returned untried: an optional rider.
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        waiting_blocked: vec![1],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    // M takes 16 MiB of the room; the rider no longer fits beside it.
    view(&mut c, &[0, 2], 0.2);
    ready_all(&mut c, &[0, 0, 16 * MIB]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [2]);
    assert!(c.states[1].cap_held);
    reply_placed(&mut c, &batch, &[]);
    assert_eq!(c.in_hand_bytes(), 26 * MIB);

    // In view again: mandatory, but 6 MiB of room is all there is.
    view(&mut c, &[0, 1, 2], 0.3);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert!(batch.ready.is_empty(), "{:?}", ids(&batch));
    assert_eq!(charged, 0);
    assert!(!batch.mandatory_cap_held, "no optional placement holds it");
    let rider = &c.states[1];
    assert!(rider.waiting && rider.cap_held, "still waiting, uncharged");
    reply_placed(&mut c, &batch, &[0]);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 0), "room returned");
}

/// A swap's charged waiter is taken ahead of every other cluster, as the
/// renderer tries it: a cluster of a higher class taking its room first
/// would ask a growth the renderer defers until the waiter has tried, and
/// so keep it out drain after drain.
#[test]
fn a_charged_waiter_takes_the_cap_ahead_of_a_higher_class_cluster() {
    // 0 and 2 are drawn (Visible); 1 is pinned (Pinned, below Visible).
    let mut c = controller(hinted_topology(
        vec![0, 1, 2],
        vec![vec![]; 3],
        Vec::new(),
        std::collections::BTreeSet::from([1]),
        Vec::new(),
    ));
    view(&mut c, &[], 0.0);
    ready_all(&mut c, &[0, 20 * MIB, 0]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    // 1 tried and waits on a growth: it rides every hand-off.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    view(&mut c, &[2], 0.1);
    ready_all(&mut c, &[0, 0, 8 * MIB]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1, 2]);
    let back: Vec<_> = batch
        .ready
        .into_iter()
        .filter(|prepared| prepared.chunk.cluster_id == 1)
        .collect();
    c.apply_drain_outcome(ShDrainOutcome {
        placed: vec![2],
        waiting: back,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    // 0 in view, 8 MiB: no room beside the riding waiter. The swap's
    // drain names 1 for the charge.
    view(&mut c, &[0, 2], 0.2);
    ready_all(&mut c, &[8 * MIB, 0, 0]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    assert!(c.states[0].cap_held);
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        growth_waiters: vec![1],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[1].growth_charged && !c.states[1].waiting);

    // 24 MiB of room: in today's order 0 would take 8 and leave the waiter
    // out. The waiter goes first.
    assert_eq!(c.in_hand_bytes(), 8 * MIB);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 20 * MIB));
    assert!(c.states[0].cap_held, "0 waits for room");
}

/// Mandatory work that tried and still waits, its room being made by a
/// placement the renderer does not name, keeps riding ahead of a cluster
/// that outranks it, so its placement is never undone for room; one held
/// back before its try is taken in today's order like any other.
#[test]
fn a_mandatory_cluster_whose_room_is_being_made_keeps_riding() {
    let mut c = independent(2);
    view(&mut c, &[1], 0.0);
    ready_all(&mut c, &[0, 20 * MIB]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    // 1 tried: its room is being made, the placement unnamed.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[1].waiting_tried);
    // 0 outranks it in today's order and would take its room.
    view(&mut c, &[0, 1], 0.1);
    ready_all(&mut c, &[20 * MIB, 0]);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 0), "the rider rides");
    assert!(c.states[0].cap_held);
    // Held back before its try this time: taken in today's order.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        waiting_blocked: vec![1],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(!c.states[1].waiting_tried);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [0], "0 first in today's order");
    assert!(c.states[1].cap_held);
}

/// SplitMix64: a seeded, reproducible sequence for the mix below.
struct Mix(u64);

impl Mix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

/// The renderer as the mix models it: its one open placement, named in the
/// outcome or not (holding mandatory room), and the placed clusters whose
/// writes are out.
#[derive(Default)]
struct Model {
    open: Option<(u32, bool)>,
    unlanded: Vec<u32>,
    yields: u32,
    lone_over_cap: u32,
    blocked: u32,
    flips: u32,
}

fn is_mandatory(c: &ShResidencyController, cluster_id: u32) -> bool {
    c.states[cluster_id as usize]
        .class
        .is_some_and(TargetClass::is_mandatory)
}

/// One drain of the mix: the hand-off, its invariants, and the modelled
/// renderer's reply. While `settling`, the renderer places and lands all.
fn mix_drain(c: &mut ShResidencyController, model: &mut Model, rng: &mut Mix, settling: bool) {
    let cap = MAX_SH_IN_HAND_BYTES;
    let in_hand = c.in_hand_bytes();
    let targeted_ready = c.ready.keys().any(|&id| c.is_targeted(id));
    let (batch, _) = hand_off(c);
    let handed = ids(&batch);
    let bytes: u64 = batch.ready.iter().map(|p| p.chunk.bytes.len() as u64).sum();

    // The cap: placed, unlanded, riding and offered bytes stay within it,
    // a lone cluster on an empty stream apart.
    let lone = in_hand == 0 && handed.len() == 1;
    assert!(
        handed.is_empty() || in_hand + bytes <= cap || lone,
        "{in_hand} in hand and {handed:?} ({bytes}) handed pass the cap"
    );
    if lone && bytes > cap {
        model.lone_over_cap += 1;
    }
    // An open placement rides while it is a target; an unnamed one, which
    // holds mandatory room, while it is mandatory too (demoted, it is undone
    // and its room returns).
    if let Some((open, named)) = model.open
        && c.is_targeted(open)
        && (named || is_mandatory(c, open))
    {
        assert!(handed.contains(&open), "open placement {open} left out");
    }
    // No optional bytes but an open placement's ride while mandatory work
    // is held back.
    let mandatory_held = c
        .ready
        .keys()
        .any(|&id| c.states[id as usize].cap_held && is_mandatory(c, id));
    if mandatory_held {
        for &id in &handed {
            assert!(
                is_mandatory(c, id) || model.open.is_some_and(|(open, _)| open == id),
                "optional {id} rides while mandatory work is held"
            );
        }
    }
    // With the stream empty, a waiting cluster always goes.
    if in_hand == 0 && targeted_ready {
        assert!(!handed.is_empty(), "a cluster was stranded");
    }

    // The renderer: the open placement first, finished, kept open or
    // yielded; while one stays open the rest wait blocked. One left out, or
    // holding mandatory room and mandatory no more, is undone.
    let renderer_mandatory = |id: u32| batch.mandatory.binary_search(&id).is_ok();
    let mut open = model
        .open
        .take()
        .filter(|&(id, named)| handed.contains(&id) && (named || renderer_mandatory(id)));
    let mut yielded = None;
    if let Some((id, true)) = open
        && batch.mandatory_cap_held
        && !renderer_mandatory(id)
    {
        yielded = Some(id);
        open = None;
        model.yields += 1;
    }
    let mut prepared = batch.ready;
    if let Some(first) = open.map(|(id, _)| id).or(yielded)
        && let Some(at) = prepared.iter().position(|p| p.chunk.cluster_id == first)
    {
        let item = prepared.remove(at);
        prepared.insert(0, item);
    }
    let mut outcome = ShDrainOutcome {
        evicted: batch.evictions,
        ..ShDrainOutcome::default()
    };
    for item in prepared {
        let id = item.chunk.cluster_id;
        if open.is_some_and(|(open, _)| open == id) {
            if settling || rng.chance(50) {
                open = None;
                outcome.placed.push(id);
            } else {
                outcome.waiting.push(item);
            }
        } else if open.is_some() {
            outcome.waiting_blocked.push(id);
            outcome.waiting.push(item);
            model.blocked += 1;
        } else if yielded == Some(id) {
            outcome.waiting.push(item);
        } else if settling || rng.chance(55) {
            outcome.placed.push(id);
        } else if rng.chance(35) {
            // Mandatory work holding room goes unnamed half the time.
            open = Some((id, !renderer_mandatory(id) || rng.chance(50)));
            outcome.waiting.push(item);
        } else {
            outcome.waiting_blocked.push(id);
            outcome.waiting.push(item);
            model.blocked += 1;
        }
    }
    outcome.open_placement = open.filter(|&(_, named)| named).map(|(id, _)| id);
    model.open = open;
    let mut unlanded = std::mem::take(&mut model.unlanded);
    unlanded.extend(&outcome.placed);
    for id in unlanded {
        if settling || rng.chance(40) {
            outcome.installed.push(id);
        } else {
            model.unlanded.push(id);
        }
    }
    c.apply_drain_outcome(outcome).unwrap();
    c.promote_composed_clusters();
}

/// A seeded mix over many drains: cluster sizes up to past the cap, views
/// that flip classes both ways and drop targets, open placements kept,
/// finished and yielded, blocked returns and landings at random. Every
/// hand-off keeps the cap (a lone cluster apart), carries the open
/// placement, lets no optional bytes but its own ride past held mandatory
/// work, and never leaves the stream empty while a cluster waits. Once the
/// view holds still and the renderer places all, every target lands.
#[test]
fn a_seeded_mix_keeps_the_cap_and_strands_no_cluster() {
    const CLUSTERS: usize = 12;
    let cap = MAX_SH_IN_HAND_BYTES;
    let mut totals = Model::default();
    for seed in 0..8u64 {
        let mut rng = Mix(seed);
        let sizes: Vec<u64> = (0..CLUSTERS)
            .map(|_| match rng.below(10) {
                0 => cap + (1 + rng.below(8)) * MIB,
                1..=3 => (8 + rng.below(16)) * MIB,
                _ => (1 + rng.below(6)) * MIB,
            })
            .collect();
        let mut c = independent(CLUSTERS);
        let mut model = Model::default();
        let mut now = 0.0;
        let mut was_mandatory = [false; CLUSTERS];
        for drain in 0..600 {
            let settling = drain >= 400;
            now += 0.25;
            let visible: Vec<u32> = if settling {
                (0..CLUSTERS as u32 / 2).collect()
            } else {
                (0..CLUSTERS as u32).filter(|_| rng.chance(35)).collect()
            };
            view(&mut c, &visible, now);
            ready_all(&mut c, &sizes);
            for &id in c.ready.keys() {
                let mandatory = is_mandatory(&c, id);
                if c.states[id as usize].waiting && mandatory != was_mandatory[id as usize] {
                    model.flips += 1;
                }
            }
            for id in 0..CLUSTERS as u32 {
                was_mandatory[id as usize] = is_mandatory(&c, id);
            }
            mix_drain(&mut c, &mut model, &mut rng, settling);
        }
        for id in 0..CLUSTERS as u32 {
            assert!(
                !c.is_targeted(id)
                    || matches!(
                        c.state(id),
                        Some(
                            ClusterResidencyState::InstalledUncomposed
                                | ClusterResidencyState::Sampleable
                        )
                    ),
                "seed {seed}: target {id} never landed: {:?}",
                c.state(id)
            );
        }
        assert_eq!(c.in_hand_bytes(), 0, "seed {seed}");
        totals.yields += model.yields;
        totals.lone_over_cap += model.lone_over_cap;
        totals.blocked += model.blocked;
        totals.flips += model.flips;
    }
    // The mix reached every path it is meant to drive.
    assert!(totals.yields > 0, "no yield");
    assert!(
        totals.lone_over_cap > 0,
        "no cluster over the cap went alone"
    );
    assert!(totals.blocked > 0, "no blocked return");
    assert!(totals.flips > 0, "no waiting cluster changed class");
}
