// A fight for the staggered-activity proofs: enemies and a pawn run through the
// host's scheduled fixed tick, with real shots, impact policies, statuses and
// tiers.
// See: context/lib/entity_model.md §7c

use std::sync::Arc;

use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, glass};
use postretro_entities::NamedReaction;
use postretro_entities::components::inventory::Inventory;
use postretro_foundation::{ActivationTrigger, KnockbackDescriptor};
use postretro_scripting_core::reaction_dispatch::fire_named_event_with_sequences;
use postretro_scripting_core::reaction_registry::{
    ReactionPrimitiveRegistry, SystemReactionRegistry,
};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_sim::npc_perception::test_support::{Row, centre, three_arenas};
use postretro_sim::npc_perception::{GhostLinkCells, NpcPerception, resolve_ai_lead};
use postretro_sim::npc_tiers::{NpcScheduler, NpcTier, ScheduleInput};
use postretro_sim::weapon::test_fixtures::weapon_component;

use super::*;

/// The pawn's cell and the enemy's, both in arena 0, the enemy facing the pawn
/// 8 m away. An enemy at [`UNSEEN_CELL`] is in an arena no pawn perceives.
const PAWN_CELL: usize = 7;
pub(super) const ENEMY_CELL: usize = 3;
pub(super) const UNSEEN_CELL: usize = 23;
/// A standing capsule's centre above the floor.
const STANDING_Y: f32 = 0.9;

/// The pawn's next shot.
#[derive(Debug, Clone, Copy)]
pub(super) struct Gun {
    pub(super) damage: f32,
    pub(super) pellets: u32,
    pub(super) knockback: Option<KnockbackDescriptor>,
}

impl Gun {
    pub(super) fn of(damage: f32) -> Self {
        Self {
            damage,
            pellets: 1,
            knockback: None,
        }
    }
}

/// What one tick left on the enemy.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub(super) path: String,
    pub(super) drawn: String,
    pub(super) clip_time: f64,
    pub(super) flinching: bool,
    pub(super) target: Option<EntityId>,
    /// It attacked on this tick: the pawn lost health.
    pub(super) attacked: bool,
    pub(super) holds_turn: bool,
    pub(super) requests_turn: bool,
}

impl Seen {
    /// In a knockdown, at the root or inside another activity.
    pub(super) fn down(&self) -> bool {
        self.path.split('/').any(|name| name == "knockdown")
    }
}

/// A pawn and its enemies on a flat floor, ticked as the host ticks them: at
/// the shipped decide rate, noticing through the awareness meters, on tiers.
pub(super) struct Fight {
    ctx: ScriptCtx,
    policies: ImpactPolicyRuntime,
    pub(super) ai: AiRuntime,
    scheduler: NpcScheduler,
    level: Row,
    nav: crate::nav::NavGraph,
    world: CollisionWorld,
    clips: HitZoneStore,
    mesh: MeshComponent,
    movers: MoverTickStateTable,
    touch: TouchSystem,
    progress: ProgressTracker,
    reactions: ReactionPrimitiveRegistry,
    pub(super) pawn: EntityId,
    gun: EntityId,
    /// The enemy the pawn fires at on the next tick.
    shot_at: Option<EntityId>,
    input_tick: u32,
}

