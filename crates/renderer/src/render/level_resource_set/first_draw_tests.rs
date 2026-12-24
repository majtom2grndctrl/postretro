//! SH settled on an unpublished set and first drawn at its publish: the
//! renderer promotes the settle set ahead of any compose on that set alone,
//! and a frame with no surface leaves its rows to the next.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use postretro_level_loader::{PreparedShCluster, ShDrainBatch, ShStreamManifest};
use postretro_render_data::material::TextureMaterial;
use postretro_visibility::{CameraCullVisibility, VisibilityPath, VisibleCells};

use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::level_resource_set_tests::{CLEAR, capture};
use crate::render::{
    FrameScene, LevelSetId, PreviousLevelSet, Renderer, ShLanding, ShSampleRegionSets,
    level_world_to_geometry,
};

/// Builds a set of the nine-cluster level, unpublished.
fn build(renderer: &mut Renderer) -> (LevelSetId, std::sync::Arc<ShStreamManifest>) {
    let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
    let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = world.sh_stream_manifest().expect("SH streams").clone();
    renderer.normalize_world_uvs(&mut world);
    let payloads = world.take_gpu_lighting_payloads();
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    let set = renderer
        .build_level_set(&level_world_to_geometry(&world, &materials), payloads)
        .expect("the streamed set builds");
    (set, manifest)
}

/// Clusters 0 and 1 installed on `set` in one drain and offered as its settle
/// set, then a drain that may promote them: what became sampleable.
fn settle(renderer: &mut Renderer, set: LevelSetId, manifest: &ShStreamManifest) -> Vec<u32> {
    renderer
        .set_capture_sh_landing(set, ShLanding::Whole)
        .expect("it streams SH");
    let content_tag = manifest.content_tag();
    let generation = 1;
    let ready = [0, 1]
        .into_iter()
        .map(|cluster| {
            let chunk = manifest.read_and_decode_cluster(cluster).unwrap();
            PreparedShCluster {
                verdict: renderer.check_sh_chunk(set, &chunk),
                generation,
                content_tag,
                chunk,
            }
        })
        .collect();
    let promote = || ShDrainBatch {
        generation,
        content_tag,
        settle: vec![0, 1],
        ..ShDrainBatch::default()
    };
    let install = ShDrainBatch {
        target_reset: Some(vec![0b11]),
        mandatory: vec![0, 1],
        ready,
        ..promote()
    };
    let installed = renderer
        .drain_sh_residency(set, install)
        .expect("SH drains");
    assert_eq!(installed.installed, [0, 1]);
    let promoted = renderer
        .drain_sh_residency(set, promote())
        .expect("SH drains");
    promoted.sampleable
}

/// The indirect rows the last recorded compose of the published set covered.
fn rows_composed(renderer: &Renderer) -> u64 {
    let set = renderer.active_level_set().expect("a published set");
    let snapshot = renderer.sh_residency_snapshot(set).expect("it streams SH");
    snapshot.indirect_compose.rows_composed
}

/// The published set's rows the next compose owes.
fn owed_rows(renderer: &Renderer) -> Vec<u32> {
    let level = renderer.level();
    level.sh_streaming.as_ref().unwrap().owed_rows()
}

/// A windowed level frame whose surface acquire skips.
fn frame_with_no_surface(renderer: &mut Renderer) {
    let cells = VisibleCells::Culled(vec![0]);
    renderer.inject_acquire_failure_for_test();
    let result = renderer.render_frame_indirect(
        &mut postretro_ui::text::build_font_system(),
        CameraCullVisibility {
            cells: &cells,
            path: VisibilityPath::PrlPortal { walk_reach: 1 },
        },
        &[],
        &[],
        &[],
        ShSampleRegionSets {
            visible_cells: &cells,
            fog_cells: &[],
            movers: &[],
        },
        Some(0),
        glam::Mat4::IDENTITY,
        &[],
        1.0,
        CLEAR,
        FrameScene::World,
    );
    assert!(
        result.frame.expect("the frame runs").is_none(),
        "no surface"
    );
}

#[test]
fn only_an_unpublished_sets_settle_set_promotes_without_a_compose() {
    let test = "only_an_unpublished_sets_settle_set_promotes_without_a_compose";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (published, manifest) = build(&mut renderer);
    renderer.publish_level_set(published, PreviousLevelSet::KeepResident);
    let (unpublished, _) = build(&mut renderer);
    assert_eq!(settle(&mut renderer, unpublished, &manifest), [0, 1]);
    let promoted = settle(&mut renderer, published, &manifest);
    assert_eq!(promoted, [0u32; 0], "a published set composes first");
}

/// P25: the next frame that draws composes every owed row, cluster 1's out of
/// its view among them.
#[test]
fn a_frame_with_no_surface_leaves_the_settle_rows_to_the_next() {
    let test = "a_frame_with_no_surface_leaves_the_settle_rows_to_the_next";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (set, manifest) = build(&mut renderer);
    settle(&mut renderer, set, &manifest);
    renderer.publish_level_set(set, PreviousLevelSet::KeepResident);
    frame_with_no_surface(&mut renderer);
    assert_eq!(rows_composed(&renderer), 0, "nothing was recorded");
    let owed = owed_rows(&renderer).len();
    assert!(owed >= 2, "a row of each cluster is owed");
    capture(&mut renderer, true);
    assert_eq!(rows_composed(&renderer), owed as u64);
    assert_eq!(owed_rows(&renderer), [0u32; 0]);
}
