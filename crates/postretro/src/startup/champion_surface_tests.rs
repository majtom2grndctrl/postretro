// The dev champion as shipped: `closet-reveal.map` compiled by `prl-build`,
// installed under the real dev mod with the real models' clips, then ticked
// with the real AI, triggers, statuses, impact policies and level script.
// See: context/lib/entity_model.md §7c · context/lib/scripting.md §12

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::{
    DamageContext, DamageProducer, HealthComponent, apply_damage_with_context,
};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::{ComponentKind, EntityId, KinematicMoverComponent, ScriptCtx, Transform};
use postretro_foundation::DamagePayload;
use postretro_physics::movement::MovementInput;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences;
use postretro_sim::nav::NavGraph;
use postretro_sim::residual_drain::ResidualRegistries;
use postretro_sim::sim::{PostMovementCommand, SimCommand, TimingGate, TriggerTickContext};
use postretro_sim::trigger_system::PlayerId;
use postretro_test_log_capture::LogCapture;

use super::teleporters_surface_tests::{
    compile, register_teleporter_and_trigger_primitives, workspace,
};
use crate::coop_fixture_tests::initialize_dev_mod;
use crate::frame_loop::event_moments::EventMoments;
use crate::frame_loop::named_drains::{NamedFrameEvents, drain_frame_named_events};
use crate::sim::simulate_tick_with_presentation_aim;
use crate::startup::StartupTimings;
use crate::startup::lifecycle::tests::{script_ctx, test_app};
use crate::startup::lifecycle::{WorldInstallHandles, install_world_cpu};

const DT: f32 = 1.0 / 60.0;
const SECOND: usize = 60;
/// Frames in which an enemy no player is near takes a decide: 2 s, and slack.
const DORMANT_DECIDE: usize = 150;
/// A break takes 60 points: three of these.
const HIT: f32 = 20.0;
/// The policy's marker lives 2 s; the fall and the rise add 1.9 s at most.
const KNOCKDOWN: usize = 5 * SECOND;

/// What one frame left on the champion.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    path: String,
    drawn: String,
    /// Shots of its own launched on this frame.
    shots: usize,
}

struct Level {
    app: crate::App,
    ctx: ScriptCtx,
    ai: postretro_ai::AiRuntime,
    nav: Option<NavGraph>,
    pawn: EntityId,
    champion: EntityId,
    /// Damage the pawn deals the champion on the next frame.
    hit: Option<f32>,
    input_tick: u32,
    anim_time: f64,
}

