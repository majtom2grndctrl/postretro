//! `measure-memory`: prechecks that stop before launch, route planning, run
//! folders, the telemetry watch and the OS-output parsers. The launch itself
//! needs a built engine and a display; the plan's manual rows cover it.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::args::{DEFAULT_SAMPLE_EVERY, parse_args};
use super::first_launch::{self, PanelRecord};
use super::machine_state::{self, MachineProbe, MachineState};
use super::os_samplers::{
    macos_series, parse_footprint, parse_ioreg_vram, parse_ps_rss, parse_vm_rss,
    parse_windows_answer, windows_series,
};
use super::prechecks::{self, REDUCER_SCRIPT};
use super::sampling::Extent;
use super::watch::{PANEL_LOG_LINE, Seen, observe_line};
use super::{
    claim_run_dir, engine_launch_args, keep_engine_output, log_tail, plan_route, stop_cause,
};
use crate::project::{MARKER_FILE, Project};

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn workspace() -> PathBuf {
    PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
        .join("../..")
}

/// The checked-in 20 KB level with portals, as `camera_route` tests use.
fn fixture_level() -> PathBuf {
    workspace().join("content/dev/maps/test-fixtures/sh-streaming-hinted-door.prl")
}

/// A project on disk: marker, a mod holding `maps/<name>.prl`, and baked
/// materials.
fn project_with_level(root: &Path) -> Project {
    std::fs::write(
        root.join(MARKER_FILE),
        "[package]\nname = \"measure-test\"\nmod = \"game\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("content/game/maps")).unwrap();
    std::fs::copy(fixture_level(), root.join("content/game/maps/door.prl")).unwrap();
    std::fs::create_dir_all(root.join("baked/materials")).unwrap();
    Project::open(&root.join(MARKER_FILE)).unwrap()
}

// ---------------------------------------------------------------- arguments

#[test]
fn arguments_parse_in_both_forms_with_defaults() {
    let parsed = parse_args(os(&["maps/x.prl"])).unwrap();
    assert_eq!(parsed.map, PathBuf::from("maps/x.prl"));
    assert_eq!(parsed.route, None);
    assert_eq!(parsed.sample_every, DEFAULT_SAMPLE_EVERY);

    let parsed = parse_args(os(&[
        "--route=r.txt",
        "maps/x.prl",
        "--out",
        "runs",
        "--sample-every",
        "0.5",
        "--install-root=.",
        "--engine",
        "/build/postretro-engine",
    ]))
    .unwrap();
    assert_eq!(parsed.route, Some(PathBuf::from("r.txt")));
    assert_eq!(parsed.out, Some(PathBuf::from("runs")));
    assert_eq!(parsed.sample_every.as_millis(), 500);
    assert_eq!(parsed.install_root, Some(PathBuf::from(".")));
}

#[test]
fn bad_arguments_are_refused_by_name() {
    for (args, needle) in [
        (&[][..], "requires a level path"),
        (&["a.prl", "b.prl"][..], "exactly one level path"),
        (&["a.prl", "--route"][..], "--route requires a value"),
        (&["a.prl", "--sample-every", "0"][..], "--sample-every"),
        (&["a.prl", "--sample-every", "nan"][..], "--sample-every"),
        (
            &["a.prl", "--out", "a", "--out", "b"][..],
            "--out given twice",
        ),
        (
            &["a.prl", "--frobnicate"][..],
            "unknown measure-memory option",
        ),
        (&["a.prl", "--prl-build", "x"][..], "--prl-build"),
    ] {
        let error = parse_args(os(args)).expect_err(needle);
        assert!(error.contains(needle), "{args:?}: {error}");
    }
}

// ---------------------------------------------------------------- content prechecks

#[test]
fn a_missing_level_stops_before_launch_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    let project = project_with_level(dir.path());
    let root = project.root().to_path_buf();
    let error = prechecks::check_content(
        &project,
        &root,
        Path::new("content/game/maps/none.prl"),
        None,
    )
    .expect_err("no level, no launch");
    assert!(error.contains("missing content"), "{error}");
    assert!(error.contains("none.prl"), "{error}");
    assert!(!error.contains("did you mean"), "{error}");

    // The level is a path from the working directory, resolved absolute so
    // the engine, launched from the project root, opens the same file.
    let found = prechecks::check_content(
        &project,
        &root,
        Path::new("content/game/maps/door.prl"),
        None,
    )
    .unwrap();
    assert_eq!(found.level, project.mod_root().join("maps/door.prl"));
    let from_maps = root.join("content/game/maps");
    let found =
        prechecks::check_content(&project, &from_maps, Path::new("door.prl"), None).unwrap();
    assert_eq!(found.level, project.mod_root().join("maps/door.prl"));

    // The old mod-relative form misses from the project root, with the path to pass.
    let error = prechecks::check_content(&project, &root, Path::new("maps/door.prl"), None)
        .expect_err("a mod-relative path misses");
    assert!(
        error.contains("did you mean content/game/maps/door.prl"),
        "{error}"
    );
    assert!(
        error.contains("such as content/game/maps/<name>.prl"),
        "{error}"
    );
}

