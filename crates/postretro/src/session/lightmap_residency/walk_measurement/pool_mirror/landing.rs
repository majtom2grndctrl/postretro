//! When a drain's jobs land: its batch, its pools' copies into a next generation, and the swap that ends them.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

use postretro_level_format::lightmap_pool::streamed_pool_bytes;
use postretro_render_cpu::lightmap_pool::{PoolKind, PoolResize};

use super::{PoolMirror, RETIRE_AFTER_TICKS, RetiringGeneration};

/// What one drain asked the stream thread for.
#[derive(Debug)]
pub(super) struct Sent {
    drain: u64,
    /// The batch's moves hold the level.
    holds: bool,
    /// Copies into a next generation, each a job behind the batch.
    slices: Vec<SentSlice>,
}

#[derive(Debug, Clone, Copy)]
struct SentSlice {
    kind: PoolKind,
    swaps: bool,
    holds: bool,
}

impl PoolMirror {
    /// Land the batches due, oldest first; `all` of them after a drain that
    /// lands its own.
    pub(super) fn land_due(&mut self, all: bool) {
        while let Some(sent) = self
            .out
            .pop_front_if(|sent| all || self.drains_run - sent.drain >= self.landing_drains)
        {
            self.pairs.land();
            if sent.holds {
                self.model.slices_landed();
            }
            for slice in sent.slices {
                if slice.swaps {
                    self.swap_generation(slice.kind);
                }
                if slice.holds {
                    self.model.slices_landed();
                }
            }
        }
    }

    /// The drain's batch goes out, then its slices. A preload drain's land at
    /// once: it waits for every build.
    pub(super) fn send_batch(&mut self, was_held: bool) {
        let plan = self.model.plan();
        let moves = PoolKind::ALL
            .iter()
            .any(|&kind| !plan.pools[kind].copies.is_empty());
        let held = was_held || self.model.level_held();
        let slices: Vec<SentSlice> = PoolKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let pool = &plan.pools[kind];
                let grows = pool.growth_slice.map(|slice| slice.swap);
                let shrinks = pool.shrink_slice.as_ref().map(|slice| slice.swap);
                grows.or(shrinks).map(|swaps| SentSlice {
                    kind,
                    swaps,
                    holds: held,
                })
            })
            .collect();
        self.pairs.request(
            &plan.installed,
            plan.evicted.iter().map(|eviction| eviction.block),
        );
        let holds = moves && held;
        for _ in 0..u32::from(holds) + slices.iter().filter(|slice| slice.holds).count() as u32 {
            self.model.slices_requested();
        }
        self.out.push_back(Sent {
            drain: self.drains_run,
            holds,
            slices,
        });
        if self.landing_drains == 0 || self.preloading() {
            self.land_due(true);
        }
    }

    /// The upload thread's finished generations go to the model, before a
    /// drain plans.
    pub(super) fn offer_generations(&mut self) {
        let (frame, settle) = (self.frame, self.preloading());
        for kind in PoolKind::ALL {
            if self.generations.poll(kind, frame, settle) {
                self.model.generation_arrived(kind);
            }
        }
    }

    /// The generations the drain asked for go to the upload thread, each with
    /// the layers no slice copies whole, its spare among them, to zero.
    pub(super) fn request_generations(&mut self) {
        for kind in PoolKind::ALL {
            let pool = &self.model.plan().pools[kind];
            let grows = pool
                .growth_request
                .map(|growth| growth.to_layers + 1 - growth.from_layers);
            let shrinks = pool.shrink_request.map(|shrink| shrink.to_layers + 1);
            if let Some(layers) = grows.or(shrinks) {
                self.generations.request(kind, layers, self.frame);
            }
        }
    }

    /// Ask `kind`'s pool for a planned resize, in place of any asked before.
    pub(crate) fn ask_resize(&mut self, kind: PoolKind, resize: PoolResize) {
        let stood = self.model.asked_resize(kind).is_some();
        let withdrawn = self.model.withdraw_resize(kind) && stood;
        self.stats
            .size_changes
            .asked(kind, resize, self.frame, withdrawn);
        self.model.ask_resize(kind, resize);
    }

    fn swap_generation(&mut self, kind: PoolKind) {
        let retired = self.model.live_layers(kind);
        self.model.generation_landed(kind);
        self.retire(kind, retired);
        self.stats.size_changes.went_live(kind, self.frame);
    }

    /// `kind`'s generation of `layers` retires.
    pub(super) fn retire(&mut self, kind: PoolKind, layers: u32) {
        self.retiring[kind] = Some(RetiringGeneration {
            bytes: streamed_pool_bytes(layers, self.layer_bytes[kind]),
            ticks_left: RETIRE_AFTER_TICKS,
        });
    }

    /// Bytes of the generations asked for and not yet live.
    pub(super) fn next_bytes(&self) -> u64 {
        PoolKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let grows = self.model.growing(kind).map(|growth| growth.to_layers);
                let shrinks = self.model.shrinking(kind).map(|shrink| shrink.to_layers);
                let layers = grows.or(shrinks)?;
                Some(streamed_pool_bytes(layers, self.layer_bytes[kind]))
            })
            .sum()
    }
}
