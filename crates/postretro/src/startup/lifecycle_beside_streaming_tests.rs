//! A held bundle's level streaming beside a running one, on a real offscreen
//! renderer: it settles its named cells in its own set on what the running
//! level's drains leave of each frame, and its commit promotes what it holds.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads) · context/lib/boot_sequence.md §4

use std::sync::Arc;
use std::time::Duration;

use postretro_level_format::SectionId;
use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;
use postretro_render_cpu::streaming_ledger::{
    DrainSpend, STREAMING_DRAINS_CPU_CEILING, ScriptedSpend,
};

use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::session::level_streaming::{LevelStreaming, MAX_CONSECUTIVE_ROLLED_BACK_DRAINS};
use crate::session::probe_residency::test_fixture::{PROBES, StreamedProbePrl};
use crate::streaming::load::LoadRank;

/// The five-cell level whose lightmap and water probes stream.
fn probes_case(label: &'static str) -> CommitCase {
    let level = StreamedProbePrl::write(PROBES);
    CommitCase {
        label,
        map: level.path().to_path_buf(),
        prm_root: dev_prm_root(),
        content_root: dev_content_root(),
        edit_world: None,
        edit_hand_out: None,
        models: &[],
        frame: true,
        _keep: Box::new(level),
    }
}

/// The running level's drains take the whole of each frame, or none of it; a
/// load's beside it cost nothing.
fn script_running(app: &mut App, busy: bool) {
    let total = if busy {
        STREAMING_DRAINS_CPU_CEILING
    } else {
        Duration::ZERO
    };
    let running = [DrainSpend {
        total,
        budgeted: total,
    }; 3];
    let renderer = app.renderer.as_mut().expect("a renderer");
    renderer.script_streaming_spend(Some(ScriptedSpend {
        running,
        ..ScriptedSpend::default()
    }));
}

fn load_of(app: &App, set: LevelSetId) -> &LevelStreaming {
    let session = app.session.as_ref().expect("a session");
    session.streaming.load(set).expect("the level streams")
}

fn blocks_in(app: &App, set: LevelSetId, phase: BlockPhase) -> Vec<u32> {
    let controller = load_of(app, set).lightmap().unwrap().controller();
    (0..PROBES)
        .filter(|&block| controller.phase(block) == phase)
        .collect()
}

fn probes_landed(app: &App, set: LevelSetId) -> Vec<u32> {
    let controller = load_of(app, set).probe().unwrap().controller();
    (0..PROBES)
        .filter(|&probe| controller.is_landed(Water, probe))
        .collect()
}

// The verb end to end. While the running level keeps every frame busy the
// load reads but installs nothing, for more frames than a failing drain
// survives, and stays streaming; on idle frames it resumes, and the blocks and
// probes of its named cells become resident in its own unpublished set. The
// commit promotes that load: the same sessions, nothing read again.
#[test]
fn a_held_level_streams_on_what_the_running_one_leaves_and_its_commit_keeps_it() {
    let test = "a_held_level_streams_on_what_the_running_one_leaves_and_its_commit_keeps_it";
    let Some((mut app, exit)) = running_level(test, &probes_case("running")) else {
        return;
    };
    // The running level's own work goes on under the script.
    settled_hash(&mut app, &exit);
    let beside = probes_case("beside");
    begin_beside(&mut app, &beside, |_| {});
    run_running_until(&mut app, &exit, "the held bundle", held, |_, _| {});
    let running = active_set(&app).unwrap();
    let set = held_set(&app);
    assert!(app.stream_held_beside_level().unwrap(), "it streams");
    assert!(!app.stream_held_beside_level().unwrap(), "already");
    assert_eq!(load_of(&app, set).rank(), LoadRank::Beside);

    // The cells it will be entered in: from cell 3, all of them but cell 0
    // are in its reach.
    let named = VisibleCells::Culled(vec![3, 2]);
    let reach = [1, 2, 3, 4];
    let frame = |app: &mut App| {
        running_frame_beside(app, &exit, Some(&named)).expect("Running");
        std::thread::sleep(Duration::from_millis(1));
    };
    let wait = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
        let deadline = Instant::now() + APP_LOAD_TIMEOUT;
        while !done(app) {
            assert!(Instant::now() < deadline, "{what}: never happened");
            frame(app);
        }
    };

    script_running(&mut app, true);
    wait(&mut app, "its named cells' pairs read", &|app| {
        let ready = blocks_in(app, set, BlockPhase::Ready);
        [2, 3].iter().all(|block| ready.contains(block))
    });
    for _ in 0..2 * MAX_CONSECUTIVE_ROLLED_BACK_DRAINS {
        frame(&mut app);
    }
    assert!(blocks_in(&app, set, BlockPhase::Installed).is_empty());
    assert!(probes_landed(&app, set).is_empty());
    let counters = |app: &App, set| {
        let renderer = app.renderer.as_ref().unwrap();
        renderer.lightmap_stream_counters(set).unwrap()
    };
    assert_eq!(counters(&app, set).drains, 0, "no drain of its ran");

    let running_installs = counters(&app, running).installs;
    script_running(&mut app, false);
    wait(&mut app, "its reach resident", &|app| {
        blocks_in(app, set, BlockPhase::Installed) == reach && probes_landed(app, set) == reach
    });
    assert_eq!(counters(&app, set).installs, reach.len() as u64);
    assert_eq!(counters(&app, running).installs, running_installs);
    assert_eq!(active_set(&app), Some(running), "still unpublished");

    let bundle = app.level_loads.held_bundle().unwrap();
    let probes = bundle.world.reflection_probe_stream.as_ref().unwrap();
    let read_counters = Arc::clone(probes.read_counters());
    let read = || {
        [SectionId::Lightmap, SectionId::ReflectionProbes]
            .map(|section| read_counters.section_bytes(section as u32))
    };
    let bytes_read = read();
    let generation = |app: &App| {
        let lightmap = load_of(app, set).lightmap().unwrap();
        lightmap.controller().generation()
    };
    let session = generation(&app);
    let (_, committed) = commit_held(&mut app, &exit);
    assert_eq!(committed, set);
    assert_eq!(load_of(&app, set).rank(), LoadRank::Running);
    assert_eq!(generation(&app), session, "the same session streams on");
    reveal(&mut app);
    for _ in 0..8 {
        running_frame_in(&mut app, &exit, &named, None).expect("Running");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(blocks_in(&app, set, BlockPhase::Installed), reach);
    assert_eq!(probes_landed(&app, set), reach);
    assert_eq!(read(), bytes_read, "nothing read again");
}

// A load streaming beside the running level goes with its bundle's set.
#[test]
fn cancelling_a_level_that_streams_beside_ends_its_streaming_alone() {
    let test = "cancelling_a_level_that_streams_beside_ends_its_streaming_alone";
    let Some((mut app, exit)) = running_level(test, &probes_case("running")) else {
        return;
    };
    let beside = probes_case("beside");
    begin_beside(&mut app, &beside, |_| {});
    run_running_until(&mut app, &exit, "the held bundle", held, |_, _| {});
    let set = held_set(&app);
    assert!(app.stream_held_beside_level().unwrap());
    let named = VisibleCells::Culled(vec![3]);
    running_frame_beside(&mut app, &exit, Some(&named)).expect("Running");
    assert!(app.cancel_beside_level_load());
    let streaming = &app.session.as_ref().unwrap().streaming;
    assert!(streaming.load(set).is_none(), "its reads go with it");
    assert!(streaming.running().is_some());
    running_frame(&mut app, &exit).expect("Running");
}
