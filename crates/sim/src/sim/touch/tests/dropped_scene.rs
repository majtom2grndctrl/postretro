//! Players with full hands, and weapons on the floor around them.

use std::collections::HashMap;

use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::data_descriptors::{InventoryDescriptor, WhenFull};
use postretro_entities::{
    ComponentKind, EntityId, EntityTypeDescriptor, ScriptCtx, TouchMode, Transform,
};
use postretro_foundation::{DroppedWieldables, GiveDescriptor};

use super::super::*;
use super::{
    drop_descriptor, floor_world, non_weapon_descriptor, players, provenance, spawn_give_item,
    spawn_item, spawn_player,
};
use crate::collision::{CollisionWorld, MovingBody};
use crate::scripting::builtins::wieldable_inventory::acquire_wieldable;
use crate::sim::player_life::TriggerStageCapabilities;

/// Far enough that a weapon put down ahead is still within reach.
pub(super) const REACH: f32 = 3.0;
pub(super) const TICK_DT: f32 = 1.0 / 60.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    Use,
    Drop,
    Trade,
}

pub(super) struct Scene {
    pub(super) system: TouchSystem,
    pub(super) ctx: ScriptCtx,
    pub(super) descriptors: Vec<EntityTypeDescriptor>,
    pub(super) pawns: Vec<EntityId>,
    /// Where each pawn looks. Level along -Z at first.
    pub(super) looks: HashMap<EntityId, Look>,
    /// What item points make their items with.
    pub(super) spawns: SpawnContext,
    floor: CollisionWorld,
}

impl Scene {
    /// One player with `slots` slots. Every weapon is a `press` one but the
    /// `auto` named so.
    pub(super) fn new(when_full: WhenFull, slots: u8) -> Self {
        let mut player = non_weapon_descriptor("player", TouchMode::Press, 1.0, Vec::new());
        player.touchable = None;
        player.inventory = Some(InventoryDescriptor {
            when_full,
            ..InventoryDescriptor::default()
        });
        let weapon = |name| drop_descriptor(name, TouchMode::Press, REACH);
        let mut untouchable = weapon("untouchable");
        untouchable.touchable = None;
        let mut scene = Self {
            system: TouchSystem::default(),
            ctx: ScriptCtx::new(),
            descriptors: vec![
                player,
                weapon("pistol"),
                weapon("rifle"),
                weapon("shotgun"),
                drop_descriptor("auto", TouchMode::Auto, REACH),
                untouchable,
            ],
            pawns: Vec::new(),
            looks: HashMap::new(),
            spawns: SpawnContext::default(),
            floor: floor_world(),
        };
        scene.add_player(Vec3::new(0.0, 1.3, 0.0), slots);
        scene
    }

    pub(super) fn set_rule(&mut self, rule: DroppedWieldables) {
        self.ctx.data_registry.borrow_mut().dropped_wieldables = rule;
    }

    pub(super) fn add_player(&mut self, at: Vec3, slots: u8) -> EntityId {
        let mut registry = self.ctx.registry.borrow_mut();
        let pawn = spawn_player(&mut registry, at);
        let inventory = Inventory {
            max_slots: slots,
            ..Inventory::default()
        };
        registry.set_component(pawn, inventory).unwrap();
        registry.set_component(pawn, provenance("player")).unwrap();
        self.pawns.push(pawn);
        self.looks.insert(pawn, (0.0, 0.0));
        pawn
    }

    pub(super) fn descriptor_mut(&mut self, name: &str) -> &mut EntityTypeDescriptor {
        self.descriptors
            .iter_mut()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
            .unwrap()
    }

    pub(super) fn place(&mut self, name: &str, at: Vec3) -> EntityId {
        let mode = self
            .descriptor_mut(name)
            .touchable
            .as_ref()
            .map_or(TouchMode::Press, |touchable| touchable.mode);
        let mut registry = self.ctx.registry.borrow_mut();
        let item = spawn_item(&mut registry, name, at, mode, 7);
        registry
            .set_component(
                item,
                TouchableComponent {
                    mode,
                    radius: REACH,
                },
            )
            .unwrap();
        item
    }

