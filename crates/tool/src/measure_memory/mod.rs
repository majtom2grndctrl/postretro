//! `measure-memory`: one unattended memory measurement of a map.
//!
//! Checks the content, the install, the engine, `python3`, the first-launch
//! panel and (on macOS) the machine state, all before launch. Generates the
//! far-point route when none is given, or plays the given one unchanged.
//! Launches the prebuilt authoring engine in camera-route playback with its
//! telemetry sink and record in a run folder of its own, reads the engine's
//! run id from `run_start`, samples the OS process total on its own threads,
//! and runs the reducer's `memory` mode on what the run left.
//!
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting, One command)

use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::binaries::Helper;
use crate::engine_trees;
use crate::project::Project;

mod args;
mod first_launch;
mod machine_state;
mod os_samplers;
mod prechecks;
mod sampling;
mod watch;

#[cfg(test)]
mod sampling_tests;
#[cfg(test)]
mod tests;

use args::parse_args;
use prechecks::PYTHON;
use sampling::{SamplesWriter, Sampling, unix_ms};
use watch::TelemetryTail;

/// The engine's telemetry file sink variable (`development_guide.md` §6.5).
const TELEMETRY_ENV: &str = "POSTRETRO_TELEMETRY";
/// `run_start` is the engine's first event, written before its window opens.
const RUN_START_DEADLINE: Duration = Duration::from_secs(120);
const POLL_EVERY: Duration = Duration::from_millis(200);
/// How long a sampler still inside a query is waited for once the run ends.
const SAMPLER_GRACE: Duration = Duration::from_secs(3);
/// The macOS in-run machine-state watcher's cadence.
const MACHINE_WATCH_EVERY: Duration = Duration::from_secs(2);

/// Every file one launch writes, all inside its own run folder.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RunPaths {
    dir: PathBuf,
    pub(super) record: PathBuf,
    pub(super) events: PathBuf,
    pub(super) samples: PathBuf,
    pub(super) engine_log: PathBuf,
    pub(super) generated_route: PathBuf,
    pub(super) summary_text: PathBuf,
    pub(super) summary_json: PathBuf,
}

impl RunPaths {
    fn inside(dir: PathBuf) -> Self {
        Self {
            record: dir.join("playback.json"),
            events: dir.join("telemetry.jsonl"),
            samples: dir.join("samples.jsonl"),
            engine_log: dir.join("engine.log"),
            generated_route: dir.join("route.far-point.txt"),
            summary_text: dir.join("memory-summary.txt"),
            summary_json: dir.join("memory-summary.json"),
            dir,
        }
    }
}

/// Make this launch's run folder under `out`: `memory-<stem>-<unix ms>`,
/// suffixed `-2`, `-3`… when taken. The folder is created, not reused, so
/// two launches never share a record path and an earlier run's files stay
/// where they are.
fn claim_run_dir(out: &Path, stem: &str, unix_ms: u64) -> Result<RunPaths, String> {
    let base = format!("memory-{stem}-{unix_ms}");
    for attempt in 1..=1000u32 {
        let name = if attempt == 1 {
            base.clone()
        } else {
            format!("{base}-{attempt}")
        };
        let dir = out.join(name);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(RunPaths::inside(dir)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("create run folder {}: {error}", dir.display())),
        }
    }
    Err(format!(
        "no free run folder name under {} for {base}",
        out.display()
    ))
}

/// The route a run plays, and the line the summary names it by.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RoutePlan {
    pub(super) path: PathBuf,
    pub(super) line: String,
}

/// A given route is passed to the engine as it is, never rewritten. With
/// none, the far-point route `generate-camera-route` writes is generated into
/// the run folder, over `steps` walk steps or the generator's default.
fn plan_route(
    given: Option<&Path>,
    steps: Option<usize>,
    level: &Path,
    paths: &RunPaths,
) -> Result<RoutePlan, String> {
    if let Some(given) = given {
        return Ok(RoutePlan {
            path: given.to_path_buf(),
            line: format!("given, used unchanged: {}", given.display()),
        });
    }
    let generated = crate::camera_route::write_default_route(
        level,
        &paths.generated_route,
        steps.unwrap_or(postretro_camera_route::DEFAULT_STEPS),
    )?;
    Ok(RoutePlan {
        path: paths.generated_route.clone(),
        line: format!(
            "generated: {}, written to {}",
            generated.description,
            paths.generated_route.display()
        ),
    })
}