#[test]
fn a_level_outside_the_mod_stops_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let project = project_with_level(dir.path());
    std::fs::write(dir.path().join("stray.prl"), b"").unwrap();
    let error = prechecks::check_content(&project, project.root(), Path::new("stray.prl"), None)
        .expect_err("a level outside the mod is refused");
    assert!(error.contains("outside the mod `game`"), "{error}");
}

#[test]
fn missing_materials_or_route_stop_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let project = project_with_level(dir.path());
    let error = prechecks::check_content(
        &project,
        project.root(),
        Path::new("content/game/maps/door.prl"),
        Some(&dir.path().join("no-route.txt")),
    )
    .expect_err("a named route must exist");
    assert!(error.contains("no-route.txt"), "{error}");

    std::fs::remove_dir_all(dir.path().join("baked/materials")).unwrap();
    let error = prechecks::check_content(
        &project,
        project.root(),
        Path::new("content/game/maps/door.prl"),
        None,
    )
    .expect_err("no materials, no launch");
    assert!(error.contains("baked materials"), "{error}");
}

#[test]
fn a_missing_reducer_stops_before_launch_naming_the_install_root() {
    let dir = tempfile::tempdir().unwrap();
    let error = prechecks::check_reducer(dir.path()).expect_err("no tools/, no launch");
    assert!(error.contains("missing reducer"), "{error}");
    assert!(error.contains("--install-root"), "{error}");

    // The workspace is an install root that carries it.
    assert_eq!(
        prechecks::check_reducer(&workspace()).unwrap(),
        workspace().join(REDUCER_SCRIPT)
    );
}

#[test]
fn a_missing_engine_stops_before_launch() {
    let parsed = parse_args(os(&["maps/x.prl", "--engine", "/no/such/postretro-engine"])).unwrap();
    let error = parsed
        .binaries
        .resolve(crate::binaries::Helper::AuthoringEngine)
        .expect_err("a named engine that is not a file");
    assert!(error.contains("--engine"), "{error}");
}

fn exit_output(code: i32) -> Output {
    // A real non-zero exit status, made portably.
    let status = if cfg!(windows) {
        Command::new("cmd")
            .args(["/C", &format!("exit {code}")])
            .status()
    } else {
        Command::new("sh")
            .args(["-c", &format!("exit {code}")])
            .status()
    }
    .unwrap();
    Output {
        status,
        stdout: Vec::new(),
        stderr: b"Python was not found; run without arguments to install from the Microsoft Store"
            .to_vec(),
    }
}

