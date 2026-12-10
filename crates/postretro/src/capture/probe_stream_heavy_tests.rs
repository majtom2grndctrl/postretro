// Probe streaming on the compiled uncapped glossy `stress-warren-mini`, through capture's
// offscreen frames: at a pose whose drawn probes fit the world pool, the capture preload
// makes the view's settle set resident with nothing refused, and the streamed capture equals
// the all-resident capture pixel for pixel.
// Compile the map per its README and run with
// `GLOSSY_STRESS_PRL=<absolute path to stress-warren-mini-glossy.prl>
// POSTRETRO_SH_STREAMING=sync-proof POSTRETRO_REQUIRE_GPU=1`,
// `--features capture -- --ignored probe_stream_heavy_tests --test-threads=1`.
// See: context/lib/rendering_pipeline.md §4, §7.8

use glam::Vec3;
use postretro_level_format::reflection_probes::ReflectionProbeClass::World;
use postretro_level_loader::ReflectionProbeStreamingMode::{AllResident, Stream};

use super::prepared::PreparedCapture;
use super::scene::{CaptureScene, parse_scene};
use crate::session::probe_residency::stress_heavy_tests::{stress_prl, world_fit_sets};
use crate::session::probe_residency::{ProbeLevelData, ProbeLevelView};
use crate::streaming::cluster_hints::decode_level_hints;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn scene(eye: Vec3, yaw_deg: f32) -> CaptureScene {
    let scene = serde_json::json!({
        "map": stress_prl(),
        "camera": {
            "position": eye.to_array(),
            "yaw_deg": yaw_deg,
            "pitch_deg": -15.0,
            "fov_deg": 90.0
        },
        "resolution": [WIDTH, HEIGHT],
        "output": "unused.png",
    });
    parse_scene(&scene.to_string()).expect("the scene parses")
}

/// Camera cells by descending world fit set, each with its box centre when
/// the locator places that centre in the cell.
fn poses() -> Vec<(u32, usize, Vec3)> {
    let world =
        postretro_level_loader::load_prl_with_reflection_probe_streaming(&stress_prl(), Stream)
            .expect("the stress map loads");
    let view = ProbeLevelView::of(&world).expect("a streamed probe level");
    let hints = decode_level_hints(world.cluster_directory()).unwrap();
    let tables = ProbeLevelData::build(view, hints.as_deref())
        .unwrap()
        .tables;
    let mut cells: Vec<(u32, usize, Vec3)> = world_fit_sets(&world, &tables)
        .into_iter()
        .filter_map(|(cell, fit)| {
            let (min, max) = world.cell_bounds(cell as usize)?;
            let centre = (min + max) * 0.5;
            (world.locate_cell(centre) == cell as usize).then_some((cell, fit.len(), centre))
        })
        .collect();
    cells.sort_by_key(|&(cell, fit, _)| (std::cmp::Reverse(fit), cell));
    cells
}

/// RGBA pixels that differ between two frames of one size.
fn differing_pixels(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count()
}

#[test]
#[ignore = "needs GLOSSY_STRESS_PRL, POSTRETRO_SH_STREAMING=sync-proof and a GPU adapter"]
fn a_streamed_stress_capture_settles_its_view_and_equals_the_all_resident_capture() {
    let mut proved = 0;
    for (cell, fit, eye) in poses().into_iter().take(8) {
        for yaw in [0.0, 90.0, 180.0, 270.0] {
            let scene = scene(eye, yaw);
            let mut streamed = PreparedCapture::prepare_in_probe_mode(&scene, Stream)
                .expect("the streamed capture prepares");
            let preload = streamed
                .probe_residency()
                .streamed
                .expect("the level's probes stream");
            if preload.refused.world != 0 || preload.installed.world == 0 {
                continue;
            }
            let report = streamed
                .reflection_probe_residency_report()
                .expect("a full renderer reports");
            let pool = report.pool(World).expect("a world pool");
            assert_eq!(pool.resident as usize, preload.installed.world);
            assert_eq!(preload.installed.world, preload.settle_set.world);
            let streamed_frame = streamed.capture_frame().expect("the streamed frame");
            drop(streamed);

            let mut resident = PreparedCapture::prepare_in_probe_mode(&scene, AllResident)
                .expect("the all-resident capture prepares");
            assert!(resident.probe_residency().streamed.is_none());
            let resident_report = resident.reflection_probe_residency_report().unwrap();
            assert_eq!(resident_report.mode, Some(AllResident));
            let resident_frame = resident.capture_frame().expect("the all-resident frame");
            let differing = differing_pixels(&streamed_frame, &resident_frame);
            eprintln!(
                "[probe stream] cell {cell} (world fit set {fit}) yaw {yaw}: settle set {}, \
                 installed {} of {} slots, refused 0; all-resident {} slots; {differing} pixel(s) \
                 differ",
                preload.settle_set.world,
                preload.installed.world,
                pool.slots,
                resident_report.pool(World).unwrap().slots,
            );
            assert_eq!(
                differing, 0,
                "cell {cell} yaw {yaw}: the streamed capture equals the all-resident one"
            );
            drop(resident);
            // Not vacuous: the same pose with no probe resident draws its
            // glossy faces unbound, and so differs.
            let mut unbound = PreparedCapture::prepare_streamed_without_probes(&scene)
                .expect("the control capture prepares");
            let unbound_frame = unbound.capture_frame().expect("the control frame");
            let reflected = differing_pixels(&unbound_frame, &resident_frame);
            eprintln!("[probe stream]   {reflected} pixel(s) draw a probe reflection at that pose");
            assert!(
                reflected > 0,
                "cell {cell} yaw {yaw}: the pose shows reflections"
            );
            proved += 1;
        }
        if proved >= 4 {
            break;
        }
    }
    assert!(proved > 0, "no pose drew probes that fit the pool");
}
