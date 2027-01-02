// A compiled level on a single-player host, stepped one authoritative tick a frame without a GPU.
// See: context/lib/testing_guide.md

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::projectile_trap::ProjectileTrapComponent;
use postretro_entities::{ComponentKind, Emitter, EntityId, ScriptCtx, ScriptError, Transform};
use postretro_level_loader::LevelWorld;
use postretro_physics::movement::MovementInput;
use postretro_scripting_core::primitive_adapters::StoreSchemaJson;
use postretro_scripting_core::primitives_registry::{ContextScope, PrimitiveRegistry};
use postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences;
use postretro_sim::ai_host::AiTickResult;
use postretro_sim::residual_drain::ResidualRegistries;
use postretro_sim::sim::touch::TouchPresses;
use postretro_sim::sim::{
    PostMovementCommand, SimCommand, TimingGate, TriggerTickContext,
    simulate_tick_with_presentation_aim,
};
use postretro_sim::trigger_system::PlayerId;
use postretro_sim::trigger_system::TriggerSystem;
use postretro_sim::weapon::FireButtonState;
use serde_json::Value;

use super::teleporters_surface_tests::{
    JS_CAPTURE, LUAU_CAPTURE, canonical, register_teleporter_and_trigger_primitives, workspace,
};
use crate::coop_fixture_tests::{dev_mod_bundle, initialize_mod_at};
use crate::frame_loop::event_moments::EventMoments;
use crate::frame_loop::named_drains::{NamedFrameEvents, drain_frame_named_events};
use crate::netcode::frame_order::ReplicatedStateFrame as _;
use crate::startup::lifecycle::tests::{script_ctx, test_app};
use crate::startup::lifecycle::{
    LevelMemory, WorldInstallHandles, install_world_cpu, level_spawn_points,
};
use crate::startup::{BootState, LevelSource, StartupTimings};

pub(super) const DT: f32 = 1.0 / 60.0;
/// Frames that let a placed pawn settle onto the floor before it acts.
pub(super) const SETTLE: usize = 30;
/// Metres above the standing height a placed pawn drops from.
const PAD_CLEARANCE: f32 = 0.5;

/// One trap shot a frame produced: the tick it launched on, its trap, and the
/// presentation class its mirror carries.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shot {
    pub(super) tick: u32,
    pub(super) trap: EntityId,
    pub(super) projectile: EntityId,
    pub(super) class: String,
    /// The projectile as launched, before it flies or expires.
    pub(super) launched: ProjectileComponent,
}

/// One installed level on a single-player host.
pub(super) struct Level {
    pub(super) app: crate::App,
    pub(super) ctx: ScriptCtx,
    pub(super) pawn: EntityId,
    /// The raw value `setupLevel` returned, as canonical JSON, for a level that
    /// carries a data script.
    pub(super) wire: Option<String>,
    pub(super) captured: Rc<RefCell<Option<Value>>>,
    /// Authoritative ticks run so far; the first frame runs tick 0.
    pub(super) tick: u32,
    pub(super) anim_time: f64,
    pub(super) shots: Vec<Shot>,
    /// `activate` emissions on trap entities, per tick.
    pub(super) fire_cues: Vec<(u32, EntityId, Option<postretro_foundation::ShotId>)>,
    /// Shots the first-person weapon kicks for, out of those emissions.
    pub(super) own_shots: u32,
    /// Presses Use on the next frame.
    pub(super) use_pressed: bool,
    /// Presses drop on the next frame.
    pub(super) drop_pressed: bool,
    /// Presses trade on the next frame.
    pub(super) trade_pressed: bool,
    /// The yaw and pitch, in radians, the player looks along.
    pub(super) look: (f32, f32),
    /// The fire button, until the test changes it.
    pub(super) fire_button: FireButtonState,
    /// Take the weapon of this slot in hand on the next frame.
    pub(super) select_slot: Option<usize>,
    /// The catalog tags the next `reinstall` loads its level under.
    pub(super) level_tags: Vec<String>,
    /// The catalog id the next `reinstall` loads its level as, for the run in play
    /// and the seated player to go on in. `None` plays it outside any run.
    pub(super) level_id: Option<String>,
    /// Where its level scripts find what they `require`.
    content_root: PathBuf,
}

