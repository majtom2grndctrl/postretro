//! Per-drain limits over model drains of a CPU-only state: eviction,
//! placement and promotion under their counted ceilings and on a test clock,
//! resumable inside a cluster, in the request's order. Capacity (carried
//! victims, held room) needs GPU pools: `gpu/carried_victim_tests.rs`.
//! See: context/lib/testing_guide.md §Resource bounds, §Deterministic time

use std::time::Duration;

use super::drain_limits::{
    CHEAP_RECORDS_PER_CLOCK_READ, DrainBudget, DrainCeilings, DrainLimits, DrainWork, LimitedStep,
    RUN_PIECE_WORDS,
};
use super::eviction_tests::EvictionSnapshot;
use super::free_ranges;
use super::install_tests::SyntheticMap;
use super::pool_admission::{Departures, PoolAdmission};
use super::pool_demand::PoolDemand;
use super::requests::WordRequest;
use super::word_changes_tests::{cohort_map, compose};
use super::*;

/// A CPU-only state and the map it streams, drained as the renderer drains
/// it, less the GPU: promotion and the open eviction, the ready installs,
/// then the departures.
struct Model {
    map: SyntheticMap,
    state: ShResidencyState,
    references: ProbeDepthTileReferences,
}

impl Model {
    fn new(map: SyntheticMap) -> Self {
        let mut state = map.state();
        state.targets = (0..map.cluster_count()).collect();
        let probes = state.sampled_words.len() as u32;
        Self {
            map,
            state,
            references: ProbeDepthTileReferences::from_section(None, probes.max(1)),
        }
    }

    /// Every cluster installed, composed and promoted, unlimited.
    fn resident(map: SyntheticMap) -> Self {
        let mut model = Self::new(map);
        let all: Vec<u32> = (0..model.map.cluster_count()).collect();
        let (outcome, _) = model.drain(&all, &[]);
        assert_eq!(outcome.placed, all);
        compose(&mut model.state);
        model.drain(&[], &[]);
        assert_eq!(model.state.sampleable.len(), all.len());
        model
    }

    fn limit(&mut self, ceilings: DrainCeilings) {
        self.state.limits = DrainLimits {
            ceilings,
            time: None,
            clock: Default::default(),
        };
    }

    /// One drain over `ready` (re-sent while they wait) and `evictions`.
    fn drain(&mut self, ready: &[u32], evictions: &[u32]) -> (ShDrainOutcome, DrainWork) {
        let state = &mut self.state;
        state.budget = DrainBudget::play(&state.limits);
        let mut outcome = ShDrainOutcome::default();
        let mut request = WordRequest::default();
        state
            .promote_and_evict(&mut request, &self.references, Vec::new(), &mut outcome)
            .unwrap();
        state
            .send_words_without_gpu(&self.references, request)
            .unwrap();
        let ready = ready
            .iter()
            .map(|&cluster| self.map.prepared(state, cluster))
            .collect();
        let mut departures = Departures::new(evictions.to_vec());
        state
            .install_ready(
                None,
                ready,
                PoolAdmission::default(),
                &mut departures,
                &mut outcome,
            )
            .unwrap();
        let mut request = WordRequest::default();
        state
            .evict_departures(
                &mut request,
                &self.references,
                &mut departures,
                &mut outcome,
            )
            .unwrap();
        state
            .stage_word_changes(&mut request, &self.references)
            .unwrap();
        state
            .send_words_without_gpu(&self.references, request)
            .unwrap();
        outcome.installed = state.take_landed_installs();
        outcome.evicting = state.open_eviction_cluster().into_iter().collect();
        let work = state.budget.work;
        state.budget = DrainBudget::unlimited();
        (outcome, work)
    }

    /// Drain `ready` until no undo is open, each drain's work returned.
    fn finish_undos(&mut self, ready: &[u32]) -> Vec<(ShDrainOutcome, DrainWork)> {
        let mut drains = Vec::new();
        while !self.state.open_undos.is_empty() {
            assert!(drains.len() < 10_000, "the undo finishes");
            drains.push(self.drain(ready, &[]));
        }
        drains
    }

    /// Drain `departures` (in that order) until every one has left, as the
    /// controller re-requests what a drain did not confirm. Returns each
    /// drain's outcome and work.
    fn depart(&mut self, departures: &[u32]) -> Vec<(ShDrainOutcome, DrainWork)> {
        for cluster in departures {
            self.state.targets.remove(cluster);
        }
        let mut left: Vec<u32> = departures.to_vec();
        let mut drains = Vec::new();
        while !left.is_empty() {
            assert!(drains.len() < 10_000, "the cohort leaves");
            let (outcome, work) = self.drain(&[], &left);
            left.retain(|cluster| !outcome.evicted.contains(cluster));
            drains.push((outcome, work));
        }
        drains
    }
}