#[test]
fn a_python_that_does_not_run_is_named_as_the_store_alias() {
    let error = prechecks::check_python(Ok(exit_output(9))).expect_err("a failing python3");
    assert!(error.contains("Microsoft Store alias"), "{error}");
    assert!(error.contains("uv python install --default"), "{error}");

    let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "not found");
    let error = prechecks::check_python(Err(missing)).expect_err("no python3");
    assert!(error.contains("no `python3` interpreter"), "{error}");
}

// ---------------------------------------------------------------- first launch

/// A profile with no record of the panel closing stops before launch, naming
/// the panel; one whose settings record it proceeds.
#[test]
fn first_launch_panel_named_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.toml");

    let error = first_launch::check(Some(&settings), "my-game").expect_err("no settings file");
    assert!(error.contains("accessibility panel"), "{error}");
    assert!(error.contains("my-game"), "{error}");

    std::fs::write(&settings, "invert_y = true\n").unwrap();
    let error = first_launch::check(Some(&settings), "my-game").expect_err("never closed");
    assert!(error.contains("accessibility_panel_shown"), "{error}");

    std::fs::write(
        &settings,
        "invert_y = true\naccessibility_panel_shown = true\n",
    )
    .unwrap();
    assert_eq!(
        first_launch::check(Some(&settings), "my-game"),
        Ok(PanelRecord::Closed)
    );

    // Unreadable as TOML: the verb cannot tell, so the run's log decides.
    std::fs::write(&settings, "not = [toml").unwrap();
    assert!(matches!(
        first_launch::check(Some(&settings), "my-game"),
        Ok(PanelRecord::Unknown(_))
    ));
    assert!(matches!(
        first_launch::check(None, "my-game"),
        Ok(PanelRecord::Unknown(_))
    ));
}

/// The engine's own settings file name and directory for an app name.
#[test]
fn settings_path_is_the_config_dirs_settings_toml() {
    let path = first_launch::settings_path("measure-test").expect("a config directory");
    assert_eq!(path.file_name().unwrap(), "settings.toml");
}

/// Where the verb cannot tell before launch, the panel's log line makes it
/// the run's failure cause rather than a stall.
#[test]
fn a_shown_panel_in_the_run_log_is_the_failure_cause() {
    let mut seen = Seen::default();
    observe_line(&mut seen, &run_start("r1", "enabled", None));
    assert_eq!(stop_cause(&seen), None);
    observe_line(
        &mut seen,
        &format!(
            r#"{{"v":1,"run":"r1","seq":3,"t_ms":9,"source":"engine","level":null,"kind":"log","payload":{{"level":"info","target":"postretro","message":"[Engine] {PANEL_LOG_LINE}","truncated":false}}}}"#
        ),
    );
    let cause = stop_cause(&seen).expect("the panel stops the run");
    assert!(
        cause.contains("first-launch accessibility panel"),
        "{cause}"
    );
}

/// The verb watches for the engine's own words: a reworded log line would
/// leave the run to stall silently.
#[test]
fn first_launch_log_line_matches_the_engine() {
    let source = std::fs::read_to_string(
        workspace().join("crates/postretro/src/startup/first_launch_hold.rs"),
    )
    .unwrap();
    assert!(
        source.contains(PANEL_LOG_LINE),
        "the engine reworded the line"
    );
}

// ---------------------------------------------------------------- telemetry watch

fn run_start(run: &str, playback: &str, reason: Option<&str>) -> String {
    serde_json::json!({
        "v": 1, "run": run, "seq": 0, "t_ms": 0, "source": "engine", "level": null,
        "kind": "run_start",
        "payload": {"epoch_ms": 1, "argv": [], "version": "0", "sink": null, "producers": [
            {"producer": "log", "state": "enabled", "variable": null, "reason": null},
            {"producer": "playback", "state": playback, "variable": "--camera-route",
             "reason": reason},
        ]},
    })
    .to_string()
}

