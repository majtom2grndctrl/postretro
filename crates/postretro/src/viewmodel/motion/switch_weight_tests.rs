// Tests: the switch weight over the sim's own equip timers.

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityRegistry, Transform};
use postretro_foundation::WeaponDescriptor;
use serde_json::json;

use super::*;
use crate::sim;
use crate::viewmodel::motion::signals::weapon_in_hand;

const TICK_60: f32 = 1.0 / 60.0;
const EPS: f32 = 1.0e-5;

/// A pawn holding two weapons, their equip timers stepped by the sim.
struct Hand {
    registry: EntityRegistry,
    pawn: EntityId,
    weapons: [EntityId; 2],
    tick_dt: f32,
}

impl Hand {
    fn new(lower_ms: u32, raise_ms: u32, tick_dt: f32) -> Self {
        let descriptor: WeaponDescriptor = serde_json::from_value(json!({
            "damage": 10, "range": 100, "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] },
            "lowerMs": lower_ms, "raiseMs": raise_ms,
        }))
        .unwrap();
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapons = [(); 2].map(|()| {
            let weapon = registry.spawn(Transform::default());
            registry
                .set_component(weapon, WeaponComponent::from_descriptor(&descriptor))
                .unwrap();
            weapon
        });
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapons[0]);
        inventory.wieldables[1] = Some(weapons[1]);
        registry.set_component(pawn, inventory).unwrap();
        Self {
            registry,
            pawn,
            weapons,
            tick_dt,
        }
    }

    fn edit<T>(&mut self, slot: usize, edit: impl FnOnce(&mut WeaponComponent) -> T) -> T {
        let weapon = self.weapons[slot];
        let mut component = self
            .registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        let result = edit(&mut component);
        self.registry.set_component(weapon, component).unwrap();
        result
    }

    /// Begin a lower on the weapon in slot 0; the select tick also steps it.
    /// Returns true if it expired.
    fn select(&mut self) -> bool {
        self.edit(0, sim::begin_wieldable_lower);
        self.tick()
    }

    fn tick(&mut self) -> bool {
        let tick_dt = self.tick_dt;
        self.edit(0, |weapon| sim::advance_wieldable_switch(weapon, tick_dt))
    }

    fn refuse(&mut self) {
        self.edit(0, sim::cancel_wieldable_switch);
    }

    /// The end of a lower: the incoming weapon is in hand and begins its raise.
    fn repoint(&mut self) {
        self.edit(0, sim::finish_wieldable_lower);
        self.edit(1, sim::begin_wieldable_raise);
        self.put_in_hand(1);
    }

    fn put_in_hand(&mut self, slot: usize) {
        let mut inventory = self
            .registry
            .get_component::<Inventory>(self.pawn)
            .unwrap()
            .clone();
        inventory.active_slot = slot;
        self.registry.set_component(self.pawn, inventory).unwrap();
    }

    fn progress(&self, alpha: f32) -> Option<f32> {
        weapon_in_hand(&self.registry, self.pawn)?
            .equip?
            .presented_progress(self.tick_dt, alpha)
    }

    fn frame(&self, weight: &mut SwitchWeight, alpha: f32, frame_dt: f32) -> f32 {
        weight.advance(
            weapon_in_hand(&self.registry, self.pawn),
            FrameClock {
                tick_dt: self.tick_dt,
                alpha,
                frame_dt,
            },
        )
    }
}

/// Lower for `ticks` whole ticks and return the weight presented at the last.
fn lowered_for(hand: &mut Hand, weight: &mut SwitchWeight, ticks: usize) -> f32 {
    let mut presented = 0.0;
    for tick in 0..ticks {
        if tick == 0 {
            hand.select();
        } else {
            hand.tick();
        }
        presented = hand.frame(weight, 1.0, hand.tick_dt);
    }
    presented
}

#[test]
fn lower_weight_rises_without_a_backward_or_large_step_at_any_tick_rate() {
    for tick_hz in [30.0_f32, 60.0, 240.0] {
        for lower_ms in [101, 137, 150, 233] {
            let label = format!("{tick_hz} Hz, lowerMs={lower_ms}");
            let mut hand = Hand::new(lower_ms, 200, 1.0 / tick_hz);
            let mut weight = SwitchWeight::default();
            let frame_dt = hand.tick_dt / 2.0;
            assert_eq!(hand.frame(&mut weight, 1.0, frame_dt), 0.0);
            let tick_share = hand.tick_dt * 1000.0 / lower_ms as f32;

            let (mut last_weight, mut last_progress) = (0.0, 0.0);
            let mut expired = hand.select();
            while !expired {
                // Alpha 1 of one tick and alpha 0 of the next are one instant.
                let tick_start = hand.progress(0.0).unwrap();
                assert!((tick_start - last_progress).abs() < EPS, "{label}");
                for alpha in [0.0, 0.5, 1.0] {
                    let progress = hand.progress(alpha).unwrap();
                    assert!(progress >= last_progress - EPS, "{label}: {progress}");
                    let presented = hand.frame(&mut weight, alpha, frame_dt);
                    assert!(presented >= last_weight, "{label}: {presented}");
                    // A smoothstep's steepest slope is 1.5.
                    let bound = 1.5 * tick_share / 2.0 + EPS;
                    assert!(presented - last_weight <= bound, "{label}: {presented}");
                    (last_weight, last_progress) = (presented, progress);
                }
                expired = hand.tick();
            }

            // The lower's expiring tick is never drawn on the outgoing weapon.
            assert!(last_progress >= 1.0 - tick_share - EPS, "{label}");
            hand.repoint();
            assert_eq!(hand.frame(&mut weight, 0.0, frame_dt), 1.0, "{label}");
        }
    }
}

