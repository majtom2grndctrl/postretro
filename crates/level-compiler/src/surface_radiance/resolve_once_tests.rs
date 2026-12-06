// Recorded SH rays resolve once per build: resolve counts cold and warm, the resolved
// form held through the later bounces and freed when they end, and the observed later-bounce
// peak against the SH base gate's prediction, alone in its process.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · context/lib/testing_guide.md §Resource bounds

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use postretro_sim::alloc_probe::{PeakWindow, run_alone_in_process};

use super::bounce::{BOUNCE_RAYS_PER_PATCH, DEFAULT_BOUNCE_FILL};
use super::patches::PatchSet;
use super::ray_record::{
    RESOLVED_KIND, ResolvedPatchRays, ResolvedRay, RetraceReason, StageRecords,
};
use super::ray_record_test_fixtures::{
    SPACING, bake_with, copy_cache, layout, lights, ray_ctx, room, tinted,
};
use super::stage_events::{self, LATER_BOUNCES_DONE, LATER_BOUNCES_START};
use super::test_scene::Scene;
use super::{RecordOutcome, ShBase, ShBaseWorkingSetProjection, plan_sh_base};
use crate::bake_counters::counted;
use crate::cache::{RayRecordVerdict, StageCache};
use crate::live_bytes::{live_of, measured};
use crate::map_data::MapLight;
use crate::sh_bake::{RAYS_PER_PROBE, animation_table_bytes, static_light_refs};

/// Every later-bounce patch ray and every valid probe's gather ray of a
/// bake of `lights` over `scene`.
fn ray_counts(scene: &Scene, lights: &[MapLight]) -> (u64, u64) {
    let patches = PatchSet::build(&scene.geometry).len() as u64;
    let valid = layout(scene, lights)
        .validity
        .iter()
        .filter(|&&v| v != 0)
        .count() as u64;
    (
        patches * u64::from(BOUNCE_RAYS_PER_PATCH),
        valid * u64::from(RAYS_PER_PROBE),
    )
}

