// Presentation from spawn over the relay: a host projectile spawned mid-session,
// observed through the production render clock on a fixed ~90 ms round trip with
// acknowledgements riding the link.
// See: context/lib/networking.md §Time sync (Remote entities live on the render
// tick) · §Join baseline budget · context/lib/testing_guide.md

use glam::Vec3;
use postretro_entities::Transform;
use postretro_net::harness::{RenetDatagram, participation_frame_payload};
use postretro_net::transport::Channel;
use postretro_net::wire::{
    self, ClientMessage, NetworkId, RECORD_KIND_DELTA, RECORD_KIND_FULL_BASELINE,
    RawSnapshotMessage,
};

use super::endpoint::NetEndpoint;
use super::predict_reconcile_harness_test_fixtures::{CLIENT_ID, idle_command};
use super::predict_reconcile_relay_link_test_fixtures::{LoggedDatagram, fixed_delay_link};
use super::predict_reconcile_relay_test_fixtures::RelayHarness;

/// Projectile speed in metres per host tick.
const SPEED_PER_TICK: f32 = 0.5;
/// Frames the run follows the projectile for.
const RUN_FRAMES: u64 = 90;

fn snapshots(datagram: &LoggedDatagram) -> Vec<RawSnapshotMessage> {
    match &datagram.contents {
        Some(RenetDatagram::Unreliable { messages, .. })
            if datagram.channel == Some(Channel::Snapshot) =>
        {
            messages
                .iter()
                .filter_map(|message| participation_frame_payload(message))
                .filter_map(|payload| wire::decode::<RawSnapshotMessage>(&payload).ok())
                .collect()
        }
        _ => Vec::new(),
    }
}

fn carries_full_baseline(datagram: &LoggedDatagram, network_id: NetworkId) -> bool {
    snapshots(datagram).iter().any(|snapshot| {
        snapshot.records.iter().any(|record| {
            record.network_id == network_id.0 && record.record_kind == RECORD_KIND_FULL_BASELINE
        })
    })
}

/// One client frame's view of the projectile.
#[derive(Debug, Clone, Copy)]
struct Observed {
    frame: u64,
    render_tick: Option<f64>,
    mapped: bool,
    /// The drawn pose's x, `None` while undrawn.
    drawn_x: Option<f32>,
}

struct Run {
    frames: Vec<Observed>,
    /// The first sample the client received: its server tick and x.
    first_sample: (u32, f32),
    /// Frame whose poll flushed the client's first ack of the projectile.
    ack_flush_frame: u64,
    /// Frames between the first FullBaseline's flush and the first Delta's.
    baseline_to_first_delta_frames: u64,
}

fn client_view(h: &RelayHarness, network_id: NetworkId) -> (bool, Option<f32>) {
    let NetEndpoint::Client { replication, .. } = &h.endpoint else {
        unreachable!("the relay endpoint is a client");
    };
    match replication.entity_for_network_id(network_id) {
        Some(id) => (
            true,
            h.client_registry
                .presentation()
                .transform(id)
                .ok()
                .map(|transform| transform.position.x),
        ),
        None => (false, None),
    }
}

