//! Machine-state checks before and during a run: macOS only, since the
//! confounders they catch are the Mac's (`rendering_pipeline.md` §12,
//! Machine-state confounders). A locked screen or a running screen saver
//! renders no frame, so the run would stall; the check stops before launch.
//! `caffeinate` holds the display and the machine awake for the engine's
//! life. During the run a watcher records whether the engine stayed in front,
//! unlocked and free of the screen saver; it reports and never gates.
//! Elsewhere every check reports unavailable and the run proceeds.
//!
//! See: context/lib/rendering_pipeline.md §12 (Machine-state confounders)

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The OS queries a check makes, faked in tests.
pub(super) trait MachineProbe {
    fn os(&self) -> &str;
    fn screen_locked(&self) -> Result<bool, String>;
    fn screen_saver_running(&self) -> Result<bool, String>;
    /// Whether `caffeinate` can hold the machine awake.
    fn can_hold_awake(&self) -> Result<(), String>;
}

/// The pre-launch verdict when no check failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MachineState {
    Unavailable(String),
    Checked,
}

impl MachineState {
    pub(super) fn describe(&self) -> String {
        match self {
            MachineState::Unavailable(why) => format!("unavailable: {why}"),
            MachineState::Checked => {
                "checked: screen unlocked, no screen saver, caffeinate holds it awake".to_string()
            }
        }
    }
}

/// Stop before launch on a failed check; off macOS, report unavailable.
pub(super) fn check(probe: &dyn MachineProbe) -> Result<MachineState, String> {
    if probe.os() != "macos" {
        return Ok(MachineState::Unavailable(format!(
            "machine-state checks are macOS-only; on {} the run proceeds unchecked",
            probe.os()
        )));
    }
    let failed = |what: &str, why: String| format!("machine-state check failed: {what}: {why}");
    if probe
        .screen_locked()
        .map_err(|why| failed("screen lock", why))?
    {
        return Err(failed(
            "screen lock",
            "the screen is locked, and a locked Mac renders no frame; unlock it and rerun".into(),
        ));
    }
    if probe
        .screen_saver_running()
        .map_err(|why| failed("screen saver", why))?
    {
        return Err(failed(
            "screen saver",
            "the screen saver is running, so the engine window would draw nothing".into(),
        ));
    }
    probe.can_hold_awake().map_err(|why| failed("sleep", why))?;
    Ok(MachineState::Checked)
}

/// The real probes, by shelling out to macOS tools.
pub(super) struct OsProbe;

impl MachineProbe for OsProbe {
    fn os(&self) -> &str {
        std::env::consts::OS
    }

    fn screen_locked(&self) -> Result<bool, String> {
        run("ioreg", &["-n", "Root", "-d1", "-a"]).map(|text| parse_screen_locked(&text))
    }

    fn screen_saver_running(&self) -> Result<bool, String> {
        // pgrep exits 1 when nothing matches: that is the answer, not a failure.
        let status = Command::new("pgrep")
            .args(["-f", "ScreenSaverEngine|legacyScreenSaver"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| format!("`pgrep` did not run: {error}"))?;
        match status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(format!("`pgrep` exited with {status}")),
        }
    }

    fn can_hold_awake(&self) -> Result<(), String> {
        run("which", &["caffeinate"]).map(|_| ()).map_err(|why| {
            format!("`caffeinate` was not found ({why}), so the display could sleep mid-run")
        })
    }
}

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("`{program}` did not run: {error}"))?;
    if !output.status.success() {
        return Err(format!("`{program}` exited with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `ioreg -n Root -d1 -a` is a plist; the lock flag is a key followed by
/// `<true/>` or `<false/>`.
pub(super) fn parse_screen_locked(plist: &str) -> bool {
    plist
        .find("CGSSessionScreenIsLocked")
        .map(|at| &plist[at..plist.len().min(at + 80)])
        .is_some_and(|window| window.contains("<true/>"))
}

/// `lsappinfo info -only pid <asn>` prints `"pid"=<n>`.
pub(super) fn parse_lsappinfo_pid(text: &str) -> Option<u32> {
    let after = text.split_once("\"pid\"=")?.1;
    after
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

/// Holds the display and the machine awake while the engine lives.
pub(super) fn hold_awake(engine_pid: u32) -> Option<Child> {
    Command::new("caffeinate")
        .args(["-di", "-w", &engine_pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// What the in-run watcher saw.
#[derive(Debug, Default, Clone)]
pub(super) struct WatchTally {
    pub(super) checks: u32,
    pub(super) engine_in_front: u32,
    pub(super) locked: u32,
    pub(super) screen_saver: u32,
    pub(super) unreadable: u32,
}

impl WatchTally {
    pub(super) fn describe(&self) -> String {
        if self.checks == 0 {
            return "no in-run check completed".to_string();
        }
        format!(
            "{} checks: engine in front at {}, screen locked at {}, screen saver at {}, unreadable {}",
            self.checks, self.engine_in_front, self.locked, self.screen_saver, self.unreadable
        )
    }
}

/// Poll the front app, the lock and the screen saver every `every` while
/// the engine runs, until stop is set. Reports only: the run is never
/// stopped for it.
pub(super) fn watch(
    engine_pid: u32,
    every: Duration,
    stop: Arc<AtomicBool>,
) -> Arc<Mutex<WatchTally>> {
    let tally = Arc::new(Mutex::new(WatchTally::default()));
    let shared = Arc::clone(&tally);
    let _ = std::thread::Builder::new()
        .name("measure-memory-machine-state".to_string())
        .spawn(move || {
            let probe = OsProbe;
            loop {
                std::thread::sleep(every);
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let front = run("lsappinfo", &["front"]).and_then(|asn| {
                    run("lsappinfo", &["info", "-only", "pid", asn.trim()])
                        .map(|text| parse_lsappinfo_pid(&text))
                });
                let locked = probe.screen_locked();
                let saver = probe.screen_saver_running();
                let mut tally = shared.lock().unwrap_or_else(|p| p.into_inner());
                tally.checks += 1;
                match (front, locked, saver) {
                    (Ok(front), Ok(locked), Ok(saver)) => {
                        tally.engine_in_front += u32::from(front == Some(engine_pid));
                        tally.locked += u32::from(locked);
                        tally.screen_saver += u32::from(saver);
                    }
                    _ => tally.unreadable += 1,
                }
            }
        });
    tally
}
