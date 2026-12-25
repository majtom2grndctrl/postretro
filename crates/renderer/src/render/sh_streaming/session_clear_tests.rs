//! Model proofs of session clears, with no GPU: a level's first generation
//! clears nothing; a replacement clear runs under the drain's limits across
//! drains while the new generation's ready clusters wait; its first install
//! is placed in the drain that lands the clear's last request; and a second
//! reset drops the first clear's rest. Requests land at a fixed count of
//! drains after they are asked, so repeats agree exactly.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Session clear)

use super::drain_limits::{DrainBudget, DrainCeilings, DrainLimits, LimitedStep};
use super::install_tests::SyntheticMap;
use super::pool_admission::Departures;
use super::requests::WordRequest;
use super::session_clear::CLEAR_RECORD;
use super::*;
use crate::render::uploads::stream_landing::LandingPolicy;

/// Probes a clearing drain may reset in this model: two records.
const CLEAR_WORDS: u64 = 2 * CLEAR_RECORD as u64;

impl ShResidencyState {
    /// The CPU half of `drain` for a state with no GPU pools, in its order:
    /// targets, landing, the clear's next records, then, once the clear is
    /// done, promotion and eviction and installs.
    fn drain_model(&mut self, batch: ShDrainBatch) -> ShDrainOutcome {
        self.validate_batch_contract(&batch).unwrap();
        self.apply_targets(&batch, None).unwrap();
        let in_force = self.budget_in_force(&batch);
        self.land_stream_without_gpu().unwrap();
        self.budget = match &in_force {
            None => DrainBudget::unlimited(),
            Some((limits, _)) => DrainBudget::play(limits),
        };
        let references = ProbeDepthTileReferences::default();
        self.continue_session_clear_without_gpu(&references)
            .unwrap();
        let mut outcome = ShDrainOutcome::default();
        if self.clearing() {
            self.wait_on_session_clear(batch.ready, &mut outcome);
        } else {
            let mut request = WordRequest::default();
            self.promote_and_evict(&mut request, &references, batch.evictions, &mut outcome)
                .unwrap();
            self.send_words_without_gpu(&references, request).unwrap();
            self.install_ready(
                None,
                batch.ready,
                PoolAdmission::default(),
                &mut Departures::default(),
                &mut outcome,
            )
            .unwrap();
        }
        self.last_drain_work = self.budget.work;
        self.budget = DrainBudget::unlimited();
        outcome.installed = self.take_landed_installs();
        outcome.clearing = self.clearing();
        outcome
    }
}

/// A live map of `x_probes` × 4 × 4 probes, every cluster installed and
/// landed, so its pool holds the session; then requests land one drain after
/// they are asked, and a play drain may reset `CLEAR_WORDS` probes and
/// `CLEAR_RECORD` rows.
fn live(x_probes: u32) -> (SyntheticMap, ShResidencyState) {
    let map = SyntheticMap::new([x_probes, 4, 4], [1, 1, 1]);
    let mut state = map.state();
    for cluster in 0..map.cluster_count() {
        let prepared = map.prepared(&state, cluster);
        state.install(None, &prepared).unwrap();
    }
    assert!(!state.pool_clean(), "the session wrote the pool");
    state.set_landing_policy(LandingPolicy::FixedCount(1));
    state.limits = DrainLimits {
        ceilings: DrainCeilings {
            clear_words: CLEAR_WORDS,
            clear_rows: u64::from(CLEAR_RECORD),
            ..DrainCeilings::UNLIMITED
        },
        time: None,
        clock: Default::default(),
    };
    (map, state)
}

/// A new generation targeting every cluster, `ready` handed with it.
fn reset(state: &ShResidencyState, map: &SyntheticMap, ready: &[u32]) -> ShDrainBatch {
    let generation = state.generation + 1;
    let ready = ready
        .iter()
        .map(|&id| {
            let mut prepared = map.prepared(state, id);
            prepared.generation = generation;
            prepared
        })
        .collect();
    let clusters = state.cluster_count;
    let mut words = vec![u64::MAX; clusters.div_ceil(64) as usize];
    if !clusters.is_multiple_of(64) {
        *words.last_mut().unwrap() = (1u64 << (clusters % 64)) - 1;
    }
    ShDrainBatch {
        generation,
        content_tag: state.content_tag,
        target_reset: Some(words),
        ready,
        ..ShDrainBatch::default()
    }
}

fn next(state: &ShResidencyState, ready: Vec<PreparedShCluster>) -> ShDrainBatch {
    ShDrainBatch {
        generation: state.generation,
        content_tag: state.content_tag,
        ready,
        ..ShDrainBatch::default()
    }
}

/// A drain of a replacement clear in the model: what it reset, whether the
/// clear was open after it, and its outcome.
struct ClearDrain {
    words: u64,
    rows: u64,
    records: u64,
    open_after: Option<(u64, bool)>,
    /// Every compose and sampled mirror word reads zero after it.
    mirrors_zero: bool,
    outcome: ShDrainOutcome,
}