/// Spawn a constant-velocity host projectile once the client predicts and its
/// opening window has closed, and observe it every frame. With
/// `drop_first_baseline`, the snapshot datagram carrying its first FullBaseline
/// is lost once.
fn projectile_run(drop_first_baseline: bool) -> Run {
    let mut h = RelayHarness::new(fixed_delay_link(0x2100), fixed_delay_link(0x2101));
    h.log_datagrams = true;
    h.sample_remotes = true;
    h.join();
    for _ in 0..60 {
        h.frame(&idle_command());
    }
    // Spawn on an odd tick so the tick that moves it first is a snapshot tick.
    if h.host_tick.is_multiple_of(2) {
        h.frame(&idle_command());
    }
    let spawn_tick = h.host_tick;
    let (entity, network_id) = h.spawn_replicated_host_entity(Transform::default());
    h.post_movement = Some(Box::new(move |registry, _pawn, tick| {
        let transform = Transform {
            position: Vec3::X * (SPEED_PER_TICK * tick.wrapping_sub(spawn_tick) as f32),
            ..Transform::default()
        };
        registry.set_component(entity, transform).unwrap();
    }));
    if drop_first_baseline {
        let mut dropped = false;
        h.down_drop = Some(Box::new(move |datagram| {
            if !dropped && carries_full_baseline(datagram, network_id) {
                dropped = true;
                return true;
            }
            false
        }));
    }
    let log_start = h.down_log.len();
    let up_start = h.up_log.len();
    let mut frames = Vec::new();
    for _ in 0..RUN_FRAMES {
        h.frame(&idle_command());
        let (mapped, drawn_x) = client_view(&h, network_id);
        frames.push(Observed {
            frame: h.frame,
            render_tick: *h.render_ticks.last().unwrap(),
            mapped,
            drawn_x,
        });
    }

    // The first snapshot that reached the client with a record for it.
    let mut first_sample = None;
    let mut first_baseline_frame = None;
    let mut first_delta_frame = None;
    for datagram in &h.down_log[log_start..] {
        for snapshot in snapshots(datagram) {
            let Some(record) = snapshot
                .records
                .iter()
                .find(|record| record.network_id == network_id.0)
            else {
                continue;
            };
            if record.record_kind == RECORD_KIND_FULL_BASELINE {
                first_baseline_frame.get_or_insert(datagram.frame);
            }
            if record.record_kind == RECORD_KIND_DELTA {
                first_delta_frame.get_or_insert(datagram.frame);
            }
            let arrived = datagram.index.is_some_and(|index| {
                h.to_client
                    .channel_datagram(Channel::Snapshot, index)
                    .and_then(|fate| fate.arrives_at)
                    .is_some()
            });
            if arrived && first_sample.is_none() {
                let x = record
                    .components
                    .iter()
                    .find_map(|component| component.transform)
                    .expect("a Transform")
                    .position[0];
                first_sample = Some((snapshot.server_tick, x));
            }
        }
    }
    let ack_flush_frame = h.up_log[up_start..]
        .iter()
        .find(|datagram| {
            datagram.channel == Some(Channel::Input)
                && datagram.index.is_some_and(|index| {
                    h.uplink_input(index).iter().any(|message| {
                        matches!(message, ClientMessage::Ack(ack)
                            if ack.entity_baselines.iter().any(|&(id, _)| id == network_id.0))
                    })
                })
        })
        .expect("the client acked the projectile")
        .frame;
    Run {
        frames,
        first_sample: first_sample.expect("a record for the projectile arrived"),
        ack_flush_frame,
        baseline_to_first_delta_frames: first_delta_frame.expect("a Delta was sent")
            - first_baseline_frame.expect("a FullBaseline was sent"),
    }
}

/// Assert the presentation-from-spawn rows on one run.
fn assert_hidden_then_continuous(run: &Run) {
    let (first_tick, first_x) = run.first_sample;
    let first_tick = f64::from(first_tick);
    let mapped_at = run
        .frames
        .iter()
        .position(|frame| frame.mapped)
        .expect("the projectile mapped");
    let emerged_at = run
        .frames
        .iter()
        .position(|frame| frame.drawn_x.is_some())
        .expect("the projectile emerged");
    // Nothing drawn while the render tick precedes its first sample's tick.
    for frame in &run.frames {
        if frame.render_tick.is_some_and(|tick| tick < first_tick) {
            assert!(
                frame.drawn_x.is_none(),
                "drawn early at frame {}",
                frame.frame
            );
        }
    }
    assert!(
        emerged_at > mapped_at,
        "mapped while the render tick still preceded its first sample"
    );
    // Emerges within one frame of travel of its first sample's pose.
    let frame_travel = SPEED_PER_TICK; // one 60 Hz frame is one host tick
    let emerged_x = run.frames[emerged_at].drawn_x.unwrap();
    assert!(
        (emerged_x - first_x).abs() <= frame_travel + 1.0e-4,
        "emerged at {emerged_x}, first sample at {first_x}"
    );
    // Continuous after: advances every frame, no step past twice the median.
    let steps: Vec<f32> = run.frames[emerged_at..]
        .windows(2)
        .map(|pair| pair[1].drawn_x.unwrap() - pair[0].drawn_x.unwrap())
        .collect();
    let mut sorted = steps.clone();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    assert!(median > 0.0);
    for (index, step) in steps.iter().enumerate() {
        assert!(
            *step > 0.0 && *step <= 2.0 * median,
            "step {index} after emergence is {step} against median {median}"
        );
    }
}

#[test]
fn spawned_projectile_draws_nothing_before_first_sample_then_moves_continuously() {
    let run = projectile_run(false);
    // The first sample lies within one server tick of travel of the spawn pose.
    assert!(run.first_sample.1 <= SPEED_PER_TICK + 1.0e-4);
    assert_hidden_then_continuous(&run);
}