#[test]
fn the_run_id_comes_from_the_engines_first_run_start() {
    let mut seen = Seen::default();
    observe_line(&mut seen, "{not json");
    // Another process's run in the same file is not the engine's.
    observe_line(
        &mut seen,
        &run_start("bake", "enabled", None).replace("\"engine\"", "\"prl-build\""),
    );
    assert_eq!(seen.run_id, None);
    observe_line(&mut seen, &run_start("engine-run", "enabled", None));
    observe_line(&mut seen, &run_start("later-run", "enabled", None));
    assert_eq!(seen.run_id.as_deref(), Some("engine-run"));
    assert_eq!(seen.playback_refused, None);
}

#[test]
fn an_engine_without_playback_is_stopped_naming_why() {
    let mut seen = Seen::default();
    let reason = "camera-route playback needs the `dev-tools` feature, which this build lacks";
    observe_line(&mut seen, &run_start("r", "unsupported", Some(reason)));
    let cause = stop_cause(&seen).expect("a release engine cannot play a route");
    assert!(cause.contains(reason), "{cause}");
}

// ---------------------------------------------------------------- machine state

struct FakeProbe {
    os: &'static str,
    locked: bool,
    saver: bool,
    awake: Result<(), String>,
}

impl MachineProbe for FakeProbe {
    fn os(&self) -> &str {
        self.os
    }
    fn screen_locked(&self) -> Result<bool, String> {
        Ok(self.locked)
    }
    fn screen_saver_running(&self) -> Result<bool, String> {
        Ok(self.saver)
    }
    fn can_hold_awake(&self) -> Result<(), String> {
        self.awake.clone()
    }
}

fn mac(locked: bool, saver: bool, awake: Result<(), String>) -> FakeProbe {
    FakeProbe {
        os: "macos",
        locked,
        saver,
        awake,
    }
}

#[test]
fn off_macos_machine_state_reports_unavailable_and_the_run_proceeds() {
    for os in ["windows", "linux"] {
        let probe = FakeProbe {
            os,
            locked: true,
            saver: true,
            awake: Err("unused".into()),
        };
        let state = machine_state::check(&probe).expect("off macOS the run proceeds");
        let MachineState::Unavailable(why) = state else {
            panic!("off macOS nothing is checked");
        };
        assert!(why.contains("macOS-only"), "{why}");
        assert!(why.contains(os), "{why}");
    }
}

#[test]
fn a_failed_machine_state_check_stops_before_launch() {
    for (probe, needle) in [
        (mac(true, false, Ok(())), "screen is locked"),
        (mac(false, true, Ok(())), "screen saver"),
        (mac(false, false, Err("no caffeinate".into())), "sleep"),
    ] {
        let error = machine_state::check(&probe).expect_err(needle);
        assert!(error.contains("machine-state check failed"), "{error}");
        assert!(error.contains(needle), "{error}");
    }
    assert_eq!(
        machine_state::check(&mac(false, false, Ok(()))),
        Ok(MachineState::Checked)
    );
}

#[test]
fn macos_outputs_parse() {
    let plist = "<key>CGSSessionScreenIsLocked</key>\n\t\t<true/>\n";
    assert!(machine_state::parse_screen_locked(plist));
    assert!(!machine_state::parse_screen_locked(
        "<key>CGSSessionScreenIsLocked</key><false/>"
    ));
    assert!(!machine_state::parse_screen_locked("<dict></dict>"));
    assert_eq!(
        machine_state::parse_lsappinfo_pid("\"pid\"=4242\n"),
        Some(4242)
    );
    assert_eq!(machine_state::parse_lsappinfo_pid("nothing"), None);
}

// ---------------------------------------------------------------- OS sample parsers

