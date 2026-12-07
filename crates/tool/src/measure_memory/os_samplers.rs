//! The OS figures the verb samples, by shelling out to tools the OS ships:
//! the tool links no process API, so it adds no `unsafe`.
//!
//! - Windows: one long-lived PowerShell answers each tick with the engine's
//!   `WorkingSet64` and `PrivateMemorySize64`, so a tick costs no PowerShell
//!   start-up.
//! - macOS: `ps -o rss=` (resident set), `footprint` (physical footprint, the
//!   figure Activity Monitor shows), and `ioreg`'s `inUseVidMemoryBytes`, a
//!   system-wide VRAM figure on its own slower cadence.
//! - Linux: `VmRSS` from `/proc/<pid>/status`.
//!
//! Every series names its measure. A query that fails gives its series an
//! unavailable point naming why, never zero.
//!
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting, One command)

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

use super::sampling::{Extent, Reading, Sampler, SeriesDecl};

/// `ioreg`'s query costs more than a process query (plan of record, Sampler
/// cadence), so it never runs faster than this.
const IOREG_MIN_CADENCE: Duration = Duration::from_secs(2);

/// The platform key the samples file records.
pub(super) fn platform() -> &'static str {
    std::env::consts::OS
}

/// The samplers this platform offers for process `pid`.
pub(super) fn samplers_for(pid: u32, cadence: Duration) -> Vec<Box<dyn Sampler>> {
    match platform() {
        "windows" => vec![Box::new(WindowsProcessSampler::new(pid, cadence))],
        "macos" => vec![
            Box::new(CommandSampler::ps_rss(pid, cadence)),
            Box::new(CommandSampler::footprint(pid, cadence)),
            Box::new(CommandSampler::ioreg_vram(cadence.max(IOREG_MIN_CADENCE))),
        ],
        "linux" => vec![Box::new(LinuxRssSampler { pid, cadence })],
        _ => Vec::new(),
    }
}

fn decl(name: &str, source_kind: &'static str, measure: &str, extent: Extent) -> SeriesDecl {
    SeriesDecl {
        name: name.to_string(),
        source_kind,
        measure: measure.to_string(),
        extent,
    }
}

// ---------------------------------------------------------------- Windows

const WORKING_SET: &str = "working_set";
const PRIVATE_BYTES: &str = "private_bytes";

/// Answers one line per request line: `<working set> <private bytes>`, or
/// `gone <why>` once the process has ended.
fn powershell_script(pid: u32) -> String {
    format!(
        "while ($null -ne [Console]::In.ReadLine()) {{ \
           try {{ $p = [System.Diagnostics.Process]::GetProcessById({pid}); \
                  [Console]::Out.WriteLine(\"$($p.WorkingSet64) $($p.PrivateMemorySize64)\") }} \
           catch {{ [Console]::Out.WriteLine('gone ' + ($_.Exception.Message -replace '\\s+', ' ')) }} \
           [Console]::Out.Flush() }}"
    )
}

struct WindowsProcessSampler {
    pid: u32,
    cadence: Duration,
    server: Option<(Child, ChildStdin, BufReader<ChildStdout>)>,
    /// Why the server could not start, kept so every later point says it.
    broken: Option<String>,
}

impl WindowsProcessSampler {
    fn new(pid: u32, cadence: Duration) -> Self {
        Self {
            pid,
            cadence,
            server: None,
            broken: None,
        }
    }

    fn start_server(&mut self) -> Result<(), String> {
        let script = powershell_script(self.pid);
        let mut last_error = String::new();
        for shell in ["powershell.exe", "pwsh.exe"] {
            let spawned = Command::new(shell)
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    &script,
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            match spawned {
                Ok(mut child) => {
                    let stdin = child.stdin.take().expect("stdin was piped");
                    let stdout = BufReader::new(child.stdout.take().expect("stdout was piped"));
                    self.server = Some((child, stdin, stdout));
                    return Ok(());
                }
                Err(error) => last_error = format!("{shell}: {error}"),
            }
        }
        Err(format!(
            "no PowerShell to read the process's memory ({last_error})"
        ))
    }

