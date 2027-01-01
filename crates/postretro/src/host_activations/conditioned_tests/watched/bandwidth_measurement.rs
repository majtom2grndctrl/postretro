// What the record of each pawn's running weapon action costs on the wire: snapshot
// bytes to the shooter and to a watcher through a per-shell reload that never ends,
// as sent, and as the same snapshots encode with no action in them. Then the columns
// themselves: what an action field at rest takes, and an NPC state's rate scale. It
// bounds nothing and only prints. Run it on purpose, alone:
//   cargo test -p postretro-engine --bin postretro-engine -- --ignored --nocapture --test-threads=1 weapon_action_snapshot_bandwidth
// See: context/lib/networking.md §Wire/codec invariants · §Channel model

use postretro_entities::AmmoReserve;
use postretro_entities::components::grant::{GrantOutcome, grant_resource};
use postretro_net::harness::{RenetDatagram, parse_renet_datagram, participation_frame_payload};
use postretro_net::transport::Channel;
use postretro_net::wire::{
    RawEntityRecord, RawSnapshotMessage, WireMeshAnimationState, WireWeaponAction,
};

use super::*;

/// One shell of the dev shotgun.
const SHELL_MS: u32 = 450;
const SETTLE_TICKS: u32 = 120;
/// Ten seconds: 22 shells.
const SAMPLED_TICKS: u32 = 600;
/// The most players one game holds, all of them reloading.
const FULL_GAME: usize = postretro_foundation::seat::SESSION_PLAYER_CAPACITY;

fn running() -> sim::SimCommand {
    let mut command = neutral();
    command.movement.wish_dir = Vec2::X;
    command.movement.running = true;
    command
}

/// Take back every shell loaded, so the reload always has another to load.
fn unload(fixture: &Fixture) {
    let weapon = fixture.host_weapon(0);
    let mut registry = fixture.host.borrow_mut();
    let Ok(ComponentValue::Weapon(weapon)) =
        registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    else {
        panic!("the slot holds a weapon")
    };
    weapon.magazine = 1;
    let kind = weapon.ammo.as_ref().unwrap().ammo_type.clone();
    let pawn = fixture.host_actors.pawn;
    let reserve = registry.get_component::<AmmoReserve>(pawn).unwrap();
    let spent = 100_u32.saturating_sub(reserve.available(&kind));
    let granted = grant_resource(&mut registry, pawn, &kind, spent as f32);
    assert_eq!(granted, GrantOutcome::Applied);
}

/// The snapshots a client was sent, each whole in one datagram.
fn snapshots(tap: &[(u64, Vec<u8>)], client: u64) -> Vec<RawSnapshotMessage> {
    let mut snapshots = Vec::new();
    for (_, packet) in tap.iter().filter(|(to, _)| *to == client) {
        match parse_renet_datagram(packet).expect("a renet datagram") {
            RenetDatagram::Unreliable { channel, messages }
                if channel == u8::from(Channel::Snapshot) =>
            {
                for message in messages {
                    let payload = participation_frame_payload(&message).expect("a snapshot frame");
                    snapshots.push(wire::decode(&payload).expect("a snapshot"));
                }
            }
            RenetDatagram::Slice { channel, .. } => {
                assert_ne!(channel, u8::from(Channel::Snapshot), "no snapshot is cut");
            }
            _ => {}
        }
    }
    snapshots
}

/// `snapshot` with its pawn `players` times over, each at a pose of its own.
fn crowded(snapshot: &RawSnapshotMessage, players: usize) -> RawSnapshotMessage {
    let pawn = |record: &&RawEntityRecord| record.has_active_weapon_archetype;
    let mut crowded = snapshot.clone();
    let Some(pawn) = snapshot.records.iter().find(pawn) else {
        return crowded;
    };
    for player in 1..players {
        let mut record = pawn.clone();
        record.network_id += 1000 + player as u32;
        record.local_player = false;
        for component in &mut record.components {
            if let Some(transform) = &mut component.transform {
                for axis in &mut transform.position {
                    *axis += player as f32 * 1.37;
                }
            }
        }
        // They did not all press the key on one tick.
        if let Some(action) = &mut record.weapon_action {
            action.start_tick = action.start_tick.saturating_sub(player as u32 * 3);
        }
        crowded.records.push(record);
    }
    crowded
}

/// How far the pawn's records say it went, in metres.
fn travelled(snapshots: &[RawSnapshotMessage]) -> f32 {
    let place = |snapshot: &RawSnapshotMessage| {
        let components = snapshot
            .records
            .iter()
            .flat_map(|record| &record.components);
        let mut transforms = components.filter_map(|component| component.transform.as_ref());
        transforms.next().map(|pose| Vec3::from(pose.position))
    };
    let places: Vec<_> = snapshots.iter().filter_map(place).collect();
    places
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum()
}

