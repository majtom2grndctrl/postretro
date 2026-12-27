//! Streaming window events: pool figures are the ledger's rows, every other
//! byte field names its kind, no field pairs a source figure with a physical
//! one, and the checked-in telemetry sample carries the current shape.
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting) · context/lib/development_guide.md §6.5

use std::cell::Cell;

use postretro_memory::{
    Amount, Family, FreeRuns, HighWaterSince, LayerRoom, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
    RATIO_FIELD_WORDS, SOURCE_FIGURE_FIELD_WORDS, field_names_word,
};
use postretro_renderer::{LightmapStreamingLiveDiagnostics, ShStreamingLiveDiagnostics};
use serde_json::Value;

use super::*;
use crate::session::lightmap_streaming_diagnostics::LightmapStreamingLogWindow;
use crate::session::sh_streaming_diagnostics::{
    DIAGNOSTICS_LOG_INTERVAL_SECONDS, ShStreamingLogWindow,
};

pub(crate) const MIB: u64 = 1024 * 1024;

/// A layered pool's rows as the renderer builds them: `layers` usable layers
/// of `layer_bytes`, one spare, `live` placed, `headroom` free in the band,
/// and `retiring` bytes of a grown-out generation.
pub(crate) fn layered_pool(
    id: PoolId,
    layers: u32,
    layer_bytes: u64,
    live: u64,
    headroom: u64,
    retiring: u64,
) -> Pool {
    let usable = u64::from(layers) * layer_bytes;
    Pool {
        pool: id,
        family: Family::Lightmap,
        rows: vec![
            PoolRow {
                part: PoolPart::Layers,
                capacity_bytes: usable,
                live_bytes: live,
                reserved_bytes: 0,
                mandatory: Amount::Bytes(i64::try_from(live / 2).unwrap()),
                high_water_bytes: live,
                room: PoolRoom::Layers(LayerRoom {
                    layers,
                    layer_bytes,
                    free_whole_layers: 1,
                    free_whole_layer_bytes: layer_bytes,
                    held_room_bytes: 0,
                    band_headroom_bytes: headroom,
                }),
            },
            PoolRow {
                part: PoolPart::Spare,
                capacity_bytes: layer_bytes,
                live_bytes: 0,
                reserved_bytes: 0,
                mandatory: Amount::Bytes(0),
                high_water_bytes: 0,
                room: PoolRoom::Spare,
            },
        ],
        retiring_bytes: retiring,
        footprint_high_water_bytes: usable + layer_bytes + retiring,
        high_water_since: HighWaterSince::Created,
    }
}

/// SH's pools: a dense pool with a hole and a tail, one sparse family with
/// its mandatory unpriced, and the mover probe channel's tables, the last
/// counting from a playback memory window's take.
pub(crate) fn sh_pools() -> Vec<Pool> {
    let runs = |unit, holes: &[(u64, u64)], high_water, capacity| {
        PoolRoom::Runs(FreeRuns::from_units(
            unit,
            holes.iter().copied(),
            high_water,
            capacity,
        ))
    };
    let row = |part, capacity, live, room| PoolRow {
        part,
        capacity_bytes: capacity,
        live_bytes: live,
        reserved_bytes: 0,
        mandatory: Amount::Bytes(i64::try_from(live).unwrap()),
        high_water_bytes: live,
        room,
    };
    vec![
        Pool {
            pool: PoolId::ShDense,
            family: Family::Sh,
            rows: vec![row(
                PoolPart::Slots,
                64 * 2176,
                40 * 2176,
                runs(2176, &[(10, 4)], 44, 64 * 2176),
            )],
            retiring_bytes: 32 * 2176,
            footprint_high_water_bytes: 96 * 2176,
            high_water_since: HighWaterSince::Created,
        },
        Pool {
            pool: PoolId::ShSparse { section: 50 },
            family: Family::Sh,
            rows: vec![
                PoolRow {
                    mandatory: Amount::Unavailable {
                        reason: "no mandatory set was named".into(),
                    },
                    reserved_bytes: 8,
                    ..row(PoolPart::Entries, 800, 400, runs(8, &[], 50, 800))
                },
                row(
                    PoolPart::Tiles,
                    4096,
                    1024,
                    runs(2, &[(100, 12)], 512, 4096),
                ),
            ],
            retiring_bytes: 0,
            footprint_high_water_bytes: 4896,
            high_water_since: HighWaterSince::Created,
        },
        Pool {
            pool: PoolId::ShMoverTables,
            family: Family::Sh,
            rows: vec![row(
                PoolPart::Tables,
                4096,
                1536,
                PoolRoom::Unlisted { free_bytes: 2560 },
            )],
            retiring_bytes: 0,
            footprint_high_water_bytes: 4096,
            high_water_since: HighWaterSince::WindowTake { takes: 3 },
        },
    ]
}