impl Fight {
    /// A fight whose hits run `policies`.
    pub(super) fn new(policies: Vec<ImpactEventDescriptor>) -> Self {
        let ctx = ScriptCtx::new();
        let level = three_arenas();
        let (mesh, clips, _) = rig(vec![
            looping("aim", 2.0, &[]),
            one_shot(FALL_CLIP, FALL_S, &[]),
            looping(SIT_CLIP, SIT_S, &[]),
            one_shot(RISE_CLIP, RISE_S, &[]),
            one_shot(DEATH, 0.5, &[]),
            one_shot("smash", 1.0, &[("hit", 0.5)]),
            looping("jump_loop", 1.0, &[]),
        ]);
        let (pawn, gun) = {
            let mut reg = ctx.registry.borrow_mut();
            let statuses = serde_json::json!([
                { "kind": "status", "name": "broken", "damage": 0, "tickMs": 100, "durationMs": 2000 },
                { "kind": "status", "name": "held", "damage": 0, "tickMs": 100 },
                { "kind": "status", "name": "brief", "damage": 0, "tickMs": 100, "durationMs": BRIEF_MS },
            ]);
            reg.set_defense_vocabulary(Arc::new(
                postretro_foundation::defense::DefenseVocabulary {
                    statuses: postretro_foundation::status::parse_statuses(Some(&statuses), |_| {
                        None
                    })
                    .expect("valid markers"),
                    ..Default::default()
                },
            ));
            let pawn = spawn_player(&mut reg, centre(&level, PAWN_CELL) + Vec3::Y);
            let mut health = reg.get_component::<HealthComponent>(pawn).unwrap().clone();
            health.max = 1.0e6;
            health.current = 1.0e6;
            reg.set_component(pawn, health).unwrap();
            let gun = reg.spawn(Transform::default());
            // An inventory drops a slot whose entity is no weapon.
            reg.set_component(gun, weapon_component(ActivationTrigger::Press, 10.0))
                .unwrap();
            let mut inventory = Inventory::default();
            inventory.wieldables[0] = Some(gun);
            reg.set_component(pawn, inventory).unwrap();
            reg.mark_local_player_pawn(pawn).unwrap();
            (pawn, gun)
        };
        ctx.data_registry.borrow_mut().life_state_names = vec!["living".into(), "down".into()];
        let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
        runtime.replace_global_events(policies);
        let mut reactions = ReactionPrimitiveRegistry::new();
        postretro_sim::scripting::reactions::registry::register_emitter_reaction_primitives(
            &mut reactions,
        );
        postretro_sim::scripting::reactions::registry::register_npc_state_reaction_primitives(
            &mut reactions,
        );
        postretro_sim::status_commands::register_status_reactions(
            &mut reactions,
            Rc::new(std::cell::Cell::new(true)),
        );
        Self {
            ctx,
            policies: runtime,
            ai: AiRuntime::new(),
            scheduler: fresh_scheduler(&level),
            level,
            nav: crate::nav::NavGraph::from_section(&walkable()),
            world: floor(false),
            clips,
            mesh,
            movers: MoverTickStateTable::default(),
            touch: TouchSystem::default(),
            progress: ProgressTracker::new(),
            reactions,
            pawn,
            gun,
            shot_at: None,
            input_tick: 0,
        }
    }

    /// Replace the fixture's markers with those a mod registered.
    pub(super) fn register_statuses(
        &self,
        vocabulary: postretro_foundation::defense::DefenseVocabulary,
    ) {
        self.reg().set_defense_vocabulary(Arc::new(vocabulary));
    }

