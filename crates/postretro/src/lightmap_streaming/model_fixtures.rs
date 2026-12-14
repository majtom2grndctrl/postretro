//! Lightmap residency fixtures: the renderer's pool model standing in for the GPU pool.
//! See: context/lib/testing_guide.md

use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;
use postretro_level_loader::{LightmapDrainBatch, LightmapDrainOutcome};
use postretro_render_cpu::lightmap_pool::{LightmapPoolModel, PerPool, PoolDemand};

use super::super::source::LightmapBlockSource;
use super::TestBlockSource;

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
    let room_reserved = PerPool {
        lightmap: plan.pools.lightmap.room_reserved.clone(),
        mask: plan.pools.mask.room_reserved.clone(),
    };
    let room_returned = PerPool {
        lightmap: plan.pools.lightmap.room_returned.clone(),
        mask: plan.pools.mask.room_returned.clone(),
    };
    LightmapDrainOutcome {
        installed,
        refused,
        failed,
        deferred: batch
            .ready
            .into_iter()
            .filter(|prepared| deferred_blocks.contains(&prepared.block))
            .collect(),
        evicted,
        room_reserved,
        room_returned,
        pool,
        held: model.level_held(),
    }
}
