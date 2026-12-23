// A streamed level's first pool generations are zeroed where they are built: on a load, the upload thread, so the frame that first binds one clears no layer of it.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use super::*;
use crate::render::level_pool_zeroing_tests::assert_layers_zeroed;
use crate::render::{UploadContext, UploadThread};

#[test]
fn a_first_generation_arrives_with_every_layer_zeroed_the_spare_included() {
    let test = "a_first_generation_arrives_with_every_layer_zeroed_the_spare_included";
    let Some(ctx) = bc_gpu_or_skip(test) else {
        return;
    };
    let fixture = fixture(&[(64, 64); 2]);
    let plan = plan(
        &ctx,
        &fixture,
        mask_holds_every_plane(&fixture, 2),
        u32::MAX,
    );
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let (report, reported) = std::sync::mpsc::channel();
    let build = move |context: &UploadContext| {
        let state = LightmapStreamState::new(&context.device, &context.writes, &plan, 0);
        let textures: Vec<_> = [
            Some(state.irradiance()),
            Some(state.direction()),
            state.shadowmask(),
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
        Ok((textures, context.writes.take_zeroed()))
    };
    thread.submit_then(build, move |built| report.send(built).unwrap());
    let (textures, zeroed) = reported
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the upload thread reports")
        .expect("the pools build");
    assert_eq!(textures.len(), 3, "the fixture has a mask pool");
    assert_eq!(
        textures[0].depth_or_array_layers(),
        3,
        "two layers and the spare"
    );
    for texture in &textures {
        assert_layers_zeroed(&zeroed, texture);
    }
}
