// What a switch speed's delivery puts on the wire, who receives it, and what
// its landing leaves alone.
// See: context/lib/networking.md §What gates, and what replicates instead
use super::fixture::OBSERVER;
use super::speed_fixture::{
    CLIENT_OWN_SPEED, DescriptorEdit, HANDS, LOADER, POINTS, SEAT, SpeedJoin, TEAMMATE, equip,
    set_seat_skill, skill,
};
use super::*;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityTypeDescriptor, SlotTable, SlotValue};
use postretro_foundation::ActivationPhase;
use postretro_net::harness::{RenetDatagram, parse_renet_datagram, participation_frame_payload};
use postretro_net::transport::Channel;

/// Stats no other field of any message could hold by chance, so finding one
/// means it was sent.
const OWNER_HANDS: f32 = 0.718_281_8;
const OWNER_LOADER: f32 = 1.370_218_6;
const TEAMMATE_HANDS: f32 = 0.414_213_6;
const OWNER_POINTS: f32 = 57.721_566;

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn numbers(value: &Value, out: &mut Vec<f32>) {
    match value {
        Value::Number(number) => out.push(number.as_f64().unwrap() as f32),
        Value::Array(values) => values.iter().for_each(|value| numbers(value, out)),
        Value::Object(fields) => fields.values().for_each(|value| numbers(value, out)),
        _ => {}
    }
}

/// Every key a whole tuning payload has. One added for a speed's source, or for a
/// reload speed, is a change to what a client learns.
const TUNING_KEYS: [&str; 12] = [
    "environment",
    "epoch",
    "life_state_names",
    "life_state_profiles",
    "life_state_table_revision",
    "movement",
    "quick_melee",
    "quick_weapons",
    "spawn_active_slot",
    "weapon_attack_speed",
    "weapon_switch_speed",
    "wieldables",
];

/// Every key of an update a speed alone causes.
const SPEED_UPDATE_KEYS: [&str; 3] = ["epoch", "weapon_attack_speed", "weapon_switch_speed"];

/// The tuning bytes a client received, whole payloads first and then updates:
/// each checked to hold [`TUNING_KEYS`] or [`SPEED_UPDATE_KEYS`] alone, to name
/// no slot and no authored block, and to hold none of `secrets`.
fn assert_tuning_names_no_source(tunings: &[Vec<u8>], secrets: &[f32]) {
    let whole = |bytes: &Vec<u8>| contains(bytes, b"\"wieldables\"");
    assert!(tunings.is_sorted_by_key(|bytes| !whole(bytes)));
    assert!(whole(&tunings[0]) && !whole(tunings.last().unwrap()));
    for bytes in tunings {
        for name in ["skills", "quickHands", "weaponSpeed"] {
            assert!(!contains(bytes, name.as_bytes()), "{name} was sent");
        }
        let payload: Value = serde_json::from_slice(bytes).unwrap();
        let keys: BTreeSet<_> = payload.as_object().unwrap().keys().collect();
        let mut keys = keys.into_iter();
        if whole(bytes) {
            assert!(keys.eq(&TUNING_KEYS), "{payload}");
        } else {
            let of_a_speed = |key: &String| SPEED_UPDATE_KEYS.contains(&key.as_str());
            assert!(keys.all(of_a_speed), "{payload}");
        }
        let mut sent = Vec::new();
        numbers(&payload, &mut sent);
        for secret in secrets {
            assert!(!sent.contains(secret), "{secret} was sent");
        }
    }
}

/// The datagrams a client was sent, searched for text: a slot name, or a
/// number in a JSON payload. Snapshots pack their numbers across bytes, so
/// [`a_stat_changes_nothing_sent_to_a_client_it_does_not_reach`] covers those.
struct Tap<'a>(&'a [(u64, Vec<u8>)], u64);

impl Tap<'_> {
    fn holds(&self, needle: &str) -> bool {
        self.0
            .iter()
            .any(|(client, packet)| *client == self.1 && contains(packet, needle.as_bytes()))
    }
}

fn slot_value(table: &SlotTable, name: &str) -> Option<SlotValue> {
    table.get(name).unwrap().value.clone()
}

fn assert_no_speed_component(registry: &EntityRegistry) {
    assert_eq!(
        registry.iter_with_kind(ComponentKind::WeaponSpeed).count(),
        0,
        "a client's registry holds no weapon speed"
    );
}

