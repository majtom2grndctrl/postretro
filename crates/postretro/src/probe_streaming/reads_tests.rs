//! Probe reads: permits (16, the band 8), the mandatory tier of both
//! classes before the band, a completion whose probe left demand dropped
//! and admitted records taken whole.

use std::ops::Range;

use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_NO_TILE, ReflectionProbeLightShare,
    ReflectionProbeRecord,
};

use super::controller::ProbeResidencyController;
use super::reads::{ProbeReads, key_of};
use super::route::{ProbeCompletion, ProbeReadResult};
use super::test_fixtures::*;
use super::{MAX_OPTIONAL_PROBE_STREAM_PERMITS, MAX_PROBE_STREAM_PERMITS};
use crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN;
use crate::streaming::load::LoadRank;
use crate::streaming::request::{ReadIdentity, ReadRequest, ReadTier, StreamResource};
use crate::streaming::shared_drain::SharedDrain;

const IDENTITY: ReadIdentity = ReadIdentity {
    generation: 3,
    content_tag: [1; 32],
    item_hash: [0; 32],
};

/// Records in the fixture's class membership, each class's tiles numbered
/// in record order.
fn records(fixture: &Fixture) -> Vec<ReflectionProbeRecord> {
    let (mut water, mut world) = (0, 0);
    fixture
        .probes
        .iter()
        .map(|probe| {
            let take = |held: bool, next: &mut u32| {
                if held {
                    *next += 1;
                    *next - 1
                } else {
                    REFLECTION_PROBE_NO_TILE
                }
            };
            ReflectionProbeRecord {
                source_entity: 0,
                box_min: [0.0; 3],
                box_max: [1.0; 3],
                capture_point: [0.5; 3],
                water_tile: take(probe.water, &mut water),
                world_tile: take(!probe.world_faces.is_empty(), &mut world),
                lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
            }
        })
        .collect()
}

/// Tile `t` of either class at 100·t, 10 bytes of colour then 6 of distance.
fn ranges(
    _: postretro_level_format::reflection_probes::ReflectionProbeClass,
    tile: u32,
) -> Option<(Range<u64>, Range<u64>)> {
    let at = u64::from(tile) * 100;
    Some((at..at + 10, at + 50..at + 56))
}

fn request_all(reads: &mut ProbeReads, controller: &ProbeResidencyController) -> Vec<ReadRequest> {
    let mut submitted = Vec::new();
    reads
        .request(controller, &ranges, &mut |request| {
            submitted.push(request);
            Ok(())
        })
        .unwrap();
    submitted
}

fn read(request: ReadRequest) -> ProbeCompletion {
    ProbeCompletion {
        request,
        result: ProbeReadResult::Read {
            colour: vec![7; 10],
            distance: vec![0; 6],
        },
        held: crate::streaming::held_bytes::HeldBytes::default(),
    }
}

// Mandatory reads take every permit; the band stops at half of them.
#[test]
fn mandatory_reads_take_sixteen_permits_and_the_band_eight() {
    let lead = Fixture::new(1, (0..20).map(|_| water(&[0])).collect());
    let mut controller = lead.controller();
    step(&mut controller, &lead.residency_set(), &view(0, &[0]), 0.0);
    let mut reads = ProbeReads::new(&records(&lead), IDENTITY);
    let submitted = request_all(&mut reads, &controller);
    assert_eq!(submitted.len(), MAX_PROBE_STREAM_PERMITS);
    assert!(
        submitted
            .iter()
            .all(|r| r.class.tier() == ReadTier::Mandatory)
    );
    assert!(
        request_all(&mut reads, &controller).is_empty(),
        "no permit is left"
    );

    // Cell 1 is in cell 0's list past L: its probes are band.
    let band = Fixture::new(2, (0..20).map(|_| water(&[1])).collect()).rows(&[
        (0, 0, 0),
        (0, 1, 20),
        (1, 1, 0),
    ]);
    let mut controller = band.controller();
    step(&mut controller, &band.residency_set(), &view(0, &[0]), 0.0);
    let mut reads = ProbeReads::new(&records(&band), IDENTITY);
    let submitted = request_all(&mut reads, &controller);
    assert_eq!(submitted.len(), MAX_OPTIONAL_PROBE_STREAM_PERMITS);
    assert!(
        submitted
            .iter()
            .all(|r| r.class.tier() == ReadTier::Optional)
    );
}

