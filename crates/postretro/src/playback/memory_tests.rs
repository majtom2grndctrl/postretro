// Playback's memory windows: one snapshot per window and none between, the
// window's peaks kept whatever peeks between closes, the span before the first
// row reported apart, the final window read before the GPU wait and written
// before `run_end`, and the record's copy of every event.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting, Camera-Route Playback)

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_memory::{
    Allocation, Amount, BuildProfile, Extent, Family, HighWater, HighWaterRead, Ledger,
    LedgerEntry, Lifetime, MemorySnapshot, Pool, PoolId, PoolPart, PoolRoom, PoolRow, ResourceKind,
    Scope, SnapshotParts, SwapchainRow,
};
use postretro_renderer::MemoryPanel;
use postretro_telemetry::{Envelope, Hub, HubConfig, Kind, Source};
use serde_json::Value;

use crate::playback::lifecycle::tests::{Run, frame, playing, record};

const MIB: u64 = 1 << 20;
const POOL_CAPACITY: u64 = 64 * 1024;
/// What the level holds the whole run: the ledger's row and the pool's bytes.
const LEVEL_BYTES: u64 = MIB;
const LEVEL_POOL_BYTES: u64 = 1_000;

/// The renderer's stand-in: a real ledger and one pool's footprint
/// high-water, read the way the renderer reads them, each read counted.
struct Gpu {
    ledger: Arc<Ledger>,
    footprint: HighWater,
    pool_bytes: Cell<u64>,
    takes: Cell<u32>,
    peeks: Cell<u32>,
    /// The fixed snapshot every read returns instead, when set.
    fixed: Option<MemorySnapshot>,
}

impl Gpu {
    fn new() -> Rc<Self> {
        Rc::new(Self::bare(None))
    }

    fn bare(fixed: Option<MemorySnapshot>) -> Self {
        Self {
            ledger: Arc::new(Ledger::new()),
            footprint: HighWater::new(),
            pool_bytes: Cell::new(0),
            takes: Cell::new(0),
            peeks: Cell::new(0),
            fixed,
        }
    }

    /// Records `bytes` of SH under a level claim.
    fn record(&self, bytes: u64, label: &'static str) -> LedgerEntry {
        let _claim = postretro_memory::scope(Family::Sh, Lifetime::LevelSet(4));
        self.ledger.record(Allocation {
            kind: ResourceKind::Buffer,
            bytes,
            bytes_assumed: false,
            label: Some(label),
        })
    }

    /// Releases `entry` and completes its epoch: the bytes leave the ledger.
    fn retire(&self, entry: LedgerEntry) {
        drop(entry);
        let closed = self.ledger.advance_epoch();
        self.ledger.complete_through(closed.epoch);
    }

    /// The pool now holds `bytes`.
    fn hold_pool(&self, bytes: u64) {
        self.pool_bytes.set(bytes);
        self.footprint.observe(bytes);
    }

    fn snapshot(&self, read: HighWaterRead) -> MemorySnapshot {
        let count = match read {
            HighWaterRead::Peek => &self.peeks,
            HighWaterRead::TakeWindow => &self.takes,
        };
        count.set(count.get() + 1);
        if let Some(fixed) = &self.fixed {
            return fixed.clone();
        }
        let live = self.pool_bytes.get();
        let since = self.footprint.since();
        let high_water = self.footprint.read(read, live);
        let scope = Scope {
            extent: Extent::Device,
            platform: "vulkan".into(),
            build_profile: BuildProfile::current(),
        };
        MemorySnapshot::build(
            self.ledger.summary_with(read),
            SnapshotParts {
                unix_ms: 1_765_000_000_000,
                device_scope: scope,
                swapchain: SwapchainRow::absent("no surface in a test"),
                host_rows: Vec::new(),
                pools: vec![Pool {
                    pool: PoolId::ShDense,
                    family: Family::Sh,
                    rows: vec![PoolRow {
                        part: PoolPart::Slots,
                        capacity_bytes: POOL_CAPACITY,
                        live_bytes: live,
                        reserved_bytes: 0,
                        mandatory: Amount::Bytes(0),
                        high_water_bytes: high_water,
                        room: PoolRoom::Unlisted {
                            free_bytes: POOL_CAPACITY - live,
                        },
                    }],
                    retiring_bytes: 0,
                    footprint_high_water_bytes: high_water,
                    high_water_since: since,
                }],
                independent_totals: Vec::new(),
                named_gaps: Vec::new(),
            },
        )
    }
}

