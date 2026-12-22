//! Eviction per run against the per-word reference (`eviction_reference.rs`)
//! on the synthetic cohort: the same requests, mirrors, references, pools,
//! rows and counts after every drain. The GPU half, with row clears and
//! depth tiles, is `gpu/eviction_equivalence_tests.rs`.
//! See: context/lib/testing_guide.md §Seam-crossing tests

use super::requests::WordRequest;
use super::word_changes::SentWords;
use super::word_changes_tests::{cohort_map, compose};
use super::*;

/// Everything an eviction changes on the frame thread, read so that two
/// states compare whole.
#[derive(Debug, PartialEq)]
pub(super) struct EvictionSnapshot {
    words: (Vec<u32>, Vec<u32>),
    storage_refs: StorageRefs,
    node_slots: NodeSlots,
    dense_slots: FirstFitRanges,
    sparse_pools: BTreeMap<u32, SparsePool>,
    row_refs: [RowRefCounts; 5],
    dirty_rows: BTreeSet<(u32, u32)>,
    /// Indirect, direct promotion and direct animated dirty rows.
    dirty_affinity_rows: [BTreeSet<u32>; 3],
    resident: [Vec<u32>; 3],
    membership_touched: Vec<u32>,
    /// Each installed cluster: its compose epochs, serial, landing and
    /// probes.
    installed: Vec<(u32, u64, u64, u64, bool, Vec<u32>)>,
    pending: BTreeSet<u32>,
    sampleable: BTreeSet<u32>,
    released_mover_cells: Vec<u32>,
    /// The open request's promoted clusters and probe priors.
    sent: SentWords,
    /// Evicted clusters, released words, released rows.
    counts: (u64, u64, u64),
}

impl EvictionSnapshot {
    pub(super) fn of(state: &ShResidencyState) -> Self {
        let counters = state.meter.counters();
        Self {
            words: (state.compose_words.clone(), state.sampled_words.clone()),
            storage_refs: (*state.storage_refs).clone(),
            node_slots: (*state.node_slots).clone(),
            dense_slots: (*state.dense_slots).clone(),
            sparse_pools: (*state.sparse_pools).clone(),
            row_refs: [
                state.indirect_base_row_refs.clone(),
                state.indirect_delta_row_refs.clone(),
                state.direct_base_row_refs.clone(),
                state.direct_promotion_row_refs.clone(),
                state.direct_animated_row_refs.clone(),
            ],
            dirty_rows: state.dirty_rows.clone(),
            dirty_affinity_rows: [
                state.indirect_dirty_rows.clone(),
                state.direct_promotion_dirty_rows.clone(),
                state.direct_animated_dirty_rows.clone(),
            ],
            resident: [
                state.indirect_resident_rows.iter().collect(),
                state.direct_promotion_resident_rows.iter().collect(),
                state.direct_animated_resident_rows.iter().collect(),
            ],
            membership_touched: state.compose_membership_touched.rows().to_vec(),
            installed: state
                .installed
                .iter()
                .map(|(&cluster, installed)| {
                    (
                        cluster,
                        installed.required_indirect_epoch,
                        installed.required_direct_epoch,
                        installed.serial,
                        installed.landed,
                        installed.probes.dense().collect(),
                    )
                })
                .collect(),
            pending: state.pending_promotion.clone(),
            sampleable: state.sampleable.clone(),
            released_mover_cells: state.released_mover_cells.clone(),
            sent: state.word_changes.sent_preview(),
            counts: (
                counters.evicted_clusters,
                counters.released_words,
                counters.released_rows,
            ),
        }
    }
}

/// A probe table holding a reference on every seventh probe, so captured
/// texels mix tile references and averaged `E[d²]`, and priors are kept.
pub(super) fn every_seventh_tiled(probes: u32) -> ProbeDepthTileReferences {
    let mut references = ProbeDepthTileReferences::from_section(None, 16);
    for probe in (0..probes).step_by(7) {
        references
            .set_reference(probe, Some((probe % 16) as u16))
            .unwrap();
    }
    references
}

/// The cohort twice over: `states[0]` evicts per run, `states[1]` per word.
/// Every step runs on both, then both are compared whole.
struct Twins {
    states: [ShResidencyState; 2],
    references: ProbeDepthTileReferences,
}

impl Twins {
    /// Every cluster installed, composed and promoted.
    fn new(clusters: u32) -> Self {
        let map = cohort_map(clusters);
        let states = [0, 1].map(|index| {
            let mut state = map.state();
            for cluster in 0..clusters {
                state.install(None, &map.prepared(&state, cluster)).unwrap();
            }
            compose(&mut state);
            state.eviction_scratch.per_word_reference = index == 1;
            state
        });
        let probes = states[0].sampled_words.len() as u32;
        let mut twins = Self {
            states,
            references: every_seventh_tiled(probes),
        };
        twins.drain(&[]);
        assert_eq!(twins.states[0].sampleable.len(), clusters as usize);
        twins
    }

