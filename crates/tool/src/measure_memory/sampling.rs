//! The verb's OS samplers and the samples file they write.
//!
//! Each sampler runs on its own thread at its own cadence and never waits on
//! the engine or on another sampler. A sampler slower than its cadence skips
//! the ticks it missed rather than catching up, so it thins only its own
//! series. The engine stamps its own snapshots, so no sampler can delay a
//! frame or shift a snapshot's timestamp. The file is
//! `postretro.memory_samples.v1` JSONL, whose format the reducer's docstring
//! defines (`tools/playback_trace_reduce.py`, Memory mode).
//!
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting, One command)

use std::io::Write;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;

pub(super) const SAMPLES_SCHEMA: &str = "postretro.memory_samples.v1";

/// Whether a series measures the engine's process or the whole machine. A
/// system-wide series never feeds host `unattributed`, and a process series
/// feeds it only when it declares so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Extent {
    Process,
    SystemWide,
}

impl Extent {
    fn key(self) -> &'static str {
        match self {
            Extent::Process => "process",
            Extent::SystemWide => "system_wide",
        }
    }
}

/// One series a sampler declares before its first point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SeriesDecl {
    pub(super) name: String,
    /// `os_process` for a process figure, `os_system` for a machine figure.
    pub(super) source_kind: &'static str,
    /// What the OS calls the figure, e.g. `WorkingSet64` or `rss`.
    pub(super) measure: String,
    pub(super) extent: Extent,
    /// Whether host `unattributed` reads this series. False when the figure
    /// holds memory no host row could ever name, such as driver commit for
    /// GPU allocations, and always false for a system-wide series.
    pub(super) feeds_host_unattributed: bool,
    /// What the figure holds, in plain words, for the summary to print
    /// beside it.
    pub(super) includes: &'static str,
}

/// One series' reading at one tick: bytes, or why the OS gave none.
pub(super) type Reading = (String, Result<u64, String>);

/// An OS query on its own thread. `sample` may block; a slow one thins only
/// the series it declares.
pub(super) trait Sampler: Send {
    fn series(&self) -> Vec<SeriesDecl>;
    fn cadence(&self) -> Duration;
    fn sample(&mut self) -> Vec<Reading>;
}

/// Wall-clock milliseconds since the Unix epoch, the time base the engine's
/// snapshots carry.
pub(super) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// The samples file: whole lines, each flushed, so a killed verb leaves
/// every line it wrote readable.
pub(super) struct SamplesWriter {
    out: Mutex<Box<dyn Write + Send>>,
}

impl SamplesWriter {
    pub(super) fn new(out: Box<dyn Write + Send>) -> Self {
        Self {
            out: Mutex::new(out),
        }
    }

    fn line(&self, value: serde_json::Value) {
        let mut line = value.to_string();
        line.push('\n');
        let mut out = self.out.lock().unwrap_or_else(|poison| poison.into_inner());
        // One write per line, so a reader never meets half of one. A write
        // failure loses a point, never the run: the summary reads the series
        // as thinner and names no figure it did not see.
        let _ = out.write_all(line.as_bytes()).and_then(|()| out.flush());
    }

    fn header(&self, platform: &str, samplers: &[Box<dyn Sampler>]) {
        self.line(json!({"kind": "samples", "schema": SAMPLES_SCHEMA}));
        for sampler in samplers {
            let cadence_ms = sampler.cadence().as_millis().max(1) as u64;
            for series in sampler.series() {
                self.line(json!({
                    "kind": "series",
                    "series": series.name,
                    "source": {"kind": series.source_kind, "measure": series.measure},
                    "extent": series.extent.key(),
                    "platform": platform,
                    "cadence_ms": cadence_ms,
                    "feeds_host_unattributed": series.feeds_host_unattributed
                        && series.extent == Extent::Process,
                    "includes": series.includes,
                }));
            }
        }
    }

    /// One reading, stamped at `query.stamp`, with the query's start and end
    /// as `query_ms` so the reducer can tell a slow query from a near one.
    fn point(&self, series: &str, query: QueryTime, reading: &Result<u64, String>) {
        let (unix_ms, query_ms) = (query.stamp(), [query.start_ms, query.end_ms]);
        self.line(match reading {
            Ok(bytes) => json!({
                "kind": "sample", "series": series, "unix_ms": unix_ms, "query_ms": query_ms,
                "bytes": bytes,
            }),
            Err(reason) => json!({
                "kind": "sample", "series": series, "unix_ms": unix_ms, "query_ms": query_ms,
                "unavailable": reason,
            }),
        });
    }

