//! The VM of a held level's script: a share a frame while its level waits, whole
//! before the swap, and gone with its load.
//! See: context/lib/boot_sequence.md §3 (The level script's VM)

use std::time::{Duration, Instant};

use log::Level;
use postretro_level_format::data_script::DataScriptSection;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_commit_run_fixtures::data_script;
use super::lifecycle_held_script_vm::SCRIPT_VM_CPU_CAP;
use super::lifecycle_load_tests::TestExit;
use super::lifecycle_swap_test_fixtures::{ended_swap, intros, pace, step_to_the_end};
use super::lifecycle_test_fixtures::telemetry_hub;
use super::seam_doorway_test_fixtures::*;
use super::seam_hold_tests::waits_told;
use super::seam_test_fixtures::*;
use super::*;
use crate::LevelRequest;
use crate::seam_transition::{Holder, PrefetchEnd};
use crate::startup::settle_decision::SETTLE_TIMEOUT;

const FRAME: Duration = Duration::from_millis(16);
/// A unit of the build that leaves the frame no time for a second.
const LONG: Duration = SCRIPT_VM_CPU_CAP;

/// `levelLoad` plays `intro`, in each language.
fn scripts() -> [DataScriptSection; 2] {
    let ts = data_script(serde_json::json!([
        { "name": "levelLoad", "primitive": "playSound", "args": { "sound": "intro" } },
    ]));
    let luau = r#"function setupLevel()
        return { reactions = {
            { name = "levelLoad", primitive = "playSound", args = { sound = "intro" } },
        } }
    end"#;
    let luau = DataScriptSection {
        compiled_bytes: luau.as_bytes().to_vec(),
        source_path: "map.luau".to_string(),
    };
    [ts, luau]
}

/// The level past the door is held with `script`, and settled.
fn held(script: Option<DataScriptSection>) -> Doorway {
    let mut seam = Doorway::with(|_| (), |held| held.data_script = script);
    crate::scripting_systems::system_reactions::register_system_reaction_primitives(
        &mut seam.app.session.as_mut().unwrap().scripting.system_registry,
    );
    seam.finish_frame();
    assert!(seam.app.held_level_has_settled());
    seam
}

/// How many units of level VMs the app has built.
fn units(app: &App) -> u64 {
    let session = app.session.as_ref().unwrap();
    session.scripting.script_runtime.level_vm_units_built()
}

/// The next frame that builds any of a VM takes `unit` for each piece.
fn time_units(app: &mut App, unit: Duration) {
    let mut now = Instant::now();
    app.level_loads.test.script_vm_clock = Some(Box::new(move |ended| {
        if ended.is_some() {
            now += unit;
        }
        now
    }));
}

/// One frame's poll of the held load, `unit` for each piece: how many it built.
fn poll(app: &mut App, unit: Duration) -> u64 {
    let before = units(app);
    time_units(app, unit);
    app.poll_beside_level_load(&TestExit::default());
    app.level_loads.test.script_vm_clock = None;
    units(app) - before
}

/// Poll until the VM is whole: what each frame built.
fn poll_to_the_end(app: &mut App, unit: Duration) -> Vec<u64> {
    let mut built = Vec::new();
    while !app.held_script_vm_is_built() {
        built.push(poll(app, unit));
        assert!(built.len() < 1000, "the build gets nowhere");
    }
    built
}

/// What a whole VM for `script` takes.
fn whole(script: &DataScriptSection) -> u64 {
    let mut seam = held(Some(script.clone()));
    let built = poll_to_the_end(&mut seam.app, Duration::ZERO);
    assert_eq!(built.len(), 1, "no time is spent, so one frame does it");
    built[0]
}

#[test]
fn a_frame_starts_no_piece_of_a_vm_past_its_cap() {
    for script in scripts() {
        let whole = whole(&script);
        for (unit, share) in [(LONG, 1), (LONG * 5, 1), (LONG * 2 / 5, 3)] {
            let mut seam = held(Some(script.clone()));
            let built = poll_to_the_end(&mut seam.app, unit);
            let (last, full) = built.split_last().unwrap();
            assert!(full.iter().all(|&units| units == share), "{built:?}");
            assert!(*last <= share, "{built:?}");
            assert_eq!(built.iter().sum::<u64>(), whole);
            assert_eq!(poll(&mut seam.app, unit), 0, "nothing is left");
        }
    }
}

#[test]
fn a_swap_runs_its_levels_script_in_the_vm_built_for_it() {
    for script in scripts() {
        let mut seam = held(Some(script));
        poll_to_the_end(&mut seam.app, LONG);
        let built = units(&seam.app);
        seam.stand_host(INSIDE);
        seam.frame(Instant::now());
        assert!(seam.app.seam_transition.swap_queued());
        let ran = pace(&mut seam.app, |_| Duration::ZERO);
        intros(&seam.app);
        seam.boundary();
        assert_eq!(seam.runs(), DESTINATION);
        step_to_the_end(&mut seam.app, &ran);
        assert_eq!(ended_swap(&seam.app).stopped_by, None);
        seam.tick();
        assert_eq!(intros(&seam.app), 1, "its script ran");
        assert_eq!(units(&seam.app), built, "and built nothing");
    }
}

