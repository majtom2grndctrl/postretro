//! Placement per run against the per-patch reference
//! (`placement_reference.rs`): the same cohorts placed both ways leave the
//! same allocators, references, mirrors, landings, installed probes, rows,
//! requests and meter counts at every drain with no placement open, whatever
//! limit stopped the per-run placement part-way. The reference places each
//! cluster whole in the drain the per-run placement completes it, so both
//! states see every other step at the same drains.
//! See: context/lib/testing_guide.md §Seam-crossing tests

use std::time::Duration;

use super::drain_limits::{DrainBudget, DrainCeilings, DrainLimits};
use super::eviction_tests::{EvictionSnapshot, every_seventh_tiled};
use super::install::StagedInstall;
use super::install_journal::ComposeEffects;
use super::install_tests::{SyntheticMap, corrupt_last_probe_patch};
use super::installed_probes::InstalledProbes;
use super::landing::InstallLanding;
use super::payload::SparseRowHeader;
use super::placement::PlacePhase;
use super::pool_admission::{Departures, PoolAdmission};
use super::requests::{WordRequest, WordSpans};
use super::word_changes_tests::{cohort_map, compose};
use super::*;

/// One completed placement: what its request writes and its landing
/// commits.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PlacedLog {
    cluster_id: u32,
    local_slots: Vec<SlotRun>,
    sparse: Vec<(u32, SparseRowHeader, PoolRange, PoolRange)>,
    compose: WordSpans,
    referenced_nodes: Vec<u32>,
    sparse_rows: Vec<(u32, u32)>,
    epochs: (u64, u64),
    /// Serial, wrote dense, sparse families, compose effects.
    landing: Option<(u64, bool, Vec<u32>, ComposeEffects)>,
}

impl ShResidencyState {
    /// Log a completed placement's writes before its commit.
    pub(super) fn log_placement(
        &mut self,
        cluster_id: u32,
        staged: &StagedInstall,
        compose: &WordSpans,
    ) {
        self.placed_log.push(PlacedLog {
            cluster_id,
            local_slots: staged.local_slots.clone(),
            sparse: staged
                .sparse_plan
                .iter()
                .map(|plan| (plan.section_id, plan.header, plan.entries, plan.tiles))
                .collect(),
            compose: compose.clone(),
            referenced_nodes: staged.referenced_nodes.clone(),
            sparse_rows: staged.sparse_rows.clone(),
            epochs: (staged.required_indirect_epoch, staged.required_direct_epoch),
            landing: None,
        });
    }

    /// Log the landing its commit made.
    pub(super) fn log_landing(&mut self, landing: &InstallLanding) {
        if let Some(log) = self.placed_log.last_mut() {
            log.landing = Some((
                landing.serial,
                landing.wrote_dense,
                landing.sparse_sections.clone(),
                landing.effects.clone(),
            ));
        }
    }
}

/// An installed cluster: its probes with their moments, nodes and rows.
type InstalledRecord = (u32, InstalledProbes, Vec<u32>, Vec<(u32, u32)>);

/// Everything a placement changes, read so two states compare whole.
#[derive(Debug, PartialEq)]
struct PlacementSnapshot {
    state: EvictionSnapshot,
    installed: Vec<InstalledRecord>,
    placed: Vec<PlacedLog>,
    /// Placed clusters and bytes, installed clusters and bytes.
    counts: (u64, u64, u64, u64),
}

impl PlacementSnapshot {
    fn of(state: &ShResidencyState) -> Self {
        let counters = state.meter.counters();
        Self {
            state: EvictionSnapshot::of(state),
            installed: state
                .installed
                .iter()
                .map(|(&cluster, installed)| {
                    (
                        cluster,
                        installed.probes.clone(),
                        installed.referenced_nodes.clone(),
                        installed.sparse_rows.clone(),
                    )
                })
                .collect(),
            placed: state.placed_log.clone(),
            counts: (
                counters.placed_clusters,
                counters.placed_bytes,
                counters.installed_clusters,
                counters.installed_bytes,
            ),
        }
    }
}

