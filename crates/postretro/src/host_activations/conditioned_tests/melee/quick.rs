// A joined client's quick melee: what its presses begin on both peers, over
// whatever the weapon in hand is doing.

use super::*;
use postretro_entities::components::wieldable_state::WieldableState;

mod client_cuts;
mod gates;
mod over_the_hand;
mod per_gun;
mod put_away;
mod stalled;
mod tapped;
mod vaulted;
mod with_the_hand;

const START: u32 = 1000;
/// The knife is live for 12 ticks and recovers 24 ticks after each start.
const LIVE: u32 = 12;
const RECOVERY: u32 = 24;
/// The press buffer: 150 ms.
const BUFFER: u32 = 9;
const KNIFE_DAMAGE: f32 = 20.0;
/// Ticks before the client hears that the host reloads.
const HEARD_AFTER: usize = 20;

const PRIMARY: ActivationLane = ActivationLane::Primary;
const QUICK: ActivationLane = ActivationLane::Quick;

fn knife_json() -> Value {
    let stab = |name: &str| {
        json!({
            "kind": "strike", "name": name, "arc": 100, "swingMs": 200,
            "window": { "startMs": 50, "endMs": 100 },
        })
    };
    json!({
        "damage": KNIFE_DAMAGE, "range": 2.0, "resolution": "melee",
        "primary": { "trigger": "press", "recoveryMs": 390, "steps": [stab("stab")] },
        "modes": [
            { "name": "point" },
            { "name": "edge", "primary": {
                "trigger": "press", "recoveryMs": 390, "steps": [stab("slice")],
            } },
        ],
    })
}

fn weapon(authored: Value) -> WeaponDescriptor {
    let mut weapon: WeaponDescriptor = serde_json::from_value(authored).expect("a weapon parses");
    postretro_foundation::AttackModeNumbers::default().stamp(&mut weapon);
    weapon.validate().expect("a weapon validates")
}

/// A gun that recovers 60 ticks after each shot and reloads in 60.
fn rifle_with(edit: impl FnOnce(&mut Value)) -> WeaponDescriptor {
    let mut rifle = json!({
        "damage": 5, "range": 20, "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 990, "steps": [{ "kind": "shot" }] },
        "ammo": {
            "resource": { "kind": "resource", "name": "rounds" },
            "magazine": 10, "reserve": 50, "reloadMs": 1000,
        },
        "lowerMs": 0, "raiseMs": 0,
    });
    edit(&mut rifle);
    weapon(rifle)
}

fn rifle() -> WeaponDescriptor {
    rifle_with(|_| {})
}

/// What the player holds down on one tick, and the slot they pick on it.
#[derive(Clone, Copy, Default)]
struct Hands {
    primary: bool,
    alt: bool,
    quick: bool,
    reload: bool,
    select: Option<usize>,
}

const OPEN: Hands = Hands {
    primary: false,
    alt: false,
    quick: false,
    reload: false,
    select: None,
};
const FIRE: Hands = Hands {
    primary: true,
    ..OPEN
};
const STAB: Hands = Hands {
    quick: true,
    ..OPEN
};
const RELOAD: Hands = Hands {
    reload: true,
    ..OPEN
};

/// A client with a knife for quick melee, joined over a conditioned link. Ticks
/// count from [`START`].
struct Joined {
    fixture: Fixture,
    /// The host's knife.
    knife: EntityId,
    tick: u32,
    was: Hands,
    /// Whether the host reloaded, on each tick the client has yet to hear of.
    unheard: std::collections::VecDeque<bool>,
}

impl Joined {
    fn holding(link: LinkConfig, hand: WeaponDescriptor) -> Self {
        Self::carrying(link, hand, None)
    }

    /// `hand` in hand and `second` in the slot after it.
    fn carrying(
        link: LinkConfig,
        hand: WeaponDescriptor,
        second: Option<WeaponDescriptor>,
    ) -> Self {
        Self::armed(link, hand, second, knife_json())
    }

    /// [`Self::carrying`], with `knife` for quick melee.
    fn armed(
        link: LinkConfig,
        hand: WeaponDescriptor,
        second: Option<WeaponDescriptor>,
        knife: Value,
    ) -> Self {
        let mut fixture = Fixture::new(link, hand);
        fixture.mirror_rejection_despawn = true;
        if let Some(second) = second {
            fixture.equip_second(&second);
        }
        let knife = fixture.equip(&weapon(knife), "knife", |inventory, weapon| {
            inventory.own_quick_melee = Some(weapon);
        });
        let pawn = fixture.host_actors.pawn;
        {
            use postretro_entities::components::grant::{GrantOutcome, grant_resource};
            let mut registry = fixture.host.borrow_mut();
            let reserve = postretro_entities::AmmoReserve::new();
            registry.set_component(pawn, reserve).unwrap();
            let granted = grant_resource(&mut registry, pawn, "rounds", 50.0);
            assert_eq!(granted, GrantOutcome::Applied);
        }
        fixture.stand_target(at(0.0, 1.5), Vec3::splat(0.1));
        fixture.idle(START - 60, 60);
        Self {
            fixture,
            knife,
            tick: 0,
            was: OPEN,
            unheard: [false; HEARD_AFTER].into(),
        }
    }