/// The engine's arguments: `run`'s project flags, then the level and the
/// playback flags naming this run's own files.
fn engine_launch_args(
    project: &Project,
    core_root: Option<PathBuf>,
    map: &Path,
    route: &Path,
    record: &Path,
) -> Vec<OsString> {
    let playback = vec![
        map.as_os_str().to_owned(),
        OsString::from("--camera-route"),
        route.as_os_str().to_owned(),
        OsString::from("--camera-route-report"),
        record.as_os_str().to_owned(),
    ];
    crate::run::engine_arguments(project, core_root, playback)
}

/// Why the verb stops a running engine, from what its telemetry said.
fn stop_cause(seen: &watch::Seen) -> Option<String> {
    if let Some(why) = &seen.playback_refused {
        return Some(format!(
            "this engine cannot play a camera route ({why}); measure-memory needs the \
             authoring engine, a dev-tools build"
        ));
    }
    seen.panel_shown.then(|| {
        "the engine showed its first-launch accessibility panel, which a route waits behind \
         until the stall timeout. Start the engine once with `postretro run`, close the \
         panel, then rerun."
            .to_string()
    })
}

enum Ended {
    Exited(ExitStatus),
    Stopped(String),
}

pub(crate) fn run(args: Vec<OsString>) -> Result<i32, String> {
    let mut args = parse_args(args)?;
    let cwd =
        std::env::current_dir().map_err(|error| format!("read the working directory: {error}"))?;
    args.location.rebase(&cwd);
    let project = args.location.open(&cwd)?;
    let absolute = |path: &Path| {
        std::path::absolute(cwd.join(path))
            .map_err(|error| format!("resolve {}: {error}", path.display()))
    };
    let given_route = args.route.as_deref().map(absolute).transpose()?;

    // Every check before launch, each naming its cause.
    let content = prechecks::check_content(&project, &cwd, &args.map, given_route.as_deref())?;
    let install_root = match &args.install_root {
        Some(root) => absolute(root)?,
        None => engine_trees::default_install_root()?,
    };
    let core_root = crate::run::resolve_core_root(&Ok(install_root.clone()), &[])?;
    let reducer = prechecks::check_reducer(&install_root)?;
    let engine = args
        .binaries
        .resolve(Helper::AuthoringEngine)
        .map_err(|error| format!("missing engine: {error}"))?;
    prechecks::check_python(Command::new(PYTHON).arg("--version").output())?;
    let app_name = project.manifest().package.name.clone();
    let panel = first_launch::check(first_launch::settings_path(&app_name).as_deref(), &app_name)?;
    let machine = machine_state::check(&machine_state::OsProbe)?;
    let out = match &args.out {
        Some(out) => absolute(out)?,
        None => cwd.clone(),
    };
    if !out.is_dir() {
        return Err(format!(
            "--out {} is not an existing folder; the verb creates only its own run folder \
             inside it",
            out.display()
        ));
    }
    let stem = args
        .map
        .file_stem()
        .map_or_else(|| "map".to_string(), |s| s.to_string_lossy().into_owned());
    let paths = claim_run_dir(&out, &stem, unix_ms())?;
    let route = plan_route(
        given_route.as_deref(),
        args.route_steps,
        &content.level,
        &paths,
    )?;

    println!(
        "measure-memory: {} in {}",
        args.map.display(),
        project.root().display()
    );
    println!("  run folder: {}", paths.dir.display());
    println!("  route: {}", route.line);
    println!("  engine: {}", engine.display());

    let launch_args = engine_launch_args(
        &project,
        core_root,
        &content.level,
        &route.path,
        &paths.record,
    );
    let (mut child, sampling, machine_watch) =
        launch(&engine, &project, launch_args, &paths, &args)?;
    // Printed now, so a run that hangs can be found and stopped by its pid.
    println!("  engine pid: {}", child.id());
    let mut tail = TelemetryTail::new(&paths.events);
    let ended = supervise(&mut child, &paths, &sampling, &mut tail);
    // What the engine wrote between the last poll and its exit.
    tail.poll();
    sampling.finish(SAMPLER_GRACE);
    let in_run_machine = machine_watch.map(|(tally, stop, hold)| {
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(mut hold) = hold {
            let _ = hold.kill();
            let _ = hold.wait();
        }
        tally.lock().unwrap_or_else(|p| p.into_inner()).describe()
    });

    let panel_line = match &panel {
        first_launch::PanelRecord::Closed => "closed on an earlier launch".to_string(),
        first_launch::PanelRecord::Unknown(why) => format!("not known before launch: {why}"),
    };
    println!("  first-launch panel: {panel_line}");
    println!(
        "  machine state: {}{}",
        machine.describe(),
        in_run_machine.map_or_else(String::new, |tally| format!("; in run: {tally}"))
    );
    println!("  samples: {}", paths.samples.display());
    println!("  telemetry: {}", paths.events.display());
    println!("  record: {}", paths.record.display());
    if keep_engine_output(&paths.engine_log) {
        println!("  engine console output: {}", paths.engine_log.display());
    } else {
        println!(
            "  engine console output: none (its log lines are `log` events in the telemetry file)"
        );
    }

    let status = match ended {
        Ended::Stopped(cause) => return Err(format!("run stopped: {cause}")),
        Ended::Exited(status) => status,
    };
    println!("  engine exit: {status}");
    let Some(run_id) = tail.seen.run_id.clone() else {
        return Err(format!(
            "the engine ({status}) wrote no run_start to {}, so the run has no id to reduce; \
             its console output ends:\n{}",
            paths.events.display(),
            log_tail(&paths.engine_log, 20)
        ));
    };
    println!("  telemetry run: {run_id}");
    println!();

    let reduced = reduce(&reducer, &paths, &run_id)?;
    Ok(if reduced && status.success() { 0 } else { 1 })
}