/// One drain of a CPU-only state, as the renderer drains it less the GPU:
/// promotion and the open eviction, the ready installs, then departures.
fn drain_state(
    state: &mut ShResidencyState,
    map: &SyntheticMap,
    references: &ProbeDepthTileReferences,
    ready: &[u32],
    evictions: &[u32],
) -> Result<ShDrainOutcome, ShResidencyDrainError> {
    state.budget = DrainBudget::play(&state.limits);
    let drained = (|| {
        let mut outcome = ShDrainOutcome::default();
        let mut request = WordRequest::default();
        state.promote_and_evict(&mut request, references, Vec::new(), &mut outcome)?;
        state.send_words_without_gpu(references, request)?;
        let ready = ready
            .iter()
            .map(|&cluster| map.prepared(state, cluster))
            .collect();
        let mut departures = Departures::new(evictions.to_vec());
        state.install_ready(
            None,
            ready,
            PoolAdmission::default(),
            &mut departures,
            &mut outcome,
        )?;
        let mut request = WordRequest::default();
        state.evict_departures(&mut request, references, &mut departures, &mut outcome)?;
        state.stage_word_changes(&mut request, references)?;
        state.send_words_without_gpu(references, request)?;
        outcome.installed = state.take_landed_installs();
        outcome.evicting = state.open_eviction_cluster().into_iter().collect();
        Ok(outcome)
    })();
    PATCH_RECORDS.with(|records| records.set(records.get() + state.budget.work.place_patches));
    state.budget = DrainBudget::unlimited();
    drained
}

