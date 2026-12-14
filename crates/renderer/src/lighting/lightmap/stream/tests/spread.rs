// GPU proofs of a repack spread across drains: one submission a slice, each bounded, every entry on its own texels after each; a failed slice; a reset mid-spread.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use super::*;

/// The fragmented pool with a bound of one copy a drain, and the drain that
/// plans its repack: block 0 leaves, block 2's pair waits while the repack's
/// copies spread, one slice applied. Returns the copies left.
fn begin_spread(stream: &mut Stream) -> usize {
    fragmented_single_layer(stream);
    stream.state.model.set_repack_copies_per_drain(1);
    let outcome = stream.drain(stream.delta(vec![mandatory(2)], vec![0], vec![stream.prepared(2)]));
    assert!(outcome.pool.lightmap.repacked);
    assert!(outcome.installed.is_empty());
    let deferred: Vec<u32> = outcome.deferred.iter().map(|p| p.block).collect();
    assert_eq!(deferred, vec![2], "the pair waits for the spread");
    assert_eq!(outcome.evicted, vec![0]);
    assert_eq!(stream.state.model().plan().pools.lightmap.copies.len(), 1);
    let left = stream.state.model().repack_copies_left();
    assert!(left > 0, "a repack of one copy leaves nothing to spread");
    stream.assert_samples_own_texels();
    left
}

// AC 37 (P10): each slice drain records at most the bound in one submission,
// and after each every resident block samples its own texels through the
// real table and WGSL helpers, the spare included; after the last none sits
// in the spare. The repack counts once and its copies as they record.
#[test]
fn a_spread_repack_submits_a_bounded_slice_a_drain_and_keeps_every_block_on_its_own_texels() {
    let Some(mut stream) = Stream::new(
        "a_spread_repack_submits_a_bounded_slice_a_drain_and_keeps_every_block_on_its_own_texels",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let before = stream.state.counters();
    let left = begin_spread(&mut stream);
    let mut slices = 0;
    while stream.state.model().repack_spreading() {
        let submissions = stream.state.counters().submissions;
        let outcome = stream.drain(stream.delta(vec![], vec![], vec![]));
        assert!(!outcome.pool.lightmap.repacked && outcome.evicted.is_empty());
        let plan = stream.state.model().plan();
        assert_eq!(
            plan.pools.lightmap.copies.len() + plan.pools.mask.copies.len(),
            1
        );
        assert!(plan.uploads.is_empty());
        assert_eq!(stream.state.counters().submissions, submissions + 1);
        stream.assert_samples_own_texels();
        slices += 1;
    }
    assert_eq!(slices, left);
    let spare = stream.state.model().pool(PoolKind::Lightmap).spare_layer();
    for &block in stream.state.model().resident_blocks() {
        let placement = stream.state.model().placement(block).unwrap();
        assert_ne!(placement.layer, spare, "block {block} left in the spare");
    }

    let outcome = stream.drain(stream.delta(vec![], vec![], vec![stream.prepared(2)]));
    assert_eq!(outcome.installed, vec![2]);
    stream.assert_samples_own_texels();
    let counters = stream.state.counters();
    assert_eq!(counters.repacks.lightmap - before.repacks.lightmap, 1);
    assert_eq!(
        counters.repack_copy_commands.lightmap - before.repack_copy_commands.lightmap,
        1 + left as u64
    );
    assert_eq!(
        counters.pool_texture_sets.lightmap, 1,
        "a spread creates no pool texture"
    );
}

// AC 39 (P12, P49): a drain that fails before submitting is undone whole. A
// failed slice drain leaves every entry sampling its own texels and the
// spread where it was, and the controller's retry, a target reset, applies
// that slice. A failed planning drain leaves no spread.
#[test]
fn a_failed_slice_submits_nothing_and_the_spread_resumes_at_that_slice() {
    let Some(mut stream) = Stream::new(
        "a_failed_slice_submits_nothing_and_the_spread_resumes_at_that_slice",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    fragmented_single_layer(&mut stream);
    stream.state.model.set_repack_copies_per_drain(1);
    stream.state.fail_next_execute = true;
    let submissions = stream.state.counters().submissions;
    let failed =
        stream.try_drain(stream.delta(vec![mandatory(2)], vec![0], vec![stream.prepared(2)]));
    assert!(matches!(
        failed,
        Err(LightmapResidencyDrainError::Upload(_))
    ));
    assert_eq!(stream.state.counters().submissions, submissions);
    assert!(!stream.state.model().repack_spreading());
    assert!(
        stream.state.model().is_resident(0),
        "the failed drain freed nothing"
    );
    stream.assert_samples_own_texels();

    let targets = vec![mandatory(1), mandatory(2), band(3, 3)];
    let outcome = stream.drain(stream.reset(targets.clone(), vec![stream.prepared(2)]));
    assert!(outcome.pool.lightmap.repacked);
    assert!(stream.state.model().repack_spreading());
    stream.assert_samples_own_texels();

    while stream.state.model().repack_spreading() {
        let left = stream.state.model().repack_copies_left();
        let submissions = stream.state.counters().submissions;
        stream.state.fail_next_execute = true;
        let failed = stream.try_drain(stream.delta(vec![], vec![], vec![]));
        assert!(matches!(
            failed,
            Err(LightmapResidencyDrainError::Upload(_))
        ));
        assert_eq!(stream.state.counters().submissions, submissions);
        assert_eq!(stream.state.model().repack_copies_left(), left);
        stream.assert_samples_own_texels();

        stream.drain(stream.reset(targets.clone(), vec![]));
        assert_eq!(stream.state.model().repack_copies_left(), left - 1);
        assert_eq!(stream.state.counters().submissions, submissions + 1);
        stream.assert_samples_own_texels();
    }
    let outcome = stream.drain(stream.delta(vec![], vec![], vec![stream.prepared(2)]));
    assert_eq!(outcome.installed, vec![2]);
    stream.assert_samples_own_texels();
}

// AC 30 (P38): a new generation's reset between slices ends the spread: it
// frees every block unreported, and its own pairs land.
#[test]
fn a_new_generation_between_slices_ends_the_spread() {
    let Some(mut stream) = Stream::new(
        "a_new_generation_between_slices_ends_the_spread",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    begin_spread(&mut stream);
    stream.generation += 1;
    let outcome = stream.drain(stream.reset(vec![mandatory(1)], vec![stream.prepared(1)]));
    assert_eq!(outcome.installed, vec![1]);
    assert!(outcome.evicted.is_empty(), "{:?}", outcome.evicted);
    assert!(!stream.state.model().repack_spreading());
    assert_eq!(stream.state.model().repack_copies_left(), 0);
    assert_eq!(stream.state.model().resident_blocks(), &[1]);
    stream.assert_samples_own_texels();
}