#[test]
fn os_sample_outputs_parse_to_bytes_or_name_why_not() {
    assert_eq!(
        parse_windows_answer("123456 789012\r\n"),
        Ok((123456, 789012))
    );
    let gone = parse_windows_answer("gone Process with an Id of 7 is not running.").unwrap_err();
    assert!(gone.contains("gone"), "{gone}");
    assert!(parse_windows_answer("12").is_err());

    assert_eq!(parse_ps_rss("  2048\n"), Ok(2048 * 1024));
    assert!(parse_ps_rss("").is_err());
    // A zombie engine, exited and not yet reaped, reads 0 KiB: no reading.
    let zombie = parse_ps_rss("    0\n").expect_err("0 KiB resident is no reading");
    assert!(zombie.contains("not yet reaped"), "{zombie}");

    assert_eq!(
        parse_footprint(
            "postretro-engine [123]: 64-bit    Footprint: 1536 KB (16384 bytes per page)"
        ),
        Ok(1536 * 1024)
    );
    assert_eq!(
        parse_footprint("Footprint: 2 GB"),
        Ok(2 * 1024 * 1024 * 1024)
    );
    assert!(parse_footprint("no figure").is_err());

    let ioreg = "+-o A  <class A, id 0x1, registered>\n\
                 | \"PerformanceStatistics\" = {\"inUseVidMemoryBytes\"=1000,\"x\"=1}\n\
                 +-o B  <class B, id 0x2, registered>\n\
                 | \"PerformanceStatistics\" = {\"inUseVidMemoryBytes\"=24}";
    assert_eq!(parse_ioreg_vram(ioreg), Ok(1024));
    assert!(parse_ioreg_vram("").is_err());
    assert!(
        parse_ioreg_vram(
            "+-o A  <class A, id 0x1>\n\"PerformanceStatisticsAccum\" = {\"inUseVidMemoryBytes\"=5}"
        )
        .is_err(),
        "the running total alone is not a reading"
    );

    assert_eq!(
        parse_vm_rss("Name:\tx\nVmRSS:\t   300 kB\n"),
        Ok(300 * 1024)
    );
    assert!(parse_vm_rss("Name:\tx\n").is_err());
}

/// The shape an Intel Mac with a Radeon Pro 5300M prints: the AMD
/// accelerator listed twice under one registry id, each listing carrying the
/// key in both `PerformanceStatisticsAccum` and `PerformanceStatistics`, and
/// the integrated GPU at zero. The AMD figure counts once.
#[test]
fn ioreg_vram_counts_each_accelerator_once_from_its_performance_statistics() {
    let amd = "+-o AMDRadeonX6000_AMDNavi14GraphicsAccelerator  <class \
               AMDRadeonX6000_AMDNavi14GraphicsAccelerator, id 0x10000068c, registered, matched, \
               active, busy 0 (0 ms), retain 34>\n\
               \x20 {\n\
               \x20   \"IOClass\" = \"AMDRadeonX6000_AMDNavi14GraphicsAccelerator\"\n\
               \x20   \"PerformanceStatisticsAccum\" = {\"Device Utilization %\"=0,\
               \"inUseVidMemoryBytes\"=2647068672,\"vramFreeBytes\"=1647068672}\n\
               \x20   \"PerformanceStatistics\" = {\"Device Utilization %\"=12,\
               \"inUseVidMemoryBytes\"=2647068672,\"vramFreeBytes\"=1647068672}\n\
               \x20 }\n\
               \x20 \n";
    let intel = "+-o IntelAccelerator  <class IntelAccelerator, id 0x100000500, registered, \
                 matched, active, busy 0 (0 ms), retain 20>\n\
                 \x20 {\n\
                 \x20   \"PerformanceStatistics\" = {\"inUseVidMemoryBytes\"=0,\
                 \"Device Utilization %\"=0}\n\
                 \x20   \"PerformanceStatisticsAccum\" = {\"inUseVidMemoryBytes\"=0}\n\
                 \x20 }\n";
    let text = format!("{amd}{amd}{intel}");
    assert_eq!(parse_ioreg_vram(&text), Ok(2_647_068_672));
}

