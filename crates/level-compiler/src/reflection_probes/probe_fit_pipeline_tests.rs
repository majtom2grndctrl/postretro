// The per-cell fit through the production pipeline on two rooms joined by a doorway: id 51, the runtime cells and the pins reach the probe stage, the section stores the relation and bounds, a lowered ceiling drops through the fit, and the Build Summary names each class's bound and pool bytes.
// See: context/lib/resource_management.md §5.3 · build_pipeline.md §Compiler pipeline step 14

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use log::Level;
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_test_log_capture::LogCapture;

use super::capture_exclusion_test_fixtures::{CEILING_TEXTURE, FLOOR_TEXTURE, WALL_TEXTURE};
use super::placement_test_fixtures::{entity, fluid, textured_box_brush};
use super::section_tap::{arm_section_tap, take_section_tap};
use super::{ClassCeilings, ProbePoolReport};
use crate::pipeline::StageId;
use crate::reporter::{BuildSummary, PlainReporter, Reporter, StageProgress};

/// The plain reporter, keeping the details of the summary it finalizes.
struct KeepDetails {
    plain: PlainReporter,
    details: Mutex<Vec<String>>,
}

impl Reporter for KeepDetails {
    fn begin_stage(&self, id: StageId) {
        self.plain.begin_stage(id);
    }
    fn begin_background_stage(&self, id: StageId) {
        self.plain.begin_background_stage(id);
    }
    fn declare_progress(&self, id: StageId, progress: StageProgress) {
        self.plain.declare_progress(id, progress);
    }
    fn finish_stage(&self, id: StageId) {
        self.plain.finish_stage(id);
    }
    fn skip_stage(&self, id: StageId) {
        self.plain.skip_stage(id);
    }
    fn finalize(&self, summary: BuildSummary) {
        *self.details.lock().unwrap() = summary.details.clone();
        self.plain.finalize(summary);
    }
    fn finalize_failure(&self) {
        self.plain.finalize_failure();
    }
}

/// Two 256 u rooms along map x, sealed, joined by a doorway in the wall
/// between them; a pool in each, the east one the smaller; a light in each.
fn two_rooms() -> String {
    let w = 16.0;
    let (x0, x1, y0, y1, z0, z1) = (-128.0, 400.0, -128.0, 128.0, 0.0, 128.0);
    let mut world = vec![
        textured_box_brush(
            [x0 - w, y0 - w, z0 - w],
            [x1 + w, y1 + w, z0],
            FLOOR_TEXTURE,
        ),
        textured_box_brush(
            [x0 - w, y0 - w, z1],
            [x1 + w, y1 + w, z1 + w],
            CEILING_TEXTURE,
        ),
        textured_box_brush([x0 - w, y0 - w, z0], [x0, y1 + w, z1], WALL_TEXTURE),
        textured_box_brush([x1, y0 - w, z0], [x1 + w, y1 + w, z1], WALL_TEXTURE),
        textured_box_brush([x0, y0 - w, z0], [x1, y0, z1], WALL_TEXTURE),
        textured_box_brush([x0, y1, z0], [x1, y1 + w, z1], WALL_TEXTURE),
    ];
    // The dividing wall at x 128..144, a doorway at y −32..32 under 96 u.
    world.extend([
        textured_box_brush([128.0, y0, z0], [144.0, -32.0, z1], WALL_TEXTURE),
        textured_box_brush([128.0, 32.0, z0], [144.0, y1, z1], WALL_TEXTURE),
        textured_box_brush([128.0, -32.0, 96.0], [144.0, 32.0, z1], WALL_TEXTURE),
    ]);
    let pool = |min: [f64; 3], max: [f64; 3]| {
        fluid("water", &[textured_box_brush(min, max, "test/water")])
    };
    let light = |x: f64| {
        entity(
            "light",
            &format!(
                "\"origin\" \"{x} 0 112\"\n\"light\" \"300\"\n\"_falloff_range\" \"256\"\n\"_light_size\" \"0\""
            ),
            &[],
        )
    };
    let mut all = vec![entity("worldspawn", "", &world)];
    all.extend([
        pool([-96.0, -96.0, 0.0], [64.0, 96.0, 16.0]),
        pool([208.0, -32.0, 0.0], [272.0, 32.0, 16.0]),
        light(0.0),
        light(272.0),
    ]);
    all.join("\n") + "\n"
}

