//! A held set's SH through whole frames: composed on frames that draw another
//! level, no level, or nothing at all, and handed to the frame that first
//! draws it with no row left to compose.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_loader::{PreparedShCluster, ShDrainBatch, ShStreamManifest};
use postretro_render_data::material::TextureMaterial;
use postretro_visibility::{CameraCullVisibility, VisibilityPath, VisibleCells};

use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::level_resource_set_tests::{CLEAR, capture, hash, world_less};
use crate::render::mover_channel::depth_test_support::{depth_section, ramp_tile};
use crate::render::renderer_held_compose::HeldFrame;
use crate::render::{
    FrameScene, LevelGeometry, LevelSetId, MoverTravel, PreviousLevelSet, Renderer,
    ShResidencySnapshot, ShSampleRegionSets, level_world_to_geometry,
};

/// Builds a set of the nine-cluster level, unpublished.
fn build(renderer: &mut Renderer) -> (LevelSetId, std::sync::Arc<ShStreamManifest>) {
    build_with(renderer, None)
}

/// [`build`], with movers that change its light.
fn build_with(
    renderer: &mut Renderer,
    mover_probe_channel: Option<&MoverProbeChannelSection>,
) -> (LevelSetId, std::sync::Arc<ShStreamManifest>) {
    let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
    let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = world.sh_stream_manifest().expect("SH streams").clone();
    renderer.normalize_world_uvs(&mut world);
    let payloads = world.take_gpu_lighting_payloads();
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    let geometry = LevelGeometry {
        mover_probe_channel,
        ..level_world_to_geometry(&world, &materials)
    };
    let set = renderer
        .build_level_set(&geometry, payloads)
        .expect("the streamed set builds");
    (set, manifest)
}

const GENERATION: u64 = 1;

/// `clusters` handed to `set`, the first of them opening its session.
fn install(
    renderer: &mut Renderer,
    set: LevelSetId,
    manifest: &ShStreamManifest,
    opens: bool,
    clusters: &[u32],
) {
    renderer.land_sh_synchronously(set).expect("it streams SH");
    let content_tag = manifest.content_tag();
    let ready = clusters
        .iter()
        .map(|&cluster| {
            let chunk = manifest.read_and_decode_cluster(cluster).unwrap();
            PreparedShCluster {
                verdict: renderer.check_sh_chunk(set, &chunk),
                generation: GENERATION,
                content_tag,
                chunk,
            }
        })
        .collect();
    let install = ShDrainBatch {
        generation: GENERATION,
        content_tag,
        target_reset: opens.then(|| vec![0b1_1111_1111]),
        mandatory: clusters.to_vec(),
        ready,
        ..ShDrainBatch::default()
    };
    let installed = renderer
        .drain_sh_residency(set, install)
        .expect("SH drains");
    assert_eq!(installed.installed, clusters);
}

/// A drain that may promote what composed: what became sampleable.
fn promote(renderer: &mut Renderer, set: LevelSetId, manifest: &ShStreamManifest) -> Vec<u32> {
    let batch = ShDrainBatch {
        generation: GENERATION,
        content_tag: manifest.content_tag(),
        ..ShDrainBatch::default()
    };
    let promoted = renderer.drain_sh_residency(set, batch).expect("SH drains");
    promoted.sampleable
}

fn light(renderer: &mut Renderer, set: LevelSetId) {
    let lit = renderer.set_held_level_light(set, 0.5, &[]);
    lit.expect("the set is resident");
}

fn snapshot(renderer: &Renderer, set: LevelSetId) -> ShResidencySnapshot {
    renderer.sh_residency_snapshot(set).expect("it streams SH")
}

/// The indirect rows the last recorded compose of `set` covered.
fn rows_composed(renderer: &Renderer, set: LevelSetId) -> u64 {
    snapshot(renderer, set).indirect_compose.rows_composed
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
        FrameScene::World(&Default::default()),
    );
    assert!(
        result.frame.expect("the frame runs").is_none(),
        "no surface"
    );
}