/// What the SH base gate predicts for `lights` over `scene` on this
/// thread's pool.
fn predicted(scene: &Scene, lights: &[MapLight]) -> ShBaseWorkingSetProjection {
    scene.with_ctx(lights, |ctx| {
        plan_sh_base(
            &scene.geometry,
            &static_light_refs(ctx),
            animation_table_bytes(ctx.animated_lights, ctx.total_light_count),
            SPACING,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced")
        .1
    })
}

fn assert_equals_cold(warm: &ShBase, scene: &Scene, lights: &[MapLight], case: &str) {
    let (cold, _) = bake_with(scene, lights, None, RayRecordVerdict::Fits);
    assert_eq!(warm.section, cold.section, "{case}: id 34 equals cold");
    assert_eq!(
        warm.depth_tiles, cold.depth_tiles,
        "{case}: id 59 equals cold"
    );
}

fn open(dir: &std::path::Path) -> StageCache {
    StageCache::new(dir).expect("cache")
}

/// Rays a pass judged from a baseline record: re-evaluated, or found to
/// cross changed geometry after re-evaluating. Each judge resolves once.
fn judged(counts: &super::ray_record::RayCounts) -> u64 {
    counts.reevaluated + counts.traced_for(RetraceReason::Crossing)
}

fn traced(counts: &super::ray_record::RayCounts) -> u64 {
    counts.traced.iter().sum()
}

// S1. Each recorded (sample, ray) resolves at most once per build, across
// every later bounce and the probe gather, and traces at most once. Cold
// into an empty cache, every ray traces once and none resolves (the later
// bounces read what the first traced, not their chunks). On a light edit,
// every ray resolves from its record exactly once: as many resolves as rays,
// and every ray needs one, and none traces. On a brush edit, resolves are
// exactly the rays judged from a record, each once, and traces exactly the
// rays the first pass names. Each build equals cold.
#[test]
fn each_recorded_ray_resolves_at_most_once_per_build_cold_and_warm() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let edited = room(1.3, &[], &[]);
    let (patch_rays, probe_rays) = ray_counts(&base, &lights);
    assert!(patch_rays > 0 && probe_rays > 0);
    let seeded = tempfile::tempdir().expect("cache dir");

    let ((cold, records), counts) = counted(4, || {
        bake_with(
            &base,
            &lights,
            Some(&open(seeded.path())),
            RayRecordVerdict::Fits,
        )
    });
    assert_eq!(
        records.outcome,
        RecordOutcome::Recorded {
            exact: false,
            baseline: false
        }
    );
    assert_eq!(counts.record_resolves, 0, "cold: no record resolves");
    assert_eq!(
        counts.bounce_rays, patch_rays,
        "cold: each patch ray traces once, not once per later bounce"
    );
    assert_eq!(counts.gather_rays, probe_rays, "cold: each probe ray once");
    assert_eq!(records.patch.later_traced, 0);
    assert_equals_cold(&cold, &base, &lights, "cold");

    let tint = tinted(&lights, 0.4);
    let dir = copy_cache(seeded.path());
    let ((warm, records), counts) = counted(4, || {
        bake_with(
            &base,
            &tint,
            Some(&open(dir.path())),
            RayRecordVerdict::Fits,
        )
    });
    assert_eq!(
        records.outcome,
        RecordOutcome::Recorded {
            exact: true,
            baseline: true
        }
    );
    assert_eq!(records.patch.reevaluated, patch_rays);
    assert_eq!(records.probe.reevaluated, probe_rays);
    assert_eq!(
        counts.record_resolves,
        patch_rays + probe_rays,
        "light edit: every recorded ray resolves exactly once"
    );
    assert_eq!(counts.bounce_rays, 0, "light edit: no patch ray traces");
    assert_eq!(counts.gather_rays, 0, "light edit: no probe ray traces");
    assert_equals_cold(&warm, &base, &tint, "light edit");

    let dir = copy_cache(seeded.path());
    let ((warm, records), counts) = counted(4, || {
        bake_with(
            &edited,
            &lights,
            Some(&open(dir.path())),
            RayRecordVerdict::Fits,
        )
    });
    let (edited_patch_rays, edited_probe_rays) = ray_counts(&edited, &lights);
    assert!(
        records.patch.traced_for(RetraceReason::Crossing) > 0,
        "the brush edit crosses recorded patch rays: {records:?}"
    );
    assert_eq!(
        counts.record_resolves,
        judged(&records.patch) + judged(&records.probe),
        "brush edit: one resolve per judged ray"
    );
    assert_eq!(counts.bounce_rays, traced(&records.patch));
    assert_eq!(counts.gather_rays, traced(&records.probe));
    // Every ray is answered at its first pass: judged, traced unjudged, or
    // both for a crossing; never again.
    assert_eq!(
        judged(&records.patch) + traced(&records.patch)
            - records.patch.traced_for(RetraceReason::Crossing),
        edited_patch_rays
    );
    assert_eq!(
        judged(&records.probe) + traced(&records.probe)
            - records.probe.traced_for(RetraceReason::Crossing),
        edited_probe_rays
    );
    assert_equals_cold(&warm, &edited, &lights, "brush edit");
}

/// Run a bake of `lights` over `scene` through `cache` on a measured pool,
/// and return the resolved form's live bytes at each later-bounce event
/// and the run's ledger report.
fn resolved_at_events(
    scene: &Scene,
    lights: &[MapLight],
    cache: Option<&StageCache>,
) -> (Vec<(String, u64)>, crate::live_bytes::Report) {
    measured(4, || {
        let seen: Rc<RefCell<Vec<(String, u64)>>> = Rc::default();
        let heard = Rc::clone(&seen);
        stage_events::with_hook(
            move |event| {
                if event == LATER_BOUNCES_START || event == LATER_BOUNCES_DONE {
                    heard
                        .borrow_mut()
                        .push((event.to_owned(), live_of(RESOLVED_KIND)));
                }
            },
            || bake_with(scene, lights, cache, RayRecordVerdict::Fits),
        );
        stage_events::take();
        seen.take()
    })
}