/// Write every distinctive stat and step until the client switches at the
/// owner's, tapping both downlinks from before the write.
fn deliver_distinct_stats(fixture: &mut Fixture) -> u32 {
    fixture.downlink_tap = Some(Vec::new());
    {
        let ctx = fixture.host_ctx.as_ref().unwrap();
        set_seat_skill(ctx, SEAT, LOADER, OWNER_LOADER);
        set_seat_skill(ctx, SEAT, POINTS, OWNER_POINTS);
        set_seat_skill(ctx, TEAMMATE, HANDS, TEAMMATE_HANDS);
    }
    let next = fixture.settle_switch_stat(OWNER_HANDS, 90);
    fixture.idle(next, 30);
    next + 30
}

#[test]
fn host_local_slot_speed_reaches_only_its_owner() {
    let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], mandated_link());
    let press = deliver_distinct_stats(&mut fixture);
    let speed = OWNER_HANDS + 1.0;
    assert_eq!(fixture.client_switch_speed(), speed);

    // It drives the remote client's switch: 349 ms down and 116 ms up.
    let switch = super::latched::press_until_ready(&mut fixture, 1, press);
    assert_eq!((switch.repoint, switch.raised), (press + 20, press + 27));
    fixture.idle(switch.raised + 1, 60);
    assert_eq!(fixture.host_selection_changes(), [(switch.repoint, 1)]);

    // The client holds the speed and nothing it came from. Its table takes the
    // slot beside them that the host does replicate.
    let receive = fixture.receive.as_ref().unwrap();
    {
        let table = receive.ctx.slot_table.borrow();
        let default = Some(SlotValue::Number(0.0));
        assert_eq!(slot_value(&table, HANDS), default);
        assert_eq!(slot_value(&table, LOADER), default);
        assert_eq!(
            slot_value(&table, POINTS),
            Some(SlotValue::Number(OWNER_POINTS))
        );
        let hands = table.get(HANDS).unwrap().per_seat_value(SEAT).cloned();
        assert_eq!(hands, default, "nor under any seat");
    }
    assert_no_speed_component(&fixture.local.borrow());

    let reload_speed = OWNER_LOADER + 1.0;
    let secrets = [OWNER_HANDS, OWNER_LOADER, reload_speed];
    assert_tuning_names_no_source(&receive.received_tuning, &secrets);
    let tap = Tap(fixture.downlink_tap.as_ref().unwrap(), CLIENT);
    // The search finds what was sent.
    assert!(tap.holds(&speed.to_string()));
    for secret in secrets {
        assert!(!tap.holds(&secret.to_string()), "{secret} was sent");
    }
    assert!(!tap.holds("quickHands"));
    assert!(!tap.holds("quickReload"));
}

#[test]
fn speed_goes_to_its_owner_alone() {
    let join = SpeedJoin {
        attack: skill(HANDS),
        ..Default::default()
    };
    let mut fixture = Fixture::with_switch_stat_join([equip(600, 200); 4], mandated_link(), join);
    fixture.seat_teammate();
    let next = deliver_distinct_stats(&mut fixture);
    let (owner, teammate) = (OWNER_HANDS + 1.0, TEAMMATE_HANDS + 1.0);
    let reload_speed = OWNER_LOADER + 1.0;
    super::latched::press_until_ready(&mut fixture, 1, next);

    let observer = &fixture.switch_receive.as_ref().unwrap().observer;
    let teammate_tunings: Vec<Vec<u8>> = observer
        .control
        .iter()
        .filter_map(|message| match message {
            wire::ServerControlMessage::Tuning(bytes) => Some(bytes.clone()),
            _ => None,
        })
        .collect();
    let owner_tunings = &fixture.receive.as_ref().unwrap().received_tuning;
    let private = [OWNER_HANDS, OWNER_LOADER, TEAMMATE_HANDS, reload_speed];
    for (tunings, own, other) in [
        (owner_tunings, owner, teammate),
        (&teammate_tunings, teammate, owner),
    ] {
        assert_tuning_names_no_source(tunings, &[&private[..], &[other]].concat());
        let last: Value = serde_json::from_slice(tunings.last().unwrap()).unwrap();
        for speed in ["weapon_switch_speed", "weapon_attack_speed"] {
            assert_eq!(last[speed].as_f64().unwrap() as f32, own, "{speed}");
        }
    }
    for (client, own, other) in [(CLIENT, owner, teammate), (OBSERVER, teammate, owner)] {
        let tap = Tap(fixture.downlink_tap.as_ref().unwrap(), client);
        assert!(tap.holds(&own.to_string()));
        for private in private.into_iter().chain([other]) {
            assert!(
                !tap.holds(&private.to_string()),
                "{private} reached {client}"
            );
        }
    }
    // The teammate sees the owner's pawn, with no speed on it.
    assert_no_speed_component(&observer.registry);
    assert_eq!(
        slot_value(&observer.slots.borrow(), HANDS),
        Some(SlotValue::Number(0.0))
    );
    assert_ne!(
        slot_value(&observer.slots.borrow(), POINTS),
        Some(SlotValue::Number(OWNER_POINTS))
    );
}

