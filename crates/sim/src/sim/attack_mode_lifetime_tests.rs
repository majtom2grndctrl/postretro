// An attack mode belongs to its weapon instance: independent instances, death,
// input suspension, a drop to another player and a fresh spawn; and a selection
// pressed on its pawn's drop tick, through the whole fixed tick.
// See: context/lib/entity_model.md §Components (Attack modes)

use std::cell::RefCell;
use std::rc::Rc;

use glam::{Quat, Vec3};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor, TouchMode, Transform};
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationToken, AttackModeNumbers, TouchableDescriptor,
    WeaponDescriptor,
};
use serde_json::{Value, json};

use super::tests::{sim_command, sim_command_at, trigger_movement};
use super::*;
use crate::weapon::execution::{ActivationCommand, advance_weapon_activation};
use crate::weapon::mode_selection::{AttackModePress, AttackModeSelectorInput};

const DT: f32 = 1.0 / 60.0;
pub(super) const CLIENT: u64 = 9;

fn action(recovery: f32, shots: usize) -> Value {
    let mut steps = Vec::new();
    for ordinal in 0..shots {
        if ordinal > 0 {
            steps.push(json!({ "kind": "wait", "durationMs": 32.0 }));
        }
        steps.push(json!({ "kind": "shot" }));
    }
    json!({ "trigger": "press", "recoveryMs": recovery, "steps": steps })
}

/// semi, then burst (three shots), then auto (a hold activation); `switch_ms`
/// holds starts after a selection.
fn rifle(switch_ms: u32) -> WeaponDescriptor {
    let mut auto = action(100.0, 1);
    auto["trigger"] = json!("hold");
    let mut descriptor: WeaponDescriptor = serde_json::from_value(json!({
        "damage": 10.0, "range": 100.0, "resolution": "hitscan",
        "primary": action(100.0, 1),
        "modes": [
            { "name": "semi" },
            { "name": "burst", "primary": action(400.0, 3) },
            { "name": "auto", "primary": auto },
        ],
        "modeSwitchMs": switch_ms,
    }))
    .unwrap();
    AttackModeNumbers::default().stamp(&mut descriptor);
    descriptor.validate().unwrap()
}

