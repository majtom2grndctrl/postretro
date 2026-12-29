// A parked level build: it makes none of the level's pools and leaves the
// upload thread free, builds the same set once released, and gives back all
// it held when it ends early. And when a released level has left.
// See: context/lib/rendering_pipeline.md §3 (Per-load sets), §12 (Memory Accounting)

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};

use postretro_memory::{Allocation, Family, Lifetime, ResourceKind};

use super::tests::{legacy_fixture, publish_retire, rest, take};
use super::{
    LevelBuildError, LevelBuildEvent, LevelBuildPart, LevelSetBuilder, LevelSetBuilderProbe,
    LevelSetId, PendingLevelSet,
};
use crate::render::Renderer;
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::upload_thread::tests::wait_for;

/// The families the geometry part creates in, the level's pools among them.
const GEOMETRY_FAMILIES: [Family; 4] = [
    Family::WorldGeometry,
    Family::Sh,
    Family::Lightmap,
    Family::Lights,
];

type Events = Arc<Mutex<Vec<LevelBuildEvent>>>;

fn begin(renderer: &mut Renderer) -> (LevelSetBuilder, PendingLevelSet, Events) {
    let tiers = renderer.level_build_tiers();
    let (builder, pending) = renderer.begin_level_set_build(tiers);
    let events = Events::default();
    let hook = Arc::clone(&events);
    assert!(builder.on_event(move |event| hook.lock().unwrap().push(event)));
    (builder, pending, events)
}

/// The legacy level's build with its model and sprites, parked from the
/// start and queued through its finish.
fn begin_parked(renderer: &mut Renderer) -> (LevelSetBuilder, PendingLevelSet, Events) {
    let (builder, pending, events) = begin(renderer);
    builder.park_geometry();
    legacy_fixture(0x5A).queue(&builder, true);
    builder.finish();
    (builder, pending, events)
}

fn parts_done(events: &Events) -> Vec<LevelBuildPart> {
    let events = events.lock().unwrap();
    events
        .iter()
        .filter_map(|event| match event {
            LevelBuildEvent::PartStarted(_) => None,
            LevelBuildEvent::PartDone(part) => Some(*part),
            LevelBuildEvent::Failed => panic!("the build reported a failure"),
        })
        .collect()
}

/// Run a job behind everything queued on the upload thread so far.
fn run_upload_job(renderer: &Renderer) {
    let job = renderer.full().upload_thread.submit(|_| Ok(()));
    wait_for(job).expect("a job behind the parked build runs");
}

/// Let every pending-free row whose work is done leave.
fn complete_and_wait(renderer: &Renderer) {
    renderer.queue.complete_frame();
    renderer
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "{what}: never happened");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Queue a part that holds the upload thread until the returned sender
/// speaks, and wait for the thread to reach it.
fn hold_upload_thread(builder: &LevelSetBuilder) -> mpsc::Sender<()> {
    let (reached, held) = mpsc::channel();
    let (resume, resumed) = mpsc::channel::<()>();
    builder.test_part(move |_| {
        reached.send(()).expect("the test waits for the held part");
        resumed.recv().expect("the test resumes the held part");
        Ok(())
    });
    held.recv().expect("the held part runs");
    resume
}

/// A geometry part's level data: whether it is still held, and how often it
/// was read.
struct LevelData {
    data: Weak<()>,
    reads: Arc<AtomicUsize>,
}

impl LevelData {
    fn queue(builder: &LevelSetBuilder) -> Self {
        let data = Arc::new(());
        let reads = Arc::new(AtomicUsize::new(0));
        let level = Self {
            data: Arc::downgrade(&data),
            reads: Arc::clone(&reads),
        };
        builder.geometry_from(
            Box::new(move |_visit| {
                let _data = &data;
                reads.fetch_add(1, Ordering::Release);
            }),
            rest(),
        );
        level
    }

    fn held(&self) -> bool {
        self.data.strong_count() > 0
    }
}