thread_local! {
    /// Probe-patch records the drains on this thread walked.
    static PATCH_RECORDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Patch records walked by `work`'s drains.
fn patch_records(work: impl FnOnce()) -> u64 {
    let before = PATCH_RECORDS.with(std::cell::Cell::get);
    work();
    PATCH_RECORDS.with(std::cell::Cell::get) - before
}

fn ids(outcome: &[PreparedShCluster]) -> Vec<u32> {
    outcome.iter().map(|ready| ready.chunk.cluster_id).collect()
}

/// The map twice over: `states[0]` places per run under the test's limits,
/// `states[1]` per patch, unlimited, each cluster in the drain `states[0]`
/// completes it.
struct Twins {
    map: SyntheticMap,
    states: [ShResidencyState; 2],
    references: ProbeDepthTileReferences,
    /// Drains that ended with a placement open, and comparisons made.
    open_drains: u64,
    compared: u64,
    /// Probe-patch records each state walked.
    records: [u64; 2],
}

impl Twins {
    fn new(map: SyntheticMap, limits: DrainLimits) -> Self {
        let states = [false, true].map(|reference| {
            let mut state = map.state();
            state.placement_reference = reference;
            state
        });
        let probes = states[0].sampled_words.len() as u32;
        let mut twins = Self {
            map,
            states,
            references: every_seventh_tiled(probes),
            open_drains: 0,
            compared: 0,
            records: [0; 2],
        };
        twins.states[0].limits = limits;
        twins
    }

    fn limit(&mut self, limits: DrainLimits) {
        self.states[0].limits = limits;
    }

    /// One drain: `ready` offered to the per-run state, what it placed to
    /// the reference, `evictions` to both. Both compare whole once no
    /// placement is open.
    fn drain(&mut self, ready: &[u32], evictions: &[u32]) -> ShDrainOutcome {
        let [runs, reference] = &mut self.states;
        let mut outcome = None;
        self.records[0] += patch_records(|| {
            outcome =
                Some(drain_state(runs, &self.map, &self.references, ready, evictions).unwrap());
        });
        let outcome = outcome.expect("drained");
        let placed = outcome.placed.clone();
        let mut mirrored = None;
        self.records[1] += patch_records(|| {
            mirrored = Some(
                drain_state(reference, &self.map, &self.references, &placed, evictions).unwrap(),
            );
        });
        let mirrored = mirrored.expect("drained");
        assert_eq!(
            mirrored.placed, placed,
            "the reference places what runs placed"
        );
        assert!(ids(&mirrored.waiting).is_empty());
        assert_eq!(mirrored.installed, outcome.installed);
        assert_eq!(mirrored.evicted, outcome.evicted);
        if runs.open_placement.is_some() {
            self.open_drains += 1;
        } else {
            assert_eq!(
                PlacementSnapshot::of(runs),
                PlacementSnapshot::of(reference),
                "the same state after the drain placing {placed:?}"
            );
            self.compared += 1;
        }
        outcome
    }

    /// Offer `clusters` drain after drain until every one is placed, as
    /// the controller re-sends what waits. Returns the drains taken.
    fn place(&mut self, clusters: &[u32]) -> usize {
        let mut unplaced = clusters.to_vec();
        let mut drains = 0;
        while !unplaced.is_empty() {
            drains += 1;
            assert!(drains < 10_000, "{unplaced:?} place");
            let outcome = self.drain(&unplaced, &[]);
            unplaced.retain(|cluster| !outcome.placed.contains(cluster));
        }
        drains
    }

    /// Compose, then drain until nothing is left to promote.
    fn settle(&mut self) {
        for state in &mut self.states {
            compose(state);
        }
        for _ in 0..4 {
            self.drain(&[], &[]);
        }
    }

    /// Drain `departures` (unlimited) until each has left.
    fn depart(&mut self, departures: &[u32]) {
        for state in &mut self.states {
            for cluster in departures {
                state.targets.remove(cluster);
            }
        }
        let mut left = departures.to_vec();
        while !left.is_empty() {
            let outcome = self.drain(&[], &left);
            left.retain(|cluster| !outcome.evicted.contains(cluster));
        }
        for state in &mut self.states {
            state.targets.extend(departures);
        }
    }

    /// [`Self::place`] a cluster at a time, so the states compare after
    /// each one completes.
    fn place_each(&mut self, clusters: &[u32]) -> usize {
        clusters.iter().map(|&cluster| self.place(&[cluster])).sum()
    }
}

fn ceilings(patches: u64, nodes: u64, rows: u64) -> DrainLimits {
    DrainLimits {
        ceilings: DrainCeilings {
            place_patches: patches,
            place_nodes: nodes,
            place_rows: rows,
            ..DrainCeilings::UNLIMITED
        },
        time: None,
        clock: Default::default(),
    }
}

fn unlimited() -> DrainLimits {
    ceilings(u64::MAX, u64::MAX, u64::MAX)
}

// A cohort sharing nodes, words and rows (halo bricks, moved probes) in
// every sparse family, a seventh of its probes tile-referenced: placed per
// run under ceilings that stop it inside its walk, inside runs and between
// rows, it leaves what the per-patch reference leaves at every drain with
// no placement open; then promoted, a third departed (shared storage left
// half-held) and placed again, the same.
#[test]
fn placement_per_run_matches_the_per_patch_reference_on_a_shared_cohort() {
    for clusters in [16, 64] {
        let map = cohort_map(clusters);
        let probes = map.cluster_probes(0).len() as u64;
        // Odd ceilings, so pieces end inside runs.
        let mut twins = Twins::new(map, ceilings(probes / 3 + 1, 3, 5));
        let all: Vec<u32> = (0..clusters).collect();
        twins.place_each(&all);
        assert!(
            twins.open_drains > clusters as u64,
            "{clusters}: placed across drains"
        );
        assert!(twins.compared >= clusters as u64, "{}", twins.compared);
        // Each patch walked twice per run (the walk, then its write), three
        // times per patch: the reference really ran.
        let probes: u64 = all
            .iter()
            .map(|&cluster| twins.map.cluster_probes(cluster).len() as u64)
            .sum();
        assert_eq!(twins.records, [2 * probes, 3 * probes]);
        twins.settle();
        let departing: Vec<u32> = (0..clusters).filter(|cluster| cluster % 3 == 1).collect();
        twins.depart(&departing);
        twins.place(&departing);
        twins.settle();
        let [runs, _] = &twins.states;
        assert_eq!(runs.sampleable.len(), clusters as usize);
        assert!(!runs.placed_log.is_empty());
        assert!(
            runs.placed_log
                .iter()
                .any(|log| log.compose.spans.len() > 1 || !log.sparse.is_empty())
        );
    }
}

// Sparse rows of every shape: rows with no entry, rows of many entries,
// rows homed on another cluster (so a cluster places rows it shares no
// node with) and a level without animated direct rows.
#[test]
fn placement_per_run_matches_the_reference_on_every_sparse_row_shape() {
    let maps = [
        SyntheticMap::new([32, 16, 8], [2, 2, 1])
            .with_entries_per_row(5)
            .with_empty_rows(INDIRECT_DELTA_ID, &[0, 3, 9])
            .with_empty_rows(ANIMATED_DIRECT_DELTA_ID, &[1, 2])
            .with_sparse_row_home(5, 0)
            .with_sparse_row_home(6, 3),
        SyntheticMap::new([16, 16, 8], [1, 2, 2]).without_animated_direct(),
        SyntheticMap::new([16, 8, 8], [2, 1, 1]).direct_base_only(),
    ];
    for map in maps {
        let clusters: Vec<u32> = (0..map.cluster_count()).collect();
        let mut twins = Twins::new(map, ceilings(37, 2, 3));
        twins.place_each(&clusters);
        twins.settle();
        let departing: Vec<u32> = clusters.iter().copied().step_by(2).collect();
        twins.depart(&departing);
        twins.place(&departing);
        twins.settle();
        assert!(twins.open_drains > 0);
    }
}

// On a test clock that stops placement every few records, a large cluster
// stops inside its walk, inside its writes and between rows, and resumes
// to what the reference places whole.
#[test]
fn placement_per_run_on_the_test_clock_matches_the_reference() {
    let map = SyntheticMap::new([32, 16, 8], [4, 2, 2]).with_halo_brick(1, 0);
    let clusters: Vec<u32> = (0..map.cluster_count()).collect();
    let (limits, _clock) =
        DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, Duration::from_micros(4), 1_000);
    let mut twins = Twins::new(map, limits);
    let drains = twins.place_each(&clusters);
    assert!(drains > 4 * clusters.len(), "{drains} drains");
    twins.limit(unlimited());
    twins.settle();
}