type MachineWatch = (
    Arc<std::sync::Mutex<machine_state::WatchTally>>,
    Arc<AtomicBool>,
    Option<Child>,
);

/// Spawn the engine (never a blocking wait, so its pid is known) and start
/// the samplers on it.
fn launch(
    engine: &Path,
    project: &Project,
    launch_args: Vec<OsString>,
    paths: &RunPaths,
    args: &args::MeasureArgs,
) -> Result<(Child, Sampling, Option<MachineWatch>), String> {
    let log = File::create(&paths.engine_log)
        .map_err(|error| format!("create {}: {error}", paths.engine_log.display()))?;
    let log_err = log
        .try_clone()
        .map_err(|error| format!("share {}: {error}", paths.engine_log.display()))?;
    let samples = File::create(&paths.samples)
        .map_err(|error| format!("create {}: {error}", paths.samples.display()))?;
    // The working directory is the contract, as for `run`: every content
    // path the engine resolves is joined against it.
    let child = Command::new(engine)
        .current_dir(project.root())
        .args(launch_args)
        .env(TELEMETRY_ENV, &paths.events)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .spawn()
        .map_err(|error| format!("launch {}: {error}", engine.display()))?;
    let pid = child.id();
    let sampling = Sampling::start(
        SamplesWriter::new(Box::new(samples)),
        os_samplers::platform(),
        os_samplers::samplers_for(pid, args.sample_every),
    );
    let watch = (os_samplers::platform() == "macos").then(|| {
        let stop = Arc::new(AtomicBool::new(false));
        let tally = machine_state::watch(pid, MACHINE_WATCH_EVERY, Arc::clone(&stop));
        (tally, stop, machine_state::hold_awake(pid))
    });
    Ok((child, sampling, watch))
}

