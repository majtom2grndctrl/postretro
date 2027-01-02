//! Owner attack-mode convergence over a delayed link. The owner predicts each
//! selection and start through the sim's own selection and execution; its
//! commands ride the production wire conversion and the host's press lane; the
//! host's production weapon stage applies and fires them; the host's
//! acknowledgements and whole-payload tuning resends ride back after the same
//! delay. Host and owner must fire the same shots, in the same modes, on the
//! same client ticks, and settle on the same applied mode.
// See: context/lib/networking.md §Combat authority
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use glam::Vec3;
use postretro_combat_model::{EnvironmentTuning, TuningPayload};
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    DescriptorProvenance, DescriptorSpawnPath, EntityId, EntityRegistry, EntityTypeDescriptor,
    Transform,
};
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationRelease, ActivationToken, AttackModeNumbers, ShotId,
    WeaponDescriptor,
};
use postretro_net::wire::{InputCommand, ServerAttackModeAcknowledged};
use serde_json::{Value, json};

use crate::client_attack_mode::ClientAttackModeSelections;
use crate::command_queue::{HostCommandQueues, MovementOwners, ResolutionSource};
use crate::host_attack_mode::attack_mode_acknowledgements;
use crate::kinematic_mover::MoverTickStateTable;
use crate::movement::MovementInput;
use crate::scripting::builtins::net_descriptor::materialize_net_local_wieldable_inventory_from_tuning;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::{PostMovementCommand, RemotePawnCommand, SimCommand, simulate_tick};
use crate::weapon::FireButtonState;
use crate::weapon::execution::{ActivationCommand, advance_weapon_activation};
use crate::weapon::mode_selection::{
    AttackModeSelectorInput, apply_attack_mode_selection, attack_mode_press,
};

const CLIENT: u64 = 7;
const NETWORK_ID: u32 = 1;
const DT: f32 = 1.0 / 60.0;
const HOST_BASE: u32 = 500;
const RELEASED: FireButtonState = FireButtonState {
    pressed: false,
    active: false,
};

/// One press-triggered action of `shots` shots 32 ms apart.
fn action(recovery_ms: f32, shots: usize) -> Value {
    let mut steps = Vec::new();
    for ordinal in 0..shots {
        if ordinal > 0 {
            steps.push(json!({ "kind": "wait", "durationMs": 32.0 }));
        }
        steps.push(json!({ "kind": "shot" }));
    }
    json!({ "trigger": "press", "recoveryMs": recovery_ms, "steps": steps })
}

/// The rifle: semi (reach 100), burst (three shots, reach 50), long (reach
/// 200) and charge (a charged shot, reach 300), each reach telling the shot's
/// mode apart. `modes` names which to list, in order. It switches instantly.
fn rifle(modes: &[&str], switch_ms: u32) -> WeaponDescriptor {
    let listed: Vec<Value> = modes
        .iter()
        .map(|name| match *name {
            "semi" => json!({ "name": "semi" }),
            "burst" => json!({ "name": "burst", "rangeScale": 0.5, "primary": action(300.0, 3) }),
            "long" => json!({ "name": "long", "rangeScale": 2.0 }),
            "charge" => json!({ "name": "charge", "rangeScale": 3.0, "primary": {
                "trigger": "press", "recoveryMs": 100.0,
                "charge": { "minMs": 32.0, "fullMs": 160.0 },
                "steps": [{ "kind": "shot" }],
            } }),
            "spare" => json!({ "name": "spare", "rangeScale": 4.0 }),
            "lob" => json!({ "name": "lob", "projectile": {
                "speed": 20.0, "radius": 0.1, "lifetimeMs": 1000.0,
                "visual": { "body": { "kind": "sprite", "sprite": "effects/lob", "size": 1.0 } },
            } }),
            other => panic!("no fixture mode {other}"),
        })
        .collect();
    serde_json::from_value(json!({
        "damage": 10.0, "range": 100.0, "resolution": "hitscan",
        "primary": action(50.0, 1),
        "modes": listed, "defaultMode": "semi", "modeSwitchMs": switch_ms,
        "ammo": { "resource": { "kind": "resource", "name": "rounds" }, "magazine": 999, "reserve": 0 },
        "lowerMs": 0, "raiseMs": 0,
    }))
    .unwrap()
}

/// A modeless pistol, reach 30, that switches instantly.
fn pistol() -> WeaponDescriptor {
    serde_json::from_value(json!({
        "damage": 10.0, "range": 30.0, "resolution": "hitscan",
        "primary": action(50.0, 1),
        "lowerMs": 0, "raiseMs": 0,
    }))
    .unwrap()
}

