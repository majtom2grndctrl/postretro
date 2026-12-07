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

/// A process series that host `unattributed` reads.
fn host_series(name: &str, measure: &str, includes: &'static str) -> SeriesDecl {
    SeriesDecl {
        name: name.to_string(),
        source_kind: "os_process",
        measure: measure.to_string(),
        extent: Extent::Process,
        feeds_host_unattributed: true,
        includes,
    }
}

// ---------------------------------------------------------------- Windows

const WORKING_SET: &str = "working_set";
const PRIVATE_BYTES: &str = "private_bytes";

/// The Windows series. Private bytes keep out of host `unattributed`: on the
/// Windows runs, private bytes less working set tracked the GPU allocator's
/// reserved total on Vulkan and DX12 alike, so host rows subtracted from it
/// would leave GPU memory in a host figure.
pub(super) fn windows_series() -> Vec<SeriesDecl> {
    vec![
        host_series(
            WORKING_SET,
            "WorkingSet64",
            "every resident page in the process's address space, mapped driver memory included",
        ),
        SeriesDecl {
            feeds_host_unattributed: false,
            ..host_series(
                PRIVATE_BYTES,
                "PrivateMemorySize64",
                "the process's committed private memory, including what the graphics driver \
                 commits for its GPU allocations; not host memory alone",
            )
        },
    ]
}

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
        windows_series()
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

/// The macOS series: resident set, physical footprint, and the system-wide
/// VRAM in use.
pub(super) fn macos_series() -> [SeriesDecl; 3] {
    [
        host_series(
            "rss",
            "ps rss",
            "every resident page of the process, shared and mapped pages included",
        ),
        // A research run's `footprint` showed a graphics category of about
        // 155 MB beside about 2.8 GB of VRAM on a Radeon Pro 5300M: the figure
        // carries some graphics memory, but did not track that GPU's VRAM.
        // Apple silicon's unified memory has not been measured.
        // Its includes note says graphics memory is in it, so host
        // `unattributed` reads against `rss` alone.
        SeriesDecl {
            feeds_host_unattributed: false,
            ..host_series(
                "phys_footprint",
                "footprint phys_footprint",
                "the physical footprint Activity Monitor shows, including the graphics memory \
                 the system charges to the process (footprint's graphics category); on the \
                 discrete GPU measured, not its VRAM",
            )
        },
        SeriesDecl {
            name: "ioreg_vram_in_use".to_string(),
            source_kind: "os_system",
            measure: "ioreg IOAccelerator inUseVidMemoryBytes, summed over accelerators"
                .to_string(),
            extent: Extent::SystemWide,
            feeds_host_unattributed: false,
            includes: "GPU memory in use on each accelerator, by every process on the machine",
        },
    ]
}

impl CommandSampler {
    fn ps_rss(pid: u32, cadence: Duration) -> Self {
        let [rss, _, _] = macos_series();
        Self {
            series: rss,
            cadence,
            program: "ps",
            args: vec!["-o".into(), "rss=".into(), "-p".into(), pid.to_string()],
            parse: parse_ps_rss,
        }
    }

    fn footprint(pid: u32, cadence: Duration) -> Self {
        let [_, footprint, _] = macos_series();
        Self {
            series: footprint,
            cadence,
            program: "footprint",
            args: vec![pid.to_string()],
            parse: parse_footprint,
        }
    }

    fn ioreg_vram(cadence: Duration) -> Self {
        let [_, _, vram] = macos_series();
        Self {
            series: vram,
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

/// `ps -o rss=` prints resident KiB. A live process always has resident
/// pages, so 0 is what `ps` prints for a zombie, an engine that has exited
/// and not yet been reaped: no reading, never zero bytes.
pub(super) fn parse_ps_rss(text: &str) -> Result<u64, String> {
    match text.trim().parse::<u64>() {
        Ok(0) => Err(
            "ps printed 0 KiB resident, which it prints for an exited process not yet reaped"
                .to_string(),
        ),
        Ok(kib) => Ok(kib * 1024),
        Err(_) => Err(format!("ps printed {:?}, not a KiB count", text.trim())),
    }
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
/// an accelerator counts once, from its first `"PerformanceStatistics"`. A
/// listing with no registry id is known by its name and class instead.
pub(super) fn parse_ioreg_vram(text: &str) -> Result<u64, String> {
    const DICT: &str = "\"PerformanceStatistics\" =";
    const KEY: &str = "\"inUseVidMemoryBytes\"=";
    let mut counted: Vec<&str> = Vec::new();
    // The accelerator whose listing the line belongs to, and whether that
    // listing has already given its figure.
    let mut current: Option<&str> = None;
    let mut listing_counted = false;
    let mut found = false;
    let mut total = 0u64;
    for line in text.lines() {
        if let Some((_, header)) = line.split_once("+-o ") {
            current = Some(accelerator_key(header));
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
        if listing_counted || current.is_some_and(|key| counted.contains(&key)) {
            continue;
        }
        listing_counted = true;
        counted.extend(current);
        total += bytes;
        found = true;
    }
    found
        .then_some(total)
        .ok_or_else(|| "ioreg lists no inUseVidMemoryBytes in PerformanceStatistics".to_string())
}

/// What tells one accelerator from another in its `+-o` header: its registry
/// id, or, with none, its name and class (`Name  <class Class`), which stay
/// the same across repeated listings of it.
fn accelerator_key(header: &str) -> &str {
    match header.split_once(", id ") {
        Some((_, after)) => after.split([',', '>']).next().unwrap_or(after).trim(),
        None => header.split([',', '>']).next().unwrap_or(header).trim(),
    }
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
        vec![host_series(
            "rss",
            "VmRSS",
            "every resident page of the process, shared and mapped pages included",
        )]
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