/// One downlink message, comparable between runs. The host numbers the
/// baselines of one tick in hash order, so which entity or slot takes which
/// number differs. A snapshot is therefore decoded: its entity records'
/// baseline numbers are taken off them and sorted, and its state records',
/// which come from one counter over every client's slots, are dropped.
/// Everything else is compared as sent.
#[derive(Debug, PartialEq)]
enum Sent {
    Snapshot(Box<wire::RawSnapshotMessage>, Vec<u32>),
    Bytes(Vec<u8>),
}

impl Sent {
    fn read(packet: &[u8]) -> Vec<Self> {
        let Some(RenetDatagram::Unreliable { channel, messages }) = parse_renet_datagram(packet)
        else {
            return vec![Self::Bytes(packet.to_vec())];
        };
        assert_eq!(channel, u8::from(Channel::Snapshot));
        messages
            .iter()
            .map(|message| {
                let payload = participation_frame_payload(message).unwrap();
                let mut snapshot: wire::RawSnapshotMessage = wire::decode(&payload).unwrap();
                let mut baselines = Vec::new();
                for record in &mut snapshot.records {
                    baselines.push(std::mem::take(&mut record.baseline_id_or_ref));
                    baselines.push(std::mem::take(&mut record.new_baseline_id_or_tombstone_id));
                }
                baselines.sort_unstable();
                for record in &mut snapshot.state_records {
                    record.baseline_ref = 0;
                    record.baseline_id = 0;
                }
                Self::Snapshot(Box::new(snapshot), baselines)
            })
            .collect()
    }
}

/// Everything each client is sent over 60 ticks that begin by writing the
/// owner's two stats, in order, beside how many bytes it took.
fn downlinks(hands: f32, loader: f32) -> [(Vec<Sent>, usize); 2] {
    let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], LinkConfig::perfect());
    fixture.seat_teammate();
    fixture.idle(90, 30);
    fixture.downlink_tap = Some(Vec::new());
    set_seat_skill(fixture.host_ctx.as_ref().unwrap(), SEAT, LOADER, loader);
    fixture.set_switch_stat(hands);
    fixture.idle(120, 60);
    assert_eq!(fixture.host_switch_speed(), hands + 1.0);
    let reload = postretro_entities::components::weapon_speed::reload_speed(
        &fixture.host.borrow(),
        fixture.host_actors.pawn,
    );
    assert_eq!(reload, loader + 1.0);
    let tap = fixture.downlink_tap.take().unwrap();
    [CLIENT, OBSERVER].map(|client| {
        let packets = tap.iter().filter(|(to, _)| *to == client);
        let bytes = packets.clone().map(|(_, packet)| packet.len()).sum();
        (
            packets.flat_map(|(_, packet)| Sent::read(packet)).collect(),
            bytes,
        )
    })
}

#[test]
fn a_stat_changes_nothing_sent_to_a_client_it_does_not_reach() {
    let [(quiet_owner, quiet_bytes), (quiet_teammate, _)] = downlinks(0.0, 0.0);
    for sent in [&quiet_owner, &quiet_teammate] {
        let snapshots = sent
            .iter()
            .filter(|sent| matches!(sent, Sent::Snapshot(..)));
        assert!(snapshots.count() >= 30);
    }
    // A reload speed reaches neither client.
    let [(owner, _), (teammate, _)] = downlinks(0.0, OWNER_LOADER);
    assert!(owner == quiet_owner);
    assert!(teammate == quiet_teammate);
    // A switch speed reaches its owner, in one more message, and not the
    // teammate.
    let [(_, bytes), (teammate, _)] = downlinks(OWNER_HANDS, 0.0);
    assert!(bytes > quiet_bytes);
    assert!(teammate == quiet_teammate);
}

