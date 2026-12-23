//! A streamed level's first pools with both direct passes, zeroed on the
//! upload thread that creates them: the whole level build's own proof
//! (`level_pool_zeroing_tests`) streams a level without direct light.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::level_pool_zeroing_tests::{assert_buffer_zeroed, assert_layers_zeroed};
use crate::render::sh_streaming::install_tests::SyntheticMap;
use crate::render::upload_thread::tests::wait_for;
use crate::render::{UploadContext, UploadThread};

#[test]
fn first_pools_with_both_direct_passes_are_zeroed_whole_on_the_upload_thread() {
    let test = "first_pools_with_both_direct_passes_are_zeroed_whole_on_the_upload_thread";
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    let map = SyntheticMap::new([20, 4, 4], [1, 1, 1]);
    let mut f = UploadOrderSh::with_map(&device, &raw, 128, map);
    let families = [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION];
    f.state.pool_bound.dense_slots = 128;
    f.state.pool_bound.sparse = families.map(|section| (section, (0, 0))).into();
    let thread = UploadThread::spawn(device, raw).unwrap();
    let created = thread.submit(move |context: &UploadContext| {
        f.state
            .initialize_gpu_with_limits(
                &context.device,
                &context.writes,
                &f.map.base(),
                &f.map.sources(),
                false,
                &mut f.sh,
                &f.pipelines,
                &f.weights,
                &context.device.limits(),
            )
            .unwrap();
        Ok((
            f.state.unwritten_at_creation(),
            context.writes.take_zeroed(),
        ))
    });
    let ((textures, buffers), zeroed) = wait_for(created).expect("the pools build");
    // Three sparse families of three buffers, a grid each, the compose
    // indirection and the span list.
    assert_eq!((textures.len(), buffers.len()), (7, 14));
    for texture in &textures {
        assert_layers_zeroed(&zeroed, texture);
    }
    for buffer in &buffers {
        assert_buffer_zeroed(&zeroed, buffer);
    }
}