fn eviction_ceilings(walked: u64, words: u64, rows: u64) -> DrainCeilings {
    DrainCeilings {
        evict_walked: walked,
        evict_released_words: words,
        evict_cleared_rows: rows,
        evict_requested_writes: words + rows,
        ..DrainCeilings::UNLIMITED
    }
}

fn assert_under_eviction_ceilings(work: &DrainWork, ceilings: &DrainCeilings) {
    assert!(work.evict_walked <= ceilings.evict_walked, "{work:?}");
    assert!(
        work.evict_released_words <= ceilings.evict_released_words,
        "{work:?}"
    );
    assert!(
        work.evict_cleared_rows <= ceilings.evict_cleared_rows,
        "{work:?}"
    );
    assert!(
        work.evict_requested_writes <= ceilings.evict_requested_writes,
        "{work:?}"
    );
    assert!(work.evict_released_words <= work.evict_walked);
}

// AC 25 (P5, P27, P42) and AC 28 (P6): a cohort of 64 and of 256 clusters
// departs under counted ceilings. Every drain stays under each ceiling, the
// cohort spans drains, and each drain confirms the clusters that finished,
// in the request's order. Then a row ceiling alone bounds the rows, and a
// cohort whose storage its neighbours still hold is bounded in walked
// records while releasing less than it walks.
#[test]
fn a_departing_cohort_stays_under_every_eviction_ceiling_at_64_and_256() {
    for clusters in [64, 256] {
        let ceilings = eviction_ceilings(700, 600, 12);
        let mut model = Model::resident(cohort_map(clusters));
        model.limit(ceilings);
        // The controller's order, least recently seen first: here, reversed.
        let order: Vec<u32> = (0..clusters).rev().collect();
        let drains = model.depart(&order);
        assert!(drains.len() > 4, "{clusters}: the cohort spans drains");
        let mut confirmed = Vec::new();
        for (outcome, work) in &drains {
            assert_under_eviction_ceilings(work, &ceilings);
            assert!(work.records[LimitedStep::Eviction as usize] >= 1);
            confirmed.extend(outcome.evicted.iter().copied());
        }
        assert_eq!(confirmed, order, "{clusters}: in the request's order");
        assert!(model.state.installed.is_empty());
        assert!(model.state.storage_refs.is_empty());
        let rows: u64 = drains.iter().map(|(_, work)| work.evict_cleared_rows).sum();
        assert!(
            rows > ceilings.evict_cleared_rows,
            "{clusters}: rows span drains"
        );

        // Rows alone: a row ceiling of two holds whatever the words allow.
        let rows_only = eviction_ceilings(u64::MAX / 4, u64::MAX / 4, 2);
        let mut model = Model::resident(cohort_map(clusters));
        model.limit(rows_only);
        for (_, work) in model.depart(&order) {
            assert!(work.evict_cleared_rows <= 2, "{work:?}");
        }

        // Shared: every other cluster leaves while its neighbours hold the
        // halo bricks and moved probes they share.
        let ceilings = eviction_ceilings(300, 300, 64);
        let mut model = Model::resident(cohort_map(clusters));
        model.limit(ceilings);
        let odd: Vec<u32> = (0..clusters).filter(|cluster| cluster % 2 == 1).collect();
        let drains = model.depart(&odd);
        assert!(drains.len() > 1);
        let walked: u64 = drains.iter().map(|(_, work)| work.evict_walked).sum();
        let released: u64 = drains
            .iter()
            .map(|(_, work)| work.evict_released_words)
            .sum();
        assert!(released < walked, "{clusters}: shared storage stays");
        for (_, work) in &drains {
            assert_under_eviction_ceilings(work, &ceilings);
        }
    }
}

// AC 25's clock clause and AC 29 (P30): with the budget spent at the first
// clock read, each drain still takes one eviction record (a run piece, a
// node or a row), and its cluster's finish when that was the last, so the
// cohort keeps leaving.
#[test]
fn a_spent_clock_stops_eviction_at_the_next_record_having_done_one() {
    let mut model = Model::resident(cohort_map(16));
    let (limits, _clock) =
        DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_nanos(1), 1_000);
    model.state.limits = limits;
    let order: Vec<u32> = (0..4).collect();
    let drains = model.depart(&order);
    assert!(drains.len() > order.len(), "one record a drain");
    for (_, work) in &drains {
        let records = work.records[LimitedStep::Eviction as usize];
        // The record, and the finish of its cluster when it was the last.
        assert!((1..=2).contains(&records), "{work:?}");
    }
}

