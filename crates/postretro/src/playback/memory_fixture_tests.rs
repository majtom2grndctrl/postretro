// The engine's memory window telemetry as the playback reducer reads it: a
// short run played through the engine's own playback path and telemetry hub,
// checked against the fixture the reducer's Python tests load. A field the
// engine renames or drops then fails here or there, never first in a real run.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting, Camera-Route Playback) ·
//      context/lib/testing_guide.md §3 (Telemetry assertions)

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_memory::{
    Allocation, Amount, BuildProfile, Extent, Family, FreeRuns, GapTreatment, HighWaterRead,
    HighWaterSince, HostReading, LayerRoom, Ledger, LedgerEntry, Lifetime, MemorySnapshot,
    NamedGap, Pool, PoolId, PoolPart, PoolRoom, PoolRow, ResourceKind, Scope, SnapshotParts,
    Source as TotalSource, SwapchainRow, Total,
};
use postretro_telemetry::{ENVELOPE_VERSION, Envelope, Hub, HubConfig, Kind, Level, Source};
use serde_json::Value;

use crate::playback::lifecycle::tests::{frame, playing};
use crate::playback::marks::LifeKey;

/// Set to `1` to write the fixture from this run instead of comparing.
const BLESS_ENV: &str = "POSTRETRO_BLESS_FIXTURES";
/// From the workspace root.
const FIXTURE: &str = "tools/playback_reduce/fixtures/engine_memory_events.jsonl";

/// The envelope's wall-clock fields, pinned so the fixture never changes
/// between runs: the run id, `run_start`'s epoch and each event's `t_ms`.
const RUN_ID: &str = "fixture-run";
const EPOCH_MS: u64 = 1_765_000_000_000;
/// Each memory span's close, ms after `run_start`: the span before the first
/// row, window 0, then the partial window 1. A snapshot's `unix_ms` is
/// `EPOCH_MS` plus its close, so envelope time and snapshot time agree.
const CLOSE_T_MS: [u64; 3] = [5_000, 6_920, 7_080];
const RUN_END_T_MS: u64 = 7_100;

const ARGV: [&str; 6] = [
    "postretro-engine",
    "--camera-route",
    "routes/fixture.txt",
    "--camera-route-report",
    "fixture.playback.json",
    "maps/fixture.prl",
];
const MAP: &str = "maps/fixture.prl";

/// 130 route rows: window 0 holds rows 0..=119, the partial window 1 rows
/// 120..=129.
const ROUTE_POSES: usize = 130;
/// The frame whose life-state change the partial window names.
const TELEPORT_FRAME: usize = 125;

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;
const SH_SLOT_BYTES: u64 = 4 * KIB;
const SH_SLOTS: u64 = 256;
const LAYER_BYTES: u64 = 4 * MIB;
const LIGHTMAP_LAYERS: u32 = 4;
const SWAPCHAIN: (u32, u32, u64, u32) = (1920, 1080, 4, 3);

