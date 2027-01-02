// Attack-mode selection on the local weapon path: resolution order, inert
// presses, held selectors, life-state gating, the switch hold and its cue,
// and the dev selector rifle as content/dev ships it.
// See: context/lib/entity_model.md §Components (Attack modes)
use super::commands::run_local_weapon_command_with_content;
use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::weapon::execution::ActivationCommand;
use crate::weapon::mode_selection::{AttackModeSelectorInput, resolve_attack_mode_selection};
use crate::weapon::{FireButtonState, WeaponFireCommand};
use glam::Vec3;
use postretro_collision::EnvironmentView;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{ActivationInput, ActivationLane, ActivationToken, WeaponDescriptor};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

const DT: f32 = 1.0 / 60.0;

fn action(trigger: &str, recovery: f32, count: usize) -> Value {
    let mut steps = Vec::new();
    for ordinal in 0..count {
        if ordinal > 0 {
            steps.push(json!({"kind":"wait","durationMs":32.0}));
        }
        steps.push(json!({"kind":"shot"}));
    }
    json!({"trigger":trigger,"recoveryMs":recovery,"steps":steps})
}

/// A hitscan weapon that switches instantly unless `descriptor` says otherwise.
fn weapon(mut descriptor: Value) -> WeaponComponent {
    let base = json!({"damage":10.0,"range":100.0,"resolution":"hitscan","primary":action("press", 100.0, 1),"lowerMs":0,"raiseMs":0});
    let object = descriptor.as_object_mut().unwrap();
    for (key, value) in base.as_object().unwrap() {
        object.entry(key.clone()).or_insert(value.clone());
    }
    let descriptor: WeaponDescriptor = serde_json::from_value(descriptor).unwrap();
    WeaponComponent::from_descriptor_with_canonical(&descriptor.validate().unwrap(), Some("rifle"))
}

/// semi, burst, auto; alt-fire cycles.
fn selector_rifle() -> WeaponComponent {
    weapon(json!({
        "secondaryRoute": {"route":"cycle"},
        "modes": [
            {"name":"semi"},
            {"name":"burst","primary":action("press", 400.0, 3)},
            {"name":"auto","primary":action("hold", 100.0, 1)},
        ],
    }))
}

/// semi cycles on alt-fire into beam, whose alt-fire is a hold activation.
fn beam_rifle() -> WeaponComponent {
    weapon(json!({
        "secondaryRoute": {"route":"cycle"},
        "modes": [
            {"name":"semi"},
            {"name":"beam","secondary":action("hold", 100.0, 1)},
        ],
    }))
}

#[derive(Clone, Copy, Default)]
struct Input {
    primary: (bool, bool),
    secondary: (bool, bool),
    selector: AttackModeSelectorInput,
    fire_blocked: bool,
    select_slot: Option<usize>,
    reload: bool,
}

fn press(lane: ActivationLane) -> Input {
    let mut input = Input::default();
    match lane {
        ActivationLane::Primary => input.primary = (true, true),
        ActivationLane::Secondary => input.secondary = (true, true),
        ActivationLane::Quick => unreachable!("no quick melee here"),
    }
    input
}

fn hold(lane: ActivationLane) -> Input {
    let mut input = Input::default();
    match lane {
        ActivationLane::Primary => input.primary = (false, true),
        ActivationLane::Secondary => input.secondary = (false, true),
        ActivationLane::Quick => unreachable!("no quick melee here"),
    }
    input
}