// Research O4: the first-baseline snapshot is lost; the next resend maps it,
// and it emerges from that resend with no second stall.
#[test]
fn dropped_first_baseline_emerges_from_resend_without_second_stall() {
    let run = projectile_run(true);
    assert!(
        run.first_sample.1 > 0.0,
        "the first received sample is the resend, further along"
    );
    assert_hidden_then_continuous(&run);
}

/// A plasma bolt's flight: 40 m/s at 60 Hz.
const PLASMA_STEP_PER_TICK: f32 = 40.0 / 60.0;

/// A host projectile fired on a tick of `fire_parity`, held at its launch point
/// on its fire tick and then flying, with the three snapshots after its first
/// record lost, so the render tick reaches its first sample while that sample
/// is all it has. Returns its drawn x per frame, `None` while undrawn.
fn starved_emergence_run(fire_parity: u32) -> Vec<Option<f32>> {
    let mut h = RelayHarness::new(fixed_delay_link(0x2400), fixed_delay_link(0x2401));
    h.sample_remotes = true;
    h.join();
    for _ in 0..120 {
        h.frame(&idle_command());
    }
    if h.host_tick % 2 != fire_parity {
        h.frame(&idle_command());
    }
    let fire_tick = h.host_tick;
    let (entity, network_id) = h.spawn_replicated_host_entity(Transform::default());
    h.post_movement = Some(Box::new(move |registry, _pawn, tick| {
        let transform = Transform {
            position: Vec3::X * (PLASMA_STEP_PER_TICK * tick.wrapping_sub(fire_tick) as f32),
            ..Transform::default()
        };
        registry.set_component(entity, transform).unwrap();
    }));
    let mut records_sent = 0usize;
    h.down_drop = Some(Box::new(move |datagram| {
        let carries = snapshots(datagram).iter().any(|snapshot| {
            snapshot
                .records
                .iter()
                .any(|record| record.network_id == network_id.0)
        });
        if !carries {
            return false;
        }
        records_sent += 1;
        (2..=4).contains(&records_sent)
    }));
    (0..60)
        .map(|_| {
            h.frame(&idle_command());
            client_view(&h, network_id).1
        })
        .collect()
}

// AC 18 (owner ruling): snapshots lost right after a projectile's first record
// leave the render tick at its one sample. It stays hidden rather than emerging
// into a hold, then moves on every frame from its emergence, never repeating
// its previous drawn position and never jumping.
#[test]
fn starved_first_sample_never_emerges_into_a_hold() {
    for fire_parity in [0, 1] {
        let drawn = starved_emergence_run(fire_parity);
        let emerged_at = drawn
            .iter()
            .position(Option::is_some)
            .expect("the projectile emerged");
        let flight: Vec<f32> = drawn[emerged_at..]
            .iter()
            .map(|x| x.expect("drawn on every frame from its emergence"))
            .collect();
        let steps: Vec<f32> = flight.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let mut sorted = steps.clone();
        sorted.sort_by(f32::total_cmp);
        let median = sorted[sorted.len() / 2];
        for (frame, step) in steps.iter().enumerate() {
            assert!(
                *step > 1.0e-4 && *step <= 2.0 * median,
                "parity {fire_parity}: step {frame} after emergence is {step} against \
                 median {median}: {flight:?}"
            );
        }
    }
}

// The hidden projectile is acked on its apply frame, so the host's flight closes
// one round trip after the first send, not one interpolation delay later.
#[test]
fn hidden_entity_acks_on_apply_frame_and_flight_closes_after_one_round_trip() {
    let run = projectile_run(false);
    let mapped_frame = run.frames.iter().find(|frame| frame.mapped).unwrap().frame;
    assert_eq!(
        run.ack_flush_frame,
        mapped_frame + 1,
        "the ack leaves at the poll after the apply frame"
    );
    let hidden_at_ack = run
        .frames
        .iter()
        .find(|frame| frame.frame == mapped_frame)
        .unwrap()
        .drawn_x
        .is_none();
    assert!(hidden_at_ack, "acked while still hidden");
    // 45 ms each way is under three frames; flush, apply, ack flush and the next
    // snapshot tick add at most four more.
    assert!(
        run.baseline_to_first_delta_frames <= 10,
        "first Delta {} frames after the first FullBaseline",
        run.baseline_to_first_delta_frames
    );
}

/// The transport's per-tick byte allowance (`ConnectionConfig::available_bytes_per_tick`).
const ALLOWANCE: usize = 60_000;