fn lightmap_pools() -> Vec<Pool> {
    vec![
        layered_pool(PoolId::Lightmap, 3, 16 * MIB, 20 * MIB, 8 * MIB, 0),
        layered_pool(PoolId::LightmapMask, 1, 8 * MIB, 2 * MIB, 4 * MIB, 8 * MIB),
    ]
}

fn close(partial: bool) -> WindowClose {
    WindowClose {
        session: 1,
        partial,
        elapsed_s: 5.0,
    }
}

fn sh_event(pools: Option<&[Pool]>) -> Value {
    let live = ShStreamingLiveDiagnostics::default();
    serde_json::to_value(ShWindowEvent::new(close(false), &live, &live, pools)).unwrap()
}

fn lightmap_event(pools: Option<&[Pool]>) -> Value {
    let live = LightmapStreamingLiveDiagnostics::default();
    serde_json::to_value(LightmapWindowEvent::new(close(false), &live, &live, pools)).unwrap()
}

/// Every object key in `value` with its path, arrays walked element-wise.
fn keys(value: &Value, path: &str, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                out.push((path.to_owned(), key.clone()));
                keys(child, &format!("{path}.{key}"), out);
            }
        }
        Value::Array(items) => {
            for item in items {
                keys(item, &format!("{path}[]"), out);
            }
        }
        _ => {}
    }
}

fn event_keys() -> Vec<(String, String)> {
    let mut out = Vec::new();
    keys(&sh_event(Some(&sh_pools())), "sh", &mut out);
    keys(
        &lightmap_event(Some(&lightmap_pools())),
        "lightmap",
        &mut out,
    );
    out
}

/// A byte field's kind word: what its bytes count.
const BYTE_KIND_WORDS: [&str; 3] = ["decoded", "read", "physical"];

fn under_pools(path: &str) -> bool {
    path.contains(".now.pools")
}

// Every byte field outside the pool rows names its kind in its name:
// decoded upload bytes, bytes read from the level file, or physical bytes.
// Pool rows are physical by type: the ledger's own rows.
#[test]
fn streaming_gauge_fields_name_units() {
    let keys = event_keys();
    let mut byte_fields = 0;
    for (path, key) in keys.iter().filter(|(path, _)| !under_pools(path)) {
        if !key.contains("bytes") {
            continue;
        }
        byte_fields += 1;
        let kinds: Vec<&str> = BYTE_KIND_WORDS
            .iter()
            .copied()
            .filter(|word| key.contains(word))
            .collect();
        assert_eq!(kinds.len(), 1, "{path}.{key} names one kind: {kinds:?}");
    }
    assert!(
        byte_fields >= 12,
        "the scan read the byte fields: {byte_fields}"
    );
    // The pool figures are under `now.pools`, from the ledger's rows.
    for event in [
        sh_event(Some(&sh_pools())),
        lightmap_event(Some(&lightmap_pools())),
    ] {
        let rows = &event["now"]["pools"][0]["rows"][0];
        for field in ["capacity_bytes", "live_bytes", "high_water_bytes"] {
            assert!(rows[field].is_u64(), "{field}: {rows}");
        }
    }
}

