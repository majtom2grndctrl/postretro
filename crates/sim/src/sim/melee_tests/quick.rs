// A host player's quick melee through whole authoritative ticks, over whatever
// the hand holds and is doing.

use super::*;
use crate::scripting::builtins::release_wieldable_for_test;

mod gates;
mod over_the_hand;
mod per_gun;
mod put_away;
mod slot;
mod with_the_hand;

/// The knife is live for 12 ticks, sweeps on ticks 3 to 6 of its swing and
/// recovers 24 ticks after each start.
const LIVE: u32 = 12;
const KNIFE_WINDOW: std::ops::RangeInclusive<u32> = 3..=6;
const KNIFE_RECOVERY: u32 = 24;

pub(super) const QUICK: Hands = Hands {
    quick: true,
    ..OPEN
};

fn stab(name: &str) -> Value {
    json!({
        "kind": "strike", "name": name, "arc": 100, "swingMs": 200,
        "window": { "startMs": 50, "endMs": 100 },
    })
}

fn knife() -> Value {
    json!({
        "damage": 20, "range": 2, "resolution": "melee",
        "primary": { "trigger": "press", "recoveryMs": 390, "steps": [stab("stab")] },
    })
}

/// A gun that recovers 6 ticks after each shot and reloads in 30, from a
/// magazine with room in it once it has fired.
pub(super) fn rifle() -> Value {
    json!({
        "damage": 5, "range": 20, "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] },
        "ammo": {
            "resource": { "kind": "resource", "name": "rounds" },
            "magazine": 10, "reserve": 50, "reloadMs": 500,
        },
        "lowerMs": 0, "raiseMs": 0,
    })
}

fn rifle_with(edit: impl FnOnce(&mut Value)) -> Value {
    let mut rifle = rifle();
    edit(&mut rifle);
    rifle
}

/// The rifle firing on hold.
fn automatic() -> Value {
    rifle_with(|rifle| rifle["primary"]["trigger"] = json!("hold"))
}

/// The rifle holding a charge of 10 ticks at least before its shot.
fn charged(interrupts: Value) -> Value {
    rifle_with(|rifle| {
        rifle["primary"]["charge"] =
            json!({ "minMs": 150, "fullMs": 1000, "interruptedBy": interrupts });
    })
}

/// Taps quick melee on each of `presses`.
fn quick_taps(presses: &[u32]) -> impl Fn(u32) -> Hands + '_ {
    |tick| Hands {
        quick: presses.contains(&tick),
        ..OPEN
    }
}

impl Host {
    /// `hand` in hand and the knife for quick melee.
    fn holding(hand: Value) -> Self {
        Self::armed(hand, Some(knife()), None)
    }

    /// The knife for quick melee and nothing in any slot.
    fn empty_handed() -> Self {
        let host = Self::holding(rifle());
        {
            let mut registry = host.ctx.registry.borrow_mut();
            for slot in [BLADE, GUN] {
                release_wieldable_for_test(&mut registry, host.pawn, slot).unwrap();
            }
        }
        host
    }

    fn quick_weapon(&self) -> WeaponComponent {
        let registry = self.ctx.registry.borrow();
        registry
            .get_component::<WeaponComponent>(self.quick.expect("the player has a quick weapon"))
            .unwrap()
            .clone()
    }

    pub(super) fn note_quick_start(&mut self) {
        if self.quick.is_none() {
            return;
        }
        let weapon = self.quick_weapon();
        if let Some(cursor) = weapon.state.activation_cursor()
            && cursor.token.start_tick == self.tick
        {
            assert_eq!(cursor.token.lane, ActivationLane::Quick);
            let index = cursor.strike.expect("a quick start runs a strike").index;
            let program = weapon
                .activation_programs
                .lane(cursor.mode, cursor.token.lane)
                .unwrap();
            let name = program.strikes[usize::from(index)].name.to_string();
            self.quick_starts.push((self.tick, name));
        }
    }

    /// The ticks of the quick starts so far.
    pub(super) fn quick_started(&self) -> Vec<u32> {
        self.quick_starts.iter().map(|(tick, _)| *tick).collect()
    }

    /// Run through tick `last` and list the ticks the weapon in hand fired on.
    fn shots(&mut self, last: u32, hands: impl Fn(u32) -> Hands) -> Vec<u32> {
        let mut shots = Vec::new();
        while self.tick <= last {
            let fired = self.weapon(BLADE).shells_fired;
            let tick = self.tick;
            self.step(hands(tick));
            if self.weapon(BLADE).shells_fired != fired {
                shots.push(tick);
            }
        }
        shots
    }
}