impl Level {
    pub(super) fn install(world: LevelWorld) -> Self {
        Self::install_as(world, false)
    }

    /// Install `world` as a host, or as a connected client's install does
    /// when `client` is set.
    pub(super) fn install_as(world: LevelWorld, client: bool) -> Self {
        Self::install_mod("start-script.js", dev_mod_bundle(), world, client)
    }

    /// Install `world` in the mod whose start script is `source`.
    pub(super) fn install_mod(
        start_script: &str,
        source: &str,
        world: LevelWorld,
        client: bool,
    ) -> Self {
        let mod_root = tempfile::tempdir().unwrap();
        std::fs::write(mod_root.path().join(start_script), source).unwrap();
        Self::install_mod_at(mod_root.path(), world, client)
    }

    /// Install `world` in the mod whose start script stands at `mod_root`, over
    /// the dev content.
    pub(super) fn install_mod_at(mod_root: &Path, world: LevelWorld, client: bool) -> Self {
        Self::install_over(mod_root, workspace().join("content/dev"), world, client)
    }

    /// Install `world` in the mod at `mod_root`, which holds all its own files.
    pub(super) fn install_whole_mod(mod_root: &Path, world: LevelWorld) -> Self {
        Self::install_over(mod_root, mod_root.to_path_buf(), world, false)
    }