/// One horde run's figures.
struct HordeRun {
    peak_snapshot: usize,
    peak_slices: u64,
    held_peak: usize,
    early_releases: u64,
    held_now: usize,
    presented: usize,
}

// AC 58 / Task 10 measurement: a horde of projectiles spawned mid-session under
// the dev lag preset (45 ms + 60 ms jitter + 5% loss each way). Every encoded
// per-client snapshot stays within the transport's per-tick allowance; the run
// reports the peak beside it and the held-cue store's peak occupancy and early
// releases against its bound. Two observer cues per projectile (fire and
// impact) ride the reliable lane as the host sends them.
// The projectiles carry no projectile facts, so their impact cues take the
// unmatched path: the held-cue figures describe unmatched cues only.
fn horde_run(horde: usize, frames: u64) -> HordeRun {
    use super::predict_reconcile_relay_link_test_fixtures::dev_links;
    use postretro_net::wire::{
        WeaponCue, WeaponCueAnchor, WeaponCueContact, WeaponCueKind, WireShotId,
    };

    let (to_server, to_client) = dev_links(0x2200);
    let mut h = RelayHarness::new(to_server, to_client);
    h.log_datagrams = true;
    h.sample_remotes = true;
    h.join();
    for _ in 0..60 {
        h.frame(&idle_command());
    }
    let log_start = h.down_log.len();
    let mut live: Vec<(postretro_entities::EntityId, NetworkId, u32, u8)> = Vec::new();
    let mut ordinal = 0u8;
    let mut peak_snapshot = 0usize;
    for _ in 0..frames {
        // Keep HORDE projectiles alive: two spawn each frame, each lives 60.
        let tick = h.host_tick;
        if live.len() < horde {
            for _ in 0..2 {
                let (entity, network_id) = h.spawn_replicated_host_entity(Transform::default());
                ordinal = ordinal.wrapping_add(1) % 16;
                live.push((entity, network_id, tick, ordinal));
                let fire = WeaponCue {
                    shot_id: WireShotId {
                        pawn: 1,
                        start_tick: tick,
                        lane: 0,
                        ordinal,
                    },
                    kind: WeaponCueKind::Activate,
                    sound: Some("fire".into()),
                    additional_sound: None,
                    alias: None,
                    anchor: WeaponCueAnchor::Contacts(vec![WeaponCueContact {
                        point: [0.0; 3],
                        normal: [0.0; 3],
                        target: None,
                    }]),
                    tick: tick + 2,
                    projectile: None,
                    damaged_pawns: Vec::new(),
                    weapon: None,
                    damage_type: None,
                    origin: None,
                };
                h.server.send_weapon_cues(CLIENT_ID, vec![fire]);
            }
        }
        // Move every live projectile; retire the oldest after 60 ticks with an
        // impact cue naming it.
        let mut retired = Vec::new();
        for (index, (entity, network_id, born, ordinal)) in live.iter().enumerate() {
            let age = tick.wrapping_sub(*born) as f32;
            let lane = (index % 7) as f32;
            h.host_registry
                .set_component(
                    *entity,
                    Transform {
                        position: Vec3::new(age * 0.5, lane, 0.0),
                        ..Transform::default()
                    },
                )
                .unwrap();
            if tick.wrapping_sub(*born) >= 60 {
                retired.push(index);
                let impact = WeaponCue {
                    shot_id: WireShotId {
                        pawn: 1,
                        start_tick: *born,
                        lane: 0,
                        ordinal: *ordinal,
                    },
                    kind: WeaponCueKind::Impact,
                    sound: Some("impact".into()),
                    additional_sound: None,
                    alias: None,
                    anchor: WeaponCueAnchor::Contacts(vec![WeaponCueContact {
                        point: [age * 0.5, lane, 0.0],
                        normal: [-1.0, 0.0, 0.0],
                        target: None,
                    }]),
                    tick: tick + 2,
                    projectile: Some(*network_id),
                    damaged_pawns: Vec::new(),
                    weapon: None,
                    damage_type: None,
                    origin: None,
                };
                h.server.send_weapon_cues(CLIENT_ID, vec![impact]);
            }
        }
        for index in retired.into_iter().rev() {
            let (entity, ..) = live.remove(index);
            h.host_registry.despawn(entity).unwrap();
        }
        h.frame(&idle_command());
    }
    for _ in 0..60 {
        h.frame(&idle_command());
    }
    // A snapshot past renet's 1200-byte slice size goes out sliced, and the log
    // keeps no slice payload: bound it by its slice count.
    const SLICE_BYTES: usize = 1200;
    let mut peak_slices = 0u64;
    for datagram in &h.down_log[log_start..] {
        for snapshot in snapshots(datagram) {
            peak_snapshot = peak_snapshot.max(wire::encode(&snapshot).len());
        }
        if let Some(RenetDatagram::Slice {
            reliable: false,
            num_slices,
            ..
        }) = datagram.contents
            && datagram.channel == Some(Channel::Snapshot)
        {
            peak_slices = peak_slices.max(num_slices);
        }
    }
    let sliced_bound = peak_slices as usize * SLICE_BYTES;
    let peak_snapshot = peak_snapshot.max(sliced_bound);
    let NetEndpoint::Client { replication, .. } = &h.endpoint else {
        unreachable!("the relay endpoint is a client");
    };
    let (held_now, held_peak, early_releases) = replication.held_cue_stats();
    HordeRun {
        peak_snapshot,
        peak_slices,
        held_peak,
        early_releases,
        held_now,
        presented: h.presented_cues.len(),
    }
}