fn entity_type(name: &str, weapon: Option<WeaponDescriptor>) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(name.to_string()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

/// A game's descriptor set: the player, the rifle numbered by `numbers`, and
/// the pistol.
fn content(rifle: WeaponDescriptor, numbers: &mut AttackModeNumbers) -> Vec<EntityTypeDescriptor> {
    let mut rifle = rifle;
    numbers.stamp(&mut rifle);
    vec![
        entity_type("player", None),
        entity_type("rifle", Some(rifle)),
        entity_type("pistol", Some(pistol())),
    ]
}

fn weapon_of(descriptors: &[EntityTypeDescriptor], name: &str) -> WeaponDescriptor {
    descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
        .and_then(|descriptor| descriptor.weapon.clone())
        .unwrap()
}

fn environment() -> EnvironmentTuning {
    EnvironmentTuning {
        level_gravity: -9.81,
        fluids: Default::default(),
        status_names: Vec::new(),
    }
}

/// One owner tick's input.
#[derive(Clone, Copy, Default)]
struct Input {
    /// An index selector command.
    select: Option<u8>,
    /// Next-mode presses.
    next: u8,
    fire: Fire,
    /// The firing slot from this tick on.
    slot: Option<u8>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Fire {
    #[default]
    Idle,
    Press,
    Hold,
    Release,
}

fn select(index: u8) -> Input {
    Input {
        select: Some(index),
        ..Input::default()
    }
}

fn fire() -> Input {
    Input {
        fire: Fire::Press,
        ..Input::default()
    }
}

const IDLE: Input = Input {
    select: None,
    next: 0,
    fire: Fire::Idle,
    slot: None,
};

enum Down {
    Acknowledged(ServerAttackModeAcknowledged),
    Tuning(Box<TuningPayload>),
}

/// A shot: its start's client tick and its reach.
type Shot = (u32, f32);

struct Rig {
    host: Rc<RefCell<EntityRegistry>>,
    host_pawn: EntityId,
    host_descriptors: Vec<EntityTypeDescriptor>,
    host_numbers: AttackModeNumbers,
    client: EntityRegistry,
    client_pawn: EntityId,
    client_descriptors: Vec<EntityTypeDescriptor>,
    queues: HostCommandQueues,
    owners: MovementOwners,
    selections: ClientAttackModeSelections,
    uplink: VecDeque<(u32, InputCommand)>,
    downlink: VecDeque<(u32, Down)>,
    last_tuning: Option<TuningPayload>,
    /// Steps each way.
    latency: u32,
    step: u32,
    client_base: u32,
    slot: u8,
    held: Option<ActivationToken>,
    duplicate_uplink: bool,
    /// The host runs no tick while set: the owner's commands pile up unread.
    host_paused: bool,
    client_shots: Vec<Shot>,
    host_shots: Vec<Shot>,
    /// Client ticks of the shots the host sent a projectile-fire correction for.
    host_corrections: Vec<u32>,
    /// The owner's applied mode name in slot 0 after each step.
    client_modes: Vec<Option<String>>,
    /// The owner switches weapons through the client's own equip tick, which
    /// lowers and raises, instead of repointing its firing slot at once.
    client_equip: bool,
}

impl Rig {
    /// A host whose pawn holds the rifle (listing `host_modes`, interned in
    /// `host_interned` order first) in slot 0 and the pistol in slot 1, and an
    /// owner whose own content lists `client_modes` under another numbering,
    /// joined through the host's tuning.
    fn new(host_modes: &[&str], client_modes: &[&str], switch_ms: u32, latency: u32) -> Self {
        Self::with_clock(host_modes, client_modes, switch_ms, latency, 1_000)
    }

    fn with_clock(
        host_modes: &[&str],
        client_modes: &[&str],
        switch_ms: u32,
        latency: u32,
        client_base: u32,
    ) -> Self {
        let mut host_numbers = AttackModeNumbers::default();
        host_numbers.intern("charge");
        host_numbers.intern("long");
        let host_descriptors = content(rifle(host_modes, switch_ms), &mut host_numbers);
        let mut client_numbers = AttackModeNumbers::default();
        client_numbers.intern("semi");
        client_numbers.intern("spare");
        let client_descriptors = content(rifle(client_modes, switch_ms), &mut client_numbers);

        let host = Rc::new(RefCell::new(EntityRegistry::new()));
        let host_pawn = {
            let mut registry = host.borrow_mut();
            let pawn = registry.spawn(Transform::default());
            let mut inventory = Inventory::default();
            for (slot, name) in ["rifle", "pistol"].into_iter().enumerate() {
                inventory.wieldables[slot] = Some(spawn_weapon(
                    &mut registry,
                    &weapon_of(&host_descriptors, name),
                    name,
                ));
            }
            registry.set_component(pawn, inventory).unwrap();
            pawn
        };
        let mut owners = MovementOwners::new();
        owners.set(host_pawn, CLIENT);

        let mut client = EntityRegistry::new();
        let client_pawn = client.spawn(Transform::default());
        client
            .set_component(
                client_pawn,
                crate::predict_reconcile_harness_test_fixtures::component(),
            )
            .unwrap();
        let mut rig = Self {
            host,
            host_pawn,
            host_descriptors,
            host_numbers,
            client,
            client_pawn,
            client_descriptors,
            queues: HostCommandQueues::new(),
            owners,
            selections: ClientAttackModeSelections::default(),
            uplink: VecDeque::new(),
            downlink: VecDeque::new(),
            last_tuning: None,
            latency,
            step: 0,
            client_base,
            slot: 0,
            held: None,
            duplicate_uplink: false,
            host_paused: false,
            client_shots: Vec::new(),
            host_shots: Vec::new(),
            host_corrections: Vec::new(),
            client_modes: Vec::new(),
            client_equip: false,
        };
        // The join: the host's first tuning installs before the owner's first tick.
        rig.send_tuning_if_changed(0);
        rig.deliver_downlink();
        rig
    }

    fn client_tick(&self) -> u32 {
        self.client_base.wrapping_add(self.step)
    }

    fn client_weapon(&self, slot: u8) -> EntityId {
        self.client
            .get_component::<Inventory>(self.client_pawn)
            .unwrap()
            .wieldables[usize::from(slot)]
        .expect("the owner holds a weapon in the slot")
    }

    fn host_weapon(&self, slot: u8) -> EntityId {
        self.host
            .borrow()
            .get_component::<Inventory>(self.host_pawn)
            .unwrap()
            .wieldables[usize::from(slot)]
        .expect("the host pawn holds a weapon in the slot")
    }

    fn client_mode(&self, slot: u8) -> Option<String> {
        mode_name(
            self.client
                .get_component::<WeaponComponent>(self.client_weapon(slot))
                .unwrap(),
        )
    }

    fn host_mode(&self, slot: u8) -> Option<String> {
        let host = self.host.borrow();
        mode_name(
            host.get_component::<WeaponComponent>(self.host_weapon(slot))
                .unwrap(),
        )
    }

    fn run(&mut self, inputs: &[Input]) {
        for input in inputs {
            self.tick(*input);
        }
    }

    /// Idle until every message in flight has landed and been answered.
    fn settle(&mut self) {
        for _ in 0..4 * self.latency + 40 {
            self.tick(IDLE);
        }
    }

    fn tick(&mut self, input: Input) {
        self.deliver_downlink();
        self.owner_tick(input);
        if !self.host_paused {
            self.host_tick();
        }
        self.client_modes.push(self.client_mode(0));
        self.step += 1;
    }

    fn deliver_downlink(&mut self) {
        while self
            .downlink
            .front()
            .is_some_and(|(arrival, _)| *arrival <= self.step)
        {
            match self.downlink.pop_front().unwrap().1 {
                Down::Acknowledged(acknowledgement) => self.selections.retain(acknowledgement),
                Down::Tuning(payload) => {
                    assert!(materialize_net_local_wieldable_inventory_from_tuning(
                        "player",
                        &self.client_descriptors,
                        &mut self.client,
                        self.client_pawn,
                        Some(&payload),
                    ));
                }
            }
        }
        self.selections.resolve(&mut self.client);
    }

    /// The owner's prediction of one tick, as the client fire path runs it: the
    /// selection before the start decision, then the weapon's own advance.
    fn owner_tick(&mut self, input: Input) {
        if self.client_equip {
            self.equip_tick(input.slot);
        } else if let Some(slot) = input.slot {
            self.slot = slot;
        }
        let tick = self.client_tick();
        let weapon_id = self.client_weapon(self.slot);
        let mut weapon = self
            .client
            .get_component::<WeaponComponent>(weapon_id)
            .unwrap()
            .clone();
        let pressed = input.fire == Fire::Press;
        let release = (input.fire == Fire::Release)
            .then(|| self.held.take())
            .flatten()
            .map(|token| ActivationRelease {
                token,
                release_tick: tick,
            });
        let mut activation = ActivationCommand {
            quick: Default::default(),
            tick,
            pawn: NETWORK_ID,
            real_command: true,
            input: ActivationInput {
                initiation: pressed.then_some(ActivationToken {
                    start_tick: tick,
                    lane: ActivationLane::Primary,
                }),
                release,
                cancel: None,
                ..Default::default()
            },
            controller_starts: false,
            primary: FireButtonState {
                pressed,
                active: matches!(input.fire, Fire::Press | Fire::Hold),
            },
            secondary: RELEASED,
        };
        let selector = AttackModeSelectorInput {
            index: input.select,
            next: input.next,
            previous: 0,
        };
        let mut press = None;
        if (selector.index.is_some() || selector.next > 0)
            && apply_attack_mode_selection(&mut weapon, &mut activation, selector, true, DT)
                .is_some()
        {
            press = attack_mode_press(&mut weapon, tick);
            self.selections.record_press(tick);
        }
        if let Some(token) = activation.input.initiation {
            self.held = Some(token);
        }
        let advance = advance_weapon_activation(&mut weapon, activation, DT * 1000.0, true, true);
        if let Some(shot) = advance.shot {
            self.client_shots
                .push((shot.shot_id.client_tick(), shot.values.range));
        }
        self.client.set_component(weapon_id, weapon).unwrap();

        let command = SimCommand {
            quick_button: Default::default(),
            attack_mode_selector: Default::default(),
            attack_mode_press: press,
            assist_held: false,
            input_tick: tick,
            movement: MovementInput {
                wish_dir: glam::Vec2::ZERO,
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                facing_pitch: 0.0,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
            },
            fire_button: activation.primary,
            secondary_button: activation.secondary,
            activation: activation.input,
            reload: false,
            firing_slot: self.slot,
            select_slot: None,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        };
        let wire = crate::wire_convert::sim_command_to_input(&command, tick);
        let arrival = self.step + self.latency;
        if self.duplicate_uplink {
            self.uplink.push_back((arrival, wire));
        }
        self.uplink.push_back((arrival, wire));
    }

    /// The client's equip tick ahead of its weapon prediction
    /// (`simulate_client_wieldable_tick`): `select` starts a switch, and the
    /// firing slot is the active slot it leaves, the outgoing weapon's while it
    /// lowers.
    fn equip_tick(&mut self, select: Option<u8>) {
        let shared = Rc::new(RefCell::new(std::mem::replace(
            &mut self.client,
            EntityRegistry::new(),
        )));
        let _ = crate::sim::simulate_client_wieldable_tick(
            shared.clone(),
            &crate::collision::CollisionWorld::new(),
            &HitZoneStore::new(),
            Some(self.client_pawn),
            false,
            select.map(usize::from),
            RELEASED,
            false,
            0.0,
            DT,
            postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
        );
        self.client = Rc::try_unwrap(shared)
            .unwrap_or_else(|_| panic!("the equip tick released the registry"))
            .into_inner();
        let active = self
            .client
            .get_component::<Inventory>(self.client_pawn)
            .unwrap()
            .active_slot;
        self.slot = u8::try_from(active).unwrap();
    }

    /// One host fixed tick: ingest what arrived, resolve the owner's command,
    /// run the production weapon stage on it, then answer delivered selections
    /// and resend tuning when it changed.
    fn host_tick(&mut self) {
        while self
            .uplink
            .front()
            .is_some_and(|(arrival, _)| *arrival <= self.step)
        {
            let (_, command) = self.uplink.pop_front().unwrap();
            self.queues.ingest(CLIENT, &command);
        }
        let host_tick = HOST_BASE + self.step;
        if let Some(resolved) = self.queues.resolve_tick(CLIENT) {
            let weapon = self
                .host
                .borrow()
                .get_component::<Inventory>(self.host_pawn)
                .ok()
                .and_then(|inventory| {
                    inventory.wieldables[usize::from(resolved.command.firing_slot)]
                });
            let remote = RemotePawnCommand {
                quick: None,
                reload_press_tick: resolved.reload_press_tick,
                equip: Default::default(),
                real_command: resolved.source == ResolutionSource::Real,
                rejected_activation: resolved.rejected_activation,
                pawn: self.host_pawn,
                owner_client_id: CLIENT,
                weapon,
                shot_id: Some(ShotId::from_parts(
                    NETWORK_ID,
                    resolved.client_tick,
                    ActivationLane::Primary,
                    0,
                )),
                fire_tick: host_tick,
                client_tick: resolved.client_tick,
                aim_pitch: 0.0,
                start_aim: None,
                command: resolved.command.clone(),
            };
            let mut ai = postretro_ai::AiRuntime::new();
            let mut idle = resolved.command.clone();
            idle.attack_mode_press = None;
            idle.activation = ActivationInput::default();
            idle.fire_button = RELEASED;
            let events = simulate_tick(
                self.host.clone(),
                &crate::collision::CollisionWorld::new(),
                &HitZoneStore::new(),
                None,
                postretro_collision::EnvironmentView::level_only(-9.81),
                None,
                f64::from(host_tick) * f64::from(DT),
                &mut postretro_scripting_core::reaction_dispatch::ProgressTracker::new(),
                postretro_ai::tick_runner!(&mut ai),
                &[],
                &mut MoverTickStateTable::default(),
                &[remote],
                &idle,
                |_| PostMovementCommand {
                    aim_origin: Vec3::ZERO,
                    aim_direction: Vec3::NEG_Z,
                },
                DT,
                None,
                |_| {},
            );
            self.host_shots.extend(
                events
                    .authorized_shots
                    .iter()
                    .map(|open| (open.shot.shot_id.client_tick(), open.shot.range)),
            );
            self.host_corrections.extend(
                events
                    .rejected_remote_projectile_fires
                    .iter()
                    .map(|rejection| rejection.shot_id.client_tick()),
            );
        }
        let answers =
            attack_mode_acknowledgements(&self.host.borrow(), &self.owners, &mut self.queues);
        let arrival = self.step + self.latency;
        for (client, acknowledgement) in answers {
            assert_eq!(client, CLIENT);
            self.downlink
                .push_back((arrival, Down::Acknowledged(acknowledgement)));
        }
        self.send_tuning_if_changed(arrival);
    }

    /// The host's whole-payload dedupe: any change, its own applied modes
    /// included, resends every row.
    fn send_tuning_if_changed(&mut self, arrival: u32) {
        let payload = crate::tuning_payload_for_pawn(
            &self.host.borrow(),
            self.host_pawn,
            &self.host_descriptors,
            None,
            &environment(),
            &[],
            0,
        );
        if self.last_tuning.as_ref() != Some(&payload) {
            self.last_tuning = Some(payload.clone());
            self.downlink
                .push_back((arrival, Down::Tuning(Box::new(payload))));
        }
    }

    /// A host hot reload of the rifle to list `modes`: the host's interning
    /// keeps every number, and the live instance is refreshed in place.
    fn host_reload_rifle(&mut self, modes: &[&str]) {
        let mut descriptor = rifle(modes, 0);
        self.host_numbers.stamp(&mut descriptor);
        let validated = descriptor.validate().unwrap();
        let weapon = self.host_weapon(0);
        let mut host = self.host.borrow_mut();
        let mut component = host
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        component.refresh_from_descriptor(&validated);
        host.set_component(weapon, component).unwrap();
        for descriptor in &mut self.host_descriptors {
            if descriptor.canonical_name.as_deref() == Some("rifle") {
                descriptor.weapon = Some(validated.clone());
            }
        }
    }

    fn shots_agree(&self) {
        assert!(!self.client_shots.is_empty(), "the owner fired");
        assert_eq!(
            self.host_shots, self.client_shots,
            "host and owner fire the same shots, in the same modes, on the same client ticks"
        );
    }

    fn modes_agree(&self, slot: u8, expected: &str) {
        assert_eq!(
            self.client_mode(slot).as_deref(),
            Some(expected),
            "owner mode"
        );
        assert_eq!(self.host_mode(slot).as_deref(), Some(expected), "host mode");
        assert!(
            !self.selections.is_pending(),
            "the owner's presses are answered"
        );
    }
}

fn spawn_weapon(
    registry: &mut EntityRegistry,
    descriptor: &WeaponDescriptor,
    name: &str,
) -> EntityId {
    let weapon = registry.spawn(Transform::default());
    registry
        .set_component(
            weapon,
            WeaponComponent::from_descriptor_with_canonical(
                &descriptor.clone().validate().unwrap(),
                Some(name),
            ),
        )
        .unwrap();
    registry
        .set_component(
            weapon,
            DescriptorProvenance {
                canonical_name: name.to_string(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::DefaultWeapon,
            },
        )
        .unwrap();
    weapon
}

/// Apply mode `index` on the host's `weapon`, as the host's own play would.
fn host_apply_mode(host: &mut EntityRegistry, weapon: EntityId, index: u8) {
    let mut component = host
        .get_component::<WeaponComponent>(weapon)
        .unwrap()
        .clone();
    assert!(component.apply_attack_mode(index));
    host.set_component(weapon, component).unwrap();
}

fn mode_name(weapon: &WeaponComponent) -> Option<String> {
    weapon
        .attack_mode(weapon.applied_mode)
        .map(|(_, mode)| mode.name.to_string())
}

const ALL: [&str; 4] = ["semi", "burst", "long", "charge"];

// N1 rapid select→fire, and N6: a selection, then a start on the next client
// tick, fires the new mode on the host and in prediction, under delay.
#[test]
fn start_after_selection_fires_the_new_mode_under_delay() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 4);
    rig.run(&[select(1), fire()]);
    rig.settle();
    assert_eq!(
        rig.client_shots
            .iter()
            .map(|shot| shot.1)
            .collect::<Vec<_>>(),
        [50.0; 3],
        "burst: three shots at half reach"
    );
    rig.shots_agree();
    rig.modes_agree(0, "burst");

    // Under a cadence hold: a start pressed while the previous recovers, right
    // after a selection, fires the new mode once the host's lane admits it.
    let mut rig = Rig::new(&ALL, &ALL, 0, 4);
    rig.run(&[fire(), select(2), fire()]);
    rig.settle();
    rig.shots_agree();
    rig.modes_agree(0, "long");
}

// N1: a press during a burst leaves the burst's remaining shots in burst; the
// next start fires the new mode.
#[test]
fn mode_convergence_press_during_a_burst() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 3);
    rig.run(&[select(1), fire(), IDLE, select(2)]);
    for _ in 0..24 {
        rig.tick(IDLE);
    }
    rig.run(&[fire()]);
    rig.settle();
    let reaches: Vec<f32> = rig.client_shots.iter().map(|shot| shot.1).collect();
    assert_eq!(reaches, [50.0, 50.0, 50.0, 200.0]);
    rig.shots_agree();
    rig.modes_agree(0, "long");
}

