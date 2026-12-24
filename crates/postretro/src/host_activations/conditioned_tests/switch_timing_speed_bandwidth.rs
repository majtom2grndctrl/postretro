// What a moving switch speed costs on the wire: Control bytes to the owner
// while its evaluated speed changes every host tick, against no change and one
// change. It bounds nothing and only prints. Run it on purpose, alone:
//   cargo test -p postretro-engine --bin postretro-engine -- --ignored --nocapture --test-threads=1 switch_speed_control_bandwidth
// See: context/lib/networking.md §What gates, and what replicates instead · §Channel model
use super::speed_fixture::{SpeedJoin, equip};
use super::*;
use postretro_foundation::TICK_DURATION;
use postretro_net::harness::{RenetDatagram, parse_renet_datagram};
use postretro_net::transport::Channel;
use receive_alternate::host_environment;

/// Slot 1's selector rifle carries four attack modes; slot 2 fires a rocket.
const FOUR_WEAPONS: &[&str] = &[
    "reference_rifle",
    "selector_rifle",
    "reference_rocket",
    "reference_shotgun",
];
/// Every weapon the dev player carries.
const DEV_LOADOUT: &[&str] = &[
    "reference_shotgun",
    "reference_pistol",
    "reference_rifle",
    "reference_plasma_bolt",
    "reference_rocket",
    "incendiary_rifle",
    "selector_rifle",
];

/// Long enough for every resend a slow link owes to reach a steady rate.
const SETTLE_TICKS: u32 = 60;
const SAMPLED_TICKS: u32 = 600;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stat {
    Still,
    MovesOnce,
    MovesEveryTick,
}

/// A stat no two neighbouring ticks share, printing as many digits as an
/// expression's result does.
fn moving_stat(tick: u32) -> f32 {
    (tick as f32 * 0.618_034).fract()
}

/// The Control datagrams a client was sent. Bytes are whole renet datagrams,
/// headers included; netcode, UDP and IP framing is not in them.
#[derive(Default)]
struct ControlTally {
    datagrams: usize,
    bytes: usize,
    /// Tuning resends first put on the link inside the window.
    messages: BTreeSet<u64>,
    /// Slices and small messages, each counted once however often it was sent.
    distinct: BTreeSet<(u64, u64)>,
    repeats: usize,
    /// Every channel's bytes, for scale.
    downlink_bytes: usize,
}

impl ControlTally {
    /// Tally the window `tap`. `before` is what was sent ahead of it, so an
    /// earlier message's repeat inside the window is not taken for a new one.
    fn of(before: &[(u64, Vec<u8>)], tap: &[(u64, Vec<u8>)]) -> Self {
        let mut tally = Self::default();
        tally.add(before);
        let earlier = std::mem::take(&mut tally.messages);
        tally = Self {
            distinct: tally.distinct,
            ..Default::default()
        };
        tally.add(tap);
        tally.messages.retain(|id| !earlier.contains(id));
        tally
    }

    fn add(&mut self, tap: &[(u64, Vec<u8>)]) {
        for (_, packet) in tap.iter().filter(|(client, _)| *client == CLIENT) {
            self.downlink_bytes += packet.len();
            let parts = match parse_renet_datagram(packet).expect("a renet datagram") {
                RenetDatagram::Reliable { channel, messages } => {
                    let ids = messages.into_iter().map(|(id, _)| (id, 0)).collect();
                    (channel, ids)
                }
                RenetDatagram::Slice {
                    channel,
                    message_id,
                    slice_index,
                    ..
                } => (channel, vec![(message_id, slice_index)]),
                RenetDatagram::Unreliable { .. } | RenetDatagram::Ack => continue,
            };
            if parts.0 != u8::from(Channel::Control) {
                continue;
            }
            self.datagrams += 1;
            self.bytes += packet.len();
            for (id, slice) in parts.1 {
                self.messages.insert(id);
                if !self.distinct.insert((id, slice)) {
                    self.repeats += 1;
                }
            }
        }
    }
}

fn received(fixture: &Fixture) -> &[Vec<u8>] {
    &fixture.receive.as_ref().unwrap().received_tuning
}

/// The pawn's payload under `environment`, sized as it is sent.
fn payload_bytes(
    fixture: &Fixture,
    placement: Option<&WeaponPlacementDescriptor>,
    environment: &postretro_combat_model::EnvironmentTuning,
) -> usize {
    let (names, revision) = fixture.host_life_state_table();
    let payload = netcode::tuning_payload_for_pawn(
        &fixture.host.borrow(),
        fixture.host_actors.pawn,
        &fixture.descriptors,
        placement,
        environment,
        &names,
        revision,
    );
    serde_json::to_vec(&payload).unwrap().len()
}

/// What the dev mod's own manifest adds to every pawn's payload.
fn dev_level_tuning() -> (
    Option<WeaponPlacementDescriptor>,
    postretro_combat_model::EnvironmentTuning,
) {
    use crate::startup::lifecycle::tests::{script_ctx, test_app};

    let mut app = test_app();
    let ctx = script_ctx(&app);
    let mut primitives = postretro_scripting_core::primitives_registry::PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let manifest = crate::coop_fixture_tests::initialize_dev_mod(&mut app, &primitives);
    ctx.data_registry.borrow_mut().fluids = manifest.fluids;
    (
        manifest.default_weapon_placement,
        netcode::host_environment_tuning(&ctx),
    )
}