// A run of consecutive probe words longer than a record's cap leaves as
// several records of at most `RUN_PIECE_WORDS` words each, so the clock can
// stop it part-way: unlimited, one drain takes the run in two pieces; on a
// spent clock, each drain releases one piece.
#[test]
fn a_long_run_leaves_as_several_capped_records() {
    // One cluster spanning the grid's width and height: its 2,048 probes are
    // one run of dense indices.
    let map = || SyntheticMap::new([32, 16, 4], [8, 4, 1]);
    assert_eq!(map().cluster_probes(0).len(), 2 * RUN_PIECE_WORDS as usize);
    let mut model = Model::resident(map());
    let installed = &model.state.installed[&0];
    assert_eq!(installed.probes.run_count(), 1, "one run");
    let (nodes, rows) = (
        installed.referenced_nodes.len() as u64,
        installed.sparse_rows.len() as u64,
    );
    let drains = model.depart(&[0]);
    assert_eq!(drains.len(), 1);
    let work = &drains[0].1;
    assert_eq!(work.evict_released_words, 2 * u64::from(RUN_PIECE_WORDS));
    // Two word pieces, a record per node and row, and the cluster's finish.
    assert_eq!(
        work.records[LimitedStep::Eviction as usize],
        2 + nodes + rows + 1,
        "{work:?}"
    );

    let mut model = Model::resident(map());
    let (limits, _clock) =
        DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_nanos(1), 1_000);
    model.state.limits = limits;
    let drains = model.depart(&[0]);
    let released: Vec<u64> = drains
        .iter()
        .map(|(_, work)| work.evict_released_words)
        .take_while(|&words| words > 0)
        .collect();
    assert_eq!(released, [u64::from(RUN_PIECE_WORDS); 2], "a piece a drain");
}

/// `clusters` placed one drain after another while they wait, then composed
/// and promoted: each drain's work, until every cluster is sampleable.
fn place_and_promote(model: &mut Model, clusters: &[u32]) -> Vec<(ShDrainOutcome, DrainWork)> {
    let mut drains = Vec::new();
    let mut unplaced: Vec<u32> = clusters.to_vec();
    while model.state.sampleable.len() < clusters.len() {
        assert!(drains.len() < 10_000, "every cluster places and promotes");
        let (outcome, work) = model.drain(&unplaced, &[]);
        // One placement open: every other ready cluster waits on it.
        if let Some(open) = model.state.open_placement_cluster() {
            assert!(
                outcome
                    .waiting
                    .iter()
                    .all(|prepared| prepared.chunk.cluster_id == open
                        || !outcome.placed.contains(&prepared.chunk.cluster_id)),
                "one placement open"
            );
        }
        unplaced.retain(|cluster| !outcome.placed.contains(cluster));
        compose(&mut model.state);
        drains.push((outcome, work));
    }
    drains
}

fn assert_under_placement_ceilings(work: &DrainWork, ceilings: &DrainCeilings) {
    assert!(work.place_nodes <= ceilings.place_nodes, "{work:?}");
    assert!(work.place_patches <= ceilings.place_patches, "{work:?}");
    assert!(work.place_rows <= ceilings.place_rows, "{work:?}");
    assert!(work.promote_words <= ceilings.promote_words, "{work:?}");
}

// AC 26 (P88): 8 clusters, then 32, place and promote with every drain
// under its node, patch, row-header and promoted-word ceilings.
#[test]
fn placement_and_promotion_stay_under_their_ceilings_at_8_and_32() {
    for map in [
        SyntheticMap::new([16, 8, 4], [1, 1, 1]),
        SyntheticMap::new([32, 16, 4], [1, 1, 1]),
    ] {
        let clusters: Vec<u32> = (0..map.cluster_count()).collect();
        let ceilings = DrainCeilings {
            place_nodes: 3,
            place_patches: 100,
            place_rows: 4,
            promote_words: 100,
            ..DrainCeilings::UNLIMITED
        };
        let mut model = Model::new(map);
        model.limit(ceilings);
        let drains = place_and_promote(&mut model, &clusters);
        assert!(drains.len() > clusters.len(), "placements span drains");
        for (_, work) in &drains {
            assert_under_placement_ceilings(work, &ceilings);
        }
    }
}