    pub(super) fn reg(&self) -> std::cell::RefMut<'_, EntityRegistry> {
        self.ctx.registry.borrow_mut()
    }

    /// A 1000-point enemy on `graph` at `cell`, answering to the tags
    /// `champion` and `boss`.
    pub(super) fn spawn(&mut self, cell: usize, graph: &BehaviorGraphDescriptor) -> EntityId {
        let position = centre(&self.level, cell) + Vec3::Y * STANDING_Y;
        let mut reg = self.ctx.registry.borrow_mut();
        let enemy = spawn_enemy(
            &mut reg,
            position,
            BrainComponent::from_graph(graph),
            1000.0,
        );
        reg.set_component(enemy, self.mesh.clone()).unwrap();
        set_enemy_hitbox(
            &mut reg,
            enemy,
            Hitbox {
                half_extents: Vec3::new(0.35, 0.9, 0.35),
                offset: Vec3::ZERO,
            },
        );
        reg.set_tags(enemy, vec!["champion".into(), "boss".into()])
            .unwrap();
        enemy
    }

    /// Another player's pawn at `cell`.
    pub(super) fn join(&mut self, cell: usize) -> EntityId {
        let position = centre(&self.level, cell) + Vec3::Y;
        spawn_player(&mut self.reg(), position)
    }

    /// Give `enemy` a living state and a `down` one.
    pub(super) fn bind_life_states(&self, enemy: EntityId) {
        self.reg()
            .bind_npc_life_states(enemy, Some(&life_states()), None);
    }

    /// Hide the enemy at [`ENEMY_CELL`] from the pawn's cell, or show it.
    pub(super) fn cover(&mut self, covered: bool) {
        self.world = floor(covered);
    }

    /// Stand a pane that passes sight and stops blows where [`Self::cover`]
    /// stands its wall.
    pub(super) fn glaze(&mut self) {
        self.world = SurfacedLevel::default()
            .with_box(
                Vec3::new(-10.0, -1.0, -30.0),
                Vec3::new(70.0, 0.0, 30.0),
                TextureSurface::Opaque,
            )
            .with_pane(Vec3::X, COVER_AT, 0.02, glass())
            .build();
    }

    /// Fire `gun` at `enemy` on the next tick.
    pub(super) fn shoot(&mut self, enemy: EntityId, gun: Gun) {
        let mut weapon = weapon_component(ActivationTrigger::Press, 10.0);
        weapon.damage = gun.damage;
        weapon.pellet_count = gun.pellets;
        weapon.knockback = gun.knockback;
        weapon.range = 100.0;
        weapon.credit_source = "weapon.test".to_string();
        self.reg().set_component(self.gun, weapon).unwrap();
        self.shot_at = Some(enemy);
    }

    /// Run a level script's reaction on every entity tagged `boss`.
    pub(super) fn script(&mut self, primitive: &str, args: serde_json::Value) {
        let mut reg = self.ctx.registry.borrow_mut();
        let targets: Vec<EntityId> = reg
            .iter_with_kind(postretro_entities::ComponentKind::Brain)
            .map(|(id, _)| id)
            .filter(|&id| {
                reg.get_tags(id)
                    .is_ok_and(|tags| tags.iter().any(|tag| tag == "boss"))
            })
            .collect();
        assert!(!targets.is_empty(), "fixture: a boss");
        self.reactions
            .dispatch(primitive, &mut reg, &targets, &args)
            .expect("the reaction runs");
    }

    /// Install a level script's `reactions` and fire the one named `event`.
    pub(super) fn fire(&mut self, event: &str, reactions: Vec<NamedReaction>) {
        self.ctx
            .data_registry
            .borrow_mut()
            .populate_level(reactions, Vec::new(), &[]);
        let _ = fire_named_event_with_sequences(
            event,
            &self.ctx.data_registry.borrow(),
            &SequencedPrimitiveRegistry::new(),
            &self.reactions,
            &SystemReactionRegistry::new(),
            &self.ctx,
            None,
        );
    }

    /// `npcs({ tag: "boss" }).applyStatus(name)`, or its clear.
    pub(super) fn mark(&mut self, name: &str) {
        self.script("applyStatus", status_args(name));
    }

    /// Apply `status` to `enemy` alone.
    pub(super) fn mark_one(&mut self, enemy: EntityId, status: u16) {
        use postretro_entities::components::statuses::StatusApplier;
        let mut reg = self.reg();
        let source = reg.intern_status_source("test.level");
        reg.apply_status(enemy, status, StatusApplier::Source(source), source, None);
    }

    /// Make `attack` on `enemy` draw one of the first token.
    pub(super) fn set_draws(&mut self, enemy: EntityId, attack: &str) {
        crate::ai_tests::attack_turn_ticks::set_draws(
            &self.ctx.registry.borrow(),
            &mut self.ai,
            &[],
            enemy,
            attack,
            &[(0, 1)],
        );
    }

    pub(super) fn clear(&mut self, name: &str) {
        self.script("clearStatus", status_args(name));
    }

    pub(super) fn tick(&mut self) {
        let shot = self.shot_at.take();
        let (origin, direction) = {
            let reg = self.reg();
            let at = |id| reg.get_component::<Transform>(id).unwrap().position;
            let origin = at(self.pawn) + Vec3::Y * 0.2;
            let toward = shot.map_or(Vec3::NEG_X, |enemy| at(enemy) - origin);
            (origin, toward.normalize())
        };
        let button = postretro_sim::weapon::FireButtonState {
            pressed: shot.is_some(),
            active: shot.is_some(),
        };
        let Self {
            ctx,
            policies,
            ai,
            scheduler,
            level,
            nav,
            world,
            clips,
            movers,
            touch,
            progress,
            input_tick,
            ..
        } = self;
        *input_tick += 1;
        let _ = crate::sim::simulate_tick_scheduled(
            ctx.registry.clone(),
            world,
            clips,
            Some(&*nav),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            false,
            0.0,
            (0.0, 0.0),
            progress,
            crate::tick_runner!(&mut *ai),
            Some(ScheduleInput {
                level: &*level,
                scheduler,
            }),
            &[],
            movers,
            &[],
            &SimCommand {
                quick_button: Default::default(),
                attack_mode_selector: Default::default(),
                attack_mode_press: None,
                assist_held: false,
                input_tick: *input_tick,
                secondary_button: postretro_sim::weapon::FireButtonState {
                    pressed: false,
                    active: false,
                },
                activation: postretro_foundation::ActivationInput::default(),
                movement: MovementInput {
                    wish_dir: Vec2::ZERO,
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
                fire_button: button,
                reload: false,
                firing_slot: 0,
                select_slot: None,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
            },
            |_| PostMovementCommand {
                aim_origin: origin,
                aim_direction: direction,
            },
            DT,
            touch,
            &mut Default::default(),
            &[],
            0,
            &FactionRegistry::default(),
            &RefCell::new(FactionSentimentState::default()),
            &Default::default(),
            None,
            &Default::default(),
            None,
            |_, _, _| {},
            |registry| policies.evaluate_pending_in_registry(registry),
            crate::sim::TimingGate::OFF,
        );
    }

    /// Run `ticks` ticks, calling `before` ahead of each with its index.
    pub(super) fn run_with(
        &mut self,
        enemy: EntityId,
        ticks: usize,
        mut before: impl FnMut(&mut Self, usize),
    ) -> Vec<Seen> {
        (0..ticks)
            .map(|tick| {
                before(self, tick);
                let pawn_hp = self.health_of(self.pawn);
                self.tick();
                let attacked = self.health_of(self.pawn) < pawn_hp;
                let brain = self.brain(enemy);
                let reg = self.reg();
                Seen {
                    path: enemy_state_path(&reg, enemy),
                    drawn: enemy_animation(&reg, enemy),
                    clip_time: brain.clip_clock.time,
                    flinching: brain.clip_clock.flinch.is_some(),
                    target: brain.acquired_target,
                    attacked,
                    holds_turn: brain.attack_turns.holds_any(),
                    requests_turn: brain.attack_turns.request.is_some(),
                }
            })
            .collect()
    }

    pub(super) fn run(&mut self, enemy: EntityId, ticks: usize) -> Vec<Seen> {
        self.run_with(enemy, ticks, |_, _| {})
    }

    /// Run until `enemy` stands in `path` after a tick, `limit` ticks at most.
    pub(super) fn run_to(&mut self, enemy: EntityId, path: &str, limit: usize) -> Vec<Seen> {
        let mut log = Vec::new();
        while log.last().is_none_or(|seen: &Seen| seen.path != path) {
            assert!(log.len() < limit, "never reached {path}: {:?}", paths(&log));
            log.extend(self.run(enemy, 1));
        }
        log
    }

    /// Save and load the level around `enemy`: its components round-trip, its
    /// statuses are not saved, and the AI and the tiers start fresh.
    pub(super) fn save_and_restore(&mut self, enemy: EntityId) {
        use serde_json::{from_value, to_value};
        {
            let mut reg = self.ctx.registry.borrow_mut();
            let saved = to_value(reg.get_component::<BrainComponent>(enemy).unwrap()).unwrap();
            let brain: BrainComponent = from_value(saved).unwrap();
            let saved = to_value(reg.get_component::<AgentComponent>(enemy).unwrap()).unwrap();
            let agent: AgentComponent = from_value(saved).unwrap();
            let saved = to_value(reg.get_component::<HealthComponent>(enemy).unwrap()).unwrap();
            let health: HealthComponent = from_value(saved).unwrap();
            let saved = to_value(reg.get_component::<MeshComponent>(enemy).unwrap()).unwrap();
            let mut mesh: MeshComponent = from_value(saved).unwrap();
            // The load resolves clip indices again; a save leaves them out.
            let resolved = &self.mesh.animation.as_ref().unwrap().states;
            for (name, state) in &mut mesh.animation.as_mut().unwrap().states {
                state.clip_index = resolved[name].clip_index;
            }
            reg.set_component(enemy, brain).unwrap();
            reg.set_component(enemy, agent).unwrap();
            reg.set_component(enemy, health).unwrap();
            reg.set_component(enemy, mesh).unwrap();
            for status in [BROKEN, HELD] {
                reg.clear_status(enemy, status);
            }
        }
        self.ai = AiRuntime::new();
        self.scheduler = fresh_scheduler(&self.level);
    }

    pub(super) fn brain(&self, enemy: EntityId) -> BrainComponent {
        self.reg()
            .get_component::<BrainComponent>(enemy)
            .unwrap()
            .clone()
    }

    pub(super) fn path(&self, enemy: EntityId) -> String {
        enemy_state_path(&self.reg(), enemy)
    }

    pub(super) fn edit_brain(&self, enemy: EntityId, edit: impl FnOnce(&mut BrainComponent)) {
        let mut brain = self.brain(enemy);
        edit(&mut brain);
        self.reg().set_component(enemy, brain).unwrap();
    }

    pub(super) fn health_of(&self, id: EntityId) -> f32 {
        player_hp(&self.reg(), id)
    }

    pub(super) fn poise_of(&self, enemy: EntityId) -> f32 {
        self.reg()
            .get_component::<EntityStateComponent>(enemy)
            .map_or(0.0, |state| state.get("poise"))
    }

    pub(super) fn has(&self, enemy: EntityId, status: u16) -> bool {
        self.reg().has_status(enemy, status)
    }

    pub(super) fn yaw_of(&self, enemy: EntityId) -> f32 {
        yaw_from_rotation(
            self.reg()
                .get_component::<Transform>(enemy)
                .unwrap()
                .rotation,
        )
    }

    pub(super) fn tier(&self, enemy: EntityId) -> Option<NpcTier> {
        self.scheduler.tiers.tier(enemy)
    }

    /// Put `id` at `position`, keeping its rotation.
    pub(super) fn place(&self, id: EntityId, position: Vec3) {
        set_enemy_position(&mut self.reg(), id, position);
    }

    pub(super) fn position_of(&self, id: EntityId) -> Vec3 {
        self.reg().get_component::<Transform>(id).unwrap().position
    }
}

