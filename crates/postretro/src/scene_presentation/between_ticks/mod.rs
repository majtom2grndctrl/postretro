// Moments between two ticks: a copy of the world and its presentation as one
// tick's frame left them, moved part of the way to the next tick's.
// See: context/lib/rendering_pipeline.md §7.8

//! A host keeps a [`KeptTick`] once a tick's frame is drawn, simulates the next
//! tick, and draws any number of its [`Moment`]s before that tick's own frame.
//! Each is a fresh copy, stepped by its fraction and dropped, so nothing it does
//! reaches the simulation or a later frame. What the next tick spawned is not in
//! it, what that tick removed still is, and what it changed runs its old course.

#[cfg(test)]
mod clocks_tests;
mod parts;
mod poses;
#[cfg(test)]
mod two_ticks_test_fixtures;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use postretro_ai::AiWeaponControllers;
use postretro_entities::slot_table::SlotTable;
use postretro_entities::{EntityId, EntityRegistry, ScriptCtx};
use postretro_sim::sim::ProjectileContactEvent;

use super::{PresentationState, PresentationWorld};

/// The world and its presentation as one tick's frame left them.
pub(crate) struct KeptTick {
    registry: EntityRegistry,
    slots: SlotTable,
    gravity: f32,
    npc_weapons: AiWeaponControllers,
    state: PresentationState,
}

/// Where the tick after a [`KeptTick`] ended.
#[derive(Clone, Copy)]
pub(crate) struct NextTick<'a> {
    pub(crate) script_ctx: &'a ScriptCtx,
    /// Its length in seconds.
    pub(crate) dt: f32,
    /// The clocks its own frame draws at.
    pub(crate) script_time: f64,
    pub(crate) anim_time: f64,
    /// What its removed projectiles hit.
    pub(crate) contacts: &'a [ProjectileContactEvent],
}

/// One moment between two ticks, to draw in place of the live world.
pub(crate) struct Moment {
    pub(crate) state: PresentationState,
    script_ctx: ScriptCtx,
}

impl KeptTick {
    pub(crate) fn keep(
        state: &PresentationState,
        script_ctx: &ScriptCtx,
        npc_weapons: &AiWeaponControllers,
    ) -> Self {
        Self {
            registry: script_ctx.registry.borrow().clone(),
            slots: script_ctx.slot_table.borrow().clone(),
            gravity: script_ctx.gravity.get(),
            npc_weapons: npc_weapons.clone(),
            state: state.clone(),
        }
    }

    /// The weapons NPCs carried on it, whose glows its moments show.
    pub(crate) fn npc_weapons(&self) -> &AiWeaponControllers {
        &self.npc_weapons
    }

    /// Whether `next` moves `id` on without a cut. What is seen through its eyes
    /// holds still between two ticks that a cut parts.
    pub(crate) fn goes_on(&self, next: NextTick<'_>, id: EntityId) -> bool {
        poses::goes_on(id, &self.registry, &next.script_ctx.registry.borrow())
    }

    /// The moment `fraction` of the way to `next`. Everything stands where it is
    /// then; lights, fog and particles move when the caller steps it.
    pub(crate) fn moment(&self, next: NextTick<'_>, fraction: f64) -> Moment {
        let mut registry = self.registry.clone();
        poses::place(
            &mut registry,
            &next.script_ctx.registry.borrow(),
            next,
            fraction as f32,
        );
        let mut state = self.state.clone();
        state.script_time = part_way(state.script_time, next.script_time, fraction);
        state.anim_time = part_way(state.anim_time, next.anim_time, fraction);
        state.begin_moment();
        Moment {
            script_ctx: ScriptCtx {
                registry: Rc::new(RefCell::new(registry)),
                slot_table: Rc::new(RefCell::new(self.slots.clone())),
                gravity: Rc::new(Cell::new(self.gravity)),
                presentation_script_time: Rc::new(Cell::new(state.script_time)),
                ..next.script_ctx.clone()
            },
            state,
        }
    }
}

impl Moment {
    /// The state to step and draw, and `world` with this moment's entities in
    /// place of its own.
    pub(crate) fn lend<'a>(
        &'a mut self,
        world: PresentationWorld<'a>,
    ) -> (&'a mut PresentationState, PresentationWorld<'a>) {
        let world = PresentationWorld {
            script_ctx: &self.script_ctx,
            ..world
        };
        (&mut self.state, world)
    }
}

fn part_way(from: f64, to: f64, fraction: f64) -> f64 {
    from + (to - from) * fraction
}