// AC 26 (P88): one cluster of more than four times the patch ceiling
// places across drains with nothing reading it (not installed, nothing
// sent) until its placement completes, while a second cluster waits; then
// it promotes across drains and is sampleable only once its last word is.
#[test]
fn a_cluster_four_times_the_ceiling_places_and_promotes_across_drains() {
    let map = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    assert_eq!(map.cluster_count(), 2);
    let probes = map.cluster_probes(0).len() as u64;
    let ceilings = DrainCeilings {
        place_patches: probes / 4,
        promote_words: probes / 4,
        ..DrainCeilings::UNLIMITED
    };
    let mut model = Model::new(map);
    model.limit(ceilings);
    let sent = model.state.installs_sent();
    let mut placing = 0;
    loop {
        let (outcome, work) = model.drain(&[0, 1], &[]);
        assert!(work.place_patches <= ceilings.place_patches);
        if outcome.placed.contains(&0) {
            break;
        }
        placing += 1;
        // Open: read by nothing, nothing sent, the other cluster waits.
        assert_eq!(model.state.open_placement_cluster(), Some(0));
        assert!(!model.state.installed.contains_key(&0));
        assert_eq!(model.state.installs_sent(), sent);
        assert!(outcome.placed.is_empty());
        let waiting: Vec<u32> = outcome
            .waiting
            .iter()
            .map(|prepared| prepared.chunk.cluster_id)
            .collect();
        assert_eq!(waiting, [0, 1]);
    }
    assert!(placing >= 4, "{placing} drains open");
    compose(&mut model.state);
    let mut promoting = 0;
    loop {
        let (_, work) = model.drain(&[], &[]);
        assert!(work.promote_words <= ceilings.promote_words);
        if model.state.sampleable.contains(&0) {
            break;
        }
        promoting += 1;
        assert!(model.state.pending_promotion.contains(&0));
    }
    assert!(promoting >= 3, "{promoting} drains part-promoted");
}

// AC 26's clock clause: with the budget spent at the first clock read,
// placement takes at most one clock group of records a drain, and at least
// one, until the cluster is placed.
#[test]
fn a_spent_clock_stops_placement_at_the_next_record_having_done_one() {
    let mut model = Model::new(SyntheticMap::new([16, 8, 4], [1, 1, 1]));
    let (limits, _clock) =
        DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_nanos(1), 1_000);
    model.state.limits = limits;
    let mut drains = 0;
    loop {
        let (outcome, work) = model.drain(&[0], &[]);
        drains += 1;
        let records = work.records[LimitedStep::Placement as usize];
        assert!(
            (1..=CHEAP_RECORDS_PER_CLOCK_READ).contains(&records),
            "{records}"
        );
        if outcome.placed == [0] {
            break;
        }
    }
    assert!(drains > 4);
}

// AC 26 (P88), the ceilings' sizing: under the play ceilings and a clock
// priced at the Mac's cheapest record (a row header, about 0.24 µs) per
// read, a cluster far richer in rows and nodes than a MiB's average (768
// sparse rows, 256 nodes, 16,384 probes) places in drains the clock ends,
// never a ceiling, so no drain leaves its budget unspent while the
// placement is open. Ceilings sized from a MiB's average mix stopped such a
// drain after 128 rows, a few percent of its budget. (Cheap records read
// the clock once per 16, so the cluster is twice the per-patch walk's.)
#[test]
fn play_ceilings_leave_the_clock_to_end_each_placement_drain() {
    const STEP_NS: u64 = 240;
    let budget = Duration::from_micros(600);
    let map = SyntheticMap::new([32, 32, 16], [8, 8, 4]);
    assert_eq!(map.cluster_count(), 1);
    let mut model = Model::new(map);
    let (limits, clock) = DrainLimits::on_test_clock(DrainCeilings::PLAY, budget, STEP_NS);
    model.state.limits = limits;
    let budget_ns = budget.as_nanos() as u64;
    let mut drains = Vec::new();
    loop {
        let before = clock.now_ns.load(std::sync::atomic::Ordering::Relaxed);
        let (outcome, work) = model.drain(&[0], &[]);
        let spent = clock.now_ns.load(std::sync::atomic::Ordering::Relaxed) - before;
        assert_under_placement_ceilings(&work, &DrainCeilings::PLAY);
        drains.push((spent, work));
        if outcome.placed == [0] {
            break;
        }
        assert!(drains.len() < 1_000, "the cluster places");
        assert!(
            spent > budget_ns,
            "drain {} stopped on a ceiling with {spent} of {budget_ns} ns spent: {work:?}",
            drains.len()
        );
    }
    let rows: u64 = drains.iter().map(|(_, work)| work.place_rows).sum();
    let nodes: u64 = drains.iter().map(|(_, work)| work.place_nodes).sum();
    assert_eq!((rows, nodes), (2 * 768, 2 * 256), "each walked twice, once");
    assert!(drains.len() >= 2, "the clock spreads it: {}", drains.len());
}