fn print_payload(fixture: &Fixture, loadout: &[&str]) {
    let carried: Vec<WeaponComponent> = hands_of(fixture);
    assert_eq!(carried.len(), loadout.len());
    let modes = carried.iter().map(|weapon| weapon.attack_modes.len()).max();
    assert_eq!(modes, Some(4), "one weapon has attack modes");
    let projectiles = carried.iter().filter(|weapon| weapon.projectile.is_some());
    let projectiles = projectiles.count();
    assert!(projectiles >= 1);

    let sent = received(fixture).last().unwrap();
    assert_eq!(
        payload_bytes(fixture, None, &host_environment()),
        sent.len(),
        "the payload measured is the payload sent"
    );
    let message = wire::encode(&wire::ServerControlMessage::Tuning(sent.clone())).len();
    // The fixture's level has no fluids, statuses or default placement; a
    // level of the dev mod has the mod's.
    let (placement, environment) = dev_level_tuning();
    let dev = payload_bytes(fixture, placement.as_ref(), &environment);
    eprintln!(
        "[SpeedBandwidth] {} weapons ({projectiles} projectile): payload {} B, Control message {message} B; \
         with the dev mod's fluids, {} statuses and default placement: payload {dev} B",
        carried.len(),
        sent.len(),
        environment.status_names.len(),
    );
}

fn hands_of(fixture: &Fixture) -> Vec<WeaponComponent> {
    let registry = fixture.host.borrow();
    registry
        .get_component::<Inventory>(fixture.host_actors.pawn)
        .unwrap()
        .wieldables
        .into_iter()
        .flatten()
        .map(|id| registry.get_component::<WeaponComponent>(id).unwrap())
        .cloned()
        .collect()
}

/// Sample `SAMPLED_TICKS` host ticks, each one frame send, and print the row.
fn measure(label: &str, link: LinkConfig, loadout: &'static [&'static str], stat: Stat) {
    let join = SpeedJoin {
        loadout,
        ..Default::default()
    };
    let mut fixture = Fixture::with_switch_stat_join([equip(600, 200); 4], link, join);
    if stat == Stat::Still && link.delay == 0 {
        print_payload(&fixture, loadout);
    }
    let start = 90 + SETTLE_TICKS;
    fixture.downlink_tap = Some(Vec::new());
    let mut before_window = Vec::new();
    let mut speeds_changed = 0;
    let mut received_before = 0;
    for tick in 90..start + SAMPLED_TICKS {
        if tick == start {
            before_window = fixture.downlink_tap.replace(Vec::new()).unwrap();
            received_before = received(&fixture).len();
        }
        match stat {
            Stat::Still => {}
            Stat::MovesOnce if tick == start => fixture.set_switch_stat(moving_stat(tick)),
            Stat::MovesOnce => {}
            Stat::MovesEveryTick => fixture.set_switch_stat(moving_stat(tick)),
        }
        let before = fixture.host_switch_speed();
        fixture.step(tick, neutral());
        if tick >= start && fixture.host_switch_speed() != before {
            speeds_changed += 1;
        }
    }
    let tap = fixture.downlink_tap.take().unwrap();
    let sampled_receipts = received(&fixture).len() - received_before;
    let expected = match stat {
        Stat::Still => 0,
        Stat::MovesOnce => 1,
        Stat::MovesEveryTick => SAMPLED_TICKS,
    };
    assert_eq!(speeds_changed, expected, "host speed changes in the window");
    // Four resends a second carry a speed that keeps moving.
    let expected = match stat {
        Stat::MovesEveryTick => SAMPLED_TICKS / 15,
        _ => expected,
    };
    // The link drains to the speed last evaluated: nothing was shed.
    fixture.idle(start + SAMPLED_TICKS, 120);
    assert_eq!(fixture.client_switch_speed(), fixture.host_switch_speed());

    let tally = ControlTally::of(&before_window, &tap);
    assert_eq!(
        tally.messages.len() as u32,
        expected,
        "resends in the window"
    );
    let seconds = TICK_DURATION.as_secs_f64() * f64::from(SAMPLED_TICKS);
    eprintln!(
        "[SpeedBandwidth] {} weapons | {label} | {stat:?}: {} messages ({:.1}/s, {sampled_receipts} received), \
         {} Control datagrams ({} repeated), {} B, {:.0} B/s, {:.0} B a message; whole downlink {:.0} B/s",
        loadout.len(),
        tally.messages.len(),
        tally.messages.len() as f64 / seconds,
        tally.datagrams,
        tally.repeats,
        tally.bytes,
        tally.bytes as f64 / seconds,
        tally.bytes as f64 / tally.messages.len().max(1) as f64,
        tally.downlink_bytes as f64 / seconds,
    );
}

#[test]
#[ignore = "measurement: run with --ignored --nocapture --test-threads=1"]
fn switch_speed_control_bandwidth() {
    let slow = LinkConfig {
        delay: 75,
        ..LinkConfig::perfect()
    };
    for loadout in [FOUR_WEAPONS, DEV_LOADOUT] {
        for (label, link) in [
            ("perfect link", LinkConfig::perfect()),
            ("75 ms each way", slow),
            ("45-105 ms each way, 5% loss", mandated_link()),
        ] {
            for stat in [Stat::Still, Stat::MovesOnce, Stat::MovesEveryTick] {
                measure(label, link, loadout, stat);
            }
        }
    }
}