// N1, O7: a selection during a primary charge, then its release, fires the
// charge's captured action on host and owner.
#[test]
fn mode_convergence_charge_release_keeps_its_capture() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 3);
    rig.run(&[select(3), fire()]);
    rig.run(
        &[Input {
            fire: Fire::Hold,
            ..Input::default()
        }; 6],
    );
    rig.run(&[
        Input {
            select: Some(0),
            fire: Fire::Hold,
            ..Input::default()
        },
        Input {
            fire: Fire::Hold,
            ..Input::default()
        },
        Input {
            fire: Fire::Release,
            ..Input::default()
        },
    ]);
    rig.settle();
    assert_eq!(
        rig.client_shots
            .iter()
            .map(|shot| shot.1)
            .collect::<Vec<_>>(),
        [300.0],
        "the release fires the charge mode's captured shot"
    );
    rig.shots_agree();
    rig.modes_agree(0, "semi");
}

// N1, N2 (O1): several selections before the host processes any; the owner's
// mode never returns to an earlier value while answers to older presses land,
// and both settle on the newest.
#[test]
fn mode_convergence_several_selections_before_the_host_processes_them() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 6);
    rig.run(&[
        select(1),
        select(2),
        Input {
            next: 1,
            ..Input::default()
        },
        select(1),
    ]);
    let pressed = rig.client_modes.len();
    rig.run(&[IDLE, fire()]);
    rig.settle();
    assert!(
        rig.client_modes[pressed - 1..]
            .iter()
            .all(|mode| mode.as_deref() == Some("burst")),
        "the owner never rewinds: {:?}",
        rig.client_modes
    );
    rig.shots_agree();
    rig.modes_agree(0, "burst");
}

