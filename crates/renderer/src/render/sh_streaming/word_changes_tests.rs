//! Staged once, on the synthetic cohort: a batch's promotions and evictions
//! pack each changed word and moment texel once, and land what the
//! per-cluster path lands. CPU-only states count and model every pack.
//! See: context/lib/testing_guide.md §Resource bounds

use super::install_tests::SyntheticMap;
use super::word_changes::{BATCH_SPANS, WordImage, WordSpanRule};
use super::*;

const COHORT_SIZES: [u32; 3] = [16, 64, 256];

/// What one zeroed word costs staged once: its four-byte compose word and
/// its eight-byte moment texel, which carries the sampled word.
const ONCE_PER_WORD: u64 = 12;

/// What one promoted word costs staged once: its moment texel alone.
const ONCE_PER_PROMOTED_WORD: u64 = 8;

/// AC 1's c, in bytes per changed word: half again the staged-once cost.
/// The per-cluster path, whose spans bridge over neighbouring clusters' words
/// for each cluster, stages more than twice it on the cohort.
const C: u64 = ONCE_PER_WORD * 3 / 2;

#[derive(Debug, Clone, Copy)]
enum Packing {
    /// Each writer packs its own cluster, as every drain did before.
    PerCluster,
    Batch(WordSpanRule),
}

/// One drain's word-changing work over the cohort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    /// Every other cluster departs, already promoted.
    Cohort,
    /// The clusters of one half of the volume depart together, as a horizon
    /// left behind does.
    Region,
    /// Every cluster is promoted, nothing leaves.
    Promotion,
    /// Every other cluster alone is installed, then promoted.
    PromotionHalf,
    /// A quarter departs, then two victim rounds each take an eighth, every
    /// victim beside a departure.
    Interleaved,
    /// Every other cluster is promoted and departs in the same drain.
    PromotedAndInvalidated,
}

/// One probe volume, 32 × 32 × 16 probes, cut into `clusters` interleaved
/// boxes. Every third cluster also names its neighbour's first brick, sharing
/// that node, its words and its rows; every fifth gives one probe of its own
/// box to its neighbour, sharing the node but not the word.
pub(super) fn cohort_map(clusters: u32) -> SyntheticMap {
    let cluster_bricks = match clusters {
        16 => [2, 2, 4],
        64 => [2, 2, 1],
        256 => [1, 1, 1],
        _ => unreachable!("the cohort sizes"),
    };
    let mut map = SyntheticMap::new([32, 32, 16], cluster_bricks);
    assert_eq!(map.cluster_count(), clusters);
    let next = |cluster: u32| (cluster + 1) % clusters;
    let halo_home = |cluster: u32| cluster % 3 == 1;
    for cluster in (0..clusters).filter(|cluster| cluster % 5 == 0 && !halo_home(*cluster)) {
        let probe = *map.cluster_probes(cluster).last().unwrap();
        map = map.with_moved_probes([probe], next(cluster));
    }
    for cluster in (0..clusters).filter(|cluster| cluster % 3 == 0) {
        let row = map.cluster_rows(next(cluster))[0];
        map = map.with_halo_brick(cluster, row);
    }
    map
}

/// What a scenario's packs staged, over every changed word they named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Staged {
    bytes: u64,
    copies: u64,
    moment_copies: u64,
    changed: u64,
}

struct Cohort {
    state: ShResidencyState,
}

impl Cohort {
    /// Every cluster of the cohort installed and composed, and promoted when
    /// `promote`; counting and the GPU model start here.
    fn new(clusters: u32, packing: Packing, promote: bool) -> Self {
        Self::with_installed(clusters, &ids(clusters, |_| true), packing, promote)
    }

    fn with_installed(clusters: u32, installed: &[u32], packing: Packing, promote: bool) -> Self {
        let map = cohort_map(clusters);
        let mut state = map.state();
        for &cluster in installed {
            state.install(None, &map.prepared(&state, cluster)).unwrap();
        }
        compose(&mut state);
        let mut cohort = Self { state };
        if promote {
            cohort.drain(&[]);
            assert_eq!(cohort.state.sampleable.len(), installed.len());
        }
        let state = &mut cohort.state;
        let probe = &mut state.word_changes.probe;
        match packing {
            Packing::PerCluster => probe.per_cluster_reference = true,
            Packing::Batch(rule) => probe.rule = Some(rule),
        }
        probe.reset_counts();
        // The mirrors equal the GPU here; the texels' earlier moments are not
        // modelled, and both packings start from the same.
        probe.image = Some(WordImage::of_mirrors(
            &state.compose_words,
            &state.sampled_words,
        ));
        cohort
    }

    /// One drain's promotion and departures: one batch.
    fn drain(&mut self, departures: &[u32]) {
        for cluster in departures {
            self.state.targets.remove(cluster);
        }
        let mut outcome = ShDrainOutcome::default();
        let mut request = super::requests::WordRequest::default();
        let references = ProbeDepthTileReferences::default();
        self.state
            .promote_and_evict(&mut request, &references, departures.to_vec(), &mut outcome)
            .unwrap();
        // Promotions are sampleable once their request lands: at once here.
        self.state
            .send_words_without_gpu(&references, request)
            .unwrap();
        assert_eq!(outcome.evicted, departures);
    }

