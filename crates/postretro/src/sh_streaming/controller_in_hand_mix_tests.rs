//! A seeded mix drives the in-hand cap's rule through everything a
//! renderer can return: class flips both ways, open placements named and
//! not, finished, kept, yielded or undone, blocked and tried returns,
//! landings, growths (asks, joins, the sizing hold, the swap, charged
//! waiters and deferred asks), replacement clears, retirement deferrals,
//! refusals and drops. A small model of the renderer replies to each
//! hand-off as the renderer's rules have it.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use std::collections::{BTreeMap, BTreeSet};

use super::in_hand::MAX_SH_IN_HAND_BYTES;
use super::stream_tests::{MIB, hand_off, ids, independent, ready_all, view};
use super::waits::SH_WAIT_CEILING_DRAINS;
use super::*;

/// SplitMix64: a seeded, reproducible sequence.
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

/// The modelled growth: sized for some drains (the pool held), then
/// spread for some more, then swapped.
enum Phase {
    Sizing(u64),
    Spreading(u64),
}

struct Growth {
    phase: Phase,
    waiters: BTreeSet<u32>,
}

/// How often each path ran, so the mix proves it drove them.
#[derive(Default, Debug, Clone, Copy)]
struct Seen {
    yields: u32,
    lone_over_cap: u32,
    blocked: u32,
    flips: u32,
    promoted_held: u32,
    unnamed_rides: u32,
    tried_returns: u32,
    asks: u32,
    sizing_drains: u32,
    swaps: u32,
    charged_tries: u32,
    spent: u32,
    clears: u32,
    deferred: u32,
    refused: u32,
    pool_refused: u32,
    dropped: u32,
}

impl Seen {
    fn add(&mut self, other: Seen) {
        self.yields += other.yields;
        self.lone_over_cap += other.lone_over_cap;
        self.blocked += other.blocked;
        self.flips += other.flips;
        self.promoted_held += other.promoted_held;
        self.unnamed_rides += other.unnamed_rides;
        self.tried_returns += other.tried_returns;
        self.asks += other.asks;
        self.sizing_drains += other.sizing_drains;
        self.swaps += other.swaps;
        self.charged_tries += other.charged_tries;
        self.spent += other.spent;
        self.clears += other.clears;
        self.deferred += other.deferred;
        self.refused += other.refused;
        self.pool_refused += other.pool_refused;
        self.dropped += other.dropped;
    }
}

/// The renderer as the mix models it: its one open placement, named in the
/// outcome or not (holding mandatory room); the placed clusters whose
/// writes are out; clusters short of room until a growth swaps; the open
/// growth; a swap's waiters still to try; and a replacement clear's drains.
#[derive(Default)]
struct Model {
    open: Option<(u32, bool)>,
    unlanded: Vec<u32>,
    short: BTreeSet<u32>,
    growth: Option<Growth>,
    charged: BTreeSet<u32>,
    clear: u64,
    /// Drains in a row that deferred a growth ask for a waiter yet to try.
    deferring: u32,
    /// Each charged waiter's drains since its swap without a try.
    charged_age: BTreeMap<u32, u64>,
    seen: Seen,
}

fn is_mandatory(c: &ShResidencyController, cluster_id: u32) -> bool {
    c.states[cluster_id as usize]
        .class
        .is_some_and(TargetClass::is_mandatory)
}

/// The hand-off's invariants: the cap (a lone cluster apart), riders
/// uncharged, the open placement carried, no optional bytes but an open
/// placement's past held mandatory work, and an empty stream never leaving
/// a cluster waiting.
fn check_hand_off(
    c: &ShResidencyController,
    model: &mut Model,
    batch: &ShDrainBatch,
    charged: u64,
    in_hand: u64,
    targeted_ready: bool,
    sizing: bool,
) {
    let cap = MAX_SH_IN_HAND_BYTES;
    let handed = ids(batch);
    let len = |id: u32| {
        batch
            .ready
            .iter()
            .find(|p| p.chunk.cluster_id == id)
            .map_or(0, |p| p.chunk.bytes.len() as u64)
    };
    let bytes: u64 = handed.iter().map(|&id| len(id)).sum();
    let lone = in_hand == 0 && handed.len() == 1;
    assert!(
        handed.is_empty() || in_hand + bytes <= cap || lone,
        "{in_hand} in hand and {handed:?} ({bytes}) handed pass the cap"
    );
    if lone && bytes > cap {
        model.seen.lone_over_cap += 1;
    }
    let offered: u64 = handed
        .iter()
        .filter(|&&id| !c.states[id as usize].waiting)
        .map(|&id| len(id))
        .sum();
    assert_eq!(charged, offered, "riders ride uncharged: {handed:?}");
    if let Some((open, named)) = model.open
        && c.is_targeted(open)
        && (named || is_mandatory(c, open))
    {
        assert!(handed.contains(&open), "open placement {open} left out");
        model.seen.unnamed_rides += u32::from(!named);
    }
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
    if in_hand == 0 && targeted_ready && !sizing {
        assert!(!handed.is_empty(), "a cluster was stranded");
    }
}