// N1: a retransmitted command delivers its press once and fires nothing twice.
#[test]
fn mode_convergence_duplicated_press_applies_once() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 2);
    rig.duplicate_uplink = true;
    rig.run(&[
        Input {
            next: 1,
            ..Input::default()
        },
        fire(),
    ]);
    rig.settle();
    rig.shots_agree();
    rig.modes_agree(0, "burst");
}

// N1: a press the host ignores, its instance no longer listing the mode, leaves
// host and owner on the host's mode once answered.
#[test]
fn mode_convergence_ignored_press_settles_on_the_hosts_mode() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 4);
    rig.run(&[select(1), fire()]);
    rig.settle();
    // The host drops `long` from its rifle; the owner selects it before the
    // resend lands.
    rig.host_reload_rifle(&["semi", "burst", "charge"]);
    rig.run(&[select(2)]);
    assert_eq!(rig.client_mode(0).as_deref(), Some("long"));
    rig.settle();
    rig.modes_agree(0, "burst");
    rig.run(&[fire()]);
    rig.settle();
    rig.shots_agree();
}

// N1 admission repair and differing local content, V3 (O19): a joiner whose
// own content lists the rifle's modes in another order, under other numbers,
// after a host hot reload that removed one mode and added another, starts in
// the host's mode and selects each listed mode by index through the host's
// numbers.
#[test]
fn late_joiner_selects_through_host_numbers() {
    let mut rig = Rig::new(&ALL, &["long", "semi", "spare"], 0, 3);
    // The host's own play before the join leaves its rifle in `long`.
    let weapon = rig.host_weapon(0);
    host_apply_mode(&mut rig.host.borrow_mut(), weapon, 2);
    rig.host_reload_rifle(&["semi", "long", "spare", "burst"]);
    // Re-join: a fresh owner installs the reloaded host's tuning.
    let late = Rig::rejoin(rig);
    let mut rig = late;
    rig.modes_agree(0, "long");
    for (index, name, reach) in [(0, "semi", 100.0), (2, "spare", 400.0), (3, "burst", 50.0)] {
        rig.run(&[select(index), fire()]);
        rig.settle();
        rig.modes_agree(0, name);
        assert_eq!(rig.client_shots.first().map(|shot| shot.1), Some(reach));
        rig.shots_agree();
        rig.client_shots.clear();
        rig.host_shots.clear();
    }
}