impl Level {
    /// The shipped level, and the warnings its load raised.
    fn load() -> (Self, Vec<String>) {
        let out = tempfile::tempdir().unwrap();
        let world = compile("closet-reveal", out.path());
        let capture = LogCapture::start();
        let mut app = test_app();
        let ctx = script_ctx(&app);
        let mut primitives = PrimitiveRegistry::new();
        crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
        initialize_dev_mod(&mut app, &primitives);
        register_teleporter_and_trigger_primitives(&mut app, &ctx);
        {
            let scripting = &mut app.session.as_mut().unwrap().scripting;
            postretro_sim::status_commands::register_status_reactions(
                &mut scripting.reaction_registry,
                Rc::new(Cell::new(true)),
            );
            crate::scripting::reactions::registry::register_sequenced_spawner_primitives(
                &mut scripting.sequence_registry,
                ctx.clone(),
                scripting.spawn_context.clone(),
            );
        }

        let content_root = workspace().join("content/dev");
        let mut nav = crate::startup::lifecycle::install_world_gravity_and_nav(&world, &ctx);
        let products = {
            let session = app.session.as_mut().unwrap();
            app.presentation.light_bridge.populate_from_level(
                &world.lights,
                &mut ctx.registry.borrow_mut(),
                0,
            );
            let handles = WorldInstallHandles {
                npc_volumes: Default::default(),
                light_bridge: &app.presentation.light_bridge,
                world: &world,
                script_ctx: &ctx,
                command_diagnostics: session.scripting.command_diagnostics.clone(),
                mover_auto_close_ms: crate::runtime_movers::ENGINE_AUTO_CLOSE_MS,
                spawn_context: session.scripting.spawn_context.clone(),
                content_root: &content_root,
                active_level_tags: &[],
                agent_params: nav.as_ref().map(|graph| graph.agent_params()),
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
                suppress_host_replicated: false,
                suppress_boot_pawn: false,
                frontend_backdrop: false,
                seat_table: None,
                spawn_checkpoint: None,
                spawn_checkpoint_seam: false,
                run_memory: None,
            };
            // The real models' clips, so a declared state without one warns.
            install_world_cpu(handles, &mut StartupTimings::new(), |models, clips| {
                for model in models {
                    crate::startup::lifecycle::model_clip_entry(&model.result)
                        .insert_into(clips, &model.handle);
                }
                crate::scripting_systems::hit_zones::ModelLoadWarningOwner::GameSide
            })
        };
        let collision =
            crate::level_load::LevelCollision::from_level(&world).expect("static collision builds");
        app.collision_world = collision.static_world;
        app.kinematic_mover_colliders = collision.movers;
        app.rebuild_active_system_reaction_bindings();
        app.kinematic_mover_tick_states = products.mover_tick_states;
        if let Some(graph) = nav.as_mut() {
            postretro_sim::nav::install_mover_records(
                graph,
                &ctx.registry.borrow(),
                &mut app.kinematic_mover_tick_states,
            );
        }
        app.trigger_bindings = products.trigger_bindings;
        app.teleporter_bindings = products.teleporter_bindings;
        app.rebuild_player_events(false);

        let (pawn, champion) = {
            let mut registry = ctx.registry.borrow_mut();
            let pawn = registry.local_player_pawn().expect("the boot pawn spawned");
            // It outlives any fight here.
            let mut health = registry
                .get_component::<HealthComponent>(pawn)
                .unwrap()
                .clone();
            health.max = 1.0e6;
            health.current = 1.0e6;
            registry.set_component(pawn, health).unwrap();
            let champions: Vec<EntityId> = registry
                .query_by_component_and_tag(ComponentKind::Brain, Some("champion"))
                .map(|(id, _)| id)
                .collect();
            assert_eq!(champions.len(), 1, "the map places one champion");
            postretro_entities::components::mesh::resolve_pending_animation_stamps(
                &mut registry,
                0.0,
            );
            (pawn, champions[0])
        };
        let warnings = capture
            .records()
            .into_iter()
            .filter(|record| record.level <= log::Level::Warn)
            .map(|record| record.message)
            .collect();
        let level = Self {
            app,
            ctx,
            ai: postretro_ai::AiRuntime::new(),
            nav,
            pawn,
            champion,
            hit: None,
            input_tick: 0,
            anim_time: 0.0,
        };
        (level, warnings)
    }

    fn position(&self, id: EntityId) -> Vec3 {
        self.ctx
            .registry
            .borrow()
            .get_component::<Transform>(id)
            .unwrap()
            .position
    }

    /// Stand the pawn at `at`'s place on the floor plan.
    fn place(&self, at: Vec3) {
        let mut registry = self.ctx.registry.borrow_mut();
        let mut transform = *registry.get_component::<Transform>(self.pawn).unwrap();
        transform.position.x = at.x;
        transform.position.z = at.z;
        registry.set_component(self.pawn, transform).unwrap();
    }

    /// The centre of the pressure plate that starts the reveal.
    fn plate(&self) -> Vec3 {
        let registry = self.ctx.registry.borrow();
        let bridge = &self.app.session.as_ref().unwrap().trigger_volume_bridge;
        let plates: Vec<Vec3> = registry
            .query_by_component_and_tag(ComponentKind::TriggerVolume, Some("closet_reveal_plate"))
            .map(|(id, _)| {
                let (min, max) = bridge.aabb(id).expect("the plate is bridged");
                (min + max) * 0.5
            })
            .collect();
        assert_eq!(plates.len(), 1, "one reveal plate");
        plates[0]
    }

    fn door_started(&self) -> bool {
        let registry = self.ctx.registry.borrow();
        registry
            .query_by_component_and_tag(ComponentKind::KinematicMover, Some("closet_door"))
            .any(|(id, _)| {
                registry
                    .get_component::<KinematicMoverComponent>(id)
                    .unwrap()
                    .started
            })
    }

    fn health(&self, id: EntityId) -> f32 {
        self.ctx
            .registry
            .borrow()
            .get_component::<HealthComponent>(id)
            .unwrap()
            .current
    }