    /// One capacity round: its victims share one batch, as
    /// `evict_until_placed` packs them.
    fn victim_round(&mut self, victims: &[u32]) {
        let mut request = super::requests::WordRequest::default();
        let references = ProbeDepthTileReferences::default();
        for &victim in victims {
            self.state.evict(&mut request, &references, victim).unwrap();
        }
        self.state
            .stage_word_changes(&mut request, &references)
            .unwrap();
    }

    fn staged(&self) -> Staged {
        let probe = &self.state.word_changes.probe;
        Staged {
            bytes: probe.staged_bytes,
            copies: probe.copies,
            moment_copies: probe.moment_copies,
            changed: probe.changed.len() as u64,
        }
    }

    fn image(&self) -> &WordImage {
        self.state.word_changes.probe.image.as_ref().unwrap()
    }
}

/// Everything compose would have finished by the next drain.
pub(super) fn compose(state: &mut ShResidencyState) {
    state.indirect_compose_epoch += 1;
    state.direct_compose_epoch += 1;
    state.indirect_dirty_rows.clear();
    state.direct_promotion_dirty_rows.clear();
    state.direct_animated_dirty_rows.clear();
    state.dirty_rows.clear();
}

fn ids(clusters: u32, keep: impl Fn(u32) -> bool) -> Vec<u32> {
    (0..clusters).filter(|&cluster| keep(cluster)).collect()
}

fn run(scenario: Scenario, clusters: u32, packing: Packing) -> Cohort {
    let even = |cluster: u32| cluster.is_multiple_of(2);
    let mut cohort = match scenario {
        Scenario::Promotion | Scenario::PromotedAndInvalidated => {
            Cohort::new(clusters, packing, false)
        }
        Scenario::PromotionHalf => {
            Cohort::with_installed(clusters, &ids(clusters, even), packing, false)
        }
        _ => Cohort::new(clusters, packing, true),
    };
    match scenario {
        Scenario::Cohort | Scenario::PromotedAndInvalidated => cohort.drain(&ids(clusters, even)),
        Scenario::Region => cohort.drain(&ids(clusters, |cluster| cluster < clusters / 2)),
        Scenario::Promotion | Scenario::PromotionHalf => cohort.drain(&[]),
        Scenario::Interleaved => {
            cohort.drain(&ids(clusters, |cluster| cluster % 4 == 0));
            cohort.victim_round(&ids(clusters, |cluster| cluster % 8 == 1));
            cohort.victim_round(&ids(clusters, |cluster| cluster % 8 == 5));
        }
    }
    cohort
}

/// The batch run, then the per-cluster reference on the same drain: both
/// land the same words and texels and leave the same mirrors.
fn compare(scenario: Scenario, clusters: u32) -> (Staged, Staged) {
    let batch = run(scenario, clusters, Packing::Batch(BATCH_SPANS));
    let reference = run(scenario, clusters, Packing::PerCluster);
    let context = format!("{scenario:?} at {clusters} clusters");
    assert!(batch.staged().changed > 0, "{context} changes words");
    assert_eq!(
        batch.staged().changed,
        reference.staged().changed,
        "{context}"
    );
    assert_eq!(
        batch.state.compose_words, reference.state.compose_words,
        "{context}"
    );
    assert_eq!(
        batch.state.sampled_words, reference.state.sampled_words,
        "{context}"
    );
    assert!(
        batch.image() == reference.image(),
        "{context}: landed words or texels differ"
    );
    assert_eq!(
        batch.image().compose,
        batch.state.compose_words,
        "{context}"
    );
    assert_eq!(
        batch.image().sampled_words(),
        batch.state.sampled_words,
        "{context}"
    );
    (batch.staged(), reference.staged())
}

// AC 1 (P1, P43): a cohort stages under c × changed words at 16 and 64
// clusters over one volume, departures and victims interleaved included; the
// per-cluster path does not.
#[test]
fn a_cohort_stages_each_changed_word_once_under_c_per_changed_word() {
    for clusters in [16, 64] {
        for scenario in [Scenario::Cohort, Scenario::Region, Scenario::Interleaved] {
            let (batch, reference) = compare(scenario, clusters);
            let bound = C * batch.changed;
            assert!(
                batch.bytes <= bound,
                "{scenario:?} at {clusters}: {} bytes over {bound}",
                batch.bytes
            );
            assert!(
                batch.bytes >= ONCE_PER_WORD * batch.changed,
                "{scenario:?} at {clusters}: every changed word is staged"
            );
            assert!(
                reference.bytes > bound,
                "{scenario:?} at {clusters}: the per-cluster path stages {} bytes, within {bound}",
                reference.bytes
            );
        }
    }
}