impl Rig {
    /// The owner of `rig` replaced by a fresh joiner with the same content,
    /// joining through the host's current tuning.
    fn rejoin(rig: Rig) -> Rig {
        let mut client = EntityRegistry::new();
        let client_pawn = client.spawn(Transform::default());
        client
            .set_component(
                client_pawn,
                crate::predict_reconcile_harness_test_fixtures::component(),
            )
            .unwrap();
        let mut late = Rig {
            client,
            client_pawn,
            queues: HostCommandQueues::new(),
            selections: ClientAttackModeSelections::default(),
            uplink: VecDeque::new(),
            downlink: VecDeque::new(),
            last_tuning: None,
            held: None,
            client_shots: Vec::new(),
            host_shots: Vec::new(),
            host_corrections: Vec::new(),
            client_modes: Vec::new(),
            ..rig
        };
        late.send_tuning_if_changed(late.step);
        late.deliver_downlink();
        late
    }
}

// N1 re-materialization: the host's slot takes another instance of the same
// rifle, in another mode; the owner adopts that instance's mode, fires it with
// no correction, and keeps its own selections on it afterwards.
#[test]
fn mode_convergence_reacquired_instance_adopts_the_hosts_mode() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 3);
    rig.run(&[select(1)]);
    rig.settle();
    let replacement = {
        let mut host = rig.host.borrow_mut();
        let descriptor = weapon_of(&rig.host_descriptors, "rifle");
        let weapon = spawn_weapon(&mut host, &descriptor, "rifle");
        host_apply_mode(&mut host, weapon, 2);
        let mut inventory = host
            .get_component::<Inventory>(rig.host_pawn)
            .unwrap()
            .clone();
        let old = inventory.wieldables[0].replace(weapon).unwrap();
        host.set_component(rig.host_pawn, inventory).unwrap();
        host.despawn(old).unwrap();
        weapon
    };
    assert_eq!(rig.host_weapon(0), replacement);
    rig.settle();
    rig.modes_agree(0, "long");
    rig.run(&[fire()]);
    rig.settle();
    assert_eq!(rig.client_shots.last().map(|shot| shot.1), Some(200.0));
    rig.shots_agree();
}