    /// One drain's promotion and departures, one request each.
    fn drain(&mut self, departures: &[u32]) -> WordRequest {
        self.step(|state, request, references| {
            for cluster in departures {
                state.targets.remove(cluster);
            }
            let mut outcome = ShDrainOutcome::default();
            state
                .promote_and_evict(request, references, departures.to_vec(), &mut outcome)
                .unwrap();
            assert_eq!(outcome.evicted, departures);
        })
    }

    /// One capacity round: its victims share one request.
    fn victim_round(&mut self, victims: &[u32]) -> WordRequest {
        self.step(|state, request, references| {
            for &victim in victims {
                state.evict(request, references, victim).unwrap();
            }
            state.stage_word_changes(request, references).unwrap();
        })
    }

    fn step(
        &mut self,
        work: impl Fn(&mut ShResidencyState, &mut WordRequest, &ProbeDepthTileReferences),
    ) -> WordRequest {
        let requests = self.states.each_mut().map(|state| {
            let mut request = WordRequest::default();
            work(state, &mut request, &self.references);
            request
        });
        assert_eq!(requests[0], requests[1], "the same request");
        let [runs, words] = &self.states;
        assert_eq!(
            EvictionSnapshot::of(runs),
            EvictionSnapshot::of(words),
            "the same state"
        );
        let [first, _] = &requests;
        let sent = first.clone();
        for (state, request) in self.states.iter_mut().zip(requests) {
            state
                .send_words_without_gpu(&self.references, request)
                .unwrap();
        }
        sent
    }

    /// Mark `clusters` as still waiting on the next compose of both
    /// families, as a cluster that wrote nothing waits on another install's
    /// epoch.
    fn wait_on_compose(&mut self, clusters: &[u32]) {
        for state in &mut self.states {
            for cluster in clusters {
                let installed = state.installed.get_mut(cluster).unwrap();
                installed.required_indirect_epoch = state.indirect_compose_epoch + 1;
                installed.required_direct_epoch = state.direct_compose_epoch + 1;
                state.sampleable.remove(cluster);
                state.pending_promotion.insert(*cluster);
            }
        }
    }

    fn epochs(&self, cluster: u32) -> (u64, u64) {
        let installed = &self.states[0].installed[&cluster];
        (
            installed.required_indirect_epoch,
            installed.required_direct_epoch,
        )
    }
}

fn ids(clusters: u32, keep: impl Fn(u32) -> bool) -> Vec<u32> {
    (0..clusters).filter(|&cluster| keep(cluster)).collect()
}

// A cohort departing, a region departing, and departures interleaved with
// victim rounds, at every cohort size: per run leaves what per word leaves,
// request by request. The cohort shares nodes, words and rows across
// clusters (halo bricks, moved probes) and names sparse rows in every
// family; a seventh of its probes carry tile references.
#[test]
fn eviction_per_run_matches_the_per_word_reference() {
    for clusters in [16, 64, 256] {
        let mut twins = Twins::new(clusters);
        let request = twins.drain(&ids(clusters, |cluster| cluster % 4 == 0));
        assert!(!request.compose.is_empty() && !request.moments.is_empty());
        let tiled = request
            .moments
            .iter()
            .filter(|&&(dense, _)| twins.references.tile_of(dense).is_some())
            .count();
        assert!(tiled > 0 && tiled < request.moments.len(), "{clusters}");
        twins.victim_round(&ids(clusters, |cluster| cluster % 8 == 1));
        twins.victim_round(&ids(clusters, |cluster| cluster % 8 == 5));
        twins.drain(&ids(clusters, |cluster| cluster % 4 == 2));
        // The rest: every shared word, node and row's last reference.
        twins.drain(&ids(clusters, |cluster| {
            cluster % 2 == 1 && cluster % 8 != 1 && cluster % 8 != 5
        }));
        let state = &twins.states[0];
        assert!(state.installed.is_empty(), "{clusters}");
        assert!(state.storage_refs.is_empty(), "{clusters}");
        assert!(state.compose_words.iter().all(|&word| word == 0));
    }
}

// Evictions that meet clusters still waiting on a compose epoch: the wait
// stands while an evicted row stays resident and is released once none
// does, exactly when the per-word check releases it.
#[test]
fn eviction_per_run_releases_compose_waits_as_the_reference_does() {
    let clusters = 64;
    let mut twins = Twins::new(clusters);
    twins.drain(&ids(clusters, |cluster| cluster % 8 == 1));
    // Clusters 3 and 19 share only storage their neighbours first wrote.
    twins.wait_on_compose(&[3, 19]);
    let waiting = twins.epochs(3);
    // Cluster 10 gave a probe to cluster 11, so a row it dirties stays
    // resident: the wait stands.
    twins.victim_round(&[10]);
    assert_eq!(twins.epochs(3), waiting, "a dirty row is resident: waits");
    // Everything else leaves, cluster 11 with the last word in that row.
    twins.victim_round(&ids(clusters, |cluster| {
        cluster % 8 != 1 && ![3, 19, 10].contains(&cluster)
    }));
    let state = &twins.states[0];
    assert_eq!(
        twins.epochs(3),
        (state.indirect_compose_epoch, state.direct_compose_epoch),
        "no dirty row resident: released"
    );
    assert_eq!(twins.epochs(19), twins.epochs(3));
}
