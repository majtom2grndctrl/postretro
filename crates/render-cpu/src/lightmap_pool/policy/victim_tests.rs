// AC 27's victim half (P43): the band victims after a rollback come off a kept heap, never a walk of the residents; the rebuilt list it replaced is the reference.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// Every `next_victim` call in every suite also asks the rebuilt list and
// asserts the two agree, so the heap is held to the rebuilt list's order over
// the proptest, hallway, scale and capped histories alike.

use postretro_level_loader::LightmapTarget;

use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::pool_test_fixtures::*;
use super::victims::{rebuilt_work, victim_work};
use super::*;

/// Band residents of the capped pool, whatever its size: victim work should
/// follow these and the drain's pairs, never the residents.
const BAND: usize = 32;
const PAIRS: usize = 48;

fn request<'a>(set: &'a [LightmapTarget], remove: &'a [u32], ready: &'a [u32]) -> DrainRequest<'a> {
    DrainRequest {
        target_reset: None,
        target_set: set,
        target_remove: remove,
        ready,
        waiters: &[],
        cut: &[],
        bounds: DrainBounds::Play,
    }
}

/// The capped pool compacted, then `BAND` of its mandatory residents turned
/// band and every other band target gone; then a drain of `PAIRS` mandatory
/// pairs past what is free, which evicts, rolls back and evicts again.
/// Returns heap operations, residents the rebuilt list walked, and the
/// residents.
fn victim_work_of(size: CappedSize) -> (u64, u64, usize) {
    let mut capped = CappedPool::build(size);
    capped.plan_compaction();
    let model = &mut capped.model;
    let mut demoted: Vec<u32> = model
        .resident_blocks()
        .iter()
        .copied()
        .filter(|&block| model.is_never_refused(block))
        .take(BAND)
        .collect();
    demoted.sort_unstable();
    let mut set: Vec<LightmapTarget> = demoted
        .iter()
        .map(|&block| band(block, block % 7))
        .collect();
    let gone: Vec<u32> = (0..model.block_count())
        .filter(|&block| model.is_band(block) && !demoted.contains(&block))
        .collect();
    model.plan_drain(request(&set, &gone, &[]));
    set.clear();
    // The largest untargeted blocks, until they pass the free room twice
    // over: the drain must evict, fail, roll back and evict again.
    let free = model.plan().report[POOL].band_headroom_texels;
    let mut untargeted: Vec<u32> = (0..model.block_count())
        .filter(|&block| model.target(block).is_none())
        .collect();
    untargeted.sort_unstable_by_key(|&block| {
        let (width, height) = model.pools[POOL].alloc_extent(item(block));
        std::cmp::Reverse(u64::from(width) * u64::from(height))
    });
    let mut texels = 0;
    let mut arrivals: Vec<u32> = Vec::new();
    for block in untargeted {
        if arrivals.len() >= PAIRS && texels > 2 * free {
            break;
        }
        let (width, height) = model.pools[POOL].alloc_extent(item(block));
        texels += u64::from(width) * u64::from(height);
        arrivals.push(block);
    }
    arrivals.sort_unstable();
    set.extend(arrivals.iter().map(|&block| mandatory(block)));
    let residents = model.resident_blocks().len();
    let (heap, rebuilt) = (victim_work(), rebuilt_work());
    model.plan_drain(request(&set, &[], &arrivals));
    (victim_work() - heap, rebuilt_work() - rebuilt, residents)
}

#[test]
fn victims_after_a_rollback_follow_the_drain_and_not_the_residents_at_both_sizes() {
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let (heap, rebuilt, residents) = victim_work_of(size);
        eprintln!(
            "AC 27 victims {size:?}: {residents} residents, {BAND} band; heap {heap} operations; \
             the rebuilt list walked {rebuilt} residents"
        );
        // Each try that evicts every band block and rolls back costs two
        // heap operations a band block; the drain makes a few such tries,
        // whatever the residents.
        assert!(
            heap <= (16 * BAND) as u64,
            "{size:?}: {heap} heap operations"
        );
        assert!(
            rebuilt >= residents as u64,
            "{size:?}: the reference rebuilt at least once"
        );
    }
}