/// The growth's work at the drain's start: the waiters pruned to the
/// mandatory targets, the size returning, the spread, the swap. Returns
/// whether the swap is this drain's.
fn advance_growth(
    c: &ShResidencyController,
    model: &mut Model,
    rng: &mut Mix,
    mandatory: &[u32],
) -> bool {
    let Some(growth) = model.growth.as_mut() else {
        return false;
    };
    growth
        .waiters
        .retain(|&id| c.is_targeted(id) && mandatory.binary_search(&id).is_ok());
    match growth.phase {
        Phase::Sizing(0) => growth.phase = Phase::Spreading(1 + rng.below(3)),
        Phase::Sizing(drains) => growth.phase = Phase::Sizing(drains - 1),
        Phase::Spreading(0) => return true,
        Phase::Spreading(drains) => growth.phase = Phase::Spreading(drains - 1),
    }
    false
}

/// One drain of the mix: the hand-off, its invariants, and the modelled
/// renderer's reply. While `settling`, nothing new goes wrong: the renderer
/// places and lands all it can, and only growths already needed run.
fn mix_drain(c: &mut ShResidencyController, model: &mut Model, rng: &mut Mix, settling: bool) {
    let in_hand = c.in_hand_bytes();
    let sizing = c.renderer_sizing;
    let targeted_ready = c.ready.keys().any(|&id| c.is_targeted(id));
    // An optional rider the cap held back, mandatory now.
    for &id in c.ready.keys() {
        let state = &c.states[id as usize];
        if state.waiting
            && !state.placing
            && !state.waiting_mandatory
            && state.cap_held
            && is_mandatory(c, id)
        {
            model.seen.promoted_held += 1;
        }
    }
    let (batch, charged) = hand_off(c);
    check_hand_off(c, model, &batch, charged, in_hand, targeted_ready, sizing);
    let handed = ids(&batch);
    model.seen.sizing_drains += u32::from(sizing);

    let mandatory = batch.mandatory.clone();
    let r_mandatory = |id: u32| mandatory.binary_search(&id).is_ok();
    let mut outcome = ShDrainOutcome::default();
    let mut ready = batch.ready;

    // A replacement clear: begun only on a quiet stream, and until its last
    // drain every cluster handed returns waiting, untried.
    if model.clear == 0
        && !settling
        && !sizing
        && model.unlanded.is_empty()
        && model.open.is_none()
        && model.growth.is_none()
        && model.charged.is_empty()
        && rng.chance(1)
    {
        model.clear = 2 + rng.below(3);
        model.seen.clears += 1;
    }
    if model.clear > 0 {
        model.clear -= 1;
        if model.clear > 0 {
            for item in ready {
                outcome.waiting_blocked.push(item.chunk.cluster_id);
                outcome.waiting.push(item);
            }
            outcome.clearing = true;
            c.apply_drain_outcome(outcome).unwrap();
            return;
        }
    }

    let swapped = advance_growth(c, model, rng, &mandatory);
    let mut holds = matches!(
        model.growth,
        Some(Growth {
            phase: Phase::Sizing(_),
            ..
        })
    );
    // Nothing leaves while the pool is held.
    if !holds {
        outcome.evicted = batch.evictions;
    }
    model
        .charged
        .retain(|&id| c.is_targeted(id) && r_mandatory(id));
    // The two sides agree on who is charged.
    for &id in c.ready.keys().chain(&handed) {
        assert_eq!(
            c.states[id as usize].growth_charged,
            model.charged.contains(&id),
            "cluster {id}: controller and renderer disagree on its charge"
        );
    }
    // Each charged waiter tries within the wait ceiling. The shared budget
    // may hold one below a higher class by design, but here every mandatory
    // cluster is Visible, the highest class, so the bound has no exception.
    model.charged_age.retain(|id, _| model.charged.contains(id));
    for &id in &model.charged {
        let age = model.charged_age.entry(id).or_insert(0);
        *age += 1;
        assert!(
            *age <= SH_WAIT_CEILING_DRAINS,
            "charged waiter {id} untried for {age} drains"
        );
    }

    // The open placement first, finished, kept or yielded; one left out, or
    // holding mandatory room and mandatory no more, is undone. A swap's
    // charged waiters try next.
    let mut open = model
        .open
        .take()
        .filter(|&(id, named)| handed.contains(&id) && (named || r_mandatory(id)));
    let mut yielded = None;
    if let Some((id, true)) = open
        && batch.mandatory_cap_held
        && !r_mandatory(id)
    {
        yielded = Some(id);
        open = None;
        model.seen.yields += 1;
    }
    ready.sort_by_key(|p| !model.charged.contains(&p.chunk.cluster_id));
    if let Some(first) = open.map(|(id, _)| id).or(yielded)
        && let Some(at) = ready.iter().position(|p| p.chunk.cluster_id == first)
    {
        let item = ready.remove(at);
        ready.insert(0, item);
    }

    let mut deferred_ask = false;
    for item in ready {
        let id = item.chunk.cluster_id;
        let charged_now = model.charged.remove(&id);
        model.seen.charged_tries += u32::from(charged_now);
        if open.is_some_and(|(open, _)| open == id) {
            if settling || rng.chance(50) {
                open = None;
                outcome.placed.push(id);
            } else {
                outcome.waiting.push(item);
            }
            continue;
        }
        if yielded == Some(id) {
            outcome.waiting.push(item);
            continue;
        }
        // Held back before its try: another's open placement, a growth's
        // hold, or a growth it waits on.
        if open.is_some()
            || holds
            || model
                .growth
                .as_ref()
                .is_some_and(|growth| growth.waiters.contains(&id))
        {
            if charged_now {
                model.charged.insert(id);
            }
            outcome.waiting_blocked.push(id);
            outcome.waiting.push(item);
            model.seen.blocked += 1;
            continue;
        }
        if !settling && rng.chance(1) {
            outcome.dropped.push(id);
            model.seen.dropped += 1;
            continue;
        }
        let mandatory = r_mandatory(id);
        if !settling && mandatory && rng.chance(4) {
            model.short.insert(id);
        }
        if model.short.contains(&id) {
            if !mandatory {
                // Optional work short of room is refused at the pool.
                model.short.remove(&id);
                outcome.pool_refused.push(id);
                model.seen.pool_refused += 1;
                continue;
            }
            // In the swap's drain, or while a waiter has yet to try, the
            // ask is deferred: blocked, and a charged waiter's charge spent.
            if swapped || !model.charged.is_empty() {
                deferred_ask = true;
                outcome.waiting_blocked.push(id);
                if charged_now {
                    outcome.charge_spent.push(id);
                    model.seen.spent += 1;
                }
                outcome.waiting.push(item);
                continue;
            }
            match model.growth.as_mut() {
                Some(growth) => {
                    growth.waiters.insert(id);
                }
                None => {
                    model.growth = Some(Growth {
                        phase: Phase::Sizing(1 + rng.below(3)),
                        waiters: BTreeSet::from([id]),
                    });
                    holds = true;
                    model.seen.asks += 1;
                }
            }
            outcome.waiting.push(item);
            model.seen.tried_returns += 1;
            continue;
        }
        if !settling && mandatory && rng.chance(2) {
            outcome.deferred.push(item);
            model.seen.deferred += 1;
        } else if !settling && rng.chance(1) {
            outcome.refused.push(id);
            model.seen.refused += 1;
        } else if settling || rng.chance(55) {
            outcome.placed.push(id);
        } else if rng.chance(35) {
            // Mandatory work holding room goes unnamed half the time.
            let named = !mandatory || rng.chance(50);
            open = Some((id, named));
            model.seen.tried_returns += u32::from(!named);
            outcome.waiting.push(item);
        } else {
            // Blocked at its try (an undo): a charged waiter keeps its
            // charge, as one held back before its try does.
            if charged_now {
                model.charged.insert(id);
            }
            outcome.waiting_blocked.push(id);
            outcome.waiting.push(item);
            model.seen.blocked += 1;
        }
    }
    model.charged_age.retain(|id, _| model.charged.contains(id));
    outcome.open_placement = open.filter(|&(_, named)| named).map(|(id, _)| id);
    model.open = open;
    if swapped {
        let growth = model.growth.take().expect("a swap has a growth");
        let mut released: Vec<u32> = growth
            .waiters
            .into_iter()
            .filter(|&id| c.is_targeted(id))
            .collect();
        released.sort_unstable();
        model.charged.extend(&released);
        outcome.growth_waiters = released.clone();
        // The pool grew; a waiter may still run short, its room taken by an
        // install ranked ahead of it.
        model
            .short
            .retain(|id| released.contains(id) && rng.chance(40));
        model.seen.swaps += 1;
    }
    outcome.pool_held = holds;
    // Every waiter a growth ask waits on gets its try within a few drains.
    model.deferring = if deferred_ask && !swapped {
        model.deferring + 1
    } else {
        0
    };
    assert!(
        model.deferring < 16,
        "a growth ask deferred {} drains running for waiters {:?}",
        model.deferring,
        model.charged
    );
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
/// that flip classes both ways and drop targets, and a modelled renderer
/// returning every kind of outcome. Every hand-off keeps the cap (a lone
/// cluster apart), charges no rider, carries the open placement, lets no
/// optional bytes but its own ride past held mandatory work, and never
/// leaves the stream empty while a cluster waits outside a sizing hold.
/// Once the view holds still and the renderer places all, every target
/// lands or has failed: no growth's waiter or deferred asker is stranded.
#[test]
fn a_seeded_mix_keeps_the_cap_and_strands_no_cluster() {
    const CLUSTERS: usize = 12;
    let cap = MAX_SH_IN_HAND_BYTES;
    let mut totals = Seen::default();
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
        let mut visible = Vec::new();
        for drain in 0..800 {
            let settling = drain >= 500;
            now += 0.25;
            // The view holds for a few drains at a time, so a growth can
            // run to its swap while its waiters stay mandatory.
            if settling {
                visible = (0..CLUSTERS as u32 / 2).collect();
            } else if drain == 0 || rng.chance(12) {
                visible = (0..CLUSTERS as u32).filter(|_| rng.chance(35)).collect();
            }
            view(&mut c, &visible, now);
            ready_all(&mut c, &sizes);
            for &id in c.ready.keys() {
                if c.states[id as usize].waiting
                    && is_mandatory(&c, id) != was_mandatory[id as usize]
                {
                    model.seen.flips += 1;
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
                                | ClusterResidencyState::Failed
                        )
                    ),
                "seed {seed}: target {id} never landed: {:?}, {:?}",
                c.state(id),
                model.seen
            );
        }
        assert_eq!(c.in_hand_bytes(), 0, "seed {seed}");
        totals.add(model.seen);
    }
    // The mix reached every path it is meant to drive.
    let Seen {
        yields,
        lone_over_cap,
        blocked,
        flips,
        promoted_held,
        unnamed_rides,
        tried_returns,
        asks,
        sizing_drains,
        swaps,
        charged_tries,
        spent,
        clears,
        deferred,
        refused,
        pool_refused,
        dropped,
    } = totals;
    for (count, path) in [
        (yields, "yield"),
        (lone_over_cap, "lone cluster over the cap"),
        (blocked, "blocked return"),
        (flips, "waiting cluster changing class"),
        (promoted_held, "held optional rider turned mandatory"),
        (unnamed_rides, "unnamed mandatory placement riding"),
        (tried_returns, "tried return with no open placement named"),
        (asks, "growth ask"),
        (sizing_drains, "sizing hold"),
        (swaps, "swap"),
        (charged_tries, "charged waiter's try"),
        (spent, "charged waiter's deferred ask"),
        (clears, "replacement clear"),
        (deferred, "retirement deferral"),
        (refused, "refusal"),
        (pool_refused, "pool refusal"),
        (dropped, "drop"),
    ] {
        assert!(count > 0, "the mix never drove a {path}: {totals:?}");
    }
}