// S1. The resolved form is held through the later bounces, at its whole
// predicted size: the gate's term prices exactly what the bake holds. It is
// absent before they start and freed when they end, before the probe
// gather, cold and warm. Without a cache there are no records and so no
// resolved form, though the gate prices it all the same.
#[test]
fn the_resolved_form_is_held_through_the_later_bounces_and_freed_when_they_end() {
    let lights = lights();
    let base = room(1.0, &[], &[]);
    let expected = predicted(&base, &lights).resolved_ray_bytes;
    let (patch_rays, _) = ray_counts(&base, &lights);
    assert!(
        expected >= patch_rays * 8,
        "{expected} for {patch_rays} rays"
    );
    let seeded = tempfile::tempdir().expect("cache dir");
    let warm = copy_cache(seeded.path());
    let cases: [(&str, &[MapLight], Option<StageCache>); 3] = [
        ("cold", &lights, Some(open(seeded.path()))),
        ("light edit", &tinted(&lights, 0.4), Some(open(warm.path()))),
        ("no cache", &lights, None),
    ];
    for (case, case_lights, cache) in &cases {
        let (events, report) = resolved_at_events(&base, case_lights, cache.as_ref());
        assert_eq!(
            events,
            [
                (LATER_BOUNCES_START.to_owned(), 0),
                (LATER_BOUNCES_DONE.to_owned(), 0)
            ],
            "{case}: none before the later bounces, freed when they end"
        );
        let held = report.high_water.get(RESOLVED_KIND).copied().unwrap_or(0);
        if cache.is_some() {
            assert_eq!(held, expected, "{case}: held whole, as priced");
        } else {
            assert_eq!(held, 0, "{case}: no records, no resolved form");
        }
        assert_eq!(report.live_at_end, 0, "{case}: nothing outlives the stage");
    }
}

/// Run `bake` and return the most live bytes the process reached above the
/// live bytes when the later bounces started, until they ended: an
/// allocator window opened and read at the stage's own events.
fn later_bounce_peak(bake: impl FnOnce()) -> (usize, usize) {
    let window: Rc<RefCell<Option<PeakWindow>>> = Rc::default();
    let reading: Rc<Cell<Option<(usize, usize)>>> = Rc::default();
    let (open_at, read_at) = (Rc::clone(&window), Rc::clone(&reading));
    stage_events::with_hook(
        move |event| {
            if event == LATER_BOUNCES_START {
                *open_at.borrow_mut() = Some(PeakWindow::open());
            } else if event == LATER_BOUNCES_DONE {
                let window = open_at.borrow_mut().take().expect("opened at the start");
                read_at.set(Some((window.peak_above_open(), window.live_at_open())));
            }
        },
        bake,
    );
    stage_events::take();
    reading.get().expect("the later bounces ran")
}