/// Wait for the engine, watching its telemetry through `tail`, which keeps
/// what it read for the caller. Stops the engine early, naming why, when it
/// cannot play a route or shows the first-launch panel, or never starts its
/// telemetry run.
fn supervise(
    child: &mut Child,
    paths: &RunPaths,
    sampling: &Sampling,
    tail: &mut TelemetryTail,
) -> Ended {
    let started = Instant::now();
    loop {
        tail.poll();
        if let Ok(Some(status)) = child.try_wait() {
            sampling.writer.process_end(unix_ms());
            return Ended::Exited(status);
        }
        let cause = stop_cause(&tail.seen).or_else(|| {
            (tail.seen.run_id.is_none() && started.elapsed() > RUN_START_DEADLINE).then(|| {
                format!(
                    "the engine wrote no run_start to {} within {} s",
                    paths.events.display(),
                    RUN_START_DEADLINE.as_secs()
                )
            })
        });
        if let Some(cause) = cause {
            let _ = child.kill();
            let _ = child.wait();
            sampling.writer.process_end(unix_ms());
            return Ended::Stopped(cause);
        }
        std::thread::sleep(POLL_EVERY);
    }
}

/// Run the reducer's memory mode, print its text summary, and keep the text
/// and JSON beside the record. True when both summaries were written; a
/// refused run or a failed JSON summary is named on stderr and reads false.
fn reduce(reducer: &Path, paths: &RunPaths, run_id: &str) -> Result<bool, String> {
    let invoke = |json: bool| {
        let mut command = Command::new(PYTHON);
        command
            .arg(reducer)
            .arg("memory")
            .arg("--record")
            .arg(&paths.record)
            .arg("--events")
            .arg(&paths.events)
            .arg("--run")
            .arg(run_id)
            .arg("--samples")
            .arg(&paths.samples)
            // Windows Python writes a pipe in the ANSI code page otherwise,
            // and fails on the summary's first non-ASCII character.
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1")
            .stdin(Stdio::null());
        if json {
            command.arg("--json");
        }
        command
            .output()
            .map_err(|error| format!("run the reducer {}: {error}", reducer.display()))
    };
    let text = invoke(false)?;
    if !text.status.success() {
        eprintln!("{}", String::from_utf8_lossy(&text.stderr).trim_end());
        eprintln!(
            "measure-memory: the reducer refused run {run_id} ({}); the run's files are in {}",
            text.status,
            paths.dir.display()
        );
        return Ok(false);
    }
    let summary = String::from_utf8_lossy(&text.stdout);
    print!("{summary}");
    std::fs::write(&paths.summary_text, summary.as_bytes())
        .map_err(|error| format!("write {}: {error}", paths.summary_text.display()))?;
    let json = invoke(true)?;
    println!();
    if !json.status.success() {
        eprintln!("{}", String::from_utf8_lossy(&json.stderr).trim_end());
        eprintln!(
            "measure-memory: the reducer's JSON summary of run {run_id} failed ({}); only the \
             text summary was written, to {}",
            json.status,
            paths.summary_text.display()
        );
        return Ok(false);
    }
    std::fs::write(&paths.summary_json, &json.stdout)
        .map_err(|error| format!("write {}: {error}", paths.summary_json.display()))?;
    println!(
        "measure-memory: summary written to {} and {}",
        paths.summary_text.display(),
        paths.summary_json.display()
    );
    Ok(true)
}

/// Whether the engine printed anything to its console. With a telemetry sink
/// its log lines go to the sink as `log` events, and stdout and stderr carry
/// only what env_logger passes at its default filter (errors) and panic
/// output, so a clean run leaves the file empty. An empty file is removed
/// rather than left looking like a log.
fn keep_engine_output(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.len() > 0 => true,
        Ok(_) => {
            let _ = std::fs::remove_file(path);
            false
        }
        Err(_) => false,
    }
}

/// The last `lines` lines of the engine's console output, for a failure
/// that has no other explanation.
fn log_tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    if text.trim().is_empty() {
        return "(the engine printed nothing to its console)".to_string();
    }
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}