// A chunk whose last patch is corrupt is refused, both ways, with the same
// error and every mirror and reference as before: per run refuses it in
// the walk, before anything is referenced; per patch after referencing and
// writing every earlier probe, undone by its journal.
#[test]
fn a_refused_placement_leaves_what_the_reference_leaves() {
    let map = SyntheticMap::new([16, 16, 4], [2, 2, 1]).with_halo_brick(1, 0);
    let mut twins = Twins::new(map, unlimited());
    twins.place(&[0, 2]);
    twins.settle();
    let errors = twins.states.each_mut().map(|state| {
        let mut prepared = twins.map.prepared(state, 1);
        corrupt_last_probe_patch(&mut prepared);
        state.budget = DrainBudget::unlimited();
        let mut outcome = ShDrainOutcome::default();
        let error = state
            .install_ready(
                None,
                vec![prepared],
                PoolAdmission::default(),
                &mut Departures::default(),
                &mut outcome,
            )
            .unwrap_err();
        assert!(state.open_placement.is_none());
        error
    });
    assert_eq!(errors[0], errors[1]);
    assert!(matches!(
        errors[0],
        ShResidencyDrainError::MalformedChunk {
            reason: "probe patch flags disagree with retained id-34 node metadata",
            ..
        }
    ));
    let [runs, reference] = &twins.states;
    assert_eq!(
        PlacementSnapshot::of(runs),
        PlacementSnapshot::of(reference)
    );
    twins.place(&[1]);
    twins.settle();
}

/// Drain `cluster` alone on both states, each under `limits`, until both
/// have referenced its nodes and neither has reached its sparse rows.
fn open_both_past_their_nodes(twins: &mut Twins, cluster: u32, limits: &DrainLimits) {
    for state in &mut twins.states {
        state.limits = limits.clone();
    }
    for _ in 0..100 {
        let mut past = true;
        for state in &mut twins.states {
            let open = state.open_placement.as_ref();
            let phase = open.map(|open| open.phase);
            let ahead = matches!(
                phase,
                Some(
                    PlacePhase::ClosureWalk
                        | PlacePhase::ClosureOrder
                        | PlacePhase::Writes
                        | PlacePhase::SparseRows
                        | PlacePhase::Finish
                )
            );
            if !ahead {
                drain_state(state, &twins.map, &twins.references, &[cluster], &[]).unwrap();
                past = false;
            }
        }
        if past {
            for state in &twins.states {
                let open = state.open_placement.as_ref().expect("still open");
                assert!(
                    matches!(
                        open.phase,
                        PlacePhase::ClosureWalk | PlacePhase::ClosureOrder | PlacePhase::Writes
                    ),
                    "{:?}",
                    open.phase
                );
            }
            return;
        }
    }
    panic!("both placements pass their nodes");
}