// The client's own descriptors author a literal speed. Its host-replicated
// pawn takes no speed from them, so no press can read one.
#[test]
fn a_clients_own_authored_speed_never_times_its_switch() {
    let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], LinkConfig::perfect());
    assert_eq!(
        fixture.receive.as_ref().unwrap().client_descriptors[0].weapon_speed,
        Some(postretro_foundation::WeaponSpeedDescriptor {
            switch: Some(postretro_foundation::NumberOrIr::Literal(CLIENT_OWN_SPEED)),
            reload: Some(postretro_foundation::NumberOrIr::Literal(CLIENT_OWN_SPEED)),
            attack: Some(postretro_foundation::NumberOrIr::Literal(CLIENT_OWN_SPEED)),
        })
    );
    assert_no_speed_component(&fixture.local.borrow());
    // At the payload's speed, 1, 600 ms lowers for 36 ticks, the press's own
    // the first, and 200 ms raises for the 12 after the repoint: 90 + 35, then
    // 125 + 12. Speed 7 would take 6 and 2.
    let switch = super::latched::press_until_ready(&mut fixture, 1, 90);
    assert_eq!((switch.repoint, switch.raised), (125, 137));

    // Even one on the pawn times nothing: the payload's speed is the only one.
    let own = WeaponSpeedComponent::from_descriptor(
        fixture.receive.as_ref().unwrap().client_descriptors[0]
            .weapon_speed
            .as_ref()
            .unwrap(),
        None,
    );
    let pawn = fixture.local_actors.pawn;
    fixture.local.borrow_mut().set_component(pawn, own).unwrap();
    fixture.idle(138, 62);
    // The same 35 and 12 ticks, from 200.
    let switch = super::latched::press_until_ready(&mut fixture, 0, 200);
    assert_eq!((switch.repoint, switch.raised), (235, 247));
}

#[test]
fn a_speed_change_sends_the_speed_and_no_weapon_row() {
    let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], LinkConfig::perfect());
    let mut next = 90;
    let whole: Value = serde_json::from_slice(&fixture.last_received_tuning()).unwrap();
    assert_eq!(whole["weapon_switch_speed"], json!(1.0));
    assert!(whole["wieldables"][0].is_object());
    for (stat, speed) in [(0.25, 1.25), (9.0, 10.0)] {
        next = fixture.settle_switch_stat(stat, next);
        let sent: Value = serde_json::from_slice(&fixture.last_received_tuning()).unwrap();
        let epoch = postretro_combat_model::TUNING_PAYLOAD_EPOCH;
        assert_eq!(
            sent,
            json!({ "epoch": epoch, "weapon_switch_speed": speed })
        );
    }
}

// A stat may move on every host tick. Its owner hears of it four times a
// second, so a press latches a speed the host has already left, and both peers
// still end that lower and raise on the same ticks.
#[test]
fn a_speed_moving_every_tick_is_resent_four_times_a_second_and_peers_agree() {
    const MOVING: u32 = 180;
    const PRESS: u32 = 170;
    for link in [LinkConfig::perfect(), mandated_link()] {
        let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], link);
        let first = fixture.receive.as_ref().unwrap().received_tuning.len();
        let (mut repoint, mut raised, mut pressed_at) = (None, None, None);
        for offset in 0..MOVING {
            let tick = 90 + offset;
            fixture.set_switch_stat(0.5 + offset as f32 / 100.0);
            let mut command = neutral();
            if tick == PRESS {
                pressed_at = Some(fixture.client_switch_speed());
                assert!(fixture.host_switch_speed() > pressed_at.unwrap());
                command = selecting(1);
            }
            fixture.step(tick, command);
            let (inventory, state, _) = super::latched::owner(&fixture);
            if inventory.active_slot == 1 {
                repoint.get_or_insert(tick);
                if state == WieldableState::Idle {
                    raised.get_or_insert(tick);
                }
            }
        }
        fixture.idle(90 + MOVING, 60);

        // One at once, then one every 15 ticks, and the last value reached.
        let received = &fixture.receive.as_ref().unwrap().received_tuning[first..];
        assert_eq!(
            received.len(),
            180 / 15 + 1,
            "the last is owed after it stops"
        );
        assert_eq!(fixture.host_switch_speed(), 1.5 + 179.0 / 100.0);
        assert_eq!(fixture.client_switch_speed(), fixture.host_switch_speed());

        let (repoint, raised) = (repoint.unwrap(), raised.unwrap());
        let [sent] = fixture.sent_switches[..] else {
            panic!("one press declares once")
        };
        let at_press = |baseline: f32| (baseline / pressed_at.unwrap()).round() as u32;
        assert_eq!(
            (sent.lower_ms, sent.raise_ms),
            (at_press(600.0), at_press(200.0))
        );
        assert_eq!(fixture.host_selection_changes(), [(repoint, 1)]);
        super::latched::assert_host_raise_ends(&fixture, 1, raised);
    }
}