// AC 58: a projectile horde spawned mid-session under the dev lag preset (45 ms
// + 60 ms jitter + 5% loss each way): no per-client snapshot exceeds the
// transport's per-tick allowance, and the held-cue store never releases early.
#[test]
fn projectile_horde_under_dev_profile_stays_within_transport_allowance() {
    let run = horde_run(40, 120);
    assert!(
        run.peak_snapshot <= ALLOWANCE,
        "peak {} B",
        run.peak_snapshot
    );
    assert_eq!(run.early_releases, 0);
    assert!(run.presented > 0);
}

// AC 58 measurement: the full horde, reported beside the allowance and the
// held-cue bound.
#[test]
#[ignore = "measurement: run with --ignored --nocapture to report the figures"]
fn projectile_horde_measurement_reports_peak_snapshot_and_held_cues() {
    const HORDE: usize = 120;
    let run = horde_run(HORDE, 240);
    eprintln!(
        "[horde 45/60/5] {HORDE} live projectiles: peak per-client snapshot {} B \
         (sliced: {} slices) of {ALLOWANCE} B allowance; held cues peak {} of 256, \
         early releases {}, held at end {}; cues presented {}",
        run.peak_snapshot,
        run.peak_slices,
        run.held_peak,
        run.early_releases,
        run.held_now,
        run.presented,
    );
    assert!(run.peak_snapshot <= ALLOWANCE);
}

/// One end-of-life run: a host projectile flies into a wall at x = 6 and its
/// impact cue names it; the host despawns it with the contact reason
/// `tombstone_after_ticks` after the contact, standing in for its retained end
/// pose awaiting acknowledgement.
struct WallRun {
    /// Per frame: drawn x, `None` while undrawn.
    drawn: Vec<(u64, Option<f32>)>,
    flash_frames: Vec<u64>,
    impact_frames: Vec<u64>,
    entity_left: bool,
}

