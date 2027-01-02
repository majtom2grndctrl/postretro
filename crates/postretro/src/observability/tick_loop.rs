// One headless run's fixed ticks: the order each simulates, reacts and removes
// in, and what carries over to the next. A capture run adds its presentation
// steps where play has them.
// See: context/lib/entity_model.md §5 · context/lib/boot_sequence.md §3

use std::cell::RefCell;
use std::rc::Rc;

use postretro_collision::EnvironmentVolumes;
use postretro_combat_model::FluidMovementTable;
use postretro_entities::components::weapon::{ReloadFeedbackConsumer, WeaponComponent};
use postretro_entities::{EntityRegistry, ScriptCtx};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;

use super::TickEventRecord;
#[cfg(feature = "capture")]
use super::capture_run::{CaptureRun, SimulatedTick};
use super::player_look::PlayerLook;
use crate::client_weapon::local_live_execution;
use crate::collision::CollisionWorld;
use crate::collision::moving::MoverCollider;
use crate::input::ActivationInputCapture;
use crate::kinematic_mover::MoverTickStateTable;
use crate::nav::NavGraph;
use crate::scene_presentation::PresentationState;
use crate::scripted_input::{CommandEntry, CommandTick, HeldTriggers};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::scripting_systems::press_prompts::PressPrompts;
use crate::session::ScriptingCore;
use crate::sim::{TickEvents, simulate_tick_with_presentation_aim};
use crate::trigger_system::PlayerId;

/// Fixed game-logic tick length. Pinned to `1/60` s exactly (NOT
/// `TICK_DURATION.as_secs_f32()`, whose rounded value diverges) so headless runs
/// match the determinism-test reference `DT`.
pub(super) const TICK_DT: f32 = 1.0 / 60.0;

/// What a run's ticks read and none of them replaces.
#[derive(Clone, Copy)]
pub(super) struct TickInputs<'a> {
    pub(super) commands: &'a [CommandEntry],
    /// Whether the dump emits the ticks' events.
    pub(super) records_events: bool,
    /// Whether a frame may draw each tick, so presentation keeps up with it.
    #[cfg(feature = "capture")]
    pub(super) presents: bool,
    pub(super) script_ctx: &'a ScriptCtx,
    pub(super) collision_world: &'a CollisionWorld,
    pub(super) hit_zone_store: &'a HitZoneStore,
    pub(super) mesh_clip_tables: &'a MeshClipTables,
    pub(super) nav_graph: Option<&'a NavGraph>,
    pub(super) environment_volumes: &'a EnvironmentVolumes,
    pub(super) environment_fluids: &'a FluidMovementTable,
    pub(super) mover_colliders: &'a [MoverCollider],
}

/// A run's ticks, and the state each hands the next.
pub(super) struct TickLoop<'a> {
    inputs: TickInputs<'a>,
    scripting: &'a mut ScriptingCore,
    /// Drives the death sweep.
    progress_tracker: &'a mut ProgressTracker,
    mover_tick_states: &'a mut MoverTickStateTable,
    block_during_reload: bool,
    ai_runtime: postretro_ai::AiRuntime,
    touch_system: crate::sim::touch::TouchSystem,
    assist_state: crate::sim::assist::AssistState,
    player_look: PlayerLook,
    triggers: HeldTriggers,
    /// The triggers' edges, which name the start that a release lets go of.
    activation: ActivationInputCapture,
    /// Deferred removals report after a tick's game-logic event collection, so
    /// their progress events become observable in the following tick's dump.
    pending_death_events: Vec<String>,
    events: Vec<TickEventRecord>,
}

