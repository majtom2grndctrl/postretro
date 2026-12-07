//! The live `memory` section: its states, the no-level reply, and reads that
//! leave every high-water baseline where it was.
//! See: context/lib/networking.md §Not netcode: the live introspection channel

use std::cell::RefCell;
use std::sync::Arc;

use postretro_entities::EntityRegistry;
use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld};
use postretro_memory::{
    Allocation, Amount, BuildProfile, Extent, Family, FreeRuns, GapTreatment, HighWater,
    HighWaterRead, HighWaterSince, HostReading, Ledger, Lifetime, MemorySnapshot, NamedGap, Pool,
    PoolId, PoolPart, PoolRoom, PoolRow, ResourceKind, Scope, SnapshotParts, Source, SwapchainRow,
    Total,
};
use serde_json::{Value, json};

use super::ingress::ObserveRequest;
use super::{LiveMemory, LiveReads, service_observe_request};
use crate::observability::DumpSpec;

const MAP: &str = "path:fixture.prl";
/// The label of the fixture's buffer that no family claims.
pub(crate) const UNCLAIMED_LABEL: &str = "forgotten buffer";
pub(crate) const UNCLAIMED_BYTES: u64 = 256;
const POOL_CAPACITY: u64 = 8192;

fn scope() -> Scope {
    Scope {
        extent: Extent::Device,
        platform: "vulkan".into(),
        build_profile: BuildProfile::current(),
    }
}

/// One snapshot with every part a reader renders: an `unclaimed` buffer, a
/// claimed texture, a pool whose row reports `pool_high_water`, a host row,
/// totals with a negative `unattributed`, the swapchain and a named gap.
/// Built from a real ledger, at a fixed time, so two reads compare equal.
pub(crate) fn fixture_snapshot(pool_high_water: u64) -> MemorySnapshot {
    let ledger = Arc::new(Ledger::new());
    let _unclaimed = ledger.record(Allocation {
        kind: ResourceKind::Buffer,
        bytes: UNCLAIMED_BYTES,
        bytes_assumed: false,
        label: Some(UNCLAIMED_LABEL),
    });
    let _claimed = {
        let _claim = postretro_memory::scope(Family::Sh, Lifetime::LevelSet(4));
        ledger.record(Allocation {
            kind: ResourceKind::Texture,
            bytes: 1 << 20,
            bytes_assumed: false,
            label: Some("sh dense atlas"),
        })
    };
    MemorySnapshot::build(
        ledger.summary(),
        SnapshotParts {
            unix_ms: 1_765_000_000_000,
            device_scope: scope(),
            swapchain: SwapchainRow::derived(640, 360, "Bgra8UnormSrgb", 4, 3),
            host_rows: vec![HostReading {
                owner: "fixture".into(),
                name: "upload scratch".into(),
                reserved_bytes: 65_536,
            }],
            pools: vec![Pool {
                pool: PoolId::ShDense,
                family: Family::Sh,
                rows: vec![PoolRow {
                    part: PoolPart::Slots,
                    capacity_bytes: POOL_CAPACITY,
                    live_bytes: 1024,
                    reserved_bytes: 0,
                    mandatory: Amount::Bytes(512),
                    high_water_bytes: pool_high_water.min(POOL_CAPACITY),
                    room: PoolRoom::Runs(FreeRuns::from_units(1024, [], 1, POOL_CAPACITY)),
                }],
                retiring_bytes: 0,
                footprint_high_water_bytes: pool_high_water,
                high_water_since: HighWaterSince::Created,
            }],
            independent_totals: vec![Total::bytes(Source::AllocatorAllocated, scope(), 4096)],
            named_gaps: vec![NamedGap::new(
                "glyphon",
                GapTreatment::InUnattributed {
                    why: "inside its own crate".into(),
                },
            )],
        },
    )
}

fn test_world() -> LevelWorld {
    let cells = vec![CellData {
        bounds_min: glam::Vec3::ZERO,
        bounds_max: glam::Vec3::ONE,
        face_start: 0,
        face_count: 0,
        portal_ref_start: 0,
        portal_ref_count: 0,
        is_solid: false,
        is_exterior: false,
        is_drawable: false,
    }];
    LevelWorld::new_visibility_only(
        cells,
        Vec::new(),
        CellLocatorChild::Cell(0),
        Vec::new(),
        Vec::new(),
        false,
    )
    .expect("minimal live-observe world is valid")
}

/// One live dump's bytes, with or without an installed level.
pub(crate) fn live_dump_bytes(
    memory_requested: bool,
    installed: bool,
    memory: LiveMemory<'_>,
) -> Vec<u8> {
    let payload = serde_json::to_vec(&ObserveRequest::Dump {
        spec: DumpSpec {
            memory: memory_requested,
            ..DumpSpec::default()
        },
    })
    .expect("serialize dump request");
    let reads = LiveReads {
        memory,
        ..LiveReads::OFF
    };
    if installed {
        let registry = EntityRegistry::new();
        let world = test_world();
        service_observe_request(
            &payload,
            true,
            MAP,
            Some(&registry),
            Some(&world),
            0.0,
            reads,
        )
    } else {
        service_observe_request(&payload, false, MAP, None, None, 0.0, reads)
    }
}