/// Points `run`'s window snapshots at `gpu`.
fn read_from(run: &mut Run, gpu: &Rc<Gpu>) {
    let gpu = Rc::clone(gpu);
    run.app.playback.active.as_mut().unwrap().memory.source =
        Some(Rc::new(move |read| gpu.snapshot(read)));
}

fn scoped_hub() -> (Arc<Hub>, postretro_telemetry::scoped::ScopedHub) {
    let hub = Arc::new(Hub::start(HubConfig {
        memory: true,
        ..HubConfig::new(Source::Engine, "t")
    }));
    let scope = postretro_telemetry::scoped::install(Arc::clone(&hub));
    (hub, scope)
}

fn events(hub: &Hub) -> Vec<Envelope> {
    hub.lines()
        .iter()
        .map(|line| Envelope::parse_line(line).unwrap())
        .collect()
}

fn payloads(hub: &Hub, kind: Kind) -> Vec<Value> {
    events(hub)
        .into_iter()
        .filter(|event| event.kind == kind)
        .map(|event| event.payload)
        .collect()
}

fn memory_windows(hub: &Hub) -> Vec<Value> {
    payloads(hub, Kind::PlaybackMemoryWindow)
}

/// The snapshot an event or record entry carries.
fn snapshot_of(window: &Value) -> MemorySnapshot {
    serde_json::from_value(window["snapshot"].clone()).expect("the window carries a snapshot")
}

/// Plays `frames` frames, presenting and streaming each, calling `between`
/// with the frame's index before it.
fn play(run: &mut Run, frames: u64, mut between: impl FnMut(u64, &mut Run)) {
    let mut now = Instant::now();
    for k in 0..frames {
        between(k, run);
        now += Duration::from_millis(16);
        frame(&mut run.app, now, true, true);
    }
}

/// A 250-pose run over `gpu`. Load and Settling grow 8 MiB and the pool to
/// 9,000 bytes and give it back before the first row; window 0 grows 4 MiB
/// and the pool to 5,000 bytes from row 30 and gives it back at row 40;
/// windows 1 and 2 hold the level alone. `peek` runs between every frame,
/// as the dev panel, the live section and streaming window events would.
fn burst_run(gpu: &Rc<Gpu>, mut peek: impl FnMut(&Gpu)) -> Run {
    let level = gpu.record(LEVEL_BYTES, "level");
    gpu.hold_pool(LEVEL_POOL_BYTES);
    let load = gpu.record(8 * MIB, "load scratch");
    gpu.hold_pool(9_000);
    gpu.retire(load);
    gpu.hold_pool(LEVEL_POOL_BYTES);

    let mut run = playing(0, 250, &[]);
    read_from(&mut run, gpu);
    let mut burst = None;
    play(&mut run, 250, |k, _| {
        match k {
            30 => {
                burst = Some(gpu.record(4 * MIB, "burst"));
                gpu.hold_pool(5_000);
            }
            40 => {
                gpu.retire(burst.take().unwrap());
                gpu.hold_pool(LEVEL_POOL_BYTES);
            }
            _ => {}
        }
        peek(gpu);
    });
    assert!(run.app.playback.active.is_none(), "the route completed");
    drop(level);
    run
}

/// Window peaks as (ledger peak, SH family peak, pool footprint peak,
/// ledger total now).
fn peaks(snapshot: &MemorySnapshot) -> (u64, u64, u64, i64) {
    (
        snapshot.peaks.total_bytes,
        snapshot.peaks.family_bytes(Family::Sh),
        snapshot.pools[0].footprint_high_water_bytes,
        snapshot.ledger_total.bytes_value().unwrap(),
    )
}