// N1 tick wrap: selections and a switch hold stamped across the client clock's
// wrap converge, and the hold admits the next start on the same tick on both.
#[test]
fn mode_convergence_across_the_tick_wrap() {
    let mut rig = Rig::with_clock(&ALL, &ALL, 100, 3, u32::MAX - 3);
    rig.run(&[select(2)]);
    rig.run(&[fire(); 10]);
    rig.settle();
    rig.shots_agree();
    rig.modes_agree(0, "long");
}

// N1 session replacement: a pending press leaves with its session; the owner
// of the replacement session starts on the host's mode with nothing pending.
#[test]
fn mode_convergence_session_replacement_drops_the_pending_press() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 5);
    rig.run(&[select(1)]);
    assert!(rig.selections.is_pending());
    let mut rig = Rig::rejoin(rig);
    assert!(!rig.selections.is_pending());
    rig.modes_agree(0, "semi");
    rig.run(&[fire()]);
    rig.settle();
    rig.shots_agree();
}

// N3 (O2): switching between two weapons under delay never gives the incoming
// weapon the outgoing weapon's mode, on the owner or in its next start.
#[test]
fn switch_under_delay_keeps_each_weapons_mode() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 5);
    rig.run(&[
        select(2),
        Input {
            slot: Some(1),
            fire: Fire::Press,
            ..Input::default()
        },
    ]);
    rig.settle();
    assert_eq!(
        rig.client_shots
            .iter()
            .map(|shot| shot.1)
            .collect::<Vec<_>>(),
        [30.0]
    );
    rig.shots_agree();
    rig.modes_agree(0, "long");
    rig.run(&[Input {
        slot: Some(0),
        fire: Fire::Press,
        ..Input::default()
    }]);
    rig.settle();
    assert_eq!(rig.client_shots.last().map(|shot| shot.1), Some(200.0));
    rig.shots_agree();
}

