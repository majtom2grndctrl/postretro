//! The samplers' independence and the samples file's shape.
//!
//! See: context/lib/testing_guide.md

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::sampling::{
    Extent, QueryTime, Reading, SAMPLES_SCHEMA, Sampler, SamplesWriter, Sampling, SeriesDecl,
    next_tick,
};

/// A writer the test reads while the samplers write.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Shared {
    /// Every whole line so far. The writer lands each line in one write, and
    /// a line still counts only once its newline has landed, so a reader
    /// racing a sampler thread never parses half of one.
    fn lines(&self) -> Vec<Value> {
        let mut bytes = self.0.lock().unwrap().clone();
        bytes.truncate(
            bytes
                .iter()
                .rposition(|&b| b == b'\n')
                .map_or(0, |at| at + 1),
        );
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).expect("every line is whole JSON"))
            .collect()
    }

    fn points(&self, series: &str) -> Vec<Value> {
        self.lines()
            .into_iter()
            .filter(|line| line["kind"] == "sample" && line["series"] == series)
            .collect()
    }
}

/// A fake OS query. A gated one blocks inside its first query, after saying
/// it entered, until the test releases it.
struct Fake {
    name: &'static str,
    cadence: Duration,
    calls: Arc<AtomicUsize>,
    gate: Option<(Sender<()>, Receiver<()>)>,
}