// AC 26 (P88): a cluster that leaves the targets mid-placement is undone,
// under the placement limit, every mirror and reference as before once the
// undo is done; a session end drops it.
#[test]
fn leaving_the_targets_undoes_an_open_placement_and_a_reset_drops_it() {
    let map = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let probes = map.cluster_probes(0).len() as u64;
    let mut model = Model::new(map);
    model.limit(DrainCeilings {
        place_patches: probes / 3,
        ..DrainCeilings::UNLIMITED
    });
    let before = EvictionSnapshot::of(&model.state);
    // Past its survey (three drains of patches): nodes referenced.
    for _ in 0..5 {
        model.drain(&[0], &[]);
    }
    assert_eq!(model.state.open_placement_cluster(), Some(0));
    assert_ne!(EvictionSnapshot::of(&model.state), before);
    // The controller drops a cluster that left the targets: no hand-off.
    model.state.targets.remove(&0);
    model.drain(&[], &[]);
    assert_eq!(model.state.open_placement_cluster(), None);
    model.finish_undos(&[]);
    assert_eq!(EvictionSnapshot::of(&model.state), before);

    model.state.targets.insert(0);
    model.drain(&[0], &[]);
    assert_eq!(model.state.open_placement_cluster(), Some(0));
    model.state.clear_session_mirrors();
    assert_eq!(model.state.open_placement_cluster(), None);
}

// The Task 8 interim gap closed: an abandoned placement's undo is bounded
// like the placement it undoes. A cluster that leaves the targets deep in
// its writes is undone across drains, each drain under the placement
// ceilings (past them by at most one record) and taking at least one record;
// while the undo is open no other cluster places, so nothing references
// storage a part-undone journal holds; once it is done every mirror and
// reference is as before, and the waiting cluster places. On a spent clock
// each undo drain takes at least one record and at most one clock group.
#[test]
fn an_abandoned_placements_undo_spans_drains_under_the_placement_limit() {
    let map = || SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let probes = map().cluster_probes(0).len() as u64;
    let run_into_writes = |model: &mut Model| {
        model.limit(DrainCeilings {
            place_patches: probes / 3,
            ..DrainCeilings::UNLIMITED
        });
        for _ in 0..40 {
            model.drain(&[0], &[]);
            let open = model.state.open_placement.as_ref().expect("still open");
            if open.phase == super::placement::PlacePhase::Writes && open.run > 0 {
                return;
            }
        }
        panic!("the placement reaches its writes");
    };
    let mut model = Model::new(map());
    let before = EvictionSnapshot::of(&model.state);
    run_into_writes(&mut model);
    let ceilings = DrainCeilings {
        place_patches: probes / 12,
        ..DrainCeilings::UNLIMITED
    };
    model.limit(ceilings);
    model.state.targets.remove(&0);
    let mut drains = vec![model.drain(&[1], &[])];
    assert_eq!(model.state.open_placement_cluster(), None);
    assert!(!model.state.open_undos.is_empty(), "the undo spans drains");
    drains.extend(model.finish_undos(&[1]));
    assert!(drains.len() >= 3, "{} drains", drains.len());
    let largest_run = probes;
    for (k, (outcome, work)) in drains.iter().enumerate() {
        let records = work.records[LimitedStep::Placement as usize];
        assert!(records >= 1, "drain {k} took a record");
        assert!(
            work.place_patches <= ceilings.place_patches + largest_run,
            "drain {k}: {work:?}"
        );
        if k + 1 < drains.len() {
            assert!(outcome.placed.is_empty(), "drain {k}: nothing places");
            assert_eq!(model.state.installs_sent(), 0);
        }
    }
    // Its undo done, the waiting cluster places.
    model.limit(DrainCeilings::UNLIMITED);
    let (outcome, _) = model.drain(&[1], &[]);
    let placed = drains.last().unwrap().0.placed.clone();
    assert_eq!([placed, outcome.placed].concat(), [1]);

    // Undone alone: every mirror and reference as before.
    let mut model = Model::new(map());
    run_into_writes(&mut model);
    model.limit(ceilings);
    model.state.targets.remove(&0);
    model.drain(&[], &[]);
    model.finish_undos(&[]);
    assert_eq!(EvictionSnapshot::of(&model.state), before);
    let churn = model.state.placement_churn;
    assert_eq!(churn.abandons, 1, "undone once, never begun again");

    // A spent clock: one record, at most one clock group, a drain.
    let mut model = Model::new(map());
    run_into_writes(&mut model);
    let (limits, _clock) =
        DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_nanos(1), 1_000);
    model.state.limits = limits;
    model.state.targets.remove(&0);
    let mut drains = vec![model.drain(&[], &[])];
    drains.extend(model.finish_undos(&[]));
    assert!(drains.len() > 2, "{}", drains.len());
    for (_, work) in &drains {
        let records = work.records[LimitedStep::Placement as usize];
        assert!(
            (1..=CHEAP_RECORDS_PER_CLOCK_READ).contains(&records),
            "{records}"
        );
    }
    assert_eq!(EvictionSnapshot::of(&model.state), before);
}