fn wall_run(link: postretro_net::harness::LinkConfig, tombstone_after_ticks: u32) -> WallRun {
    use postretro_net::wire::{
        WeaponCue, WeaponCueAnchor, WeaponCueContact, WeaponCueKind, WireShotId,
    };

    const WALL_X: f32 = 6.0;
    let mut h = RelayHarness::new(link, link);
    h.sample_remotes = true;
    h.join();
    for _ in 0..60 {
        h.frame(&idle_command());
    }
    if h.host_tick.is_multiple_of(2) {
        h.frame(&idle_command());
    }
    let spawn_tick = h.host_tick;
    let (entity, network_id) = h.spawn_replicated_host_projectile(Transform::default(), spawn_tick);
    let contact_tick = spawn_tick + (WALL_X / SPEED_PER_TICK) as u32;
    let mut drawn = Vec::new();
    let mut entity_present = true;
    for _ in 0..120 {
        let tick = h.host_tick;
        if entity_present {
            let x = (SPEED_PER_TICK * tick.wrapping_sub(spawn_tick) as f32).min(WALL_X);
            h.host_registry
                .set_component(
                    entity,
                    Transform {
                        position: Vec3::X * x,
                        ..Transform::default()
                    },
                )
                .unwrap();
        }
        if tick == contact_tick {
            let cue = WeaponCue {
                shot_id: WireShotId {
                    pawn: 1,
                    start_tick: spawn_tick,
                    lane: 0,
                    ordinal: 0,
                },
                kind: WeaponCueKind::Impact,
                sound: Some("impact".into()),
                additional_sound: None,
                alias: None,
                anchor: WeaponCueAnchor::Contacts(vec![WeaponCueContact {
                    point: [WALL_X, 0.0, 0.0],
                    normal: [-1.0, 0.0, 0.0],
                    target: None,
                }]),
                tick: super::observer_cue_tick(tick),
                projectile: Some(network_id),
                damaged_pawns: Vec::new(),
                weapon: None,
                damage_type: None,
                origin: None,
            };
            h.server.send_weapon_cues(CLIENT_ID, vec![cue]);
        }
        if entity_present && tick == contact_tick + tombstone_after_ticks {
            h.server_replication.set_next_despawn_reason(
                network_id.0,
                crate::netcode::PROJECTILE_CONTACT_DESPAWN_REASON,
            );
            h.host_registry.despawn(entity).unwrap();
            entity_present = false;
        }
        h.frame(&idle_command());
        give_client_copy_projectile_provenance(&mut h, network_id);
        drawn.push((h.frame, client_view(&h, network_id).1));
    }
    let impact_frames = h
        .presented_cues
        .iter()
        .filter(|(_, cue)| cue.projectile == Some(network_id))
        .map(|(frame, _)| *frame)
        .collect();
    let NetEndpoint::Client { replication, .. } = &h.endpoint else {
        unreachable!("the relay endpoint is a client");
    };
    WallRun {
        drawn,
        flash_frames: h.flash_frames.clone(),
        impact_frames,
        entity_left: replication.entity_for_network_id(network_id).is_none(),
    }
}

/// The relay client carries no projectile descriptor table, so it cannot
/// materialize the display copy; stamp the provenance that materialization
/// would, so the contact flash resolves its descriptor class.
fn give_client_copy_projectile_provenance(h: &mut RelayHarness, network_id: NetworkId) {
    use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
    let NetEndpoint::Client { replication, .. } = &h.endpoint else {
        unreachable!("the relay endpoint is a client");
    };
    if let Some(id) = replication.entity_for_network_id(network_id)
        && h.client_registry
            .get_component::<DescriptorProvenance>(id)
            .is_err()
    {
        h.client_registry
            .set_component(
                id,
                DescriptorProvenance {
                    canonical_name: "bolt".into(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::ProjectilePresentation,
                },
            )
            .unwrap();
    }
}

fn assert_retires_at_drawn_contact(run: &WallRun) {
    let emerged = run
        .drawn
        .iter()
        .position(|(_, x)| x.is_some())
        .expect("the projectile emerged");
    let retired = emerged
        + run.drawn[emerged..]
            .iter()
            .position(|(_, x)| x.is_none())
            .expect("the projectile retired");
    let flight: Vec<f32> = run.drawn[emerged..retired]
        .iter()
        .map(|(_, x)| x.unwrap())
        .collect();
    assert!(
        flight.iter().all(|x| *x <= 6.0 + 1.0e-4),
        "never past the contact plane"
    );
    let steps: Vec<f32> = flight.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let mut sorted = steps.clone();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    assert!(
        steps
            .iter()
            .all(|step| *step > 0.0 && *step <= 2.0 * median),
        "advances every frame, no step past twice the median: {steps:?}"
    );
    let retire_frame = run.drawn[retired].0;
    assert_eq!(
        run.flash_frames,
        [retire_frame],
        "one flash, on the retirement frame"
    );
    assert_eq!(
        run.impact_frames,
        [retire_frame],
        "burst, sound and named events with the flash"
    );
    assert!(
        run.drawn[retired..].iter().all(|(_, x)| x.is_none()),
        "no body after retirement"
    );
    assert!(run.entity_left, "the tombstone clears it");
}

// AC 40–43 at ~90 ms round trip: the tombstone lands after the drawn contact.
#[test]
fn projectile_retires_at_drawn_contact_over_a_ninety_ms_link() {
    assert_retires_at_drawn_contact(&wall_run(fixed_delay_link(0x2300), 8));
}

// AC 40–42 at zero latency: the tombstone lands before the drawn contact, is
// acked, and the body still flies to the contact.
#[test]
fn projectile_retires_at_drawn_contact_with_tombstone_first_at_zero_latency() {
    let link = postretro_net::harness::LinkConfig {
        delay: 0,
        jitter: 0,
        loss_probability: 0.0,
        seed: 0x2310,
    };
    assert_retires_at_drawn_contact(&wall_run(link, 1));
}