fn fresh_scheduler(level: &Row) -> NpcScheduler {
    let lead = resolve_ai_lead(None, level.residency.as_ref().map(|set| set.max_lead));
    NpcScheduler::new(NpcPerception::new(30, lead, GhostLinkCells::default()))
}

fn status_args(name: &str) -> serde_json::Value {
    serde_json::json!({ "status": { "kind": "status", "name": name } })
}

/// The floor below, less its far edges, as one region to walk on.
fn walkable() -> NavMeshSection {
    NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [0.0, 0.0, -28.0],
        cell_size: 1.0,
        dim_x: 60,
        dim_z: 56,
        agent_radius: 0.35,
        agent_height: 1.8,
        step_height: 0.4,
        max_slope_deg: 45.0,
        regions: vec![NavRegion {
            x0: 0,
            z0: 0,
            x1: 60,
            z1: 56,
            floor_y_min: 0.0,
            floor_y_max: 0.25,
            slope_deg: 0.0,
        }],
        portals: vec![],
        gates: Vec::new(),
        links: Vec::new(),
    }
}

/// Between the pawn's cell and [`ENEMY_CELL`].
const COVER_AT: f32 = 11.0;

/// A floor under every arena and a wall between each two, and with `covered`
/// one across arena 0 between the pawn's cell and the enemy's.
fn floor(covered: bool) -> CollisionWorld {
    let mut points = vec![
        Vec3::new(-10.0, 0.0, -30.0),
        Vec3::new(70.0, 0.0, -30.0),
        Vec3::new(70.0, 0.0, 30.0),
        Vec3::new(-10.0, 0.0, 30.0),
    ];
    let mut triangles = vec![[0u32, 1, 2], [0, 2, 3]];
    for x in [20.0, 40.0].into_iter().chain(covered.then_some(COVER_AT)) {
        let first = points.len() as u32;
        points.extend([
            Vec3::new(x, 0.0, -30.0),
            Vec3::new(x, 10.0, -30.0),
            Vec3::new(x, 10.0, 30.0),
            Vec3::new(x, 0.0, 30.0),
        ]);
        triangles.extend([[first, first + 1, first + 2], [first, first + 2, first + 3]]);
    }
    CollisionWorld::from_triangles_for_test(points, triangles)
}