/// A listing with no registry id is known by its name and class: listed
/// twice it counts once, and a second accelerator still counts.
#[test]
fn ioreg_vram_counts_an_accelerator_without_an_id_once() {
    let listing = "+-o AGXAccelerator  <class AGXAcceleratorG13X, registered, matched>\n\
                   \x20   \"PerformanceStatistics\" = {\"inUseVidMemoryBytes\"=500}\n";
    let other = "+-o IntelAccelerator  <class IntelAccelerator, registered>\n\
                 \x20   \"PerformanceStatistics\" = {\"inUseVidMemoryBytes\"=7}\n";
    assert_eq!(
        parse_ioreg_vram(&format!("{listing}{listing}{other}")),
        Ok(507)
    );
}

/// Every series declares whether host `unattributed` reads it and what it
/// includes. Windows private bytes hold the driver's commit for GPU
/// allocations, so they feed no host figure; a system-wide series never does.
#[test]
fn series_declare_what_they_include_and_whether_host_unattributed_reads_them() {
    let windows = windows_series();
    let by_name = |name: &str| {
        windows
            .iter()
            .find(|series| series.name == name)
            .unwrap_or_else(|| panic!("no {name} series"))
            .clone()
    };
    let private = by_name("private_bytes");
    assert!(!private.feeds_host_unattributed);
    assert!(
        private.includes.contains("graphics driver commits"),
        "{}",
        private.includes
    );
    assert!(by_name("working_set").feeds_host_unattributed);

    let [rss, footprint, vram] = macos_series();
    assert!(rss.feeds_host_unattributed);
    // Footprint holds graphics memory its includes note names, so it feeds nothing.
    assert!(!footprint.feeds_host_unattributed);
    assert!(
        footprint.includes.contains("graphics"),
        "{}",
        footprint.includes
    );
    assert_eq!(vram.extent, Extent::SystemWide);
    assert!(!vram.feeds_host_unattributed);
    for series in windows.iter().chain([&rss, &footprint, &vram]) {
        assert!(
            !series.includes.is_empty(),
            "{} names no includes",
            series.name
        );
    }
}

/// A clean run prints nothing to the console (its log lines go to the
/// telemetry file), so its empty output file is removed; a run that printed
/// an error or a panic keeps it.
#[test]
fn an_empty_engine_output_file_is_removed_and_a_printed_one_kept() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty.log");
    std::fs::write(&empty, "").unwrap();
    assert!(!keep_engine_output(&empty));
    assert!(!empty.exists());
    assert_eq!(
        log_tail(&empty, 5),
        "(the engine printed nothing to its console)"
    );

    let printed = dir.path().join("printed.log");
    std::fs::write(&printed, "a\nthread 'main' panicked\n").unwrap();
    assert!(keep_engine_output(&printed));
    assert!(printed.exists());
    assert_eq!(log_tail(&printed, 1), "thread 'main' panicked");
}

// ---------------------------------------------------------------- run folders and routes

/// Two launches with the same arguments, even in the same millisecond, get
/// two run folders and two record paths. The second leaves the first's
/// record where it was.
#[test]
fn launches_get_fresh_record_paths() {
    let out = tempfile::tempdir().unwrap();
    let first = claim_run_dir(out.path(), "door", 1_700_000_000_000).unwrap();
    std::fs::write(&first.record, "first run's record").unwrap();
    let second = claim_run_dir(out.path(), "door", 1_700_000_000_000).unwrap();
    let third = claim_run_dir(out.path(), "door", 1_700_000_000_001).unwrap();

    assert_ne!(first.dir, second.dir);
    assert_ne!(first.record, second.record);
    assert_ne!(second.record, third.record);
    for paths in [&first, &second, &third] {
        assert!(paths.dir.is_dir());
        for file in [
            &paths.record,
            &paths.events,
            &paths.samples,
            &paths.engine_log,
        ] {
            assert_eq!(file.parent(), Some(paths.dir.as_path()));
        }
    }
    assert_eq!(
        std::fs::read_to_string(&first.record).unwrap(),
        "first run's record"
    );
    assert!(!second.record.exists());
}