// An open placement abandoned when its cluster leaves the targets returns
// every allocator, reference and mirror to what it was: the per-run
// journal's run entries undo what the per-patch journal's word entries do.
// Done again after evictions released ranges into the same allocators
// while it was open, so its ranges go back as returns.
#[test]
fn an_abandoned_placement_undoes_what_the_reference_undoes() {
    let map = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let probes = map.cluster_probes(0).len() as u64;
    let mut twins = Twins::new(map, unlimited());
    twins.place(&[1]);
    twins.settle();
    let before = PlacementSnapshot::of(&twins.states[0]);
    let limits = ceilings(probes / 4, 64, 64);

    // Abandoned with nothing released meanwhile: as before it opened.
    open_both_past_their_nodes(&mut twins, 0, &limits);
    for state in &mut twins.states {
        assert_ne!(PlacementSnapshot::of(state), before);
        state.targets.remove(&0);
        drain_state(state, &twins.map, &twins.references, &[], &[]).unwrap();
        assert!(state.open_placement.is_none());
        finish_undos(state, &twins.map, &twins.references);
        assert_eq!(PlacementSnapshot::of(state), before);
        state.targets.insert(0);
    }

    // Abandoned after cluster 1, sharing nothing with it, left meanwhile.
    open_both_past_their_nodes(&mut twins, 0, &limits);
    let epochs = twins
        .states
        .each_ref()
        .map(|state| state.dense_slots.epoch());
    for state in &mut twins.states {
        state.targets.remove(&1);
        drain_state(state, &twins.map, &twins.references, &[0], &[1]).unwrap();
        assert!(!state.installed.contains_key(&1));
        state.targets.remove(&0);
        drain_state(state, &twins.map, &twins.references, &[], &[]).unwrap();
        assert!(state.open_placement.is_none());
        finish_undos(state, &twins.map, &twins.references);
        assert!(state.storage_refs.is_empty());
    }
    for (state, epoch) in twins.states.iter().zip(epochs) {
        assert!(state.dense_slots.epoch() > epoch, "a range came back");
    }
    let [runs, reference] = &twins.states;
    assert_eq!(
        PlacementSnapshot::of(runs),
        PlacementSnapshot::of(reference)
    );
    for state in &mut twins.states {
        state.limits = DrainLimits {
            ceilings: DrainCeilings::UNLIMITED,
            time: None,
            clock: Default::default(),
        };
        state.targets.extend([0, 1]);
    }
    twins.limit(unlimited());
    twins.place(&[0, 1]);
    twins.settle();
}

/// Drain `cluster` alone on both states, each under `limits`, until `held`
/// holds on each with its placement still open.
fn open_both_until(
    twins: &mut Twins,
    cluster: u32,
    limits: &DrainLimits,
    held: impl Fn(&ShResidencyState) -> bool,
) {
    for state in &mut twins.states {
        state.limits = limits.clone();
        for _ in 0..1_000 {
            if held(state) {
                break;
            }
            drain_state(state, &twins.map, &twins.references, &[cluster], &[]).unwrap();
            assert_eq!(state.open_placement_cluster(), Some(cluster));
        }
        assert!(held(state), "the placement reaches the shared storage");
    }
}

/// The word image of a state whose mirrors equal what the GPU holds: every
/// later word pack lands on it too.
fn track_word_image(state: &mut ShResidencyState) {
    state.word_changes.probe.image = Some(super::word_changes::WordImage {
        compose: state.compose_words.clone(),
        sampled: state.sampled_words.clone(),
        moments: vec![[0; 4]; state.sampled_words.len()],
    });
}