/// What the owner is doing when the speed lands.
#[derive(Clone, Copy, Debug)]
enum Doing {
    Charging,
    Bursting,
    Lowering,
    Raising,
}

impl Doing {
    /// The command of `tick`, for an action begun on [`START`].
    fn command(self, tick: u32) -> sim::SimCommand {
        let begins = tick == START;
        let lane = ActivationLane::Secondary;
        match self {
            Self::Charging if (START..RELEASE).contains(&tick) => {
                let mut command = held(lane, begins);
                command.activation.initiation = begins.then(|| token(tick, lane));
                command
            }
            Self::Charging if tick == RELEASE => {
                let mut command = neutral();
                command.activation.release = Some(ActivationRelease {
                    token: token(START, lane),
                    release_tick: tick,
                });
                command
            }
            Self::Bursting if begins => {
                let mut command = held(lane, true);
                command.activation.initiation = Some(token(tick, lane));
                command
            }
            Self::Lowering | Self::Raising if begins => selecting(1),
            _ => neutral(),
        }
    }

    fn is(self, state: WieldableState) -> bool {
        let phase = state.activation_cursor().map(|cursor| cursor.phase);
        match self {
            Self::Charging => phase == Some(ActivationPhase::Charging),
            Self::Bursting => phase.is_some_and(|phase| phase != ActivationPhase::Charging),
            Self::Lowering => state == WieldableState::Lowering,
            Self::Raising => state == WieldableState::Raising,
        }
    }

    fn setup(self) -> (sim::EquipDurations, Option<DescriptorEdit>) {
        match self {
            Self::Charging => (equip(0, 0), Some(charged_secondaries)),
            Self::Bursting => (equip(0, 0), None),
            Self::Lowering => (equip(600, 200), None),
            Self::Raising => (equip(0, 600), None),
        }
    }
}

const START: u32 = 100;
const RELEASE: u32 = START + 30;

fn charged_secondaries(descriptors: &mut [EntityTypeDescriptor]) {
    for weapon in descriptors.iter_mut().filter_map(|d| d.weapon.as_mut()) {
        weapon.secondary = descriptor(false, true, 1, "press").secondary;
    }
}

/// Every weapon instance one peer's pawn holds and all of each one's state.
type Hands = (Inventory, Vec<(EntityId, WeaponComponent)>);

fn hands(registry: &Rc<RefCell<EntityRegistry>>, pawn: EntityId) -> Hands {
    let registry = registry.borrow();
    let inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
    let weapons = inventory
        .wieldables
        .into_iter()
        .flatten()
        .map(|id| {
            let weapon = registry.get_component::<WeaponComponent>(id).unwrap();
            (id, weapon.clone())
        })
        .collect();
    (inventory, weapons)
}

/// Both peers' hands after every tick, the client's tuning generation, every
/// shot both peers fired, and the first tick the host admits a start of the
/// weapon in slot 1 on.
#[derive(PartialEq)]
struct Trace {
    host_ready: Option<u32>,
    ticks: Vec<(Hands, Hands, u64)>,
    predicted: Vec<(u32, ShotId)>,
    authorized: Vec<(u32, ShotId)>,
}