fn workspace_root() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn allocation(kind: ResourceKind, bytes: u64, label: &'static str) -> Allocation<'static> {
    Allocation {
        kind,
        bytes,
        bytes_assumed: false,
        label: Some(label),
    }
}

fn signed(bytes: u64) -> i64 {
    i64::try_from(bytes).expect("fixture bytes fit a total")
}

/// The renderer's stand-in: a real ledger holding a level, and fixed pool
/// rows per span, each read counted.
struct FixtureGpu {
    ledger: Arc<Ledger>,
    /// The level's rows, held for the run.
    _held: Vec<LedgerEntry>,
    reads: Cell<usize>,
}

impl FixtureGpu {
    fn new() -> FixtureGpu {
        let ledger = Arc::new(Ledger::new());
        let mut held = Vec::new();
        for (family, lifetime, kind, bytes, label) in [
            (
                Family::WorldGeometry,
                Lifetime::LevelSet(1),
                ResourceKind::Buffer,
                4 * MIB,
                "world vertices",
            ),
            (
                Family::Sh,
                Lifetime::LevelSet(1),
                ResourceKind::Texture,
                SH_SLOTS * SH_SLOT_BYTES,
                "sh dense atlas",
            ),
            (
                Family::Lightmap,
                Lifetime::LevelSet(1),
                ResourceKind::Texture,
                u64::from(LIGHTMAP_LAYERS + 1) * LAYER_BYTES,
                "lightmap pool",
            ),
            (
                Family::SceneTargets,
                Lifetime::Device,
                ResourceKind::Texture,
                8 * MIB,
                "scene color",
            ),
        ] {
            let _claim = postretro_memory::scope(family, lifetime);
            held.push(ledger.record(allocation(kind, bytes, label)));
        }
        // Created outside every claim: the `unclaimed` row a forgotten owner
        // leaves.
        held.push(ledger.record(allocation(ResourceKind::Buffer, 4 * KIB, "stray uniforms")));
        FixtureGpu {
            ledger,
            _held: held,
            reads: Cell::new(0),
        }
    }

    fn snapshot(&self, read: HighWaterRead) -> MemorySnapshot {
        let span = self.reads.get();
        assert!(
            span < CLOSE_T_MS.len(),
            "a memory read past the run's three spans"
        );
        self.reads.set(span + 1);
        match span {
            // Window 0: the lightmap pool grew, and its old 16 MiB generation
            // retired inside the window. The window's peaks keep it.
            1 => {
                let old = {
                    let _claim = postretro_memory::scope(Family::Lightmap, Lifetime::Retiring);
                    self.ledger.record(allocation(
                        ResourceKind::Texture,
                        u64::from(LIGHTMAP_LAYERS) * LAYER_BYTES,
                        "lightmap pool (retired generation)",
                    ))
                };
                drop(old);
                let closed = self.ledger.advance_epoch();
                self.ledger.complete_through(closed.epoch);
            }
            // Window 1: a staging buffer released, its GPU work not yet done.
            2 => {
                let staging = {
                    let _claim = postretro_memory::scope(Family::Staging, Lifetime::Device);
                    self.ledger.record(allocation(
                        ResourceKind::Buffer,
                        256 * KIB,
                        "upload staging",
                    ))
                };
                drop(staging);
            }
            _ => {}
        }
        let summary = self.ledger.summary_with(read);
        let ledger_bytes = summary.bytes();
        MemorySnapshot::build(summary, snapshot_parts(span, ledger_bytes))
    }
}

fn device_scope() -> Scope {
    Scope {
        extent: Extent::Device,
        platform: "dx12".into(),
        build_profile: BuildProfile::NoDebugAssertions,
    }
}

fn snapshot_parts(span: usize, ledger_bytes: u64) -> SnapshotParts {
    let (width, height, texel, images) = SWAPCHAIN;
    let swapchain = SwapchainRow::derived(width, height, "Bgra8UnormSrgb", texel, images);
    let swapchain_bytes = swapchain.bytes().expect("a derived row has bytes");
    SnapshotParts {
        unix_ms: EPOCH_MS + CLOSE_T_MS[span],
        device_scope: device_scope(),
        swapchain,
        host_rows: vec![HostReading {
            owner: "level streaming".into(),
            name: "sh read scratch".into(),
            reserved_bytes: 2 * MIB,
        }],
        pools: vec![sh_dense_pool(span), lightmap_pool(span)],
        independent_totals: vec![
            Total::bytes(
                TotalSource::AllocatorAllocated,
                device_scope(),
                signed(ledger_bytes + 3 * MIB),
            ),
            Total::bytes(
                TotalSource::AllocatorReserved,
                device_scope(),
                signed(ledger_bytes + 24 * MIB),
            ),
        ],
        named_gaps: named_gaps(swapchain_bytes),
    }
}

/// The SH dense atlas: one `slots` row, its free room as runs.
fn sh_dense_pool(span: usize) -> Pool {
    let capacity = SH_SLOTS * SH_SLOT_BYTES;
    // (address high-water, holes, live peak) in slots.
    let (addressed, holes, peak): (u64, &[(u64, u64)], u64) = match span {
        0 => (102, &[(10, 2)][..], 120),
        1 => (182, &[(10, 2)][..], 200),
        _ => (182, &[(10, 2), (50, 30)][..], 180),
    };
    let free_slots: u64 = holes.iter().map(|(_, len)| len).sum();
    let live = (addressed - free_slots) * SH_SLOT_BYTES;
    Pool {
        pool: PoolId::ShDense,
        family: Family::Sh,
        rows: vec![PoolRow {
            part: PoolPart::Slots,
            capacity_bytes: capacity,
            live_bytes: live,
            reserved_bytes: 0,
            mandatory: Amount::Bytes(signed(64 * SH_SLOT_BYTES)),
            high_water_bytes: peak * SH_SLOT_BYTES,
            room: PoolRoom::Runs(FreeRuns::from_units(
                SH_SLOT_BYTES,
                holes.iter().copied(),
                addressed,
                capacity,
            )),
        }],
        retiring_bytes: 0,
        footprint_high_water_bytes: capacity,
        high_water_since: high_water_since(span),
    }
}

/// The baseline a pool's peaks count from as span `span` reads them: its
/// creation before any window snapshot took them, then the takes so far.
fn high_water_since(span: usize) -> HighWaterSince {
    match span {
        0 => HighWaterSince::Created,
        takes => HighWaterSince::WindowTake {
            takes: takes as u64,
        },
    }
}

/// The streamed lightmap pool: a `layers` row holding room for demand, and
/// the `spare` layer, never free and never live.
fn lightmap_pool(span: usize) -> Pool {
    let usable = u64::from(LIGHTMAP_LAYERS) * LAYER_BYTES;
    let active = usable + LAYER_BYTES;
    // (live, held room, free whole layers, live peak, footprint peak).
    let (live, held, free_layers, peak, footprint): (u64, u64, u32, u64, u64) = match span {
        0 => (6 * MIB, MIB, 2, 7 * MIB, active),
        // The retired 16 MiB generation stood beside the active one.
        1 => (9 * MIB, 2 * MIB, 1, 10 * MIB, active + usable),
        _ => (8 * MIB, 512 * KIB, 1, 9 * MIB, active),
    };
    let free_whole_bytes = u64::from(free_layers) * LAYER_BYTES;
    Pool {
        pool: PoolId::Lightmap,
        family: Family::Lightmap,
        rows: vec![
            PoolRow {
                part: PoolPart::Layers,
                capacity_bytes: usable,
                live_bytes: live,
                reserved_bytes: 0,
                mandatory: Amount::Bytes(signed(5 * MIB)),
                high_water_bytes: peak,
                room: PoolRoom::Layers(LayerRoom {
                    layers: LIGHTMAP_LAYERS,
                    layer_bytes: LAYER_BYTES,
                    free_whole_layers: free_layers,
                    free_whole_layer_bytes: free_whole_bytes,
                    held_room_bytes: held,
                    band_headroom_bytes: usable - live - held - free_whole_bytes,
                }),
            },
            PoolRow {
                part: PoolPart::Spare,
                capacity_bytes: active - usable,
                live_bytes: 0,
                reserved_bytes: 0,
                mandatory: Amount::Bytes(0),
                high_water_bytes: 0,
                room: PoolRoom::Spare,
            },
        ],
        retiring_bytes: 0,
        footprint_high_water_bytes: footprint,
        high_water_since: high_water_since(span),
    }
}

/// The renderer's named gaps, as a dev-tools build with a surface names them.
fn named_gaps(swapchain_bytes: u64) -> Vec<NamedGap> {
    let in_unattributed = |why: &str| GapTreatment::InUnattributed { why: why.into() };
    vec![
        NamedGap::new(
            "query_sets",
            GapTreatment::LedgerRows {
                family: Family::QuerySets,
            },
        ),
        NamedGap::new(
            "swapchain",
            GapTreatment::DerivedRow {
                bytes: swapchain_bytes,
            },
        ),
        NamedGap::new(
            "glyphon",
            in_unattributed("glyphon creates its atlas and buffers inside its own crate"),
        ),
        NamedGap::new(
            "egui_wgpu",
            in_unattributed("egui-wgpu creates the debug panel's resources inside its own crate"),
        ),
        NamedGap::new(
            "wgpu_staging",
            in_unattributed("wgpu stages queue writes in its own buffers"),
        ),
        NamedGap::new(
            "driver_padding",
            in_unattributed("the driver's alignment and placement padding"),
        ),
    ]
}

/// The run's telemetry as the sink writes it, its wall-clock envelope fields
/// pinned: `run_start`, then each span's events, then `run_end`. Every
/// payload is the engine's own serialization, byte for byte, but
/// `run_start`'s `epoch_ms`.
fn engine_memory_events() -> String {
    let hub = Arc::new(Hub::start(HubConfig {
        argv: ARGV.iter().map(|arg| (*arg).to_string()).collect(),
        memory: true,
        ..HubConfig::new(Source::Engine, "0.0.0-fixture")
    }));
    let _scope = postretro_telemetry::scoped::install(Arc::clone(&hub));
    let gpu = Rc::new(FixtureGpu::new());
    let mut run = playing(0, ROUTE_POSES, &[]);
    // The running level a commit names, set after the test app is built so
    // nothing in its setup clears it.
    hub.set_level(Some(Level {
        generation: 1,
        map: MAP.into(),
    }));
    let source = Rc::clone(&gpu);
    run.app.playback.active.as_mut().unwrap().memory.source =
        Some(Rc::new(move |read| source.snapshot(read)));
    let before = LifeKey {
        pawn: 7,
        teleport_generation: 1,
        life_state: 0,
        life_state_entry: 1,
        table_revision: 1,
    };
    let mut now = Instant::now();
    for k in 0..ROUTE_POSES {
        if k == TELEPORT_FRAME {
            let teleported = LifeKey {
                teleport_generation: 2,
                ..before
            };
            run.app
                .playback
                .active
                .as_mut()
                .unwrap()
                .record
                .push_life_state(Some(teleported), Some("alive".into()), Some(before));
        }
        now += Duration::from_millis(16);
        frame(&mut run.app, now, true, true);
    }
    assert!(run.app.playback.active.is_none(), "the route completed");
    assert_eq!(gpu.reads.get(), CLOSE_T_MS.len(), "one read per span");
    crate::telemetry::end_engine_run(&Ok(()));
    pin_envelopes(&hub.lines())
}

/// Keeps the kinds the reducer reads, renumbered, with the run id, `t_ms`
/// and `run_start`'s epoch pinned. A log line a tee adds, or a producer
/// state, depends on the test binary, so it is left out.
fn pin_envelopes(lines: &[String]) -> String {
    let mut out = String::new();
    let mut seq = 0;
    for line in lines {
        let envelope = Envelope::parse_line(line).expect("the hub writes current envelopes");
        let span = || {
            envelope.payload["window_index"]
                .as_u64()
                .map_or(0, |index| index as usize + 1)
        };
        let t_ms = match envelope.kind {
            Kind::RunStart => 0,
            Kind::PlaybackWindow | Kind::PlaybackMemoryWindow => CLOSE_T_MS[span()],
            Kind::RunEnd => RUN_END_T_MS,
            _ => continue,
        };
        let source_at = line
            .find(",\"source\":")
            .expect("an envelope names its source after its time");
        let mut pinned = format!(
            "{{\"v\":{ENVELOPE_VERSION},\"run\":\"{RUN_ID}\",\"seq\":{seq},\"t_ms\":{t_ms}{}",
            &line[source_at..]
        );
        if envelope.kind == Kind::RunStart {
            let epoch = envelope.payload["epoch_ms"]
                .as_u64()
                .expect("run_start names its epoch");
            pinned = pinned.replacen(
                &format!("\"epoch_ms\":{epoch}"),
                &format!("\"epoch_ms\":{EPOCH_MS}"),
                1,
            );
        }
        out.push_str(&pinned);
        seq += 1;
    }
    out
}

fn parsed(stream: &str) -> Vec<Envelope> {
    stream
        .lines()
        .map(|line| Envelope::parse_line(line).expect("a pinned line is a current envelope"))
        .collect()
}

// The fixture is this run's stream exactly. Run with POSTRETRO_BLESS_FIXTURES=1
// to rewrite it after an intended change to what the engine emits, and commit
// it beside the change: the reducer's tests read it.
#[test]
fn engine_memory_events_fixture_matches_the_engine() {
    let stream = engine_memory_events();
    let path = workspace_root().join(FIXTURE);
    if std::env::var_os(BLESS_ENV).is_some_and(|value| value == "1") {
        std::fs::create_dir_all(path.parent().expect("the fixture has a directory"))
            .expect("the fixture directory is writable");
        std::fs::write(&path, &stream).expect("the fixture is writable");
        return;
    }
    let checked_in = std::fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "reading {}: {err}; run this test with {BLESS_ENV}=1 to write it",
            path.display()
        )
    });
    assert_eq!(
        checked_in.replace("\r\n", "\n"),
        stream,
        "{} differs from what the engine emits; if the change is intended, rerun with \
         {BLESS_ENV}=1 and commit the fixture (a seeded POSTRETRO_PLAY_DRAIN_CAP_MIB also \
         changes each playback_window's cap)",
        path.display()
    );
}