// S1. Under the counting allocator, alone in its process, the most the
// process holds during the later bounces above what it held as they began
// stays inside the SH base gate's later-bounce phase less the summed
// radiance and the patch set, both live before the phase begins: the
// session, the bounce buffers, the resolved form and each worker's chunk.
// Cold into an empty cache, on a light edit, and on a brush edit.
#[test]
fn the_observed_later_bounce_peak_stays_inside_the_sh_base_prediction() {
    run_alone_in_process(
        module_path!(),
        "the_observed_later_bounce_peak_stays_inside_the_sh_base_prediction",
        || {
            let lights = lights();
            let tint = tinted(&lights, 0.4);
            let base = room(1.0, &[], &[]);
            let edited = room(1.3, &[], &[]);
            let seeded = tempfile::tempdir().expect("cache dir");
            let warm_light = copy_cache_after_seed(&seeded, &base, &lights);
            let warm_brush = copy_cache(seeded.path());
            let cases: [(&str, &Scene, &[MapLight], &std::path::Path); 3] = [
                ("cold", &base, &lights, warm_light.0.path()),
                ("light edit", &base, &tint, warm_light.1.path()),
                ("brush edit", &edited, &lights, warm_brush.path()),
            ];
            for (case, scene, case_lights, dir) in cases {
                let prediction = predicted(scene, case_lights);
                let allowance = prediction.bounce_phase_bytes
                    - prediction.sum_bytes
                    - prediction.patch_set_bytes;
                let cache = open(dir);
                let (peak, live_at_open) = later_bounce_peak(|| {
                    bake_with(scene, case_lights, Some(&cache), RayRecordVerdict::Fits);
                });
                println!(
                    "{case}: later-bounce peak {peak} B above {live_at_open} B live at its \
                     start; allowance {allowance} B (phase {} B, resolved {} B, session {} B)",
                    prediction.bounce_phase_bytes,
                    prediction.resolved_ray_bytes,
                    prediction.ray_record_bytes,
                );
                assert!(peak > 0, "{case}: the window saw the later bounces");
                assert!(
                    peak as u64 <= allowance,
                    "{case}: observed {peak} B over the predicted {allowance} B"
                );
            }
        },
    );
}

/// Seed a cache with a build of `lights` over `scene`, and return an empty
/// cache for the cold case beside a copy of the seeded one.
fn copy_cache_after_seed(
    seeded: &tempfile::TempDir,
    scene: &Scene,
    lights: &[MapLight],
) -> (tempfile::TempDir, tempfile::TempDir) {
    bake_with(
        scene,
        lights,
        Some(&open(seeded.path())),
        RayRecordVerdict::Fits,
    );
    (
        tempfile::tempdir().expect("cache dir"),
        copy_cache(seeded.path()),
    )
}

// The seam a ray-chunk memo hit leaves on the resolved form: a bucket whose slot the first
// later bounce left empty (as a ray-chunk memo hit will) resolves once,
// from the chunk the first bounce filed for it this build, in the first
// later bounce that needs it, to the answers the first bounce held; the
// next later bounce resolves nothing and traces nothing.
#[test]
fn an_empty_slot_resolves_once_from_its_chunk_to_the_first_bounces_answers() {
    let lights = lights();
    let scene = room(1.0, &[], &[]);
    let (patch_rays, _) = ray_counts(&scene, &lights);
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = open(dir.path());
    let grid = layout(&scene, &lights);
    let patches = PatchSet::build(&scene.geometry);
    let ctx = ray_ctx(&scene);
    let records = StageRecords::open(
        Some(&cache),
        RayRecordVerdict::Fits,
        &ctx,
        &patches,
        &grid,
        SPACING,
        true,
    );
    let session = records.session().expect("a session");
    let items = session.patch_items();
    let first = ResolvedPatchRays::new(items);
    let lazy = ResolvedPatchRays::new(items);
    for item in 0..items {
        let state = session.read_patch_chunk(item);
        session.resolve_patch_bucket(&ctx, &patches, item, state, &first);
    }
    for (pass, resolves) in [(1, patch_rays), (2, 0)] {
        let (fresh, counts) = counted(1, || {
            let mut fresh = 0;
            for item in 0..items {
                let (_, traced) = session.later_patch_answers(&ctx, &patches, item, &lazy);
                fresh += traced.iter().filter(|&&traced| traced).count() as u64;
            }
            fresh
        });
        assert_eq!(counts.record_resolves, resolves, "later bounce {pass}");
        assert_eq!(counts.bounce_rays, 0, "later bounce {pass} traces nothing");
        assert_eq!(fresh, 0, "later bounce {pass}: every patch reads cached");
    }
    for item in 0..items {
        let lazy: Vec<ResolvedRay> = lazy.item(item).expect("resolved").to_vec();
        assert_eq!(Some(&lazy[..]), first.item(item), "bucket {item}");
    }
}