// AC 2 (P2), modelled on CPU over every cohort size and scenario; the GPU
// readbacks are in `gpu/word_changes_tests.rs`.
#[test]
fn batch_packing_lands_what_the_per_cluster_path_lands() {
    for clusters in COHORT_SIZES {
        for scenario in [
            Scenario::Cohort,
            Scenario::Region,
            Scenario::Interleaved,
            Scenario::PromotedAndInvalidated,
        ] {
            let (batch, reference) = compare(scenario, clusters);
            assert!(batch.bytes <= reference.bytes, "{scenario:?} at {clusters}");
        }
    }
}

// AC 3 (P3, a): a drain with no eviction, every cluster promoted at once,
// lands the same and stages no more bytes than the per-cluster path.
#[test]
fn a_promotion_drain_stages_no_more_than_per_cluster() {
    for clusters in COHORT_SIZES {
        for scenario in [Scenario::Promotion, Scenario::PromotionHalf] {
            let (batch, reference) = compare(scenario, clusters);
            assert!(
                batch.bytes <= reference.bytes,
                "{scenario:?} at {clusters}: {batch:?} against {reference:?}"
            );
            assert_eq!(
                batch.bytes,
                ONCE_PER_PROMOTED_WORD * batch.changed,
                "{scenario:?} at {clusters}: a promotion stages its texels alone"
            );
        }
    }
}

// AC 3 (P3, b and c): one cluster promoted alone stages exactly what it did;
// one cluster evicted alone lands the same and stages no more.
#[test]
fn a_single_cluster_promotion_or_eviction_stages_as_per_cluster() {
    for clusters in COHORT_SIZES {
        for cluster in [0, clusters / 2 + 1, clusters - 1] {
            let single = |packing| {
                let map = cohort_map(clusters);
                let mut state = map.state();
                state.install(None, &map.prepared(&state, cluster)).unwrap();
                compose(&mut state);
                let mut cohort = Cohort { state };
                let probe = &mut cohort.state.word_changes.probe;
                match packing {
                    Packing::PerCluster => probe.per_cluster_reference = true,
                    Packing::Batch(rule) => probe.rule = Some(rule),
                }
                cohort.drain(&[]);
                assert!(cohort.state.sampleable.contains(&cluster));
                assert!(cohort.staged().changed > 0);
                cohort
            };
            let batch = single(Packing::Batch(BATCH_SPANS));
            let reference = single(Packing::PerCluster);
            assert_eq!(
                batch.staged(),
                reference.staged(),
                "promote {cluster} of {clusters}"
            );

            let mut batch = Cohort::new(clusters, Packing::Batch(BATCH_SPANS), true);
            let mut reference = Cohort::new(clusters, Packing::PerCluster, true);
            batch.drain(&[cluster]);
            reference.drain(&[cluster]);
            assert!(
                batch.image() == reference.image(),
                "evict {cluster} of {clusters}"
            );
            assert!(
                batch.staged().bytes <= reference.staged().bytes,
                "evict {cluster} of {clusters}"
            );
        }
    }
}

/// The delegated eviction gap: staged bytes and copy commands, for each
/// candidate rule, on every scenario and cohort size, against the
/// per-cluster path. Run with `--ignored --nocapture`.
#[test]
#[ignore = "measurement: prints the eviction-gap table"]
fn eviction_gap_table() {
    let mut candidates = vec![("per-cluster (today)".to_string(), Packing::PerCluster)];
    for gap in [0, 4, 16, 64, 256] {
        candidates.push((
            format!("eviction gap {gap}"),
            Packing::Batch(WordSpanRule {
                eviction: gap,
                ..BATCH_SPANS
            }),
        ));
    }
    for gap in [16, 256] {
        candidates.push((
            format!("one merged gap {gap}"),
            Packing::Batch(WordSpanRule {
                eviction: gap,
                across: gap,
            }),
        ));
    }
    println!(
        "| scenario | clusters | changed words | rule | staged bytes | bytes/word | copies (moment) | vs today |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    for scenario in [
        Scenario::Cohort,
        Scenario::Region,
        Scenario::Interleaved,
        Scenario::Promotion,
        Scenario::PromotionHalf,
    ] {
        for clusters in COHORT_SIZES {
            let reference = run(scenario, clusters, Packing::PerCluster);
            for (name, packing) in &candidates {
                let cohort = run(scenario, clusters, *packing);
                assert!(
                    cohort.image() == reference.image(),
                    "{name} lands the reference"
                );
                let staged = cohort.staged();
                println!(
                    "| {scenario:?} | {clusters} | {} | {name} | {} | {:.1} | {} ({}) | {:.2}× bytes, {:.2}× copies |",
                    staged.changed,
                    staged.bytes,
                    staged.bytes as f64 / staged.changed as f64,
                    staged.copies,
                    staged.moment_copies,
                    staged.bytes as f64 / reference.staged().bytes as f64,
                    staged.copies as f64 / reference.staged().copies as f64,
                );
            }
        }
    }
}
