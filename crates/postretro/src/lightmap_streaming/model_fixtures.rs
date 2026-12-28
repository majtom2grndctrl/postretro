//! Lightmap residency fixtures: the renderer's pool model standing in for the GPU pool.
//! See: context/lib/testing_guide.md

use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;
use postretro_level_loader::{LightmapDrainBatch, LightmapDrainOutcome};
use postretro_render_cpu::lightmap_pool::{
    LightmapPoolModel, PairLandings, PerPool, PoolDemand, PoolKind,
};
use std::collections::VecDeque;

use super::super::source::LightmapBlockSource;
use super::TestBlockSource;
use crate::lightmap_streaming::controller::STARTING_NS_PER_TARGET_UNIT;

/// The renderer's placement policy over `source`'s blocks, in a pool roomy
/// enough to stay out of a test's way, standing in for the GPU pool: the same
/// wgpu-free model the renderer drains through.
pub(crate) fn pool_model(source: &TestBlockSource) -> LightmapPoolModel {
    LightmapPoolModel::new(
        source_demand(source),
        LIGHTMAP_POOL_LAYER_EDGE,
        PerPool::both(15),
    )
    .expect("test blocks fit")
}

/// What `source`'s blocks ask of the pools.
pub(crate) fn source_demand(source: &TestBlockSource) -> PoolDemand {
    let blocks = 0..source.block_count();
    let extents = blocks
        .clone()
        .map(|block| {
            let spec = source.spec(block);
            (u32::from(spec.width), u32::from(spec.height))
        })
        .collect();
    let planes = blocks.map(|block| source.spec(block).planes).collect();
    PoolDemand::new(4, extents, Some(planes))
}

/// One renderer drain through `model`: its plan becomes the outcome, the
/// deferred payloads handed back owned. A target or pair sent to a held
/// level fails, as the renderer refuses it.
pub(crate) fn model_drain(
    model: &mut LightmapPoolModel,
    batch: LightmapDrainBatch,
) -> LightmapDrainOutcome {
    model_drain_as(model, batch, false)
}

/// [`model_drain`] as the renderer drains a batch of `generation`: a new
/// generation's first batch, after an earlier one's, starts the model from
/// empty. `generation` becomes the batch's.
pub(crate) fn renderer_drain(
    model: &mut LightmapPoolModel,
    batch: LightmapDrainBatch,
    generation: &mut u64,
) -> LightmapDrainOutcome {
    let from_empty = *generation != 0 && batch.generation != *generation;
    *generation = batch.generation;
    model_drain_as(model, batch, from_empty)
}

fn model_drain_as(
    model: &mut LightmapPoolModel,
    batch: LightmapDrainBatch,
    from_empty: bool,
) -> LightmapDrainOutcome {
    assert!(
        from_empty || !model.level_held() || !batch.carries_work(),
        "a target or pair reached a held level"
    );
    model_plan(model, batch, from_empty)
}

/// Plan `batch`, its outcome as a renderer that lands its own batch in the
/// drain reports it. Its target units are applied on a clock priced at the
/// starting cost a unit, so a test's slices stay at the
/// starting size and repeat exactly; a test that sizes slices from another
/// cost reports it itself.
fn model_plan(
    model: &mut LightmapPoolModel,
    batch: LightmapDrainBatch,
    from_empty: bool,
) -> LightmapDrainOutcome {
    model.price_target_units(Some(STARTING_NS_PER_TARGET_UNIT));
    let plan = match from_empty {
        true => model.plan_batch_from_empty(&batch),
        false => model.plan_batch(&batch),
    };
    let (installed, refused, failed, deferred_blocks, evicted, pool) = (
        plan.installed.clone(),
        plan.refused.clone(),
        plan.failed.clone(),
        plan.deferred.clone(),
        plan.evicted.iter().map(|eviction| eviction.block).collect(),
        plan.report,
    );
    let (cut, band_cut) = (plan.cut.clone(), plan.band_cut.clone());
    let room_reserved = PerPool {
        lightmap: plan.pools.lightmap.room_reserved.clone(),
        mask: plan.pools.mask.room_reserved.clone(),
    };
    let room_returned = PerPool {
        lightmap: plan.pools.lightmap.room_returned.clone(),
        mask: plan.pools.mask.room_returned.clone(),
    };
    let steps = model.drain_steps();
    LightmapDrainOutcome {
        installed,
        placed: Vec::new(),
        refused,
        failed,
        deferred: batch
            .ready
            .into_iter()
            .filter(|prepared| {
                deferred_blocks.contains(&prepared.block) || cut.contains(&prepared.block)
            })
            .collect(),
        evicted,
        room_reserved,
        room_returned,
        pool,
        held: model.level_held(),
        held_for_resize: model.held_for_resize(),
        growth_waits: model.growth_waits(),
        cut,
        band_cut,
        target_units_applied: steps.target_units as usize,
        target_apply_ns: steps.target_apply_ns,
    }
}

/// The renderer with its stream: each drain's batch lands in a later drain,
/// as many a drain as the caller says, oldest first. The level's repacks
/// spread, and hold until their last slice lands.
pub(crate) struct LateLandings {
    pub(crate) model: LightmapPoolModel,
    generation: u64,
    /// Whether each batch out holds the level, oldest first.
    out: VecDeque<bool>,
    pairs: PairLandings,
}

impl LateLandings {
    pub(crate) fn new(mut model: LightmapPoolModel) -> Self {
        model.land_slices_later();
        Self {
            model,
            generation: 0,
            out: VecDeque::new(),
            pairs: PairLandings::default(),
        }
    }

    pub(crate) fn out(&self) -> usize {
        self.out.len()
    }

    /// One drain: land up to `lands` batches, then plan `batch` and send its
    /// own out.
    pub(crate) fn drain(
        &mut self,
        batch: LightmapDrainBatch,
        lands: usize,
    ) -> LightmapDrainOutcome {
        let from_empty = self.generation != 0 && batch.generation != self.generation;
        self.generation = batch.generation;
        if from_empty {
            self.pairs.forget();
            self.out.iter_mut().for_each(|holds| *holds = false);
        }
        assert!(
            from_empty || !self.model.level_held() || !batch.carries_work(),
            "a target or pair reached a held level"
        );
        let was_held = self.model.level_held();
        for _ in 0..lands.min(self.out.len()) {
            self.pairs.land();
            if self.out.pop_front() == Some(true) {
                self.model.slices_landed();
            }
        }
        if was_held && !from_empty {
            self.model.hold_through_next_drain();
        }
        let mut outcome = model_plan(&mut self.model, batch, from_empty);
        let plan = self.model.plan();
        let moves = PoolKind::ALL
            .iter()
            .any(|&kind| !plan.pools[kind].copies.is_empty());
        let holds = moves && ((was_held && !from_empty) || self.model.level_held());
        self.pairs
            .request(&outcome.installed, outcome.evicted.iter().copied());
        self.out.push_back(holds);
        if holds {
            self.model.slices_requested();
        }
        let landed = self.pairs.take_report();
        outcome.placed = std::mem::replace(&mut outcome.installed, landed.installed);
        outcome.evicted = landed.evicted;
        outcome.held = self.model.level_held();
        outcome.held_for_resize = self.model.held_for_resize();
        outcome.growth_waits = self.model.growth_waits();
        outcome
    }
}