// P3 (O4): a selection pressed on a switch's tick, with a zero and a positive
// lower time, and one pressed while lowering change the same rifle on host and
// owner: the one the owner's equip tick leaves firing, which the host binds
// through the command's firing slot. A zero lower completes on the switch tick,
// ahead of the owner's selection, so the incoming rifle takes it; a positive
// one leaves the outgoing rifle firing until it lowers. The other rifle keeps
// its mode.
#[test]
fn selection_on_a_switch_tick_changes_the_same_instance_on_host_and_owner() {
    for lower_ms in [0, 100] {
        let mut rig = Rig::new(&ALL, &ALL, 0, 3);
        {
            let mut host = rig.host.borrow_mut();
            let second = spawn_weapon(
                &mut host,
                &weapon_of(&rig.host_descriptors, "rifle"),
                "rifle",
            );
            let mut inventory = host
                .get_component::<Inventory>(rig.host_pawn)
                .unwrap()
                .clone();
            inventory.wieldables[2] = Some(second);
            for weapon in [inventory.wieldables[0].unwrap(), second] {
                let mut component = host
                    .get_component::<WeaponComponent>(weapon)
                    .unwrap()
                    .clone();
                component.lower_ms = lower_ms;
                host.set_component(weapon, component).unwrap();
            }
            host.set_component(rig.host_pawn, inventory).unwrap();
        }
        rig.settle();
        rig.client_equip = true;
        let (changed, other, expected) = if lower_ms == 0 {
            (2, 0, "long")
        } else {
            (0, 2, "burst")
        };
        rig.run(&[Input {
            select: Some(2),
            slot: Some(2),
            ..Input::default()
        }]);
        assert_eq!(rig.slot, changed, "lowerMs {lower_ms}: the firing slot");
        if lower_ms > 0 {
            rig.run(&[select(1)]);
            assert_eq!(rig.slot, 0, "still lowering");
        }
        rig.settle();
        assert_eq!(rig.slot, 2, "lowerMs {lower_ms}: the switch completes");
        rig.modes_agree(changed, expected);
        assert_eq!(
            rig.client_mode(other).as_deref(),
            Some("semi"),
            "lowerMs {lower_ms}: the owner's other rifle keeps its mode"
        );
        assert_eq!(
            rig.host_mode(other).as_deref(),
            Some("semi"),
            "lowerMs {lower_ms}: the host's other rifle keeps its mode"
        );
    }
}

// P6 (O13): with a switch delay, a press the host applies late is held from
// the press's client tick on both: the first admitted start lands on the same
// client tick on host and owner.
#[test]
fn late_applied_selection_holds_to_the_press_tick() {
    let mut rig = Rig::new(&ALL, &ALL, 250, 4);
    rig.run(&[select(1), fire(), fire(), fire()]);
    rig.run(&[fire(); 20]);
    rig.settle();
    let hold = crate::sim::wieldable_equip_ticks(250, DT);
    assert_eq!(
        rig.client_shots.first().map(|shot| shot.0),
        Some(rig.client_base + hold),
        "the first start lands where the hold from the press ends"
    );
    rig.shots_agree();
}