// One memory window beside each playback window, the final partial included,
// each naming the same rows; the record carries every event the run emitted.
#[test]
fn memory_windows_close_beside_each_playback_window() {
    let (hub, _scope) = scoped_hub();
    let gpu = Gpu::new();
    let run = burst_run(&gpu, |_| {});
    crate::telemetry::end_engine_run(&Ok(()));

    let memory = memory_windows(&hub);
    let windows = payloads(&hub, Kind::PlaybackWindow);
    assert_eq!(windows.len(), 3, "two full windows and one partial");
    assert_eq!(
        memory.len(),
        4,
        "the span before the first row, then one per window"
    );
    assert_eq!(memory[0]["span"], "before_first_row");
    for key in ["window_index", "first_frame", "last_frame"] {
        assert!(
            memory[0][key].is_null(),
            "{key} is null before the first row"
        );
    }
    for (window, mem) in windows.iter().zip(&memory[1..]) {
        assert_eq!(mem["span"], "window");
        for key in ["window_index", "first_frame", "last_frame", "partial"] {
            assert_eq!(mem[key], window[key], "{key}");
        }
        assert!(mem["reason"].is_null());
        assert!(mem["snapshot"].is_object());
        assert_eq!(
            mem["unix_ms"], mem["snapshot"]["unix_ms"],
            "a window with a snapshot closes at its time"
        );
        assert_eq!(mem["snapshot"]["peaks"]["read"], "take_window");
    }
    assert_eq!(memory[3]["partial"], true);
    assert_eq!(
        (
            memory[3]["first_frame"].as_u64(),
            memory[3]["last_frame"].as_u64()
        ),
        (Some(240), Some(249))
    );

    // Each memory window follows its playback window, and all precede
    // `run_end`.
    let kinds: Vec<Kind> = events(&hub).iter().map(|event| event.kind).collect();
    let window_at: Vec<usize> = positions(&kinds, Kind::PlaybackWindow);
    let memory_at: Vec<usize> = positions(&kinds, Kind::PlaybackMemoryWindow);
    for (window, memory) in window_at.iter().zip(&memory_at[1..]) {
        assert_eq!(
            *memory,
            window + 1,
            "the memory window follows its playback window"
        );
    }
    assert_eq!(kinds.last(), Some(&Kind::RunEnd));

    let written = record(&run);
    assert_eq!(
        written["memory_windows"],
        Value::Array(memory),
        "the record copies every event"
    );
    assert_eq!(written["header"]["telemetry_run"], hub.run_id());
    assert_eq!(
        gpu.takes.get(),
        4,
        "one window snapshot per span, none between"
    );
}

fn positions(kinds: &[Kind], kind: Kind) -> Vec<usize> {
    kinds
        .iter()
        .enumerate()
        .filter_map(|(at, each)| (*each == kind).then_some(at))
        .collect()
}

// A run ending on a window's last row emits no empty partial memory window.
#[test]
fn a_run_ending_on_a_windows_last_row_emits_no_partial_memory_window() {
    let (hub, _scope) = scoped_hub();
    let gpu = Gpu::new();
    let mut run = playing(0, 240, &[]);
    read_from(&mut run, &gpu);
    play(&mut run, 240, |_, _| {});
    assert!(run.app.playback.active.is_none(), "the route completed");
    let memory = memory_windows(&hub);
    let spans: Vec<(&Value, &Value)> = memory
        .iter()
        .map(|window| (&window["span"], &window["partial"]))
        .collect();
    assert_eq!(
        spans,
        [
            (&Value::from("before_first_row"), &Value::from(false)),
            (&Value::from("window"), &Value::from(false)),
            (&Value::from("window"), &Value::from(false)),
        ]
    );
    assert_eq!(record(&run)["memory_windows"].as_array().unwrap().len(), 3);
    assert_eq!(gpu.takes.get(), 3);
}

// Growth that came and went inside window 0 stays in its snapshot, in
// the ledger's peak, the SH family's peak and the pool's footprint, while the
// ledger total reads what is held as it closes. Window 1 counts from there.
#[test]
fn window_snapshot_keeps_growth_that_retired_inside_the_window() {
    let (hub, _scope) = scoped_hub();
    let gpu = Gpu::new();
    burst_run(&gpu, |_| {});
    let memory = memory_windows(&hub);
    let level = LEVEL_BYTES as i64;
    assert_eq!(
        peaks(&snapshot_of(&memory[1])),
        (5 * MIB, 5 * MIB, 5_000, level),
        "window 0 keeps the burst it gave back"
    );
    for window in &memory[2..] {
        assert_eq!(
            peaks(&snapshot_of(window)),
            (LEVEL_BYTES, LEVEL_BYTES, LEVEL_POOL_BYTES, level),
            "a later window counts from the previous close"
        );
    }
}