    /// When the engine process ended, for a killed run's span after its last
    /// memory window.
    pub(super) fn process_end(&self, unix_ms: u64) {
        self.line(json!({"kind": "process_end", "unix_ms": unix_ms}));
    }
}

/// A stop signal every sampler thread sleeps on, so a stop wakes it at once.
struct Stop {
    stopped: Mutex<bool>,
    wake: Condvar,
}

impl Stop {
    /// Sleep until `deadline` or a stop; true when stopped.
    fn wait_until(&self, deadline: Instant) -> bool {
        let mut stopped = self.stopped.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if *stopped {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            stopped = self
                .wake
                .wait_timeout(stopped, deadline - now)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    fn stop(&self) {
        *self.stopped.lock().unwrap_or_else(|p| p.into_inner()) = true;
        self.wake.notify_all();
    }
}

/// Running samplers. Dropping it without [`Sampling::finish`] leaves the
/// threads to end with the process.
pub(super) struct Sampling {
    stop: Arc<Stop>,
    threads: Vec<(JoinHandle<()>, Arc<Mutex<bool>>)>,
    pub(super) writer: Arc<SamplesWriter>,
}

impl Sampling {
    /// Write the header and every series declaration, then start one thread
    /// per sampler.
    pub(super) fn start(
        writer: SamplesWriter,
        platform: &str,
        samplers: Vec<Box<dyn Sampler>>,
    ) -> Self {
        writer.header(platform, &samplers);
        let writer = Arc::new(writer);
        let stop = Arc::new(Stop {
            stopped: Mutex::new(false),
            wake: Condvar::new(),
        });
        let threads = samplers
            .into_iter()
            .map(|sampler| {
                let done = Arc::new(Mutex::new(false));
                let thread_done = Arc::clone(&done);
                let (stop, writer) = (Arc::clone(&stop), Arc::clone(&writer));
                let handle = std::thread::Builder::new()
                    .name("measure-memory-sampler".to_string())
                    .spawn(move || {
                        sample_loop(sampler, &stop, &writer);
                        *thread_done.lock().unwrap_or_else(|p| p.into_inner()) = true;
                    })
                    .expect("a sampler thread starts");
                (handle, done)
            })
            .collect();
        Self {
            stop,
            threads,
            writer,
        }
    }

    /// Stop every sampler. One still inside a slow query after `grace` is
    /// left behind rather than waited on: the summary needs no more of it.
    pub(super) fn finish(self, grace: Duration) {
        self.stop.stop();
        let deadline = Instant::now() + grace;
        for (handle, done) in self.threads {
            while !*done.lock().unwrap_or_else(|p| p.into_inner()) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if *done.lock().unwrap_or_else(|p| p.into_inner()) {
                let _ = handle.join();
            }
        }
    }
}

/// When one OS query ran, in wall-clock milliseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QueryTime {
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
}

impl QueryTime {
    /// The query's middle: a reading may come from any moment inside it, so
    /// the point sits where it most likely was taken. The interval itself
    /// travels beside it.
    pub(super) fn stamp(self) -> u64 {
        self.start_ms + self.end_ms.saturating_sub(self.start_ms) / 2
    }
}

/// One sampler's ticks. Each point carries its query's start and end, so a
/// slow query never passes for a reading taken at one instant.
fn sample_loop(mut sampler: Box<dyn Sampler>, stop: &Stop, writer: &SamplesWriter) {
    let cadence = sampler.cadence().max(Duration::from_millis(1));
    let mut next = Instant::now();
    loop {
        if stop.wait_until(next) {
            return;
        }
        let start_ms = unix_ms();
        let readings = sampler.sample();
        let query = QueryTime {
            start_ms,
            end_ms: unix_ms().max(start_ms),
        };
        for (series, reading) in &readings {
            writer.point(series, query, reading);
        }
        next = next_tick(next, cadence, Instant::now());
    }
}

/// The next tick after `previous`, skipping every tick already past: a slow
/// sampler drops what it missed instead of bursting to catch up.
pub(super) fn next_tick(previous: Instant, cadence: Duration, now: Instant) -> Instant {
    let next = previous + cadence;
    if next > now {
        return next;
    }
    let behind = now.duration_since(next).as_nanos() / cadence.as_nanos();
    next + cadence * (behind as u32 + 1)
}