fn next() -> Input {
    Input {
        selector: AttackModeSelectorInput {
            next: 1,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn index(index: u8) -> Input {
    Input {
        selector: AttackModeSelectorInput {
            index: Some(index),
            ..Default::default()
        },
        ..Default::default()
    }
}

impl std::ops::Add for Input {
    type Output = Input;
    fn add(self, other: Input) -> Input {
        let or = |a: (bool, bool), b: (bool, bool)| (a.0 || b.0, a.1 || b.1);
        Input {
            primary: or(self.primary, other.primary),
            secondary: or(self.secondary, other.secondary),
            selector: AttackModeSelectorInput {
                index: other.selector.index.or(self.selector.index),
                next: self.selector.next + other.selector.next,
                previous: self.selector.previous + other.selector.previous,
            },
            fire_blocked: self.fire_blocked || other.fire_blocked,
            select_slot: other.select_slot.or(self.select_slot),
            reload: self.reload || other.reload,
        }
    }
}

struct Rig {
    registry: Rc<RefCell<EntityRegistry>>,
    pawn: EntityId,
    weapons: Vec<EntityId>,
    tick: u32,
    /// The projectiles the last step launched.
    launched: Vec<EntityId>,
}

impl Rig {
    fn new(components: Vec<WeaponComponent>) -> Self {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let mut inventory = Inventory::default();
        let mut weapons = Vec::new();
        for (slot, component) in components.into_iter().enumerate() {
            let weapon = registry.spawn(Transform::default());
            registry.set_component(weapon, component).unwrap();
            inventory.wieldables[slot] = Some(weapon);
            weapons.push(weapon);
        }
        registry.set_component(pawn, inventory).unwrap();
        Self {
            registry: Rc::new(RefCell::new(registry)),
            pawn,
            weapons,
            tick: 0,
            launched: Vec::new(),
        }
    }

    fn one(component: WeaponComponent) -> Self {
        Self::new(vec![component])
    }

    fn weapon(&self, slot: usize) -> WeaponComponent {
        self.registry
            .borrow()
            .get_component::<WeaponComponent>(self.weapons[slot])
            .unwrap()
            .clone()
    }

    fn edit(&self, slot: usize, edit: impl FnOnce(&mut WeaponComponent)) {
        let mut component = self.weapon(slot);
        edit(&mut component);
        self.registry
            .borrow_mut()
            .set_component(self.weapons[slot], component)
            .unwrap();
    }

    fn mode(&self, slot: usize) -> Option<u8> {
        self.weapon(slot).applied_mode
    }

    fn set_life(&self, fire: bool, switch_weapon: bool) {
        let mut movement = crate::sim::tests::trigger_movement();
        movement.life_state = 0;
        movement.life_fire = fire;
        movement.life_switch_weapon = switch_weapon;
        self.registry
            .borrow_mut()
            .set_component(self.pawn, movement)
            .unwrap();
    }

    /// One fixed tick; returns its weapon event addresses.
    fn step(&mut self, input: Input) -> Vec<&'static str> {
        let tick = self.tick;
        self.tick += 1;
        let button = |(pressed, active): (bool, bool)| FireButtonState { pressed, active };
        let lane = if input.secondary.0 {
            Some(ActivationLane::Secondary)
        } else if input.primary.0 {
            Some(ActivationLane::Primary)
        } else {
            None
        };
        let world = CollisionWorld::default();
        let result = run_local_weapon_command_with_content(
            &self.registry,
            Some(self.pawn),
            false,
            &[],
            None,
            input.select_slot,
            &WeaponFireCommand {
                button: button(input.primary),
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
                can_fire: true,
            },
            input.reload,
            &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
            EnvironmentView::level_only(0.0),
            &HitZoneStore::new(),
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            0.0,
            DT,
            &mut |_| {},
            Some(input.selector),
            Some(ActivationCommand {
                quick: Default::default(),
                tick,
                pawn: 0,
                real_command: true,
                input: ActivationInput {
                    initiation: lane.map(|lane| ActivationToken {
                        start_tick: tick,
                        lane,
                    }),
                    ..Default::default()
                },
                controller_starts: true,
                primary: button(input.primary),
                secondary: button(input.secondary),
            }),
            input.fire_blocked,
        );
        self.launched = result.projectile_spawns.clone();
        result
            .weapon_events
            .iter()
            .map(|event| event.address)
            .collect()
    }

    /// Steps `input` until a tick fires, returning that tick.
    fn first_fire(&mut self, input: Input, limit: u32) -> Option<u32> {
        for _ in 0..limit {
            let tick = self.tick;
            if self.step(input).contains(&"activate") {
                return Some(tick);
            }
        }
        None
    }
}

fn fired(events: &[&str]) -> bool {
    events.contains(&"activate")
}

fn cued(events: &[&str]) -> usize {
    events
        .iter()
        .filter(|address| **address == crate::weapon::MODE_SELECT_ADDRESS)
        .count()
}

#[test]
fn mode_cycle_wraps_both_ways() {
    let mut rifle = selector_rifle();
    let selector = |next, previous| AttackModeSelectorInput {
        index: None,
        next,
        previous,
    };
    assert_eq!(
        resolve_attack_mode_selection(&rifle, selector(1, 0), false),
        Some(1)
    );
    assert_eq!(
        resolve_attack_mode_selection(&rifle, selector(0, 1), false),
        Some(2)
    );
    assert_eq!(
        resolve_attack_mode_selection(&rifle, selector(0, 0), true),
        Some(1)
    );
    rifle.apply_attack_mode(2);
    assert_eq!(
        resolve_attack_mode_selection(&rifle, selector(1, 0), false),
        Some(0)
    );
    assert_eq!(
        resolve_attack_mode_selection(&rifle, selector(0, 1), false),
        Some(1)
    );
    assert_eq!(
        resolve_attack_mode_selection(&rifle, selector(0, 0), true),
        Some(0)
    );

    // Through the weapon stage: next and alt-fire wrap forward, previous back.
    let mut rig = Rig::one(selector_rifle());
    let previous = Input {
        selector: AttackModeSelectorInput {
            previous: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    for (input, mode) in [
        (previous, 2),
        (Input::default(), 2),
        (next(), 0),
        (press(ActivationLane::Secondary), 1),
        (Input::default(), 1),
        (press(ActivationLane::Secondary), 2),
        (Input::default(), 2),
        (press(ActivationLane::Secondary), 0),
    ] {
        let events = rig.step(input);
        assert_eq!(rig.mode(0), Some(mode));
        assert!(!fired(&events));
    }
}

#[test]
fn index_selection_ignores_missing_index() {
    let mut rig = Rig::one(selector_rifle());
    let events = rig.step(index(2));
    assert_eq!(rig.mode(0), Some(2));
    assert_eq!(cued(&events), 1);
    // A fourth index the rifle lacks does nothing at all.
    let events = rig.step(index(3));
    assert_eq!(rig.mode(0), Some(2));
    assert_eq!(cued(&events), 0);
    assert!(rig.weapon(0).mode_switch_hold_until.is_none());
}

/// Fresh-primary ticks whose selector changes nothing still fire, with no cue.
#[test]
fn inert_selector_press_leaves_the_fresh_shot() {
    let one_mode = || {
        weapon(json!({
            "secondaryRoute": {"route":"cycle"},
            "modes": [{"name":"only"}],
        }))
    };
    let select_semi = || {
        weapon(json!({
            "secondaryRoute": {"route":"select","mode":"semi"},
            "modes": [{"name":"semi"}, {"name":"burst"}],
        }))
    };
    let previous = Input {
        selector: AttackModeSelectorInput {
            previous: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let cases: [(&str, WeaponComponent, Input); 7] = [
        ("current index", selector_rifle(), index(0)),
        ("missing index", selector_rifle(), index(7)),
        ("no modes", weapon(json!({})), next()),
        ("next on one mode", one_mode(), next()),
        ("previous on one mode", one_mode(), previous),
        (
            "alt-fire cycle on one mode",
            one_mode(),
            press(ActivationLane::Secondary),
        ),
        (
            "alt-fire select of the applied mode",
            select_semi(),
            press(ActivationLane::Secondary),
        ),
    ];
    for (case, component, selector) in cases {
        let mut rig = Rig::one(component);
        let before = rig.mode(0);
        let events = rig.step(selector + press(ActivationLane::Primary));
        assert!(fired(&events), "{case}: the fresh shot fires");
        assert_eq!(cued(&events), 0, "{case}: no cue");
        assert_eq!(rig.mode(0), before, "{case}");
        assert!(rig.weapon(0).mode_switch_hold_until.is_none(), "{case}");
    }
}

#[test]
fn selection_consumes_the_ticks_fresh_shot() {
    let mut rig = Rig::one(selector_rifle());
    let events = rig.step(next() + press(ActivationLane::Primary));
    assert_eq!(rig.mode(0), Some(1));
    assert_eq!(cued(&events), 1);
    assert!(!fired(&events), "the press selects once and fires nothing");
    // Held on, a press mode waits for a fresh press.
    assert!(!fired(&rig.step(hold(ActivationLane::Primary))));
    assert!(fired(&rig.step(press(ActivationLane::Primary))));
}

#[test]
fn held_selector_stays_inert_after_selecting() {
    let mut rig = Rig::one(beam_rifle());
    let events = rig.step(press(ActivationLane::Secondary));
    assert_eq!(rig.mode(0), Some(1), "alt-fire cycles into beam");
    assert!(!fired(&events));
    for _ in 0..5 {
        assert!(!fired(&rig.step(hold(ActivationLane::Secondary))));
    }
    assert!(!fired(&rig.step(Input::default())));
    assert!(fired(&rig.step(press(ActivationLane::Secondary))));
}

#[test]
fn selection_needs_a_fire_capable_life_state() {
    // A life state refusing Fire consumes the selection unapplied, with no cue.
    let mut rig = Rig::one(selector_rifle());
    rig.set_life(false, true);
    let events = rig.step(next());
    assert_eq!(rig.mode(0), Some(0));
    assert_eq!(cued(&events), 0);
    // Alt-fire's route acts the same.
    let events = rig.step(press(ActivationLane::Secondary));
    assert_eq!((rig.mode(0), cued(&events)), (Some(0), 0));
    // The press is not queued: once the state permits Fire nothing applies late.
    rig.set_life(true, true);
    assert_eq!(cued(&rig.step(Input::default())), 0);
    assert_eq!(rig.mode(0), Some(0));

    // Fire without switching applies.
    let mut rig = Rig::one(selector_rifle());
    rig.set_life(true, false);
    assert_eq!(cued(&rig.step(next())), 1);
    assert_eq!(rig.mode(0), Some(1));

    // A fire-blocking vault does not stop it.
    let mut rig = Rig::one(selector_rifle());
    let events = rig.step(Input {
        fire_blocked: true,
        ..next()
    });
    assert_eq!((rig.mode(0), cued(&events)), (Some(1), 1));
}

#[test]
fn vault_replay_never_repeats_a_selection() {
    let mut rig = Rig::one(beam_rifle());
    let vaulting = |input: Input| Input {
        fire_blocked: true,
        ..input
    };
    let events = rig.step(vaulting(press(ActivationLane::Secondary)));
    assert_eq!((rig.mode(0), cued(&events)), (Some(1), 1));
    for _ in 0..3 {
        let events = rig.step(vaulting(hold(ActivationLane::Secondary)));
        assert_eq!((fired(&events), cued(&events)), (false, 0));
    }
    // The gate opens with alt-fire still held: nothing selects or starts.
    for _ in 0..5 {
        let events = rig.step(hold(ActivationLane::Secondary));
        assert_eq!((fired(&events), cued(&events)), (false, 0));
        assert_eq!(rig.mode(0), Some(1));
    }
    rig.step(Input::default());
    assert!(fired(&rig.step(press(ActivationLane::Secondary))));
}

#[test]
fn held_selector_stays_inert_across_a_switch() {
    let hold_secondary = weapon(json!({"secondary": action("hold", 100.0, 1)}));
    let mut rig = Rig::new(vec![beam_rifle(), hold_secondary]);
    rig.step(press(ActivationLane::Secondary));
    assert_eq!(rig.mode(0), Some(1));
    // A zero-time switch repoints while alt-fire stays held.
    let events = rig.step(Input {
        select_slot: Some(1),
        ..hold(ActivationLane::Secondary)
    });
    assert!(!fired(&events));
    assert_eq!(
        rig.registry
            .borrow()
            .get_component::<Inventory>(rig.pawn)
            .unwrap()
            .active_slot,
        1
    );
    for _ in 0..5 {
        assert!(!fired(&rig.step(hold(ActivationLane::Secondary))));
    }
    rig.step(Input::default());
    assert!(fired(&rig.step(press(ActivationLane::Secondary))));
}

#[test]
fn one_tick_selector_inputs_resolve_to_one_mode() {
    let combined = |index: Option<u8>, next: u8, previous: u8| Input {
        selector: AttackModeSelectorInput {
            index,
            next,
            previous,
        },
        ..Default::default()
    };
    // (inputs, resulting mode, cue count) from semi on a 250 ms selector.
    let cases: [(&str, Input, u8, usize); 6] = [
        ("next and previous", combined(None, 1, 1), 0, 0),
        ("two next", combined(None, 2, 0), 2, 1),
        ("index then cycle", combined(Some(1), 1, 0), 2, 1),
        (
            "index then previous back to start",
            combined(Some(1), 0, 1),
            0,
            0,
        ),
        (
            "alt-fire's route after a command",
            combined(None, 1, 0) + press(ActivationLane::Secondary),
            2,
            1,
        ),
        ("none", Input::default(), 0, 0),
    ];
    for (case, input, mode, cues) in cases {
        let mut component = selector_rifle();
        component.mode_switch_ms = 250;
        let mut rig = Rig::one(component);
        let events = rig.step(input);
        assert_eq!(rig.mode(0), Some(mode), "{case}");
        assert_eq!(cued(&events), cues, "{case}");
        assert_eq!(
            rig.weapon(0).mode_switch_hold_until.is_some(),
            cues == 1,
            "{case}: one hold exactly when the mode changed"
        );
    }
}

/// Alt-fire's route is read in the mode the tick's earlier inputs reached, not
/// the mode the tick began in.
#[test]
fn alt_fire_route_reads_the_mode_the_commands_reached() {
    // From beam, whose alt-fire is a hold activation, next reaches semi, whose
    // route cycles back to beam: the tick ends where it began.
    let mut beam = beam_rifle();
    beam.mode_switch_ms = 250;
    assert!(beam.apply_attack_mode(1));
    assert_eq!(
        resolve_attack_mode_selection(&beam, next().selector, true),
        None
    );
    let mut rig = Rig::one(beam);
    let events = rig.step(next() + press(ActivationLane::Secondary));
    assert_eq!(rig.mode(0), Some(1), "semi's route cycles back to beam");
    assert_eq!(cued(&events), 0, "an inert selection plays no cue");
    assert!(rig.weapon(0).mode_switch_hold_until.is_none());
    assert!(
        fired(&events),
        "an inert selection leaves beam's alt-fire to start"
    );

    // From semi, next reaches beam, which has no route: alt-fire selects
    // nothing further and the change consumes it.
    let mut rig = Rig::one(beam_rifle());
    let events = rig.step(next() + press(ActivationLane::Secondary));
    assert_eq!(rig.mode(0), Some(1));
    assert_eq!(cued(&events), 1);
    assert!(!fired(&events), "the change consumes alt-fire");
}

#[test]
fn selection_applies_in_every_weapon_state() {
    let cursor_state = |charging: bool| {
        let mut rig = Rig::one(weapon(json!({
            "modes": [
                {"name":"charged","primary":{"trigger":"press","recoveryMs":100.0,"charge":{"minMs":0.0,"fullMs":500.0},"steps":[{"kind":"shot"}]}},
                {"name":"burst","primary":action("press", 400.0, 3)},
                {"name":"other"},
            ],
            "defaultMode": if charging { "charged" } else { "burst" },
        })));
        rig.step(press(ActivationLane::Primary));
        assert!(rig.weapon(0).state.activation_cursor().is_some());
        rig
    };
    let mut cases: Vec<(&str, Rig)> = vec![
        ("charging", cursor_state(true)),
        ("executing", cursor_state(false)),
    ];
    let mut recovering = Rig::one(selector_rifle());
    recovering.step(press(ActivationLane::Primary));
    assert!(recovering.weapon(0).cooldown_remaining_ms > 0.0);
    cases.push(("recovering", recovering));
    for (name, state) in [
        ("reloading", WieldableState::Reloading),
        ("raising", WieldableState::Raising),
        ("lowering", WieldableState::Lowering),
    ] {
        let rig = Rig::one(selector_rifle());
        rig.edit(0, |weapon| {
            weapon.state = state;
            weapon.state_remaining_ms = 10_000;
            weapon.state_total_ms = 10_000;
        });
        cases.push((name, rig));
    }
    cases.push(("idle", Rig::one(selector_rifle())));
    let depleted = Rig::one(weapon(json!({
        "modes": [{"name":"a"}, {"name":"b"}, {"name":"c"}],
        "ammo": {"resource":{"kind":"resource","name":"bullets"},"magazine":1,"costPerShot":1,"reserve":0,"reloadMs":500},
    })));
    depleted.edit(0, |weapon| weapon.magazine = 0);
    cases.push(("depleted", depleted));
    let overheated = Rig::one(weapon(json!({
        "modes": [{"name":"a"}, {"name":"b"}, {"name":"c"}],
        "heat": {"perShot":60.0,"overheatAt":100.0,"coolPerSecond":1.0,"coolDelayMs":100.0},
    })));
    overheated.edit(0, |weapon| {
        if let Some(heat) = weapon.heat.as_mut() {
            heat.heat = 100.0;
            heat.overheated = true;
        }
    });
    cases.push(("overheated", overheated));

    for (name, mut rig) in cases {
        let before = rig.weapon(0);
        let start = before.applied_mode.unwrap();
        let events = rig.step(next());
        let after = rig.weapon(0);
        let expected = (start + 1) % 3;
        assert_eq!(after.applied_mode, Some(expected), "{name}");
        assert_eq!(cued(&events), 1, "{name}");
        // Work in flight keeps its capture; resources stay as they were.
        assert_eq!(
            after.state.activation_cursor().map(|cursor| cursor.mode),
            before.state.activation_cursor().map(|cursor| cursor.mode),
            "{name}"
        );
        assert_eq!(after.magazine, before.magazine, "{name}");
        assert_eq!(
            after.heat.map(|heat| heat.overheated),
            before.heat.map(|heat| heat.overheated),
            "{name}"
        );
        // Presses on consecutive ticks step twice.
        rig.step(next());
        assert_eq!(rig.mode(0), Some((expected + 1) % 3), "{name}");
    }

    // A press on a fresh reload's tick, or with a cancel, still applies.
    let mut rig = Rig::one(weapon(json!({
        "modes": [{"name":"a"}, {"name":"b"}],
        "ammo": {"resource":{"kind":"resource","name":"bullets"},"magazine":4,"costPerShot":1,"reserve":0,"reloadMs":500},
    })));
    rig.edit(0, |weapon| weapon.magazine = 1);
    rig.step(Input {
        reload: true,
        ..next()
    });
    assert_eq!(rig.mode(0), Some(1));
}

/// With the trigger held, the selection applies before the tick's start
/// decision: a hold mode starts on that tick, a press mode waits for a press.
#[test]
fn selection_precedes_the_ticks_start_decision() {
    let mut rig = Rig::one(selector_rifle());
    assert!(fired(&rig.step(press(ActivationLane::Primary))));
    // Held through recovery in semi: nothing.
    while rig.weapon(0).cooldown_remaining_ms > 0.0 {
        assert!(!fired(&rig.step(hold(ActivationLane::Primary))));
    }
    // Into auto (hold) on a held tick: it starts on that tick.
    let events = rig.step(index(2) + hold(ActivationLane::Primary));
    assert_eq!(rig.mode(0), Some(2));
    assert!(fired(&events));

    // Into burst (press) while held: nothing until a fresh press.
    let mut rig = Rig::one(selector_rifle());
    rig.step(index(2));
    rig.step(Input::default());
    let tick = rig.first_fire(hold(ActivationLane::Primary), 5).unwrap();
    while rig.weapon(0).state.activation_cursor().is_some()
        || rig.weapon(0).cooldown_remaining_ms > 0.0
    {
        rig.step(Input::default());
    }
    let _ = tick;
    rig.step(index(1) + hold(ActivationLane::Primary));
    for _ in 0..30 {
        assert!(!fired(&rig.step(hold(ActivationLane::Primary))));
    }
    assert!(fired(&rig.step(press(ActivationLane::Primary))));
}

#[test]
fn selection_on_a_switch_tick_changes_the_firing_instance() {
    for lower_ms in [0, 100] {
        let mut rig = Rig::new(vec![selector_rifle(), selector_rifle()]);
        rig.edit(0, |weapon| weapon.lower_ms = lower_ms);
        rig.step(Input {
            select_slot: Some(1),
            ..next()
        });
        assert_eq!(
            rig.mode(0),
            Some(1),
            "lowerMs {lower_ms}: the outgoing weapon"
        );
        assert_eq!(
            rig.mode(1),
            Some(0),
            "lowerMs {lower_ms}: the other keeps its mode"
        );
    }
    // While lowering, the lowering weapon still takes the press.
    let mut rig = Rig::new(vec![selector_rifle(), selector_rifle()]);
    rig.edit(0, |weapon| weapon.lower_ms = 200);
    rig.step(Input {
        select_slot: Some(1),
        ..Input::default()
    });
    assert_eq!(rig.weapon(0).state, WieldableState::Lowering);
    rig.step(next());
    assert_eq!((rig.mode(0), rig.mode(1)), (Some(1), Some(0)));
}

fn semi_after(mode_switch_ms: u32, recovery_ms: f32) -> Rig {
    let mut component = weapon(json!({
        "primary": action("press", recovery_ms, 1),
        "modes": [{"name":"a"}, {"name":"b"}, {"name":"c"}],
    }));
    component.mode_switch_ms = mode_switch_ms;
    Rig::one(component)
}

/// Fires a press every tick from the next one; the first tick that fires.
fn first_press_fire(rig: &mut Rig) -> u32 {
    for _ in 0..200 {
        let tick = rig.tick;
        if fired(&rig.step(press(ActivationLane::Primary))) {
            return tick;
        }
    }
    panic!("never fired");
}

#[test]
fn switch_hold_sits_beside_recovery() {
    // 0 ms: only recovery gates the next start.
    let mut rig = semi_after(0, 0.0);
    rig.step(next());
    assert_eq!(first_press_fire(&mut rig), 1);

    // 250 ms at 60 Hz: fifteen ticks after the press's tick.
    let mut rig = semi_after(250, 0.0);
    rig.step(next());
    assert_eq!(first_press_fire(&mut rig), 15);
    assert_eq!(cued(&rig.step(Input::default())), 0);

    // Recovery longer than the hold still governs; the hold never shortens it.
    let recovered = |select: bool| {
        let mut rig = semi_after(50, 500.0);
        assert!(fired(&rig.step(press(ActivationLane::Primary))));
        rig.step(if select { next() } else { Input::default() });
        first_press_fire(&mut rig)
    };
    assert_eq!(recovered(true), recovered(false));
    assert!(recovered(true) > 3);

    // A burst in flight sets recovery after the press; the hold still holds.
    let mut component = weapon(json!({
        "modes": [{"name":"burst","primary":action("press", 0.0, 3)}, {"name":"b"}],
    }));
    component.mode_switch_ms = 250;
    let mut rig = Rig::one(component);
    assert!(fired(&rig.step(press(ActivationLane::Primary))));
    rig.step(next());
    // The burst's later shots still fire in its captured mode.
    let mut later_shots = 0;
    for _ in 0..4 {
        if fired(&rig.step(Input::default())) {
            later_shots += 1;
        }
    }
    assert_eq!(later_shots, 2);
    assert_eq!(first_press_fire(&mut rig), 1 + 15);
}

#[test]
fn sub_tick_switch_delay_holds_one_tick() {
    let mut rig = semi_after(5, 0.0);
    rig.step(next() + press(ActivationLane::Primary));
    assert_eq!(first_press_fire(&mut rig), 1);
    // A hold-trigger start is held the same way.
    let mut component = weapon(json!({
        "modes": [{"name":"auto","primary":action("hold", 0.0, 1)}, {"name":"auto2","primary":action("hold", 0.0, 1)}],
    }));
    component.mode_switch_ms = 5;
    let mut rig = Rig::one(component);
    assert!(!fired(&rig.step(next() + hold(ActivationLane::Primary))));
    assert!(fired(&rig.step(hold(ActivationLane::Primary))));
}

#[test]
fn second_selection_extends_the_hold() {
    let mut rig = semi_after(250, 0.0);
    rig.step(next());
    for _ in 0..9 {
        rig.step(Input::default());
    }
    assert_eq!(rig.tick, 10);
    rig.step(next());
    assert_eq!(first_press_fire(&mut rig), 10 + 15);
}

/// The dev mod's `selector_rifle`, from `content/dev/start-script.ts`
/// initialized as at boot.
fn dev_selector_rifle() -> WeaponComponent {
    use postretro_entities::ScriptCtx;
    use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
    use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};

    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    let bundle = postretro_script_compiler::bundle_entry(&content.join("start-script.ts"))
        .expect("the dev mod bundles");
    let mod_root = tempfile::tempdir().expect("temp mod root");
    std::fs::write(mod_root.path().join("start-script.js"), bundle).expect("start script writes");
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let mut runtime = ScriptRuntime::new(
        &primitives,
        &ScriptRuntimeConfig {
            skip_identity_enforcement: true,
            ..Default::default()
        },
        &ctx,
    )
    .expect("script runtime constructs");
    runtime
        .run_mod_init(mod_root.path())
        .expect("the dev mod initializes");
    let manifest = runtime.mod_manifest().expect("a committed manifest");
    let descriptor = manifest
        .entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some("selector_rifle"))
        .and_then(|entity| entity.weapon.as_ref())
        .expect("the dev mod ships the selector rifle");
    let names: Vec<&str> = descriptor
        .modes
        .iter()
        .map(|mode| mode.name.as_str())
        .collect();
    assert_eq!(names, ["semi", "burst", "auto", "bolt"]);
    WeaponComponent::from_descriptor_with_canonical(descriptor, Some("selector_rifle"))
}

/// Ticks of `held` after `first`: the ticks a shot fired on, counted from
/// `first`'s tick, and the projectiles launched.
fn shots(rig: &mut Rig, first: Input, held: Input, ticks: u32) -> (Vec<u32>, Vec<EntityId>) {
    let start = rig.tick;
    let (mut fired_on, mut launched) = (Vec::new(), Vec::new());
    for step in 0..ticks {
        let tick = rig.tick;
        let events = rig.step(if step == 0 { first } else { held });
        let activations = events.iter().filter(|address| **address == "activate");
        fired_on.extend(activations.map(|_| tick - start));
        launched.extend(rig.launched.iter().copied());
    }
    (fired_on, launched)
}

// F3: the dev selector rifle, as content/dev ships it, cycles semi, burst,
// auto and bolt on alt-fire and wraps to semi, each press one selection and one
// cue that fires nothing; once its 250 ms switch hold ends, each mode fires as
// authored: semi one shot a press, burst three shots 80 ms apart, auto for as
// long as the trigger is held, and bolt one of the reference rocket's
// projectiles a press.
#[test]
fn selector_rifle_cycles_its_modes_on_alt_fire() {
    let mut rig = Rig::one(dev_selector_rifle());
    assert_eq!(rig.mode(0), Some(0), "semi is the default");
    let primary = press(ActivationLane::Primary);
    let held = hold(ActivationLane::Primary);
    // A switch hold of 250 ms is 15 ticks; a tick to spare.
    let settle = |rig: &mut Rig| {
        for _ in 0..16 {
            assert!(!fired(&rig.step(Input::default())));
        }
    };

    // semi: one shot, however long the press is held.
    let (fired_on, launched) = shots(&mut rig, primary, held, 30);
    assert_eq!(fired_on, [0], "semi");
    assert!(launched.is_empty(), "semi hits at once");

    let mut fired_by_mode = Vec::new();
    for mode in [1, 2, 3, 0] {
        let events = rig.step(press(ActivationLane::Secondary));
        assert_eq!(rig.mode(0), Some(mode), "alt-fire cycles to mode {mode}");
        assert_eq!(cued(&events), 1, "one cue for mode {mode}");
        assert!(!fired(&events), "selecting mode {mode} fires nothing");
        settle(&mut rig);
        fired_by_mode.push(shots(&mut rig, primary, held, 30));
    }
    let [burst, auto, bolt, semi] = fired_by_mode.try_into().unwrap();

    // burst: three shots 80 ms apart (5 ticks, rounded up), on one press.
    assert_eq!(burst.0, [0, 5, 10], "burst");
    assert!(burst.1.is_empty(), "burst hits at once");
    // auto: the held trigger keeps firing.
    assert!(auto.0.len() >= 3, "auto fires while held: {:?}", auto.0);
    assert!(auto.1.is_empty(), "auto hits at once");
    // bolt: one rocket a press.
    assert_eq!(bolt.0, [0], "bolt");
    let [rocket] = bolt.1[..] else {
        panic!("bolt launches one projectile: {:?}", bolt.1);
    };
    let registry = rig.registry.borrow();
    let projectile = registry
        .get_component::<postretro_entities::components::projectile::ProjectileComponent>(rocket)
        .expect("a projectile");
    assert_eq!(
        (projectile.speed, projectile.radius),
        (30.0, 0.25),
        "the reference rocket's projectile"
    );
    drop(registry);
    // Wrapped back to semi.
    assert_eq!(semi.0, [0], "semi again");
}