impl<'a> TickLoop<'a> {
    /// The ticks of an installed level, whose player has yet to turn from the
    /// facing they spawned with.
    pub(super) fn new(
        inputs: TickInputs<'a>,
        scripting: &'a mut ScriptingCore,
        progress_tracker: &'a mut ProgressTracker,
        mover_tick_states: &'a mut MoverTickStateTable,
    ) -> Self {
        let block_during_reload = scripting
            .script_runtime
            .mod_manifest()
            .map(|manifest| manifest.switching)
            .unwrap_or_default()
            .block_during_reload;
        let mut assist_state = crate::sim::assist::AssistState::default();
        // As the level install does, once the level's descriptors are in place.
        assist_state.rebind(inputs.script_ctx);
        Self {
            inputs,
            scripting,
            progress_tracker,
            mover_tick_states,
            block_during_reload,
            ai_runtime: postretro_ai::AiRuntime::new(),
            touch_system: Default::default(),
            assist_state,
            player_look: PlayerLook::at_spawn(&inputs.script_ctx.registry.borrow()),
            triggers: HeldTriggers::default(),
            activation: ActivationInputCapture::default(),
            pending_death_events: Vec::new(),
            events: Vec::new(),
        }
    }

    /// Runs `tick`, counted from 0, up to the state a frame draws. The caller
    /// moves `presentation`'s animation clock on once it has drawn that.
    pub(super) fn run_tick(
        &mut self,
        tick: u32,
        presentation: &mut PresentationState,
    ) -> TickEvents {
        let TickInputs {
            commands,
            script_ctx,
            collision_world,
            hit_zone_store,
            mesh_clip_tables,
            environment_volumes,
            environment_fluids,
            ..
        } = self.inputs;
        let registry = &script_ctx.registry;
        #[cfg(feature = "capture")]
        if self.inputs.presents {
            CaptureRun::begin_tick(tick, presentation, script_ctx);
        }
        // Keeps the windowed tick's order, but schedules nothing: the session
        // gives the scheduler no role, so it refuses every `wait`.
        self.scripting.scheduler.begin_frame();
        self.scripting.dispatch_npc_life_state_entries();
        // After that dispatch, whose reactions may queue one, as in play.
        #[cfg(feature = "capture")]
        if self.inputs.presents {
            presentation.ghost_links.apply_pending_commands(script_ctx);
        }
        let mut death_events_for_tick = std::mem::take(&mut self.pending_death_events);
        let scripted = CommandTick::at(commands, tick, &mut self.triggers);
        // Re-read every tick (a `Cell<f32>`, cheap) so a mid-run `setGravity`
        // reaction is observed the same tick as the windowed tick,
        // rather than only at level-load time.
        let environment = postretro_collision::EnvironmentView::new(
            script_ctx.gravity.get(),
            environment_volumes,
            environment_fluids.viscosities(),
        );

        // Movement reads the player's look as the facing, and the drawn pose of
        // their body as where they look.
        self.player_look
            .begin_tick(scripted.aim.as_ref(), &registry.borrow());
        let camera_aim = self.player_look.pitch_yaw();
        let live = local_live_execution(&registry.borrow()).map(|(_, token)| token);
        self.activation.set_active(live);
        let command = scripted.sim_command(camera_aim, tick, &mut self.activation);

        // A runspec refuses a use press and has no drop verb.
        // The mod's own declarations and live overlays, as the windowed tick reads
        // them: both borrows span the tick and end before its reactions run.
        let data_registry = script_ctx.data_registry.borrow();
        let friendly_fire = script_ctx.friendly_fire.borrow();
        let tick_events = simulate_tick_with_presentation_aim(
            registry.clone(),
            collision_world,
            hit_zone_store,
            self.inputs.nav_graph,
            environment,
            self.block_during_reload,
            presentation.anim_time,
            camera_aim,
            self.progress_tracker,
            postretro_ai::tick_runner!(&mut self.ai_runtime),
            self.inputs.mover_colliders,
            self.mover_tick_states,
            &[], // no remote pawns headless
            &command,
            |registry| self.player_look.follow_movement(&registry.borrow()),
            TICK_DT,
            &mut self.touch_system,
            &mut self.assist_state,
            &data_registry.entities,
            data_registry.entity_types_generation(),
            &data_registry.factions,
            script_ctx.faction_sentiment.as_ref(),
            &friendly_fire,
            data_registry.default_weapon_placement.as_ref(),
            &Default::default(),
            // No trigger context headless: trigger volumes are populated but the
            // host-authoritative trigger stage is not driven (no use/overlap
            // routing), so triggers stay inert. The tick also takes script respawns,
            // teleporter commands and mover auto-close timers from the context,
            // so none of those run. All are declared out-of-frame in the dump.
            None,
            |_, _, _| {}, // no remote hits headless
            |registry| self.scripting.evaluate_pending_in_tick_impacts(registry),
            crate::sim::TimingGate::OFF,
        );
        drop(friendly_fire);
        // As the windowed tick does: meshes spawned this tick bind their clips,
        // then NPC mounts follow this tick's equips and hand swaps.
        bind_spawned_mesh_clips(
            registry,
            &self.scripting.spawn_context,
            mesh_clip_tables,
            hit_zone_store,
            &tick_events.dropped_item_meshes,
        );
        postretro_sim::scripting::builtins::npc_mounts::drain_equipment_changes(
            &mut registry.borrow_mut(),
            &data_registry.entities,
            mesh_clip_tables,
            hit_zone_store,
        );
        drop(data_registry);
        run_headless_post_tick_reactions(self.scripting, tick_events.npc_progress.iter().cloned());
        // A `spawnFromSpawner` in one of those reactions binds its clips on
        // this tick too.
        bind_spawned_mesh_clips(
            registry,
            &self.scripting.spawn_context,
            mesh_clip_tables,
            hit_zone_store,
            &[],
        );
        // After the tick's own reactions and before the impacts and removals that
        // end its frame, as play reads them.
        #[cfg(feature = "capture")]
        if self.inputs.presents {
            CaptureRun::present_statuses(TICK_DT, presentation, script_ctx);
        }
        // Ahead of the frame-end impacts and removals, as in play.
        let pawn = registry.borrow().local_player_movement_pawn();
        let choice = pawn.map(|pawn| self.touch_system.choice(PlayerId::Local(pawn)));
        let prompts = PressPrompts {
            choice: choice.unwrap_or_default(),
            ..PressPrompts::default()
        };
        self.scripting.player_hud_state.set_press_prompts(prompts);
        publish_player_slots(self.scripting);
        // Script impacts that landed after the tick evaluate before the
        // removal pass, as the frame loop's do.
        self.scripting.settle_frame_end_impacts(false);
        run_headless_frame_end_removals(
            registry,
            self.progress_tracker,
            &mut self.pending_death_events,
        );
        death_events_for_tick.extend(
            tick_events
                .death
                .iter()
                .chain(&tick_events.npc_progress)
                .cloned(),
        );

        // Skip building/pushing the owned-string record entirely when the dump
        // won't emit events — `build_output_document` discards this vec wholesale
        // for `dump.events == false`, so buffering it per tick is pure wasted
        // allocation (and an OOM vector on a large `ticks` with `events: false`).
        if self.inputs.records_events {
            let mut weapon_events: Vec<String> = tick_events
                .weapon
                .iter()
                .map(|emission| emission.address.to_string())
                .collect();
            weapon_events.extend(
                tick_events
                    .reload_deliveries
                    .iter()
                    .map(|delivery| delivery.outcome.event_name().to_string()),
            );
            self.events.push(TickEventRecord {
                tick,
                movement: tick_events
                    .movement
                    .iter()
                    .map(|emission| emission.address.to_string())
                    .collect(),
                // An entry with no authored `onEnter` fires nothing, so it has
                // no event name to record.
                ai: tick_events
                    .ai
                    .iter()
                    .filter_map(|emission| emission.address.as_deref().map(str::to_string))
                    .collect(),
                weapon: weapon_events,
                death: death_events_for_tick,
            });
        }

        // No stage here runs script commands or player events, so a long run
        // would only pile up what waits for them.
        script_ctx.system_commands.discard_all();
        script_ctx.sales.borrow_mut().take_attempts();
        // In play the frame that draws this tick stamps the states it entered,
        // at the tick's own clock. Without the stamp a clip never leaves its
        // first frame, and the hit zones posed from it never move.
        postretro_entities::components::mesh::resolve_pending_animation_stamps(
            &mut registry.borrow_mut(),
            presentation.anim_time,
        );
        tick_events
    }

