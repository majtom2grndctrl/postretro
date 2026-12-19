// GPU proofs of a from-empty reset spread over drains: new pairs interleaved, a reset between repack slices, a second reset mid-spread.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// After every drain the GPU table equals the model's view of it, and every
// entry it holds resident, old or new, samples its own block's texels
// through the real table and WGSL helpers: no old entry addresses a rect a
// new pair took.

use super::*;

/// Six blocks that share one layer.
const SIX: [(u32, u32); 6] = [(512, 512); 6];

/// The six resident under generation 1, then a reset under generation 2
/// that clears an old entry a drain. Returns its outcome.
fn six_then_reset(
    stream: &mut Stream,
    targets: Vec<LightmapTarget>,
    ready: &[u32],
) -> LightmapDrainOutcome {
    let all: Vec<LightmapTarget> = (0..6).map(mandatory).collect();
    let pairs = (0..6).map(|block| stream.prepared(block)).collect();
    let outcome = stream.drain(stream.reset(all, pairs));
    assert_eq!(outcome.installed.len(), 6);
    stream.state.model.set_reset_entries_per_drain(1);
    stream.generation = 2;
    let pairs = ready.iter().map(|&block| stream.prepared(block)).collect();
    let outcome = stream.drain(stream.reset(targets, pairs));
    stream.assert_samples_own_texels();
    outcome
}

/// Drain `ready`'s pairs one a drain, then empty drains until no old entry
/// is left, checking every entry after each. Returns the drains.
fn spread_out(stream: &mut Stream, ready: &[u32]) -> usize {
    let mut drains = 0;
    for &block in ready {
        let outcome = stream.drain(stream.delta(vec![], vec![], vec![stream.prepared(block)]));
        assert_eq!(outcome.installed, vec![block]);
        assert!(outcome.evicted.is_empty() && !outcome.held);
        stream.assert_samples_own_texels();
        drains += 1;
    }
    while stream.state.model().reset_spreading() {
        stream.drain(stream.delta(vec![], vec![], vec![]));
        stream.assert_samples_own_texels();
        drains += 1;
        assert!(drains < 100);
    }
    drains
}

// AC 26 (P52): a reset's old entries turn non-resident a slice a drain while
// its new pairs install, each where it fits; a pair's upload clears every
// old entry on its rect in the same submission. Nothing is reported evicted,
// no hold begins, and the textures stand.
#[test]
fn a_reset_spread_interleaved_with_new_pairs_keeps_every_entry_on_its_own_texels() {
    let Some(mut stream) = Stream::new(
        "a_reset_spread_interleaved_with_new_pairs_keeps_every_entry_on_its_own_texels",
        &SIX,
        1,
    ) else {
        return;
    };
    let targets = vec![mandatory(0), mandatory(2), mandatory(4), mandatory(5)];
    let evictions = stream.state.counters().evictions;
    let outcome = six_then_reset(&mut stream, targets, &[5]);
    assert_eq!(outcome.installed, vec![5]);
    assert!(outcome.evicted.is_empty() && !outcome.held);
    assert!(stream.state.model().reset_spreading(), "old entries remain");
    let left = stream.state.model().reset_entries_left();
    assert!(left > 0 && left < 6, "{left} old entries left");

    spread_out(&mut stream, &[4, 2, 0]);
    assert_eq!(stream.state.model().reset_entries_left(), 0);
    for block in [1, 3] {
        assert!(matches!(
            stream.state.model().table_entry(block),
            BlockTableEntry::Missing { .. }
        ));
    }
    let counters = stream.state.counters();
    assert_eq!(
        counters.evictions, evictions,
        "a reset reports nothing evicted"
    );
    assert_eq!(
        counters.pool_texture_sets,
        PerPool::both(1),
        "the textures stand"
    );
}

// AC 26 (P52): a second reset mid-spread folds the first's uncleared old
// entries into its own; both generations' entries stay on their own texels
// until each clears, and the third generation's pairs install. Neither reset
// swaps: no request reads the live pools.
#[test]
fn a_second_reset_mid_spread_keeps_both_generations_entries_on_their_own_texels() {
    let Some(mut stream) = Stream::new(
        "a_second_reset_mid_spread_keeps_both_generations_entries_on_their_own_texels",
        &SIX,
        1,
    ) else {
        return;
    };
    six_then_reset(&mut stream, vec![mandatory(4), mandatory(5)], &[5]);
    stream.drain(stream.delta(vec![], vec![], vec![stream.prepared(4)]));
    stream.assert_samples_own_texels();
    assert!(stream.state.model().reset_spreading());

    stream.generation = 3;
    let outcome =
        stream.drain(stream.reset(vec![mandatory(1), mandatory(3)], vec![stream.prepared(3)]));
    assert_eq!(outcome.installed, vec![3]);
    assert!(outcome.evicted.is_empty());
    let model = stream.state.model();
    assert!(model.reset_spreading(), "old entries remain");
    assert_eq!(model.reset_swaps(), 0);
    stream.assert_samples_own_texels();

    spread_out(&mut stream, &[1]);
    let model = stream.state.model();
    assert_eq!(model.resident_blocks().len(), 2);
    for block in [0, 2, 4, 5] {
        assert!(matches!(
            model.table_entry(block),
            BlockTableEntry::Missing { .. }
        ));
    }
}

// AC 30 (P38) with the reset spread: a new generation between repack slices
// ends the spread, and its old entries, some in the spare, clear a drain at
// a time while each samples its own texels; the new pair lands meanwhile.
#[test]
fn a_reset_between_repack_slices_spreads_its_clears_the_spare_included() {
    let Some(mut stream) = Stream::new(
        "a_reset_between_repack_slices_spreads_its_clears_the_spare_included",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    fragmented_single_layer(&mut stream);
    stream.state.model.set_repack_copies_per_drain(1);
    let outcome = stream.drain(stream.delta(vec![mandatory(2)], vec![0], vec![stream.prepared(2)]));
    assert!(outcome.held && stream.state.model().repack_spreading());
    stream.drain(stream.delta(vec![], vec![], vec![]));
    stream.assert_samples_own_texels();

    stream.state.model.set_reset_entries_per_drain(1);
    stream.generation += 1;
    let outcome = stream.drain(stream.reset(vec![mandatory(1)], vec![]));
    assert!(outcome.evicted.is_empty() && !outcome.held);
    assert!(!stream.state.model().repack_spreading());
    assert!(stream.state.model().reset_spreading());
    stream.assert_samples_own_texels();
    spread_out(&mut stream, &[1]);
    assert_eq!(stream.state.model().resident_blocks(), &[1]);
}