/// The ended build `id` leaves nothing: its jobs go, its level data drops
/// unread, and its rows leave the ledger.
fn assert_leaves_nothing(
    renderer: &Renderer,
    id: LevelSetId,
    probe: &LevelSetBuilderProbe,
    level: &LevelData,
) {
    wait_until("the build's end", || probe.is_released());
    assert!(!level.held(), "the parked level data dropped");
    // Once, as it was queued.
    assert_eq!(level.reads.load(Ordering::Acquire), 1, "never built");
    complete_and_wait(renderer);
    assert_eq!(renderer.device.ledger().lifetime_bytes(id.lifetime()), 0);
    assert!(renderer.level_set_has_left(id));
    assert!(renderer.resident_level_sets().is_empty());
}

#[test]
fn a_parked_build_queues_no_geometry_job_and_creates_no_pool() {
    let test = "a_parked_build_queues_no_geometry_job_and_creates_no_pool";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (builder, mut pending, events) = begin_parked(&mut renderer);
    let set = pending.id().lifetime();
    run_upload_job(&renderer);
    assert_eq!(
        parts_done(&events),
        [
            LevelBuildPart::Textures,
            LevelBuildPart::Model,
            LevelBuildPart::Smoke
        ],
        "every other part ran"
    );
    assert!(pending.try_take(&mut renderer).is_none(), "nothing ended");
    let parked = renderer.device.ledger().summary();
    assert!(parked.bytes_of(Family::Materials, set) > 0);
    for family in GEOMETRY_FAMILIES {
        assert_eq!(parked.bytes_of(family, set), 0, "{family}");
    }

    builder.release_geometry();
    take(&mut renderer, &mut pending).expect("the released build succeeds");
    let built = renderer.device.ledger().summary();
    for family in GEOMETRY_FAMILIES {
        assert!(built.bytes_of(family, set) > 0, "{family}");
    }
}

// Its textures and models go first and alone, or with the rest where nothing
// released them before.
#[test]
fn a_build_with_its_assets_parked_makes_none_of_them_until_they_are_released() {
    let test = "a_build_with_its_assets_parked_makes_none_of_them_until_they_are_released";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    use LevelBuildPart::{Finish, Geometry, Model, Smoke, Textures};
    for assets_first in [true, false] {
        let (builder, mut pending, events) = begin(&mut renderer);
        let set = pending.id().lifetime();
        builder.park_assets();
        builder.park_geometry();
        legacy_fixture(0x5A).queue(&builder, true);
        builder.finish();
        run_upload_job(&renderer);
        assert_eq!(parts_done(&events), [Smoke]);
        let ledger = renderer.device.ledger().summary();
        assert_eq!(ledger.bytes_of(Family::Materials, set), 0);
        assert_eq!(ledger.bytes_of(Family::Models, set), 0);
        if assets_first {
            builder.release_assets();
            run_upload_job(&renderer);
            assert_eq!(parts_done(&events), [Smoke, Textures, Model]);
        }
        builder.release_geometry();
        let id = take(&mut renderer, &mut pending).expect("the released build succeeds");
        assert_eq!(
            parts_done(&events),
            [Smoke, Textures, Model, Geometry, Finish]
        );
        assert!(renderer.release_level_set(id));
    }
}

// The running level's shrink, and another load, both need the thread while a
// build is parked.
#[test]
fn other_upload_jobs_run_while_a_build_is_parked() {
    let test = "other_upload_jobs_run_while_a_build_is_parked";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (_builder, mut pending, _events) = begin_parked(&mut renderer);

    let (ran, in_play) = mpsc::channel();
    let submitter = renderer.full().upload_thread.submitter().unwrap();
    assert!(submitter.submit_in_play(|_| Ok(()), move |_| ran.send(()).unwrap()));
    in_play
        .recv_timeout(Duration::from_secs(30))
        .expect("the running level's job runs");

    let (other, mut other_pending, _events) = begin(&mut renderer);
    legacy_fixture(0x44).queue(&other, false);
    other.finish();
    let id = take(&mut renderer, &mut other_pending).expect("another build finishes");
    publish_retire(&mut renderer, id);
    assert!(pending.try_take(&mut renderer).is_none(), "still parked");
}