/// A frame that draws the published level, one that shows no world, and one
/// whose surface acquire skipped.
type HeldFrameKind = fn(&mut Renderer);

const EVERY_FRAME: [(&str, HeldFrameKind); 4] = [
    ("a level frame", |renderer| {
        capture(renderer, true);
    }),
    ("a frame showing no world", |renderer| {
        capture(renderer, false);
    }),
    ("a loading frame", |renderer| {
        world_less(renderer, &mut postretro_ui::text::build_font_system());
    }),
    ("no surface", frame_with_no_surface),
];

/// The running level's own travel names the same mover elsewhere. A drawn frame
/// that finds the held set's movers where they lit it sees none moved.
#[test]
fn every_kind_of_frame_composes_a_held_set_from_its_own_movers() {
    let test = "every_kind_of_frame_composes_a_held_set_from_its_own_movers";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let channel = depth_section(vec![(4, 3, ramp_tile(0.25), ramp_tile(2.25))]);
    let at = |t| [MoverTravel { mover_id: 4, t }];
    let (running, _) = build_with(&mut renderer, Some(&channel));
    renderer.publish_level_set(running, PreviousLevelSet::KeepResident);
    renderer.set_mover_travel(&at(1.0));
    for (kind, frame) in EVERY_FRAME {
        let (held, manifest) = build_with(&mut renderer, Some(&channel));
        install(&mut renderer, held, &manifest, true, &[0, 1]);
        frame(&mut renderer);
        assert!(
            promote(&mut renderer, held, &manifest).is_empty(),
            "{kind}: nothing said what lights the set"
        );
        let lit = renderer.set_held_level_light(held, 0.5, &at(0.25));
        lit.expect("the set is resident");
        frame(&mut renderer);
        let composed = snapshot(&renderer, held);
        assert!(composed.first_time_row_passes >= 2, "{kind}");
        assert_eq!(composed.rows_left_waiting, 0, "{kind}");
        assert_eq!(promote(&mut renderer, held, &manifest), [0, 1], "{kind}");
        let level = renderer.level_set_mut(held).unwrap();
        let movers = &mut level.sh_volume_resources.mover_channel;
        for (t, moved) in [(0.25, 0), (1.0, 1)] {
            movers.set_states(&at(t));
            assert_eq!(movers.observe_t_changes().len(), moved, "{kind}, {t}");
        }
        assert!(renderer.release_level_set(held));
    }
}

#[test]
fn a_held_set_composes_at_the_last_clock_it_was_told_until_it_is_published() {
    let test = "a_held_set_composes_at_the_last_clock_it_was_told_until_it_is_published";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (set, _) = build(&mut renderer);
    let clock = |renderer: &Renderer| {
        let light = renderer.level_set(set).unwrap().held_light.as_ref();
        light.map(|light| light.time)
    };
    for time in [0.5, 0.75] {
        renderer.set_held_level_light(set, time, &[]).unwrap();
        assert_eq!(clock(&renderer), Some(time));
    }
    renderer.publish_level_set(set, PreviousLevelSet::Retire);
    light(&mut renderer, set);
    assert_eq!(clock(&renderer), None, "its own frames light it");
    renderer.release_level_resources();
}

/// A held set may take more of a frame that has no level to draw.
#[test]
fn a_frame_is_a_running_levels_only_where_it_draws_one() {
    let test = "a_frame_is_a_running_levels_only_where_it_draws_one";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let poses = Default::default();
    let world = FrameScene::World(&poses);
    assert_eq!(renderer.held_frame(world), HeldFrame::WorldLess);
    let (running, _) = build(&mut renderer);
    renderer.publish_level_set(running, PreviousLevelSet::Retire);
    assert_eq!(renderer.held_frame(world), HeldFrame::BesideWorld);
    assert_eq!(renderer.held_frame(FrameScene::Empty), HeldFrame::WorldLess);
    renderer.release_level_resources();
}