#[test]
fn a_seam_waits_for_the_vm_and_says_so() {
    for script in scripts() {
        let whole = whole(&script);
        let (hub, _scope) = telemetry_hub();
        let mut seam = held(Some(script));
        seam.stand_host(INSIDE);
        let mut now = Instant::now();
        for _ in 1..whole {
            time_units(&mut seam.app, LONG);
            seam.frame(now);
            assert_eq!(seam.app.seam_transition.wait_holders(), [Holder::ScriptVm]);
            assert!(!seam.app.seam_transition.swap_queued());
            now += FRAME;
        }
        time_units(&mut seam.app, LONG);
        seam.frame(now);
        assert!(seam.app.seam_transition.swap_queued());
        let told = waits_told(&hub);
        assert_eq!(told[0].2, ["script_vm"], "{told:?}");
    }
}

#[test]
fn a_seam_whose_vm_never_comes_gives_up_when_any_other_does() {
    let log = LogCapture::start();
    let [script, _] = scripts();
    let mut seam = held(Some(script.clone()));
    seam.stand_host(INSIDE);
    let from = Instant::now();
    seam.evaluate(from);
    assert_eq!(seam.app.seam_transition.wait_holders(), [Holder::ScriptVm]);
    seam.evaluate_over(from, from + SETTLE_TIMEOUT - FRAME);
    assert!(seam.app.level_requests.is_empty());
    seam.evaluate(from + SETTLE_TIMEOUT);
    log.assert_logged_once(Level::Warn, "its script cannot run yet");

    // The loading screen's commit builds what the frames had not.
    poll(&mut seam.app, LONG);
    let before = units(&seam.app);
    assert!(matches!(
        seam.app.level_requests.front(),
        Some(LevelRequest::Seam { .. })
    ));
    seam.boundary();
    assert_eq!(seam.app.boot_state, BootState::Loading);
    assert_eq!(units(&seam.app), before, "nothing is built behind it");
    intros(&seam.app);
    seam.app.commit_held_level_without_renderer();
    assert_eq!(seam.runs(), DESTINATION);
    assert_eq!(units(&seam.app) - before, whole(&script) - 1);
    seam.tick();
    assert_eq!(intros(&seam.app), 1);
}

#[test]
fn a_level_without_a_script_waits_for_no_vm() {
    let mut seam = held(None);
    let before = units(&seam.app);
    assert!(seam.app.held_script_vm_is_built());
    assert_eq!(poll(&mut seam.app, Duration::ZERO), 0);
    assert!(seam.app.level_loads.active().unwrap().script_vm.is_none());
    seam.stand_host(INSIDE);
    seam.frame(Instant::now());
    assert!(seam.app.seam_transition.swap_queued());
    assert_eq!(units(&seam.app), before);
}

// Its frames are spoken for by the swap's own stages.
#[test]
fn a_frame_that_swaps_builds_nothing_ahead() {
    let [script, _] = scripts();
    let mut seam = held(None);
    seam.stand_host(INSIDE);
    seam.frame(Instant::now());
    let ran = pace(&mut seam.app, |_| Duration::from_secs(1));
    let mut swaps = 0;
    seam.app.change_levels();
    loop {
        // Another level is held at once, past the door just crossed.
        if !seam.app.level_loads.beside_active() {
            let mut back = seam_world(vec![source_door()], &spawn_points(2));
            back.data_script = Some(script.clone());
            super::lifecycle_swap_test_fixtures::hold_beyond(&mut seam.app, back, &[0]);
        }
        assert_eq!(poll(&mut seam.app, LONG), 0, "frame {swaps} of the swap");
        swaps += 1;
        // The frame that ends the swap did its last work.
        let ends = seam.app.swap_under_way().is_none();
        seam.app.change_levels();
        if ends {
            break;
        }
    }
    assert!(swaps > 2 && !ran.borrow().is_empty());
    assert_eq!(poll(&mut seam.app, LONG), 1, "an ordinary frame does");
}

#[test]
fn a_vm_ends_with_the_load_it_was_built_for() {
    type Ends = fn(&mut App);
    let endings: [(&str, Ends); 3] = [
        ("cancel", |app| {
            assert!(app.end_prefetch(PrefetchEnd::Suspend));
        }),
        ("supersede", |app| {
            app.enqueue_level_request(LevelRequest::Load(LevelSource::Catalog(THIRD.into())));
            app.drain_level_requests();
        }),
        ("suspend", |app| app.suspend_platform()),
    ];
    for (label, end) in endings {
        for script in scripts() {
            let mut seam = held(Some(script.clone()));
            let generation = seam.app.level_loads.active_generation();
            assert_eq!(poll(&mut seam.app, LONG), 1);
            assert!(seam.app.level_loads.active().unwrap().script_vm.is_some());
            end(&mut seam.app);
            let load = seam.app.level_loads.active();
            assert!(
                load.is_none_or(
                    |load| Some(load.generation) != generation && load.script_vm.is_none()
                ),
                "{label}"
            );
        }
    }
}
