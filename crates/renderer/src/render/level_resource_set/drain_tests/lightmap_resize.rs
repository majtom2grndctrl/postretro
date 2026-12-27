// Planned lightmap resizes asked of one of two level sets through the renderer's own entry points.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use super::*;
use crate::render::fit_guard::Permit;
use crate::render::{GuardedChange, LightmapPoolResizeEnd, LightmapPoolStepCause};

const KIND: PoolKind = PoolKind::Lightmap;

/// What `set`'s draws read of the lightmap: its bind groups and its pools.
fn bound(sets: &Sets, set: LevelSetId) -> (wgpu::BindGroup, wgpu::BindGroup, wgpu::Texture) {
    let resources = &sets.renderer.level_set(set).unwrap().lightmap_resources;
    let stream = resources.stream_state().unwrap();
    (
        resources.bind_group.clone(),
        resources.block_table_bind_group.clone(),
        (**stream.irradiance()).clone(),
    )
}

/// Ask `resize` of `set`, weigh it, then drain it to its end. Returns the
/// layers it goes from and to.
fn resize(sets: &mut Sets, set: LevelSetId, resize: LightmapPoolResize) -> (u32, u32) {
    let renderer = &mut sets.renderer;
    let pools = GuardedChange::lightmap(set);
    renderer.permit_guarded(pools, Permit::None);
    assert_eq!(
        renderer.ask_lightmap_pool_resize(set, KIND, resize),
        Ok(true)
    );
    assert_eq!(
        renderer.asked_lightmap_pool_resize(set, KIND),
        Ok(Some(resize))
    );
    sets.drain_lightmap(set, false, &[]);
    let renderer = &mut sets.renderer;
    let step = renderer.lightmap_pool_step(set, KIND).unwrap();
    let step = step.expect("refused, it waits");
    assert_eq!(step.cause, LightmapPoolStepCause::Resize(resize));
    renderer.permit_guarded(pools, Permit::Resize);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "the resize never ended");
        sets.drain_lightmap(set, false, &[]);
        let renderer = &mut sets.renderer;
        renderer.settle_lightmap_plan(set).unwrap();
        if let Some(end) = renderer.take_lightmap_pool_resize_end(set, KIND).unwrap() {
            assert_eq!(end, LightmapPoolResizeEnd::Done);
            break;
        }
    }
    let renderer = &sets.renderer;
    assert_eq!(renderer.asked_lightmap_pool_resize(set, KIND), Ok(None));
    let counters = renderer.lightmap_stream_counters(set).unwrap();
    assert_eq!(counters.pool_layers[KIND], step.to_layers);
    (step.from_layers, step.to_layers)
}

// Either set regrows from its small first pool to its whole map's bound, then
// shrinks. Each time its own draws bind what it swapped in, and the other set
// keeps its textures, table, bind groups, residency and ledger bytes.
#[test]
fn resizing_one_sets_lightmap_leaves_the_other_set_alone() {
    let test = "resizing_one_sets_lightmap_leaves_the_other_set_alone";
    let Some(mut sets) = Sets::with_lightmap_blocks(test, 5) else {
        return;
    };
    let both = [sets.published, sets.unpublished];
    for set in both {
        assert_eq!(sets.drain_lightmap(set, true, &[0]), [0]);
    }
    for (set, other) in [(both[0], both[1]), (both[1], both[0])] {
        let whole_map = sets.renderer.lightmap_whole_map_bound(set).unwrap()[KIND];
        assert_eq!(whole_map, 4, "not the one layer the pool began with");
        for ask in [
            LightmapPoolResize::Regrow(whole_map),
            LightmapPoolResize::Shrink(1),
        ] {
            let shrinks = matches!(ask, LightmapPoolResize::Shrink(_));
            let reading = sets.reading(Resource::Lightmap, other);
            let bytes = sets.settled_bytes(other).0;
            let (others, own) = (bound(&sets, other), bound(&sets, set));
            let (from, to) = resize(&mut sets, set, ask);
            assert_eq!(to < from, shrinks, "{from} to {to}");
            assert!(to >= whole_map || shrinks);
            assert_eq!(bound(&sets, other), others);
            assert_eq!(sets.reading(Resource::Lightmap, other), reading);
            assert_eq!(sets.settled_bytes(other).0, bytes);
            let now = bound(&sets, set);
            assert!(now.0 != own.0 && now.2 != own.2);
            assert_eq!(now.1 != own.1, shrinks, "only a shrink brings a table");
        }
    }
}