/// `(pool kind, [(part, room layout)])` for every pool a snapshot holds.
fn pool_parts(snapshot: &Value) -> Vec<(String, Vec<(String, String)>)> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    snapshot["pools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pool| {
            let rows = pool["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| (text(&row["part"]), text(&row["room"]["layout"])))
                .collect();
            (text(&pool["pool"]["kind"]), rows)
        })
        .collect()
}

// What the fixture holds, so the reducer's tests can assert on it: the
// envelope order, three memory spans, an SH dense pool beside a lightmap pool
// whose `layers` row holds room and whose `spare` row is the spare layer, and
// envelope time agreeing with snapshot time.
#[test]
fn engine_memory_events_hold_what_the_reducer_reads() {
    let events = parsed(&engine_memory_events());
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "run_start",
            "playback_memory_window",
            "playback_window",
            "playback_memory_window",
            "playback_window",
            "playback_memory_window",
            "run_end",
        ]
    );
    for (seq, event) in events.iter().enumerate() {
        assert_eq!((event.run.as_str(), event.seq), (RUN_ID, seq as u64));
    }
    assert_eq!(events[0].payload["epoch_ms"], EPOCH_MS);
    assert_eq!(events[0].payload["argv"][2], "routes/fixture.txt");
    assert_eq!(events[6].payload["reason"], "clean");

    let memory: Vec<&Envelope> = events
        .iter()
        .filter(|event| event.kind == Kind::PlaybackMemoryWindow)
        .collect();
    let spans: Vec<Value> = memory
        .iter()
        .map(|event| {
            let payload = &event.payload;
            serde_json::json!([
                payload["span"],
                payload["window_index"],
                payload["first_frame"],
                payload["last_frame"],
                payload["partial"],
            ])
        })
        .collect();
    assert_eq!(
        spans,
        [
            serde_json::json!(["before_first_row", null, null, null, false]),
            serde_json::json!(["window", 0, 0, 119, false]),
            serde_json::json!(["window", 1, 120, 129, true]),
        ]
    );
    for event in &memory {
        let snapshot = &event.payload["snapshot"];
        assert_eq!(
            EPOCH_MS + event.t_ms,
            snapshot["unix_ms"].as_u64().unwrap(),
            "envelope time and snapshot time agree"
        );
        assert_eq!(event.payload["unix_ms"], snapshot["unix_ms"]);
        assert_eq!(
            event.level.as_ref().map(|level| level.map.as_str()),
            Some(MAP)
        );
        assert_eq!(
            pool_parts(snapshot),
            [
                (
                    "sh_dense".to_owned(),
                    vec![("slots".to_owned(), "runs".to_owned())]
                ),
                (
                    "lightmap".to_owned(),
                    vec![
                        ("layers".to_owned(), "layers".to_owned()),
                        ("spare".to_owned(), "spare".to_owned()),
                    ]
                ),
            ]
        );
        let layers = &snapshot["pools"][1]["rows"][0]["room"];
        assert!(layers["held_room_bytes"].as_u64().unwrap() > 0);
        assert_eq!(snapshot["pools"][1]["rows"][1]["live_bytes"], 0);
    }
    let window_0 = &memory[1].payload["snapshot"];
    assert!(
        window_0["peaks"]["total_bytes"].as_u64().unwrap()
            > window_0["ledger_total"]["amount"]["bytes"]
                .as_u64()
                .unwrap(),
        "window 0's peak keeps the generation that retired inside it"
    );
    assert!(
        memory[2].payload["snapshot"]["pending_free_bytes"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        memory[2].payload["life_states"][0]["changes"],
        serde_json::json!(["teleport"])
    );

    let windows: Vec<&Envelope> = events
        .iter()
        .filter(|event| event.kind == Kind::PlaybackWindow)
        .collect();
    for (window, (index, route_rows)) in windows.iter().zip([(0, 120), (1, 10)]) {
        assert_eq!(window.payload["window_index"], index);
        assert_eq!(window.payload["route_rows"], route_rows);
    }
}