/// One in-process cold build of `map` under `ceilings`: the probe stage's
/// section and the Build Summary's details.
fn build(
    root: &Path,
    map: &Path,
    ceilings: ClassCeilings,
) -> (ReflectionProbesSection, Vec<String>) {
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let argv = [
        map.to_string_lossy().into_owned(),
        "--baked-root".to_owned(),
        path("baked"),
        "-o".to_owned(),
        path("out.prl"),
        "--no-cache".to_owned(),
    ];
    let mut args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    args.reflection_probe_ceilings = ceilings;
    let reporter = Arc::new(KeepDetails {
        plain: PlainReporter::new(Instant::now(), crate::logger::LogSink::default()),
        details: Mutex::new(Vec::new()),
    });
    arm_section_tap();
    crate::pipeline::lightmap_stage::with_reach_verify(false, || {
        crate::pipeline::run(
            &args,
            None,
            Instant::now(),
            reporter.clone(),
            Arc::new(crate::governor::Governor::new(4, false)),
        )
    })
    .expect("the map compiles");
    let tapped = take_section_tap()
        .expect("the build reached the probe stage")
        .expect("the map keeps probes");
    let section =
        ReflectionProbesSection::from_bytes(&tapped.bytes).expect("the stage's section decodes");
    let details = reporter.details.lock().unwrap().clone();
    (section, details)
}

fn pool_line(details: &[String]) -> &str {
    details
        .iter()
        .find(|line| line.starts_with("Reflection probe pool memory:"))
        .expect("the Build Summary names the probe pools")
}

// AC 1, AC 6, AC 10 through the pipeline: the two rooms' id 51 is usable,
// so the fit replaces the level cap. At the production ceilings both pools
// keep, the relation is baked and the water bound is the camera cells'
// largest water set; under a water ceiling of one the east room's smaller
// pool drops through the fit, warning once. The Build Summary names each
// class's bound and the bytes the runtime's sizing allocates for it.
#[test]
fn the_pipeline_fits_probes_over_id51_and_reports_the_pools() {
    let root = tempfile::tempdir().unwrap();
    let map = root.path().join("two_rooms.map");
    std::fs::write(&map, two_rooms()).unwrap();

    let (section, details) = build(root.path(), &map, ClassCeilings::PRODUCTION);
    assert_eq!(section.probes.len(), 2);
    assert!(
        !section.relation.is_empty(),
        "a usable id 51 bakes the relation"
    );
    assert!(
        (0..2).all(|p| !section.relation.cells_of(p).is_empty()),
        "every kept probe lists a cell"
    );
    assert_eq!(section.world_pool_bound, 0, "no world-face probe");
    // The rooms are close: every camera cell's id-51 list reaches both.
    let bound = section.water_pool_bound;
    assert_eq!(bound, 2, "water bound");
    let report = ProbePoolReport::of(Some(&section));
    let ProbePoolReport::Streamed { water, world, .. } = &report else {
        panic!("a usable id 51 streams: {report:?}");
    };
    assert_eq!((world.slots, world.bytes), (0, 0));
    let line = pool_line(&details);
    assert_eq!(line, report.lines()[0]);
    assert!(
        line.contains(&format!("water bound {bound} of 2 probe(s)"))
            && line.contains(&format!("({} B)", water.bytes)),
        "{line}"
    );

    let logs = LogCapture::start();
    let (lowered, details) = build(
        root.path(),
        &map,
        ClassCeilings {
            water: 1,
            ..ClassCeilings::PRODUCTION
        },
    );
    logs.assert_logged_once(Level::Warn, "1 derived water probe(s) dropped");
    assert_eq!(
        lowered.probes.len(),
        1,
        "the east room's smaller pool drops"
    );
    assert_eq!(lowered.water_pool_bound, 1);
    assert!(
        pool_line(&details).contains("water bound 1 of 1 probe(s)"),
        "{details:?}"
    );
}