// The sibling of the memory crate's `no_report_field_pairs_source_and_physical`,
// over the streaming window events' serialized keys, so enum variants and
// serde tags are read too: no field is a ratio, no pool-row field names a
// source figure, and no field names a source kind beside a physical one.
// Words match by `_`-separated part, as the memory crate and the reducer
// match them.
#[test]
fn no_streaming_event_field_pairs_source_and_physical() {
    fn named(key: &str, words: &[&'static str]) -> Option<&'static str> {
        words
            .iter()
            .copied()
            .find(|word| field_names_word(key, word))
    }
    let keys = event_keys();
    assert!(keys.len() > 100, "the scan read the events: {}", keys.len());
    for (path, key) in &keys {
        if let Some(word) = named(key, &RATIO_FIELD_WORDS) {
            panic!("{path}.{key} names `{word}`");
        }
        if under_pools(path) {
            for words in [&SOURCE_FIGURE_FIELD_WORDS[..], &["decoded", "read"][..]] {
                if let Some(word) = named(key, words) {
                    panic!("{path}.{key} names `{word}`");
                }
            }
        }
        let source = named(key, &["decoded", "read", "logical", "payload", "source_"]).is_some();
        let physical = named(key, &["physical", "capacity", "pool"]).is_some();
        assert!(
            !(source && physical),
            "{path}.{key} pairs a source and a physical figure"
        );
    }
}

// The event's pools are the rows it was given, field for field; a partial
// window, which closes with no renderer, carries none rather than zeros.
#[test]
fn window_events_carry_the_pool_rows_they_were_given() {
    let pools = sh_pools();
    let event = ShWindowEvent::new(
        close(false),
        &ShStreamingLiveDiagnostics::default(),
        &ShStreamingLiveDiagnostics::default(),
        Some(&pools),
    );
    let carried = event.now.pools.expect("a closed window carries its pools");
    assert_eq!(carried.len(), pools.len());
    for (gauge, pool) in carried.iter().zip(&pools) {
        assert_eq!(gauge, &PoolGauges::from(pool));
        assert_eq!(gauge.pool, pool.pool);
        assert_eq!(gauge.retiring_bytes, pool.retiring_bytes);
        assert_eq!(gauge.high_water_since, pool.high_water_since);
        for (row_gauge, row) in gauge.rows.iter().zip(&pool.rows) {
            assert_eq!(row_gauge.capacity_bytes, row.capacity_bytes);
            assert_eq!(row_gauge.live_bytes, row.live_bytes);
            assert_eq!(row_gauge.high_water_bytes, row.high_water_bytes);
            assert_eq!(row_gauge.mandatory, row.mandatory);
        }
    }
    let partial = sh_event(None);
    assert!(partial["now"]["pools"].is_null(), "{partial}");
    let partial = lightmap_event(None);
    assert!(partial["now"]["pools"].is_null(), "{partial}");
    let room = &sh_event(Some(&pools))["now"]["pools"][0]["rows"][0]["room"];
    assert_eq!(room["layout"], "runs");
    assert_eq!(room["count"], 2, "one hole and the tail");
    assert!(room.get("runs").is_none(), "no run listing: {room}");
    // Each pool names the baseline its peaks count from.
    let event = sh_event(Some(&pools));
    assert_eq!(
        event["now"]["pools"][0]["high_water_since"]["since"],
        "created"
    );
    let movers = &event["now"]["pools"][2]["high_water_since"];
    assert_eq!(movers["since"], "window_take");
    assert_eq!(movers["takes"], 3);
}

fn telemetry() -> (
    std::sync::Arc<postretro_telemetry::Hub>,
    postretro_telemetry::scoped::ScopedHub,
) {
    let hub = std::sync::Arc::new(postretro_telemetry::Hub::start(
        postretro_telemetry::HubConfig {
            memory: true,
            ..postretro_telemetry::HubConfig::new(postretro_telemetry::Source::Engine, "t")
        },
    ));
    let scope = postretro_telemetry::scoped::install(std::sync::Arc::clone(&hub));
    (hub, scope)
}

fn payloads(hub: &postretro_telemetry::Hub, kind: Kind) -> Vec<Value> {
    hub.lines()
        .iter()
        .map(|line| postretro_telemetry::Envelope::parse_line(line).unwrap())
        .filter(|event| event.kind == kind)
        .map(|event| event.payload)
        .collect()
}

// The log windows read pool rows only when a window closes, once, and the
// line and event both come from that read.
#[test]
fn windows_read_pool_rows_once_at_close() {
    let (hub, _scope) = telemetry();
    let capture = postretro_test_log_capture::LogCapture::start();
    let reads = Cell::new(0);
    let read = || {
        reads.set(reads.get() + 1);
        Some(sh_pools())
    };
    let mut sh = ShStreamingLogWindow::default();
    let counted = ShStreamingLiveDiagnostics {
        reads_issued: 3,
        ..ShStreamingLiveDiagnostics::default()
    };
    for frame in 0..10 {
        sh.observe(f64::from(frame) * 0.1, &counted, read);
    }
    assert_eq!(reads.get(), 0, "no window closed: no read");
    sh.observe(DIAGNOSTICS_LOG_INTERVAL_SECONDS, &counted, read);
    assert_eq!(reads.get(), 1);
    let bytes = PoolBytes::of(&sh_pools());
    capture.assert_logged_once(
        log::Level::Info,
        &format!(
            "pool {} of {} + {} retiring",
            format_bytes(bytes.live),
            format_bytes(bytes.capacity),
            format_bytes(bytes.retiring)
        ),
    );
    let events = payloads(&hub, Kind::ShStreamingWindow);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0]["now"]["pools"],
        serde_json::to_value(sh_pools().iter().map(PoolGauges::from).collect::<Vec<_>>()).unwrap()
    );

    let mut lightmap = LightmapStreamingLogWindow::default();
    let live = LightmapStreamingLiveDiagnostics {
        installs: 1,
        ..LightmapStreamingLiveDiagnostics::default()
    };
    let lightmap_reads = Cell::new(0);
    let read = || {
        lightmap_reads.set(lightmap_reads.get() + 1);
        Some(lightmap_pools())
    };
    lightmap.observe(0.0, &live, read);
    lightmap.observe(1.0, &live, read);
    assert_eq!(lightmap_reads.get(), 0);
    lightmap.observe(DIAGNOSTICS_LOG_INTERVAL_SECONDS, &live, read);
    assert_eq!(lightmap_reads.get(), 1);
    let events = payloads(&hub, Kind::LightmapStreamingWindow);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["now"]["pools"][1]["retiring_bytes"], 8 * MIB);
    capture.assert_logged_once(
        log::Level::Info,
        "pool 3 layers (peak 0) 20.0 MiB of 48.0 MiB + 16.0 MiB spare + 0 B retiring, \
         headroom 8.0 MiB, footprint peak 64.0 MiB",
    );
}

