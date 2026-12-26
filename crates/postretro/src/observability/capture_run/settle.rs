// What play writes between a tick and the frame that draws it, and a batch run
// leaves out: the weapon on the player's body, feet on movers, ghost-link history.
// See: context/lib/boot_sequence.md §3 · context/lib/entity_model.md §7d

use postretro_ai::AiRuntime;
use postretro_entities::{EntityId, MovementEmission, WeaponEmission};
use postretro_sim::emission::AiEmission;
use postretro_sim::sim::ProjectileContactEvent;

use super::CaptureRun;
use super::advance::TICK_END;
use crate::collision::CollisionWorld;
use crate::collision::moving::MoverCollider;
use crate::kinematic_mover::MoverTickStateTable;
use crate::scene_presentation::{PresentationState, PresentationWorld};
use crate::weapon_actions::TickOutcome;
use crate::weapon_mount_sync::mount_held_weapons;

/// The tick just simulated, as the driver lends it.
#[derive(Clone, Copy)]
pub(crate) struct SimulatedTick<'a> {
    /// Counted from 0.
    pub(crate) tick: u32,
    /// Its length in seconds.
    pub(crate) dt: f32,
    /// The pitch it aimed the player at.
    pub(crate) aim_pitch: f32,
    pub(crate) ai_runtime: &'a AiRuntime,
    /// What it emitted, every pawn's and enemy's.
    pub(crate) weapon_events: &'a [WeaponEmission],
    pub(crate) ai_events: &'a [AiEmission],
    pub(crate) movement_events: &'a [MovementEmission],
    /// What it did to the player's own weapon.
    pub(crate) weapon: TickOutcome<'a>,
    /// What the projectiles that ended on it hit.
    pub(crate) projectile_contacts: &'a [ProjectileContactEvent],
    /// Pawns whose active weapon changed on it.
    pub(crate) repointed_pawns: &'a [EntityId],
    pub(crate) collision_world: &'a CollisionWorld,
    pub(crate) mover_colliders: &'a [MoverCollider],
    pub(crate) mover_tick_states: &'a MoverTickStateTable,
}

impl CaptureRun {
    /// Settles what `simulated` left for the frame that draws it: riders' feet
    /// and then the weapon in hand, as in play, and the link state membership
    /// reads. Play records that as its tick ends; nothing after a tick changes a
    /// link, so it is the same here.
    pub(super) fn settle_tick(
        &mut self,
        simulated: SimulatedTick<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) {
        self.present_rider_feet(simulated, presentation.anim_time, world);
        mount_weapons(simulated.repointed_pawns, world);
        presentation
            .ghost_links
            .record_after_fixed_tick(&world.script_ctx.registry.borrow(), None);
    }

    /// The tick leaves a rider's feet to the frame that draws it.
    fn present_rider_feet(
        &mut self,
        simulated: SimulatedTick<'_>,
        anim_time: f64,
        world: PresentationWorld<'_>,
    ) {
        let mut registry = world.script_ctx.registry.borrow_mut();
        self.presented_mover_poses
            .refresh(simulated.mover_tick_states, &registry, TICK_END);
        crate::sim::update_rider_foot_probes(
            &mut registry,
            simulated.collision_world,
            simulated.mover_colliders,
            &self.presented_mover_poses,
            world.hit_zone_store,
            anim_time,
            TICK_END,
        );
    }
}

/// Mounts `pawns`' active weapons on their bodies.
pub(super) fn mount_weapons(pawns: &[EntityId], world: PresentationWorld<'_>) {
    if pawns.is_empty() {
        return;
    }
    mount_held_weapons(
        &mut world.script_ctx.registry.borrow_mut(),
        pawns,
        &world.script_ctx.data_registry.borrow().entities,
        world.mesh_clip_tables,
        world.hit_zone_store,
    );
}