// An open placement sharing a resident's node, probe words and sparse rows
// in every family (a halo brick), abandoned after that resident departed:
// the departure skipped freeing what the placement still referenced, so the
// undo takes those references to zero and must free and zero what they
// named, as the departure would have. Per run and per patch, the state and
// the staged words then equal a run where the placement never opened, and
// both clusters place again into the same rows and ranges.
#[test]
fn an_abandoned_placement_frees_what_a_departed_resident_shared_with_it() {
    let base = SyntheticMap::new([32, 16, 4], [4, 4, 1]);
    let halo_row = base.cluster_rows(1)[0];
    let map = base.with_halo_brick(0, halo_row);
    let probes = map.cluster_probes(0).len() as u64;
    let mut twins = Twins::new(map, unlimited());
    // Never: the same history with no placement opened.
    let mut never = twins.map.state();
    never.limits = unlimited();
    let never_drain = |never: &mut ShResidencyState, twins: &Twins, ready: &[u32], gone: &[u32]| {
        drain_state(never, &twins.map, &twins.references, ready, gone).unwrap()
    };
    twins.place(&[0, 1]);
    twins.settle();
    assert_eq!(never_drain(&mut never, &twins, &[0, 1], &[]).placed, [0, 1]);
    compose(&mut never);
    for _ in 0..4 {
        never_drain(&mut never, &twins, &[], &[]);
    }
    // Cluster 0 leaves first, so its placement below reuses the ranges it
    // freed: the pools stay at the high-water the never-run keeps.
    twins.depart(&[0]);
    never.targets.remove(&0);
    assert_eq!(never_drain(&mut never, &twins, &[], &[0]).evicted, [0]);
    never.targets.insert(0);
    for state in twins.states.iter_mut().chain([&mut never]) {
        track_word_image(state);
    }
    let shared = (INDIRECT_DELTA_ID, halo_row);
    let resident = twins.map.cluster_probes(1);
    let shared_probes: Vec<u32> = twins
        .map
        .cluster_probes(0)
        .into_iter()
        .filter(|probe| resident.contains(probe))
        .collect();
    assert!(!shared_probes.is_empty());
    for state in &twins.states {
        assert_eq!(state.storage_refs.sparse_row_refs(&shared), 1);
    }

    // Open past the shared indirect row, with rows of the later families
    // still to take: one row a drain.
    open_both_until(&mut twins, 0, &ceilings(probes / 4, 64, 1), |state| {
        state.storage_refs.sparse_row_refs(&shared) == 2
    });
    for state in &mut twins.states {
        state.targets.remove(&1);
        let outcome = drain_state(state, &twins.map, &twins.references, &[0], &[1]).unwrap();
        assert_eq!(outcome.evicted, [1]);
        assert_eq!(state.open_placement_cluster(), Some(0));
        assert_eq!(
            state.storage_refs.sparse_row_refs(&shared),
            1,
            "the open placement holds the departed row"
        );
        for &probe in &shared_probes {
            assert_eq!(state.storage_refs.word_refs(probe), 1);
            assert_ne!(state.sampled_words[probe as usize], 0, "left sampleable");
        }
        let released = state.meter.counters().released_words;
        state.targets.remove(&0);
        drain_state(state, &twins.map, &twins.references, &[], &[]).unwrap();
        finish_undos(state, &twins.map, &twins.references);
        assert_eq!(
            state.meter.counters().released_words - released,
            shared_probes.len() as u64,
            "the undo released the departed resident's shared words"
        );
        assert!(state.open_placement.is_none());
        assert!(state.storage_refs.is_empty());
        assert!(
            state.node_slots.is_empty(),
            "no node outlives its references"
        );
        assert!(
            state
                .sparse_pools
                .values()
                .all(|pool| pool.logical_occupancy() == (0, 0))
        );
        assert!(state.compose_words.iter().all(|&word| word == 0));
        assert!(state.sampled_words.iter().all(|&word| word == 0));
    }
    never.targets.remove(&1);
    assert_eq!(never_drain(&mut never, &twins, &[], &[1]).evicted, [1]);
    let [runs, reference] = &twins.states;
    let expected = PlacementSnapshot::of(&never);
    assert_eq!(PlacementSnapshot::of(runs), expected);
    assert_eq!(PlacementSnapshot::of(reference), expected);
    let image = |state: &ShResidencyState| state.word_changes.probe.image.clone().unwrap();
    assert_eq!(
        image(runs),
        image(&never),
        "the staged zeros land as the departure's"
    );
    assert_eq!(image(reference), image(&never));

    // The freed node, words and rows place again.
    for state in twins.states.iter_mut().chain([&mut never]) {
        state.limits = unlimited();
        state.targets.extend([0, 1]);
    }
    twins.place(&[1, 0]);
    assert_eq!(never_drain(&mut never, &twins, &[1, 0], &[]).placed, [1, 0]);
    let [runs, reference] = &twins.states;
    let expected = PlacementSnapshot::of(&never);
    assert_eq!(PlacementSnapshot::of(runs), expected);
    assert_eq!(PlacementSnapshot::of(reference), expected);
    twins.settle();
}