fn rifle_type(switch_ms: u32) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some("rifle".to_string()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: Some(rifle(switch_ms)),
        weapon_speed: None,
        touchable: Some(TouchableDescriptor {
            mode: TouchMode::Press,
            radius: 1.0,
            ..TouchableDescriptor::default()
        }),
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

pub(super) fn spawn_rifle(registry: &mut EntityRegistry, switch_ms: u32) -> EntityId {
    let weapon = registry.spawn(Transform::default());
    registry
        .set_component(
            weapon,
            WeaponComponent::from_descriptor_with_canonical(&rifle(switch_ms), Some("rifle")),
        )
        .unwrap();
    registry
        .set_component(
            weapon,
            DescriptorProvenance {
                canonical_name: "rifle".to_string(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::MapPlacement,
            },
        )
        .unwrap();
    weapon
}

/// A pawn standing on the floor at `x`, holding `held` from slot 0.
pub(super) fn spawn_pawn(registry: &mut EntityRegistry, x: f32, held: &[EntityId]) -> EntityId {
    let pawn = registry.spawn(Transform {
        position: Vec3::new(x, 1.2, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    });
    registry.set_component(pawn, trigger_movement()).unwrap();
    let mut inventory = Inventory::default();
    for (slot, weapon) in held.iter().enumerate() {
        inventory.wieldables[slot] = Some(*weapon);
    }
    registry.set_component(pawn, inventory).unwrap();
    pawn
}

fn floor_world() -> CollisionWorld {
    let points = vec![
        Vec3::new(-100.0, 0.0, -100.0),
        Vec3::new(100.0, 0.0, -100.0),
        Vec3::new(100.0, 0.0, 100.0),
        Vec3::new(-100.0, 0.0, 100.0),
    ];
    CollisionWorld::from_triangles_for_test(points, vec![[0, 1, 2], [0, 2, 3]])
}

pub(super) fn mode(registry: &EntityRegistry, weapon: EntityId) -> Option<String> {
    let component = registry.get_component::<WeaponComponent>(weapon).unwrap();
    component
        .attack_mode(component.applied_mode)
        .map(|(_, mode)| mode.name.to_string())
}

pub(super) fn held(registry: &EntityRegistry, pawn: EntityId, slot: usize) -> Option<EntityId> {
    registry
        .get_component::<Inventory>(pawn)
        .unwrap()
        .wieldables[slot]
}

/// A remote owner's command for `pawn`, bound to its slot-0 instance.
pub(super) fn remote_command(
    registry: &EntityRegistry,
    pawn: EntityId,
    press: Option<AttackModePress>,
) -> RemotePawnCommand {
    let mut command = sim_command(false, false);
    command.attack_mode_press = press;
    RemotePawnCommand {
        quick: None,
        reload_press_tick: None,
        equip: Default::default(),
        real_command: true,
        rejected_activation: None,
        pawn,
        owner_client_id: CLIENT,
        weapon: held(registry, pawn, 0),
        shot_id: None,
        fire_tick: 100,
        client_tick: 40,
        aim_pitch: 0.0,
        start_aim: None,
        command,
    }
}

pub(super) struct World {
    pub(super) registry: Rc<RefCell<EntityRegistry>>,
    pub(super) descriptors: Vec<EntityTypeDescriptor>,
    touch: TouchSystem,
}

impl World {
    pub(super) fn new(switch_ms: u32) -> Self {
        Self {
            registry: Rc::new(RefCell::new(EntityRegistry::new())),
            descriptors: vec![rifle_type(switch_ms)],
            touch: TouchSystem::default(),
        }
    }

    /// One whole fixed tick with the given edges.
    fn tick(
        &mut self,
        command: &SimCommand,
        remote: &[RemotePawnCommand],
        use_pressed: &[PlayerId],
        drop_pressed: &[PlayerId],
    ) -> TickEvents {
        let mut presses = TouchPresses::default();
        for &player in use_pressed {
            presses.press(player, true, false, false);
        }
        for &player in drop_pressed {
            presses.press(player, false, true, false);
        }
        self.tick_pressing(command, remote, &presses)
    }

    pub(super) fn tick_pressing(
        &mut self,
        command: &SimCommand,
        remote: &[RemotePawnCommand],
        presses: &TouchPresses,
    ) -> TickEvents {
        let mut ai = postretro_ai::AiRuntime::new();
        simulate_tick_with_presentation_aim(
            self.registry.clone(),
            &floor_world(),
            &HitZoneStore::new(),
            None,
            postretro_collision::EnvironmentView::level_only(-9.81),
            false,
            0.0,
            (0.0, 0.0),
            &mut ProgressTracker::new(),
            postretro_ai::test_tick_runner!(&mut ai),
            &[],
            &mut MoverTickStateTable::default(),
            remote,
            command,
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            DT,
            &mut self.touch,
            &mut Default::default(),
            &self.descriptors,
            0,
            &FactionRegistry::default(),
            &RefCell::new(FactionSentimentState::default()),
            &Default::default(),
            None,
            presses,
            None,
            |_, _, _| {},
            |_| {},
            crate::sim::TimingGate::OFF,
        )
    }
}

pub(super) fn select(index: u8) -> SimCommand {
    let mut command = sim_command(false, false);
    command.attack_mode_selector = AttackModeSelectorInput {
        index: Some(index),
        next: 0,
        previous: 0,
    };
    command
}

fn start(weapon: &mut WeaponComponent, tick: u32) -> ActivationToken {
    let token = ActivationToken {
        start_tick: tick,
        lane: ActivationLane::Primary,
    };
    let command = ActivationCommand {
        quick: Default::default(),
        tick,
        pawn: 1,
        real_command: true,
        input: ActivationInput {
            initiation: Some(token),
            ..ActivationInput::default()
        },
        controller_starts: false,
        primary: crate::weapon::FireButtonState {
            pressed: true,
            active: true,
        },
        secondary: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
    };
    advance_weapon_activation(weapon, command, DT * 1000.0, true, true);
    assert!(
        matches!(weapon.state, WieldableState::Executing(_)),
        "the burst starts"
    );
    token
}

// L1: two instances select independently; death and input suspension cancel
// the execution and keep the mode; a drop hands the instance, in its mode, to
// whoever picks it up; a despawned instance's mode goes with it and a fresh
// spawn starts at the default.
#[test]
fn selection_belongs_to_the_instance() {
    let mut world = World::new(0);
    let (first, other, dropper, taker) = {
        let mut registry = world.registry.borrow_mut();
        let first = spawn_rifle(&mut registry, 0);
        let other = spawn_rifle(&mut registry, 0);
        let dropper = spawn_pawn(&mut registry, 0.0, &[first]);
        let taker = spawn_pawn(&mut registry, 0.2, &[]);
        registry.mark_local_player_pawn(taker).unwrap();
        (first, other, dropper, taker)
    };

    let mut registry = world.registry.borrow_mut();
    let mut weapon = registry
        .get_component::<WeaponComponent>(first)
        .unwrap()
        .clone();
    assert!(weapon.apply_attack_mode(1));
    // Death cancels the burst in flight and keeps the mode.
    start(&mut weapon, 10);
    registry.set_component(first, weapon).unwrap();
    crate::scripting_systems::health::cancel_owned_weapon_activations(&mut registry, dropper);
    let mut weapon = registry
        .get_component::<WeaponComponent>(first)
        .unwrap()
        .clone();
    assert_eq!(
        weapon.state,
        WieldableState::Idle,
        "death cancels the burst"
    );
    // Input suspension cancels through the token it started with.
    weapon.cooldown_remaining_ms = 0.0;
    let token = start(&mut weapon, 40);
    let mut cancel = ActivationCommand {
        quick: Default::default(),
        tick: 41,
        pawn: 1,
        real_command: true,
        input: ActivationInput {
            cancel: Some(token),
            ..ActivationInput::default()
        },
        controller_starts: false,
        primary: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
        secondary: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
    };
    cancel.real_command = true;
    advance_weapon_activation(&mut weapon, cancel, DT * 1000.0, true, true);
    assert!(
        weapon.state.activation_cursor().is_none(),
        "suspension cancels the burst"
    );
    registry.set_component(first, weapon).unwrap();
    assert_eq!(mode(&registry, first).as_deref(), Some("burst"));
    assert_eq!(
        mode(&registry, other).as_deref(),
        Some("semi"),
        "another instance of the weapon keeps its own mode"
    );
    drop(registry);

    // A drop by one player and a pickup by another hand over the instance in
    // its mode.
    let remote = remote_command(&world.registry.borrow(), dropper, None);
    world.tick(
        &sim_command(false, false),
        std::slice::from_ref(&remote),
        &[],
        &[PlayerId::Remote(CLIENT)],
    );
    assert_eq!(held(&world.registry.borrow(), dropper, 0), None, "dropped");
    let mut remote = remote_command(&world.registry.borrow(), dropper, None);
    remote.weapon = None;
    world.tick(
        &sim_command(false, false),
        &[remote],
        &[PlayerId::Local(taker)],
        &[],
    );
    let registry = world.registry.borrow();
    assert_eq!(held(&registry, taker, 0), Some(first), "picked up");
    assert_eq!(mode(&registry, first).as_deref(), Some("burst"));
    drop(registry);

    // Despawn destroys the mode; a fresh spawn of the weapon starts at its
    // default.
    let mut registry = world.registry.borrow_mut();
    let mut inventory = registry.get_component::<Inventory>(taker).unwrap().clone();
    inventory.wieldables[0] = None;
    registry.set_component(taker, inventory).unwrap();
    registry.despawn(first).unwrap();
    assert!(!registry.exists(first));
    let fresh = spawn_rifle(&mut registry, 0);
    assert_eq!(mode(&registry, fresh).as_deref(), Some("semi"));
}

// L2 (O5) and P7 (O18), sim half: a selection and a drop pressed on one tick
// leave the dropped instance in the selected mode with no switch hold, for the
// local pawn and a remote owner alike; the dropper's next weapon keeps its own
// mode; whoever picks the instance up holds it in that mode.
#[test]
fn selection_and_drop_on_one_tick_carry_the_mode() {
    // The local pawn: its selector input applies before the drop takes the
    // instance, with one cue.
    let mut world = World::new(200);
    let (dropped, next, pawn) = {
        let mut registry = world.registry.borrow_mut();
        let dropped = spawn_rifle(&mut registry, 200);
        let next = spawn_rifle(&mut registry, 200);
        let pawn = spawn_pawn(&mut registry, 0.0, &[dropped, next]);
        registry.mark_local_player_pawn(pawn).unwrap();
        (dropped, next, pawn)
    };
    let events = world.tick(&select(1), &[], &[], &[PlayerId::Local(pawn)]);
    let registry = world.registry.borrow();
    assert_ne!(held(&registry, pawn, 0), Some(dropped), "dropped");
    assert_eq!(mode(&registry, dropped).as_deref(), Some("burst"));
    assert_eq!(
        mode(&registry, next).as_deref(),
        Some("semi"),
        "the next weapon keeps its own mode"
    );
    let dropped_weapon = registry.get_component::<WeaponComponent>(dropped).unwrap();
    assert_eq!(
        dropped_weapon.mode_switch_hold_until, None,
        "the drop clears the hold"
    );
    assert_eq!(
        events
            .weapon
            .iter()
            .filter(|emission| emission.address == crate::weapon::MODE_SELECT_ADDRESS)
            .count(),
        1,
        "one selection cue"
    );
    drop(registry);

    // A remote owner: its delivered press applies to the instance its command
    // bound, before the drop takes it; the local pawn picks it up.
    let mut world = World::new(200);
    let (dropped, next, dropper, taker) = {
        let mut registry = world.registry.borrow_mut();
        let dropped = spawn_rifle(&mut registry, 200);
        let next = spawn_rifle(&mut registry, 200);
        let dropper = spawn_pawn(&mut registry, 0.0, &[dropped, next]);
        let taker = spawn_pawn(&mut registry, 0.2, &[]);
        registry.mark_local_player_pawn(taker).unwrap();
        (dropped, next, dropper, taker)
    };
    let burst_number = world
        .registry
        .borrow()
        .get_component::<WeaponComponent>(dropped)
        .unwrap()
        .attack_modes[1]
        .number;
    let remote = remote_command(
        &world.registry.borrow(),
        dropper,
        Some(AttackModePress {
            tick: 40,
            mode: burst_number,
        }),
    );
    world.tick(
        &sim_command(false, false),
        &[remote],
        &[],
        &[PlayerId::Remote(CLIENT)],
    );
    {
        let registry = world.registry.borrow();
        assert_ne!(held(&registry, dropper, 0), Some(dropped), "dropped");
        assert_eq!(mode(&registry, dropped).as_deref(), Some("burst"));
        assert_eq!(mode(&registry, next).as_deref(), Some("semi"));
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(dropped)
                .unwrap()
                .mode_switch_hold_until,
            None,
            "the drop clears the hold"
        );
    }
    let mut remote = remote_command(&world.registry.borrow(), dropper, None);
    remote.weapon = held(&world.registry.borrow(), dropper, 1);
    world.tick(
        &sim_command(false, false),
        &[remote],
        &[PlayerId::Local(taker)],
        &[],
    );
    let registry = world.registry.borrow();
    assert_eq!(held(&registry, taker, 0), Some(dropped), "picked up");
    assert_eq!(mode(&registry, dropped).as_deref(), Some("burst"));
    assert!(
        !registry
            .get_component::<WeaponComponent>(dropped)
            .unwrap()
            .mode_switch_holds(41),
        "its next holder's start is never held by the dropper's selection"
    );
}

/// The local primary trigger on `tick`: `pressed` on its fresh edge, which also
/// carries the start, and `active` while held.
fn trigger(tick: u32, pressed: bool, active: bool) -> SimCommand {
    let mut command = sim_command_at(tick, false, false);
    command.fire_button = crate::weapon::FireButtonState { pressed, active };
    if pressed {
        command.activation.initiation = Some(ActivationToken {
            start_tick: tick,
            lane: ActivationLane::Primary,
        });
    }
    command
}

fn fired(events: &TickEvents) -> bool {
    events
        .weapon
        .iter()
        .any(|emission| emission.address == "activate")
}

pub(super) fn cues(events: &TickEvents) -> usize {
    events
        .weapon
        .iter()
        .filter(|emission| emission.address == crate::weapon::MODE_SELECT_ADDRESS)
        .count()
}

// I2/I3 on a refused drop: the drop pre-pass owns the tick's selection, so the
// weapon stage never reads the trigger it kept inert as released, and a
// trigger held through the selection stays inert in the hold mode it reached.
#[test]
fn refused_drop_keeps_a_held_trigger_inert() {
    let mut world = World::new(0);
    // No touchable block: the drop is refused and the gun stays in hand.
    world.descriptors[0].touchable = None;
    let (gun, pawn) = {
        let mut registry = world.registry.borrow_mut();
        let gun = spawn_rifle(&mut registry, 0);
        let pawn = spawn_pawn(&mut registry, 0.0, &[gun]);
        registry.mark_local_player_pawn(pawn).unwrap();
        (gun, pawn)
    };
    // A fresh press selects auto; the selection consumes it.
    let mut command = trigger(1, true, true);
    command.attack_mode_selector = AttackModeSelectorInput {
        index: Some(2),
        next: 0,
        previous: 0,
    };
    let events = world.tick(&command, &[], &[], &[]);
    assert_eq!(mode(&world.registry.borrow(), gun).as_deref(), Some("auto"));
    assert!(!fired(&events), "the selecting press fires nothing");

    // Held through a refused drop and after it: auto's hold lane never starts.
    let events = world.tick(&trigger(2, false, true), &[], &[], &[PlayerId::Local(pawn)]);
    assert_eq!(
        held(&world.registry.borrow(), pawn, 0),
        Some(gun),
        "refused"
    );
    assert!(!fired(&events));
    for tick in 3..8 {
        let events = world.tick(&trigger(tick, false, true), &[], &[], &[]);
        assert!(!fired(&events), "tick {tick}: the held trigger stays inert");
    }
    assert!(
        world
            .registry
            .borrow()
            .get_component::<WeaponComponent>(gun)
            .unwrap()
            .primary_held_past_selection
    );

    // Released and pressed again, it fires.
    world.tick(&trigger(8, false, false), &[], &[], &[]);
    assert!(fired(&world.tick(&trigger(9, true, true), &[], &[], &[])));
}

// O5: a selection that changes nothing on a drop tick is spent there, so it
// never reaches the weapon the drop leaves in hand.
#[test]
fn inert_selection_on_a_drop_tick_leaves_the_next_weapon_alone() {
    let mut world = World::new(0);
    let (dropped, next, pawn) = {
        let mut registry = world.registry.borrow_mut();
        let dropped = spawn_rifle(&mut registry, 0);
        let next = spawn_rifle(&mut registry, 0);
        let mut component = registry
            .get_component::<WeaponComponent>(next)
            .unwrap()
            .clone();
        assert!(component.apply_attack_mode(1));
        registry.set_component(next, component).unwrap();
        let pawn = spawn_pawn(&mut registry, 0.0, &[dropped, next]);
        registry.mark_local_player_pawn(pawn).unwrap();
        (dropped, next, pawn)
    };
    // Index 0 is the dropped rifle's current mode: inert.
    let events = world.tick(&select(0), &[], &[], &[PlayerId::Local(pawn)]);
    let registry = world.registry.borrow();
    assert_ne!(held(&registry, pawn, 0), Some(dropped), "dropped");
    assert_eq!(mode(&registry, dropped).as_deref(), Some("semi"));
    assert_eq!(
        mode(&registry, next).as_deref(),
        Some("burst"),
        "the next weapon keeps its own mode"
    );
    assert_eq!(cues(&events), 0, "an inert selection plays no cue");
}