// The dev panel, the live section and streaming window events peek
// between every frame; the windows read exactly what an unpeeked run reads.
#[test]
fn peeks_every_frame_leave_the_window_peaks() {
    let unpeeked = {
        let (hub, _scope) = scoped_hub();
        burst_run(&Gpu::new(), |_| {});
        memory_windows(&hub)
    };

    let (hub, _scope) = scoped_hub();
    let gpu = Gpu::new();
    let mut panel = MemoryPanel::default();
    let mut peeks_seen = 0;
    burst_run(&gpu, |gpu| {
        // The dev panel's own refresh, asked to read every frame.
        panel.request_refresh();
        assert!(panel.refresh_with(Instant::now(), |read| gpu.snapshot(read)));
        // The live section's own read.
        #[cfg(feature = "observe-live")]
        {
            let read = |read| gpu.snapshot(read);
            crate::observe_live::live_reads_tests::live_dump(
                true,
                true,
                crate::observe_live::LiveMemory::Read(&read),
            );
        }
        // A streaming window event's pool rows: a peek.
        std::hint::black_box(gpu.snapshot(HighWaterRead::Peek));
        peeks_seen += 1;
    });
    assert_eq!(peeks_seen, 250);
    assert!(
        gpu.peeks.get() >= 2 * 250,
        "every reader peeked every frame: {}",
        gpu.peeks.get()
    );
    assert_eq!(gpu.takes.get(), 4, "only the window snapshots take");
    let peeked = memory_windows(&hub);
    assert_eq!(peeked.len(), unpeeked.len());
    for (peeked, unpeeked) in peeked.iter().zip(&unpeeked) {
        assert_eq!(
            snapshot_of(peeked),
            snapshot_of(unpeeked),
            "{}",
            peeked["span"]
        );
    }
    assert_eq!(peaks(&snapshot_of(&peeked[1])).0, 5 * MIB);
}

// The run's first row closes the span before it, named apart: load and
// Settling's peak lands there, never in window 0.
#[test]
fn load_and_settling_peaks_close_apart_from_the_first_window() {
    let (hub, _scope) = scoped_hub();
    let gpu = Gpu::new();
    burst_run(&gpu, |_| {});
    let memory = memory_windows(&hub);
    assert_eq!(memory[0]["span"], "before_first_row");
    assert_eq!(
        peaks(&snapshot_of(&memory[0])),
        (9 * MIB, 9 * MIB, 9_000, LEVEL_BYTES as i64),
        "the load's peak, given back before the first row"
    );
    assert_eq!(memory[1]["window_index"], 0);
    assert_eq!(
        memory[1]["first_frame"], 0,
        "window 0 starts at the first row"
    );
    let first = snapshot_of(&memory[1]);
    assert!(first.peaks.total_bytes < 9 * MIB && first.pools[0].footprint_high_water_bytes < 9_000);
}

// A frame that closes no window reads no snapshot and allocates nothing for
// memory; the frame that closes one reads exactly one.
#[test]
fn a_frame_closing_no_window_builds_no_snapshot() {
    let gpu = Gpu::new();
    let _level = gpu.record(LEVEL_BYTES, "level");
    let mut run = playing(0, 250, &[]);
    read_from(&mut run, &gpu);
    let mut now = Instant::now();
    let mut step = |run: &mut Run| {
        now += Duration::from_millis(16);
        frame(&mut run.app, now, true, true);
    };
    step(&mut run);
    assert_eq!(
        gpu.takes.get(),
        1,
        "the first row closes the span before it"
    );

    let control = crate::alloc_probe::AllocSnapshot::arm();
    std::hint::black_box(Box::new(7_u64));
    assert!(
        control.allocs_since() >= 1,
        "probe must count in this binary"
    );

    let probe = crate::alloc_probe::AllocSnapshot::arm();
    for _ in 1..crate::playback::window::WINDOW_ROWS - 1 {
        step(&mut run);
    }
    assert_eq!(probe.allocs_since(), 0, "rows 1..=118 allocate nothing");
    assert_eq!(gpu.takes.get() + gpu.peeks.get(), 1, "and read no snapshot");
    step(&mut run);
    assert_eq!(gpu.takes.get(), 2, "row 119 closes window 0 and reads one");
}