    fn status(&self, name: &str) -> u16 {
        let registry = self.ctx.registry.borrow();
        let index = registry
            .defense_vocabulary()
            .status_index(name)
            .unwrap_or_else(|| panic!("the dev mod registers `{name}`"));
        u16::try_from(index).unwrap()
    }

    fn marked(&self, name: &str) -> bool {
        let status = self.status(name);
        let registry = self.ctx.registry.borrow();
        registry.has_status(self.champion, status)
    }

    fn unmark(&self, name: &str) {
        let status = self.status(name);
        let mut registry = self.ctx.registry.borrow_mut();
        registry.clear_status(self.champion, status);
    }

    /// The map-placed residents that wait with aggro off, and whether each is
    /// still waiting.
    fn residents_waiting(&self) -> Vec<bool> {
        self.ctx
            .registry
            .borrow()
            .query_by_component_and_tag(ComponentKind::Brain, Some("closet"))
            .map(|(_, brain)| {
                let postretro_entities::ComponentValue::Brain(brain) = brain else {
                    unreachable!("a brain query yields brains");
                };
                !brain.aggro_armed
            })
            .collect()
    }

    fn seen(&self, shots: usize) -> Seen {
        let registry = self.ctx.registry.borrow();
        let brain = registry
            .get_component::<BrainComponent>(self.champion)
            .expect("the champion lives");
        let mesh = registry
            .get_component::<MeshComponent>(self.champion)
            .unwrap();
        Seen {
            path: brain.active_path_names().join("/"),
            drawn: mesh.animation.as_ref().unwrap().current_state.clone(),
            shots,
        }
    }