/// The checked-in telemetry sample's streaming windows.
fn sample_windows(kind: &str) -> Vec<Value> {
    include_str!("../../../telemetry/tests/fixtures/two_run_sample.jsonl")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|envelope| envelope["kind"] == kind)
        .map(|envelope| envelope["payload"].clone())
        .collect()
}

// The reducer's sample carries the events' current shape: each window
// round-trips through the event type unchanged, so no field is missing,
// renamed or extra.
#[test]
fn telemetry_sample_streaming_windows_match_the_events() {
    let sh = sample_windows("sh_streaming_window");
    let lightmap = sample_windows("lightmap_streaming_window");
    assert!(
        sh.len() >= 3 && lightmap.len() >= 2,
        "the sample has windows"
    );
    for payload in &sh {
        let event: ShWindowEvent = serde_json::from_value(payload.clone())
            .unwrap_or_else(|error| panic!("{error}: {payload}"));
        assert_eq!(&written(&event), payload);
        assert_eq!(event.now.pools.is_none(), event.partial, "{payload}");
    }
    for payload in &lightmap {
        let event: LightmapWindowEvent = serde_json::from_value(payload.clone())
            .unwrap_or_else(|error| panic!("{error}: {payload}"));
        assert_eq!(&written(&event), payload);
        assert_eq!(event.now.pools.is_none(), event.partial, "{payload}");
    }
}

/// `event` through text, as the hub writes it: an `f32` gauge prints short.
fn written<T: serde::Serialize>(event: &T) -> Value {
    serde_json::from_str(&serde_json::to_string(event).unwrap()).unwrap()
}

// AC 35 (P69): the SH window names the wait's bucket beside the others, and
// an episode moving into it after an earlier window counted it elsewhere
// shows as a signed fall there, so every window's deltas sum to the totals.
#[test]
fn sh_window_names_the_wait_bucket_and_a_moved_episode_falls_where_it_was() {
    let first = ShStreamingLiveDiagnostics {
        misses: 2,
        miss_buckets: postretro_renderer::ShMissBuckets {
            read_in_flight: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut second = first.clone();
    second.miss_buckets.read_in_flight = 1;
    second.miss_buckets.waiting_on_stream = 1;
    let start = ShStreamingLiveDiagnostics::default();
    let opened = ShWindowEvent::new(close(false), &start, &first, None);
    let moved = ShWindowEvent::new(close(false), &first, &second, None);
    assert_eq!(
        (
            moved.delta.misses,
            moved.delta.miss_in_flight,
            moved.delta.miss_stream
        ),
        (0, -1, 1)
    );
    assert_eq!(
        opened.delta.miss_in_flight + moved.delta.miss_in_flight,
        moved.total.miss_in_flight
    );
    assert_eq!(moved.total.miss_stream, 1);
    let value = serde_json::to_value(&moved).unwrap();
    assert_eq!(value["delta"]["miss_stream"], 1);
    assert_eq!(value["delta"]["miss_in_flight"], -1);
}

#[test]
fn both_windows_carry_an_optional_mirrors_misses_apart_from_the_rest() {
    let sh = ShStreamingLiveDiagnostics {
        misses: 2,
        mirror_misses: 5,
        ..Default::default()
    };
    let start = ShStreamingLiveDiagnostics::default();
    let event = ShWindowEvent::new(close(false), &start, &sh, None);
    assert_eq!((event.delta.misses, event.delta.mirror_misses), (2, 5));
    let lightmap = LightmapStreamingLiveDiagnostics {
        drawn_not_resident: 3,
        mirror_misses: 7,
        ..Default::default()
    };
    let start = LightmapStreamingLiveDiagnostics::default();
    let event = LightmapWindowEvent::new(close(false), &start, &lightmap, None);
    let missed = (event.delta.missed_not_resident, event.delta.mirror_misses);
    assert_eq!(missed, (3, 7));
}