// Every ending reads its final snapshot before the GPU wait, while the
// level is installed, and closes the window before the record's write and
// `run_end`. The read happens in `end_playback_run`'s first steps.
#[test]
fn end_playback_run_reads_memory_before_the_gpu_wait_and_writes_after() {
    const LIFECYCLE: &str = include_str!("lifecycle.rs");
    let start = LIFECYCLE
        .find("fn end_playback_run(")
        .expect("end_playback_run");
    let body = &LIFECYCLE[start..];
    let at = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("`{needle}` not in end_playback_run"))
    };
    let order = [
        at(".read(self.renderer.as_ref(), self.session.as_ref())"),
        at("self.playback_finish_gpu(&mut active);"),
        at("active.windows.finish("),
        at(".close_window(closed, final_memory, &mut active.record)"),
        at(".set_telemetry_run("),
        at("active.record.write(&report)"),
    ];
    assert!(order.is_sorted(), "{order:?}");
}

// Every ending kind: an aborted run's final memory window lands in its
// record and before `run_end`; a run stalled before its first row closes the
// span before it, and stays marked aborted.
#[test]
fn every_ending_writes_its_final_memory_window_before_run_end() {
    let (hub, _scope) = scoped_hub();
    let gpu = Gpu::new();
    let mut run = playing(0, 50, &[]);
    read_from(&mut run, &gpu);
    play(&mut run, 10, |_, _| {});
    assert!(
        run.app
            .playback_abort(Some("level change requested".to_string()))
    );
    crate::telemetry::end_engine_run(&Ok(()));
    let kinds: Vec<Kind> = events(&hub).iter().map(|event| event.kind).collect();
    let last_memory = *positions(&kinds, Kind::PlaybackMemoryWindow)
        .last()
        .unwrap();
    assert!(last_memory < kinds.len() - 1 && kinds.last() == Some(&Kind::RunEnd));
    let memory = memory_windows(&hub);
    assert_eq!(memory.len(), 2);
    assert_eq!(
        (
            memory[1]["partial"].as_bool(),
            memory[1]["last_frame"].as_u64()
        ),
        (Some(true), Some(9))
    );
    let written = record(&run);
    assert_eq!(written["header"]["outcome"], "aborted");
    assert_eq!(written["memory_windows"], Value::Array(memory));

    // Stalled before any row: one memory window, the load's.
    let (hub, _scope) = scoped_hub();
    let gpu = Gpu::new();
    let mut run = playing(0, 5, &[]);
    read_from(&mut run, &gpu);
    run.app
        .playback_check_stall(Instant::now() + Duration::from_secs(24 * 60 * 60));
    assert!(run.app.playback.active.is_none(), "the stall ended the run");
    let memory = memory_windows(&hub);
    assert_eq!(memory.len(), 1);
    assert_eq!(memory[0]["span"], "before_first_row");
    let written = record(&run);
    assert_eq!(written["header"]["outcome"], "aborted");
    assert!(written["rows"].as_array().unwrap().is_empty());
    assert_eq!(written["memory_windows"], Value::Array(memory));
}

// With no renderer the event still closes, its snapshot null and the reason
// named; a pawn's life-state and teleport changes ride on the window that
// saw them, each named once.
#[test]
fn memory_windows_name_life_changes_and_a_missing_renderer() {
    let (hub, _scope) = scoped_hub();
    let mut run = playing(0, 130, &[]);
    let key = crate::playback::marks::LifeKey {
        pawn: 7,
        teleport_generation: 1,
        life_state: 0,
        life_state_entry: 0,
        table_revision: 1,
    };
    play(&mut run, 130, |k, run| {
        let record = &mut run.app.playback.active.as_mut().unwrap().record;
        match k {
            5 => record.push_life_state(Some(key), None, None),
            125 => record.push_life_state(
                Some(crate::playback::marks::LifeKey {
                    teleport_generation: 2,
                    ..key
                }),
                None,
                Some(key),
            ),
            _ => {}
        }
    });
    let memory = memory_windows(&hub);
    assert_eq!(memory.len(), 3);
    for window in &memory {
        assert!(window["snapshot"].is_null());
        assert_eq!(window["reason"], "no renderer existed to read the ledger");
        assert!(
            window["unix_ms"].as_u64().is_some_and(|ms| ms > 0),
            "a window with no snapshot still names when it closed: {window}"
        );
    }
    let changes = |window: &Value| -> Vec<Value> {
        window["life_states"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["changes"].clone())
            .collect()
    };
    assert!(changes(&memory[0]).is_empty());
    assert_eq!(changes(&memory[1]), [serde_json::json!(["pawn"])]);
    assert_eq!(changes(&memory[2]), [serde_json::json!(["teleport"])]);
    assert_eq!(memory[2]["life_states"][0]["frame"], 125);
}

