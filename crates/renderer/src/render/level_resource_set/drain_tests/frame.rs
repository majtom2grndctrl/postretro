//! What a drain leaves to the frame it runs ahead of: mover depth tiles, and
//! its time under that frame's SH stage.
//! See: context/lib/rendering_pipeline.md §3 (Per-load sets, Stream by key)

use super::*;
use crate::render::MoverTravel;
use crate::render::mover_channel::depth_test_support::{depth_section, ramp_tile};

/// With a mover handed over, no drain writes its live depth tiles, the
/// unpublished set's or the published one's; one frame writes the published
/// set's once.
#[test]
fn only_the_frame_writes_mover_depth_tiles_and_only_on_the_published_set() {
    let test = "only_the_frame_writes_mover_depth_tiles_and_only_on_the_published_set";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let channel = depth_section(vec![(4, 3, ramp_tile(0.25), ramp_tile(2.25))]);
    let mut world = load_world();
    renderer.normalize_world_uvs(&mut world);
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    let [unpublished, published] = [(); 2].map(|()| {
        let geometry = LevelGeometry {
            mover_probe_channel: Some(&channel),
            ..level_world_to_geometry(&world, &materials)
        };
        let set = renderer
            .build_level_set(&geometry, Default::default())
            .expect("the streamed set builds");
        renderer.publish_level_set(set, PreviousLevelSet::KeepResident);
        set
    });
    let written = |renderer: &Renderer| {
        [unpublished, published].map(|set| {
            let level = renderer.level_set(set).unwrap();
            level
                .sh_volume_resources
                .mover_channel
                .depth_tiles_written()
        })
    };
    renderer.set_mover_travel(&[MoverTravel {
        mover_id: 4,
        t: 1.0,
    }]);
    let manifest = world.sh_stream_manifest().unwrap();
    for set in [unpublished, published] {
        let batch = ShDrainBatch {
            generation: 1,
            content_tag: manifest.content_tag(),
            target_reset: Some(vec![0]),
            ..ShDrainBatch::default()
        };
        renderer.drain_sh_residency(set, batch).expect("SH drains");
    }
    assert_eq!(written(&renderer), [0, 0], "a drain writes no live tile");
    crate::render::level_resource_set_tests::capture(&mut renderer, true);
    assert_eq!(
        written(&renderer),
        [0, 1],
        "the frame writes its own level's"
    );
}

/// The drain runs ahead of the frame call, whose CPU stages start clear: its
/// time still reads under the frame's SH stage.
#[test]
fn a_drain_ahead_of_the_frame_counts_in_that_frames_sh_stage() {
    use crate::render::cpu_stages::RenderStage;
    let test = "a_drain_ahead_of_the_frame_counts_in_that_frames_sh_stage";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let published = sets.published;
    let frame_sh = |renderer: &Renderer| {
        let stages = renderer.cpu_stages();
        stages.value(RenderStage::ShDrain).unwrap_or(0)
    };
    sets.renderer
        .set_cpu_timing(postretro_stage_timing::TimingGate::ON);
    sets.drain_sh(published, true, &[0]);
    let drained = sets.renderer.drain_cpu.value(RenderStage::ShDrain).unwrap();
    assert!(drained > 0);
    crate::render::level_resource_set_tests::capture(&mut sets.renderer, true);
    assert!(frame_sh(&sets.renderer) >= drained);
    crate::render::level_resource_set_tests::capture(&mut sets.renderer, true);
    assert!(
        frame_sh(&sets.renderer) < drained,
        "one frame's, never the next one's too"
    );
}