#[test]
fn a_released_build_makes_the_set_an_unparked_one_does() {
    let test = "a_released_build_makes_the_set_an_unparked_one_does";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let order = |events: &Events| {
        let mut parts = parts_done(events);
        parts.retain(|part| matches!(part, LevelBuildPart::Geometry | LevelBuildPart::Finish));
        parts
    };
    let in_order = [LevelBuildPart::Geometry, LevelBuildPart::Finish];

    let (builder, mut pending, events) = begin(&mut renderer);
    legacy_fixture(0x5A).queue(&builder, true);
    builder.finish();
    let unparked = take(&mut renderer, &mut pending).expect("the unparked build succeeds");
    assert_eq!(order(&events), in_order);

    // Released whole, and released with its finish still to come.
    for finish_first in [true, false] {
        let (builder, mut pending, events) = begin(&mut renderer);
        builder.park_geometry();
        legacy_fixture(0x5A).queue(&builder, true);
        if finish_first {
            builder.finish();
        }
        run_upload_job(&renderer);
        assert!(order(&events).is_empty(), "both are parked");
        builder.release_geometry();
        if !finish_first {
            builder.finish();
        }
        builder.release_geometry();
        let released = take(&mut renderer, &mut pending).expect("the released build succeeds");
        assert_eq!(order(&events), in_order);
        assert_eq!(
            renderer.level_set_resource_summary(released),
            renderer.level_set_resource_summary(unparked)
        );
        assert!(renderer.release_level_set(released));
    }
}

#[test]
fn cancelling_a_parked_build_frees_what_it_holds_and_a_release_after_does_nothing() {
    let test = "cancelling_a_parked_build_frees_what_it_holds_and_a_release_after_does_nothing";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (builder, mut pending, events) = begin(&mut renderer);
    let id = pending.id();
    builder.park_geometry();
    // A part that does run, so the cancel has GPU resources to free.
    let root = super::tests::dev_root();
    let model = super::tests::parsed_model();
    let materials = postretro_render_cpu::texture_prep::prepare_model_materials(
        &model.submeshes,
        &root.join("cache"),
    );
    builder.model(super::tests::MODEL, model, materials);
    let level = LevelData::queue(&builder);
    builder.finish();
    run_upload_job(&renderer);
    assert!(level.held());
    assert!(renderer.device.ledger().lifetime_bytes(id.lifetime()) > 0);
    assert!(!renderer.level_set_has_left(id), "its build is still open");

    builder.cancel();
    run_upload_job(&renderer);
    assert!(!level.held(), "the cancel alone frees it");
    builder.release_geometry();
    // A part a load's task queues late does nothing either.
    builder.finish();
    assert!(matches!(
        take(&mut renderer, &mut pending),
        Err(LevelBuildError::Cancelled)
    ));
    let probe = builder.probe();
    drop(builder);
    assert_leaves_nothing(&renderer, id, &probe, &level);
    assert_eq!(parts_done(&events), [LevelBuildPart::Model]);
}

// Released, the parts are queued like any other build's: a cancel before
// they run ends the build without them.
#[test]
fn a_cancel_after_the_release_ends_the_build_as_an_unparked_ones_does() {
    let test = "a_cancel_after_the_release_ends_the_build_as_an_unparked_ones_does";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (builder, mut pending, events) = begin(&mut renderer);
    let id = pending.id();
    builder.park_geometry();
    let level = LevelData::queue(&builder);
    builder.finish();
    let resume = hold_upload_thread(&builder);
    builder.release_geometry();
    builder.cancel();
    assert!(level.held(), "queued, it drops when its job runs");
    assert!(matches!(
        take(&mut renderer, &mut pending),
        Err(LevelBuildError::Cancelled)
    ));
    resume.send(()).expect("the held part waits");
    let probe = builder.probe();
    drop(builder);
    assert_leaves_nothing(&renderer, id, &probe, &level);
    assert!(parts_done(&events).is_empty());
}

