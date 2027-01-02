//! A player at the keys, a teammate to revive, and things to press for, over
//! whole Running frames.

use std::collections::BTreeMap;

use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::{InventoryDescriptor, WhenFull};
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::slot_table::SlotValue;
use postretro_entities::{
    EntityId, EntityTypeDescriptor, LifeStatesDescriptor, ScriptCtx, TouchMode, Transform,
    TriggerActivation, TriggerCommand, TriggerFireMode, TriggerVolumeComponent,
};
use postretro_foundation::{
    Assistable, LifeStateProfile, NumberOrIr, PlayerMovementComponent, Seat, TouchableDescriptor,
    WeaponDescriptor,
};
use winit::keyboard::KeyCode;

use super::offscreen_frame::OffscreenFrame;
use super::tapped_triggers_tests::{armed, charged_blade};
use crate::App;
use crate::collision::CollisionWorld;
use crate::input::{AuthorBinding, AuthorLayer, Command, DeviceClass, PhysicalInput, PlayerLayer};
use crate::startup::LoopExit;

/// How far from a player an item can be taken.
const REACH: f32 = 3.0;
/// How long a teammate takes to revive: long enough that no test finishes one.
const REVIVE_MS: f32 = 10_000.0;
/// Time between two frames, as the input layer counts it.
const FRAME_S: f64 = 1.0 / 60.0;

struct NoExit;

impl LoopExit for NoExit {
    fn exit(&self) {
        panic!("nothing leaves the game");
    }
}

pub(super) struct Scene {
    pub(super) app: App,
    pub(super) ctx: ScriptCtx,
    pub(super) player: EntityId,
    pub(super) teammate: EntityId,
    now: f64,
}

fn bare(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        canonical_name: Some(name.into()),
        ghost: false,
        faction: None,
        tolerance: None,
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        life_states: None,
        equipment: None,
        arms: None,
    }
}

fn touchable(label: Option<&str>) -> Option<TouchableDescriptor> {
    Some(TouchableDescriptor {
        mode: TouchMode::Press,
        radius: REACH,
        label: label.map(str::to_string),
        ..TouchableDescriptor::default()
    })
}

fn provenance(name: &str) -> DescriptorProvenance {
    DescriptorProvenance {
        canonical_name: name.into(),
        owned_components: Default::default(),
        map_overrides: Default::default(),
        spawn_path: DescriptorSpawnPath::MapPlacement,
    }
}

/// Ground to put a weapon down on.
fn floor_at(y: f32) -> CollisionWorld {
    let corner = |x, z| Vec3::new(x, y, z);
    CollisionWorld::from_triangles_for_test(
        vec![
            corner(-20.0, -20.0),
            corner(20.0, -20.0),
            corner(-20.0, 20.0),
            corner(20.0, 20.0),
        ],
        vec![[0, 2, 1], [1, 2, 3]],
    )
}