/// Drive a replacement clear from its reset drain until `ready` is placed,
/// handing back every waiter each drain.
fn clear_until_placed(
    state: &mut ShResidencyState,
    map: &SyntheticMap,
    ready: &[u32],
) -> Vec<ClearDrain> {
    let mut batch = reset(state, map, ready);
    let mut drains = Vec::new();
    for _ in 0..4096 {
        let outcome = state.drain_model(batch);
        let work = state.last_drain_work;
        let placed = !outcome.placed.is_empty();
        let waiting = outcome
            .waiting
            .iter()
            .map(|prepared| map.prepared(state, prepared.chunk.cluster_id))
            .collect();
        drains.push(ClearDrain {
            words: work.clear_words,
            rows: work.clear_rows,
            records: work.records[LimitedStep::Clear as usize],
            open_after: state.open_clear(),
            mirrors_zero: state
                .compose_words
                .iter()
                .chain(&state.sampled_words)
                .all(|&word| word == 0),
            outcome,
        });
        if placed {
            return drains;
        }
        batch = next(state, waiting);
    }
    panic!("the clear never let an install place");
}

/// AC 38 (P53), the model's half: a level's first generation, its pool
/// created clean, asks no clear: its first hand-off requests nothing, and
/// its ready clusters place in that drain.
#[test]
fn a_first_generation_asks_no_clear_and_places_in_its_first_drain() {
    let map = SyntheticMap::new([8, 4, 4], [1, 1, 1]);
    let mut state = map.state();
    state.set_landing_policy(LandingPolicy::FixedCount(1));
    assert!(state.pool_clean(), "created clean at load");
    let outcome = state.drain_model(reset(&state, &map, &[0]));
    assert_eq!(state.open_clear(), None, "no clear");
    assert!(!outcome.clearing);
    assert_eq!(outcome.placed, [0], "it places at once");
    assert_eq!(state.stream_out(), 1, "only its install is out");
}

/// AC 39 (P16) and AC 40 (P57), the model's half: a replacement clear over a
/// live pool resets at most the drain's ceilings each play drain, at grid
/// sizes N and 4N, and spans drains; every ready cluster waits meanwhile,
/// returned `waiting` and placed by no drain; the drain that lands the
/// clear's last request places them, after it; and the pool is clean then.
#[test]
fn a_replacement_clear_runs_under_the_limits_and_its_waiters_place_after_its_last_batch() {
    let mut spans = Vec::new();
    for x_probes in [256, 1024] {
        let (map, mut state) = live(x_probes);
        let grid_probes = state.sampled_words.len() as u64;
        let drains = clear_until_placed(&mut state, &map, &[0, 1]);
        let (last, clearing) = drains.split_last().unwrap();
        for (at, drain) in clearing.iter().enumerate() {
            assert!(
                drain.records >= 1 || drain.open_after.is_some_and(|(_, sent)| sent),
                "{x_probes}: drain {at} took no record while records remained"
            );
            assert!(
                drain.words <= CLEAR_WORDS && drain.rows <= u64::from(CLEAR_RECORD),
                "{x_probes}: drain {at} reset {} words and {} rows",
                drain.words,
                drain.rows
            );
            assert!(drain.outcome.placed.is_empty(), "nothing places mid-clear");
            assert_eq!(
                drain
                    .outcome
                    .waiting
                    .iter()
                    .map(|prepared| prepared.chunk.cluster_id)
                    .collect::<Vec<_>>(),
                [0, 1],
                "{x_probes}: drain {at}: every ready cluster waits"
            );
            assert_eq!(
                drain.outcome.waiting_blocked,
                [0, 1],
                "{x_probes}: drain {at}: none of them tried to place"
            );
            assert!(drain.outcome.clearing);
            assert!(drain.outcome.dropped.is_empty() && drain.outcome.pool_refused.is_empty());
        }
        let cleared: u64 = clearing.iter().map(|drain| drain.words).sum();
        assert_eq!(cleared, grid_probes, "every probe reset once");
        assert!(
            clearing.len() as u64 > grid_probes / CLEAR_WORDS,
            "{x_probes}: the clear spans drains"
        );
        // The last request went out in the drain before: it lands at the
        // head of this one, which places the waiters after it.
        let sent_all = clearing
            .iter()
            .position(|drain| drain.open_after.is_some_and(|(_, sent)| sent))
            .unwrap();
        assert_eq!(sent_all + 2, drains.len(), "placed in the landing drain");
        assert_eq!(last.outcome.placed, [0, 1]);
        assert!(!last.outcome.clearing && last.open_after.is_none());
        assert!(
            clearing[sent_all].mirrors_zero && !clearing[0].mirrors_zero,
            "the word mirrors reset a range a drain, with their requests"
        );
        spans.push(clearing.len());
    }
    assert!(spans[1] > spans[0], "a larger grid clears over more drains");
}

