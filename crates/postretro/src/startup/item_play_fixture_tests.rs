//! One player at the host of an installed level, who walks, shoots, presses
//! buttons and is asked what they hold.
//! See: context/lib/testing_guide.md

use postretro_entities::reactions::system_commands::SystemReactionCommand;
use postretro_entities::{AmmoReserve, ComponentKind, EntityId, SlotValue, Transform};
use postretro_foundation::Seat;
use postretro_scripting_core::ui::expressions::retain_trees_with_bound_expressions;
use postretro_sim::weapon::FireButtonState;
use postretro_ui::modal_stack::ScopeTier;

use super::item_level_fixture_tests::{AWAY, carried, health, holds, point, stand_on};
use super::level_host::Level;
use super::lifecycle::menu_ask_tests::press_at;

const SEAT: Seat = Seat(0);

pub(super) struct Play {
    pub(super) level: Level,
}

impl Play {
    /// Seat the level's player, with the mod's menus at hand.
    pub(super) fn in_level(mut level: Level) -> Self {
        let ctx = level.ctx.clone();
        ctx.registry.borrow_mut().bind_pawn_seat(level.pawn, SEAT);
        let session = level.app.session.as_mut().unwrap();
        let trees = session
            .scripting
            .script_runtime
            .mod_manifest()
            .unwrap()
            .ui_trees
            .clone();
        session.modal_stack.register_script_trees(
            retain_trees_with_bound_expressions(trees, &ctx),
            ScopeTier::Mod,
        );
        level.run(5);
        Self { level }
    }

    /// Stand at `at` for a moment.
    pub(super) fn go(&mut self, at: [i32; 2]) {
        stand_on(&self.level, at);
        self.level.run(2);
    }

    /// Leave for where nothing lies, then stand at `at`.
    pub(super) fn come_back_to(&mut self, at: [i32; 2]) {
        self.go(AWAY);
        self.go(at);
    }

    pub(super) fn press_use(&mut self) {
        self.level.use_pressed = true;
        self.level.frame();
    }

    pub(super) fn lies_at(&self, tag: &str) -> bool {
        holds(&self.level, point(&self.level, tag))
    }

    pub(super) fn health(&self) -> f32 {
        health(&self.level)
    }

    pub(super) fn hold(&self, resource: &str, count: u32) {
        let mut registry = self.level.ctx.registry.borrow_mut();
        let pawn = self.level.pawn;
        let mut reserve = registry.get_component::<AmmoReserve>(pawn).unwrap().clone();
        reserve.set_exact(resource, count);
        registry.set_component(pawn, reserve).unwrap();
    }

    pub(super) fn counts<const N: usize>(&self, resources: [&str; N]) -> [u32; N] {
        resources.map(|resource| carried(&self.level, resource))
    }

    /// The player's own value of `name`, or everyone's where it is shared.
    pub(super) fn slot(&self, name: &str) -> f32 {
        let table = self.level.ctx.slot_table.borrow();
        let record = table.get(name).unwrap();
        let value = if record.schema.per_owner {
            record.per_seat_value(SEAT)
        } else {
            record.value.as_ref()
        };
        match value {
            Some(SlotValue::Number(value)) => *value,
            other => panic!("`{name}` is {other:?}"),
        }
    }

    pub(super) fn set_slot(&self, name: &str, value: f32) {
        let mut table = self.level.ctx.slot_table.borrow_mut();
        let record = table.get_mut(name).unwrap();
        if record.schema.per_owner {
            record.set_per_seat_value(SEAT, SlotValue::Number(value));
        } else {
            record.write_value(Some(SlotValue::Number(value)));
        }
    }

    /// Press fire once.
    pub(super) fn shoot(&mut self) {
        self.level.fire_button = FireButtonState {
            pressed: true,
            active: true,
        };
        self.level.frame();
        self.level.fire_button = FireButtonState::default();
    }

    /// Press the button `id` of the menu `tree`, and let the host answer.
    pub(super) fn press_button(&mut self, tree: &str, id: &str) {
        let session = self.level.app.session.as_mut().unwrap();
        session
            .scripting
            .player_hud_state
            .tick_for_role_and_report_sampled_weapon(false, None);
        press_at(&mut self.level.app, tree, id);
        self.level.frame();
    }

    pub(super) fn menu(&self) -> Option<String> {
        let stack = &self.level.app.session.as_ref().unwrap().modal_stack;
        stack.active_name().map(str::to_owned)
    }

    /// The sounds asked for since the last look, for whoever hears them.
    pub(super) fn sounds(&self) -> Vec<String> {
        let asked = self.level.ctx.system_commands.take_ordered();
        asked
            .into_iter()
            .filter_map(|(_, command)| match command {
                SystemReactionCommand::PlaySound { sound, .. } => Some(sound),
                _ => None,
            })
            .collect()
    }

    /// How high the door tagged `tag` stands, in metres.
    pub(super) fn door_height(&self, tag: &str) -> f32 {
        let registry = self.level.ctx.registry.borrow();
        let doors: Vec<EntityId> = registry
            .query_by_component_and_tag(ComponentKind::KinematicMover, Some(tag))
            .map(|(id, _)| id)
            .collect();
        let [door] = doors[..] else {
            panic!("one door tagged `{tag}`, not {}", doors.len());
        };
        registry
            .get_component::<Transform>(door)
            .unwrap()
            .position
            .y
    }
}
