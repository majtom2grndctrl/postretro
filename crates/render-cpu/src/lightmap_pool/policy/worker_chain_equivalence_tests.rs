// AC 5 and AC 34: the worker's landed chain equals the in-drain planner's chain over random, hallway and capped histories, and lands alike run to run.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_loader::LightmapTarget;

use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::compaction_scale_tests::{Rng, SCALE_ALIGN, SCALE_EDGE, hallway_mix, scratch_layers};
use super::pool_test_fixtures::*;
use super::worker_plan_tests::{Lockstep, layout};
use super::*;

/// A random history over `blocks` of the pool under test's extents:
/// departures, mandatory, visible and band arrivals, ready pairs and
/// retirements, as the proptest pools draw them.
fn random_history(
    seed: u64,
    extents: &[(u32, u32)],
    layers: u32,
    steps: usize,
) -> (usize, Vec<Option<BlockAddresses>>) {
    let model = || test_model(extents.to_vec(), ALIGN, EDGE, layers, u32::MAX).unwrap();
    let mut pair = Lockstep::new(model(), model());
    let mut rng = Rng::new(seed);
    let blocks = extents.len() as u32;
    let mut targeted = vec![false; extents.len()];
    for _ in 0..steps {
        if rng.below(3) == 0 {
            pair.release_retirement(POOL);
        }
        let mut set = Vec::new();
        let mut remove = Vec::new();
        for block in 0..blocks {
            match rng.below(10) {
                0 if targeted[block as usize] => remove.push(block),
                1 => set.push(mandatory(block)),
                2 => set.push(visible(block)),
                3 => set.push(band(block, rng.below(8) as u32)),
                _ => continue,
            }
            targeted[block as usize] = rng.below(10) > 0 || !remove.contains(&block);
        }
        for block in &remove {
            targeted[*block as usize] = false;
        }
        for target in &set {
            targeted[target.block as usize] = true;
        }
        let ready: Vec<u32> = (0..blocks)
            .filter(|&b| {
                targeted[b as usize] && !pair.reference.is_resident(b) && rng.below(2) == 0
            })
            .collect();
        pair.drain(&set, &remove, &ready);
    }
    (pair.chains, layout(&pair.worker))
}

// AC 5: the worker's landed chain equals the in-drain planner's chain
// (repack kind, copies, homes, band drops, failure and growth size) over
// random histories of small and large blocks in small pools.
#[test]
fn the_landed_chain_equals_the_frame_thread_chain_over_random_histories() {
    let mut chains = 0;
    for seed in 1..=96 {
        let mut rng = Rng::new(seed * 7919);
        let side = if seed % 2 == 0 { 24 } else { 64 };
        let extents: Vec<(u32, u32)> = (0..14)
            .map(|_| (1 + rng.below(side) as u32, 1 + rng.below(side) as u32))
            .collect();
        let layers = 1 + (seed % 3) as u32;
        chains += random_history(seed, &extents, layers, 40).0;
    }
    assert!(chains > 100, "the histories ran {chains} chains");
}

// AC 5 at the hallway's scale: departures a few at a time, arrivals up to
// what still packs, band blocks in the gaps.
#[test]
fn the_landed_chain_equals_the_frame_thread_chain_on_hallway_histories() {
    let mut chains = 0;
    for seed in 1..=2 {
        let layers = 12;
        let mix = hallway_mix();
        let mut rng = Rng::new(seed);
        let extents: Vec<(u32, u32)> = (0..40 * layers as usize)
            .map(|_| mix[rng.below(mix.len())])
            .collect();
        let model =
            || test_model(extents.clone(), SCALE_ALIGN, SCALE_EDGE, layers, u32::MAX).unwrap();
        let mut pair = Lockstep::new(model(), model());
        let mut demand: Vec<u32> = Vec::new();
        for _ in 0..120 {
            let mut remove = Vec::new();
            for _ in 0..rng.below(5) {
                if !demand.is_empty() {
                    remove.push(demand.swap_remove(rng.below(demand.len())));
                }
            }
            let mut set: Vec<LightmapTarget> = Vec::new();
            let mut ready = Vec::new();
            for _ in 0..4 + rng.below(30) {
                let block = rng.below(extents.len()) as u32;
                if demand.contains(&block)
                    || remove.contains(&block)
                    || set.iter().any(|t| t.block == block)
                {
                    continue;
                }
                demand.push(block);
                if scratch_layers(&extents, &demand) < layers {
                    set.push(mandatory(block));
                    if !pair.reference.is_resident(block) {
                        ready.push(block);
                    }
                } else {
                    demand.pop();
                }
            }
            ready.sort_unstable();
            pair.drain(&set, &remove, &ready);
        }
        chains += pair.chains;
    }
    assert!(chains > 0, "the hallway histories ran no chain");
}

// AC 5 on the capped synthetic pool at both sizes: hundreds of blocks a layer
// and a compaction.
#[test]
fn the_landed_chain_equals_the_frame_thread_chain_on_the_capped_pool() {
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let reference = CappedPool::build(size);
        let worker = CappedPool::build(size);
        let mut pair = Lockstep::new(reference.model, worker.model);
        pair.drain(&reference.set, &reference.remove, &reference.ready);
        assert_eq!(
            pair.chains, 1,
            "{size:?}: the compacting drain asks for one chain"
        );
    }
}

// AC 34 (P16, P50): every chain lands a fixed two drains after its request,
// so two runs of one history agree exactly, chain for chain and block for
// block.
#[test]
fn repeated_runs_of_a_history_land_alike() {
    let mut rng = Rng::new(17);
    let extents: Vec<(u32, u32)> = (0..14)
        .map(|_| (1 + rng.below(40) as u32, 1 + rng.below(40) as u32))
        .collect();
    let first = random_history(5, &extents, 2, 60);
    assert!(first.0 > 0, "the history ran a chain");
    assert_eq!(random_history(5, &extents, 2, 60), first);
}