    /// An item that is no weapon, and always has something to give.
    pub(super) fn place_supplies(&mut self, at: Vec3) -> EntityId {
        let supplies = non_weapon_descriptor(
            "supplies",
            TouchMode::Press,
            REACH,
            Vec::<GiveDescriptor>::new(),
        );
        let item = spawn_give_item(&mut self.ctx.registry.borrow_mut(), &supplies, at);
        self.descriptors.push(supplies);
        item
    }

    /// Put a new weapon in `pawn`'s first free slot.
    pub(super) fn give(&mut self, pawn: EntityId, name: &str) -> EntityId {
        let item = self.place(name, Vec3::new(50.0, 1.0, 50.0));
        acquire_wieldable(&mut self.ctx.registry.borrow_mut(), pawn, item).expect("a free slot");
        item
    }

    pub(super) fn tick(&mut self, pressed: &[(EntityId, Press)]) -> TouchTickEvents {
        self.tick_through(pressed, |_| {})
    }

    /// A tick whose triggers do `triggers`.
    pub(super) fn tick_through(
        &mut self,
        pressed: &[(EntityId, Press)],
        triggers: impl FnOnce(&mut EntityRegistry),
    ) -> TouchTickEvents {
        let mut presses = TouchPresses::default();
        for &(pawn, press) in pressed {
            presses.press(
                PlayerId::Local(pawn),
                press == Press::Use,
                press == Press::Drop,
                press == Press::Trade,
            );
        }
        let roster: Vec<_> = self
            .pawns
            .iter()
            .map(|&pawn| (PlayerId::Local(pawn), pawn))
            .collect();
        let roster = players(&roster);
        let mut registry = self.ctx.registry.borrow_mut();
        let capabilities = TriggerStageCapabilities::capture(&registry, &roster);
        let inputs = TouchInputs {
            collision_world: &CombinedCollisionWorld::static_only(&self.floor, MovingBody::Player),
            descriptors: &self.descriptors,
            players: &roster,
            presses: &presses,
            capabilities: &capabilities,
            looks: Looks {
                local: None,
                remote: &self.looks,
            },
            scripts: Some(&self.ctx),
            spawns: Some(&self.spawns),
            tick_dt: TICK_DT,
        };
        self.system.choose(&mut registry, inputs, |_, _, _| false);
        triggers(&mut registry);
        self.system
            .run_authoritative_tick_with_capabilities(&mut registry, inputs)
    }

    pub(super) fn drop_held(&mut self, pawn: EntityId) -> EntityId {
        let held = self.in_hand(pawn).expect("something to drop");
        self.tick(&[(pawn, Press::Drop)]);
        held
    }

    pub(super) fn move_to(&mut self, entity: EntityId, at: Vec3) {
        let mut registry = self.ctx.registry.borrow_mut();
        let transform = Transform {
            position: at,
            ..*registry.get_component::<Transform>(entity).unwrap()
        };
        registry.set_component(entity, transform).unwrap();
    }

    pub(super) fn in_hand(&self, pawn: EntityId) -> Option<EntityId> {
        let registry = self.ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        inventory.active_wieldable()
    }

    pub(super) fn carried(&self, pawn: EntityId) -> Vec<EntityId> {
        let registry = self.ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        inventory.wieldables.iter().flatten().copied().collect()
    }

    /// Whether `item` lies in the world for somebody to take.
    pub(super) fn on_floor(&self, item: EntityId) -> bool {
        is_world_item(&self.ctx.registry.borrow(), item)
    }

    /// Whether the floor lost `item` to nobody.
    pub(super) fn removed(&self, item: EntityId) -> bool {
        self.ctx
            .registry
            .borrow()
            .is_marked_for_end_of_frame_removal(item)
            .unwrap_or(true)
    }

    /// What a press of `use` would take.
    pub(super) fn use_prompt(&self, pawn: EntityId) -> Option<EntityId> {
        let choice = self.system.choice(PlayerId::Local(pawn));
        choice.by_use.map(|choice| choice.item)
    }

    /// What `trade_wieldable` would take for the weapon in hand.
    pub(super) fn trade_prompt(&self, pawn: EntityId) -> Option<EntityId> {
        let choice = self.system.choice(PlayerId::Local(pawn));
        choice
            .by_trade
            .filter(|choice| choice.trades)
            .map(|choice| choice.item)
    }

    pub(super) fn has(&self, item: EntityId, kind: ComponentKind) -> bool {
        self.ctx.registry.borrow().has_component_kind(item, kind) == Ok(true)
    }
}