// AC 27 (P92): a cluster of four times the eviction limit leaves across
// drains, confirming nothing until the last. Re-targeted part-way, it
// finishes leaving and is then placed again, its references counted once.
#[test]
fn a_cluster_four_times_the_eviction_limit_leaves_across_drains() {
    let map = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let probes = map.cluster_probes(0).len() as u64;
    let mut model = Model::resident(map);
    let once = model.state.storage_refs.clone();
    model.limit(eviction_ceilings(probes / 4, probes / 4, u64::MAX / 4));
    model.state.targets.remove(&0);
    let (outcome, _) = model.drain(&[], &[0]);
    assert!(outcome.evicted.is_empty());
    assert_eq!(outcome.evicting, [0]);
    assert!(!model.state.sampleable.contains(&0), "sampled no more");
    // Re-targeted: the controller requests it no more, and it finishes all
    // the same.
    model.state.targets.insert(0);
    let mut drains = 1;
    loop {
        let (outcome, _) = model.drain(&[], &[]);
        drains += 1;
        if outcome.evicted == [0] {
            break;
        }
        assert_eq!(outcome.evicting, [0]);
    }
    assert!(drains >= 4, "{drains}");
    assert!(!model.state.installed.contains_key(&0));
    // Read and placed again: one reference per word, as before it left.
    let (outcome, _) = model.drain(&[0], &[]);
    assert_eq!(outcome.placed, [0]);
    assert_eq!(model.state.storage_refs, once);
}

// AC 28 (P6): a departure re-targeted before its turn stays resident and is
// never confirmed; the rest leave in the request's order.
#[test]
fn a_departure_retargeted_before_its_turn_stays() {
    let mut model = Model::resident(cohort_map(16));
    model.limit(eviction_ceilings(80, 80, 4));
    let order = [9, 3, 12, 0, 7];
    for cluster in order {
        model.state.targets.remove(&cluster);
    }
    let mut confirmed = Vec::new();
    let mut left: Vec<u32> = order.to_vec();
    for drain in 0..1_000 {
        if drain == 1 {
            // Cluster 7 comes back before its turn.
            model.state.targets.insert(7);
            left.retain(|&cluster| cluster != 7);
        }
        if left.is_empty() {
            break;
        }
        let (outcome, _) = model.drain(&[], &left);
        left.retain(|cluster| !outcome.evicted.contains(cluster));
        confirmed.extend(outcome.evicted);
    }
    assert_eq!(confirmed, [9, 3, 12, 0]);
    assert!(model.state.installed.contains_key(&7));
    assert!(model.state.sampleable.contains(&7));
}

// AC 37 (P8): a session reset with part of a cohort still resident and one
// eviction open releases everything with the session.
#[test]
fn a_reset_mid_cohort_leaves_no_reference_or_slot() {
    let mut model = Model::resident(cohort_map(16));
    model.limit(eviction_ceilings(100, 100, 4));
    let order: Vec<u32> = (0..16).collect();
    for cluster in &order {
        model.state.targets.remove(cluster);
    }
    model.drain(&[], &order);
    assert!(model.state.open_eviction_cluster().is_some());
    assert!(!model.state.installed.is_empty());
    model.state.clear_session_mirrors();
    assert!(model.state.open_eviction_cluster().is_none());
    assert!(model.state.installed.is_empty());
    assert!(model.state.storage_refs.is_empty());
    assert!(model.state.node_slots.is_empty());
}