// A part that runs while the geometry is parked can fail the build: the
// failure frees the parked parts, and the release that follows finds none.
#[test]
fn a_part_failing_beside_a_parked_geometry_ends_the_build_once() {
    let test = "a_part_failing_beside_a_parked_geometry_ends_the_build_once";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (builder, mut pending, events) = begin(&mut renderer);
    let id = pending.id();
    builder.park_assets();
    builder.park_geometry();
    legacy_fixture(0x5A).queue(&builder, false);
    let level = LevelData::queue(&builder);
    builder.finish();
    builder.test_part(|_| Err(LevelBuildError::DuplicatePart("test")));
    assert!(matches!(
        take(&mut renderer, &mut pending),
        Err(LevelBuildError::DuplicatePart("test"))
    ));
    run_upload_job(&renderer);
    assert!(!level.held(), "the failure alone frees it");
    builder.release_geometry();
    let probe = builder.probe();
    drop(builder);
    assert_leaves_nothing(&renderer, id, &probe, &level);
    assert_eq!(*events.lock().unwrap(), [LevelBuildEvent::Failed]);
}

// The engine goes with a build still parked: the renderer drops at once, and
// its upload thread ends once the build's handles go, uncancelled.
#[test]
fn dropping_the_renderer_with_a_parked_build_ends_the_upload_thread() {
    let test = "dropping_the_renderer_with_a_parked_build_ends_the_upload_thread";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (builder, pending, _events) = begin(&mut renderer);
    builder.park_geometry();
    let level = LevelData::queue(&builder);
    builder.finish();
    builder.park_assets();
    legacy_fixture(0x5A).queue(&builder, false);
    let probe = builder.probe();
    let mut retirement = renderer.take_upload_retirement().unwrap();
    drop(renderer);
    drop((builder, pending));
    assert!(probe.is_released(), "a parked part keeps no share of it");
    assert!(!level.held());
    wait_until("the upload thread's end", || retirement.try_finish());
}

#[test]
fn a_released_level_has_left_once_its_set_build_and_bytes_are_gone() {
    let test = "a_released_level_has_left_once_its_set_build_and_bytes_are_gone";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (builder, mut pending, _events) = begin(&mut renderer);
    legacy_fixture(0x5A).queue(&builder, false);
    builder.finish();
    let id = take(&mut renderer, &mut pending).expect("the build succeeds");
    let probe = builder.probe();
    assert!(!renderer.level_set_has_left(id), "it is resident");

    assert!(renderer.release_level_set(id));
    assert!(!renderer.level_set_has_left(id), "its bytes are pending");
    complete_and_wait(&renderer);
    assert_eq!(renderer.device.ledger().lifetime_bytes(id.lifetime()), 0);
    assert!(!renderer.level_set_has_left(id), "a builder is still out");
    drop(builder);
    wait_until("the build's end", || probe.is_released());
    assert!(renderer.level_set_has_left(id));

    // With its build and jobs long gone, its bytes alone keep it.
    let (builder, mut pending, _events) = begin(&mut renderer);
    legacy_fixture(0x5A).queue(&builder, false);
    builder.finish();
    let id = take(&mut renderer, &mut pending).expect("the build succeeds");
    drop(builder);
    run_upload_job(&renderer);
    assert_eq!(renderer.device.level_work().open(id.lifetime()), 0);
    assert!(!renderer.level_set_has_left(id), "it is resident");
    assert!(renderer.release_level_set(id));
    assert!(!renderer.level_set_has_left(id), "its bytes are pending");
    complete_and_wait(&renderer);
    assert!(renderer.level_set_has_left(id));

    // A generation it retired before its release holds memory still.
    let retiring = renderer.device.ledger().record_claimed(
        postretro_memory::Claim {
            family: Family::Sh,
            lifetime: Lifetime::Retiring,
        },
        Allocation {
            kind: ResourceKind::Texture,
            bytes: 64,
            bytes_assumed: false,
            label: Some("a retiring generation"),
        },
    );
    assert!(!renderer.level_set_has_left(id));
    drop(retiring);
    complete_and_wait(&renderer);
    assert!(renderer.level_set_has_left(id));
}