// Each request is one class's whole record of one probe, two byte ranges:
// its colour chain and its distance tile; mandatory records of both classes
// go before any band record.
#[test]
fn every_mandatory_record_of_both_classes_is_requested_before_the_band() {
    let fixture = Fixture::new(3, vec![world(&[2]), water(&[2]), mixed(&[0]), water(&[0])])
        .rows(&[(0, 0, 0), (0, 2, 20), (1, 1, 0), (2, 2, 0)]);
    let mut controller = fixture.controller();
    step(
        &mut controller,
        &fixture.residency_set(),
        &view(0, &[0]),
        0.0,
    );
    let mut reads = ProbeReads::new(&records(&fixture), IDENTITY);
    let submitted = request_all(&mut reads, &controller);
    let tiers: Vec<ReadTier> = submitted.iter().map(|r| r.class.tier()).collect();
    assert!(tiers.is_sorted(), "{tiers:?}");
    assert_eq!(
        tiers.iter().filter(|&&t| t == ReadTier::Mandatory).count(),
        3
    );
    assert_eq!(submitted.len(), 5, "probe 2 reads a record in each class");
    for request in &submitted {
        assert_eq!(request.resource, StreamResource::ReflectionProbe);
        assert_eq!(request.ranges.len(), 2);
        assert_eq!(request.identity, IDENTITY);
    }
    assert!(submitted.iter().any(|r| r.key == key_of(WATER, 2)));
    assert!(submitted.iter().any(|r| r.key == key_of(WORLD, 2)));
}

// A record read after its probe left demand is dropped on arrival: no
// ready record, its permit back, nothing offered, nothing installed.
#[test]
fn a_read_whose_probe_left_demand_is_dropped_and_frees_its_permit() {
    let fixture = Fixture::new(2, vec![water(&[0]), water(&[1])]);
    let set = fixture.residency_set();
    let mut controller = fixture.controller();
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    let mut reads = ProbeReads::new(&records(&fixture), IDENTITY);
    let submitted = request_all(&mut reads, &controller);
    assert_eq!(submitted.len(), 1);
    assert!(reads.in_hand(WATER, 0));

    step(&mut controller, &set, &view(1, &[1]), 0.1);
    reads.admit(read(submitted[0]), &controller);
    assert!(!reads.in_hand(WATER, 0), "dropped on arrival");
    assert!(reads.ready().is_empty());
    assert_eq!(reads.permits_in_use(), 0);
    let mut drain = SharedDrain::default();
    drain.begin();
    reads.offer(&controller, Some(&mut drain.offers(LoadRank::Running)));
    drain
        .admit_within(MAX_INSTALL_DECODED_BYTES_PER_DRAIN)
        .unwrap();
    assert!(
        reads
            .take_admitted(drain.share(LoadRank::Running))
            .is_empty()
    );
    let plan = controller.plan_drain(WATER, &[]);
    assert!(plan.install.is_empty() && plan.evict.is_empty());
}

// A ready record still targeted is offered at its live rank and, once a
// drain admits it, taken whole; a completion from another session is ignored.
// AC 11 (P22): it keeps its permit until its batch lands, and a probe evicted
// meanwhile is read again at once, under a permit of its own.
#[test]
fn an_admitted_record_is_taken_whole_and_a_foreign_completion_is_ignored() {
    let fixture = Fixture::new(1, vec![water(&[0])]);
    let mut controller = fixture.controller();
    step(
        &mut controller,
        &fixture.residency_set(),
        &view(0, &[0]),
        0.0,
    );
    let mut reads = ProbeReads::new(&records(&fixture), IDENTITY);
    let request = request_all(&mut reads, &controller)[0];
    let mut foreign = request;
    foreign.identity.generation += 1;
    reads.admit(read(foreign), &controller);
    assert!(reads.ready().is_empty(), "another session's completion");
    reads.admit(read(request), &controller);
    assert_eq!(reads.ready().len(), 1);
    assert_eq!(reads.ready_bytes(), 16);

    let mut drain = SharedDrain::default();
    drain.begin();
    reads.offer(&controller, Some(&mut drain.offers(LoadRank::Running)));
    drain
        .admit_within(MAX_INSTALL_DECODED_BYTES_PER_DRAIN)
        .unwrap();
    let taken = reads.take_admitted(drain.share(LoadRank::Running));
    assert_eq!(taken.len(), 1);
    assert_eq!((taken[0].probe(), taken[0].class()), (0, WATER));
    assert_eq!(taken[0].colour, vec![7; 10]);
    assert_eq!(reads.ready_bytes(), 0);
    assert_eq!(reads.permits_in_use(), 1, "held until its batch lands");
    assert!(!reads.in_hand(WATER, 0));
    assert_eq!(request_all(&mut reads, &controller).len(), 1, "read again");
    assert_eq!(reads.permits_in_use(), 2);
    reads.release_placed(1);
    assert_eq!(reads.permits_in_use(), 1, "the second read's own");
}