#[test]
fn lower_weight_holds_on_a_zero_length_frame() {
    let mut hand = Hand::new(150, 200, TICK_60);
    let mut weight = SwitchWeight::default();
    let presented = lowered_for(&mut hand, &mut weight, 4);
    assert!(presented > 0.0);
    hand.tick();
    assert_eq!(hand.frame(&mut weight, 1.0, 0.0), presented);
    assert!(hand.frame(&mut weight, 1.0, TICK_60) > presented);
}

#[test]
fn lower_runs_over_the_duration_it_began_with() {
    let mut hand = Hand::new(150, 200, TICK_60);
    let mut refreshed = Hand::new(150, 200, TICK_60);
    let mut weights = [SwitchWeight::default(); 2];
    lowered_for(&mut hand, &mut weights[0], 3);
    lowered_for(&mut refreshed, &mut weights[1], 3);
    refreshed.edit(0, |weapon| weapon.lower_ms = 900);
    for _ in 0..4 {
        hand.tick();
        refreshed.tick();
        assert_eq!(
            hand.frame(&mut weights[0], 0.5, TICK_60),
            refreshed.frame(&mut weights[1], 0.5, TICK_60)
        );
    }
}

#[test]
fn ended_lower_releases_the_presented_weight_over_a_tenth_of_a_second() {
    const FRAMES: u32 = 24;
    let frame_dt = MIN_RELEASE_S / FRAMES as f32;
    // A refusal leaves the same weapon in hand; a drop puts another there.
    for dropped in [false, true] {
        let mut hand = Hand::new(150, 900, TICK_60);
        let mut weight = SwitchWeight::default();
        let from = lowered_for(&mut hand, &mut weight, 5);
        assert!(from > 0.3 && from < 1.0);
        hand.refuse();
        if dropped {
            hand.put_in_hand(1);
        }
        let mut last = from;
        for frame in 1..=FRAMES {
            let presented = hand.frame(&mut weight, 0.5, frame_dt);
            assert!(presented <= last, "dropped={dropped}: only falls");
            assert!(
                last - presented <= from * 1.5 / FRAMES as f32 + EPS,
                "dropped={dropped}: no step on frame {frame}"
            );
            assert_eq!(presented > EPS, frame < FRAMES, "dropped={dropped}");
            last = presented;
        }
    }
}

#[test]
fn lower_starts_from_the_presented_weight() {
    // Whether a frame saw the refusal, or the refusal and the press landed
    // between two frames, with the new lower as far along as the old one or not.
    for (release_frames, ticks) in [(2, 5), (0, 5), (0, 1)] {
        let label = format!("release_frames={release_frames}, ticks={ticks}");
        let mut hand = Hand::new(150, 200, TICK_60);
        let mut weight = SwitchWeight::default();
        let mut last = lowered_for(&mut hand, &mut weight, ticks);
        hand.refuse();
        for _ in 0..release_frames {
            last = hand.frame(&mut weight, 0.5, 0.02);
        }
        assert!(last > 0.0, "{label}");
        let from = last;

        let mut expired = hand.select();
        while !expired {
            for alpha in [0.0, 0.5, 1.0] {
                let presented = hand.frame(&mut weight, alpha, TICK_60 / 2.0);
                assert!(presented >= last, "{label}: {presented} after {last}");
                assert!(presented - last <= 0.1, "{label}: no step");
                last = presented;
            }
            expired = hand.tick();
        }
        assert!(last > from && last <= 1.0, "{label}");
    }
}

#[test]
fn zero_length_lower_starts_the_incoming_weapon_fully_lowered() {
    let mut hand = Hand::new(0, 200, TICK_60);
    let mut weight = SwitchWeight::default();
    assert_eq!(hand.frame(&mut weight, 1.0, TICK_60), 0.0);
    assert!(hand.select(), "it expires in the select tick");
    hand.repoint();
    assert_eq!(hand.frame(&mut weight, 0.0, TICK_60), 1.0);
}

#[test]
fn switch_weight_rests_with_no_weapon_in_hand() {
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform::default());
    assert_eq!(weapon_in_hand(&registry, pawn), None);
    let clock = FrameClock {
        tick_dt: TICK_60,
        alpha: 0.5,
        frame_dt: TICK_60,
    };
    assert_eq!(SwitchWeight::default().advance(None, clock), 0.0);
}