impl Scene {
    /// The player has `slots` weapon slots, all of them full. The teammate, up
    /// and well, is a metre off. There are two weapons, one of them labelled,
    /// and a `medkit` that always has something to give.
    pub(super) fn new(when_full: WhenFull, slots: u8) -> Self {
        let mut app = armed(charged_blade(), None).0;
        app.collision_world = floor_at(-1.25);
        let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
        let player = crate::followed_player_pawn(&ctx.registry.borrow()).expect("a player");
        let blade: WeaponDescriptor = serde_json::from_value(charged_blade()).unwrap();
        let body = EntityTypeDescriptor {
            inventory: Some(InventoryDescriptor {
                when_full,
                ..InventoryDescriptor::default()
            }),
            life_states: Some(LifeStatesDescriptor {
                initial: "alive".into(),
                states: BTreeMap::from([
                    ("alive".into(), LifeStateProfile::default()),
                    (
                        "down".into(),
                        LifeStateProfile {
                            use_enabled: false,
                            touch: false,
                            assistable: Some(Assistable {
                                radius: NumberOrIr::Literal(2.0),
                                hold_ms: NumberOrIr::Literal(REVIVE_MS),
                            }),
                            ..Default::default()
                        },
                    ),
                ]),
                rejoin: Default::default(),
                npc_states: Default::default(),
                state_ids: Default::default(),
                table_revision: 0,
            }),
            ..bare("player")
        };
        let weapon = |name: &str, label: Option<&str>| EntityTypeDescriptor {
            weapon: Some(blade.clone()),
            touchable: touchable(label),
            ..bare(name)
        };
        let medkit = EntityTypeDescriptor {
            touchable: touchable(None),
            ..bare("medkit")
        };
        ctx.data_registry.borrow_mut().replace_entity_types(vec![
            body,
            weapon("sabre", None),
            weapon("axe", Some("Fire Axe")),
            medkit,
        ]);
        let teammate = {
            let mut registry = ctx.registry.borrow_mut();
            let movement = registry
                .get_component::<PlayerMovementComponent>(player)
                .unwrap()
                .clone();
            let teammate = registry.spawn(Transform {
                position: Vec3::X,
                ..Transform::default()
            });
            registry.set_component(teammate, movement).unwrap();
            for (seat, pawn) in [player, teammate].into_iter().enumerate() {
                registry.set_component(pawn, provenance("player")).unwrap();
                registry.bind_pawn_seat(pawn, Seat(seat as u16));
            }
            teammate
        };
        let mut scene = Self {
            app,
            ctx,
            player,
            teammate,
            now: 0.0,
        };
        let mut inventory = Inventory {
            max_slots: slots,
            ..Inventory::default()
        };
        for slot in &mut inventory.wieldables[..usize::from(slots)] {
            let held = scene.place("sabre", Vec3::ZERO);
            let mut registry = scene.ctx.registry.borrow_mut();
            registry
                .remove_component::<TouchableComponent>(held)
                .unwrap();
            *slot = Some(held);
        }
        scene
            .ctx
            .registry
            .borrow_mut()
            .set_component(player, inventory)
            .unwrap();
        for pawn in [player, teammate] {
            scene.enter(pawn, "alive");
        }
        let session = scene.app.session.as_mut().unwrap();
        session.assist_state.rebind(&scene.ctx);
        scene.frames(2);
        scene
    }

    /// `at`, raised to where the player's eye is.
    pub(super) fn at_eye_height(&self, at: Vec3) -> Vec3 {
        let registry = self.ctx.registry.borrow();
        let position = registry.get_component::<Transform>(self.player).unwrap();
        let movement = registry.get_component::<PlayerMovementComponent>(self.player);
        at.with_y(position.position.y + movement.unwrap().capsule.eye_height)
    }

    pub(super) fn enter(&mut self, pawn: EntityId, state: &str) {
        postretro_sim::life_state_commands::set_life_state(
            &self.ctx,
            &mut self.ctx.registry.borrow_mut(),
            &[pawn],
            state,
        );
    }

    /// The teammate goes down, or is up again, and a frame shows it.
    pub(super) fn teammate_is(&mut self, state: &str) {
        self.enter(self.teammate, state);
        self.frames(2);
    }

    pub(super) fn place(&mut self, name: &str, at: Vec3) -> EntityId {
        let data = self.ctx.data_registry.borrow();
        let descriptor = data
            .entities
            .iter()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
            .unwrap();
        let mut registry = self.ctx.registry.borrow_mut();
        let item = registry.spawn(Transform {
            position: at,
            ..Transform::default()
        });
        registry.set_component(item, provenance(name)).unwrap();
        let touchable = TouchableComponent::from_descriptor(descriptor.touchable.as_ref().unwrap());
        registry.set_component(item, touchable).unwrap();
        if let Some(weapon) = &descriptor.weapon {
            registry
                .set_component(item, WeaponComponent::from_descriptor(weapon))
                .unwrap();
        }
        item
    }

    /// Stand everybody in a use trigger, which shows that it fired until the
    /// next tick.
    pub(super) fn place_switch(&mut self) -> EntityId {
        let mut registry = self.ctx.registry.borrow_mut();
        let switch = registry.spawn(Transform::default());
        let volume = TriggerVolumeComponent::new(
            TriggerActivation::Use,
            String::new(),
            String::new(),
            String::new(),
            TriggerCommand::Start,
            TriggerFireMode::Once,
            0.0,
            true,
        );
        registry.set_component(switch, volume).unwrap();
        let session = self.app.session.as_mut().unwrap();
        session.trigger_volume_bridge.insert_for_test(
            switch,
            Vec3::splat(-10.0),
            Vec3::splat(10.0),
        );
        switch
    }

    pub(super) fn worked(&self, switch: EntityId) -> bool {
        let registry = self.ctx.registry.borrow();
        registry
            .get_component::<TriggerVolumeComponent>(switch)
            .unwrap()
            .latched
    }