    /// What the enemies carry from tick to tick.
    #[cfg(feature = "capture")]
    pub(super) fn ai_runtime(&self) -> &postretro_ai::AiRuntime {
        &self.ai_runtime
    }

    /// Where the last tick left each mover, or the install before any.
    #[cfg(feature = "capture")]
    pub(super) fn mover_tick_states(&self) -> &MoverTickStateTable {
        &*self.mover_tick_states
    }

    /// `tick` as the frame that draws it reads it, once [`Self::run_tick`] has
    /// answered `events`.
    #[cfg(feature = "capture")]
    pub(super) fn simulated<'t>(&'t self, tick: u32, events: &'t TickEvents) -> SimulatedTick<'t> {
        SimulatedTick {
            tick,
            dt: TICK_DT,
            aim_pitch: self.player_look.pitch_yaw().0,
            ai_runtime: &self.ai_runtime,
            weapon_events: &events.weapon,
            ai_events: &events.ai,
            movement_events: &events.movement,
            weapon: crate::weapon_actions::TickOutcome::of(events),
            projectile_contacts: &events.local_projectile_contacts,
            repointed_pawns: &events.repointed_pawns,
            collision_world: self.inputs.collision_world,
            mover_colliders: self.inputs.mover_colliders,
            mover_tick_states: &*self.mover_tick_states,
        }
    }