    fn install_over(
        mod_root: &Path,
        content_root: PathBuf,
        world: LevelWorld,
        client: bool,
    ) -> Self {
        let mut app = test_app();
        let ctx = script_ctx(&app);
        let captured: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(None));
        Self::prepare(&mut app, &ctx, &captured, mod_root);
        let wire = Self::load(&mut app, &ctx, &captured, &content_root, world, client);
        let pawn = Self::boot_pawn(&ctx);
        Self {
            app,
            ctx,
            pawn,
            wire,
            captured,
            tick: 0,
            anim_time: 0.0,
            shots: Vec::new(),
            fire_cues: Vec::new(),
            own_shots: 0,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
            look: (0.0, 0.0),
            fire_button: FireButtonState::default(),
            select_slot: None,
            level_tags: Vec::new(),
            level_id: None,
            content_root,
        }
    }

    /// Unload this level the way a level change does, then install `world`
    /// into the same session.
    pub(super) fn reinstall(&mut self, world: LevelWorld) {
        self.app.unload_level();
        self.app.active_level_tags = self.level_tags.clone();
        self.app.active_level_source = self.level_id.clone().map(LevelSource::Catalog);
        self.wire = Self::load(
            &mut self.app,
            &self.ctx,
            &self.captured,
            &self.content_root,
            world,
            false,
        );
        self.pawn = Self::boot_pawn(&self.ctx);
    }

    fn boot_pawn(ctx: &ScriptCtx) -> EntityId {
        ctx.registry
            .borrow()
            .local_player_pawn()
            .expect("the boot pawn spawned at player_spawn")
    }

    /// The mod and the session registrars, once per app.
    fn prepare(
        app: &mut crate::App,
        ctx: &ScriptCtx,
        captured: &Rc<RefCell<Option<Value>>>,
        mod_root: &Path,
    ) {
        let mut primitives = PrimitiveRegistry::new();
        crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
        primitives
            .register("__teleportFixtureCapture", {
                let captured = captured.clone();
                move |value: StoreSchemaJson| -> Result<(), ScriptError> {
                    *captured.borrow_mut() = Some(value.0);
                    Ok(())
                }
            })
            .scope(ContextScope::Both)
            .doc("test capture of the raw setupLevel return")
            .param("value", "unknown")
            .finish();
        initialize_mod_at(app, &primitives, mod_root);
        register_teleporter_and_trigger_primitives(app, ctx);
        // `test_app` builds empty registries; `Session::build` adds these.
        let session = app.session.as_mut().unwrap();
        let scripting = &mut session.scripting;
        postretro_sim::traps::commands::register_sequenced_trap_primitives(
            &mut scripting.sequence_registry,
            ctx.clone(),
        );
        postretro_sim::item_spawner::register_sequenced_item_spawn_primitives(
            &mut scripting.sequence_registry,
            ctx.clone(),
            scripting.spawn_context.clone(),
        );
        postretro_sim::respawn_commands::register_sequenced_respawn_primitives(
            &mut scripting.sequence_registry,
            ctx.clone(),
        );
        postretro_sim::transactions::register_transaction_reaction_primitives(
            &mut scripting.reaction_registry,
            ctx.clone(),
        );
        postretro_sim::transactions::register_sequenced_transaction_primitives(
            &mut scripting.sequence_registry,
            ctx.clone(),
        );
        session.trigger_system =
            TriggerSystem::with_mover_auto_close_timers(scripting.auto_close_timers.clone())
                .with_spawn_context(scripting.spawn_context.clone());
    }

    /// Install `world` as level load does; returns the captured `setupLevel` wire.
    fn load(
        app: &mut crate::App,
        ctx: &ScriptCtx,
        captured: &Rc<RefCell<Option<Value>>>,
        content_root: &Path,
        world: LevelWorld,
        client: bool,
    ) -> Option<String> {
        let mut world = world;
        if let Some(script) = world.data_script.as_mut() {
            let luau = script.source_path.ends_with(".luau");
            script
                .compiled_bytes
                .extend_from_slice(if luau { LUAU_CAPTURE } else { JS_CAPTURE }.as_bytes());
        }

        let active_level_tags = app.active_level_tags.clone();
        let level_id = app.active_catalog_id().map(str::to_owned);
        let nav_graph = crate::startup::lifecycle::install_world_gravity_and_nav(&world, ctx);
        let products = {
            let session = app.session.as_mut().unwrap();
            app.presentation.light_bridge.populate_from_level(
                &world.lights,
                &mut ctx.registry.borrow_mut(),
                0,
            );
            let run_memory = match level_id.as_deref() {
                Some(id) => Some(LevelMemory {
                    touch_system: &mut session.touch_system,
                    map: session.saves.live_run().map(id),
                    owner: session.saves.selected_character_id(),
                }),
                None => None,
            };
            let handles = WorldInstallHandles {
                npc_volumes: Default::default(),
                world: &world,
                script_ctx: ctx,
                command_diagnostics: session.scripting.command_diagnostics.clone(),
                mover_auto_close_ms: crate::runtime_movers::ENGINE_AUTO_CLOSE_MS,
                spawn_context: session.scripting.spawn_context.clone(),
                content_root,
                active_level_tags: &active_level_tags,
                agent_params: nav_graph.as_ref().map(|graph| graph.agent_params()),
                light_bridge: &app.presentation.light_bridge,
                fog_volume_bridge: &mut app.presentation.fog_volume_bridge,
                emissive_volume_bridge: &mut app.presentation.emissive_volume_bridge,
                trigger_volume_bridge: &mut session.trigger_volume_bridge,
                classname_dispatch: &session.classname_dispatch,
                script_runtime: &session.scripting.script_runtime,
                sequence_registry: &session.scripting.sequence_registry,
                reaction_registry: &session.scripting.reaction_registry,
                system_registry: &session.scripting.system_registry,
                modal_stack: &mut session.modal_stack,
                progress_tracker: &mut session.progress_tracker,
                crossing_detector: &mut session.crossing_detector,
                slot_accumulator_bindings: &mut session.scripting.slot_accumulator_bindings,
                system_reaction_ir_bindings: &session.scripting.system_reaction_ir_bindings,
                impact_policy_runtime: &mut session.scripting.impact_policy_runtime,
                mesh_clip_tables: &mut session.mesh_clip_tables,
                hit_zone_store: &mut session.hit_zone_store,
                occupancy_families: &mut session.occupancy_families,
                trigger_pool_policy: crate::trigger_pools::TriggerPoolSeedPolicy::ArmAll,
                suppress_host_replicated: client,
                suppress_boot_pawn: false,
                frontend_backdrop: false,
                seat_table: session.seat_table.as_mut().filter(|_| level_id.is_some()),
                spawn_checkpoint: None,
                spawn_checkpoint_seam: false,
                run_memory,
            };
            install_world_cpu(handles, &mut StartupTimings::new(), |_models, _clips| {
                crate::scripting_systems::hit_zones::ModelLoadWarningOwner::GameSide
            })
        };
        let collision =
            crate::level_load::LevelCollision::from_level(&world).expect("static collision builds");
        app.collision_world = collision.static_world;
        app.kinematic_mover_colliders = collision.movers;
        crate::runtime_teleporters::bind_loaded_teleporters(
            &mut app.collision_world.teleporters,
            &ctx.registry.borrow(),
        );
        app.rebuild_active_system_reaction_bindings();
        app.kinematic_mover_tick_states = products.mover_tick_states;
        app.trigger_bindings = products.trigger_bindings;
        app.teleporter_bindings = products.teleporter_bindings;
        app.item_points = products.item_points;
        app.rebuild_player_events(false);
        app.host_spawn_points = level_spawn_points(&world);
        app.refresh_respawn_placements();
        if level_id.is_some() {
            app.boot_state = BootState::Running;
            app.note_level_plays();
            let session = app.session.as_mut().unwrap();
            session.session_players.begin_level(
                true,
                session.seat_table.as_mut(),
                None,
                &ctx.registry.borrow(),
                &mut ctx.slot_table.borrow_mut(),
            );
        }

        captured
            .borrow_mut()
            .take()
            .map(|raw| serde_json::to_string(&canonical(raw)).unwrap())
    }

    pub(super) fn traps(&self, tag: &str) -> Vec<EntityId> {
        let registry = self.ctx.registry.borrow();
        let mut found: Vec<EntityId> = registry
            .query_by_component_and_tag(ComponentKind::ProjectileTrap, Some(tag))
            .map(|(id, _)| id)
            .collect();
        found.sort_unstable();
        found
    }

    pub(super) fn trap(&self, tag: &str) -> EntityId {
        let found = self.traps(tag);
        assert_eq!(found.len(), 1, "one `{tag}` trap");
        found[0]
    }

    pub(super) fn trigger(&self, name: &str) -> (EntityId, Vec3, Vec3) {
        let registry = self.ctx.registry.borrow();
        let bridge = &self.app.session.as_ref().unwrap().trigger_volume_bridge;
        let found: Vec<_> = registry
            .iter_with_kind(ComponentKind::TriggerVolume)
            .filter(|(id, _)| bridge.name(*id) == Some(name))
            .map(|(id, _)| {
                let (min, max) = bridge.aabb(id).expect("trigger volume is bridged");
                (id, min, max)
            })
            .collect();
        assert_eq!(found.len(), 1, "one trigger named `{name}`");
        found[0]
    }

    pub(super) fn entered(&self, trigger: EntityId) -> bool {
        self.app
            .session
            .as_ref()
            .unwrap()
            .trigger_system
            .paired_enters()
            .contains(&(trigger, PlayerId::Local(self.pawn)))
    }

    pub(super) fn position(&self) -> Vec3 {
        self.ctx
            .registry
            .borrow()
            .get_component::<Transform>(self.pawn)
            .unwrap()
            .position
    }

    /// Put the pawn at rest above `at`, from where it drops onto the floor.
    pub(super) fn place(&self, at: Vec3, grounded: f32) {
        let mut registry = self.ctx.registry.borrow_mut();
        let mut transform = *registry.get_component::<Transform>(self.pawn).unwrap();
        transform.position = Vec3::new(at.x, grounded + PAD_CLEARANCE, at.z);
        registry.set_component(self.pawn, transform).unwrap();
        let mut movement = registry
            .get_component::<postretro_foundation::PlayerMovementComponent>(self.pawn)
            .unwrap()
            .clone();
        movement.velocity = Vec3::ZERO;
        registry.set_component(self.pawn, movement).unwrap();
    }

    pub(super) fn component(&self, trap: EntityId) -> ProjectileTrapComponent {
        self.ctx
            .registry
            .borrow()
            .get_component::<ProjectileTrapComponent>(trap)
            .unwrap()
            .clone()
    }

    pub(super) fn shot_ticks(&self, trap: EntityId) -> Vec<u32> {
        self.shots
            .iter()
            .filter(|shot| shot.trap == trap)
            .map(|shot| shot.tick)
            .collect()
    }

    /// One single-player host frame of one fixed tick: the authoritative tick,
    /// then the frame-end drains in `frame_loop` order. Returns this tick's shots.
    pub(super) fn frame(&mut self) -> Vec<Shot> {
        let ctx = self.ctx.clone();
        let app = &mut self.app;
        let session = app.session.as_mut().unwrap();
        session.scripting.scheduler.begin_frame();
        let mut deaths = std::mem::take(&mut session.pending_death_events);
        let use_pressed = std::mem::take(&mut self.use_pressed);
        let drop_pressed = std::mem::take(&mut self.drop_pressed);
        let trade_pressed = std::mem::take(&mut self.trade_pressed);
        let mut presses = TouchPresses::default();
        presses.press(
            PlayerId::Local(self.pawn),
            use_pressed,
            drop_pressed,
            trade_pressed,
        );
        let command = SimCommand {
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
            assist_held: false,
            input_tick: self.tick,
            movement: MovementInput {
                wish_dir: glam::Vec2::ZERO,
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                use_pressed,
                drop_pressed,
                trade_pressed,
                facing_yaw: self.look.0,
                facing_pitch: self.look.1,
            },
            fire_button: self.fire_button,
            reload: false,
            secondary_button: Default::default(),
            quick_button: Default::default(),
            activation: postretro_foundation::ActivationInput::default(),
            firing_slot: 0,
            select_slot: self.select_slot.take(),
            use_pressed,
            drop_pressed,
            trade_pressed,
        };
        let auto_close = session.scripting.auto_close_timers.clone();
        let scripting = &mut session.scripting;
        // A press lasts one tick; the button stays down until the test lets go.
        self.fire_button.pressed = false;
        let data_registry = ctx.data_registry.borrow();
        let friendly_fire = ctx.friendly_fire.borrow();
        let tick = simulate_tick_with_presentation_aim(
            ctx.registry.clone(),
            &app.collision_world,
            &session.hit_zone_store,
            None,
            postretro_collision::EnvironmentView::level_only(ctx.gravity.get()),
            false,
            self.anim_time,
            (self.look.1, self.look.0),
            &mut session.progress_tracker,
            |_, _, _, _| AiTickResult {
                events: Vec::new(),
                projectile_spawns: Vec::new(),
            },
            &app.kinematic_mover_colliders,
            &mut app.kinematic_mover_tick_states,
            &[],
            &command,
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            DT,
            &mut session.touch_system,
            &mut session.assist_state,
            &data_registry.entities,
            data_registry.entity_types_generation(),
            &data_registry.factions,
            ctx.faction_sentiment.as_ref(),
            &friendly_fire,
            None,
            &presses,
            Some(TriggerTickContext {
                teleporters: Some(&app.teleporter_bindings),
                seams: None,
                item_points: Some(&app.item_points),
                system: &mut session.trigger_system,
                bridge: &session.trigger_volume_bridge,
                bindings: &app.trigger_bindings,
                slot_table: ctx.slot_table.clone(),
                script_ctx: Some(ctx.clone()),
                auto_close_timers: Some(auto_close),
                use_edges: &presses.use_pressed,
            }),
            |_, _, _| {},
            |registry| scripting.evaluate_pending_in_tick_impacts(registry),
            TimingGate::OFF,
        );
        drop((data_registry, friendly_fire));
        self.anim_time += f64::from(DT);
        let shots: Vec<Shot> = tick
            .trap_projectile_spawns
            .iter()
            .map(|spawn| {
                let launched = ctx
                    .registry
                    .borrow()
                    .get_component::<ProjectileComponent>(spawn.projectile)
                    .unwrap()
                    .clone();
                Shot {
                    tick: self.tick,
                    trap: launched.owner_pawn,
                    projectile: spawn.projectile,
                    class: spawn.descriptor_class.clone(),
                    launched,
                }
            })
            .collect();
        for emission in tick.weapon.iter().filter(|e| e.address == "activate") {
            if let Emitter::Entity { id, .. } = emission.emitter {
                self.fire_cues.push((self.tick, id, emission.shot_id));
            }
        }
        self.own_shots += crate::viewmodel::motion::signals::shots_by(self.pawn, &tick.weapon);
        self.shots.extend(shots.iter().cloned());
        session
            .scripting
            .scheduler
            .evaluate(&tick.trigger_exit_fires);
        deaths.extend(tick.death.iter().cloned());

        session.scripting.dispatch_npc_life_state_entries();
        let mut player_event_residuals = Vec::new();
        app.player_events
            .run_tick(&ctx, (&tick).into(), &mut player_event_residuals);

        let registries = || ResidualRegistries {
            sequence: &session.scripting.sequence_registry,
            reaction: &session.scripting.reaction_registry,
            system: &session.scripting.system_registry,
        };
        let mut follow_ups = drain_frame_named_events(
            NamedFrameEvents {
                movement: &[],
                ai: &[],
                observer: &[],
                weapon: &[],
                movers: &[],
                deaths: &deaths,
                moments: &EventMoments::default(),
            },
            &session.scripting,
            &ctx,
        );
        postretro_sim::residual_drain::drain_frame_residuals(
            &tick.trigger_residuals,
            &app.trigger_bindings,
            &session.trigger_system,
            &player_event_residuals,
            &app.player_events,
            &session.scripting.scheduler,
            registries(),
            &ctx,
            &mut follow_ups,
            |player, registry| match player {
                PlayerId::Local(pawn) => registry.seat_for_pawn(pawn),
                PlayerId::Remote(_) => None,
            },
        );
        postretro_sim::teleporter_system::drain_teleport_residuals(
            &tick.teleport_residuals,
            &app.teleporter_bindings,
            &session.scripting.scheduler,
            registries(),
            &ctx,
            &mut follow_ups,
        );
        postretro_sim::item_taken::drain_item_taken_residuals(
            &tick.item_taken_residuals,
            &app.item_points,
            &session.scripting.scheduler,
            registries(),
            &ctx,
            &mut follow_ups,
        );
        if !follow_ups.is_empty() {
            dispatch_deferred_named_events_with_sequences(
                follow_ups,
                &ctx.data_registry.borrow(),
                &session.scripting.sequence_registry,
                &session.scripting.reaction_registry,
                &session.scripting.system_registry,
                &ctx,
            );
        }
        session.scripting.scheduler.drain_landings(
            &ctx.data_registry.borrow(),
            &session.scripting.sequence_registry,
            &session.scripting.reaction_registry,
            &session.scripting.system_registry,
            &ctx,
        );
        session.scripting.settle_frame_end_impacts(false);
        crate::impact_effects::run_end_of_frame_removal_pass(
            &mut ctx.registry.borrow_mut(),
            |removal| {
                let fired = removal.report_to_progress(&mut session.progress_tracker);
                session.pending_death_events.extend(fired);
            },
        );
        app.dispatch_state_crossings();
        self.tick += 1;
        shots
    }

    pub(super) fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame();
        }
    }
}