/// Each path in `log` once per stretch of ticks it held, with its length.
pub(super) fn paths(log: &[Seen]) -> Vec<(&str, usize)> {
    stretches(log.iter().map(|seen| seen.path.as_str()))
}

/// Each drawn state in `log` once per stretch, with its length.
pub(super) fn draws(log: &[Seen]) -> Vec<(&str, usize)> {
    stretches(log.iter().map(|seen| seen.drawn.as_str()))
}

fn stretches<'a>(values: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut out: Vec<(&str, usize)> = Vec::new();
    for value in values {
        match out.last_mut() {
            Some((last, ticks)) if *last == value => *ticks += 1,
            _ => out.push((value, 1)),
        }
    }
    out
}

/// The path names of `log`'s stretches, in order.
pub(super) fn route(log: &[Seen]) -> Vec<&str> {
    paths(log).into_iter().map(|(path, _)| path).collect()
}

/// The first tick of `log` standing in a knockdown.
pub(super) fn fell_at(log: &[Seen]) -> usize {
    log.iter()
        .position(Seen::down)
        .unwrap_or_else(|| panic!("it never fell: {:?}", paths(log)))
}

/// `log` holds no attack, no turn and no request on any tick it is down.
pub(super) fn assert_down_is_harmless(log: &[Seen], label: &str) {
    for (tick, seen) in log.iter().enumerate().filter(|(_, seen)| seen.down()) {
        assert!(!seen.attacked, "{label}: attacked down on tick {tick}");
        assert!(!seen.holds_turn, "{label}: held a turn on tick {tick}");
        assert!(!seen.requests_turn, "{label}: asked for one on tick {tick}");
    }
}