/// Plays a two-pose run whose every memory read returns `snapshot`: its
/// memory window events and its written record.
fn played_with(snapshot: &MemorySnapshot) -> (Vec<Value>, Value) {
    let (hub, _scope) = scoped_hub();
    let gpu = Rc::new(Gpu::bare(Some(snapshot.clone())));
    let mut run = playing(0, 2, &[]);
    read_from(&mut run, &gpu);
    play(&mut run, 2, |_, _| {});
    assert!(run.app.playback.active.is_none(), "the route completed");
    (memory_windows(&hub), record(&run))
}

/// Memory readers: the `playback_memory_window` event, through the sink's
/// bytes.
pub(crate) fn through_memory_window_event(snapshot: &MemorySnapshot) -> MemorySnapshot {
    let (events, _) = played_with(snapshot);
    let window = events.last().expect("a memory window");
    assert_eq!(window["span"], "window");
    snapshot_of(window)
}

/// Memory readers: the v2 playback record, through the written file.
pub(crate) fn through_playback_record(snapshot: &MemorySnapshot) -> MemorySnapshot {
    let (_, record) = played_with(snapshot);
    let window = record["memory_windows"]
        .as_array()
        .and_then(|windows| windows.last())
        .expect("the record carries its memory windows");
    snapshot_of(window)
}

// The event and the record each carry the window's snapshot whole; the
// capture module's readers test sets them beside every other memory reader.
#[test]
fn the_event_and_the_record_carry_the_window_snapshot_whole() {
    let gpu = Gpu::new();
    let _level = gpu.record(LEVEL_BYTES, "level");
    gpu.hold_pool(LEVEL_POOL_BYTES);
    let snapshot = gpu.snapshot(HighWaterRead::TakeWindow);
    assert_eq!(through_memory_window_event(&snapshot), snapshot);
    assert_eq!(through_playback_record(&snapshot), snapshot);
}

// With playback off and no reader asking, nothing builds a snapshot: every
// engine call that builds one sits in a reader that runs on request (a
// capture, a live `memory` request) or in this window close, and inactive
// playback hooks allocate nothing (`inactive_playback_hooks_allocate_nothing`).
// In the renderer only the dev panel's block builds one, and only while open.
#[test]
fn only_readers_on_request_and_the_window_close_build_a_snapshot() {
    use crate::session::level_streaming::drain_cap_tests::{
        TEST, ungated_mentions, workspace_root,
    };
    let builders = ["memory_snapshot(", "memory_snapshot_with("];
    let normalized = |mentions: Vec<String>| -> Vec<String> {
        mentions
            .into_iter()
            .map(|mention| mention.replace('\\', "/"))
            .collect()
    };
    let engine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let in_engine = normalized(ungated_mentions(&engine, &[TEST], &builders));
    assert!(
        in_engine
            .iter()
            .any(|mention| mention.contains("playback/memory.rs")),
        "the scan reaches the window close: {in_engine:#?}"
    );
    for mention in &in_engine {
        assert!(
            mention.contains("capture/")
                || mention.contains("observe_live/live_reads.rs")
                || mention.contains("playback/memory.rs"),
            "{mention} builds a memory snapshot outside a reader"
        );
    }
    let renderer = workspace_root().join("crates/renderer/src");
    let in_renderer = normalized(ungated_mentions(&renderer, &[TEST], &builders));
    assert!(
        in_renderer
            .iter()
            .any(|mention| mention.contains("render/debug_ui/memory_block.rs")),
        "the scan reaches the dev panel: {in_renderer:#?}"
    );
    for mention in &in_renderer {
        assert!(
            mention.contains("render/debug_ui/memory_block.rs")
                || mention.contains("render/memory_snapshot.rs"),
            "{mention} builds a memory snapshot outside a reader"
        );
    }
}