/// Given no route, the verb writes the far-point route into the run folder
/// and its summary line names it.
#[test]
fn route_generated_when_absent() {
    let out = tempfile::tempdir().unwrap();
    let paths = claim_run_dir(out.path(), "door", 1).unwrap();
    let plan = plan_route(None, None, &fixture_level(), &paths).unwrap();

    assert_eq!(plan.path, paths.generated_route);
    assert!(
        plan.line.starts_with("generated: far-point"),
        "{}",
        plan.line
    );
    assert!(
        plan.line
            .contains(&paths.generated_route.display().to_string()),
        "{}",
        plan.line
    );
    let text = std::fs::read_to_string(&plan.path).unwrap();
    let file = postretro_camera_route::parse_pose_file(&text).unwrap();
    assert!(text.starts_with("postretro-camera-route 1\norigin generated far-point\n"));
    assert!(!file.poses.is_empty());
    assert!(plan.line.contains(&format!("{} poses", file.poses.len())));
}

/// `--route-steps` shortens the generated route and the summary line says
/// so; beside `--route` it is refused, since a given route is never reshaped.
#[test]
fn route_steps_shape_only_a_generated_route() {
    let out = tempfile::tempdir().unwrap();
    let paths = claim_run_dir(out.path(), "door", 1).unwrap();
    let plan = plan_route(None, Some(7), &fixture_level(), &paths).unwrap();
    assert!(plan.line.contains(", 7 steps, "), "{}", plan.line);

    let parsed = super::args::parse_args(
        ["maps/door.prl", "--route-steps", "30"]
            .map(std::ffi::OsString::from)
            .to_vec(),
    )
    .unwrap();
    assert_eq!(parsed.route_steps, Some(30));
    for bad in ["0", "many"] {
        let error = super::args::parse_args(
            ["maps/door.prl", "--route-steps", bad]
                .map(std::ffi::OsString::from)
                .to_vec(),
        )
        .unwrap_err();
        assert!(error.contains("--route-steps expects"), "{error}");
    }
    let error = super::args::parse_args(
        ["maps/door.prl", "--route", "r.txt", "--route-steps", "30"]
            .map(std::ffi::OsString::from)
            .to_vec(),
    )
    .unwrap_err();
    assert!(error.contains("played unchanged"), "{error}");
}

/// A given route reaches the engine exactly as named, and its file is never
/// rewritten; nothing is generated.
#[test]
fn given_route_passed_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let project = project_with_level(dir.path());
    let route = dir.path().join("my route.txt");
    let bytes = b"not even parsed by the verb\n".to_vec();
    std::fs::write(&route, &bytes).unwrap();
    let paths = claim_run_dir(dir.path(), "door", 1).unwrap();

    let plan = plan_route(Some(&route), None, &fixture_level(), &paths).unwrap();
    assert_eq!(plan.path, route);
    assert!(plan.line.contains("used unchanged"), "{}", plan.line);
    assert!(!paths.generated_route.exists(), "nothing was generated");
    assert_eq!(std::fs::read(&route).unwrap(), bytes);

    let launch = engine_launch_args(
        &project,
        Some(PathBuf::from("/install/core")),
        Path::new("maps/door.prl"),
        &plan.path,
        &paths.record,
    );
    let after = |flag: &str| {
        let at = launch.iter().position(|arg| arg == flag).unwrap();
        launch[at + 1].clone()
    };
    assert_eq!(after("--camera-route"), route.as_os_str());
    assert_eq!(after("--camera-route-report"), paths.record.as_os_str());
    assert_eq!(after("--app-name"), "measure-test");
    assert_eq!(after("--mod"), "game");
    assert!(launch.iter().any(|arg| arg == "maps/door.prl"));
}