// AC 42 (P21): a placement check's work is one first-fit descent and one
// undo per demanded node and row, however fragmented the pool: on a dense
// pool fragmented into N and 4N holes too small for any node, the index
// visits per demanded item stay within a small fixed bound at both sizes,
// and nothing is cloned or left allocated.
#[test]
fn a_placement_check_is_bounded_per_demanded_node_on_a_fragmented_pool() {
    let visits_per_item = |holes: u32| {
        let model = Model::new(SyntheticMap::new([16, 8, 4], [1, 1, 1]));
        let mut state = model.state;
        // Fragment: one-slot holes between one-slot allocations.
        let ranges: Vec<PoolRange> = (0..holes * 2)
            .map(|_| state.dense_slots.allocate(1).unwrap())
            .collect();
        for range in ranges.iter().step_by(2) {
            state.dense_slots.release(*range).unwrap();
        }
        let before = state.dense_slots.clone();
        let nodes: Vec<(u32, u32)> = state
            .node_layouts
            .iter()
            .map(|(node, layout)| (state.node_index.ordinal(&node), layout.tile_count.max(2)))
            .take(8)
            .collect();
        let demand = PoolDemand::from_parts(nodes, std::iter::empty());
        let items = demand.items() as u64;
        let (visits, placed) = (free_ranges::visits(), state.place_items);
        state.place(&demand).unwrap();
        assert_eq!(state.place_items - placed, items);
        assert_eq!(state.dense_slots, before, "placed and undone exactly");
        (free_ranges::visits() - visits) / items
    };
    let small = visits_per_item(512);
    let large = visits_per_item(2_048);
    assert!(small <= 160 && large <= 160, "{small} {large}");
    assert!(large <= small + 48, "depth, not fragments: {small} {large}");
}

// An open placement undone after evictions released ranges into the same
// allocators: its allocations go back as returns, not exact undos, and the
// pools stay whole: every live unit belongs to a live node, and both
// clusters place again.
#[test]
fn an_open_placement_undone_after_releases_leaves_the_pools_whole() {
    let map = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let probes = map.cluster_probes(0).len() as u64;
    let mut model = Model::new(map);
    model.drain(&[1], &[]);
    assert!(model.state.installed.contains_key(&1));
    model.limit(DrainCeilings {
        place_patches: probes / 3,
        ..DrainCeilings::UNLIMITED
    });
    // Past its survey: cluster 0's nodes are allocated.
    for _ in 0..5 {
        model.drain(&[0], &[]);
    }
    assert_eq!(model.state.open_placement_cluster(), Some(0));
    let epoch = model.state.dense_slots.epoch();
    model.state.targets.remove(&1);
    model.drain(&[0], &[1]);
    assert!(model.state.dense_slots.epoch() > epoch, "a range came back");
    model.state.targets.remove(&0);
    model.drain(&[], &[]);
    assert_eq!(model.state.open_placement_cluster(), None);
    model.finish_undos(&[]);
    let live = model.state.node_slots.live_slots() as u32;
    assert_eq!(model.state.dense_slots.live_units(), live);
    assert!(model.state.storage_refs.is_empty());
    model.limit(DrainCeilings::UNLIMITED);
    model.state.targets.extend([0, 1]);
    let (outcome, _) = model.drain(&[0, 1], &[]);
    assert_eq!(outcome.placed, [0, 1]);
}

// The `[SH eviction split]` diagnostic stays whole when a limit stops an
// eviction mid-cluster: each drain counts the words it released and the
// clusters it finished, so across the cohort's drains they sum to the
// cohort's words and clusters.
#[cfg(feature = "dev-tools")]
#[test]
fn the_eviction_split_sums_across_a_limited_cohort() {
    let mut model = Model::resident(cohort_map(16));
    model.limit(eviction_ceilings(150, 150, 4));
    let order: Vec<u32> = (0..16).collect();
    for cluster in &order {
        model.state.targets.remove(cluster);
    }
    let mut left = order.clone();
    let (mut clusters, mut words, mut released) = (0, 0, 0);
    let mut stopped_mid_cluster = false;
    while !left.is_empty() {
        let (outcome, work) = model.drain(&[], &left);
        let (drain_clusters, drain_words) = model.state.eviction_split.totals();
        assert_eq!(drain_words, work.evict_released_words);
        assert_eq!(drain_clusters, outcome.evicted.len() as u64);
        stopped_mid_cluster |= !outcome.evicting.is_empty() && drain_words > 0;
        clusters += drain_clusters;
        words += drain_words;
        released += work.evict_released_words;
        model.state.eviction_split.finish_drain();
        left.retain(|cluster| !outcome.evicted.contains(cluster));
    }
    assert!(stopped_mid_cluster);
    assert_eq!(clusters, 16);
    assert_eq!(words, released);
    assert!(words > 0);
}