    fn query(&mut self) -> Result<(u64, u64), String> {
        if let Some(why) = &self.broken {
            return Err(why.clone());
        }
        if self.server.is_none()
            && let Err(why) = self.start_server()
        {
            self.broken = Some(why.clone());
            return Err(why);
        }
        let (_, stdin, stdout) = self.server.as_mut().expect("started above");
        let mut line = String::new();
        let answered = writeln!(stdin)
            .and_then(|()| stdin.flush())
            .and_then(|()| stdout.read_line(&mut line));
        match answered {
            Ok(0) | Err(_) => {
                let why = "the PowerShell sampler exited".to_string();
                self.broken = Some(why.clone());
                Err(why)
            }
            Ok(_) => parse_windows_answer(&line),
        }
    }
}

impl Drop for WindowsProcessSampler {
    fn drop(&mut self) {
        if let Some((mut child, stdin, _)) = self.server.take() {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Sampler for WindowsProcessSampler {
    fn series(&self) -> Vec<SeriesDecl> {
        vec![
            decl(WORKING_SET, "os_process", "WorkingSet64", Extent::Process),
            decl(
                PRIVATE_BYTES,
                "os_process",
                "PrivateMemorySize64",
                Extent::Process,
            ),
        ]
    }

    fn cadence(&self) -> Duration {
        self.cadence
    }

    fn sample(&mut self) -> Vec<Reading> {
        match self.query() {
            Ok((working, private)) => vec![
                (WORKING_SET.to_string(), Ok(working)),
                (PRIVATE_BYTES.to_string(), Ok(private)),
            ],
            Err(why) => vec![
                (WORKING_SET.to_string(), Err(why.clone())),
                (PRIVATE_BYTES.to_string(), Err(why)),
            ],
        }
    }
}

/// `<working set> <private bytes>`, or `gone <why>`.
pub(super) fn parse_windows_answer(line: &str) -> Result<(u64, u64), String> {
    let line = line.trim();
    if let Some(why) = line.strip_prefix("gone") {
        return Err(format!("the engine process is gone:{why}"));
    }
    let mut fields = line.split_whitespace().map(str::parse::<u64>);
    match (fields.next(), fields.next(), fields.next()) {
        (Some(Ok(working)), Some(Ok(private)), None) => Ok((working, private)),
        _ => Err(format!("PowerShell answered {line:?}, not two byte counts")),
    }
}

// ---------------------------------------------------------------- macOS

/// A series read by running one command per tick and parsing its output.
struct CommandSampler {
    series: SeriesDecl,
    cadence: Duration,
    program: &'static str,
    args: Vec<String>,
    parse: fn(&str) -> Result<u64, String>,
}

impl CommandSampler {
    fn ps_rss(pid: u32, cadence: Duration) -> Self {
        Self {
            series: decl("rss", "os_process", "ps rss", Extent::Process),
            cadence,
            program: "ps",
            args: vec!["-o".into(), "rss=".into(), "-p".into(), pid.to_string()],
            parse: parse_ps_rss,
        }
    }

    fn footprint(pid: u32, cadence: Duration) -> Self {
        Self {
            series: decl(
                "phys_footprint",
                "os_process",
                "footprint phys_footprint",
                Extent::Process,
            ),
            cadence,
            program: "footprint",
            args: vec![pid.to_string()],
            parse: parse_footprint,
        }
    }

    fn ioreg_vram(cadence: Duration) -> Self {
        Self {
            series: decl(
                "ioreg_vram_in_use",
                "os_system",
                "ioreg IOAccelerator inUseVidMemoryBytes, summed over accelerators",
                Extent::SystemWide,
            ),
            cadence,
            program: "ioreg",
            args: vec![
                "-r".into(),
                "-c".into(),
                "IOAccelerator".into(),
                "-d".into(),
                "1".into(),
            ],
            parse: parse_ioreg_vram,
        }
    }
}

impl Sampler for CommandSampler {
    fn series(&self) -> Vec<SeriesDecl> {
        vec![self.series.clone()]
    }

    fn cadence(&self) -> Duration {
        self.cadence
    }

    fn sample(&mut self) -> Vec<Reading> {
        let output = Command::new(self.program)
            .args(&self.args)
            .stdin(Stdio::null())
            .output();
        let reading = match output {
            Ok(output) if output.status.success() => {
                (self.parse)(&String::from_utf8_lossy(&output.stdout))
            }
            Ok(output) => Err(format!(
                "`{}` exited with {}: {}",
                self.program,
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )),
            Err(error) => Err(format!("`{}` did not run: {error}", self.program)),
        };
        vec![(self.series.name.clone(), reading)]
    }
}

/// `ps -o rss=` prints resident KiB.
pub(super) fn parse_ps_rss(text: &str) -> Result<u64, String> {
    text.trim()
        .parse::<u64>()
        .map(|kib| kib * 1024)
        .map_err(|_| format!("ps printed {:?}, not a KiB count", text.trim()))
}

/// `footprint <pid>` prints a line holding `Footprint: <n> <unit>`.
pub(super) fn parse_footprint(text: &str) -> Result<u64, String> {
    let after = text
        .split_once("Footprint:")
        .map(|(_, after)| after)
        .ok_or_else(|| "footprint printed no `Footprint:` figure".to_string())?;
    let mut words = after.split_whitespace();
    let number = words
        .next()
        .and_then(|word| word.parse::<f64>().ok())
        .ok_or_else(|| "footprint's `Footprint:` figure is not a number".to_string())?;
    let scale = match words.next().unwrap_or("B") {
        "B" | "bytes" => 1.0,
        "KB" | "K" => 1024.0,
        "MB" | "M" => 1024.0 * 1024.0,
        "GB" | "G" => 1024.0 * 1024.0 * 1024.0,
        unit => return Err(format!("footprint printed an unknown unit {unit:?}")),
    };
    Ok((number * scale).round() as u64)
}

/// `inUseVidMemoryBytes` from each accelerator's `"PerformanceStatistics"`
/// dict in `ioreg -r -c IOAccelerator`, summed over accelerators. ioreg can
/// list one accelerator more than once under the same registry id, and each
/// listing also carries `"PerformanceStatisticsAccum"`, which repeats the key:
/// an accelerator counts once, from its first `"PerformanceStatistics"`.
pub(super) fn parse_ioreg_vram(text: &str) -> Result<u64, String> {
    const DICT: &str = "\"PerformanceStatistics\" =";
    const KEY: &str = "\"inUseVidMemoryBytes\"=";
    let mut counted_ids: Vec<&str> = Vec::new();
    // The registry id of the accelerator whose listing the line belongs to,
    // and whether that listing has already given its figure.
    let mut current_id: Option<&str> = None;
    let mut listing_counted = false;
    let mut found = false;
    let mut total = 0u64;
    for line in text.lines() {
        if line.contains("+-o ") {
            current_id = line
                .split_once(", id ")
                .map(|(_, after)| after.split([',', '>']).next().unwrap_or(after).trim());
            listing_counted = false;
            continue;
        }
        let Some((_, dict)) = line.split_once(DICT) else {
            continue;
        };
        let dict = dict_body(dict);
        let Some((_, after)) = dict.split_once(KEY) else {
            continue;
        };
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        let Ok(bytes) = digits.parse::<u64>() else {
            continue;
        };
        if listing_counted || current_id.is_some_and(|id| counted_ids.contains(&id)) {
            continue;
        }
        listing_counted = true;
        counted_ids.extend(current_id);
        total += bytes;
        found = true;
    }
    found
        .then_some(total)
        .ok_or_else(|| "ioreg lists no inUseVidMemoryBytes in PerformanceStatistics".to_string())
}

/// `text` from its first `{` through the brace that closes it, or all of it
/// when it opens none or never closes.
fn dict_body(text: &str) -> &str {
    let Some(open) = text.find('{') else {
        return text;
    };
    let mut depth = 0usize;
    for (at, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[open..=open + at];
                }
            }
            _ => {}
        }
    }
    &text[open..]
}

// ---------------------------------------------------------------- Linux

struct LinuxRssSampler {
    pid: u32,
    cadence: Duration,
}

impl Sampler for LinuxRssSampler {
    fn series(&self) -> Vec<SeriesDecl> {
        vec![decl("rss", "os_process", "VmRSS", Extent::Process)]
    }

    fn cadence(&self) -> Duration {
        self.cadence
    }

    fn sample(&mut self) -> Vec<Reading> {
        let path = format!("/proc/{}/status", self.pid);
        let reading = std::fs::read_to_string(&path)
            .map_err(|error| format!("read {path}: {error}"))
            .and_then(|text| parse_vm_rss(&text));
        vec![("rss".to_string(), reading)]
    }
}

/// `VmRSS:   12345 kB` from `/proc/<pid>/status`.
pub(super) fn parse_vm_rss(text: &str) -> Result<u64, String> {
    text.lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|kib| kib.parse::<u64>().ok())
        .map(|kib| kib * 1024)
        .ok_or_else(|| "the status file has no VmRSS line".to_string())
}