    pub(super) fn author_binds(&mut self, rows: &[(Command, AuthorBinding)]) {
        let mut author = AuthorLayer::default();
        for &(command, binding) in rows {
            author.manifest_order.push(command);
            author
                .defaults
                .entry((command, DeviceClass::of(binding.input)))
                .or_default()
                .push(binding);
        }
        let session = self.app.session.as_mut().unwrap();
        session.bindings.set_author_layer(author);
        self.frames(1);
    }

    pub(super) fn player_binds(&mut self, command: Command, input: PhysicalInput) {
        let rows = [((command, DeviceClass::of(input)), vec![Some(input)])];
        let rows = rows.into_iter().collect();
        let session = self.app.session.as_mut().unwrap();
        session.bindings.set_player_layer(PlayerLayer { rows });
        self.frames(1);
    }

    /// Put `input` down or let it go, as its device does.
    pub(super) fn set(&mut self, input: PhysicalInput, down: bool) {
        let session = self.app.session.as_mut().unwrap();
        session.input_system.stop_clock_at(self.now);
        match input {
            PhysicalInput::Key(key) => {
                session.device_family.note_keyboard_mouse();
                session.input_system.handle_keyboard_event(key, down);
            }
            PhysicalInput::GamepadButton(button) => {
                session.device_family.note_pad(None);
                session
                    .input_system
                    .handle_gamepad_button_event(button, down, 0.0);
            }
            other => panic!("no such device here: {other:?}"),
        }
    }

    pub(super) fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.now += FRAME_S;
            self.app
                .session
                .as_mut()
                .unwrap()
                .input_system
                .stop_clock_at(self.now);
            OffscreenFrame::owing(&mut self.app, 1).play(&mut self.app, &NoExit);
        }
    }

    /// Press `input`, let it go `held_s` later, and let that be seen.
    pub(super) fn tap(&mut self, input: PhysicalInput, held_s: f64) {
        self.set(input, true);
        self.frames_until(self.now + held_s);
        self.set(input, false);
        self.frames(2);
    }

    /// Frames to a time, and one exactly at it.
    pub(super) fn frames_until(&mut self, at: f64) {
        while self.now + FRAME_S < at {
            self.frames(1);
        }
        self.now = at - FRAME_S;
        self.frames(1);
    }

    pub(super) fn wait(&mut self, seconds: f64) {
        self.frames_until(self.now + seconds);
    }

    /// Whether the player is reviving somebody.
    pub(super) fn reviving(&self) -> bool {
        let session = self.app.session.as_ref().unwrap();
        let helper = session.assist_state.helper(self.player);
        helper.is_some_and(|helper| helper.progress.progress > 0)
    }

    pub(super) fn carried(&self) -> Vec<EntityId> {
        let registry = self.ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(self.player).unwrap();
        inventory.wieldables.iter().flatten().copied().collect()
    }

    /// Whether `item` still lies there to take.
    pub(super) fn lies(&self, item: EntityId) -> bool {
        let registry = self.ctx.registry.borrow();
        registry.get_component::<TouchableComponent>(item).is_ok()
    }

    pub(super) fn slot(&self, name: &str) -> SlotValue {
        let slots = self.ctx.slot_table.borrow();
        let record = slots.get(name).unwrap_or_else(|| panic!("no `{name}`"));
        record.value.clone().unwrap_or_else(|| panic!("`{name}`"))
    }

    pub(super) fn text(&self, name: &str) -> String {
        match self.slot(name) {
            SlotValue::String(text) | SlotValue::Enum(text) => text,
            other => panic!("`{name}` is {other:?}"),
        }
    }

    pub(super) fn number(&self, name: &str) -> f32 {
        match self.slot(name) {
            SlotValue::Number(number) => number,
            other => panic!("`{name}` is {other:?}"),
        }
    }

    pub(super) fn flag(&self, name: &str) -> bool {
        self.slot(name) == SlotValue::Boolean(true)
    }
}

pub(super) const KEY_E: PhysicalInput = PhysicalInput::Key(KeyCode::KeyE);
pub(super) const KEY_V: PhysicalInput = PhysicalInput::Key(KeyCode::KeyV);
pub(super) const WEST: PhysicalInput = PhysicalInput::GamepadButton(gilrs::Button::West);
/// A blink of the eye, for a key.
pub(super) const TAP_S: f64 = 0.1;