/// P25: after a settled publish no frame has a row to compose, with a surface
/// or without; after an unsettled one, the first frame that draws takes none
/// of the rows left, and the next does.
#[test]
fn a_first_drawn_frame_composes_no_row_for_the_first_time() {
    let test = "a_first_drawn_frame_composes_no_row_for_the_first_time";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    for settled in [true, false] {
        let (set, manifest) = build(&mut renderer);
        light(&mut renderer, set);
        install(&mut renderer, set, &manifest, true, &[0, 1]);
        capture(&mut renderer, false);
        assert_eq!(promote(&mut renderer, set, &manifest), [0, 1]);
        if !settled {
            install(&mut renderer, set, &manifest, false, &[5]);
        }
        renderer.publish_level_set(set, PreviousLevelSet::Retire);
        frame_with_no_surface(&mut renderer);
        capture(&mut renderer, true);
        let drawn = snapshot(&renderer, set);
        assert_eq!(drawn.first_time_row_passes, 0, "settled {settled}");
        assert_eq!(drawn.rows_left_waiting == 0, settled);
        assert_eq!(rows_composed(&renderer, set), 0, "nothing composed");
        assert!(promote(&mut renderer, set, &manifest).is_empty());
        capture(&mut renderer, true);
        let later = snapshot(&renderer, set);
        assert_eq!(later.first_time_row_passes > 0, !settled);
        let promoted = promote(&mut renderer, set, &manifest);
        assert_eq!(promoted, if settled { vec![] } else { vec![5] });
    }
}

/// The running level streams a cluster in with and without a held set
/// composing beside it.
#[test]
fn a_held_set_changes_neither_the_running_levels_rows_nor_its_frames() {
    let test = "a_held_set_changes_neither_the_running_levels_rows_nor_its_frames";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let [alone, beside] = [false, true].map(|beside| {
        let (running, manifest) = build(&mut renderer);
        renderer.publish_level_set(running, PreviousLevelSet::KeepResident);
        let held = beside.then(|| {
            let (held, manifest) = build(&mut renderer);
            install(&mut renderer, held, &manifest, true, &[0, 1, 2, 3]);
            light(&mut renderer, held);
            (held, manifest)
        });
        let mut frames = Vec::new();
        for (at, clusters) in [&[4][..], &[1, 2], &[0], &[]].into_iter().enumerate() {
            install(&mut renderer, running, &manifest, at == 0, clusters);
            let hash = hash(&capture(&mut renderer, true));
            let level = renderer.level_set(running).unwrap();
            let state = level.sh_streaming.as_ref().unwrap();
            frames.push((state.planned_rows_for_test(), hash));
        }
        if let Some((held, manifest)) = held {
            let settled = promote(&mut renderer, held, &manifest);
            assert_eq!(settled, [0, 1, 2, 3], "control: it composed");
            assert!(renderer.release_level_set(held));
        }
        assert!(renderer.release_level_set(running));
        frames
    });
    assert!(alone.iter().any(|(rows, _)| !rows[0].is_empty()));
    assert_eq!(alone, beside);
}

#[test]
fn a_held_compose_records_after_the_running_levels_passes() {
    let sources = [
        include_str!("../renderer_render_frame.rs"),
        include_str!("../renderer_timed_frame.rs"),
        include_str!("../renderer_capture.rs"),
        include_str!("../renderer_world_less_capture.rs"),
    ];
    for (file, source) in sources.iter().enumerate() {
        let source = source.split("#[cfg(test)]\nmod ").next().unwrap();
        let scene: Vec<_> = source.match_indices("self.record_scene_passes(").collect();
        let held: Vec<_> = source
            .match_indices("self.record_held_sh_compose(")
            .collect();
        let after = |&(at, _): &(usize, &str)| held.iter().any(|&(held, _)| held > at);
        assert!(!scene.is_empty() && scene.iter().all(after), "file {file}");
    }
}