impl Sampler for Fake {
    fn series(&self) -> Vec<SeriesDecl> {
        vec![SeriesDecl {
            name: self.name.to_string(),
            source_kind: "os_process",
            measure: "fake".to_string(),
            extent: Extent::Process,
            feeds_host_unattributed: true,
            includes: "a fake figure",
        }]
    }
    fn cadence(&self) -> Duration {
        self.cadence
    }
    fn sample(&mut self) -> Vec<Reading> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some((entered, release)) = self.gate.take() {
            entered.send(()).unwrap();
            release.recv().unwrap();
        }
        vec![(self.name.to_string(), Ok(call as u64 * 4096))]
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A sampler stuck far past its cadence holds up no other series: the fast
/// one keeps every point it takes while the slow one is blocked, and the
/// slow one, once released, skips the ticks it missed instead of writing a
/// burst of catch-up points. The engine stamps its own snapshots, so nothing
/// here can move a frame or a snapshot time.
#[test]
fn slow_sampler_thins_own_series() {
    let out = Shared::default();
    let fast_calls = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let fast = Fake {
        name: "fast",
        cadence: Duration::from_millis(5),
        calls: Arc::clone(&fast_calls),
        gate: None,
    };
    let slow = Fake {
        name: "slow",
        cadence: Duration::from_millis(20),
        calls: Arc::new(AtomicUsize::new(0)),
        gate: Some((entered_tx, release_rx)),
    };
    let sampling = Sampling::start(
        SamplesWriter::new(Box::new(out.clone())),
        "test",
        vec![Box::new(fast), Box::new(slow)],
    );

    entered_rx
        .recv()
        .expect("the slow sampler enters its query");
    let fast_before = out.points("fast").len();
    wait_for("30 fast points while the slow query blocks", || {
        out.points("fast").len() >= fast_before + 30
    });
    assert!(
        out.points("slow").is_empty(),
        "the blocked sampler wrote nothing"
    );

    release_tx.send(()).unwrap();
    wait_for("the slow point after release", || {
        out.points("slow").len() >= 3
    });
    sampling.finish(Duration::from_secs(5));

    let fast_points = out.points("fast");
    assert_eq!(
        fast_points.len(),
        fast_calls.load(Ordering::SeqCst),
        "every fast query wrote its point"
    );
    let slow_times: Vec<u64> = out
        .points("slow")
        .iter()
        .map(|point| point["unix_ms"].as_u64().unwrap())
        .collect();
    for pair in slow_times.windows(2) {
        assert!(
            pair[1] - pair[0] >= 10,
            "the slow series caught up in a burst instead of skipping: {slow_times:?}"
        );
    }
    // The blocked query's point carries the whole wait: 30 fast points at a
    // 5 ms cadence landed inside it, so it ran at least 145 ms.
    let query = &out.points("slow")[0]["query_ms"];
    let (start, end) = (query[0].as_u64().unwrap(), query[1].as_u64().unwrap());
    assert!(
        end - start >= 100,
        "the slow query's interval names its length: {start}..{end}"
    );
}

#[test]
fn a_point_is_stamped_inside_its_query() {
    let query = QueryTime {
        start_ms: 1_000,
        end_ms: 1_801,
    };
    assert_eq!(query.stamp(), 1_400);
    let instant = QueryTime {
        start_ms: 7,
        end_ms: 7,
    };
    assert_eq!(instant.stamp(), 7);
}

#[test]
fn a_missed_tick_is_skipped_never_queued() {
    let start = Instant::now();
    let cadence = Duration::from_millis(100);
    // On time: the next tick is one cadence on.
    assert_eq!(next_tick(start, cadence, start), start + cadence);
    // 350 ms late: three ticks were missed and are dropped.
    let late = start + Duration::from_millis(450);
    assert_eq!(
        next_tick(start, cadence, late),
        start + Duration::from_millis(500)
    );
    // Exactly on a later tick: that tick is past, so the one after.
    let on_tick = start + Duration::from_millis(200);
    assert_eq!(
        next_tick(start, cadence, on_tick),
        start + Duration::from_millis(300)
    );
}

/// The file reads as the reducer's `postretro.memory_samples.v1`: a header,
/// one declaration per series before any point, points with bytes or an
/// unavailable reason, and a `process_end`.
#[test]
fn samples_file_matches_the_reducer_format() {
    struct Twice;
    impl Sampler for Twice {
        fn series(&self) -> Vec<SeriesDecl> {
            vec![
                SeriesDecl {
                    name: "working_set".into(),
                    source_kind: "os_process",
                    measure: "WorkingSet64".into(),
                    extent: Extent::Process,
                    feeds_host_unattributed: true,
                    includes: "resident pages",
                },
                SeriesDecl {
                    name: "vram".into(),
                    source_kind: "os_system",
                    measure: "inUseVidMemoryBytes".into(),
                    extent: Extent::SystemWide,
                    // A system-wide series is written as feeding nothing,
                    // whatever it declares.
                    feeds_host_unattributed: true,
                    includes: "every process's GPU memory",
                },
            ]
        }
        fn cadence(&self) -> Duration {
            Duration::from_millis(1500)
        }
        fn sample(&mut self) -> Vec<Reading> {
            vec![
                ("working_set".into(), Ok(123)),
                (
                    "vram".into(),
                    Err("ioreg lists no inUseVidMemoryBytes".into()),
                ),
            ]
        }
    }
    let out = Shared::default();
    let sampling = Sampling::start(
        SamplesWriter::new(Box::new(out.clone())),
        "windows",
        vec![Box::new(Twice)],
    );
    wait_for("the first tick", || out.points("vram").len() == 1);
    sampling.writer.process_end(42);
    sampling.finish(Duration::from_secs(5));

    let lines = out.lines();
    assert_eq!(lines[0]["kind"], "samples");
    assert_eq!(lines[0]["schema"], SAMPLES_SCHEMA);
    assert_eq!(lines[1]["kind"], "series");
    assert_eq!(lines[1]["series"], "working_set");
    assert_eq!(lines[1]["source"]["kind"], "os_process");
    assert_eq!(lines[1]["source"]["measure"], "WorkingSet64");
    assert_eq!(lines[1]["extent"], "process");
    assert_eq!(lines[1]["platform"], "windows");
    assert_eq!(lines[1]["cadence_ms"], 1500);
    assert_eq!(lines[1]["feeds_host_unattributed"], true);
    assert_eq!(lines[1]["includes"], "resident pages");
    assert_eq!(lines[2]["extent"], "system_wide");
    assert_eq!(lines[2]["feeds_host_unattributed"], false);
    assert_eq!(lines[2]["includes"], "every process's GPU memory");
    let working = &out.points("working_set")[0];
    assert_eq!(working["bytes"], 123);
    // The stamp sits inside the query that took the reading.
    let stamp = working["unix_ms"].as_u64().unwrap();
    let query: Vec<u64> = working["query_ms"]
        .as_array()
        .expect("each point carries its query's start and end")
        .iter()
        .map(|ms| ms.as_u64().unwrap())
        .collect();
    assert_eq!(query.len(), 2);
    assert!(query[0] <= stamp && stamp <= query[1], "{query:?} {stamp}");
    let vram = &out.points("vram")[0];
    assert!(vram.get("bytes").is_none(), "absent is never zero");
    assert_eq!(vram["unavailable"], "ioreg lists no inUseVidMemoryBytes");
    let end = lines
        .iter()
        .find(|line| line["kind"] == "process_end")
        .unwrap();
    assert_eq!(end["unix_ms"], 42);
}
