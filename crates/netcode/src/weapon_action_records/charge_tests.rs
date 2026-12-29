// Which charge the host records of a pawn, for how long, and from which tick.
// See: context/lib/networking.md §Combat authority

use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::HandQuickMelee;
use postretro_entities::components::weapon::ShownSwing;
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationRelease, HealthDescriptor, LiveStrike,
    TICK_DURATION, WeaponDescriptor, fists_weapon,
};
use postretro_model::elapsed_over_ticks_ms;
use postretro_sim::weapon::execution::{ActivationCommand, advance_weapon_activation};
use postretro_sim::weapon::held_charge::held_charge;
use serde_json::json;

use super::strike_tests::{HAND, Host, QUICK, TICK_MS, strike};
use super::*;

const LANES: [ActivationLane; 2] = [ActivationLane::Primary, ActivationLane::Quick];

/// 160 ms fills on the tenth tick, 166.7 ms in.
const FULL_MS: f32 = 160.0;
const FULL_TICKS: u32 = 10;

/// A pawn whose weapons both charge their strike, in the second of their two modes.
struct Charger {
    host: Host,
    /// The weapon that charges.
    weapon: usize,
    /// The tick of the pawn's next command, on a clock of its own.
    command: u32,
}

impl Charger {
    fn new(weapon: usize) -> Self {
        Self::filling_in(weapon, FULL_MS)
    }

    fn filling_in(weapon: usize, full_ms: f32) -> Self {
        let mut fists = serde_json::to_value(fists_weapon()).unwrap();
        fists["primary"]["charge"] = json!({ "minMs": 0, "fullMs": full_ms });
        fists["modes"] = json!([{ "name": "high" }, { "name": "low" }]);
        let fists: WeaponDescriptor = serde_json::from_value(fists).unwrap();
        let mut host = Host::new();
        for each in [HAND, QUICK] {
            host.edit(each, |weapon| {
                *weapon = WeaponComponent::from_descriptor(&fists);
                weapon.applied_mode = Some(1);
            });
        }
        Self {
            host,
            weapon,
            command: 7,
        }
    }

    fn of_a_client(mut self) -> Self {
        self.host.clients.set(self.host.pawn, 3);
        self
    }

    /// One host tick, on which the pawn runs `commands` commands, the first of them
    /// with `input`. Returns the pawn's record.
    fn tick_by(&mut self, commands: u32, mut input: ActivationInput) -> Option<WireWeaponAction> {
        for _ in 0..commands {
            let command = ActivationCommand {
                tick: self.command,
                pawn: 1,
                real_command: true,
                input: std::mem::take(&mut input),
                controller_starts: false,
                primary: Default::default(),
                secondary: Default::default(),
                quick: Default::default(),
            };
            self.host.edit(self.weapon, |weapon| {
                advance_weapon_activation(weapon, command, TICK_MS, false, true);
            });
            self.command += 1;
        }
        self.host.record()
    }

    fn hold(&mut self) -> Option<WireWeaponAction> {
        self.tick_by(1, ActivationInput::default())
    }

    /// Press the trigger. Returns the charge's token and the pawn's record.
    fn press(&mut self) -> (ActivationToken, Option<WireWeaponAction>) {
        let token = ActivationToken {
            start_tick: self.command,
            lane: LANES[self.weapon],
        };
        let input = ActivationInput {
            initiation: Some(token),
            ..Default::default()
        };
        (token, self.tick_by(1, input))
    }

    fn release(&mut self, token: ActivationToken) -> Option<WireWeaponAction> {
        let release_tick = self.command;
        let input = ActivationInput {
            release: Some(ActivationRelease {
                token,
                release_tick,
            }),
            ..Default::default()
        };
        self.tick_by(1, input)
    }

    /// The record of a charge that begins on the last tick run.
    fn charge_from_now(&self) -> Option<WireWeaponAction> {
        Some(WireWeaponAction {
            kind: WireWeaponActionKind::Charge(WireCharge {
                lane: LANES[self.weapon] as u8,
                mode: 2,
            }),
            start_tick: self.host.stamp(),
            duration_ms: 166,
        })
    }
}

#[test]
fn a_charge_is_recorded_from_its_first_tick_until_it_is_let_go() {
    for weapon in [HAND, QUICK] {
        let mut charger = Charger::new(weapon);
        assert_eq!(charger.hold(), None);
        let (token, first) = charger.press();
        let charge = charger.charge_from_now();
        assert_eq!(first, charge);
        for tick in 1..=3 * FULL_TICKS {
            assert_eq!(charger.hold(), charge, "tick {tick}");
        }
        let swing = charger.release(token).expect("the blow it held back");
        assert!(matches!(swing.kind, WireWeaponActionKind::Strike(_)));
        assert_eq!(swing.start_tick, charger.host.stamp());
    }
}

// The host's copy of the weapon counts the client's commands, which starve and then
// come at once.
#[test]
fn a_clients_charge_keeps_its_start_as_its_commands_slip() {
    for weapon in [HAND, QUICK] {
        let mut charger = Charger::new(weapon).of_a_client();
        let (token, first) = charger.press();
        let charge = charger.charge_from_now();
        assert_eq!(first, charge);
        for commands in [0, 0, 3, 1, 0, 2, 20, 0] {
            let record = charger.tick_by(commands, ActivationInput::default());
            assert_eq!(record, charge, "{commands} commands");
        }
        let swing = charger.release(token).expect("the blow it held back");
        assert!(matches!(swing.kind, WireWeaponActionKind::Strike(_)));
    }
}