// Measurement, not a gate: frame-thread placement time per probe patch,
// per run against the per-patch reference, over a map of all-L0 bricks
// (runs of four probes, as real chunks run about 3.8) with every sparse
// family, a cohort sharing halo bricks. Run alone:
// `cargo test -p postretro-renderer --lib --features dev-tools
//  placement_cost_per_run -- --ignored --nocapture`.
#[test]
#[ignore = "timing measurement; run alone"]
fn placement_cost_per_run_against_the_reference() {
    let mut map = SyntheticMap::new([64, 64, 32], [4, 4, 2]);
    for cluster in (0..map.cluster_count()).step_by(3) {
        let row = map.cluster_rows((cluster + 1) % map.cluster_count())[0];
        map = map.with_halo_brick(cluster, row);
    }
    let clusters: Vec<u32> = (0..map.cluster_count()).collect();
    let template = map.state();
    let chunks: Vec<PreparedShCluster> = clusters
        .iter()
        .map(|&cluster| map.prepared(&template, cluster))
        .collect();
    let patches: usize = clusters
        .iter()
        .map(|&cluster| map.cluster_probes(cluster).len())
        .sum();
    let bytes: usize = chunks.iter().map(|chunk| chunk.chunk.bytes.len()).sum();
    for reference in [false, true] {
        let mut best = Duration::MAX;
        let repeats: usize = std::env::var("PLACEMENT_COST_REPEATS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(5);
        for _ in 0..repeats {
            let mut state = map.state();
            state.placement_reference = reference;
            let started = std::time::Instant::now();
            for chunk in &chunks {
                let placement = state.place_ready(None, chunk).unwrap();
                std::hint::black_box(&placement);
                state.next_install_serial();
            }
            best = best.min(started.elapsed());
        }
        #[cfg(feature = "dev-tools")]
        {
            // The same placements inside timed drains, so the split charges
            // each step; the least of each step over the repeats.
            let mut least: Vec<(&'static str, u64)> = Vec::new();
            for _ in 0..repeats {
                let mut state = map.state();
                state.placement_reference = reference;
                state.meter.open(true);
                let mut outcome = ShDrainOutcome::default();
                state
                    .install_ready(
                        None,
                        clusters
                            .iter()
                            .map(|&cluster| map.prepared(&template, cluster))
                            .collect(),
                        PoolAdmission::default(),
                        &mut Departures::default(),
                        &mut outcome,
                    )
                    .unwrap();
                state.meter.close();
                let steps = state.meter.placement.step_totals();
                if least.is_empty() {
                    least = steps;
                } else {
                    for (kept, (_, ns)) in least.iter_mut().zip(steps) {
                        kept.1 = kept.1.min(ns);
                    }
                }
            }
            let steps: Vec<String> = least
                .into_iter()
                .filter(|&(_, ns)| ns > 0)
                .map(|(label, ns)| format!("{label}={:.2}", ns as f64 / 1e6))
                .collect();
            eprintln!("[placement split] {}", steps.join(" "));
        }
        let ns = best.as_nanos() as f64;
        eprintln!(
            "[placement cost] {}: {} clusters, {patches} patches, {:.1} MiB in {:.2} ms: \
             {:.1} ns a patch, {:.2} ms a MiB",
            if reference { "per patch" } else { "per run" },
            clusters.len(),
            bytes as f64 / 1_048_576.0,
            ns / 1e6,
            ns / patches as f64,
            ns / 1e6 / (bytes as f64 / 1_048_576.0),
        );
    }
}

/// Drain with nothing ready until no undo the limits stopped stays open.
fn finish_undos(
    state: &mut ShResidencyState,
    map: &SyntheticMap,
    references: &ProbeDepthTileReferences,
) {
    for _ in 0..10_000 {
        if state.open_undos.is_empty() {
            return;
        }
        drain_state(state, map, references, &[], &[]).unwrap();
    }
    panic!("the undo finishes");
}
