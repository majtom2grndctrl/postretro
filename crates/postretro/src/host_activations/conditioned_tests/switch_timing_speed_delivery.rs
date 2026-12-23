// What a switch speed's delivery puts on the wire, who receives it, and what
// its landing leaves alone.
// See: context/lib/networking.md §What gates, and what replicates instead
use super::fixture::OBSERVER;
use super::speed_fixture::{
    CLIENT_OWN_SPEED, DescriptorEdit, HANDS, LOADER, POINTS, SEAT, SpeedJoin, TEAMMATE, equip,
    set_seat_skill,
};
use super::*;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityTypeDescriptor, SlotTable, SlotValue};
use postretro_foundation::ActivationPhase;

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

/// The tuning bytes a client received, each checked to name no slot, no
/// authored block and no reload speed, and to hold none of `secrets`.
fn assert_tuning_names_no_source(tunings: &[Vec<u8>], secrets: &[f32]) {
    assert!(!tunings.is_empty());
    for bytes in tunings {
        for name in ["skills", "quickHands", "weaponSpeed", "weapon_reload_speed"] {
            assert!(!contains(bytes, name.as_bytes()), "{name} was sent");
        }
        let mut sent = Vec::new();
        numbers(&serde_json::from_slice(bytes).unwrap(), &mut sent);
        for secret in secrets {
            assert!(!sent.contains(secret), "{secret} was sent");
        }
    }
}

/// The datagrams a client was sent, searched for text: a slot name, or a
/// number in a JSON payload. Snapshots pack their numbers across bytes, so
/// [`a_stat_changes_no_byte_sent_to_a_client_it_does_not_reach`] covers those.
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
    let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], mandated_link());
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
        assert_eq!(last["weapon_switch_speed"].as_f64().unwrap() as f32, own);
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

/// Every datagram each client is sent over 60 ticks that begin by writing the
/// owner's two stats, in order.
fn downlinks(hands: f32, loader: f32) -> [Vec<Vec<u8>>; 2] {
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
        tap.iter()
            .filter(|(to, _)| *to == client)
            .map(|(_, packet)| packet.clone())
            .collect()
    })
}

/// Whether some run that writes no stat sends client `to` exactly `sent`.
/// Hash order moves two small values in each snapshot, so equal runs come in a
/// few variants. One that carried a speed would match none of them.
fn matches_a_quiet_run(sent: &[Vec<u8>], to: usize) -> bool {
    (0..64).any(|_| downlinks(0.0, 0.0)[to] == sent)
}

#[test]
fn a_stat_changes_no_byte_sent_to_a_client_it_does_not_reach() {
    let (owner, teammate) = (0, 1);
    // A reload speed reaches neither client.
    let reloads = downlinks(0.0, OWNER_LOADER);
    assert!(reloads.iter().all(|sent| !sent.is_empty()));
    assert!(matches_a_quiet_run(&reloads[owner], owner));
    assert!(matches_a_quiet_run(&reloads[teammate], teammate));
    // A switch speed reaches its owner, in one more message, and not the
    // teammate.
    let switches = downlinks(OWNER_HANDS, 0.0);
    let bytes = |sent: &[Vec<u8>]| sent.iter().map(Vec::len).sum::<usize>();
    assert!(bytes(&switches[owner]) > bytes(&reloads[owner]));
    assert!(matches_a_quiet_run(&switches[teammate], teammate));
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
        })
    );
    assert_no_speed_component(&fixture.local.borrow());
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
    let switch = super::latched::press_until_ready(&mut fixture, 0, 200);
    assert_eq!((switch.repoint, switch.raised), (235, 247));
}

#[test]
fn speed_change_leaves_weapon_rows_byte_equal() {
    let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], LinkConfig::perfect());
    let mut next = 90;
    let before = String::from_utf8(fixture.last_received_tuning()).unwrap();
    let field = "\"weapon_switch_speed\":1.0,";
    assert_eq!(before.matches(field).count(), 1);
    for (stat, changed) in [
        (0.25, "\"weapon_switch_speed\":1.25,"),
        (9.0, "\"weapon_switch_speed\":10.0,"),
    ] {
        next = fixture.settle_switch_stat(stat, next);
        let after = String::from_utf8(fixture.last_received_tuning()).unwrap();
        assert_eq!(after, before.replace(field, changed), "nothing else moved");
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

/// Whether the host still gates a start stamped `tick` of the weapon in slot 1.
/// It holds a remote player's raise as this gate, not on the weapon.
fn host_refuses(fixture: &Fixture, tick: u32) -> bool {
    let inventory = hands(&fixture.host, fixture.host_actors.pawn).0;
    let weapon = inventory.wieldables[1].unwrap();
    fixture.queues.switch_start_refused(CLIENT, weapon, tick)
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
            Doing::Raising => fixture
                .resolved_commands
                .last()
                .is_some_and(|(_, resolved)| host_refuses(&fixture, resolved.client_tick)),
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
        host_ready: (START..START + 100).find(|tick| !host_refuses(&fixture, *tick)),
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
