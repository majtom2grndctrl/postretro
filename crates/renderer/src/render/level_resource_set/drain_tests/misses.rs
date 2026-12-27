//! What every per-set entry point answers for a set that is gone, and for one
//! that streams nothing.
//! See: context/lib/rendering_pipeline.md §3 (Per-load sets, Stream by key)

use super::*;
use crate::lighting::lightmap::LightmapResidencyDrainError;
use crate::render::renderer_textures::tests::with_one_triangle;
use crate::render::{LevelSetMiss, ReflectionProbeDrainError, ShSetDrainError};

/// Every planned-resize entry point's answer for `set`.
fn resize_misses(renderer: &mut Renderer, set: LevelSetId) -> Vec<Option<LevelSetMiss>> {
    let missed = |result: Result<(), ShSetDrainError>| match result {
        Err(ShSetDrainError::Missed { miss, .. }) => Some(miss),
        _ => None,
    };
    let bound = ShPoolBound::default();
    vec![
        missed(renderer.ask_sh_pool_resize(set, ShPoolResize::Shrink(bound.clone()))),
        missed(renderer.expect_sh_pool_growth_within(set, Some(bound))),
        renderer.asked_sh_pool_resize(set).err(),
        renderer.withdraw_sh_pool_resize(set).err(),
        renderer.permit_sh_pool_resize(set, true).err(),
        renderer.permit_sh_pool_growth(set, true).err(),
        renderer.sh_pool_step(set).err(),
        renderer.sh_pool_held(set).err(),
        renderer.take_sh_pool_resize_end(set).err(),
    ]
}

/// Every per-set entry point's answer for `set`.
fn misses(renderer: &mut Renderer, set: LevelSetId) -> Vec<Option<LevelSetMiss>> {
    let resizes = resize_misses(renderer, set);
    let sh = match renderer.drain_sh_residency(set, ShDrainBatch::default()) {
        Err(ShSetDrainError::Missed { miss, .. }) => Some(miss),
        _ => None,
    };
    let lightmap = match renderer.drain_lightmap_residency(set, LightmapDrainBatch::default()) {
        Err(LightmapResidencyDrainError::UnknownSet(set)) => Some(LevelSetMiss::UnknownSet(set)),
        Err(LightmapResidencyDrainError::NotStreaming) => Some(LevelSetMiss::NotStreaming(set)),
        _ => None,
    };
    let probes = renderer
        .drain_reflection_probe_residency(ReflectionProbeDrainBatch {
            set,
            mode: ProbeInstallMode::Settled,
            bounds: postretro_level_loader::DrainBounds::Lifted,
            classes: Vec::new(),
        })
        .expect("no stream failed");
    let probes = match probes.outcome {
        Err(ReflectionProbeDrainError::UnknownSet(set)) => Some(LevelSetMiss::UnknownSet(set)),
        Err(ReflectionProbeDrainError::NotStreaming) => Some(LevelSetMiss::NotStreaming(set)),
        _ => None,
    };
    let others = vec![
        sh,
        lightmap,
        probes,
        renderer.sh_residency_snapshot(set).err(),
        renderer.sh_chunk_checker(set).err(),
        renderer.land_sh_synchronously(set).err(),
        renderer.lightmap_stream_counters(set).err(),
        renderer.settle_lightmap_plan(set).err(),
        renderer.land_lightmap_synchronously(set).err(),
        renderer
            .hold_lightmap_growth(set, GrowthHold::OnceBegun)
            .err(),
        renderer.permit_lightmap_growth(set, true).err(),
        renderer
            .ask_lightmap_pool_resize(set, PoolKind::Lightmap, LightmapPoolResize::Shrink(1))
            .err(),
        renderer
            .asked_lightmap_pool_resize(set, PoolKind::Lightmap)
            .err(),
        renderer
            .withdraw_lightmap_pool_resize(set, PoolKind::Lightmap)
            .err(),
        renderer.permit_lightmap_pool_resize(set, true).err(),
        renderer.lightmap_pool_step(set, PoolKind::Lightmap).err(),
        renderer
            .take_lightmap_pool_resize_end(set, PoolKind::Lightmap)
            .err(),
        renderer.lightmap_whole_map_bound(set).err(),
        renderer.drop_lightmap_batches(set).err(),
        renderer.land_reflection_probes_synchronously(set).err(),
        renderer.drop_reflection_probe_batches(set).err(),
    ];
    resizes.into_iter().chain(others).collect()
}

#[test]
fn a_released_set_reads_unknown_never_not_streaming_and_changes_nothing() {
    let test = "a_released_set_reads_unknown_never_not_streaming_and_changes_nothing";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, gone) = (sets.published, sets.unpublished);
    let all = [Resource::Sh, Resource::Lightmap, Resource::Probes];
    for resource in all {
        sets.drain(resource, published, true, &[0]);
    }
    let before = all.map(|resource| sets.reading(resource, published));
    sets.renderer.release_level_set(gone);

    let unknown = misses(&mut sets.renderer, gone);
    assert_eq!(
        unknown,
        vec![Some(LevelSetMiss::UnknownSet(gone)); unknown.len()]
    );
    assert_eq!(
        all.map(|resource| sets.reading(resource, published)),
        before
    );
}

#[test]
fn a_set_that_streams_nothing_reads_not_streaming_published_or_not() {
    let test = "a_set_that_streams_nothing_reads_not_streaming_published_or_not";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let [unpublished, published] = [(); 2].map(|()| {
        with_one_triangle(&[TextureMaterial::DEFAULT], None, None, &[], |geometry| {
            let set = renderer
                .build_level_set(geometry, Default::default())
                .expect("the whole-loaded set builds");
            renderer.publish_level_set(set, PreviousLevelSet::KeepResident);
            set
        })
    });
    for set in [unpublished, published] {
        let answers = misses(&mut renderer, set);
        assert_eq!(
            answers,
            vec![Some(LevelSetMiss::NotStreaming(set)); answers.len()]
        );
    }
}

/// A gone set's SH drain hands its clusters back by id, for the controller
/// that offered them.
#[test]
fn an_unknown_sets_sh_drain_names_the_clusters_it_did_not_take() {
    let test = "an_unknown_sets_sh_drain_names_the_clusters_it_did_not_take";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let gone = sets.unpublished;
    sets.renderer.release_level_set(gone);
    let ready = [2, 5].map(|cluster| PreparedShCluster {
        verdict: Default::default(),
        generation: 1,
        content_tag: sets.manifest.content_tag(),
        chunk: sets.manifest.read_and_decode_cluster(cluster).unwrap(),
    });
    let batch = ShDrainBatch {
        ready: ready.into(),
        ..ShDrainBatch::default()
    };
    assert_eq!(
        sets.renderer.drain_sh_residency(gone, batch).unwrap_err(),
        ShSetDrainError::Missed {
            miss: LevelSetMiss::UnknownSet(gone),
            ready: vec![2, 5],
        }
    );
}