/// Print the bytes the new columns take in a snapshot of `count` records: an action
/// field with no action in it, and the rate scale of a mesh state in each.
fn print_columns(count: usize) {
    let resting = vec![None::<WireWeaponAction>; count];
    let bare = vec![(); count];
    let states: Vec<_> = (0..count)
        .map(|npc| WireMeshAnimationState {
            current_state: "draw_rifle".to_string(),
            rate_scale: if npc == 0 { 2.0 } else { 1.0 },
        })
        .collect();
    let names: Vec<_> = states
        .iter()
        .map(|state| state.current_state.clone())
        .collect();
    eprintln!(
        "[ActionBandwidth] {count:>2} records: action field at rest {} B, rate scale of {count} mesh states {} B",
        wire::encode(&resting).len() - wire::encode(&bare).len(),
        wire::encode(&states).len() - wire::encode(&names).len(),
    );
}

/// Print what `sent` took a second, and what it would with no action in it.
fn print_row(label: &str, sent: &[RawSnapshotMessage]) {
    let bytes = |snapshots: &[RawSnapshotMessage]| -> usize {
        let encoded = snapshots
            .iter()
            .map(|snapshot| wire::encode(snapshot).len());
        encoded.sum()
    };
    let mut silent = sent.to_vec();
    let mut actions = 0;
    for record in silent.iter_mut().flat_map(|snapshot| &mut snapshot.records) {
        actions += usize::from(record.weapon_action.take().is_some());
    }
    let seconds = f64::from(SAMPLED_TICKS) * f64::from(DT);
    let [with, without] = [bytes(sent), bytes(&silent)].map(|bytes| bytes as f64);
    let count = sent.len() as f64;
    eprintln!(
        "[ActionBandwidth] {label:<44} {:>4.1} snapshots/s, {:6.1} B each | {:7.0} B/s, {:7.0} B/s without: \
         +{:4.0} B/s, +{:4.1} B a snapshot, {:.2} actions in each",
        count / seconds,
        with / count,
        with / seconds,
        without / seconds,
        (with - without) / seconds,
        (with - without) / count,
        actions as f64 / count,
    );
}

fn measure(label: &str, command: fn() -> sim::SimCommand, reload: bool) {
    let mut watched = Watched::new(Cast::new(timed(150, 200)), LinkConfig::perfect());
    let watcher = watched.watch_and_settle(LinkConfig::perfect());
    let watcher = watched.watchers[watcher].client_id;
    let mut pressed = command();
    pressed.reload = reload;
    if reload {
        watched.short(0, ReloadStyle::PerShell, SHELL_MS);
        unload(&watched.fixture);
    }
    watched.step(pressed);
    let mut shells = std::collections::BTreeSet::new();
    for tick in 0..SETTLE_TICKS + SAMPLED_TICKS {
        if tick == SETTLE_TICKS {
            watched.fixture.downlink_tap = Some(Vec::new());
        }
        if reload {
            unload(&watched.fixture);
        }
        watched.step(command());
        let record = watched.record();
        assert_eq!(record.is_some(), reload, "tick {tick}");
        if tick >= SETTLE_TICKS {
            shells.extend(record.map(|record| record.start_tick));
        }
    }
    eprintln!("[ActionBandwidth] {label}: {} shells", shells.len());
    let tap = watched.fixture.downlink_tap.take().unwrap();
    for (peer, client) in [("the shooter", CLIENT), ("a watcher", watcher)] {
        let sent = snapshots(&tap, client);
        if client == watcher {
            let metres = travelled(&sent);
            eprintln!("[ActionBandwidth] {label}: the pawn went {metres:.1} m");
        }
        print_row(&format!("{label}, to {peer}"), &sent);
        if client == watcher {
            let full: Vec<_> = sent
                .iter()
                .map(|snapshot| crowded(snapshot, FULL_GAME))
                .collect();
            print_row(&format!("{label}, {FULL_GAME} pawns, to a watcher"), &full);
        }
    }
}

#[test]
#[ignore = "measurement: run with --ignored --nocapture --test-threads=1"]
fn weapon_action_snapshot_bandwidth() {
    measure("standing, reloading", neutral, true);
    measure("running, reloading", running, true);
    measure("running, at rest", running, false);
    for count in [1, FULL_GAME, 32, 64] {
        print_columns(count);
    }
}