// The `[SH placement split]` diagnostic stays whole when limits stop a
// placement mid-walk: in every drain of a cluster placing across drains,
// timed, its steps sum to the meter's `install_placement` time (the split's
// clock starts and stops on the meter's own reads), and its patch count
// sums over the drains to the patches placed.
#[cfg(feature = "dev-tools")]
#[test]
fn the_placement_split_sums_to_install_placement_across_drains() {
    let map = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let probes: u64 = (0..map.cluster_count())
        .map(|cluster| map.cluster_probes(cluster).len() as u64)
        .sum();
    let mut model = Model::new(map);
    model.limit(DrainCeilings {
        place_nodes: 2,
        place_patches: probes / 8,
        place_rows: 2,
        ..DrainCeilings::UNLIMITED
    });
    let mut unplaced = vec![0, 1];
    let (mut drains, mut stopped_open, mut patches) = (0, 0, 0);
    while !unplaced.is_empty() {
        assert!(drains < 1_000, "both clusters place");
        let before = model.state.meter.counters();
        model.state.meter.open(true);
        let (outcome, _) = model.drain(&unplaced, &[]);
        model.state.meter.close();
        let meter = model
            .state
            .meter
            .counters()
            .since(before)
            .phase(ShDrainPhase::InstallPlacement);
        let split = model.state.meter.placement.total_ns();
        assert!(meter > 0, "drain {drains} placed");
        assert!(
            split.abs_diff(meter) <= 1_000,
            "drain {drains}: split {split} ns, install_placement {meter} ns"
        );
        let open = model.state.open_placement_cluster().is_some();
        stopped_open += u64::from(open);
        patches += model.state.meter.placement.patch_totals().0;
        model.state.meter.placement.finish_drain(open);
        unplaced.retain(|cluster| !outcome.placed.contains(cluster));
        drains += 1;
    }
    assert!(
        stopped_open >= 4,
        "{stopped_open} drains left a placement open"
    );
    assert_eq!(patches, probes, "each patch placed counts once");
}

// An undo is placement work, metered so: an abandoned placement's undo,
// spread over drains, runs while `install_placement` is the meter's phase,
// the split's steps still sum to that phase, its time goes to the split's
// `undo` step, and the split counts the abandon once and every undo record.
#[cfg(feature = "dev-tools")]
#[test]
fn an_undo_is_metered_as_install_placement_and_counted_in_the_split() {
    let map = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let probes = map.cluster_probes(0).len() as u64;
    let mut model = Model::new(map);
    model.limit(DrainCeilings {
        place_patches: probes / 3,
        ..DrainCeilings::UNLIMITED
    });
    for _ in 0..5 {
        model.state.meter.open(false);
        model.drain(&[0], &[]);
        model.state.meter.close();
    }
    assert_eq!(model.state.open_placement_cluster(), Some(0));
    model.state.meter.placement.finish_drain(true);
    model.limit(DrainCeilings {
        place_patches: probes / 12,
        ..DrainCeilings::UNLIMITED
    });
    model.state.targets.remove(&0);
    let (mut abandons, mut records, mut drains) = (0, 0, 0);
    loop {
        let before = model.state.meter.counters();
        model.state.meter.open(true);
        let (_, work) = model.drain(&[], &[]);
        model.state.meter.close();
        let placing = model
            .state
            .meter
            .counters()
            .since(before)
            .phase(ShDrainPhase::InstallPlacement);
        let split = &model.state.meter.placement;
        assert!(
            placing > 0,
            "drain {drains}: the undo is install_placement's"
        );
        assert!(
            split.total_ns().abs_diff(placing) <= 1_000,
            "drain {drains}: split {} ns, install_placement {placing} ns",
            split.total_ns()
        );
        let undo = split
            .step_totals()
            .into_iter()
            .find(|(label, _)| *label == "undo")
            .map(|(_, ns)| ns)
            .unwrap();
        assert!(undo > 0, "drain {drains}");
        let (drain_abandons, drain_records) = split.undo_totals();
        assert_eq!(drain_records, work.records[LimitedStep::Placement as usize]);
        abandons += drain_abandons;
        records += drain_records;
        model.state.meter.placement.finish_drain(false);
        drains += 1;
        if model.state.open_undos.is_empty() {
            break;
        }
    }
    assert!(drains >= 3, "{drains}");
    assert_eq!(abandons, 1);
    assert!(records >= drains);
}