    /// Where the player looks, as the last tick left them.
    pub(super) fn player_look(&self) -> &PlayerLook {
        &self.player_look
    }

    /// The events the dump emits, a tick each.
    pub(super) fn into_events(self) -> Vec<TickEventRecord> {
        self.events
    }
}

/// Bind clip indices for the meshes spawned since the last call, and for
/// `dropped` items. Every archetype's clip table was filled at install.
fn bind_spawned_mesh_clips(
    registry: &Rc<RefCell<EntityRegistry>>,
    spawn_context: &postretro_sim::spawner::SpawnContext,
    clip_tables: &MeshClipTables,
    hit_zone_store: &HitZoneStore,
    dropped: &[postretro_entities::EntityId],
) {
    let mut spawned = spawn_context.take_pending_mesh_clip_resolves();
    spawned.extend(dropped.iter().copied());
    crate::resolve_mesh_entity_bindings_for_entities(
        &mut registry.borrow_mut(),
        clip_tables,
        hit_zone_store,
        spawned,
    );
}

fn run_headless_post_tick_reactions(
    scripting: &mut ScriptingCore,
    npc_progress: impl IntoIterator<Item = String>,
) {
    // No trigger context headless, so no Exit fires cancel a countdown.
    scripting.scheduler.evaluate(&[]);
    crate::scripting_systems::slot_accumulators::evaluate_slot_accumulators(
        &mut scripting.slot_accumulator_bindings,
        TICK_DT,
    );
    // Match the windowed tick boundary: a timer started or reset by an NPC
    // reaction keeps its full value until the following tick's accumulator.
    scripting.dispatch_npc_life_state_entries();
    scripting.dispatch_npc_progress(npc_progress);
}

/// Publish the `player.*` slots, then retire the reload endpoint they showed, as
/// play does each frame. Returns whether they showed one: an endpoint is a
/// one-frame pulse, not the weapon's live state.
pub(super) fn publish_player_slots(scripting: &mut ScriptingCore) -> bool {
    let Some(weapon) = scripting
        .player_hud_state
        .tick_for_role_and_report_sampled_weapon(false, None)
    else {
        return false;
    };
    let mut registry = scripting.script_ctx.registry.borrow_mut();
    let showed_endpoint = registry
        .get_component::<WeaponComponent>(weapon)
        .is_ok_and(|weapon| {
            weapon
                .reload_feedback_sample(ReloadFeedbackConsumer::Hud)
                .endpoint
                .is_some()
        });
    crate::sim::clear_reload_feedback_for_weapon(&mut registry, weapon);
    showed_endpoint
}

fn run_headless_frame_end_removals(
    registry: &Rc<RefCell<EntityRegistry>>,
    progress_tracker: &mut ProgressTracker,
    next_tick_death_events: &mut Vec<String>,
) {
    crate::impact_effects::run_end_of_frame_removal_pass(&mut registry.borrow_mut(), |removal| {
        next_tick_death_events.extend(removal.report_to_progress(progress_tracker))
    });
}

#[cfg(test)]
#[path = "tick_loop_tests.rs"]
mod tests;