/// One live dump's document.
pub(crate) fn live_dump(memory_requested: bool, installed: bool, memory: LiveMemory<'_>) -> Value {
    let value: Value =
        serde_json::from_slice(&live_dump_bytes(memory_requested, installed, memory))
            .expect("response json");
    assert_eq!(value["status"], "ok", "{value}");
    value["dump"].clone()
}

// The section is in every live document: `not-requested` until the spec
// asks, with nothing read; then the snapshot, stamped with whether a level
// was installed, or `unavailable` with no renderer. A read peeks, so the
// pools' high-water baseline is where it was after any number of reads.
#[test]
fn live_memory_section_states() {
    let reads = RefCell::new(Vec::new());
    let read = |high_water: HighWaterRead| {
        reads.borrow_mut().push(high_water);
        fixture_snapshot(2048)
    };
    let snapshot_json = serde_json::to_value(fixture_snapshot(2048)).unwrap();

    // Not requested: present, says so, reads nothing, level or none.
    for installed in [true, false] {
        let dump = live_dump(false, installed, LiveMemory::Read(&read));
        assert_eq!(
            dump["memory"],
            json!({"availability": "not-requested", "reason": "dump-memory-unset"}),
            "installed: {installed}"
        );
    }
    assert!(
        reads.borrow().is_empty(),
        "an unrequested section reads nothing"
    );

    // Requested with a level installed.
    let dump = live_dump(true, true, LiveMemory::Read(&read));
    assert_eq!(dump["map"], MAP);
    let section = &dump["memory"];
    assert_eq!(section["availability"], "available");
    assert_eq!(section["level"], "installed");
    assert!(section.get("reason").is_none(), "{section}");
    assert_eq!(section["snapshot"], snapshot_json);
    let unclaimed = &section["snapshot"]["unclaimed"][0];
    assert_eq!(unclaimed["label"], UNCLAIMED_LABEL);
    assert_eq!(unclaimed["bytes"], UNCLAIMED_BYTES);

    // Requested with no level: the no-world reply still carries the
    // device's snapshot, stamped `no-level`.
    let dump = live_dump(true, false, LiveMemory::Read(&read));
    assert_eq!(dump["map"], "");
    assert!(dump["entities"].as_array().unwrap().is_empty());
    assert_eq!(dump["memory"]["availability"], "available");
    assert_eq!(dump["memory"]["level"], "no-level");
    assert_eq!(dump["memory"]["snapshot"], snapshot_json);

    // Requested with no renderer: unavailable with its reason, never zeros.
    for installed in [true, false] {
        let dump = live_dump(true, installed, LiveMemory::NoRenderer);
        assert_eq!(
            dump["memory"],
            json!({"availability": "unavailable", "reason": "no-renderer"}),
        );
    }

    // Non-consuming: every read peeks, and repeated reads of one ledger
    // state return the same bytes.
    assert_eq!(*reads.borrow(), [HighWaterRead::Peek; 2]);
    let high_water = HighWater::new();
    high_water.observe(6_000);
    let current = 2_000;
    let peeked = |read: HighWaterRead| fixture_snapshot(high_water.read(read, current));
    let first = live_dump_bytes(true, true, LiveMemory::Read(&peeked));
    let second = live_dump_bytes(true, true, LiveMemory::Read(&peeked));
    assert_eq!(first, second, "a live read consumes nothing");
    assert_eq!(
        high_water.take(current),
        6_000,
        "the window's peak survives the live reads"
    );
}

// Other readers peek and never move a window's baseline, checked at the
// reader level. A pool grew (active beside retiring) and
// retired inside one window; between the two, a live read and a dev panel
// read each see the peak, and the window's own read still takes it, then
// starts the next window from what the pool holds.
#[cfg(feature = "dev-tools")]
#[test]
fn other_readers_leave_window_baseline() {
    use postretro_renderer::MemoryPanel;

    let footprint = HighWater::new();
    footprint.observe(3_000); // before the growth
    footprint.observe(3_000 + 5_000); // grown: 5,000 active beside 3,000 retiring
    let current = 5_000; // the retirement released
    let modes = RefCell::new(Vec::new());
    let read = |mode: HighWaterRead| {
        modes.borrow_mut().push(mode);
        fixture_snapshot(footprint.read(mode, current))
    };

    let live = live_dump(true, true, LiveMemory::Read(&read));
    assert_eq!(
        live["memory"]["snapshot"]["pools"][0]["footprint_high_water_bytes"],
        8_000
    );
    let mut panel = MemoryPanel::default();
    assert!(panel.refresh_with(std::time::Instant::now(), read));
    assert_eq!(
        panel.snapshot().unwrap().pools[0].footprint_high_water_bytes,
        8_000
    );
    assert_eq!(*modes.borrow(), [HighWaterRead::Peek; 2]);

    // The playback window snapshot is the one reader that takes.
    assert_eq!(footprint.read(HighWaterRead::TakeWindow, current), 8_000);
    assert_eq!(footprint.read(HighWaterRead::TakeWindow, current), 5_000);
}