// I5 (O22): a selection the owner pressed while it could fire, which the host
// applies after downing the pawn behind a burst, applies; both settle on it.
#[test]
fn host_applies_selection_after_downing_behind_a_burst() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 4);
    rig.run(&[select(1), fire(), IDLE, select(2)]);
    let mut health = HealthComponent::from_descriptor(&postretro_foundation::HealthDescriptor {
        max: 100.0,
        hitbox: None,
        zone_multipliers: Default::default(),
        ..Default::default()
    });
    health.current = 0.0;
    rig.host
        .borrow_mut()
        .set_component(rig.host_pawn, health)
        .unwrap();
    rig.settle();
    rig.modes_agree(0, "long");
}

// B1 (O10): more presses than the lane retains leave host and owner on one
// mode within a round trip, and the next press converges the host.
#[test]
fn selection_overflow_converges_on_the_next_press() {
    const BOUND: usize = crate::activation_edges::MAX_RETAINED_ACTIVATION_EDGES;
    let mut rig = Rig::new(&ALL, &ALL, 0, 3);
    // The host reads nothing while the owner presses past the bound, then
    // drains the whole backlog.
    rig.host_paused = true;
    rig.latency = 0;
    rig.run(&vec![
        Input {
            next: 1,
            ..Input::default()
        };
        BOUND + 6
    ]);
    assert_eq!(
        rig.client_mode(0).as_deref(),
        Some("long"),
        "70 steps from semi"
    );
    rig.host_paused = false;
    rig.latency = 3;
    // The host drains the bound, one retained press a tick; its last delivery
    // answers every press it observed, the dropped ones included, and the owner
    // settles a round trip later.
    let mut waited = 0;
    while rig.selections.is_pending() {
        rig.tick(IDLE);
        waited += 1;
        assert!(
            waited <= BOUND as u32 + 2 * rig.latency + 2,
            "the owner settles within the drain and a round trip"
        );
    }
    assert_eq!(
        rig.client_mode(0),
        rig.host_mode(0),
        "one mode once answered"
    );
    assert_eq!(
        rig.host_mode(0).as_deref(),
        Some("semi"),
        "the host applied the 64 retained presses, 64 steps from semi; the owner, \
         predicting 70, settled on it"
    );
    rig.run(&[select(3)]);
    rig.settle();
    rig.modes_agree(0, "charge");
}

// N8 (O26): a hitscan weapon's projectile-mode shot the host finds empty gets
// the owner the prompt projectile-fire correction a projectile weapon's shot
// gets; a hitscan-mode shot it finds empty sends none.
#[test]
fn refused_projectile_mode_shot_is_corrected_promptly() {
    let modes = ["semi", "lob"];
    let mut rig = Rig::new(&modes, &modes, 0, 3);
    {
        // The host's pawn has an eye to launch from; its rifle has run dry
        // where the owner still holds rounds.
        let mut host = rig.host.borrow_mut();
        host.set_component(
            rig.host_pawn,
            crate::predict_reconcile_harness_test_fixtures::component(),
        )
        .unwrap();
        let weapon = host
            .get_component::<Inventory>(rig.host_pawn)
            .unwrap()
            .wieldables[0]
            .unwrap();
        let mut component = host
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        component.magazine = 0;
        host.set_component(weapon, component).unwrap();
    }
    rig.run(&[select(1), fire()]);
    rig.settle();
    assert_eq!(rig.client_shots.len(), 1, "the owner predicted the lob");
    assert!(rig.host_shots.is_empty());
    assert_eq!(rig.host_corrections, [rig.client_base + 1]);

    rig.run(&[select(0), fire()]);
    rig.settle();
    assert_eq!(
        rig.client_shots.len(),
        2,
        "the owner predicted the semi shot"
    );
    assert_eq!(
        rig.host_corrections.len(),
        1,
        "a hitscan-mode refusal takes the declaration-time verdict path"
    );
}

// V4 (O27): a host hot reload removing the mode the owner's rifle is in leaves
// host and owner on the default, the owner's next start firing it with no
// correction; a selection into a still-listed mode pending across the reload
// applies on both.
#[test]
fn reload_removing_the_applied_mode_falls_back_on_both() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 3);
    rig.run(&[select(2)]);
    rig.settle();
    rig.modes_agree(0, "long");
    rig.host_reload_rifle(&["semi", "burst", "charge"]);
    assert_eq!(rig.host_mode(0).as_deref(), Some("semi"));
    rig.settle();
    rig.modes_agree(0, "semi");
    rig.run(&[fire()]);
    rig.settle();
    assert_eq!(rig.client_shots.last().map(|shot| shot.1), Some(100.0));
    rig.shots_agree();

    let mut rig = Rig::new(&ALL, &ALL, 0, 3);
    rig.run(&[select(1)]);
    rig.host_reload_rifle(&["semi", "burst", "charge"]);
    rig.settle();
    rig.modes_agree(0, "burst");
}

#[path = "attack_mode_carry_harness_test.rs"]
mod carry;