#[test]
fn a_charge_that_something_cuts_is_recorded_no_longer() {
    type Cut = fn(&mut Charger, ActivationToken) -> Option<WireWeaponAction>;
    let cuts: [(&str, Cut); 3] = [
        ("its owner cancels it", |charger, token| {
            let cancel = Some(token);
            charger.tick_by(
                1,
                ActivationInput {
                    cancel,
                    ..Default::default()
                },
            )
        }),
        ("the pawn switches away", |charger, _| {
            let pawn = charger.host.pawn;
            let registry = &mut charger.host.registry;
            let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
            inventory.switch_target = Some(1);
            registry.set_component(pawn, inventory).unwrap();
            charger.hold()
        }),
        ("the pawn dies", |charger, _| {
            let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
                max: 100.0,
                ..Default::default()
            });
            health.current = 0.0;
            let pawn = charger.host.pawn;
            charger.host.registry.set_component(pawn, health).unwrap();
            charger.hold()
        }),
    ];
    for (name, cut) in cuts {
        let mut charger = Charger::new(HAND);
        let (token, charge) = charger.press();
        assert_eq!(charger.hold(), charge, "{name}");
        assert_eq!(cut(&mut charger, token), None, "{name}");
    }
}

// The weapon in hand names what quick melee swings, and one came into an empty hand.
#[test]
fn a_quick_charge_is_recorded_on_as_a_pickup_fills_the_hand() {
    let mut charger = Charger::new(QUICK);
    let fill = |charger: &mut Charger, hand: Option<EntityId>| {
        let pawn = charger.host.pawn;
        let registry = &mut charger.host.registry;
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.wieldables[0] = hand;
        inventory.hand_quick_melee[0] = HandQuickMelee::Off;
        registry.set_component(pawn, inventory).unwrap();
    };
    fill(&mut charger, None);
    let (_, charge) = charger.press();
    assert_eq!(charge, charger.charge_from_now());
    let rifle = charger.host.weapons[HAND];
    fill(&mut charger, Some(rifle));
    assert_eq!(charger.hold(), charge);
}

#[test]
fn a_charge_right_after_its_like_is_recorded_from_its_own_first_tick() {
    let mut charger = Charger::new(HAND);
    charger.press();
    charger.hold();
    // Cut and pressed again between two records.
    charger.host.edit(HAND, |weapon| {
        weapon.cancel_activation();
    });
    let (_, second) = charger.press();
    let charge = charger.charge_from_now();
    assert_eq!(second, charge);
    assert_eq!(charger.hold(), charge);
}

#[test]
fn a_charges_time_is_up_on_the_tick_the_host_has_it_full() {
    for full_ms in [1.0, 16.0, 33.4, 100.0, FULL_MS, 1000.0, 1234.5] {
        let mut charger = Charger::filling_in(HAND, full_ms);
        let charge = charger.press().1.expect("the pawn charges");
        loop {
            let ticks = f64::from(charger.host.stamp() - charge.start_tick);
            let drawn_ms = elapsed_over_ticks_ms(ticks, TICK_DURATION.as_secs_f32());
            let weapon = charger.host.weapons[HAND];
            let weapon = charger.host.registry.get_component(weapon).unwrap();
            let full = held_charge(weapon).expect("still held").1 >= 1.0;
            let up = drawn_ms >= f64::from(charge.duration_ms);
            assert_eq!(up, full, "{full_ms} ms, {ticks} ticks in");
            if full {
                break;
            }
            charger.hold();
        }
    }
}

#[test]
fn a_reload_and_a_change_of_weapon_are_recorded_over_a_charge() {
    for (state, kind) in [
        (WieldableState::Reloading, WireWeaponActionKind::Reload),
        (WieldableState::Lowering, WireWeaponActionKind::PutAway),
        (WieldableState::Raising, WireWeaponActionKind::Draw),
    ] {
        let mut charger = Charger::new(QUICK);
        charger.press();
        charger.host.edit(HAND, |weapon| {
            weapon.state = state;
            weapon.state_total_ms = 500;
            weapon.state_remaining_ms = 483;
        });
        assert_eq!(charger.hold().expect("the pawn acts").kind, kind);
    }
}

// A swing outlasts its strike, so its pawn may charge the next blow under it.
#[test]
fn a_charge_under_a_running_swing_is_recorded_once_that_ends_from_its_own_start() {
    let mut charger = Charger::new(QUICK);
    charger.host.edit(HAND, |weapon| {
        let token = ActivationToken {
            start_tick: 7,
            lane: ActivationLane::Primary,
        };
        // Two ticks long.
        let strike = strike(33);
        let live = LiveStrike {
            index: 0,
            speed_thousandths: 1000,
            ticks: strike.timing.ticks(1000, 60, false),
            base_tick: token.start_tick,
            combo_start: token.start_tick,
        };
        let clock = weapon.activation_clock;
        weapon.swing = Some(ShownSwing::new(token, None, &strike, live, clock));
    });
    let swings = |record: Option<WireWeaponAction>| {
        matches!(record.unwrap().kind, WireWeaponActionKind::Strike(_))
    };
    assert!(swings(charger.press().1));
    let charge = charger.charge_from_now();
    assert!(swings(charger.hold()));
    assert_eq!(charger.hold(), charge);
}