/// Run `doing` with the owner's speed tripled before `change`. Also returns
/// whether each peer was still at it when its speed changed.
fn trace(doing: Doing, change: Option<u32>) -> (Trace, bool, bool) {
    // No jitter or loss: an extra message must not shift another's delivery.
    let link = LinkConfig {
        delay: 75,
        ..LinkConfig::perfect()
    };
    let (timing, edit) = doing.setup();
    let join = SpeedJoin {
        edit,
        ..Default::default()
    };
    let mut fixture = Fixture::with_switch_stat_join([timing; 4], link, join);
    let mut ticks = Vec::new();
    let (mut host_mid, mut client_mid) = (false, false);
    for tick in 90..START + 100 {
        if change == Some(tick) {
            fixture.set_switch_stat(2.0);
        }
        let speeds = (fixture.host_switch_speed(), fixture.client_switch_speed());
        fixture.step(tick, doing.command(tick));
        let host = hands(&fixture.host, fixture.host_actors.pawn);
        let client = hands(&fixture.local, fixture.local_actors.pawn);
        let at_it = |hands: &Hands| hands.1.iter().any(|(_, weapon)| doing.is(weapon.state));
        let host_at_it = match doing {
            // The host holds a remote player's raise as a gate, not on the weapon.
            Doing::Raising => fixture
                .resolved_commands
                .last()
                .is_some_and(|(_, resolved)| fixture.host_refuses_start(1, resolved.client_tick)),
            _ => at_it(&host),
        };
        host_mid |= fixture.host_switch_speed() != speeds.0 && host_at_it;
        client_mid |= fixture.client_switch_speed() != speeds.1 && at_it(&client);
        let netcode::NetEndpoint::Client {
            tuning_generation, ..
        } = &fixture.receive.as_ref().unwrap().endpoint
        else {
            unreachable!("the receive endpoint is a client")
        };
        ticks.push((host, client, *tuning_generation));
    }
    let landed = if change.is_some() { 3.0 } else { 1.0 };
    assert_eq!(fixture.client_switch_speed(), landed);
    let trace = Trace {
        host_ready: (START..START + 100).find(|tick| !fixture.host_refuses_start(1, *tick)),
        ticks,
        predicted: fixture
            .snapshots
            .iter()
            .zip(&fixture.snapshot_ticks)
            .map(|(shot, tick)| (*tick, shot.activation.shot_id))
            .collect(),
        authorized: fixture
            .authorized
            .iter()
            .map(|shot| (shot.fire_tick, shot.shot_id))
            .collect(),
    };
    (trace, host_mid, client_mid)
}

/// Land the changed speed on every tick of `doing`, and find both peers where
/// they are without it on every tick.
fn assert_speed_only_payload_cancels_nothing(doing: Doing, shots: usize) {
    let (quiet, _, _) = trace(doing, None);
    assert_eq!(quiet.predicted.len(), shots, "{doing:?}");
    assert_eq!(quiet.authorized.len(), shots, "{doing:?}");
    let (mut host_mid, mut client_mid) = (0, 0);
    // The first write whose payload lands after the press tick's frame:
    // one that beat the press would rightly time it.
    for change in START - 5..START + 20 {
        let (changed, on_host, on_client) = trace(doing, Some(change));
        for (tick, (changed, quiet)) in changed.ticks.iter().zip(&quiet.ticks).enumerate() {
            let tick = 90 + tick;
            assert!(changed == quiet, "{doing:?} written {change}, tick {tick}");
        }
        assert!(changed == quiet, "{doing:?} written {change}: shots");
        host_mid += u32::from(on_host);
        client_mid += u32::from(on_client);
    }
    assert!(host_mid >= 5, "{doing:?}: {host_mid} host changes landed");
    assert!(client_mid >= 5, "{doing:?}: {client_mid} payloads landed");
}

#[test]
fn speed_only_payload_cancels_and_rebuilds_nothing_mid_charge() {
    assert_speed_only_payload_cancels_nothing(Doing::Charging, 1);
}

#[test]
fn speed_only_payload_cancels_and_rebuilds_nothing_mid_burst() {
    assert_speed_only_payload_cancels_nothing(Doing::Bursting, 3);
}

#[test]
fn speed_only_payload_cancels_and_rebuilds_nothing_mid_lower() {
    assert_speed_only_payload_cancels_nothing(Doing::Lowering, 0);
}

#[test]
fn speed_only_payload_cancels_and_rebuilds_nothing_mid_raise() {
    assert_speed_only_payload_cancels_nothing(Doing::Raising, 0);
}