    /// One single-player host frame of one fixed tick: the authoritative tick,
    /// then the frame-end drains in `frame_loop` order.
    fn frame(&mut self) -> Seen {
        let ctx = self.ctx.clone();
        let (pawn, champion, mut hit) = (self.pawn, self.champion, self.hit.take());
        let ai = &mut self.ai;
        let app = &mut self.app;
        let session = app.session.as_mut().unwrap();
        session.scripting.scheduler.begin_frame();
        let mut deaths = std::mem::take(&mut session.pending_death_events);
        let edges: HashMap<PlayerId, bool> = HashMap::new();
        let released = postretro_sim::weapon::FireButtonState {
            pressed: false,
            active: false,
        };
        let command = SimCommand {
            quick_button: Default::default(),
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
            assist_held: false,
            input_tick: self.input_tick,
            movement: MovementInput {
                wish_dir: glam::Vec2::ZERO,
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
                facing_yaw: 0.0,
                facing_pitch: 0.0,
            },
            fire_button: released,
            reload: false,
            secondary_button: released,
            activation: postretro_foundation::ActivationInput::default(),
            firing_slot: 0,
            select_slot: None,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        };
        self.input_tick += 1;
        let auto_close = session.scripting.auto_close_timers.clone();
        let scripting = &mut session.scripting;
        let data = ctx.data_registry.borrow();
        let friendly_fire = ctx.friendly_fire.borrow();
        let tick = simulate_tick_with_presentation_aim(
            ctx.registry.clone(),
            &app.collision_world,
            &session.hit_zone_store,
            self.nav.as_ref(),
            postretro_collision::EnvironmentView::level_only(ctx.gravity.get()),
            false,
            self.anim_time,
            (0.0, 0.0),
            &mut session.progress_tracker,
            |registry, tick_dt, step, host| {
                if let Some(amount) = hit.take() {
                    let mut context =
                        DamageContext::new("champion-fixture", DamageProducer::InTick);
                    context.attacker = Some(pawn);
                    apply_damage_with_context(
                        registry,
                        champion,
                        &DamagePayload {
                            amount,
                            impulse: Vec3::ZERO,
                            damage_type: None,
                        },
                        context,
                    );
                    postretro_sim::ai_host::AiHost::on_impact(host, registry);
                }
                postretro_ai::run_ai_step(registry, ai, tick_dt, step, host)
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
            &mut Default::default(),
            &mut Default::default(),
            &data.entities,
            data.entity_types_generation(),
            &data.factions,
            ctx.faction_sentiment.as_ref(),
            &friendly_fire,
            data.default_weapon_placement.as_ref(),
            &Default::default(),
            Some(TriggerTickContext {
                teleporters: Some(&app.teleporter_bindings),
                seams: None,
                item_points: None,
                system: &mut session.trigger_system,
                bridge: &session.trigger_volume_bridge,
                bindings: &app.trigger_bindings,
                slot_table: ctx.slot_table.clone(),
                script_ctx: Some(ctx.clone()),
                auto_close_timers: Some(auto_close),
                use_edges: &edges,
            }),
            |_, _, _| {},
            |registry| scripting.evaluate_pending_in_tick_impacts(registry),
            TimingGate::OFF,
        );
        drop(friendly_fire);
        drop(data);
        self.anim_time += f64::from(DT);
        let shots = tick
            .enemy_projectile_spawns
            .iter()
            .filter(|spawn| {
                ctx.registry
                    .borrow()
                    .get_component::<ProjectileComponent>(spawn.projectile)
                    .is_ok_and(|shot| shot.owner_pawn == champion)
            })
            .count();

        session.scripting.dispatch_npc_life_state_entries();
        session.scripting.dispatch_npc_progress(tick.npc_progress);
        session
            .scripting
            .scheduler
            .evaluate(&tick.trigger_exit_fires);
        deaths.extend(tick.death.iter().cloned());
        let mut follow_ups = drain_frame_named_events(
            NamedFrameEvents {
                movement: &[],
                ai: &tick.ai,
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
            &[],
            &app.player_events,
            &session.scripting.scheduler,
            ResidualRegistries {
                sequence: &session.scripting.sequence_registry,
                reaction: &session.scripting.reaction_registry,
                system: &session.scripting.system_registry,
            },
            &ctx,
            &mut follow_ups,
            |player, registry| match player {
                PlayerId::Local(pawn) => registry.seat_for_pawn(pawn),
                PlayerId::Remote(_) => None,
            },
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
        self.seen(shots)
    }

    fn run(&mut self, frames: usize) -> Vec<Seen> {
        (0..frames).map(|_| self.frame()).collect()
    }

    /// Run until `done` holds after a frame, `limit` frames at most.
    fn run_until(&mut self, limit: usize, done: impl Fn(&Self, &Seen) -> bool) -> Vec<Seen> {
        let mut log = Vec::new();
        loop {
            let seen = self.frame();
            log.push(seen);
            if done(self, log.last().unwrap()) {
                return log;
            }
            assert!(
                log.len() < limit,
                "not within {limit} frames: {:?}",
                steps(&log)
            );
        }
    }

    fn hit(&mut self, amount: f32) -> Seen {
        self.hit = Some(amount);
        self.frame()
    }
}

/// The activities a log walks through, each once per stay.
fn steps(log: &[Seen]) -> Vec<&str> {
    let mut steps: Vec<&str> = log.iter().map(|seen| seen.path.as_str()).collect();
    steps.dedup();
    steps
}

fn posed(seen: &Seen) -> bool {
    seen.path == "pose" && seen.drawn == "reveal_hold" && seen.shots == 0
}

// The reveal as an owner plays it: the pose holds behind the closed door and
// in plain sight once it opens, until the level script clears the marker.
// Then the champion fights. The residents wake on the reveal's own step.
#[test]
fn reveal_champion_holds_its_pose_until_the_script_clears_it_and_then_fights() {
    let (mut level, warnings) = Level::load();
    let ours: Vec<&String> = warnings
        .iter()
        .filter(|warning| {
            // The lint, a clip the model lacks, the placement and the script.
            let needles = ["staggered", "names clip", "closet_champion @", "Status"];
            needles.iter().any(|needle| warning.contains(needle))
        })
        .collect();
    assert!(ours.is_empty(), "the champion loads cleanly: {ours:?}");

    level.frame();
    assert!(level.marked("posed"), "the level marks it as it loads");
    level.run_until(DORMANT_DECIDE, |_, seen| posed(seen));
    assert!(
        level.run(SECOND).iter().all(posed),
        "behind the closed door"
    );
    assert_eq!(level.residents_waiting(), [true, true]);

    level.place(level.plate());
    let opening = level.run_until(2 * SECOND, |level, _| level.door_started());
    assert!(opening.iter().all(posed));
    assert!(
        level.residents_waiting().iter().all(|waiting| !waiting),
        "the reveal wakes every resident"
    );

    let shown = level.run_until(3 * SECOND, |level, _| !level.marked("posed"));
    assert!(
        shown.len() > SECOND,
        "the open door shows the pose: {} frames",
        shown.len()
    );
    assert!(shown[..shown.len() - 1].iter().all(posed));

    let fight = level.run_until(20 * SECOND, |_, seen| seen.shots > 0);
    assert!(
        steps(&fight).iter().any(|path| path.starts_with("engage")),
        "it comes alive: {:?}",
        steps(&fight)
    );
    // The residents are on its side: nobody else in the closet hurts it.
    level.run(5 * SECOND);
    assert_eq!(level.health(level.champion), 300.0);
}

// Three hits reach the poise limit. The champion falls, sits until the marker
// runs out, gets up and fights on; every hit's damage lands, and it fires
// nothing until it is up.
#[test]
fn hits_bring_the_champion_down_and_it_gets_up_and_fights_on() {
    let (mut level, _) = Level::load();
    level.run_until(DORMANT_DECIDE, |_, seen| posed(seen));
    level.unmark("posed");
    // The pawn stands with it in the closet.
    level.place(level.position(level.champion) + Vec3::new(1.4, 0.0, 0.3));
    let full = level.health(level.champion);
    assert_eq!(full, 300.0);
    level.run_until(20 * SECOND, |_, seen| seen.shots > 0);

    for _ in 0..2 {
        assert!(!level.hit(HIT).path.starts_with("knockdown"));
        assert!(!level.marked("broken"), "short of the limit");
    }
    let broken_at = level.health(level.champion);
    let first = level.hit(HIT);
    assert!(level.marked("broken"), "the third hit breaks it");
    let mut down = vec![first];
    down.extend(level.run_until(SECOND, |_, seen| seen.path == "knockdown/sit"));
    // Free hits: they land, and add no poise.
    for _ in 0..3 {
        down.push(level.hit(HIT));
    }
    assert_eq!(level.health(level.champion), broken_at - 4.0 * HIT);
    down.extend(level.run_until(KNOCKDOWN, |_, seen| seen.path.starts_with("engage")));

    let down: Vec<Seen> = down
        .into_iter()
        .skip_while(|seen| !seen.path.starts_with("knockdown"))
        .collect();
    let (up, down) = down.split_last().unwrap();
    assert!(up.path.starts_with("engage"));
    assert_eq!(
        steps(down),
        ["knockdown/fall", "knockdown/sit", "knockdown/rise"]
    );
    for seen in down {
        let clip = match seen.path.as_str() {
            "knockdown/fall" => "knocked_back",
            "knockdown/sit" => "sit_dazed",
            _ => "get_up",
        };
        assert_eq!(seen.drawn, clip, "each stage draws its own clip");
        assert_eq!(seen.shots, 0, "a champion on the floor fires nothing");
    }
    level.run_until(20 * SECOND, |_, seen| seen.shots > 0);
}

// The knockdown's one-shot stages end by `animationDone`, and the held ones
// loop. The champion on the open map answers to the poise policy's tag.
#[test]
fn champion_clips_and_placement_match_the_recipe() {
    let mut app = test_app();
    let ctx = script_ctx(&app);
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let manifest = initialize_dev_mod(&mut app, &primitives);
    let entity = |name: &str| {
        manifest
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("dev content registers `{name}`"))
    };
    let champion = entity("cannon_champion");
    let states = &champion.mesh.as_ref().unwrap().animations;
    for (state, loops) in [
        ("knocked_back", false),
        ("sit_dazed", true),
        ("get_up", false),
        ("reveal_hold", true),
    ] {
        assert_eq!(states[state].looping, loops, "`{state}`");
    }
    // The stock brute keeps its health and its graph.
    let brute = entity("cannon_brute");
    assert_eq!(brute.health.as_ref().unwrap().max, 100.0);
    assert!(
        !brute
            .behavior
            .as_ref()
            .unwrap()
            .envelope
            .activities
            .contains_key("knockdown")
    );

    let map =
        std::fs::read_to_string(workspace().join("content/dev/maps/movement-feel.map")).unwrap();
    let placed: Vec<&str> = map
        .split("\n{\n")
        .filter(|entity| entity.contains("\"classname\" \"cannon_champion\""))
        .collect();
    assert_eq!(placed.len(), 1);
    assert!(placed[0].contains("\"_tags\" \"enemy champion\""));
}