    /// The command `hands` make, with the release a charge's let-go sends.
    fn command(&mut self, hands: Hands) -> sim::SimCommand {
        let button = |now: bool, was: bool| weapon::FireButtonState {
            pressed: now && !was,
            active: now,
        };
        let mut command = neutral();
        command.fire_button = button(hands.primary, self.was.primary);
        command.secondary_button = button(hands.alt, self.was.alt);
        command.quick_button = button(hands.quick, self.was.quick);
        command.reload = hands.reload;
        command.select_slot = hands.select;
        if self.was.primary && !hands.primary {
            let local = self.fixture.local.borrow();
            let live = crate::client_weapon::local_live_execution(&local);
            command.activation.release =
                live.filter(|(_, token)| token.lane == PRIMARY)
                    .map(|(_, token)| ActivationRelease {
                        token,
                        release_tick: START + self.tick,
                    });
        }
        self.was = hands;
        command
    }

    fn step(&mut self, hands: Hands) {
        let command = self.command(hands);
        self.fixture.step(START + self.tick, command);
        self.hear_of_reloads();
        self.tick += 1;
    }

    /// Run up to tick `end`.
    fn play(&mut self, end: u32, hands: impl Fn(u32) -> Hands) {
        while self.tick < end {
            self.step(hands(self.tick));
        }
    }

    /// Leave the pawn without quick melee on both peers.
    fn take_knife(&mut self) {
        let fixture = &self.fixture;
        for (registry, pawn) in [
            (&fixture.host, fixture.host_actors.pawn),
            (&fixture.local, fixture.local_actors.pawn),
        ] {
            let mut registry = registry.borrow_mut();
            let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
            inventory.own_quick_melee = None;
            registry.set_component(pawn, inventory).unwrap();
        }
    }

    /// Let the link drain with nothing pressed.
    fn settle(&mut self) {
        self.play(self.tick + 120, |_| OPEN);
    }

    fn hear_of_reloads(&mut self) {
        let reloading = self.host_hand().state == WieldableState::Reloading;
        self.unheard.push_back(reloading);
        let heard = self.unheard.pop_front().unwrap();
        let projection = &mut self.fixture.projection;
        projection.reload_active = Some(weapon::SlotSample {
            slot: 0,
            value: heard,
        });
        projection.reload_progress = Some(weapon::SlotSample {
            slot: 0,
            value: 0.5,
        });
    }

    fn host_weapon(&self, weapon: EntityId) -> WeaponComponent {
        let registry = self.fixture.host.borrow();
        registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone()
    }

    fn host_hand(&self) -> WeaponComponent {
        self.host_weapon(self.fixture.host_actors.weapon)
    }

    fn client_hand(&self) -> WeaponComponent {
        let registry = self.fixture.local.borrow();
        let (_, weapon) = crate::local_active_wieldable(&registry).unwrap();
        registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone()
    }

    /// Every start the client sent.
    fn sent(&self) -> Vec<(u32, ActivationLane)> {
        self.fixture
            .sent
            .iter()
            .filter_map(|command| command.activation.initiation)
            .map(|start| {
                let lane = ActivationLane::from_tag(start.lane).unwrap();
                (start.start_tick - START, lane)
            })
            .collect()
    }

    /// The first shot of every start the host fired.
    fn fired(&self) -> impl Iterator<Item = &AuthorizedShot> {
        let shots = self.fixture.authorized.iter();
        shots.filter(|shot| shot.shot_id.ordinal == 0)
    }

    /// Every start the host accepted and fired.
    #[track_caller]
    fn admitted(&self) -> Vec<(u32, ActivationLane)> {
        self.fired()
            .map(|shot| {
                let start = shot.shot_id.activation().token;
                assert_eq!(self.fixture.accepted(start), 1, "{start:?}");
                (start.start_tick - START, start.lane)
            })
            .collect()
    }

    /// Both peers ran exactly `starts`, each on the host as its own client tick
    /// resolved, and the host refused none.
    #[track_caller]
    fn assert_both_ran(&mut self, starts: &[(u32, ActivationLane)]) {
        self.settle();
        assert_eq!(self.sent(), starts, "the client's");
        assert_eq!(self.admitted(), starts, "the host's");
        for shot in self.fired() {
            let start = shot.shot_id.start_tick;
            if let Some(resolved) = resolved_on(&self.fixture, start) {
                assert_eq!(shot.fire_tick, resolved, "{start} begins on its own tick");
            }
        }
        assert_eq!(self.fixture.lane_refusals, []);
    }

    /// Send `start` in a command its own client never predicted.
    fn forge(&mut self, start: ActivationToken) {
        let mut command = neutral();
        self.fixture.predict(START + self.tick, &mut command);
        command.activation.initiation = Some(start);
        self.fixture.send_input(START + self.tick, &command);
        self.fixture.host_tick();
        self.tick += 1;
    }

    /// The host swung nothing for the forged `start`, and said so.
    #[track_caller]
    fn assert_refused(&mut self, start: ActivationToken) {
        self.settle();
        assert_eq!(self.fixture.accepted(start), 0, "{start:?}");
        assert!(super::super::rejected(&self.fixture, start), "{start:?}");
        assert!(
            self.admitted()
                .iter()
                .all(|&(tick, lane)| (START + tick, lane) != (start.start_tick, start.lane))
        );
    }
}

fn quick(tick: u32) -> ActivationToken {
    token(START + tick, QUICK)
}

fn taps(presses: &[u32]) -> impl Fn(u32) -> Hands + '_ {
    |tick| Hands {
        quick: presses.contains(&tick),
        ..OPEN
    }
}