/// AC 39 (P37): a second reset while the first clear is out drops that
/// clear's requests: none of its notes lands, the newest clear starts from
/// its first record, and the newest generation's first install follows its
/// own clear's last request.
#[test]
fn a_second_reset_mid_clear_drops_the_first_clears_rest() {
    let (map, mut state) = live(256);
    let probes = state.sampled_words.len() as u64;
    let outcome = state.drain_model(reset(&state, &map, &[]));
    assert!(outcome.clearing);
    let (first, sent) = state.open_clear().unwrap();
    assert!(!sent, "the first clear has records still to ask");
    let out = state.stream_out();
    assert!(out >= 1);

    let drains = clear_until_placed(&mut state, &map, &[0]);
    let (second, _) = drains[0].open_after.unwrap();
    assert_ne!(second, first, "a new clear");
    assert_eq!(
        drains[0].words, CLEAR_WORDS,
        "it starts from the first record"
    );
    let cleared: u64 = drains.iter().map(|drain| drain.words).sum();
    assert_eq!(
        cleared, probes,
        "the newest clear resets every probe itself"
    );
    assert_eq!(drains.last().unwrap().outcome.placed, [0]);
}

/// AC 38 (P19), the renderer's half: a Settling drain lifts the clear's
/// limits, so a replacement asks for all of it in that drain.
#[test]
fn a_settling_drain_asks_the_whole_replacement_clear() {
    let (map, mut state) = live(256);
    let mut batch = reset(&state, &map, &[]);
    batch.bounds = postretro_level_loader::DrainBounds::Lifted;
    let outcome = state.drain_model(batch);
    assert!(outcome.clearing, "out until it lands");
    assert_eq!(
        state.last_drain_work.clear_words,
        state.sampled_words.len() as u64
    );
    assert!(matches!(state.open_clear(), Some((_, true))));
    let outcome = state.drain_model(ShDrainBatch {
        bounds: postretro_level_loader::DrainBounds::Lifted,
        ..next(&state, Vec::new())
    });
    assert!(!outcome.clearing, "landed in the next drain");
    assert!(state.pool_clean());
}

/// A generation reset drops every request out. Each sampled word a dropped
/// request changed goes back to the word the GPU holds, so the replacement
/// clear's texel prior for it, the word a mover's rewrite writes while the
/// clear is out, is one the GPU actually got.
#[test]
fn a_reset_leaves_each_dropped_word_at_the_word_the_gpu_holds() {
    let (map, mut state) = live(256);
    state.set_landing_policy(LandingPolicy::FixedCount(3));
    let probes = state.sampled_words.len() as u32;
    let references = super::eviction_tests::every_seventh_tiled(probes);
    const HELD: u32 = 0x4 | (7 << 5);
    const DROPPED: u32 = 0x4 | (9 << 5);
    // The GPU holds HELD at probe 7; a request out (never to land) writes
    // DROPPED there, and the mirror runs ahead of it.
    state.sampled_words[7] = DROPPED;
    let serial = state.note_texel_request(&references, vec![(7, HELD)]);
    state
        .send_note(
            None,
            super::landing::LandingNote::Words {
                serial,
                promoted: Vec::new(),
            },
        )
        .unwrap();
    assert_eq!(state.stream_out(), 1, "the request is out");

    // The reset: its clear's first range captures probe 7's prior.
    let batch = reset(&state, &map, &[]);
    state.validate_batch_contract(&batch).unwrap();
    state.apply_targets(&batch, None).unwrap();
    assert_eq!(state.stream_out(), 0, "the reset dropped it");
    assert_eq!(
        state.sampled_words[7], HELD,
        "the mirror holds the GPU's word"
    );
    state.budget = DrainBudget::unlimited();
    state
        .continue_session_clear_without_gpu(&references)
        .unwrap();
    assert_eq!(
        state.rewrite_texel_after_stream(7),
        Some(HELD),
        "a rewrite while the clear is out writes the word the GPU holds"
    );
}

/// A generation reset hands back the whole direct mover cells an install it
/// dropped had marked written: the dropped notes name them, once. (The
/// channel's half, a handed-back cell written by its next carrier, is
/// `mover_channel::tests`.)
#[test]
fn a_reset_hands_back_a_dropped_installs_whole_direct_cells() {
    let (_map, mut state) = live(256);
    state.set_landing_policy(LandingPolicy::FixedCount(3));
    let landing = super::landing::InstallLanding {
        cluster_id: 0,
        serial: state.next_install_serial(),
        wrote_dense: false,
        sparse_sections: Vec::new(),
        effects: Default::default(),
        payload_bytes: 0,
        empty: true,
        whole_direct: vec![2, 5],
    };
    state
        .send_note(None, super::landing::LandingNote::Install(landing))
        .unwrap();
    assert_eq!(state.stream_out(), 1, "placed, not landed");
    assert_eq!(state.reset_stream(), [2, 5], "the dropped install's cells");
    assert!(state.reset_stream().is_empty(), "handed back once");
}
