// Unit tests for the engine-owned enemy brain tick. The integration tests build
// a minimal registry with a player pawn (PlayerMovement + Transform + Health),
// an enemy (Brain + Transform + Agent + Mesh), and assert observable outcomes
// — destination via `path_state`, HP deltas via the chokepoint, the selected
// animation name, and decide-tick gating. Every fixture is an authored behavior
// graph.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use glam::{Vec2, Vec3};
use log::Level;
use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavPortal, NavRegion};
use postretro_net::wire::{ComponentPayload, WireMeshAnimationState};

use super::candidate_scope::CandidateScope;
use super::combat_slots::COMBAT_SLOT_HOLD_TICKS;
use super::decide::identity_deciding_on;
use super::engine_floor::TARGET_SWITCH_HYSTERESIS_DISTANCE;
use super::facing::{FACING_TURN_RATE, slew_yaw, yaw_from_rotation, yaw_rotation_toward};
use super::graph_eval::animation_for_path;
use super::*;
use crate::agent_steering;
use crate::collision::CollisionWorld;
use crate::impact_policy::ImpactPolicyRuntime;
use crate::kinematic_mover::MoverTickStateTable;
use crate::movement::MovementInput;
use crate::nav::{NavGraph, distance_xz, find_path};
use crate::scripting::state_persistence::{
    PersistedState, collect_persisted_faction_sentiment, collect_persisted_state,
    overlay_persisted_faction_sentiment,
};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::system_reactions::apply_set_sentiment;
use crate::sim::touch::TouchSystem;
use crate::sim::{PostMovementCommand, SimCommand};
use crate::sprite_collection::derive_collection_id;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::allegiance::entity_faction;
use postretro_entities::components::brain::{BrainComponent, graph_activity_index};
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::mesh::{
    AnimationState, InterruptPolicy, MeshAnimation, MeshComponent,
};
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::sprite_visual::SpriteVisual;
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_entities::{
    DataRegistry, EntityStateComponent, FactionDescriptor, FactionRegistry,
    FactionSentimentDescriptor, FactionSentimentState, FriendlyFireDefaultsDescriptor,
    FriendlyFireDescriptor, FriendlyFireRowDescriptor, LiveFactionSentiment, ScriptCtx,
};
use postretro_foundation::{
    ActionVerb, AttackParams, BRAIN_ACQUISITION_DUE_INPUT, BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT,
    BRAIN_DAMAGE_BEARING_INPUT, BRAIN_DAMAGE_SOURCE_KNOWN_INPUT, BRAIN_DISTANCE_FROM_ANCHOR_INPUT,
    BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT, BRAIN_HAS_TARGET_INPUT, BRAIN_NO_TARGET_DISTANCE,
    BRAIN_TARGET_DIED_INPUT, BRAIN_TARGET_DISTANCE_INPUT, BRAIN_TARGET_HOSTILE_INPUT,
    BRAIN_TARGET_REACHABLE_INPUT, BRAIN_TARGET_VISIBLE_INPUT, BRAIN_TIME_IN_ACTIVITY_MS_INPUT,
    BRAIN_TIME_SINCE_DAMAGE_MS_INPUT, BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT, BakedIr,
    BehaviorActivityDescriptor, BehaviorGraphDescriptor, BehaviorGraphEnvelope,
    BehaviorLayerDescriptor, BehaviorSelectorEntry, BehaviorSelectorRow, BindingScope,
    BoundProgram, CANDIDATE_DAMAGE_DEALT_TO_ME_INPUT, CANDIDATE_DIED_INPUT,
    CANDIDATE_DISTANCE_INPUT, CANDIDATE_TIME_SINCE_DAMAGE_FROM_CANDIDATE_INPUT, CURRENT_IR_VERSION,
    GuardedRow, ImpactEventDescriptor, IrNode, IrValue, MotionVerb, PatrolDescriptor, PatrolMode,
    ProjectileBodyVisual, ProjectileDescriptor, ProjectileVisual, ResolutionMode,
    RetaliationDescriptor, WeaponDescriptor, bind,
};
use postretro_scripting_core::data_descriptors::{
    AirParams, CapsuleParams, EntityTypeDescriptor, FallParams, ForgivenessParams, GroundParams,
    PlayerMovementDescriptor, SlopeParams, SpeedParams,
};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
use postretro_sim::body_line::{EYE_FACTOR, npc_eye};
use postretro_test_log_capture::LogCapture;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

const EPS: f32 = 1e-6;
const TEST_DETECTION_RANGE: f32 = 18.0;
const TEST_ATTACK_RANGE: f32 = 2.0;
const TEST_AGGRO_RANGE: f32 = 26.0;
const TEST_ATTACK_DAMAGE: f32 = 8.0;
const TEST_ATTACK_COOLDOWN_MS: f32 = 1000.0;
const TEST_MOVE_SPEED: f32 = 3.5;
const TEST_IDLE_STATE: &str = "idle";
const TEST_ALERT_STATE: &str = "alert";
const TEST_ATTACK_STATE: &str = "attack";
const TEST_DEATH_STATE: &str = "death";

/// Test construction sugar that mirrors the production recursive envelope.
macro_rules! test_behavior_graph {
    ({
        initial: $initial:expr,
        activities: $activities:expr,
        transitions: $transitions:expr,
        candidate_filter: $candidate_filter:expr,
        retaliation: None,
        patrol: $patrol:expr,
        attacks: $attacks:expr,
        engagement_radius: $engagement_radius:expr,
        move_speed: $move_speed:expr $(,)?
    }) => {
        BehaviorGraphDescriptor {
            ai: Default::default(),
            envelope: BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: $initial,
                activities: $activities,
                transitions: $transitions,
            },
            candidate_filter: $candidate_filter,
            retaliation: None,
            patrol: $patrol,
            attacks: $attacks,
            engagement_radius: $engagement_radius,
            move_speed: $move_speed,
        }
    };
}

fn yaw_distance(from: f32, to: f32) -> f32 {
    ((to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI)
        .abs()
}

/// Root graph used by the general engine-behavior fixtures. It spells the
/// test policy in the same authoring vocabulary shipped content uses: a
/// candidate filter bounds fresh acquisition, and ordered wildcard rows own
/// stand-down behavior.
fn test_graph_with(detection_range: f32, aggro_range: f32) -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: TEST_IDLE_STATE.to_string(),
        activities: BTreeMap::from([
            (
                TEST_IDLE_STATE.to_string(),
                authored_state(
                    "idle",
                    MotionVerb::Hold,
                    None,
                ),
            ),
            (
                TEST_ALERT_STATE.to_string(),
                authored_state(
                    "locomotion",
                    MotionVerb::ChaseTarget,
                    None,
                ),
            ),
            (
                TEST_ATTACK_STATE.to_string(),
                authored_state(
                    "attack",
                    MotionVerb::ChaseTarget,
                    Some(ActionVerb::attack("attack")),
                ),
            ),
            (
                TEST_DEATH_STATE.to_string(),
                authored_state("death", MotionVerb::Freeze, None),
            ),
        ]),
        transitions: BTreeMap::from([
            (
                TEST_IDLE_STATE.to_string(),
                vec![
                    edge(
                        TEST_ATTACK_STATE,
                        when_acquisition_due(target_within(TEST_ATTACK_RANGE)),
                    ),
                    edge(
                        TEST_ALERT_STATE,
                        when_acquisition_due(target_within(detection_range)),
                    ),
                ],
            ),
            (
                TEST_ALERT_STATE.to_string(),
                vec![edge(TEST_ATTACK_STATE, target_within(TEST_ATTACK_RANGE))],
            ),
            (
                TEST_ATTACK_STATE.to_string(),
                vec![edge(TEST_ALERT_STATE, target_beyond(TEST_ATTACK_RANGE))],
            ),
            (
                "*".to_string(),
                vec![
                    edge(TEST_IDLE_STATE, target_lost()),
                    edge(TEST_IDLE_STATE, brain_input(BRAIN_TARGET_DIED_INPUT)),
                    edge(TEST_IDLE_STATE, target_beyond(aggro_range)),
                ],
            ),
        ]),
        candidate_filter: Some(candidate_is_alive_within(aggro_range)),
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(TEST_ATTACK_DAMAGE),
                max_range: Some(TEST_ATTACK_RANGE),
                cooldown_ms: Some(TEST_ATTACK_COOLDOWN_MS),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: Some(TEST_ATTACK_RANGE),
        move_speed: TEST_MOVE_SPEED,
    })
}

fn tuning() -> BehaviorGraphDescriptor {
    test_graph_with(TEST_DETECTION_RANGE, TEST_AGGRO_RANGE)
}

/// Seed a graph in a named root activity instead of its initial activity.
fn brain_with(graph: BehaviorGraphDescriptor, state: &str) -> BrainComponent {
    let mut brain = BrainComponent::from_graph(&graph);
    assert!(
        brain.enter_activity_at(
            0,
            graph_activity_index(&graph, state)
                .expect("the test graph declares the requested activity"),
        )
    );
    brain
}

/// A usable (clip-resolved) animation state so `switch_animation_state` accepts
/// switches in the integration tests.
fn usable_state(clip: &str, idx: usize) -> AnimationState {
    AnimationState {
        clip: clip.into(),
        looping: true,
        crossfade_ms: 0.0,
        interrupt: InterruptPolicy::Smooth,
        travel_speed: None,
        max_playback_rate: None,
        scale_with_speed: true,
        playback_rate: None,
        clip_index: Some(idx),
        glow: None,
    }
}

/// A mesh declaring the tuning's animation names, all resolved. `walk` is the
/// SHIPPED reference enemy's travel-state name (`locomotion` is this file's own
/// fixture spelling); both resolve to the same clip so a graph authored either
/// way is drivable here.
fn enemy_mesh() -> MeshComponent {
    let mut states = std::collections::HashMap::new();
    states.insert("idle".to_string(), usable_state("idle_clip", 0));
    states.insert("locomotion".to_string(), usable_state("walk_clip", 1));
    states.insert("walk".to_string(), usable_state("walk_clip", 1));
    states.insert("attack".to_string(), usable_state("attack_clip", 2));
    states.insert("attack_jab".to_string(), usable_state("attack_clip", 2));
    states.insert("attack_slam".to_string(), usable_state("attack_clip", 2));
    states.insert("death".to_string(), usable_state("death_clip", 3));
    MeshComponent {
        model: "grunt".into(),
        animation: Some(MeshAnimation::new(states, "idle".into())),
        origin_offset: Vec3::ZERO,
        shadow_bias_scale: 1.0,
        shadow_only: false,
        attachments: Vec::new(),
        pose_inputs: None,
        body_frame: Default::default(),
        glow: None,
    }
}

/// Minimal valid player-movement descriptor (no dash/crouch/view-feel) so the
/// pawn carries a real `PlayerMovement` component — what `iter_with_kind`
/// targets for the player POSITION lookup.
fn player_movement_descriptor() -> PlayerMovementDescriptor {
    PlayerMovementDescriptor {
        sounds: None,
        shared: SlopeParams::footing_only(45.0).into(),
        capsule: CapsuleParams {
            radius: 0.4,
            half_height: 0.8,
            eye_height: 0.5,
        },
        ground: GroundParams {
            speed: SpeedParams {
                walk: 7.0,
                run: 11.0,
                crouch: 3.0,
            },
            accel: 10.0,
            step_height: 0.3,
            friction: GroundParams::DEFAULT_FRICTION,
            stop_speed: GroundParams::DEFAULT_STOP_SPEED,
        },
        air: AirParams {
            forward_steer: 0.0,
            accel: 0.7,
            max_control_speed: 0.5,
            bunny_hop: false,
            jumps: 0,
            jump_velocity: 5.5,
            climb_jump_cap: 5.5,
            jump_ceiling: 0.0,
        },
        fall: FallParams {
            terminal_velocity: 40.0,
        },
        stuck_stop_enabled: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_ENABLED,
        stuck_stop_threshold: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
        dash: None,
        forgiveness: Some(ForgivenessParams {
            coyote_ms: 0.0,
            jump_buffer_ms: 0.0,
        }),
        crouch: None,
        slide: None,
        swim: None,
        vault: None,
        view_feel: None,
    }
}

/// Spawn the player pawn at `pos` with PlayerMovement (position lookup) and a
/// 100-HP Health (damage target). Returns the pawn id.
fn spawn_player(reg: &mut EntityRegistry, pos: Vec3) -> EntityId {
    let id = reg.spawn(Transform {
        position: pos,
        ..Transform::default()
    });
    reg.set_component(
        id,
        PlayerMovementComponent::from_descriptor(&player_movement_descriptor()),
    )
    .unwrap();
    reg.set_component(
        id,
        HealthComponent {
            max: 100.0,
            current: 100.0,
            hitbox: None,
            death_handled: false,
            pending_kill_credit: None,
            zone_multipliers: std::collections::HashMap::new(),
            contributor_ledger: Default::default(),
        },
    )
    .unwrap();
    id
}

fn spawn_player_without_health(reg: &mut EntityRegistry, pos: Vec3) -> EntityId {
    let id = spawn_player(reg, pos);
    reg.remove_component::<HealthComponent>(id).unwrap();
    id
}

/// Spawn an enemy at `pos` carrying a Brain, an Agent (steering target), a Mesh,
/// and its own Health. Generic attack tests place their target along +X and
/// exercise non-facing gates, so begin those fixtures already aimed at it.
/// Focused facing tests overwrite this heading explicitly.
fn spawn_enemy(
    reg: &mut EntityRegistry,
    pos: Vec3,
    brain: BrainComponent,
    enemy_hp: f32,
) -> EntityId {
    let id = reg.spawn(Transform {
        position: pos,
        rotation: glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        ..Transform::default()
    });
    let mut brain = brain;
    brain.home_anchor = pos;
    reg.set_component(id, brain).unwrap();
    reg.entity_state_mut(id)
        .expect("spawned enemy carries entity state")
        .set(FACTION_STATE_FIELD, ENEMY_DEFAULT_FACTION);
    reg.set_component(id, AgentComponent::new(0.35, 1.8, 0.4, 3.5))
        .unwrap();
    reg.set_component(id, enemy_mesh()).unwrap();
    reg.set_component(
        id,
        HealthComponent {
            max: enemy_hp,
            current: enemy_hp,
            hitbox: None,
            death_handled: false,
            pending_kill_credit: None,
            zone_multipliers: std::collections::HashMap::new(),
            contributor_ledger: Default::default(),
        },
    )
    .unwrap();
    id
}

fn wall_world(x: f32, min_y: f32, max_y: f32) -> CollisionWorld {
    let points = vec![
        Vec3::new(x, min_y, -1.0),
        Vec3::new(x, max_y, -1.0),
        Vec3::new(x, max_y, 1.0),
        Vec3::new(x, min_y, 1.0),
    ];
    CollisionWorld::from_triangles_for_test(points, vec![[0u32, 1, 2], [0, 2, 3]])
}

fn floor_world(y: f32) -> CollisionWorld {
    let points = vec![
        Vec3::new(-2.0, y, -2.0),
        Vec3::new(2.0, y, -2.0),
        Vec3::new(2.0, y, 2.0),
        Vec3::new(-2.0, y, 2.0),
    ];
    CollisionWorld::from_triangles_for_test(points, vec![[0u32, 1, 2], [0, 2, 3]])
}

fn set_enemy_hitbox(reg: &mut EntityRegistry, enemy: EntityId, hitbox: Hitbox) {
    let mut health = reg
        .get_component::<HealthComponent>(enemy)
        .expect("enemy carries health")
        .clone();
    health.hitbox = Some(hitbox);
    reg.set_component(enemy, health)
        .expect("enemy remains live");
}

fn player_hp(reg: &EntityRegistry, pawn: EntityId) -> f32 {
    reg.get_component::<HealthComponent>(pawn).unwrap().current
}

/// The enemy's current root activity name.
fn enemy_state_name(reg: &EntityRegistry, enemy: EntityId) -> String {
    reg.get_component::<BrainComponent>(enemy)
        .unwrap()
        .state_name()
        .expect("the brain sits in a declared state")
        .to_string()
}

fn enemy_state_path(reg: &EntityRegistry, enemy: EntityId) -> String {
    let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
    let mut segments = Vec::with_capacity(brain.active_depth().saturating_mul(2));
    for depth in 0..brain.active_depth() {
        let (name, activity) = brain
            .activity_at_depth(depth)
            .expect("the brain path names declared activities");
        segments.push(name.to_string());
        if depth + 1 < brain.active_depth()
            && let Some((layer_name, _)) = activity
                .layers
                .iter()
                .find(|(_, layer)| matches!(layer, BehaviorLayerDescriptor::Graph(_)))
        {
            segments.push(layer_name.clone());
        }
    }
    segments.join("/")
}

/// Overwrite an entity's current HP (the recovery tests heal a dead enemy back
/// above zero between ticks; the live damage chokepoint floors at zero, so a
/// direct write is the only way to restore HP).
fn set_hp(reg: &mut EntityRegistry, id: EntityId, current: f32) {
    let mut h = reg.get_component::<HealthComponent>(id).unwrap().clone();
    h.current = current;
    reg.set_component(id, h).unwrap();
}

#[test]
fn target_perception_preserves_player_eye_and_aims_brain_peers_from_their_geometry() {
    let graph = tuning();
    let mut registry = EntityRegistry::new();

    let player_position = Vec3::new(5.0, 2.0, -3.0);
    let player = spawn_player(&mut registry, player_position);

    let hitbox_position = Vec3::new(10.0, 4.0, 2.0);
    let hitbox_peer = spawn_enemy(
        &mut registry,
        hitbox_position,
        BrainComponent::from_graph(&graph),
        100.0,
    );
    let hitbox = Hitbox {
        half_extents: Vec3::new(0.6, 1.3, 0.8),
        offset: Vec3::new(0.2, 0.4, -0.3),
    };
    set_enemy_hitbox(&mut registry, hitbox_peer, hitbox);

    let agent_position = Vec3::new(-7.0, 1.0, 6.0);
    let agent_peer = spawn_enemy(
        &mut registry,
        agent_position,
        BrainComponent::from_graph(&graph),
        100.0,
    );
    assert!(
        registry
            .get_component::<PlayerMovementComponent>(agent_peer)
            .is_err(),
        "a peer candidate must not need a PlayerMovement shim"
    );

    let cases = [
        (
            TargetPawn {
                entity: player,
                position: player_position,
                life: 0,
            },
            player_position + Vec3::Y * 0.5,
            "player capsule eye",
        ),
        (
            TargetPawn {
                entity: hitbox_peer,
                position: hitbox_position,
                life: 0,
            },
            hitbox_position + hitbox.offset + Vec3::Y * hitbox.half_extents.y,
            "brain peer authored hitbox",
        ),
        (
            TargetPawn {
                entity: agent_peer,
                position: agent_position,
                life: 0,
            },
            // An agent's position is its capsule's centre.
            agent_position + Vec3::Y * (EYE_FACTOR * 1.8 - 0.9),
            "brain peer nav-agent geometry",
        ),
    ];

    for (target, expected_aim, label) in cases {
        assert_eq!(
            perception::target_aim(&registry, target),
            Some(expected_aim),
            "{label} must derive the canonical target aim point",
        );
        let raw = perception::raw_target_perception(&registry, Vec3::ZERO, target, None)
            .expect("every targetable pawn case supplies an aim point");
        assert!(
            raw.visible,
            "no collision world preserves clear sight for {label}"
        );
        assert_eq!(raw.target_aim, expected_aim, "{label} reaches fresh LOS");
    }
}

fn enemy_animation(reg: &EntityRegistry, enemy: EntityId) -> String {
    reg.get_component::<MeshComponent>(enemy)
        .unwrap()
        .animation
        .as_ref()
        .unwrap()
        .current_state
        .clone()
}

/// The enemy's current entry stamp (`entered_at`) — `None` when pending (a fresh
/// switch/restart re-stamps it pending until the resolve pass fills it).
fn enemy_anim_entered_at(reg: &EntityRegistry, enemy: EntityId) -> Option<f64> {
    reg.get_component::<MeshComponent>(enemy)
        .unwrap()
        .animation
        .as_ref()
        .unwrap()
        .entered_at
}

fn enemy_locomotion_moving(reg: &EntityRegistry, enemy: EntityId) -> bool {
    reg.get_component::<BrainComponent>(enemy)
        .unwrap()
        .locomotion_moving
}

fn enemy_acquired_target(reg: &EntityRegistry, enemy: EntityId) -> Option<EntityId> {
    reg.get_component::<BrainComponent>(enemy)
        .unwrap()
        .acquired_target
}

fn enemy_retaliation_acquired_target(reg: &EntityRegistry, enemy: EntityId) -> Option<EntityId> {
    reg.get_component::<BrainComponent>(enemy)
        .unwrap()
        .retaliation_acquired_target
}

fn set_enemy_aggro_armed(reg: &mut EntityRegistry, enemy: EntityId, aggro_armed: bool) {
    let mut brain = reg.get_component::<BrainComponent>(enemy).unwrap().clone();
    brain.aggro_armed = aggro_armed;
    reg.set_component(enemy, brain).unwrap();
}

/// The enemy MESH's yaw-only VISUAL forward vector in the XZ plane, derived from
/// its `Transform.rotation`. The skinned reference characters are authored facing
/// `+Z` in model space (`MESH_FORWARD` in `facing.rs`), and the renderer applies the
/// Transform rotation straight to the model matrix with no axis flip — so the
/// model's front points wherever `rotation * (+Z)` points. Rotating that base
/// model-forward by the stored quaternion gives WHERE the model's FACE looks,
/// letting a facing test assert the enemy looks AT the target (not away from it).
fn enemy_forward_xz(reg: &EntityRegistry, enemy: EntityId) -> Vec3 {
    let rot = reg.get_component::<Transform>(enemy).unwrap().rotation;
    let fwd = rot * Vec3::Z;
    Vec3::new(fwd.x, 0.0, fwd.z).normalize()
}

fn enemy_yaw(reg: &EntityRegistry, enemy: EntityId) -> f32 {
    let rot = reg.get_component::<Transform>(enemy).unwrap().rotation;
    yaw_from_rotation(rot)
}

fn set_enemy_yaw(reg: &mut EntityRegistry, enemy: EntityId, yaw: f32) {
    let mut transform = *reg.get_component::<Transform>(enemy).unwrap();
    transform.rotation = glam::Quat::from_rotation_y(yaw);
    reg.set_component(enemy, transform).unwrap();
}

fn set_enemy_position(reg: &mut EntityRegistry, enemy: EntityId, position: Vec3) {
    let mut transform = *reg.get_component::<Transform>(enemy).unwrap();
    transform.position = position;
    reg.set_component(enemy, transform).unwrap();
}

/// Force the enemy agent's live velocity (what `path_state` reports), so a facing
/// test can stage a "moving" agent without running the steering tick.
fn set_agent_velocity(reg: &mut EntityRegistry, enemy: EntityId, velocity: Vec3) {
    let mut agent = reg.get_component::<AgentComponent>(enemy).unwrap().clone();
    agent.velocity = velocity;
    reg.set_component(enemy, agent).unwrap();
}

fn set_enemy_animation(reg: &mut EntityRegistry, enemy: EntityId, state: &str) {
    let mut mesh = reg.get_component::<MeshComponent>(enemy).unwrap().clone();
    let anim = mesh.animation.as_mut().unwrap();
    anim.current_state = state.to_string();
    anim.entered_at = Some(1.0);
    anim.previous_state = None;
    anim.previous_entered_at = None;
    reg.set_component(enemy, mesh).unwrap();
}

// ---------------------------------------------------------------------------
// Direct-graph transition core
// ---------------------------------------------------------------------------

/// Resolve one hypothetical tick of the recursive graph: the activity a brain
/// sitting in `current` selects at `distance` from its target, plus the
/// steering intent that activity carries. Staying put reports the active
/// activity, matching a same-activity graph evaluation.
///
/// The registry exists only because [`BrainScope::refresh`] reads health and
/// per-entity state through it; nothing here runs the tick.
fn step_graph(
    graph: &BehaviorGraphDescriptor,
    current: &str,
    distance: f32,
    acquisition_due: bool,
) -> (String, SteeringIntent) {
    let mut reg = EntityRegistry::new();
    let enemy = reg.spawn(Transform::default());
    reg.set_component(enemy, BrainComponent::from_graph(graph))
        .expect("fresh entity is live");

    let mut programs = BrainPrograms::new();
    let mut warned = HashSet::new();
    programs.sync(&reg, &[], 0, &mut warned);
    assert!(warned.is_empty(), "every generated guard binds");
    programs.scope_mut().refresh(
        &reg,
        enemy,
        BrainFacts {
            target: Some((enemy, distance, Vec3::ZERO)),
            awareness: 1.0,
            attack_cooldown_ms: 0.0,
            time_since_damage_ms: BRAIN_NO_TARGET_DISTANCE,
            time_since_target_visible: BRAIN_NO_TARGET_DISTANCE,
            distance_to_last_known: BRAIN_NO_TARGET_DISTANCE,
            damage_bearing: 0.0,
            damage_source_known: false,
            acquisition_due,
            distance_from_anchor: 0.0,
            target_hostile: true,
            target_reachable: true,
            target_visible: true,
            attacks_fired_in_activity: 0,
            attacks_held_in_activity: 0,
            has_attack_turn: false,
            animation_done: false,
        },
    );

    let mut brain = BrainComponent::from_graph(graph);
    assert!(brain.enter_activity_at(
        0,
        graph_activity_index(graph, current).expect("declared activity"),
    ));
    let _ = programs.with_entry_scope(enemy, |bound, scope| {
        select_transition_path(bound, scope, &mut brain)
    });
    let (name, activity) = brain
        .activity_at_depth(0)
        .expect("selected activity is declared");
    (
        name.to_string(),
        steering_for(activity.motion.expect("direct test activity has motion")),
    )
}

/// A graph whose authored transition makes the runtime reachability fact
/// observable: a selected but unrouteable target moves from chase to hold.
fn reachability_graph() -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "chase".to_string(),
        activities: BTreeMap::from([
            (
                "chase".to_string(),
                authored_state(
                    "locomotion",
                    MotionVerb::ChaseTarget,
                    None,
                ),
            ),
            (
                "hold".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
        ]),
        transitions: BTreeMap::from([(
            "chase".to_string(),
            vec![edge("hold", target_is_unreachable())],
        )]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    })
}

/// A chase-only graph keeps the selected target retained, so the cache tests
/// control the cached reachability verdict directly.
fn reachability_cache_graph() -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "chase".to_string(),
        activities: BTreeMap::from([(
            "chase".to_string(),
            authored_state("locomotion", MotionVerb::ChaseTarget, None),
        )]),
        transitions: BTreeMap::new(),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    })
}

fn target_is_unreachable() -> IrNode {
    IrNode::Select {
        cond: Box::new(brain_input(BRAIN_TARGET_REACHABLE_INPUT)),
        a: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Bool(true),
        }),
    }
}

fn reachability_nav_graph(regions: Vec<NavRegion>) -> NavGraph {
    joined_nav_graph(regions, Vec::new())
}

fn joined_nav_graph(regions: Vec<NavRegion>, portals: Vec<NavPortal>) -> NavGraph {
    NavGraph::from_section(&NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [0.0, 0.0, 0.0],
        cell_size: 1.0,
        dim_x: 64,
        dim_z: 64,
        agent_radius: 0.35,
        agent_height: 1.8,
        step_height: 0.4,
        max_slope_deg: 70.0,
        regions,
        portals,
        gates: Vec::new(),
        links: Vec::new(),
    })
}

// Two enemies side by side, one target up a 60 degree ramp, one tick: each reads
// the answer for its own `slopes`, in whichever order they think.
#[test]
fn target_reachability_follows_each_enemys_own_slopes() {
    let region = |x0, x1, y: [f32; 2], slope_deg| NavRegion {
        x0,
        z0: 0,
        x1,
        z1: 8,
        floor_y_min: y[0],
        floor_y_max: y[1],
        slope_deg,
    };
    let top = 2.0 * 60.0_f32.to_radians().tan();
    let portal = |region_a, region_b, x, y| NavPortal {
        region_a,
        region_b,
        left: [x, y, 0.0],
        right: [x, y, 8.0],
    };
    let nav_graph = joined_nav_graph(
        vec![
            region(0, 6, [0.0, 0.0], 0.0),
            region(6, 8, [0.0, top], 60.0),
            region(8, 14, [top, top], 0.0),
        ],
        vec![portal(0, 1, 6.0, 0.0), portal(1, 2, 8.0, top)],
    );
    let poor = SlopeParams::validated(Some(35.0), None).unwrap();
    let graph = reachability_graph();
    for poor_first in [true, false] {
        let mut registry = EntityRegistry::new();
        spawn_player(&mut registry, Vec3::new(10.0, top + 0.9, 4.0));
        let mut enemy = |z: f32, slopes: &SlopeParams| {
            let id = spawn_enemy(
                &mut registry,
                Vec3::new(3.0, 0.9, z),
                BrainComponent::from_graph(&graph),
                50.0,
            );
            let mut agent = registry
                .get_component::<AgentComponent>(id)
                .unwrap()
                .clone();
            agent.slopes = Arc::new(slopes.clone());
            registry.set_component(id, agent).unwrap();
            id
        };
        let default = SlopeParams::default();
        let (limps, climbs) = if poor_first {
            let limps = enemy(3.0, &poor);
            (limps, enemy(5.0, &default))
        } else {
            let climbs = enemy(5.0, &default);
            (enemy(3.0, &poor), climbs)
        };
        let mut runtime = AiRuntime::deciding_every_tick();
        run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, Some(&nav_graph), None);

        for (id, reachable, state) in [(climbs, true, "chase"), (limps, false, "hold")] {
            let brain = registry.get_component::<BrainComponent>(id).unwrap();
            assert_eq!(
                brain.target_reachable, reachable,
                "poor first: {poor_first}"
            );
            assert_eq!(brain.state_name(), Some(state));
        }
    }
}

#[test]
fn target_reachability_is_false_without_a_selected_target() {
    let graph = reachability_cache_graph();
    let mut registry = EntityRegistry::new();
    let mut brain = BrainComponent::from_graph(&graph);
    brain.target_reachable = true;
    let enemy = spawn_enemy(&mut registry, Vec3::new(1.0, 0.0, 1.0), brain, 50.0);
    let mut runtime = AiRuntime::deciding_every_tick();

    run_ai_tick(&mut registry, &mut runtime, 0.016);

    assert!(
        !registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain")
            .target_reachable,
        "losing the selected target clears the cached reachability verdict"
    );
}

#[test]
fn target_reachability_is_false_without_a_navmesh_even_with_a_restored_cache() {
    let graph = reachability_graph();
    let mut registry = EntityRegistry::new();
    let target = spawn_player(&mut registry, Vec3::new(17.0, 0.0, 1.0));
    let mut brain = BrainComponent::from_graph(&graph);
    brain.acquired_target = Some(target);
    brain.target_reachable = true;
    // A 16 m retained target carries a restored `true` verdict into the tick.
    let enemy = spawn_enemy(&mut registry, Vec3::new(1.0, 0.0, 1.0), brain, 50.0);
    let mut runtime = AiRuntime::deciding_every_tick();

    run_ai_tick(&mut registry, &mut runtime, 0.016);

    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy keeps its brain");
    assert!(
        !brain.target_reachable,
        "an absent navmesh clears a restored cached verdict before the tick can reuse it"
    );
    assert_eq!(brain.state_name(), Some("hold"));
}

#[test]
fn target_reachability_uses_the_nav_pathfinder_verdict() {
    let single_region = reachability_nav_graph(vec![NavRegion {
        x0: 0,
        z0: 0,
        x1: 8,
        z1: 8,
        floor_y_min: 0.0,
        floor_y_max: 0.25,
        slope_deg: 0.0,
    }]);
    let disconnected_regions = reachability_nav_graph(vec![
        NavRegion {
            x0: 0,
            z0: 0,
            x1: 4,
            z1: 4,
            floor_y_min: 0.0,
            floor_y_max: 0.25,
            slope_deg: 0.0,
        },
        NavRegion {
            x0: 5,
            z0: 0,
            x1: 8,
            z1: 4,
            floor_y_min: 0.0,
            floor_y_max: 0.25,
            slope_deg: 0.0,
        },
    ]);

    for (nav_graph, expected_reachable, expected_state) in [
        (&single_region, true, "chase"),
        (&disconnected_regions, false, "hold"),
    ] {
        let graph = reachability_graph();
        let mut registry = EntityRegistry::new();
        spawn_player(&mut registry, Vec3::new(6.0, 0.0, 1.0));
        let enemy = spawn_enemy(
            &mut registry,
            Vec3::new(1.0, 0.0, 1.0),
            BrainComponent::from_graph(&graph),
            50.0,
        );
        let mut runtime = AiRuntime::deciding_every_tick();

        run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, Some(nav_graph), None);

        let brain = registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain");
        assert_eq!(brain.target_reachable, expected_reachable);
        assert_eq!(brain.state_name(), Some(expected_state));
    }
}

#[test]
fn target_reachability_reads_the_door_that_cuts_the_only_route() {
    use postretro_entities::{
        KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode, MoverCommand, Transform,
    };
    use postretro_level_format::navmesh::{NavMoverGate, NavPortal};
    use postretro_physics::kinematic_mover::{
        MoverTickStateTable, apply_mover_command, run_kinematic_mover_tick,
    };

    const DOOR: u32 = 3;
    let region = |x0, x1| NavRegion {
        x0,
        z0: 0,
        x1,
        z1: 4,
        floor_y_min: 0.0,
        floor_y_max: 0.25,
        slope_deg: 0.0,
    };
    let mut nav_graph = NavGraph::from_section(&NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [0.0, 0.0, 0.0],
        cell_size: 1.0,
        dim_x: 8,
        dim_z: 4,
        agent_radius: 0.35,
        agent_height: 1.8,
        step_height: 0.4,
        max_slope_deg: 45.0,
        regions: vec![region(0, 4), region(4, 8)],
        portals: vec![NavPortal {
            region_a: 0,
            region_b: 1,
            left: [4.0, 0.0, 4.0],
            right: [4.0, 0.0, 0.0],
        }],
        gates: vec![NavMoverGate {
            mover_id: DOOR,
            waypoint: 0,
            portal: 0,
        }],
        links: Vec::new(),
    });

    let graph = reachability_graph();
    let mut registry = EntityRegistry::new();
    spawn_player(&mut registry, Vec3::new(6.0, 0.0, 1.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::new(1.0, 0.0, 1.0),
        BrainComponent::from_graph(&graph),
        50.0,
    );
    let door = registry.spawn(Transform::default());
    registry
        .set_component(
            door,
            KinematicMoverComponent::new(
                DOOR,
                KinematicMoverConfig {
                    waypoints: vec![Vec3::ZERO, Vec3::Y * 4.0],
                    waypoint_names: vec!["closed".into(), "open".into()],
                    speed_mps: 4.0,
                    wait_ms: 0.0,
                    mode: KinematicMoverMode::Once,
                    started: false,
                    spin_axis: Vec3::ZERO,
                    initial_spin_rate_rad_s: 0.0,
                    spin_accel_rad_s2: 0.0,
                    carry_yaw: false,
                },
            ),
        )
        .unwrap();
    let mut movers = MoverTickStateTable::default();
    crate::nav::install_mover_records(&mut nav_graph, &registry, &mut movers);
    let factions = FactionRegistry::default();
    let sentiment = RefCell::new(FactionSentimentState::default());
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut tick = |registry: &mut EntityRegistry, movers: &mut MoverTickStateTable| {
        run_kinematic_mover_tick(registry, movers, 0.016);
        run_ai_tick_with_navigation_and_impact(
            registry,
            &mut runtime,
            0.016,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav {
                    gate: crate::nav::NavGate::new(movers.docks()),
                    movers: &[],
                    poses: &*movers,
                },
                nav_graph: Some(&nav_graph),
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &factions,
                faction_sentiment: &sentiment,
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
    };
    let reachable = |registry: &EntityRegistry| {
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain")
            .target_reachable
    };

    for _ in 0..16 {
        tick(&mut registry, &mut movers);
    }
    assert!(!reachable(&registry), "the docked door cuts the only route");

    let mut mover = registry
        .get_component::<KinematicMoverComponent>(door)
        .unwrap()
        .clone();
    apply_mover_command(&mut mover, &MoverCommand::Start);
    registry.set_component(door, mover).unwrap();
    for _ in 0..16 {
        tick(&mut registry, &mut movers);
    }
    assert!(reachable(&registry), "true once the door leaves");
}

#[test]
fn a_riders_target_reachability_holds_its_boarding_value_and_recomputes_after_exit() {
    use postretro_entities::components::agent::{AgentComponent, AgentRide};

    let graph = reachability_graph();
    let nav_graph = reachability_nav_graph(vec![NavRegion {
        x0: 0,
        z0: 0,
        x1: 8,
        z1: 4,
        floor_y_min: 0.0,
        floor_y_max: 0.25,
        slope_deg: 0.0,
    }]);
    let mut registry = EntityRegistry::new();
    spawn_player(&mut registry, Vec3::new(6.0, 0.0, 1.0));
    let mut brain = BrainComponent::from_graph(&graph);
    // The boarding value: it read false when it got on.
    brain.target_reachable = false;
    let enemy = spawn_enemy(&mut registry, Vec3::new(1.0, 0.0, 1.0), brain, 50.0);
    let mut agent = AgentComponent::new(0.35, 1.8, 0.4, 4.0);
    agent.ride = Some(AgentRide {
        mover_id: 1,
        board_waypoint: Some(0),
        exit_waypoint: Some(1),
        exit_point: Vec3::ZERO,
        departed: true,
    });
    registry.set_component(enemy, agent.clone()).unwrap();
    let mut runtime = AiRuntime::deciding_every_tick();
    let reachable = |registry: &EntityRegistry| {
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain")
            .target_reachable
    };

    for _ in 0..24 {
        run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, Some(&nav_graph), None);
        assert!(!reachable(&registry), "held on every tick of the ride");
    }
    agent.ride = None;
    registry.set_component(enemy, agent).unwrap();
    for _ in 0..24 {
        run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, Some(&nav_graph), None);
    }
    assert!(reachable(&registry), "recomputed after exit");
}

// Ai runs before steering starts a ride, so a body a lift carries off before it
// boards has no ride yet. Its route has no start until the lift docks, which
// must not read as unreachable for the whole trip.
#[test]
fn a_body_carried_between_docks_before_its_ride_starts_holds_its_target_reachability() {
    let (held, after_exit) = reachability_carried_between_docks(500.0);
    assert!(held, "held while carried between docks");
    assert!(!after_exit, "recomputed once off the lift");
}

// A lift that never rests at its stops is plain ground: a body on it routes
// from the floor under it, so its verdict recomputes rather than freezing.
#[test]
fn a_body_on_a_lift_that_never_rests_recomputes_its_target_reachability() {
    let (held, _) = reachability_carried_between_docks(0.0);
    assert!(!held, "recomputed from the floor under it while aboard");
}

/// Carry an enemy on a linked lift waiting `wait_ms` at its stops, between
/// docks for 24 ticks, its target in a region nothing joins and its cached
/// verdict reachable. Returns whether the verdict held every tick aboard, and
/// the verdict 24 ticks after it steps onto world ground.
fn reachability_carried_between_docks(wait_ms: f32) -> (bool, bool) {
    use postretro_entities::components::agent::AgentComponent;
    use postretro_entities::{
        KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode, Transform,
    };
    use postretro_foundation::GroundRef;
    use postretro_level_format::navmesh::NavMoverLink;
    use postretro_physics::kinematic_mover::{MoverTickStateTable, run_kinematic_mover_tick};

    const LIFT: u32 = 4;
    let region = |x0, x1| NavRegion {
        x0,
        z0: 0,
        x1,
        z1: 4,
        floor_y_min: 0.0,
        floor_y_max: 0.25,
        slope_deg: 0.0,
    };
    let link = |waypoint| NavMoverLink {
        mover_id: LIFT,
        waypoint,
        region: 0,
        left: [2.0, 0.0, 4.0],
        right: [2.0, 0.0, 0.0],
    };
    // The target stands in a region nothing joins, so a recompute reads false.
    let mut nav_graph = NavGraph::from_section(&NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [0.0, 0.0, 0.0],
        cell_size: 1.0,
        dim_x: 8,
        dim_z: 4,
        agent_radius: 0.35,
        agent_height: 1.8,
        step_height: 0.4,
        max_slope_deg: 45.0,
        regions: vec![region(0, 4), region(5, 8)],
        portals: Vec::new(),
        gates: Vec::new(),
        links: vec![link(0), link(1)],
    });

    let graph = reachability_graph();
    let mut registry = EntityRegistry::new();
    spawn_player(&mut registry, Vec3::new(6.0, 0.0, 1.0));
    let mut brain = BrainComponent::from_graph(&graph);
    brain.target_reachable = true;
    let enemy = spawn_enemy(&mut registry, Vec3::new(1.0, 0.0, 1.0), brain, 50.0);
    let mut agent = AgentComponent::new(0.35, 1.8, 0.4, 4.0);
    agent.ground = GroundRef::Mover(LIFT);
    agent.ride = None;
    registry.set_component(enemy, agent.clone()).unwrap();
    let lift = registry.spawn(Transform::default());
    registry
        .set_component(
            lift,
            KinematicMoverComponent::new(
                LIFT,
                KinematicMoverConfig {
                    waypoints: vec![Vec3::ZERO, Vec3::Y * 8.0],
                    waypoint_names: vec!["low".into(), "high".into()],
                    speed_mps: 1.0,
                    wait_ms,
                    mode: KinematicMoverMode::PingPong,
                    started: true,
                    spin_axis: Vec3::ZERO,
                    initial_spin_rate_rad_s: 0.0,
                    spin_accel_rad_s2: 0.0,
                    carry_yaw: false,
                },
            ),
        )
        .unwrap();
    let mut movers = MoverTickStateTable::default();
    crate::nav::install_mover_records(&mut nav_graph, &registry, &mut movers);
    let factions = FactionRegistry::default();
    let sentiment = RefCell::new(FactionSentimentState::default());
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut tick = |registry: &mut EntityRegistry, movers: &mut MoverTickStateTable| {
        run_kinematic_mover_tick(registry, movers, 0.016);
        run_ai_tick_with_navigation_and_impact(
            registry,
            &mut runtime,
            0.016,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav {
                    gate: crate::nav::NavGate::new(movers.docks()),
                    movers: &[],
                    poses: &*movers,
                },
                nav_graph: Some(&nav_graph),
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &factions,
                faction_sentiment: &sentiment,
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
    };
    let reachable = |registry: &EntityRegistry| {
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain")
            .target_reachable
    };

    let mut held = true;
    for _ in 0..24 {
        tick(&mut registry, &mut movers);
        assert_eq!(
            movers.docks().docked_waypoint(LIFT),
            None,
            "the lift is between docks"
        );
        held &= reachable(&registry);
    }
    agent.ground = GroundRef::World;
    registry.set_component(enemy, agent).unwrap();
    for _ in 0..24 {
        tick(&mut registry, &mut movers);
    }
    (held, reachable(&registry))
}

#[test]
fn target_reachability_cache_holds_until_the_next_acquisition_tick() {
    let graph = reachability_cache_graph();
    let nav_graph = reachability_nav_graph(vec![
        NavRegion {
            x0: 0,
            z0: 0,
            x1: 30,
            z1: 10,
            floor_y_min: 0.0,
            floor_y_max: 0.25,
            slope_deg: 0.0,
        },
        NavRegion {
            x0: 0,
            z0: 40,
            x1: 30,
            z1: 50,
            floor_y_min: 0.0,
            floor_y_max: 0.25,
            slope_deg: 0.0,
        },
    ]);
    let mut registry = EntityRegistry::new();
    let target = spawn_player(&mut registry, Vec3::new(17.0, 0.0, 1.0));
    let mut brain = BrainComponent::from_graph(&graph);
    brain.schedule_identity = Some(identity_deciding_on(1));
    let enemy = spawn_enemy(&mut registry, Vec3::new(1.0, 0.0, 1.0), brain, 50.0);
    let mut runtime = AiRuntime::noticing_on_sight();

    // The first tick decides, so the reachable starting location seeds the
    // cache.
    run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, Some(&nav_graph), None);
    assert!(
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain")
            .target_reachable
    );

    // The retained target moves to a disconnected region. The ticks until the
    // next decide reuse the cached true verdict instead of issuing another
    // path query.
    set_enemy_position(&mut registry, target, Vec3::new(17.0, 0.0, 41.0));
    for tick in 2..5 {
        run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, Some(&nav_graph), None);
        let brain = registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain");
        assert_eq!(brain.acquired_target, Some(target));
        assert!(
            brain.target_reachable,
            "tick {tick} between decides retains the cached verdict"
        );
    }

    // The next decide refreshes the cache against the moved target.
    run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, Some(&nav_graph), None);
    assert!(
        !registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy keeps its brain")
            .target_reachable,
        "the next decide replaces the cache with the disconnected-path verdict"
    );
}

#[test]
fn idle_transitions_to_alert_when_player_enters_detection_range() {
    // Player 10 units away (inside detection 18, outside attack 2): alert+chase.
    assert_eq!(
        step_graph(&tuning(), TEST_IDLE_STATE, 10.0, true),
        (TEST_ALERT_STATE.to_string(), SteeringIntent::Chase)
    );
}

#[test]
fn idle_transitions_straight_to_attack_when_already_in_contact_range() {
    // The direct graph declares the contact edge first, so first-true-wins
    // reaches attack when a candidate is already in range.
    assert_eq!(
        step_graph(&tuning(), TEST_IDLE_STATE, 1.0, true),
        (TEST_ATTACK_STATE.to_string(), SteeringIntent::Chase)
    );
}

#[test]
fn idle_stays_idle_and_clears_when_player_outside_detection_range() {
    assert_eq!(
        step_graph(&tuning(), TEST_IDLE_STATE, 50.0, true),
        (TEST_IDLE_STATE.to_string(), SteeringIntent::Clear)
    );
}

#[test]
fn idle_detection_is_suppressed_when_acquisition_is_gated_off() {
    // Detection is the acquisition-gated edge: in range, but not a think tick.
    assert_eq!(
        step_graph(&tuning(), TEST_IDLE_STATE, 10.0, false),
        (TEST_IDLE_STATE.to_string(), SteeringIntent::Clear)
    );
}

#[test]
fn alert_transitions_to_idle_when_player_exceeds_the_authored_aggro_range() {
    // Player 30 units away exceeds the graph's 26 m stand-down interrupt.
    assert_eq!(
        step_graph(&tuning(), TEST_ALERT_STATE, 30.0, true),
        (TEST_IDLE_STATE.to_string(), SteeringIntent::Clear)
    );
}

#[test]
fn alert_transitions_to_attack_within_attack_range() {
    assert_eq!(
        step_graph(&tuning(), TEST_ALERT_STATE, 1.0, true),
        (TEST_ATTACK_STATE.to_string(), SteeringIntent::Chase)
    );
}

#[test]
fn attack_falls_back_to_alert_when_leaving_attack_range() {
    assert_eq!(
        step_graph(&tuning(), TEST_ATTACK_STATE, 5.0, true),
        (TEST_ALERT_STATE.to_string(), SteeringIntent::Chase)
    );
}

#[test]
fn alert_keeps_chasing_when_acquisition_gated_off_and_still_engaged() {
    // Inside the authored aggro range but acquisition NOT evaluated this tick: must not drop the
    // target — it keeps chasing.
    assert_eq!(
        step_graph(&tuning(), TEST_ALERT_STATE, 10.0, false),
        (TEST_ALERT_STATE.to_string(), SteeringIntent::Chase)
    );
}

#[test]
fn alert_stands_down_when_the_authored_aggro_interrupt_is_true() {
    // Stand-down is graph policy, not acquisition policy: the interrupt fires
    // even when a fresh acquisition scan is not due.
    assert_eq!(
        step_graph(&tuning(), TEST_ALERT_STATE, 30.0, false),
        (TEST_IDLE_STATE.to_string(), SteeringIntent::Clear)
    );
}

#[test]
fn attack_range_entry_is_evaluated_even_when_acquisition_gated_off() {
    // The acquisition-gating-must-not-suppress-attack contract at the pure level:
    // acquisition off, but the player is inside attack range — still attacks.
    assert_eq!(
        step_graph(&tuning(), TEST_ALERT_STATE, 1.0, false).0,
        TEST_ATTACK_STATE
    );
}

#[test]
fn a_freeze_state_with_no_edges_is_terminal() {
    // The direct graph's freeze state holds its state and steering.
    for acquisition_due in [false, true] {
        assert_eq!(
            step_graph(&tuning(), TEST_DEATH_STATE, 0.0, acquisition_due),
            (TEST_DEATH_STATE.to_string(), SteeringIntent::Hold)
        );
    }
}

// ---------------------------------------------------------------------------
// Pure facing-slew helpers
// ---------------------------------------------------------------------------

#[test]
fn slew_yaw_large_turn_clamps_each_step_and_arrives_at_target() {
    let mut current = 0.0_f32;
    let target = 180.0_f32.to_radians();
    let max_delta = 15.0_f32.to_radians();
    let mut steps = 0;

    while current.to_bits() != target.to_bits() && steps < 32 {
        let previous = current;
        current = slew_yaw(current, target, max_delta);
        steps += 1;
        assert!(
            yaw_distance(previous, current) <= max_delta + EPS,
            "slew advanced more than the angular budget on step {steps}: {previous} -> {current}",
        );
    }

    assert!(
        steps > 1,
        "large turn should require multiple clamped steps"
    );
    assert_eq!(
        current.to_bits(),
        target.to_bits(),
        "slew should converge to the exact target yaw"
    );
}

#[test]
fn slew_yaw_takes_shortest_arc_across_pi_seam() {
    let current = (-170.0_f32).to_radians();
    let target = 170.0_f32.to_radians();
    let max_delta = 5.0_f32.to_radians();

    let next = slew_yaw(current, target, max_delta);

    assert!(
        next < current,
        "shortest arc from -170 deg to +170 deg should rotate through 180, not back through 0"
    );
    assert!(
        (yaw_distance(current, next) - max_delta).abs() < EPS,
        "first seam-crossing step should consume the clamped angular budget"
    );
}

#[test]
fn slew_yaw_returns_target_exactly_when_within_max_delta() {
    let current = 40.0_f32.to_radians();
    let target = 46.0_f32.to_radians();
    let next = slew_yaw(current, target, 10.0_f32.to_radians());

    assert_eq!(
        next.to_bits(),
        target.to_bits(),
        "arrival within the angular budget should return the target exactly"
    );
}

#[test]
fn slew_yaw_sequence_is_deterministic() {
    fn run_sequence() -> Vec<u32> {
        let mut current = (-35.0_f32).to_radians();
        let samples = [
            (160.0_f32.to_radians(), 22.5_f32.to_radians()),
            (160.0_f32.to_radians(), 22.5_f32.to_radians()),
            ((-175.0_f32).to_radians(), 30.0_f32.to_radians()),
            (15.0_f32.to_radians(), 12.0_f32.to_radians()),
            (15.0_f32.to_radians(), 12.0_f32.to_radians()),
        ];
        let mut yaws = Vec::new();
        for (target, max_delta) in samples {
            current = slew_yaw(current, target, max_delta);
            yaws.push(current.to_bits());
        }
        yaws
    }

    assert_eq!(run_sequence(), run_sequence());
}

// Regression: `NaN <= MIN_XZ_LEN_SQ` is false, so a NaN direction fell through
// the zero-length guard into `atan2(NaN, NaN)` and wrote a NaN yaw.
#[test]
fn yaw_rotation_toward_reports_no_heading_for_a_non_finite_direction() {
    for dir in [
        Vec3::new(f32::NAN, 0.0, 1.0),
        Vec3::new(1.0, 0.0, f32::NAN),
        Vec3::new(f32::NAN, f32::NAN, f32::NAN),
        // Y is ignored by the yaw-only math, but a corrupt vector usually
        // carries it — the XZ pair alone must still decide.
        Vec3::new(1.0, f32::NAN, 0.0),
    ] {
        let rotation = yaw_rotation_toward(dir);
        match rotation {
            None => {}
            Some(quat) => assert!(
                quat.x.is_finite()
                    && quat.y.is_finite()
                    && quat.z.is_finite()
                    && quat.w.is_finite(),
                "a non-finite direction {dir:?} must not produce a NaN rotation, got {quat:?}",
            ),
        }
    }
    assert_eq!(
        yaw_rotation_toward(Vec3::new(f32::NAN, 0.0, 1.0)),
        None,
        "a NaN XZ component yields no heading, so the caller leaves facing alone",
    );

    // `+inf` is deliberately still a usable heading: `atan2(inf, inf)` is a
    // finite π/4, so there is nothing to guard against.
    let infinite = yaw_rotation_toward(Vec3::new(f32::INFINITY, 0.0, f32::INFINITY))
        .expect("an infinite direction still yields a finite diagonal heading");
    assert!(
        infinite.x.is_finite()
            && infinite.y.is_finite()
            && infinite.z.is_finite()
            && infinite.w.is_finite(),
    );
}

// Regression: `NaN.signum()` is NaN, so a non-finite yaw was ABSORBING — the
// corrupt rotation was written back and read as the next tick's current yaw.
#[test]
fn slew_yaw_is_total_over_non_finite_yaws() {
    let current = 0.5_f32;
    for target in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            slew_yaw(current, target, 0.25).to_bits(),
            current.to_bits(),
            "an unusable target yaw must hold the existing facing, not corrupt it",
        );
    }

    // A current yaw that is already corrupt must RE-SEAT rather than stay
    // wedged: the entity gets its facing back on the first tick with a usable
    // target, instead of reading its own NaN forever.
    let target = 1.25_f32;
    for corrupt in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let next = slew_yaw(corrupt, target, 0.25);
        assert!(next.is_finite(), "re-seating must produce a usable yaw");
        assert_eq!(
            next.to_bits(),
            target.to_bits(),
            "there is nothing to slew FROM, so the facing seats at the target",
        );
    }
}

#[test]
fn locomotion_intent_uses_xz_speed_and_shared_epsilon() {
    let below = LocomotionIntent::from_velocity(Vec3::new(MOVE_SPEED_EPSILON * 0.5, 99.0, 0.0));
    assert!(!below.moving, "below epsilon is stopped");
    assert_eq!(below.speed_xz_sq, (MOVE_SPEED_EPSILON * 0.5).powi(2));

    let at_epsilon = LocomotionIntent::from_velocity(Vec3::new(MOVE_SPEED_EPSILON, 0.0, 0.0));
    assert!(!at_epsilon.moving, "at epsilon is still stopped");

    let above = LocomotionIntent::from_velocity(Vec3::new(MOVE_SPEED_EPSILON * 1.1, 0.0, 0.0));
    assert!(above.moving, "above epsilon is moving");
}

/// The animation the tick would request for a direct graph state at a given
/// locomotion intent, driven through the graph substitution rule.
fn animation_for_test_state(state: &str, moving: bool) -> String {
    let graph = tuning();
    let brain = brain_with(graph, state);
    let (_, activity) = brain.activity_at_depth(0).unwrap();
    if !moving
        && matches!(activity.motion, Some(MotionVerb::ChaseTarget))
        && activity.action.is_none()
    {
        rest_animation(&brain.graph)
            .expect("test graph has a rest animation")
            .to_string()
    } else {
        activity
            .animation
            .as_deref()
            .expect("every test activity resolves an animation")
            .to_string()
    }
}

#[test]
fn a_stationary_locomotion_state_substitutes_the_rest_animation() {
    assert_eq!(
        animation_for_test_state(TEST_ALERT_STATE, false),
        "idle",
        "a chasing state with no action of its own yields to the graph's rest \
         animation at a standstill",
    );
    assert_eq!(
        animation_for_test_state(TEST_ALERT_STATE, true),
        "locomotion",
        "in motion it plays its own travel cycle",
    );
}

#[test]
fn non_locomotion_states_keep_their_own_animation_regardless_of_speed() {
    assert_eq!(animation_for_test_state(TEST_IDLE_STATE, true), "idle");
    assert_eq!(
        animation_for_test_state(TEST_ATTACK_STATE, false),
        "attack",
        "a chasing state that declares an action is not locomotion",
    );
    assert_eq!(animation_for_test_state(TEST_ATTACK_STATE, true), "attack");
    assert_eq!(animation_for_test_state(TEST_DEATH_STATE, true), "death");
}

#[test]
fn animation_switch_trigger_fires_on_state_or_locomotion_change_only() {
    assert!(should_switch_animation(true, false, false));
    assert!(should_switch_animation(true, true, false));
    assert!(should_switch_animation(false, true, false));
    assert!(should_switch_animation(false, false, true));
    assert!(!should_switch_animation(false, false, false));
    assert!(!should_switch_animation(false, true, true));
}

fn bind_candidate_filter_for_test(node: IrNode) -> BoundProgram<CandidateScope> {
    bind(
        &BakedIr {
            version: CURRENT_IR_VERSION,
            output: None,
            root: node,
        },
        &CandidateScope::for_validation(),
    )
    .expect("candidate filter binds")
}

/// Direct targeting unit tests exercise the same due-tick offer/eligibility
/// seam as the AI tick without adding collision fixtures. The retired `visible`
/// argument is intentionally ignored: LOS belongs only to the engine-floor
/// eligibility closure passed by the live caller, never upstream of offers.
fn select_target_for_test(
    registry: &EntityRegistry,
    from: Vec3,
    enemy_faction: f32,
    retained_target: Option<EntityId>,
    _visible: Option<&dyn Fn(EntityId) -> bool>,
    candidate_filter: Option<&BoundProgram<CandidateScope>>,
    candidate_scope: &mut CandidateScope,
) -> (Option<targeting::TargetCandidate>, Option<TargetPawn>) {
    let factions = FactionRegistry::default();
    let live_factions = LiveFactionSentiment::with_empty_overlay(&factions);
    let retained = retained_target.and_then(|entity| target_candidate(registry, entity, from));
    let index = crate::pawn_index::PawnIndex::for_test(registry);
    let offers = scanned_offers(
        &index,
        &live_factions,
        from,
        enemy_faction,
        None,
        retained_target,
    );
    let nearest = offers.nearest;
    let mut candidate_perception = |target: TargetPawn| {
        Some(perception::RawTargetPerception {
            target: target.entity,
            visible: true,
            enemy_eye: from,
            target_aim: target.position,
        })
    };
    let selected = select_target(
        retained,
        &offers,
        &index,
        registry,
        &live_factions,
        enemy_faction,
        candidate_filter,
        candidate_scope,
        &mut candidate_perception,
    )
    .map(|selection| selection.target);
    (nearest, selected)
}

#[test]
fn select_target_returns_single_player_pawn() {
    let mut reg = EntityRegistry::new();
    let pawn = spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));

    let (_, target) = select_target_for_test(
        &reg,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        None,
        None,
        None,
        &mut CandidateScope::for_validation(),
    );
    let target = target.expect("player target");

    assert_eq!(target.entity, pawn);
    assert!(target.position.abs_diff_eq(Vec3::new(5.0, 0.0, 0.0), EPS));
}

#[test]
fn select_target_chooses_nearer_remote_pawn_over_marked_local_pawn() {
    let mut reg = EntityRegistry::new();
    let local = spawn_player(&mut reg, Vec3::new(20.0, 0.0, 0.0));
    let remote = spawn_player(&mut reg, Vec3::new(3.0, 0.0, 0.0));
    reg.mark_local_player_pawn(local).unwrap();

    let (_, target) = select_target_for_test(
        &reg,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        None,
        None,
        None,
        &mut CandidateScope::for_validation(),
    );
    let target = target.expect("player target");

    assert_eq!(
        target.entity, remote,
        "nearest PlayerMovement pawn should win even when it is not local_player_pawn",
    );
    assert!(target.position.abs_diff_eq(Vec3::new(3.0, 0.0, 0.0), EPS));
}

#[test]
fn select_target_keeps_retained_target_when_other_pawn_is_only_slightly_nearer() {
    let mut reg = EntityRegistry::new();
    let retained = spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let slightly_nearer = spawn_player(&mut reg, Vec3::new(9.5, 0.0, 0.0));

    let (_, target) = select_target_for_test(
        &reg,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        Some(retained),
        None,
        None,
        &mut CandidateScope::for_validation(),
    );
    let target = target.expect("player target");

    assert_eq!(
        target.entity, retained,
        "sticky target hysteresis keeps the retained pawn unless another is > \
         {TARGET_SWITCH_HYSTERESIS_DISTANCE} unit closer",
    );
    assert_ne!(target.entity, slightly_nearer);
}

#[test]
fn select_target_switches_when_other_pawn_is_meaningfully_closer() {
    let mut reg = EntityRegistry::new();
    let retained = spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let closer = spawn_player(&mut reg, Vec3::new(8.5, 0.0, 0.0));

    let (_, target) = select_target_for_test(
        &reg,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        Some(retained),
        None,
        None,
        &mut CandidateScope::for_validation(),
    );
    let target = target.expect("player target");

    assert_eq!(
        target.entity, closer,
        "a pawn more than the hysteresis distance closer should steal aggro",
    );
}

#[test]
fn select_target_replaces_retained_target_when_retained_is_no_longer_player_pawn() {
    let mut reg = EntityRegistry::new();
    let retained = spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let replacement = spawn_player(&mut reg, Vec3::new(9.0, 0.0, 0.0));
    reg.remove_component::<PlayerMovementComponent>(retained)
        .unwrap();

    let (_, target) = select_target_for_test(
        &reg,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        Some(retained),
        None,
        None,
        &mut CandidateScope::for_validation(),
    );
    let target = target.expect("player target");

    assert_eq!(
        target.entity, replacement,
        "a retained id without PlayerMovement is invalid and cannot stay sticky",
    );
}

#[test]
fn candidate_filter_excludes_dead_offered_pawn_but_allows_live_one() {
    let mut registry = EntityRegistry::new();
    let dead = spawn_player(&mut registry, Vec3::new(2.0, 0.0, 0.0));
    let live = spawn_player(&mut registry, Vec3::new(4.0, 0.0, 0.0));
    let mut health = registry
        .get_component::<HealthComponent>(dead)
        .unwrap()
        .clone();
    health.death_handled = true;
    registry.set_component(dead, health).unwrap();
    let filter = bind_candidate_filter_for_test(IrNode::Select {
        cond: Box::new(IrNode::Input {
            name: "@candidate.died".into(),
            owner: None,
        }),
        a: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Bool(true),
        }),
    });
    let (_, target) = select_target_for_test(
        &registry,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        None,
        None,
        Some(&filter),
        &mut CandidateScope::for_validation(),
    );
    assert_eq!(target.expect("live candidate").entity, live);
}

#[test]
fn candidate_filter_is_never_evaluated_for_a_retained_target() {
    let mut registry = EntityRegistry::new();
    let retained = spawn_player(&mut registry, Vec3::new(2.0, 0.0, 0.0));
    let filter = bind_candidate_filter_for_test(IrNode::Gt {
        a: Box::new(IrNode::Input {
            name: CANDIDATE_DISTANCE_INPUT.into(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(100.0),
        }),
    });
    let mut candidate_scope = CandidateScope::for_validation();
    let (_, target) = select_target_for_test(
        &registry,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        Some(retained),
        None,
        Some(&filter),
        &mut candidate_scope,
    );
    assert_eq!(target.expect("retained candidate stays").entity, retained);
    let distance = candidate_scope
        .resolve_input(CANDIDATE_DISTANCE_INPUT)
        .expect("candidate distance input")
        .handle;
    assert_eq!(
        candidate_scope.read(&distance),
        IrValue::Number(0.0),
        "the untouched validation snapshot proves the retained pawn never entered filter evaluation"
    );
}

#[test]
fn candidate_distance_filter_honors_the_acquisition_boundary() {
    const RANGE: f32 = 10.0;
    const EPSILON: f32 = 0.01;
    let filter = bind_candidate_filter_for_test(IrNode::Le {
        a: Box::new(IrNode::Input {
            name: "@candidate.distance".into(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(RANGE),
        }),
    });
    let mut inside = EntityRegistry::new();
    let inside_pawn = spawn_player(&mut inside, Vec3::new(RANGE - EPSILON, 0.0, 0.0));
    let (_, selected) = select_target_for_test(
        &inside,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        None,
        None,
        Some(&filter),
        &mut CandidateScope::for_validation(),
    );
    assert_eq!(
        selected.expect("R - epsilon is eligible").entity,
        inside_pawn
    );

    let mut outside = EntityRegistry::new();
    spawn_player(&mut outside, Vec3::new(RANGE + EPSILON, 0.0, 0.0));
    let (_, selected) = select_target_for_test(
        &outside,
        Vec3::ZERO,
        ENEMY_DEFAULT_FACTION,
        None,
        None,
        Some(&filter),
        &mut CandidateScope::for_validation(),
    );
    assert!(selected.is_none(), "R + epsilon is ineligible");
}

#[test]
fn faction_seed_is_transparent_and_target_hostility_tracks_a_retained_target() {
    let mut graph = tuning();
    graph.envelope.transitions.insert(
        TEST_IDLE_STATE.to_string(),
        vec![edge(
            TEST_ALERT_STATE,
            brain_input(BRAIN_TARGET_HOSTILE_INPUT),
        )],
    );
    graph.envelope.transitions.insert(
        "*".to_string(),
        vec![
            edge(TEST_IDLE_STATE, target_lost()),
            edge(
                TEST_IDLE_STATE,
                IrNode::Select {
                    cond: Box::new(brain_input(BRAIN_TARGET_HOSTILE_INPUT)),
                    a: Box::new(IrNode::Const {
                        value: IrValue::Bool(false),
                    }),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Bool(true),
                    }),
                },
            ),
        ],
    );
    graph.candidate_filter = None;

    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let player = spawn_player(&mut registry, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, TEST_IDLE_STATE),
        50.0,
    );
    assert_eq!(
        registry
            .get_component::<EntityStateComponent>(enemy)
            .expect("spawned enemy carries entity state")
            .get(FACTION_STATE_FIELD),
        ENEMY_DEFAULT_FACTION,
        "the shared enemy assembly helper seeds faction one"
    );

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        enemy_state_name(&registry, enemy),
        TEST_ALERT_STATE,
        "an absent player faction reads zero, so the default enemy faction acquires it as hostile"
    );
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(player));

    // This models a trigger/touch reaction: its faction write happened before
    // the AI compute pass, so the retained-target fact sees it this same tick.
    registry
        .entity_state_mut(player)
        .expect("player carries entity state")
        .set(FACTION_STATE_FIELD, ENEMY_DEFAULT_FACTION);
    run_ai_tick(&mut registry, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&registry, enemy),
        TEST_IDLE_STATE,
        "the retained target is still selected for this tick, but targetHostile lets the authored interrupt stand down"
    );
    assert_eq!(
        enemy_acquired_target(&registry, enemy),
        None,
        "the idle state disengages after the authored targetHostile interrupt"
    );
}

#[test]
fn set_sentiment_flips_next_ai_tick_and_remains_directional() {
    let mut graph = tuning();
    graph.envelope.transitions.insert(
        TEST_IDLE_STATE.to_string(),
        vec![edge(
            TEST_ALERT_STATE,
            brain_input(BRAIN_TARGET_HOSTILE_INPUT),
        )],
    );
    graph.envelope.transitions.insert(
        "*".to_string(),
        vec![
            edge(TEST_IDLE_STATE, target_lost()),
            edge(
                TEST_IDLE_STATE,
                IrNode::Select {
                    cond: Box::new(brain_input(BRAIN_TARGET_HOSTILE_INPUT)),
                    a: Box::new(IrNode::Const {
                        value: IrValue::Bool(false),
                    }),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Bool(true),
                    }),
                },
            ),
        ],
    );
    graph.candidate_filter = None;

    let ctx = ScriptCtx::new();
    let factions = FactionRegistry::from_descriptors(vec![
        FactionDescriptor {
            name: "cabal".to_string(),
        },
        FactionDescriptor {
            name: "resistance".to_string(),
        },
    ])
    .expect("valid factions")
    .with_sentiments(vec![
        FactionSentimentDescriptor {
            from_faction: "cabal".to_string(),
            to_faction: "resistance".to_string(),
            sentiment: 0.0,
            tolerance: Some(0.0),
            decay: None,
        },
        FactionSentimentDescriptor {
            from_faction: "resistance".to_string(),
            to_faction: "cabal".to_string(),
            sentiment: 0.0,
            tolerance: Some(0.0),
            decay: None,
        },
    ])
    .expect("directed pairs resolve");
    ctx.data_registry.borrow_mut().replace_factions(
        factions,
        &mut ctx.faction_sentiment.borrow_mut(),
        &mut ctx.friendly_fire.borrow_mut(),
    );
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let player = spawn_player(&mut registry, Vec3::new(5.0, 0.0, 0.0));
    registry
        .entity_state_mut(player)
        .expect("player carries entity state")
        .set(FACTION_STATE_FIELD, 3.0);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, TEST_IDLE_STATE),
        50.0,
    );
    registry
        .entity_state_mut(enemy)
        .expect("enemy carries entity state")
        .set(FACTION_STATE_FIELD, 2.0);

    {
        let data = ctx.data_registry.borrow();
        run_ai_tick_with_navigation_and_impact(
            &mut registry,
            &mut runtime,
            0.016,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &data.factions,
                faction_sentiment: &ctx.faction_sentiment,
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
    }
    assert_eq!(enemy_state_name(&registry, enemy), TEST_IDLE_STATE);
    assert_eq!(enemy_acquired_target(&registry, enemy), None);

    // System reactions drain after the authoritative tick. Its next AI pass
    // must observe the new live value, not the immutable authored baseline.
    apply_set_sentiment(&ctx, "cabal", "resistance", -1.0)
        .expect("the reaction resolves the fixture factions");
    {
        let data = ctx.data_registry.borrow();
        run_ai_tick_with_navigation_and_impact(
            &mut registry,
            &mut runtime,
            0.016,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &data.factions,
                faction_sentiment: &ctx.faction_sentiment,
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
    }
    assert_eq!(enemy_state_name(&registry, enemy), TEST_ALERT_STATE);
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(player));

    // Retention keeps the target available to the durable guard fact. Swapping
    // both factions reverses the directed pair: resistance -> cabal is neutral
    // even though cabal -> resistance was hostile on acquisition.
    registry
        .entity_state_mut(enemy)
        .expect("enemy remains live")
        .set(FACTION_STATE_FIELD, 3.0);
    registry
        .entity_state_mut(player)
        .expect("player remains live")
        .set(FACTION_STATE_FIELD, 2.0);
    {
        let data = ctx.data_registry.borrow();
        run_ai_tick_with_navigation_and_impact(
            &mut registry,
            &mut runtime,
            0.016,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &data.factions,
                faction_sentiment: &ctx.faction_sentiment,
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
    }

    assert_eq!(
        enemy_state_name(&registry, enemy),
        TEST_IDLE_STATE,
        "the retained target's durable fact must use the reverse directional relation"
    );
}

// ---------------------------------------------------------------------------
// Acceptance: faction crossfire retaliation
//
// This is a full AI-tick fixture, not a duplicate of targeting's rank model:
// hits reach the Health chokepoint, CandidateScope resolves authored faction
// and tolerance state, and the compute/apply passes persist the selected target
// and its retaliation latch across ticks.
// ---------------------------------------------------------------------------

const CROSSFIRE_RAIDER_FACTION: f32 = 2.0;
const CROSSFIRE_SENTINEL_FACTION: f32 = 3.0;
const CROSSFIRE_LOW_TOLERANCE: f32 = 4.0;

/// The crossfire content as authored: raiders keep infighting through a
/// declared same-faction friendly-fire row of 1.
fn crossfire_factions() -> FactionRegistry {
    crossfire_sentiments()
        .with_friendly_fire(
            [FriendlyFireDescriptor {
                from_faction: "crossfire.raiders".to_string(),
                to_faction: "crossfire.raiders".to_string(),
                row: FriendlyFireRowDescriptor::damage(1.0),
            }],
            &FriendlyFireDefaultsDescriptor::default(),
        )
        .expect("crossfire infighting row resolves")
}

/// The crossfire relationships with no friendly-fire rows of their own: a
/// raider's hit on a raider takes the engine's same-faction row.
fn crossfire_sentiments() -> FactionRegistry {
    FactionRegistry::from_descriptors(vec![
        FactionDescriptor {
            name: "crossfire.raiders".to_string(),
        },
        FactionDescriptor {
            name: "crossfire.sentinels".to_string(),
        },
    ])
    .expect("crossfire factions are valid")
    .with_sentiments(vec![
        FactionSentimentDescriptor {
            from_faction: "crossfire.raiders".to_string(),
            to_faction: "crossfire.raiders".to_string(),
            sentiment: 0.0,
            tolerance: Some(CROSSFIRE_LOW_TOLERANCE),
            decay: None,
        },
        FactionSentimentDescriptor {
            from_faction: "crossfire.raiders".to_string(),
            to_faction: "crossfire.sentinels".to_string(),
            sentiment: -1.0,
            tolerance: Some(CROSSFIRE_LOW_TOLERANCE),
            decay: None,
        },
        FactionSentimentDescriptor {
            from_faction: "crossfire.sentinels".to_string(),
            to_faction: "crossfire.raiders".to_string(),
            sentiment: -1.0,
            tolerance: Some(f32::MAX),
            decay: None,
        },
        FactionSentimentDescriptor {
            from_faction: "crossfire.sentinels".to_string(),
            to_faction: "crossfire.sentinels".to_string(),
            sentiment: 0.0,
            tolerance: Some(f32::MAX),
            decay: None,
        },
    ])
    .expect("crossfire relationships resolve")
}

/// The behavior block shared by the dev-mod crossfire controls. The wildcard
/// is authored policy, not an engine-side retaliation exit: it is the only
/// reason the retained retaliation target stands down in this fixture.
fn crossfire_reference_graph() -> BehaviorGraphDescriptor {
    let mut graph = tuning();
    graph.candidate_filter = None;
    graph.retaliation = Some(RetaliationDescriptor {
        window_ms: 1_500.0,
        damage_weight: 1.0,
        recency_weight: 0.001,
    });
    graph.envelope.transitions.insert(
        "*".to_string(),
        vec![
            edge(
                TEST_IDLE_STATE,
                IrNode::Or {
                    a: Box::new(brain_input(BRAIN_TARGET_DIED_INPUT)),
                    b: Box::new(IrNode::Not {
                        x: Box::new(brain_input(BRAIN_TARGET_VISIBLE_INPUT)),
                    }),
                },
            ),
            edge(TEST_IDLE_STATE, target_lost()),
        ],
    );
    graph
}

fn set_crossfire_faction(registry: &mut EntityRegistry, entity: EntityId, faction: f32) {
    registry
        .entity_state_mut(entity)
        .expect("crossfire fixture entity is live")
        .set(FACTION_STATE_FIELD, faction);
}

fn set_crossfire_tolerance(registry: &mut EntityRegistry, entity: EntityId, tolerance: f32) {
    registry
        .entity_state_mut(entity)
        .expect("crossfire fixture enemy is live")
        .set(ARCHETYPE_TOLERANCE_STATE_FIELD, tolerance);
}

fn damage_crossfire_enemy(
    registry: &mut EntityRegistry,
    victim: EntityId,
    attacker: EntityId,
    amount: f32,
) {
    let mut context = DamageContext::new("test.crossfire", DamageProducer::InTick);
    context.attacker = Some(attacker);
    assert!(apply_damage_with_context(
        registry,
        victim,
        &DamagePayload {
            amount,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        },
        context,
    ));
}

fn run_crossfire_tick(
    registry: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    factions: &FactionRegistry,
    dt: f32,
) {
    run_ai_tick_with_navigation_and_impact(
        registry,
        runtime,
        dt,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: None,
            descriptors: &[],
            descriptor_generation: 0,
            factions,
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );
}

#[test]
fn faction_crossfire_reference_content_reprioritizes_holds_and_stands_down() {
    const DT: f32 = 0.016;
    let factions = crossfire_factions();
    let graph = crossfire_reference_graph();

    // A low-tolerance raider starts engaged with the nearer player, then turns
    // to either an over-tolerance neutral peer or hostile cross-faction peer.
    for (attacker_faction, label) in [
        (CROSSFIRE_RAIDER_FACTION, "same-faction"),
        (CROSSFIRE_SENTINEL_FACTION, "cross-faction"),
    ] {
        let mut registry = EntityRegistry::new();
        let mut runtime = AiRuntime::deciding_every_tick();
        let player = spawn_player(&mut registry, Vec3::new(3.0, 0.0, 0.0));
        let victim = spawn_enemy(
            &mut registry,
            Vec3::ZERO,
            BrainComponent::from_graph(&graph),
            100.0,
        );
        let attacker = spawn_enemy(
            &mut registry,
            Vec3::new(10.0, 0.0, 0.0),
            BrainComponent::from_graph(&graph),
            100.0,
        );
        set_crossfire_faction(&mut registry, victim, CROSSFIRE_RAIDER_FACTION);
        set_crossfire_tolerance(&mut registry, victim, CROSSFIRE_LOW_TOLERANCE);
        set_crossfire_faction(&mut registry, attacker, attacker_faction);

        run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
        assert_eq!(
            enemy_acquired_target(&registry, victim),
            Some(player),
            "{label} fixture must begin engaged with the nearer player",
        );

        damage_crossfire_enemy(&mut registry, victim, attacker, 8.0);
        run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
        assert_eq!(
            enemy_acquired_target(&registry, victim),
            Some(attacker),
            "an over-tolerance {label} attacker must beat the nearer player",
        );
        assert_eq!(
            enemy_retaliation_acquired_target(&registry, victim),
            Some(attacker),
            "the engine must mark the distant retaliation acquisition",
        );

        // The ledger no longer contributes once its age has passed the authored
        // window. The nearer player still cannot reclaim a latch-held attacker.
        run_crossfire_tick(&mut registry, &mut runtime, &factions, 1.0);
        run_crossfire_tick(&mut registry, &mut runtime, &factions, 1.0);
        assert_eq!(
            enemy_acquired_target(&registry, victim),
            Some(attacker),
            "ledger decay alone cannot drop a retaliation-held {label} attacker",
        );
        assert_eq!(
            enemy_retaliation_acquired_target(&registry, victim),
            Some(attacker)
        );

        // The transient exit is the authored targetDied/targetVisible guard,
        // not a special-case in retaliation ownership.
        let mut health = registry
            .get_component::<HealthComponent>(attacker)
            .expect("attacker carries health")
            .clone();
        health.current = 0.0;
        health.death_handled = true;
        registry.set_component(attacker, health).unwrap();
        run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
        assert_eq!(
            enemy_acquired_target(&registry, victim),
            None,
            "the authored targetDied guard stands the retaliator down",
        );
        assert_eq!(enemy_retaliation_acquired_target(&registry, victim), None);
    }

    // The stoic control sees the same distance and hit but uses the authored
    // finite f32 maximum tolerance, so normal nearest-hostile retention wins.
    for (attacker_faction, label) in [
        (CROSSFIRE_SENTINEL_FACTION, "same-faction"),
        (CROSSFIRE_RAIDER_FACTION, "cross-faction"),
    ] {
        let mut registry = EntityRegistry::new();
        let mut runtime = AiRuntime::deciding_every_tick();
        let player = spawn_player(&mut registry, Vec3::new(3.0, 0.0, 0.0));
        let victim = spawn_enemy(
            &mut registry,
            Vec3::ZERO,
            BrainComponent::from_graph(&graph),
            100.0,
        );
        let attacker = spawn_enemy(
            &mut registry,
            Vec3::new(10.0, 0.0, 0.0),
            BrainComponent::from_graph(&graph),
            100.0,
        );
        set_crossfire_faction(&mut registry, victim, CROSSFIRE_SENTINEL_FACTION);
        set_crossfire_tolerance(&mut registry, victim, f32::MAX);
        set_crossfire_faction(&mut registry, attacker, attacker_faction);

        run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
        assert_eq!(enemy_acquired_target(&registry, victim), Some(player));
        damage_crossfire_enemy(&mut registry, victim, attacker, 8.0);
        run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
        assert_eq!(
            enemy_acquired_target(&registry, victim),
            Some(player),
            "max-tolerance {label} control must keep the nearer player target",
        );
        assert_eq!(enemy_retaliation_acquired_target(&registry, victim), None);
    }

    // Two same-faction peers are both neutral until their ledger damage is
    // over tolerance. Their deliberately small score leapfrog proves a marked
    // target does not thrash; only the later large improvement transfers it.
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let player = spawn_player(&mut registry, Vec3::new(3.0, 0.0, 0.0));
    let victim = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        100.0,
    );
    let attacker_a = spawn_enemy(
        &mut registry,
        Vec3::new(8.0, 0.0, 0.0),
        BrainComponent::from_graph(&graph),
        100.0,
    );
    let attacker_b = spawn_enemy(
        &mut registry,
        Vec3::new(9.0, 0.0, 0.0),
        BrainComponent::from_graph(&graph),
        100.0,
    );
    for entity in [victim, attacker_a, attacker_b] {
        set_crossfire_faction(&mut registry, entity, CROSSFIRE_RAIDER_FACTION);
    }
    set_crossfire_tolerance(&mut registry, victim, CROSSFIRE_LOW_TOLERANCE);

    run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
    assert_eq!(enemy_acquired_target(&registry, victim), Some(player));
    damage_crossfire_enemy(&mut registry, victim, attacker_a, 10.0);
    run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
    assert_eq!(enemy_acquired_target(&registry, victim), Some(attacker_a));

    // The newer B hit is still within the strict one-point transfer margin.
    damage_crossfire_enemy(&mut registry, victim, attacker_b, 10.5);
    run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
    assert_eq!(
        enemy_acquired_target(&registry, victim),
        Some(attacker_a),
        "a within-margin peer leapfrog must not thrash the retaliation latch",
    );

    damage_crossfire_enemy(&mut registry, victim, attacker_b, 1.0);
    run_crossfire_tick(&mut registry, &mut runtime, &factions, DT);
    assert_eq!(
        enemy_acquired_target(&registry, victim),
        Some(attacker_b),
        "a challenger transfers only after its retaliation score clears the margin",
    );
    assert_eq!(
        enemy_retaliation_acquired_target(&registry, victim),
        Some(attacker_b)
    );
}

const PEER_PROJECTILE_DT: f32 = 0.016;
const PEER_PROJECTILE_DAMAGE: f32 = 8.0;

/// One simulation tick in which a monster's real projectile reaches a peer of
/// its faction that holds the nearer hostile player, who stands behind the
/// peer in the shot's lane, as its target.
struct PeerProjectileShot {
    registry: EntityRegistry,
    events: crate::sim::TickEvents,
    player: EntityId,
    victim: EntityId,
    attacker: EntityId,
    projectile: EntityId,
}

fn peer_projectile_tick(factions: &FactionRegistry, peer_faction: f32) -> PeerProjectileShot {
    const DT: f32 = PEER_PROJECTILE_DT;
    let graph = crossfire_reference_graph();
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let player = spawn_player(&mut registry, Vec3::new(-2.0, 0.0, 0.0));
    set_crossfire_faction(
        &mut registry,
        player,
        postretro_entities::PLAYER_FACTION_INDEX,
    );
    let victim = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        100.0,
    );
    let attacker = spawn_enemy(
        &mut registry,
        Vec3::new(10.0, 0.0, 0.0),
        BrainComponent::from_graph(&graph),
        100.0,
    );
    for entity in [victim, attacker] {
        set_crossfire_faction(&mut registry, entity, peer_faction);
    }
    set_crossfire_tolerance(&mut registry, victim, CROSSFIRE_LOW_TOLERANCE);

    run_crossfire_tick(&mut registry, &mut runtime, factions, DT);
    assert_eq!(
        enemy_acquired_target(&registry, victim),
        Some(player),
        "the nearer hostile player is retained before the projectile lands",
    );

    for body in [victim, player] {
        let mut health = registry
            .get_component::<HealthComponent>(body)
            .expect("crossfire body carries health")
            .clone();
        health.hitbox = Some(Hitbox {
            half_extents: Vec3::new(0.5, 1.0, 0.5),
            offset: Vec3::ZERO,
        });
        registry
            .set_component(body, health)
            .expect("crossfire body remains live");
    }

    let projectile = registry.spawn(Transform {
        position: Vec3::new(1.25, 0.5, 0.0),
        ..Transform::default()
    });
    registry
        .set_component(
            projectile,
            ProjectileComponent {
                source_sounds: None,
                predicted_visible: true,
                knockback_impulse: [0.0; 3],
                direction: Vec3::NEG_X.to_array(),
                // One tick carries it past the peer to the player behind.
                speed: 250.0,
                radius: 0.0,
                remaining_range: 10.0,
                remaining_lifetime: 1.0,
                damage: PEER_PROJECTILE_DAMAGE,
                credit_source: "test.crossfire.projectile".to_string(),
                owner_pawn: attacker,
                owner_life: 0,
                owner_faction: entity_faction(&registry, attacker),
                owner_weapon: attacker,
                attackerless: false,
                spawned: false,
                predicted_shot_id: None,
                elapsed_flight_age: 0.0,
                flipbook_active: false,
                impact_light: None,
                splash: None,
                source_weapon: Some("enemy.rifle".to_string()),
                source_mode: None,
                source_action: None,
                source_shot: None,
                activation: None,
                damage_type: None,
            },
        )
        .expect("active crossfire projectile attaches");

    let registry = Rc::new(RefCell::new(registry));
    let world = CollisionWorld::new();
    let hit_zones = HitZoneStore::new();
    let mut progress = ProgressTracker::new();
    let mut mover_states = MoverTickStateTable::default();
    let mut touch_system = TouchSystem::default();
    let command = SimCommand {
        quick_button: Default::default(),
        attack_mode_selector: Default::default(),
        attack_mode_press: None,
        assist_held: false,
        input_tick: 0,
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
        },
        fire_button: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
        reload: false,
        firing_slot: 0,
        select_slot: None,
        use_pressed: false,
        drop_pressed: false,
    };
    let no_edges = HashMap::new();
    let events = crate::sim::simulate_tick_with_presentation_aim(
        registry.clone(),
        &world,
        &hit_zones,
        None,
        postretro_collision::EnvironmentView::level_only(0.0),
        false,
        0.0,
        (0.0, 0.0),
        &mut progress,
        crate::tick_runner!(&mut runtime),
        &[],
        &mut mover_states,
        &[],
        &command,
        |_| PostMovementCommand {
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
        },
        DT,
        &mut touch_system,
        &mut Default::default(),
        &[],
        0,
        factions,
        &RefCell::new(FactionSentimentState::default()),
        &Default::default(),
        None,
        &no_edges,
        &no_edges,
        None,
        |_, _, _| {},
        |_| {},
        crate::sim::TimingGate::OFF,
    );

    PeerProjectileShot {
        registry: Rc::try_unwrap(registry)
            .unwrap_or_else(|_| panic!("the tick releases the registry"))
            .into_inner(),
        events,
        player,
        victim,
        attacker,
        projectile,
    }
}

// Regression: authoritative projectile flight ran after the complete AI pass,
// so its attacker-ledger write could not affect target selection until a later
// simulation tick.
#[test]
fn projectile_peer_hit_reaches_retaliation_selection_in_the_same_simulation_tick() {
    const DT: f32 = PEER_PROJECTILE_DT;
    const DAMAGE: f32 = PEER_PROJECTILE_DAMAGE;

    // Crossfire content declares raiders -> raiders `{ damage: 1 }`.
    let PeerProjectileShot {
        mut registry,
        events,
        victim,
        attacker,
        projectile,
        ..
    } = peer_projectile_tick(&crossfire_factions(), CROSSFIRE_RAIDER_FACTION);

    assert_eq!(events.local_projectile_contacts.len(), 1);
    assert_eq!(events.local_projectile_contacts[0].projectile, projectile);
    // The enemy projectile's contact fires `impact` once, sounding like the
    // weapon it was fired from rather than like the enemy that fired it.
    let impacts: Vec<_> = events
        .weapon
        .iter()
        .filter(|emission| emission.address == "impact")
        .collect();
    let [impact] = impacts.as_slice() else {
        panic!("one impact emission, got {:?}", events.weapon);
    };
    assert_eq!(impact.weapon.as_deref(), Some("enemy.rifle"));
    let postretro_entities::Emitter::Contacts(contacts) = &impact.emitter else {
        panic!("impact carries contacts, got {:?}", impact.emitter);
    };
    assert_eq!(
        contacts
            .iter()
            .map(|contact| contact.hit)
            .collect::<Vec<_>>(),
        [postretro_entities::ContactHit::Entity(victim)],
    );
    assert!(
        !registry.exists(projectile),
        "the impacting projectile retires"
    );
    assert_eq!(
        registry
            .get_component::<HealthComponent>(victim)
            .expect("victim survives the focused hit")
            .current,
        100.0 - DAMAGE,
    );
    assert_eq!(registry.take_impact_dispatches().len(), 1);
    let brain = registry
        .get_component::<BrainComponent>(victim)
        .expect("victim keeps its brain after the tick");
    let ledger = brain
        .recent_attacker(attacker)
        .expect("projectile impact records its owning peer");
    assert!((ledger.accumulated_damage - DAMAGE).abs() <= EPS);
    assert!((ledger.time_since_damage_ms - DT * 1_000.0).abs() <= EPS);
    assert_eq!(
        brain.acquired_target,
        Some(attacker),
        "same-tick AI selection observes the projectile-seeded ledger",
    );
    assert_eq!(brain.retaliation_acquired_target, Some(attacker));
}

// Under the engine's same-faction row a monster's projectile passes its
// peer, drawing no contact, dealing nothing and starting no retaliation, and
// lands on the player behind it. Default-faction monsters and the crossfire
// raiders without their declared row behave alike.
#[test]
fn peer_projectile_passes_under_the_default() {
    for peer_faction in [ENEMY_DEFAULT_FACTION, CROSSFIRE_RAIDER_FACTION] {
        let PeerProjectileShot {
            mut registry,
            events,
            player,
            victim,
            attacker,
            projectile,
        } = peer_projectile_tick(&crossfire_sentiments(), peer_faction);

        let contacts: Vec<_> = events
            .local_projectile_contacts
            .iter()
            .map(|contact| (contact.projectile, contact.target))
            .collect();
        assert_eq!(
            contacts,
            [(projectile, Some(player))],
            "faction {peer_faction}: the shot passes the peer and stops on the player"
        );
        assert!(
            !registry.exists(projectile),
            "the impacting projectile retires"
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(player)
                .expect("the player survives")
                .current,
            100.0 - PEER_PROJECTILE_DAMAGE,
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(victim)
                .expect("victim survives")
                .current,
            100.0,
        );
        let dispatches = registry.take_impact_dispatches();
        assert_eq!(
            dispatches.iter().map(|hit| hit.target).collect::<Vec<_>>(),
            [player],
            "only the player's hit dispatches"
        );
        let brain = registry
            .get_component::<BrainComponent>(victim)
            .expect("victim keeps its brain after the tick");
        assert!(
            brain.recent_attacker(attacker).is_none(),
            "no retaliation record"
        );
        assert!(
            brain.awareness.meter(attacker).is_none(),
            "no awareness fill"
        );
        assert!(
            brain.time_since_damage_ms > PEER_PROJECTILE_DT * 1_000.0,
            "damage recency is not reset"
        );
        assert_eq!(brain.retaliation_acquired_target, None);
        assert_eq!(
            brain.acquired_target,
            Some(player),
            "the peer keeps the nearer hostile player"
        );
    }
}

const SENTIMENT_CABAL: &str = "sentiment.cabal";
const SENTIMENT_RESISTANCE: &str = "sentiment.resistance";
const SENTIMENT_TARGET_TAG: &str = "faction-sentiment-target";

fn faction_sentiment_fixture_factions() -> FactionRegistry {
    FactionRegistry::from_descriptors(vec![
        FactionDescriptor {
            name: SENTIMENT_CABAL.to_string(),
        },
        FactionDescriptor {
            name: SENTIMENT_RESISTANCE.to_string(),
        },
    ])
    .expect("fixture faction names are valid")
    .with_sentiments([
        FactionSentimentDescriptor {
            from_faction: SENTIMENT_CABAL.to_string(),
            to_faction: SENTIMENT_RESISTANCE.to_string(),
            sentiment: 0.25,
            tolerance: Some(4.0),
            decay: Some(0.25),
        },
        FactionSentimentDescriptor {
            from_faction: SENTIMENT_RESISTANCE.to_string(),
            to_faction: SENTIMENT_CABAL.to_string(),
            sentiment: 0.25,
            tolerance: Some(4.0),
            decay: Some(0.25),
        },
    ])
    .expect("fixture relationships resolve")
}

fn sentiment_adjust_effect(from: &str, toward: &str, delta: f32) -> serde_json::Value {
    serde_json::json!({
        "primitive": "adjustSentiment",
        "target": from,
        "args": {
            "toward": toward,
            "delta": { "op": "const", "value": delta },
        },
    })
}

fn faction_sentiment_policy(policy: Vec<serde_json::Value>) -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: "faction-sentiment.backstab".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some(SENTIMENT_TARGET_TAG.to_string()),
        policy,
    }
}

/// Test-only composition of the existing fixed-tick seam, impact-policy
/// runtime, frame-end sentiment writer, and persistence codec. It deliberately
/// owns no alternate simulation path: every tick goes through production
/// `simulate_tick_with_presentation_aim`.
struct FactionSentimentHarness {
    ctx: ScriptCtx,
    factions: FactionRegistry,
    policies: ImpactPolicyRuntime,
    progress: ProgressTracker,
    ai: AiRuntime,
    mover_states: MoverTickStateTable,
    touch_system: TouchSystem,
    world: CollisionWorld,
    hit_zones: HitZoneStore,
}

impl FactionSentimentHarness {
    fn new(policy: ImpactEventDescriptor) -> Self {
        let ctx = ScriptCtx::new();
        let factions = faction_sentiment_fixture_factions();
        ctx.data_registry.borrow_mut().replace_factions(
            factions.clone(),
            &mut ctx.faction_sentiment.borrow_mut(),
            &mut ctx.friendly_fire.borrow_mut(),
        );
        let mut policies = ImpactPolicyRuntime::new(ctx.clone());
        policies.replace_global_events(vec![policy]);
        Self {
            ctx,
            factions,
            policies,
            progress: ProgressTracker::new(),
            ai: AiRuntime::deciding_every_tick(),
            mover_states: MoverTickStateTable::default(),
            touch_system: TouchSystem::default(),
            world: CollisionWorld::new(),
            hit_zones: HitZoneStore::new(),
        }
    }

    fn replace_policy(&mut self, policy: ImpactEventDescriptor) {
        self.policies.replace_global_events(vec![policy]);
    }

    fn tick(&mut self, tick_dt: f32) -> crate::sim::TickEvents {
        let no_edges = HashMap::new();
        let policies = &mut self.policies;
        crate::sim::simulate_tick_with_presentation_aim(
            self.ctx.registry.clone(),
            &self.world,
            &self.hit_zones,
            None,
            postretro_collision::EnvironmentView::level_only(0.0),
            false,
            0.0,
            (0.0, 0.0),
            &mut self.progress,
            crate::tick_runner!(&mut self.ai),
            &[],
            &mut self.mover_states,
            &[],
            &SimCommand {
                quick_button: Default::default(),
                attack_mode_selector: Default::default(),
                attack_mode_press: None,
                assist_held: false,
                input_tick: 0,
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
                },
                fire_button: crate::weapon::FireButtonState {
                    pressed: false,
                    active: false,
                },
                reload: false,
                firing_slot: 0,
                select_slot: None,
                use_pressed: false,
                drop_pressed: false,
            },
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            tick_dt,
            &mut self.touch_system,
            &mut Default::default(),
            &[],
            0,
            &self.factions,
            self.ctx.faction_sentiment.as_ref(),
            &Default::default(),
            None,
            &no_edges,
            &no_edges,
            None,
            |_, _, _| {},
            |registry| policies.evaluate_pending_in_registry(registry),
            crate::sim::TimingGate::OFF,
        )
    }

    fn spawn_enemy(&self, faction: f32, position: Vec3) -> EntityId {
        let mut registry = self.ctx.registry.borrow_mut();
        let enemy = spawn_enemy(
            &mut registry,
            position,
            brain_with(tuning(), TEST_IDLE_STATE),
            100.0,
        );
        set_crossfire_faction(&mut registry, enemy, faction);
        set_crossfire_tolerance(&mut registry, enemy, 4.0);
        enemy
    }

    fn launch_backstab_projectile(&self, attacker: EntityId) -> EntityId {
        let mut registry = self.ctx.registry.borrow_mut();
        let owner_weapon = registry.spawn(Transform::default());
        let projectile = registry.spawn(Transform {
            position: Vec3::new(1.25, 0.0, 0.0),
            ..Transform::default()
        });
        let owner_faction = entity_faction(&registry, attacker);
        registry
            .set_component(
                projectile,
                ProjectileComponent {
                    source_sounds: None,
                    predicted_visible: true,
                    knockback_impulse: [0.0; 3],
                    direction: Vec3::NEG_X.to_array(),
                    speed: 100.0,
                    radius: 0.0,
                    remaining_range: 10.0,
                    remaining_lifetime: 1.0,
                    damage: 10.0,
                    credit_source: "test.faction-sentiment.projectile".to_string(),
                    owner_pawn: attacker,
                    owner_life: 0,
                    owner_faction,
                    owner_weapon,
                    attackerless: false,
                    spawned: false,
                    predicted_shot_id: None,
                    elapsed_flight_age: 0.0,
                    flipbook_active: false,
                    impact_light: None,
                    splash: None,
                    source_weapon: None,
                    source_mode: None,
                    source_action: None,
                    source_shot: None,
                    activation: None,
                    damage_type: None,
                },
            )
            .expect("fixture projectile attaches");
        projectile
    }
}

#[test]
fn sim_tick_decays_sentiment_before_same_tick_ai_target_selection() {
    const STARTING_HOSTILITY: f32 = -0.01;
    const TICK_DT: f32 = 0.1;

    let mut harness = FactionSentimentHarness::new(faction_sentiment_policy(Vec::new()));
    let cabal = harness
        .factions
        .index_for_name(SENTIMENT_CABAL)
        .expect("fixture cabal resolves");
    let resistance = harness
        .factions
        .index_for_name(SENTIMENT_RESISTANCE)
        .expect("fixture resistance resolves");
    let cabal_enemy = harness.spawn_enemy(cabal, Vec3::ZERO);
    let resistance_enemy = harness.spawn_enemy(resistance, Vec3::new(10.0, 0.0, 0.0));
    harness
        .ctx
        .faction_sentiment
        .borrow_mut()
        .set(
            cabal,
            resistance,
            STARTING_HOSTILITY,
            harness.factions.sentiment(cabal, resistance),
        )
        .expect("fixture hostility diverges from the friendly baseline");
    {
        let overlay = harness.ctx.faction_sentiment.borrow();
        let live = LiveFactionSentiment::new(&harness.factions, &overlay);
        assert!(
            live.sentiment(cabal, resistance) < 0.0,
            "the pre-tick value must make resistance a hostile candidate",
        );
    }

    harness.tick(TICK_DT);

    let decayed = harness
        .ctx
        .faction_sentiment
        .borrow()
        .get(cabal, resistance)
        .expect("one tick remains short of the positive baseline");
    assert!(
        decayed > 0.0,
        "the fixed delta must cross the hostility threshold before AI reads it, got {decayed}",
    );
    assert_eq!(
        enemy_acquired_target(&harness.ctx.registry.borrow(), cabal_enemy),
        None,
        "this tick's concrete-host AI decision must see the decayed friendly value, not acquire {resistance_enemy:?}",
    );
}

/// Full consumer proof for faction sentiment: the actual projectile stage feeds
/// the policy runtime before AI, authored reaction writes land at frame end,
/// persistence rekeys the sparse overlay by faction name, and duplicate impact
/// effects retain their declared FIFO order.
#[test]
fn faction_sentiment_backstab_brawl_decay_reaction_persistence_and_fifo() {
    const IMPACT_DT: f32 = 0.016;
    const EPSILON: f32 = 1.0e-5;

    let mut harness = FactionSentimentHarness::new(faction_sentiment_policy(vec![
        sentiment_adjust_effect("@impact.target", "@impact.source", -0.5),
        sentiment_adjust_effect("@impact.source", "@impact.target", -0.5),
    ]));
    let cabal = harness
        .factions
        .index_for_name(SENTIMENT_CABAL)
        .expect("fixture cabal resolves");
    let resistance = harness
        .factions
        .index_for_name(SENTIMENT_RESISTANCE)
        .expect("fixture resistance resolves");
    let cabal_enemy = harness.spawn_enemy(cabal, Vec3::new(10.0, 0.0, 0.0));
    let resistance_enemy = harness.spawn_enemy(resistance, Vec3::ZERO);
    {
        let mut registry = harness.ctx.registry.borrow_mut();
        registry
            .set_tags(resistance_enemy, vec![SENTIMENT_TARGET_TAG.to_string()])
            .expect("impact target accepts the authored policy tag");
        let mut health = registry
            .get_component::<HealthComponent>(resistance_enemy)
            .expect("fixture target carries health")
            .clone();
        health.hitbox = Some(Hitbox {
            half_extents: Vec3::splat(0.5),
            offset: Vec3::ZERO,
        });
        registry
            .set_component(resistance_enemy, health)
            .expect("fixture target retains its hitbox");
    }

    let projectile = harness.launch_backstab_projectile(cabal_enemy);
    let events = harness.tick(IMPACT_DT);
    assert_eq!(events.local_projectile_contacts.len(), 1);
    assert_eq!(events.local_projectile_contacts[0].projectile, projectile);
    {
        let overlay = harness.ctx.faction_sentiment.borrow();
        assert!(
            overlay
                .get(cabal, resistance)
                .expect("source-to-target pair diverges")
                < 0.0,
            "the projectile's source-chained effect makes cabal hostile on the impact tick"
        );
        assert!(
            overlay
                .get(resistance, cabal)
                .expect("target-to-source pair diverges")
                < 0.0,
            "the projectile's target-chained effect makes resistance hostile on the impact tick"
        );
    }
    let registry = harness.ctx.registry.borrow();
    assert_eq!(
        enemy_acquired_target(&registry, cabal_enemy),
        Some(resistance_enemy),
        "cabal reads the post-impact hostile value before this tick's AI selection",
    );
    assert_eq!(
        enemy_acquired_target(&registry, resistance_enemy),
        Some(cabal_enemy),
        "resistance reads its reciprocal hostile value in the same AI pass",
    );
    assert!(
        (registry
            .get_component::<HealthComponent>(resistance_enemy)
            .expect("the focused hit is non-lethal")
            .current
            - 90.0)
            .abs()
            <= EPSILON
    );
    drop(registry);

    // No projectile or weapon fires on these distant peers. Each fixed tick's
    // decay therefore moves the live pair strictly toward its 0.25 baseline.
    let mut previous = harness
        .ctx
        .faction_sentiment
        .borrow()
        .get(cabal, resistance)
        .expect("impact left a live pair");
    for _ in 0..3 {
        harness.tick(0.1);
        let next = harness
            .ctx
            .faction_sentiment
            .borrow()
            .get(cabal, resistance)
            .expect("the pair remains diverged during the short cooldown window");
        assert!(
            next > previous && next < 0.25,
            "decay must be monotonic toward the sympathetic baseline: {previous} -> {next}",
        );
        previous = next;
    }

    // `apply_set_sentiment` is the app's frame-end system-reaction writer.
    // It must replace, rather than add to, the cooled live value.
    apply_set_sentiment(&harness.ctx, SENTIMENT_CABAL, SENTIMENT_RESISTANCE, -0.75)
        .expect("the authored story beat resolves both faction names");
    assert!(
        (harness
            .ctx
            .faction_sentiment
            .borrow()
            .get(cabal, resistance)
            .expect("story beat keeps the pair diverged")
            + 0.75)
            .abs()
            <= EPSILON,
        "setSentiment overrides the current decayed value",
    );

    // Simulate a level transition: content recommits its unchanged baseline,
    // then a fresh session overlay restores the name-keyed sparse save.
    let empty_slots = BTreeSet::new();
    let mut saved =
        collect_persisted_state(&harness.ctx.slot_table.borrow(), None, &empty_slots).state;
    assert!(
        collect_persisted_faction_sentiment(
            &mut saved,
            &harness.ctx.faction_sentiment.borrow(),
            &harness.factions,
        )
        .is_empty()
    );
    let encoded = serde_json::to_vec(&saved).expect("faction save serializes");
    let saved: PersistedState = serde_json::from_slice(&encoded).expect("faction save restores");
    harness.ctx.data_registry.borrow_mut().replace_factions(
        harness.factions.clone(),
        &mut harness.ctx.faction_sentiment.borrow_mut(),
        &mut harness.ctx.friendly_fire.borrow_mut(),
    );
    let mut restored = FactionSentimentState::default();
    assert!(
        overlay_persisted_faction_sentiment(&mut restored, &harness.factions, &saved).is_empty()
    );
    assert!(
        (restored
            .get(cabal, resistance)
            .expect("level-change restore resolves the saved pair")
            + 0.75)
            .abs()
            <= EPSILON,
        "a diverged directional pair survives save/restore across the level change",
    );

    // Start a fresh one-frame ordering witness. The impact is in-tick and the
    // story beat is applied only after `tick` returns, exactly where App drains
    // system reactions. A newly spawned cabal brain proves that next tick sees
    // the frame-end friendly override rather than the preceding hostile impact.
    *harness.ctx.faction_sentiment.borrow_mut() = FactionSentimentState::default();
    harness.replace_policy(faction_sentiment_policy(vec![
        sentiment_adjust_effect("@impact.target", "@impact.source", -0.5),
        sentiment_adjust_effect("@impact.source", "@impact.target", -0.5),
    ]));
    harness.launch_backstab_projectile(cabal_enemy);
    harness.tick(IMPACT_DT);
    assert_eq!(
        enemy_acquired_target(&harness.ctx.registry.borrow(), cabal_enemy),
        Some(resistance_enemy),
        "the impact still reaches this tick's AI before the frame-end reaction",
    );
    apply_set_sentiment(&harness.ctx, SENTIMENT_CABAL, SENTIMENT_RESISTANCE, 0.75)
        .expect("frame-end story reaction remains a valid authoring path");
    let fresh_cabal = harness.spawn_enemy(cabal, Vec3::new(20.0, 0.0, 0.0));
    harness.tick(IMPACT_DT);
    assert_eq!(
        enemy_acquired_target(&harness.ctx.registry.borrow(), fresh_cabal),
        None,
        "the next tick reads the frame-end friendly write; it cannot see that reaction on the prior impact tick",
    );

    // Two effects on the same directed pair share one actual projectile tick.
    // The deliberately non-associative f32 witness makes their declared FIFO
    // order observable. Pre-impact decay moves 16,777,216 down by one ULP to
    // 16,777,215; then -16,777,216 followed by +0.5 yields -0.5. Reversing
    // the effects rounds the +0.5 up first and instead yields 0.
    *harness.ctx.faction_sentiment.borrow_mut() = FactionSentimentState::default();
    harness.replace_policy(faction_sentiment_policy(vec![
        sentiment_adjust_effect("@impact.target", "@impact.source", -16_777_216.0),
        sentiment_adjust_effect("@impact.target", "@impact.source", 0.5),
    ]));
    harness
        .ctx
        .faction_sentiment
        .borrow_mut()
        .set(
            resistance,
            cabal,
            16_777_216.0,
            harness.factions.sentiment(resistance, cabal),
        )
        .unwrap();
    harness.launch_backstab_projectile(cabal_enemy);
    harness.tick(IMPACT_DT);
    assert_eq!(
        harness
            .ctx
            .faction_sentiment
            .borrow()
            .get(resistance, cabal),
        Some(-0.5),
        "both same-tick impact effects apply once and in their authored FIFO order",
    );
}

// Regression: lethal ready remote damage landed before AI, but the unlatched
// zero-HP brain still emitted one contact attack before the later death sweep.
#[test]
fn lethal_ready_remote_hit_quiesces_brain_before_same_tick_ai_outcomes() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::X);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ATTACK_STATE),
        50.0,
    );
    let registry = Rc::new(RefCell::new(registry));
    let world = CollisionWorld::new();
    let hit_zones = HitZoneStore::new();
    let mut progress = ProgressTracker::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut mover_states = MoverTickStateTable::default();
    let mut touch_system = TouchSystem::default();
    let no_edges = HashMap::new();

    let events = crate::sim::simulate_tick_with_presentation_aim(
        registry.clone(),
        &world,
        &hit_zones,
        None,
        postretro_collision::EnvironmentView::level_only(0.0),
        false,
        0.0,
        (0.0, 0.0),
        &mut progress,
        crate::tick_runner!(&mut runtime),
        &[],
        &mut mover_states,
        &[],
        &SimCommand {
            quick_button: Default::default(),
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
            assist_held: false,
            input_tick: 0,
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
            },
            fire_button: crate::weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            reload: false,
            firing_slot: 0,
            select_slot: None,
            use_pressed: false,
            drop_pressed: false,
        },
        |_| PostMovementCommand {
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
        },
        0.016,
        &mut touch_system,
        &mut Default::default(),
        &[],
        0,
        &FactionRegistry::default(),
        &RefCell::new(FactionSentimentState::default()),
        &Default::default(),
        None,
        &no_edges,
        &no_edges,
        None,
        |registry, _, on_impact| {
            apply_damage_with_context(
                registry,
                enemy,
                &DamagePayload {
                    amount: 50.0,
                    impulse: glam::Vec3::ZERO,
                    damage_type: None,
                },
                DamageContext {
                    source_id: "test.remote.lethal".to_string(),
                    attacker: Some(pawn),
                    weapon: None,
                    zone: None,
                    producer: DamageProducer::InTick,
                    point: None,
                    attacker_life: None,
                    status: None,
                    damage_scale: 1.0,
                    registers: true,
                    stamp: None,
                },
            );
            on_impact(registry);
        },
        |_| {},
        crate::sim::TimingGate::OFF,
    );

    assert!(
        events.ai.is_empty(),
        "the depleted brain emits no AI outcome"
    );
    assert!(events.enemy_projectile_spawns.is_empty());
    assert_eq!(player_hp(&registry.borrow(), pawn), 100.0);
    let registry = registry.borrow();
    let health = registry.get_component::<HealthComponent>(enemy).unwrap();
    assert_eq!(health.current, 0.0);
    assert!(
        health.death_handled,
        "the later death sweep still owns the latch"
    );
}

// Regression: a later brain's precomputed projectile outcome still fired after
// an earlier brain lethally damaged it in the same AI apply batch.
#[test]
fn same_batch_lethal_contact_quiesces_later_projectile_attack() {
    let mut contact_graph = standing_attack_graph();
    contact_graph
        .attacks
        .get_mut("attack")
        .expect("standing graph declares its attack")
        .damage = Some(25.0);
    let projectile_graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];

    let mut registry = EntityRegistry::new();
    let first = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&contact_graph, "strike"),
        50.0,
    );
    let second = spawn_enemy(
        &mut registry,
        Vec3::X,
        authored_brain(&projectile_graph, "strike"),
        25.0,
    );
    registry
        .entity_state_mut(first)
        .expect("first actor remains live")
        .set(
            FACTION_STATE_FIELD,
            postretro_entities::PLAYER_FACTION_INDEX,
        );
    set_enemy_yaw(&mut registry, second, -std::f32::consts::FRAC_PI_2);

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut AiRuntime::deciding_every_tick(),
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );

    assert_eq!(
        event_addresses(&result.events),
        vec![Cow::Borrowed(ENEMY_ATTACK_EVENT)],
        "only the first actor's contact attack raises an event",
    );
    assert!(
        result.projectile_spawns.is_empty(),
        "the lethally hit second actor must not publish a projectile spawn",
    );
    assert!(
        projectile_ids(&registry).is_empty(),
        "the lethally hit second actor must not materialize a projectile",
    );
    assert_eq!(player_hp(&registry, first), 50.0);
    let second_health = registry
        .get_component::<HealthComponent>(second)
        .expect("zero HP alone keeps the second actor live");
    assert_eq!(second_health.current, 0.0);
    assert!(
        !second_health.death_handled,
        "the later death sweep still owns the death latch",
    );
}

// Regression: two contact attackers committed their fire state during compute,
// so the later one still raised an attack against a target the first had killed.
#[test]
fn same_batch_contact_fire_rejects_target_killed_by_earlier_outcome() {
    let mut killing_graph = standing_attack_graph();
    killing_graph
        .attacks
        .get_mut("attack")
        .expect("standing graph declares its attack")
        .damage = Some(100.0);
    let later_graph = standing_attack_graph();

    let mut registry = EntityRegistry::new();
    let target = spawn_player(&mut registry, Vec3::X);
    let first = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&killing_graph, "strike"),
        50.0,
    );
    let later = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&later_graph, "strike"),
        50.0,
    );

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut AiRuntime::deciding_every_tick(),
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &[],
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );

    assert_eq!(
        event_addresses(&result.events),
        vec![Cow::Borrowed(ENEMY_ATTACK_EVENT)]
    );
    assert_eq!(player_hp(&registry, target), 0.0);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(first)
            .expect("first actor keeps its brain")
            .activity_attack_count(0),
        Some(1),
    );
    let later_brain = registry
        .get_component::<BrainComponent>(later)
        .expect("rejected actor keeps its brain");
    assert_eq!(later_brain.activity_attack_count(0), Some(0));
    assert!(
        !later_brain
            .attack_cooldown_remaining_ms
            .contains_key("attack")
    );
}

// Regression: a projectile proposal against a target killed earlier in the
// apply batch still spawned, raised an event, and consumed its fire latch.
#[test]
fn same_batch_projectile_fire_rejects_target_killed_by_earlier_outcome() {
    let mut killing_graph = standing_attack_graph();
    killing_graph
        .attacks
        .get_mut("attack")
        .expect("standing graph declares its attack")
        .damage = Some(100.0);
    let projectile_graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];

    let mut registry = EntityRegistry::new();
    let target = spawn_player(&mut registry, Vec3::X);
    let _first = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&killing_graph, "strike"),
        50.0,
    );
    let later = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&projectile_graph, "strike"),
        50.0,
    );

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut AiRuntime::deciding_every_tick(),
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 1,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );

    assert_eq!(
        event_addresses(&result.events),
        vec![Cow::Borrowed(ENEMY_ATTACK_EVENT)]
    );
    assert_eq!(player_hp(&registry, target), 0.0);
    assert!(result.projectile_spawns.is_empty());
    assert!(projectile_ids(&registry).is_empty());
    let later_brain = registry
        .get_component::<BrainComponent>(later)
        .expect("rejected actor keeps its brain");
    assert_eq!(later_brain.activity_attack_count(0), Some(0));
    assert!(
        !later_brain
            .attack_cooldown_remaining_ms
            .contains_key("attack")
    );
}

fn queued_despawn_impact_policy() -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: "same_batch_terminal_despawn".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some("sameBatchTerminalDespawn".to_string()),
        policy: vec![serde_json::json!({
            "primitive": "despawn",
            "target": "@impact.target",
            "args": { "afterMs": 1000.0 },
        })],
    }
}

// Regression: a positive-HP target with a queued despawn remained registry-live,
// so a later precomputed contact outcome damaged it and fired policy again.
#[test]
fn same_batch_contact_fire_rejects_target_committed_to_despawn_by_earlier_policy() {
    let graph = standing_attack_graph();
    let mut registry = EntityRegistry::new();
    let target = spawn_player(&mut registry, Vec3::X);
    let first = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    let later = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    registry
        .set_tags(target, vec!["sameBatchTerminalDespawn".to_string()])
        .expect("policy target remains live");
    let mut policies = ImpactPolicyRuntime::new(ScriptCtx::new());
    policies.replace_global_events(vec![queued_despawn_impact_policy()]);
    let mut policy_fires = 0;

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut AiRuntime::deciding_every_tick(),
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &[],
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |registry| {
            policy_fires += 1;
            policies.evaluate_pending_in_registry(registry);
        },
    );

    assert_eq!(
        event_addresses(&result.events),
        vec![Cow::Borrowed(ENEMY_ATTACK_EVENT)]
    );
    assert_eq!(policy_fires, 1);
    assert_eq!(player_hp(&registry, target), 92.0);
    assert!(
        crate::scripting_systems::health::is_terminally_committed_to_removal(&registry, target)
    );
    assert_eq!(
        registry
            .get_component::<BrainComponent>(first)
            .expect("first actor keeps its brain")
            .activity_attack_count(0),
        Some(1),
    );
    let later_brain = registry
        .get_component::<BrainComponent>(later)
        .expect("rejected actor keeps its brain");
    assert_eq!(later_brain.activity_attack_count(0), Some(0));
    assert!(
        !later_brain
            .attack_cooldown_remaining_ms
            .contains_key("attack")
    );
}

// Regression: a queued despawn did not invalidate a later precomputed AI
// projectile outcome against the still-positive-health target.
#[test]
fn same_batch_projectile_fire_rejects_target_committed_to_despawn_by_earlier_policy() {
    let contact_graph = standing_attack_graph();
    let projectile_graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];
    let mut registry = EntityRegistry::new();
    let target = spawn_player(&mut registry, Vec3::X);
    let _first = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&contact_graph, "strike"),
        50.0,
    );
    let later = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&projectile_graph, "strike"),
        50.0,
    );
    registry
        .set_tags(target, vec!["sameBatchTerminalDespawn".to_string()])
        .expect("policy target remains live");
    let mut policies = ImpactPolicyRuntime::new(ScriptCtx::new());
    policies.replace_global_events(vec![queued_despawn_impact_policy()]);
    let mut policy_fires = 0;

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut AiRuntime::deciding_every_tick(),
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 1,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |registry| {
            policy_fires += 1;
            policies.evaluate_pending_in_registry(registry);
        },
    );

    assert_eq!(
        event_addresses(&result.events),
        vec![Cow::Borrowed(ENEMY_ATTACK_EVENT)]
    );
    assert_eq!(policy_fires, 1);
    assert_eq!(player_hp(&registry, target), 92.0);
    assert!(result.projectile_spawns.is_empty());
    assert!(projectile_ids(&registry).is_empty());
    let later_brain = registry
        .get_component::<BrainComponent>(later)
        .expect("rejected actor keeps its brain");
    assert_eq!(later_brain.activity_attack_count(0), Some(0));
    assert!(
        !later_brain
            .attack_cooldown_remaining_ms
            .contains_key("attack")
    );
}

fn immediate_recovery_impact_policy() -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: "same_batch_recovery".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some("sameBatchRecovery".to_string()),
        policy: vec![serde_json::json!({
            "primitive": "setHealth",
            "target": "@impact.target",
            "args": {
                "value": { "op": "const", "value": 25.0 },
            },
        })],
    }
}

// Regression: synchronous impact-policy recovery made a lethally hit actor
// look live again before its pre-lethal projectile outcome was applied.
#[test]
fn same_batch_recovered_actor_waits_for_fresh_ai_evaluation_before_firing() {
    let mut contact_graph = standing_attack_graph();
    contact_graph
        .attacks
        .get_mut("attack")
        .expect("standing graph declares its attack")
        .damage = Some(25.0);
    let projectile_graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];

    let mut registry = EntityRegistry::new();
    let first = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&contact_graph, "strike"),
        50.0,
    );
    let recovered = spawn_enemy(
        &mut registry,
        Vec3::X,
        authored_brain(&projectile_graph, "strike"),
        25.0,
    );
    registry
        .entity_state_mut(first)
        .expect("first actor remains live")
        .set(
            FACTION_STATE_FIELD,
            postretro_entities::PLAYER_FACTION_INDEX,
        );
    registry
        .set_tags(recovered, vec!["sameBatchRecovery".to_string()])
        .expect("recoverable actor remains live");
    set_enemy_yaw(&mut registry, recovered, -std::f32::consts::FRAC_PI_2);

    let mut policies = ImpactPolicyRuntime::new(ScriptCtx::new());
    policies.replace_global_events(vec![immediate_recovery_impact_policy()]);
    let mut runtime = AiRuntime::deciding_every_tick();
    let first_tick = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 1,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |registry| policies.evaluate_pending_in_registry(registry),
    );

    assert_eq!(
        event_addresses(&first_tick.events),
        vec![Cow::Borrowed(ENEMY_ATTACK_EVENT)]
    );
    assert!(first_tick.projectile_spawns.is_empty());
    assert!(projectile_ids(&registry).is_empty());
    let health = registry
        .get_component::<HealthComponent>(recovered)
        .expect("policy recovery keeps the actor live");
    assert_eq!(health.current, 25.0);
    assert!(
        !health.death_handled,
        "AI invalidation must not take ownership from the death sweep",
    );
    let recovered_brain = registry
        .get_component::<BrainComponent>(recovered)
        .expect("recovered actor keeps its brain");
    assert_eq!(recovered_brain.activity_attack_count(0), Some(0));
    assert!(
        !recovered_brain
            .attack_cooldown_remaining_ms
            .contains_key("attack"),
    );

    let mut tick = |registry: &mut EntityRegistry| {
        run_ai_tick_with_navigation_and_impact(
            registry,
            &mut runtime,
            0.016,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: Some(&CollisionWorld::new()),
                descriptors: &descriptors,
                descriptor_generation: 1,
                factions: &FactionRegistry::default(),
                faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |registry| policies.evaluate_pending_in_registry(registry),
        )
    };

    // Its first run back redraws the state it was revived in and fires nothing.
    let redraw_tick = tick(&mut registry);
    assert!(redraw_tick.events.is_empty());
    assert!(redraw_tick.projectile_spawns.is_empty());

    let next_tick = tick(&mut registry);

    assert_eq!(
        event_addresses(&next_tick.events),
        vec![Cow::Borrowed(ENEMY_ATTACK_EVENT)]
    );
    assert_eq!(next_tick.projectile_spawns.len(), 1);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(recovered)
            .expect("fresh evaluation commits recovered actor fire state")
            .activity_attack_count(0),
        Some(1),
    );
}

#[test]
fn impact_time_faction_write_reaches_all_brains_on_the_next_tick() {
    let mut graph = tuning();
    graph.envelope.transitions.insert(
        "*".to_string(),
        vec![
            edge(TEST_IDLE_STATE, target_lost()),
            edge(TEST_IDLE_STATE, target_is_not_hostile()),
        ],
    );
    graph.candidate_filter = None;

    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let player = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let first = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, TEST_ATTACK_STATE),
        50.0,
    );
    let second = spawn_enemy(
        &mut registry,
        Vec3::new(0.0, 0.0, 1.0),
        authored_brain(&graph, TEST_ATTACK_STATE),
        50.0,
    );
    set_enemy_yaw(&mut registry, second, 3.0 * std::f32::consts::FRAC_PI_4);

    // AI snapshots every outcome before it enters this apply-pass callback.
    // The first impact makes the player friendly, but both precomputed guards
    // still see the old hostile fact and complete the current attack tick.
    let events = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: None,
            descriptors: &[],
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |registry| {
            registry
                .entity_state_mut(player)
                .expect("player carries entity state")
                .set(FACTION_STATE_FIELD, ENEMY_DEFAULT_FACTION);
        },
    )
    .events
    .into_iter()
    .filter_map(|emission| emission.address)
    .collect::<Vec<_>>();
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT, ENEMY_ATTACK_EVENT]);
    assert_eq!(enemy_state_name(&registry, first), TEST_ATTACK_STATE);
    assert_eq!(enemy_state_name(&registry, second), TEST_ATTACK_STATE);

    // Next tick's compute pass reads the new faction uniformly. Retention is
    // still available long enough for the authored targetHostile interrupt to
    // stand both brains down; fresh-scan hostility never re-gates retention.
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&registry, first), TEST_IDLE_STATE);
    assert_eq!(enemy_state_name(&registry, second), TEST_IDLE_STATE);
}

// ---------------------------------------------------------------------------
// Acceptance: direct graph acquisition sets destination; its authored
// stand-down interrupt clears it (via path_state).
// ---------------------------------------------------------------------------

#[test]
fn distance_from_anchor_guard_tracks_spawn_anchor_without_a_selected_target() {
    let mut graph = tuning();
    let beyond_anchor = IrNode::Gt {
        a: Box::new(brain_input(BRAIN_DISTANCE_FROM_ANCHOR_INPUT)),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(3.0),
        }),
    };
    graph.envelope.transitions.insert(
        TEST_IDLE_STATE.to_string(),
        vec![edge(TEST_ALERT_STATE, beyond_anchor)],
    );
    graph.envelope.transitions.remove("*");
    graph.candidate_filter = None;

    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::new(10.0, 7.0, -4.0),
        brain_with(graph, TEST_IDLE_STATE),
        50.0,
    );

    // No player exists: the fact must still read zero at the spawn anchor.
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    assert_eq!(enemy_acquired_target(&reg, enemy), None);

    // An external transform move leaves the spawn anchor fixed. Y does not
    // contribute, so this is exactly four XZ units from the original anchor.
    let mut transform = *reg
        .get_component::<Transform>(enemy)
        .expect("enemy has a transform");
    transform.position = Vec3::new(14.0, 99.0, -4.0);
    reg.set_component(enemy, transform)
        .expect("enemy remains live");
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(enemy_acquired_target(&reg, enemy), None);
}

#[test]
fn direct_graph_acquisition_sets_destination_and_authored_stand_down_clears_it() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // A short authored aggro range (8) makes the stand-down come from the graph
    // interrupt, not from acquisition.
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(test_graph_with(18.0, 8.0), TEST_IDLE_STATE),
        50.0,
    );

    // Player crosses into detection range (5 units away): the tick must set the
    // agent destination to the player. Assert via the path_state read.
    let pawn = spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        Some(pawn),
        "detection persists the acquired target identity",
    );
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "detection must set a destination",
    );

    // The ordinary clear path owns an already-latched retaliation target too;
    // it must not survive an authored stand-down as stale engine state.
    let mut brain = reg.get_component::<BrainComponent>(enemy).unwrap().clone();
    brain.retaliation_acquired_target = Some(pawn);
    reg.set_component(enemy, brain).unwrap();

    // Player exceeds the graph's authored aggro range (10 > 8): the interrupt
    // must clear the destination.
    let mut t = *reg.get_component::<Transform>(pawn).unwrap();
    t.position = Vec3::new(10.0, 0.0, 0.0);
    reg.set_component(pawn, t).unwrap();
    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        None,
        "the authored stand-down clears the retained target identity",
    );
    assert_eq!(
        enemy_retaliation_acquired_target(&reg, enemy),
        None,
        "the authored stand-down also clears the engine retaliation latch",
    );
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "the authored stand-down must clear the destination",
    );
}

#[test]
fn direct_graph_candidate_filter_rejects_a_pawn_outside_its_authored_range() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(test_graph_with(18.0, 8.0), TEST_IDLE_STATE),
        50.0,
    );

    // This pawn is inside detection but outside the graph's candidate filter.
    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));

    for tick in 0..16 {
        run_ai_tick(&mut reg, &mut warned, 0.016);
        assert_eq!(
            enemy_state_name(&reg, enemy),
            TEST_IDLE_STATE,
            "tick {tick}: an ineligible candidate must not move the resting brain",
        );
        assert_eq!(
            enemy_acquired_target(&reg, enemy),
            None,
            "tick {tick}: the graph's candidate filter bounds fresh acquisition",
        );
        assert!(
            !agent_steering::path_state(&reg, enemy)
                .expect("agent present")
                .has_destination,
            "tick {tick}: an unacquired candidate must not request a destination",
        );
    }
}

// ---------------------------------------------------------------------------
// Acceptance: host-authoritative aggro gate holds an enemy in place.
// ---------------------------------------------------------------------------

#[test]
fn sealed_enemy_does_not_acquire_adjacent_player_or_write_transform() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let start = Transform {
        position: Vec3::ZERO,
        rotation: glam::Quat::from_rotation_y(0.7),
        ..Transform::default()
    };
    let mut brain = brain_with(tuning(), TEST_IDLE_STATE);
    brain.aggro_armed = false;
    let enemy = spawn_enemy(&mut reg, start.position, brain, 50.0);
    reg.set_component(enemy, start).unwrap();
    spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));

    // Detection does not currently require line of sight. Keeping the player
    // adjacent here proves the sealed gate also prevents the thin-wall case.
    run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    assert_eq!(enemy_acquired_target(&reg, enemy), None);
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "a sealed brain must not issue a chase destination",
    );
    assert_eq!(
        *reg.get_component::<Transform>(enemy).unwrap(),
        start,
        "the AI tick must preserve a sealed enemy's placement and facing",
    );
    assert_eq!(enemy_animation(&reg, enemy), "idle");
}

#[test]
fn opening_sealed_enemy_allows_pursuit_on_next_think_tick() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let mut brain = brain_with(tuning(), TEST_IDLE_STATE);
    brain.aggro_armed = false;
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    let pawn = spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);
    set_enemy_aggro_armed(&mut reg, enemy, true);
    run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(enemy_acquired_target(&reg, enemy), Some(pawn));
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "opening the gate should let the next normal think issue pursuit",
    );
}

#[test]
fn closing_mid_chase_clears_steering_and_holds_idempotently() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    run_ai_tick(&mut reg, &mut warned, 0.016);
    set_enemy_yaw(&mut reg, enemy, 0.9);
    set_agent_velocity(&mut reg, enemy, Vec3::X);
    let held_transform = *reg.get_component::<Transform>(enemy).unwrap();

    set_enemy_aggro_armed(&mut reg, enemy, false);
    run_ai_tick(&mut reg, &mut warned, 0.016);
    let first_closed_animation = reg.get_component::<MeshComponent>(enemy).unwrap().clone();

    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    assert_eq!(enemy_acquired_target(&reg, enemy), None);
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
    );
    assert_eq!(enemy_animation(&reg, enemy), "idle");
    assert_eq!(
        *reg.get_component::<Transform>(enemy).unwrap(),
        held_transform
    );

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(
        reg.get_component::<MeshComponent>(enemy).unwrap(),
        &first_closed_animation,
        "a repeatedly closed gate must not keep re-writing Idle animation state",
    );
    assert_eq!(
        *reg.get_component::<Transform>(enemy).unwrap(),
        held_transform
    );
}

#[test]
fn gated_zero_hp_enemy_remains_present_and_idle() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let mut brain = brain_with(tuning(), TEST_IDLE_STATE);
    brain.aggro_armed = false;
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 0.0);
    spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));

    for _ in 0..3 {
        run_ai_tick(&mut reg, &mut warned, 1.0);
    }

    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    assert_eq!(enemy_acquired_target(&reg, enemy), None);
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
    );
    assert!(reg.exists(enemy), "zero HP must not despawn a gated brain");
}

#[test]
fn retained_target_is_consumed_for_chase_when_other_pawn_is_only_slightly_nearer() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let retained = spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    spawn_player(&mut reg, Vec3::new(9.5, 0.0, 0.0));
    let mut brain = brain_with(tuning(), TEST_ALERT_STATE);
    brain.acquired_target = Some(retained);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);

    run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        Some(retained),
        "the retained target identity stays persisted while engaged",
    );
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    let path = agent_steering::path_state(&reg, enemy).expect("agent present");
    assert!(path.has_destination, "engaged target sets steering");
    assert!(
        (path.distance_to_destination - 10.0).abs() < EPS,
        "steering should consume the retained pawn position, not the slightly \
         nearer candidate (distance was {})",
        path.distance_to_destination,
    );
}

#[test]
fn between_decides_a_retained_target_does_not_switch_to_a_meaningfully_closer_pawn() {
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::new();

    let retained = spawn_player(&mut reg, Vec3::new(35.0, 0.0, 0.0));
    let mut brain = brain_with(test_graph_with(18.0, 60.0), TEST_ALERT_STATE);
    brain.acquired_target = Some(retained);
    brain.schedule_identity = Some(identity_deciding_on(1));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_acquired_target(&reg, enemy), Some(retained));

    // A closer pawn arrives between decides: the engaged enemy keeps its
    // retained target until its next decide re-ranks.
    let closer = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    for tick in 2..5 {
        run_ai_tick(&mut reg, &mut runtime, 0.016);
        assert_eq!(
            enemy_acquired_target(&reg, enemy),
            Some(retained),
            "tick {tick}: between decides the retained target holds",
        );
        let path = agent_steering::path_state(&reg, enemy).expect("agent present");
        assert!(
            path.has_destination,
            "retained target keeps steering active"
        );
        assert!(
            (path.distance_to_destination - 35.0).abs() < EPS,
            "tick {tick}: steering keeps chasing the retained pawn"
        );
    }
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        Some(closer),
        "the next decide switches to the meaningfully closer pawn",
    );
}

#[test]
fn idle_brain_ignores_stale_retained_target_when_acquiring() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let stale_far = spawn_player(&mut reg, Vec3::new(25.0, 0.0, 0.0));
    let near = spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let mut brain = brain_with(tuning(), TEST_IDLE_STATE);
    brain.acquired_target = Some(stale_far);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);

    run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        Some(near),
        "idle acquisition should rank fresh targets instead of honoring stale retained state",
    );
}

#[test]
fn retained_target_beyond_the_authored_range_stands_down_instead_of_switching() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let retained = spawn_player(&mut reg, Vec3::new(20.0, 0.0, 0.0));
    let replacement = spawn_player(&mut reg, Vec3::new(35.0, 0.0, 0.0));
    let mut brain = brain_with(test_graph_with(40.0, 10.0), TEST_ALERT_STATE);
    brain.acquired_target = Some(retained);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    agent_steering::set_destination(&mut reg, enemy, Vec3::new(20.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        TEST_IDLE_STATE,
        "the graph's stand-down interrupt should drop aggro when no replacement is eligible"
    );
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        None,
        "an out-of-range replacement must not be persisted as the new target"
    );
    assert_ne!(enemy_acquired_target(&reg, enemy), Some(replacement));
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "dropping aggro clears stale steering"
    );
}

#[test]
fn retained_target_beyond_the_authored_range_clears_stale_destination_on_the_first_tick() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let retained = spawn_player(&mut reg, Vec3::new(35.0, 0.0, 0.0));
    let mut brain = brain_with(test_graph_with(40.0, 10.0), TEST_ALERT_STATE);
    brain.acquired_target = Some(retained);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    agent_steering::set_destination(&mut reg, enemy, Vec3::new(-20.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        TEST_IDLE_STATE,
        "the graph interrupt should stand down immediately, not wait for target acquisition"
    );
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        None,
        "the graph interrupt clears the retained target identity immediately"
    );
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "the graph interrupt must clear stale steering destinations on the first tick"
    );
}

// ---------------------------------------------------------------------------
// Acceptance: damage exactly once per cooldown via the chokepoint
// ---------------------------------------------------------------------------

#[test]
fn attack_applies_configured_damage_once_per_entry_and_respects_cooldown() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player inside attack range (1 unit). Enemy idle → detection puts it in
    // attack this tick (already in attack range), cooldown ready → one hit.
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    // dt = 0.1s = 100ms; cooldown is 1000ms → ~10 ticks between hits.
    let dt = 0.1;

    // Tick 1: attacks once (8 damage), arms cooldown to 1000ms.
    let events = run_ai_tick(&mut reg, &mut warned, dt);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(player_hp(&reg, pawn), 92.0, "one hit lands");
    assert!(
        projectile_ids(&reg).is_empty(),
        "a legacy inline contact attack remains direct damage and does not spawn a projectile"
    );
    {
        let health = reg.get_component::<HealthComponent>(pawn).unwrap();
        let entries = health.contributor_ledger.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source_id, "enemy.attack");
        assert_eq!(entries[0].accumulated_damage, 8.0);
        assert_eq!(entries[0].hit_count, 1);
        assert_eq!(entries[0].last_hit_damage, 8.0);
        assert_eq!(entries[0].last_attacker, Some(enemy));
        assert_eq!(entries[0].last_weapon, None);
        assert_eq!(entries[0].last_hit_zone, None);
    }

    // Next ticks: still in attack range but cooldown not elapsed → no further
    // damage. Each tick subtracts 100ms first; from the armed 1000ms it takes 10
    // subtractions to reach 0. Ticks 2..=10 (9 ticks) leave remaining 900..100.
    for _ in 0..9 {
        let events = run_ai_tick(&mut reg, &mut warned, dt);
        assert!(events.is_empty(), "no attack during cooldown");
    }
    assert_eq!(player_hp(&reg, pawn), 92.0, "no damage during cooldown");

    // Tick 11: the cooldown is ready, but this is still the same activity
    // entry. A long-lived attack activity never retries its edge fire.
    let events = run_ai_tick(&mut reg, &mut warned, dt);
    assert!(
        events.is_empty(),
        "the ready cooldown does not re-fire without re-entry"
    );
    assert_eq!(
        player_hp(&reg, pawn),
        92.0,
        "the entry hit remains the only hit"
    );
    {
        let health = reg.get_component::<HealthComponent>(pawn).unwrap();
        let entries = health.contributor_ledger.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source_id, "enemy.attack");
        assert_eq!(entries[0].accumulated_damage, 8.0);
        assert_eq!(entries[0].hit_count, 1);
        assert_eq!(entries[0].last_hit_damage, 8.0);
        assert_eq!(entries[0].last_attacker, Some(enemy));
    }
}

#[test]
fn enemy_attack_fire_gate_requires_clear_static_eye_to_aim_los() {
    let mut clear_registry = EntityRegistry::new();
    let mut clear_runtime = AiRuntime::deciding_every_tick();
    let clear_pawn = spawn_player(&mut clear_registry, Vec3::new(1.0, 0.0, 0.0));
    let clear_enemy = spawn_enemy(
        &mut clear_registry,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    set_enemy_hitbox(
        &mut clear_registry,
        clear_enemy,
        Hitbox {
            half_extents: Vec3::new(0.4, 1.0, 0.4),
            offset: Vec3::ZERO,
        },
    );

    let clear_events = run_ai_tick_with_navigation(
        &mut clear_registry,
        &mut clear_runtime,
        0.016,
        None,
        Some(&CollisionWorld::new()),
    );
    assert_eq!(clear_events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(player_hp(&clear_registry, clear_pawn), 92.0);

    let mut blocked_registry = EntityRegistry::new();
    let mut blocked_runtime = AiRuntime::deciding_every_tick();
    let blocked_pawn = spawn_player(&mut blocked_registry, Vec3::new(1.0, 0.0, 0.0));
    let blocked_enemy = spawn_enemy(
        &mut blocked_registry,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    set_enemy_hitbox(
        &mut blocked_registry,
        blocked_enemy,
        Hitbox {
            half_extents: Vec3::new(0.4, 1.0, 0.4),
            offset: Vec3::ZERO,
        },
    );
    let wall = wall_world(0.5, -1.0, 2.0);

    let blocked_events = run_ai_tick_with_navigation(
        &mut blocked_registry,
        &mut blocked_runtime,
        0.016,
        None,
        Some(&wall),
    );
    assert!(
        blocked_events.is_empty(),
        "a persistent static-world occluder suppresses both damage and enemyAttack"
    );
    assert_eq!(player_hp(&blocked_registry, blocked_pawn), 100.0);
}

#[test]
fn enemy_eye_height_clears_low_cover_but_full_cover_blocks_fire() {
    let make_fixture = || {
        let mut registry = EntityRegistry::new();
        let pawn = spawn_player(&mut registry, Vec3::new(2.0, 0.0, 0.0));
        let enemy = spawn_enemy(
            &mut registry,
            Vec3::ZERO,
            brain_with(tuning(), TEST_IDLE_STATE),
            50.0,
        );
        set_enemy_hitbox(
            &mut registry,
            enemy,
            Hitbox {
                half_extents: Vec3::new(0.4, 1.5, 0.4),
                offset: Vec3::ZERO,
            },
        );
        (registry, pawn)
    };

    let (mut low_cover_registry, low_cover_pawn) = make_fixture();
    let mut low_cover_runtime = AiRuntime::deciding_every_tick();
    // The enemy eye (1.5) to the pawn eye (0.5) crosses x=1 at y=1.0,
    // clearing this 0.9-high wall. A ground-point target ray would cross at
    // y=0.75 and fail instead, so this pins the target-eye endpoint too.
    let low_cover = wall_world(1.0, -1.0, 0.9);
    let events = run_ai_tick_with_navigation(
        &mut low_cover_registry,
        &mut low_cover_runtime,
        0.016,
        None,
        Some(&low_cover),
    );
    assert_eq!(
        events,
        vec![ENEMY_ATTACK_EVENT],
        "the eye-to-pawn-eye segment passes over low cover"
    );
    assert_eq!(player_hp(&low_cover_registry, low_cover_pawn), 92.0);

    let (mut full_cover_registry, full_cover_pawn) = make_fixture();
    let mut full_cover_runtime = AiRuntime::deciding_every_tick();
    let full_cover = wall_world(1.0, -1.0, 1.25);
    let events = run_ai_tick_with_navigation(
        &mut full_cover_registry,
        &mut full_cover_runtime,
        0.016,
        None,
        Some(&full_cover),
    );
    assert!(
        events.is_empty(),
        "cover that reaches the eye ray blocks fire"
    );
    assert_eq!(player_hp(&full_cover_registry, full_cover_pawn), 100.0);
}

#[test]
fn npc_eye_prefers_hitbox_top_and_uses_nav_height_as_its_fallback() {
    let mut registry = EntityRegistry::new();
    let position = Vec3::new(3.0, 4.0, 5.0);
    let enemy = spawn_enemy(
        &mut registry,
        position,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    let nav_graph = reachability_nav_graph(Vec::new());

    assert_eq!(
        npc_eye(&registry, enemy, position, nav_graph.agent_params().height),
        position + Vec3::Y * (EYE_FACTOR * nav_graph.agent_params().height - 0.9),
        "an enemy without an authored hitbox uses the canonical nav-agent height, from its feet"
    );

    set_enemy_hitbox(
        &mut registry,
        enemy,
        Hitbox {
            half_extents: Vec3::new(0.4, 1.25, 0.4),
            offset: Vec3::new(0.1, 0.2, 0.3),
        },
    );
    assert_eq!(
        npc_eye(&registry, enemy, position, nav_graph.agent_params().height),
        position + Vec3::new(0.1, 1.45, 0.3),
        "an authored hitbox supplies the exact top-center LOS origin"
    );
}

#[test]
fn melee_contact_eye_to_aim_segment_stays_clear_above_the_floor() {
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    set_enemy_hitbox(
        &mut registry,
        enemy,
        Hitbox {
            half_extents: Vec3::new(0.4, 1.0, 0.4),
            offset: Vec3::ZERO,
        },
    );
    let floor = floor_world(0.0);

    let events =
        run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&floor));
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(player_hp(&registry, pawn), 92.0);
}

#[test]
fn attacks_fired_in_activity_rotates_on_the_tick_after_a_successful_entry_fire() {
    let graph = test_behavior_graph!({
        initial: "attack".to_string(),
        activities: BTreeMap::from([
            (
                "attack".to_string(),
                authored_state(
                    "attack",
                    MotionVerb::Hold,
                    Some(ActionVerb::attack("attack")),
                ),
            ),
            (
                "rest".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
        ]),
        transitions: BTreeMap::from([(
            "attack".to_string(),
            vec![edge(
                "rest",
                IrNode::Ge {
                    a: Box::new(brain_input(BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT)),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(1.0),
                    }),
                },
            )],
        )]),
        candidate_filter: Some(candidate_is_alive_within(TEST_AGGRO_RANGE)),
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(TEST_ATTACK_DAMAGE),
                max_range: Some(TEST_ATTACK_RANGE),
                cooldown_ms: Some(TEST_ATTACK_COOLDOWN_MS),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: Some(TEST_ATTACK_RANGE),
        move_speed: TEST_MOVE_SPEED,
    });
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );

    let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    let brain = registry.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(brain.state_name(), Some("attack"));
    assert_eq!(
        brain.activity_attack_count(0),
        Some(1),
        "the successful entry fire advances the counter after guard refresh"
    );

    let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert!(
        events.is_empty(),
        "the second tick rotates instead of re-firing"
    );
    let brain = registry.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(
        brain.state_name(),
        Some("rest"),
        "the counter is visible to the transition planner only on the following tick"
    );
    assert_eq!(
        brain.activity_attack_count(0),
        Some(0),
        "the entry into rest resets its activity-local counter"
    );
}

#[test]
fn attack_does_not_damage_remote_health_when_marked_local_pawn_lacks_health() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let remote = spawn_player(&mut reg, Vec3::new(100.0, 0.0, 0.0));
    let local = spawn_player_without_health(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    reg.mark_local_player_pawn(local).unwrap();
    spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ATTACK_STATE),
        50.0,
    );

    let events = run_ai_tick(&mut reg, &mut warned, 1.0 / 60.0);

    assert!(
        events.is_empty(),
        "enemy should target the nearest pawn's position but not attack a different pawn's health"
    );
    assert_eq!(
        player_hp(&reg, remote),
        100.0,
        "remote pawn health must not be used as fallback damage target"
    );
}

#[test]
fn attack_damages_selected_remote_target_not_marked_local_pawn() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let local = spawn_player(&mut reg, Vec3::new(100.0, 0.0, 0.0));
    let remote = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    reg.mark_local_player_pawn(local).unwrap();
    spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    let events = run_ai_tick(&mut reg, &mut warned, 0.1);

    assert_eq!(
        events,
        vec![ENEMY_ATTACK_EVENT],
        "the selected remote pawn is alive and in attack range"
    );
    assert_eq!(
        player_hp(&reg, remote),
        92.0,
        "damage lands on the selected remote pawn"
    );
    assert_eq!(
        player_hp(&reg, local),
        100.0,
        "marked/local pawn health must not receive another pawn's attack"
    );
}

#[test]
fn selected_dead_target_suppresses_attack_even_when_other_pawn_is_alive() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let selected_dead = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    set_hp(&mut reg, selected_dead, 0.0);
    let other_alive = spawn_player(&mut reg, Vec3::new(1.5, 0.0, 0.0));
    spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    let events = run_ai_tick(&mut reg, &mut warned, 0.1);

    assert!(
        events.is_empty(),
        "attack/event generation is gated by the selected target's live Health"
    );
    assert_eq!(
        player_hp(&reg, selected_dead),
        0.0,
        "dead selected target remains at zero HP"
    );
    assert_eq!(
        player_hp(&reg, other_alive),
        100.0,
        "another live pawn must not be damaged for the selected dead target"
    );
}

#[test]
fn no_damage_when_player_below_attack_range() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player at 10 units: inside detection, outside attack range → no damage.
    let pawn = spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    let events = run_ai_tick(&mut reg, &mut warned, 0.1);
    assert!(events.is_empty(), "no attack event out of range");
    assert_eq!(player_hp(&reg, pawn), 100.0, "no damage out of range");
}

#[test]
fn no_attack_or_event_when_player_already_dead() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player inside attack range but already dead (HP 0, still present — the
    // respawn flow is owned elsewhere). The enemy must not keep swinging at it
    // or spamming the attack event.
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    reg.set_component(
        pawn,
        HealthComponent {
            max: 100.0,
            current: 0.0,
            hitbox: None,
            death_handled: false,
            pending_kill_credit: None,
            zone_multipliers: std::collections::HashMap::new(),
            contributor_ledger: Default::default(),
        },
    )
    .unwrap();
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    for _ in 0..5 {
        let events = run_ai_tick(&mut reg, &mut warned, 0.1);
        assert!(events.is_empty(), "no attack event against a dead player");
        assert_eq!(player_hp(&reg, pawn), 0.0, "a dead player takes no damage");
        assert_eq!(
            enemy_acquired_target(&reg, enemy),
            Some(pawn),
            "selection remains aliveness-free; only the attack gate rejects the pawn"
        );
    }
}

// ---------------------------------------------------------------------------
// Acceptance: each direct graph state selects its declared animation name
// ---------------------------------------------------------------------------

#[test]
fn each_direct_graph_state_switches_to_its_declared_animation() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    set_agent_velocity(&mut reg, enemy, Vec3::new(1.0, 0.0, 0.0));
    let pawn = spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));

    // idle starts as the mesh default; entering alert selects "locomotion".
    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(enemy_animation(&reg, enemy), "locomotion");

    // Move the player into attack range → attack selects "attack".
    let mut t = *reg.get_component::<Transform>(pawn).unwrap();
    t.position = Vec3::new(1.0, 0.0, 0.0);
    reg.set_component(pawn, t).unwrap();
    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ATTACK_STATE);
    assert_eq!(enemy_animation(&reg, enemy), "attack");

    // Player exceeds the graph's authored aggro range. The ordered interrupt
    // stands attack down directly to idle instead of spending an intermediate
    // alert tick chasing a stale destination.
    let mut t = *reg.get_component::<Transform>(pawn).unwrap();
    t.position = Vec3::new(30.0, 0.0, 0.0);
    reg.set_component(pawn, t).unwrap();
    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    assert_eq!(enemy_animation(&reg, enemy), "idle");
}

#[test]
fn unmapped_animation_warns_once_and_keeps_prior_state() {
    // The direct graph maps alert→"locomotion" but the mesh does NOT declare
    // it: the switch fails, the prior animation is kept, and the warn latch
    // records the name exactly once.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let mut graph = tuning();
    graph
        .envelope
        .activities
        .get_mut(TEST_ALERT_STATE)
        .unwrap()
        .animation = Some("missing_clip".into());
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(graph, TEST_IDLE_STATE),
        50.0,
    );
    set_agent_velocity(&mut reg, enemy, Vec3::new(1.0, 0.0, 0.0));
    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(
        enemy_state_name(&reg, enemy),
        TEST_ALERT_STATE,
        "direct graph state still advances"
    );
    assert_eq!(
        enemy_animation(&reg, enemy),
        "idle",
        "failed switch keeps the prior animation",
    );
    assert!(
        warned.warned.contains("anim:missing_clip"),
        "warn latch records the namespaced animation name",
    );
    assert_eq!(warned.warned.len(), 1, "exactly one distinct name warned");
}

#[test]
fn stationary_alert_selects_idle_animation_and_latches_stopped() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let mut brain = brain_with(tuning(), TEST_ALERT_STATE);
    brain.locomotion_moving = true;
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    set_enemy_animation(&mut reg, enemy, "locomotion");
    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);

    run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(
        enemy_animation(&reg, enemy),
        "idle",
        "stationary Alert uses the idle animation",
    );
    assert!(
        !enemy_locomotion_moving(&reg, enemy),
        "the stopped latch is persisted after the animation block",
    );
}

#[test]
fn alert_locomotion_stop_and_resume_switch_once_per_intent_change() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let mut brain = brain_with(tuning(), TEST_ALERT_STATE);
    brain.locomotion_moving = true;
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    set_enemy_animation(&mut reg, enemy, "locomotion");

    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);
    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_animation(&reg, enemy), "idle");
    assert!(!enemy_locomotion_moving(&reg, enemy));
    let stopped_entered_at = enemy_anim_entered_at(&reg, enemy);

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_animation(&reg, enemy), "idle");
    assert!(!enemy_locomotion_moving(&reg, enemy));
    assert_eq!(
        enemy_anim_entered_at(&reg, enemy),
        stopped_entered_at,
        "unchanged stopped intent does not re-stamp the idle switch",
    );

    set_agent_velocity(&mut reg, enemy, Vec3::new(1.0, 0.0, 0.0));
    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_animation(&reg, enemy), "locomotion");
    assert!(enemy_locomotion_moving(&reg, enemy));
    let moving_entered_at = enemy_anim_entered_at(&reg, enemy);

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_animation(&reg, enemy), "locomotion");
    assert!(enemy_locomotion_moving(&reg, enemy));
    assert_eq!(
        enemy_anim_entered_at(&reg, enemy),
        moving_entered_at,
        "unchanged moving intent does not re-stamp the walk switch",
    );
}

#[test]
fn unresolved_locomotion_switch_still_persists_latch() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let mut graph = tuning();
    graph
        .envelope
        .activities
        .get_mut(TEST_ALERT_STATE)
        .unwrap()
        .animation = Some("missing_clip".into());
    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(graph, TEST_ALERT_STATE),
        50.0,
    );
    set_agent_velocity(&mut reg, enemy, Vec3::new(1.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(
        enemy_animation(&reg, enemy),
        "idle",
        "unresolved walk switch keeps the prior animation",
    );
    assert!(
        enemy_locomotion_moving(&reg, enemy),
        "moving latch persists even when the switch is unresolved",
    );
    assert!(warned.warned.contains("anim:missing_clip"));

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert!(
        enemy_locomotion_moving(&reg, enemy),
        "unchanged moving intent remains latched on the following tick",
    );
    assert_eq!(
        warned.warned.len(),
        1,
        "unchanged unresolved locomotion does not add further warnings",
    );
}

// ---------------------------------------------------------------------------
// Acceptance: decide-tick gating does not suppress attacks
// ---------------------------------------------------------------------------

#[test]
fn enemy_in_detection_range_acquires_on_the_first_decide_tick() {
    // With every tick a decide, detection is evaluated on the very first tick
    // after the player appears.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    // 5 units: inside detection.
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(
        enemy_state_name(&reg, enemy),
        TEST_ALERT_STATE,
        "enemy acquires on the first tick",
    );
}

#[test]
fn between_decides_detection_waits_but_attack_still_fires() {
    // An enemy acquires only on its decide ticks. The attack-in-range and
    // cooldown check still runs every tick, between decides too.

    // 1) A player stepping into detection between decides is acquired on the
    // next decide, not before.
    {
        let mut reg = EntityRegistry::new();
        let mut runtime = AiRuntime::noticing_on_sight();
        let mut brain = brain_with(test_graph_with(40.0, 41.0), TEST_IDLE_STATE);
        brain.schedule_identity = Some(identity_deciding_on(1));
        let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
        let player = spawn_player(&mut reg, Vec3::new(80.0, 0.0, 0.0));
        run_ai_tick(&mut reg, &mut runtime, 0.016);
        assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);

        set_enemy_position(&mut reg, player, Vec3::new(35.0, 0.0, 0.0));
        for tick in 2..5 {
            run_ai_tick(&mut reg, &mut runtime, 0.016);
            assert_eq!(
                enemy_state_name(&reg, enemy),
                TEST_IDLE_STATE,
                "tick {tick}: no acquisition between decides",
            );
        }
        run_ai_tick(&mut reg, &mut runtime, 0.016);
        assert_eq!(
            enemy_state_name(&reg, enemy),
            TEST_ALERT_STATE,
            "the next decide acquires",
        );
    }

    // 2) Zero HP does not force a direct graph into a death state, even on a
    // decide tick. Seed the already-engaged remote pawn so the graph is
    // exercising its retained-target path rather than standing down because no
    // target was acquired.
    {
        let mut reg = EntityRegistry::new();
        let mut warned = AiRuntime::deciding_every_tick();
        let pawn = spawn_player(&mut reg, Vec3::new(35.0, 0.0, 0.0));
        let mut brain = brain_with(test_graph_with(40.0, 41.0), TEST_ALERT_STATE);
        brain.acquired_target = Some(pawn);
        let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 0.0);
        run_ai_tick(&mut reg, &mut warned, 0.016);
        assert_eq!(
            enemy_state_name(&reg, enemy),
            TEST_ALERT_STATE,
            "zero HP leaves the brain's normal FSM state untouched",
        );
    }

    // 3) An ATTACK still fires: an enemy ALREADY in attack state with the player
    // within attack range damages it on the first tick (attack-range + cooldown
    // are evaluated every tick, not only on acquisition).
    {
        let mut reg = EntityRegistry::new();
        let mut warned = AiRuntime::deciding_every_tick();
        let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
        // Enemy in Attack already, cooldown ready, player in attack range.
        let brain = brain_with(tuning(), TEST_ATTACK_STATE);
        spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);

        let events = run_ai_tick(&mut reg, &mut warned, 0.1);
        assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
        assert_eq!(player_hp(&reg, pawn), 92.0, "in-range attack fires");
    }
}

#[test]
fn no_player_pawn_leaves_enemy_idle_and_clears_steering() {
    // With no player pawn, the tick still runs: the enemy resolves to idle and
    // any stale destination is cleared.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );
    // Pre-seed a destination so we can observe it being cleared.
    agent_steering::set_destination(&mut reg, enemy, Vec3::new(5.0, 0.0, 0.0));

    let events = run_ai_tick(&mut reg, &mut warned, 0.016);
    assert!(events.is_empty());
    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        None,
        "no target clears any retained target identity",
    );
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "no pawn clears any stale destination",
    );
}

// ---------------------------------------------------------------------------
// Acceptance: zero HP quiesces a brain while preserving its nonterminal,
// explicitly recoverable lifecycle.
// ---------------------------------------------------------------------------

#[test]
fn zero_hp_brain_is_quiescent_without_despawn() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );
    set_hp(&mut reg, enemy, 0.0);

    let events = run_ai_tick(&mut reg, &mut warned, 0.016);

    assert!(reg.exists(enemy), "zero HP alone must not remove the brain");
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert!(events.is_empty(), "a depleted brain must not emit outcomes");
    assert_eq!(player_hp(&reg, pawn), 100.0);
}

#[test]
fn queued_despawn_quiesces_brain_without_overwriting_animation() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );
    agent_steering::set_destination(&mut reg, enemy, Vec3::new(5.0, 0.0, 0.0));
    crate::impact_effects::play_animation(&mut reg, enemy, "death");
    crate::impact_effects::despawn(&mut reg, enemy, Some(500.0));

    let events = run_ai_tick(&mut reg, &mut warned, 0.016);

    assert!(events.is_empty(), "a queued despawn must stop attacks");
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(
        enemy_animation(&reg, enemy),
        "death",
        "AI must not overwrite the modder-owned death presentation",
    );
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "a queued despawn must hold steering",
    );
}

#[test]
fn queued_positive_health_recovery_quiesces_zero_hp_brain() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ATTACK_STATE),
        50.0,
    );
    set_hp(&mut reg, enemy, 0.0);
    crate::impact_effects::play_animation(&mut reg, enemy, "death");
    crate::impact_effects::set_health(&mut reg, enemy, 25.0, Some(500.0));

    let events = run_ai_tick(&mut reg, &mut warned, 0.016);

    assert!(events.is_empty(), "a downed enemy must not attack");
    assert_eq!(player_hp(&reg, pawn), 100.0);
    assert_eq!(
        enemy_animation(&reg, enemy),
        "death",
        "AI must not overwrite the downed enemy's death presentation",
    );
    assert!(
        reg.get_component::<postretro_entities::DeferredEffectComponent>(enemy)
            .unwrap()
            .pending
            .iter()
            .all(|effect| effect.kind != postretro_entities::DeferredEffectKind::Despawn),
        "the downed recovery carries no terminal despawn",
    );
}

#[test]
fn queued_health_change_does_not_quiesce_live_brain() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ATTACK_STATE),
        50.0,
    );
    crate::impact_effects::set_health(&mut reg, enemy, 25.0, Some(500.0));

    let events = run_ai_tick(&mut reg, &mut warned, 0.016);

    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(player_hp(&reg, pawn), 92.0);
}

#[test]
fn elapsed_health_recovery_reactivates_downed_brain() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ATTACK_STATE),
        50.0,
    );
    set_hp(&mut reg, enemy, 0.0);
    crate::impact_effects::play_animation(&mut reg, enemy, "death");
    crate::impact_effects::set_health(&mut reg, enemy, 25.0, Some(10.0));

    assert!(
        run_ai_tick(&mut reg, &mut warned, 0.016).is_empty(),
        "the recovery delay keeps the zero-HP brain downed",
    );
    crate::impact_effects::tick_deferred_effects(&mut reg, 0.010);
    assert_eq!(
        enemy_animation(&reg, enemy),
        "idle",
        "recovery must immediately leave the death pose before AI movement resumes",
    );

    let events = run_ai_tick(&mut reg, &mut warned, 0.016);
    assert!(events.is_empty(), "the first run back only redraws");
    assert_eq!(
        enemy_animation(&reg, enemy),
        "attack",
        "the resumed Attack brain must replace the recovery idle pose",
    );
    let events = run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(player_hp(&reg, pawn), 92.0);
}

#[test]
fn elapsed_health_recovery_reselects_moving_alert_animation() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let mut brain = brain_with(tuning(), TEST_ALERT_STATE);
    brain.locomotion_moving = true;
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    set_agent_velocity(&mut reg, enemy, Vec3::new(1.0, 0.0, 0.0));
    set_hp(&mut reg, enemy, 0.0);
    crate::impact_effects::play_animation(&mut reg, enemy, "death");
    crate::impact_effects::set_health(&mut reg, enemy, 25.0, Some(10.0));

    crate::impact_effects::tick_deferred_effects(&mut reg, 0.010);
    assert_eq!(enemy_animation(&reg, enemy), "idle");

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    assert_eq!(
        enemy_animation(&reg, enemy),
        "locomotion",
        "the resumed moving Alert brain must replace the recovery idle pose",
    );
}

// ---------------------------------------------------------------------------
// Regression: the integrated no-navigation fallback loop (run_ai_tick +
// agent_steering::tick without combat-position selector inputs) must not freeze
// chasers beyond the replan budget, and a stationary target must not force a
// replan per tick.
//
// Bug: `set_destination` wiped the path on every call. The FSM re-issues the
// raw target position every fallback chase tick, so with more than
// REPLAN_BUDGET_PER_TICK chasers, the overflow chasers ended each tick with an
// empty path → goal_velocity ZERO → permanent freeze. Fix: `set_destination`
// only records the target; the path is (re)built solely inside `tick`'s
// budget-gated replan block, so a budget-deferred agent keeps its
// stale-but-valid path and keeps moving.
// ---------------------------------------------------------------------------

const STEER_DT: f32 = 1.0 / 60.0;
const STEER_GRAVITY: f32 = -20.0;

/// Open flat floor `[0,40] x [0,40]` at y=0, covered by a single navmesh region
/// so any in-bounds destination is routable. One description drives both the
/// collision trimesh and the navmesh, matching the agent_steering fixture
/// precedent (geometry and navmesh agree).
struct OpenFloor {
    extent: f32,
}

impl OpenFloor {
    fn new() -> Self {
        OpenFloor { extent: 40.0 }
    }

    /// The widest floor the navmesh grid holds, 64 m a side: room for a
    /// 50 m leap.
    fn wide() -> Self {
        OpenFloor { extent: 64.0 }
    }

    /// Collision world: the single floor quad (two triangles), so agents are
    /// grounded and slide freely across it.
    fn collision_world(&self) -> CollisionWorld {
        let points = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(self.extent, 0.0, 0.0),
            Vec3::new(self.extent, 0.0, self.extent),
            Vec3::new(0.0, 0.0, self.extent),
        ];
        let tris = vec![[0u32, 1, 2], [0, 2, 3]];
        CollisionWorld::from_triangles_for_test(points, tris)
    }

    /// Single navmesh region covering the whole floor. Unit cells, origin at
    /// world zero, so cell coords equal world coords.
    fn navmesh(&self) -> NavMeshSection {
        NavMeshSection {
            version: NAVMESH_VERSION,
            origin: [0.0, 0.0, 0.0],
            cell_size: 1.0,
            dim_x: 64,
            dim_z: 64,
            agent_radius: 0.35,
            agent_height: 1.8,
            step_height: 0.4,
            max_slope_deg: 45.0,
            regions: vec![NavRegion {
                x0: 0,
                z0: 0,
                x1: self.extent as u32,
                z1: self.extent as u32,
                floor_y_min: 0.0,
                floor_y_max: 0.25,
                slope_deg: 0.0,
            }],
            portals: vec![],
            gates: Vec::new(),
            links: Vec::new(),
        }
    }

    fn nav_graph(&self) -> NavGraph {
        NavGraph::from_section(&self.navmesh())
    }
}

/// A low-walled interior corral. The player can clear the walls with the test
/// pawn's jump, but the baked agent navigation deliberately has no portal from
/// the exterior into the interior.
struct JumpableCorral;

impl JumpableCorral {
    const EXTENT: f32 = 12.0;
    const INTERIOR_MIN: f32 = 4.0;
    const INTERIOR_MAX: f32 = 8.0;
    const WALL_HEIGHT: f32 = 0.6;

    fn collision_world() -> CollisionWorld {
        let mut points = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(Self::EXTENT, 0.0, 0.0),
            Vec3::new(Self::EXTENT, 0.0, Self::EXTENT),
            Vec3::new(0.0, 0.0, Self::EXTENT),
        ];
        let mut tris = vec![[0u32, 1, 2], [0, 2, 3]];
        let mut push_wall = |x0: f32, z0: f32, x1: f32, z1: f32| {
            let base = points.len() as u32;
            points.push(Vec3::new(x0, 0.0, z0));
            points.push(Vec3::new(x1, 0.0, z1));
            points.push(Vec3::new(x1, Self::WALL_HEIGHT, z1));
            points.push(Vec3::new(x0, Self::WALL_HEIGHT, z0));
            tris.push([base, base + 1, base + 2]);
            tris.push([base, base + 2, base + 3]);
            tris.push([base, base + 2, base + 1]);
            tris.push([base, base + 3, base + 2]);
        };
        push_wall(
            Self::INTERIOR_MIN,
            Self::INTERIOR_MIN,
            Self::INTERIOR_MAX,
            Self::INTERIOR_MIN,
        );
        push_wall(
            Self::INTERIOR_MAX,
            Self::INTERIOR_MIN,
            Self::INTERIOR_MAX,
            Self::INTERIOR_MAX,
        );
        push_wall(
            Self::INTERIOR_MAX,
            Self::INTERIOR_MAX,
            Self::INTERIOR_MIN,
            Self::INTERIOR_MAX,
        );
        push_wall(
            Self::INTERIOR_MIN,
            Self::INTERIOR_MAX,
            Self::INTERIOR_MIN,
            Self::INTERIOR_MIN,
        );
        CollisionWorld::from_triangles_for_test(points, tris)
    }

    fn nav_graph() -> NavGraph {
        NavGraph::from_section(&NavMeshSection {
            version: NAVMESH_VERSION,
            origin: [0.0, 0.0, 0.0],
            cell_size: 1.0,
            dim_x: 12,
            dim_z: 12,
            agent_radius: 0.35,
            agent_height: 1.8,
            step_height: 0.4,
            max_slope_deg: 45.0,
            // The exterior strip is sufficient for the agent-side engagement
            // ring points; the separate interior region contains the player.
            // No portal crosses the enclosing collision wall.
            regions: vec![
                NavRegion {
                    x0: 0,
                    z0: 0,
                    x1: 4,
                    z1: 12,
                    floor_y_min: 0.0,
                    floor_y_max: 0.25,
                    slope_deg: 0.0,
                },
                NavRegion {
                    x0: 4,
                    z0: 4,
                    x1: 8,
                    z1: 8,
                    floor_y_min: 0.0,
                    floor_y_max: 0.25,
                    slope_deg: 0.0,
                },
            ],
            portals: vec![],
            gates: Vec::new(),
            links: Vec::new(),
        })
    }
}

/// Resting capsule-center height above the floor for the canonical agent, so a
/// spawned chaser starts grounded and gravity does not dominate the first ticks.
fn chaser_rest_y() -> f32 {
    use crate::collision::SKIN_DISTANCE;
    let (radius, height) = (0.35_f32, 1.8_f32);
    let half_height = height / 2.0 - radius;
    half_height + radius + SKIN_DISTANCE
}

/// Spawn a grounded enemy already in the direct graph's `alert` state at world `(x, _, z)`. The
/// agent capsule matches the navmesh's baked agent so it routes cleanly.
fn spawn_chaser(reg: &mut EntityRegistry, x: f32, z: f32) -> EntityId {
    let pos = Vec3::new(x, chaser_rest_y(), z);
    spawn_enemy(reg, pos, brain_with(tuning(), TEST_ALERT_STATE), 50.0)
}

fn enemy_combat_slot(reg: &EntityRegistry, enemy: EntityId) -> Option<Vec3> {
    reg.get_component::<BrainComponent>(enemy)
        .unwrap()
        .combat_slot
}

fn assert_approx_distance(actual: f32, expected: f32, message: &str) {
    assert!(
        (actual - expected).abs() <= 1.0e-4,
        "{message}: expected {expected}, got {actual}"
    );
}

#[test]
fn closed_enemy_with_no_destination_is_not_separation_nudged() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();
    let mut reg = EntityRegistry::new();

    let mut sealed_brain = brain_with(tuning(), TEST_IDLE_STATE);
    sealed_brain.aggro_armed = false;
    let sealed = spawn_enemy(
        &mut reg,
        Vec3::new(8.0, chaser_rest_y(), 8.0),
        sealed_brain,
        50.0,
    );
    // The second agent overlaps the sealed enemy and has a destination, so its
    // own steering executes the normal separation path. The sealed enemy must
    // still take the destination-less idle-settle early continue.
    let moving = spawn_enemy(
        &mut reg,
        Vec3::new(8.1, chaser_rest_y(), 8.0),
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    agent_steering::set_destination(&mut reg, moving, Vec3::new(16.0, chaser_rest_y(), 8.0));
    let start = *reg.get_component::<Transform>(sealed).unwrap();

    agent_steering::tick(
        &mut reg,
        &world,
        Some(&graph),
        postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
        STEER_DT,
    );

    let end = reg.get_component::<Transform>(sealed).unwrap();
    assert!(
        (end.position.x - start.position.x).abs() <= EPS
            && (end.position.z - start.position.z).abs() <= EPS,
        "a closed brain's cleared destination exempts it from separation movement; \
         start={:?}, end={:?}",
        start.position,
        end.position,
    );
    assert_eq!(
        end.rotation, start.rotation,
        "steering must not change facing"
    );
}

#[test]
fn separation_excludes_the_chase_target_so_enemies_close_to_the_body_distance() {
    // INV3: inter-agent separation keeps ENEMIES apart from each other only.
    // The player pawn carries PlayerMovement — never an Agent component — so
    // the steering separation pass (which scans agent snapshots) must not hold
    // an enemy off its target. Drive a single enemy straight at a player: if
    // the player were in the separation set the enemy would hold off at the
    // comfort band (2.5 * radius = 0.875); instead it must close monotonically
    // to the body-spacing distance inside it (`movement.md` §6).
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();
    let mut reg = EntityRegistry::new();

    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    spawn_player(&mut reg, player_pos);
    let enemy = spawn_chaser(&mut reg, 21.5, 20.0);
    agent_steering::set_destination(&mut reg, enemy, player_pos);

    let mut last = distance_xz(
        agent_steering::path_state(&reg, enemy).unwrap().position,
        player_pos,
    );
    for tick_index in 0..120 {
        agent_steering::tick(
            &mut reg,
            &world,
            Some(&graph),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            STEER_DT,
        );
        let state = agent_steering::path_state(&reg, enemy).unwrap();
        let dist = distance_xz(state.position, player_pos);
        assert!(
            dist <= last + 1.0e-4,
            "enemy was pushed away from its chase target on tick {tick_index}: {last} -> {dist}"
        );
        last = dist;
        if state.arrived {
            break;
        }
    }
    use postretro_physics::movement::body_spacing::{BodySize, min_body_distance};
    let closest = min_body_distance(BodySize::player(0.4), BodySize::npc(0.35));
    assert!(closest < 0.8, "fixture: the distance is inside the band");
    assert!(
        (last - closest).abs() <= 0.01,
        "enemy must close to {closest} m of its target, ended at {last}"
    );
}

fn small_nav_graph(regions: Vec<NavRegion>) -> NavGraph {
    NavGraph::from_section(&NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [0.0, 0.0, 0.0],
        cell_size: 1.0,
        dim_x: 8,
        dim_z: 8,
        agent_radius: 0.35,
        agent_height: 1.8,
        step_height: 0.4,
        max_slope_deg: 45.0,
        regions,
        portals: vec![],
        gates: Vec::new(),
        links: Vec::new(),
    })
}

#[test]
fn ai_combat_positioning_assigns_distinct_slots_around_selected_target() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    spawn_player(&mut reg, player_pos);

    let enemies = [
        spawn_chaser(&mut reg, 14.0, 30.0),
        spawn_chaser(&mut reg, 15.0, 30.5),
        spawn_chaser(&mut reg, 16.0, 31.0),
    ];

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));

    let slots: Vec<Vec3> = enemies
        .iter()
        .map(|&enemy| enemy_combat_slot(&reg, enemy).expect("combat slot"))
        .collect();
    for (index, slot) in slots.iter().enumerate() {
        assert!(
            distance_xz(*slot, player_pos) >= TEST_ATTACK_RANGE * 0.75 - 1.0e-4,
            "slot {index} should be on an engagement ring, got {slot:?}"
        );
        assert!(
            distance_xz(*slot, player_pos) > 0.5,
            "slot {index} must not be the target center"
        );
        let path = agent_steering::path_state(&reg, enemies[index]).expect("agent");
        assert_approx_distance(
            path.distance_to_destination,
            distance_xz(path.position, *slot),
            "steering destination should be the selected combat slot",
        );
    }
    for (index, slot) in slots.iter().enumerate() {
        assert!(
            slots[..index]
                .iter()
                .all(|previous| distance_xz(*previous, *slot) > 0.35),
            "slots should be distinct: {slots:?}"
        );
    }
}

#[test]
fn ai_combat_positioning_near_enemy_uses_engagement_band_not_target_center() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    spawn_player(&mut reg, player_pos);
    let enemy = spawn_chaser(&mut reg, 20.4, 20.0);

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));

    let slot = enemy_combat_slot(&reg, enemy).expect("combat slot");
    assert!(
        distance_xz(slot, player_pos) >= TEST_ATTACK_RANGE * 0.75 - 1.0e-4,
        "near enemy should steer back to the engagement band, got {slot:?}"
    );
    let path = agent_steering::path_state(&reg, enemy).expect("agent");
    assert!(
        path.distance_to_destination > distance_xz(path.position, player_pos),
        "destination should be a band slot, not a push into the player capsule"
    );
}

#[test]
fn combat_slots_use_the_committed_attack_standoff_or_the_nonattack_default() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let nav = floor.nav_graph();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);

    let mut attack_registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut attack_registry, player_pos);
    let slam_enemy = spawn_enemy(
        &mut attack_registry,
        Vec3::new(17.0, chaser_rest_y(), 20.0),
        authored_brain(&legacy_reference_behavior_graph(), "alert"),
        50.0,
    );
    run_ai_tick_with_navigation(
        &mut attack_registry,
        &mut runtime,
        STEER_DT,
        Some(&nav),
        Some(&world),
    );
    assert_eq!(
        enemy_state_name(&attack_registry, slam_enemy),
        "attack_slam"
    );
    let slam_slot = enemy_combat_slot(&attack_registry, slam_enemy).expect("slam slot");
    assert_approx_distance(
        distance_xz(slam_slot, player_pos),
        3.5,
        "a tick that enters the long-reach firing state parks at its committed standoff",
    );

    let mut nonattack_graph = position_goal_graph(MotionVerb::ChaseTarget, None);
    nonattack_graph.engagement_radius = Some(2.25);
    let mut nonattack_registry = EntityRegistry::new();
    let mut nonattack_runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut nonattack_registry, player_pos);
    let nonattack_enemy = spawn_enemy(
        &mut nonattack_registry,
        Vec3::new(17.0, chaser_rest_y(), 20.0),
        authored_brain(&nonattack_graph, "position"),
        50.0,
    );
    run_ai_tick_with_navigation(
        &mut nonattack_registry,
        &mut nonattack_runtime,
        STEER_DT,
        Some(&nav),
        Some(&world),
    );
    let nonattack_slot =
        enemy_combat_slot(&nonattack_registry, nonattack_enemy).expect("non-attack slot");
    assert_approx_distance(
        distance_xz(nonattack_slot, player_pos),
        2.25,
        "a non-attack state uses the graph-level default standoff",
    );
}

// Regression: retaining a long-attack incumbent after the graph committed a
// short attack parked the enemy outside the short attack's reach for the hold.
#[test]
fn combat_slot_state_switch_reassigns_when_attack_standoff_changes() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let nav = floor.nav_graph();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    let enemy_pos = player_pos - Vec3::new(1.5, 0.0, 0.0);

    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let player = spawn_player(&mut reg, player_pos);
    let stale_slam_slot = player_pos + Vec3::new(3.5, 0.0, 0.0);
    let mut brain = authored_brain(&legacy_reference_behavior_graph(), "attack_slam");
    brain.acquired_target = Some(player);
    brain.combat_slot = Some(stale_slam_slot);
    brain.combat_slot_hold_ticks = COMBAT_SLOT_HOLD_TICKS;
    let enemy = spawn_enemy(&mut reg, enemy_pos, brain, 50.0);

    run_ai_tick_with_navigation(&mut reg, &mut runtime, STEER_DT, Some(&nav), Some(&world));

    assert_eq!(enemy_state_name(&reg, enemy), "attack_jab");
    let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
    let slot = brain.combat_slot.expect("short-attack combat slot");
    assert!(
        distance_xz(slot, stale_slam_slot) > 1.0e-4,
        "the old long-reach incumbent must not survive the standoff change"
    );
    assert_approx_distance(
        distance_xz(slot, player_pos),
        2.0,
        "the replacement slot uses the committed short attack's standoff",
    );
    assert_eq!(
        brain.combat_slot_hold_ticks, COMBAT_SLOT_HOLD_TICKS,
        "the reassigned slot starts a fresh stability window"
    );
}

// Regression: replacing a graph could reinterpret the retained numeric state
// index as a differently named attack and keep the old graph's combat slot.
#[test]
fn graph_reseat_by_name_reassigns_a_same_index_short_attack_slot() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let nav = floor.nav_graph();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    let enemy_pos = player_pos - Vec3::new(3.0, 0.0, 0.0);

    let original = legacy_reference_behavior_graph();
    let old_index = graph_activity_index(&original, "attack_slam").unwrap();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let player = spawn_player(&mut reg, player_pos);
    let enemy = spawn_enemy(
        &mut reg,
        enemy_pos,
        authored_brain(&original, "attack_slam"),
        50.0,
    );

    // Bind the original graph and establish its long-range incumbent.
    run_ai_tick_with_navigation(&mut reg, &mut runtime, STEER_DT, Some(&nav), Some(&world));
    assert_eq!(enemy_state_name(&reg, enemy), "attack_slam");

    let stale_slam_slot = player_pos + Vec3::new(3.5, 0.0, 0.0);
    let mut replacement = legacy_reference_behavior_graph();
    let short_attack = replacement
        .envelope
        .activities
        .get("attack_jab")
        .unwrap()
        .clone();
    replacement.envelope.transitions.remove("attack_jab");
    replacement.envelope.transitions.remove("attack_slam");
    replacement.envelope.activities.remove("attack_slam");
    replacement
        .envelope
        .activities
        .insert("attack_stab".to_string(), short_attack);
    for rows in replacement.envelope.transitions.values_mut() {
        for transition in rows {
            if transition.to == "attack_slam" {
                transition.to = "attack_stab".to_string();
            }
        }
    }
    replacement.envelope.initial = "attack_stab".to_string();
    replacement
        .clone()
        .validate()
        .expect("the replacement graph is valid");
    let mut brain = reg.get_component::<BrainComponent>(enemy).unwrap().clone();
    assert_eq!(brain.acquired_target, Some(player));
    brain.combat_slot = Some(stale_slam_slot);
    brain.combat_slot_hold_ticks = COMBAT_SLOT_HOLD_TICKS;
    brain.time_in_activity_ms[0] = 900.0;
    brain.graph = BrainComponent::from_graph(&replacement).graph;
    // Preserve the old path slot to prove graph replacement reseats rather
    // than interpreting a same-numbered activity as history.
    brain.active_activity_path[0] = old_index;
    brain.active_activity_path_len = 1;
    reg.set_component(enemy, brain).unwrap();

    run_ai_tick_with_navigation(&mut reg, &mut runtime, STEER_DT, Some(&nav), Some(&world));

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "attack_stab",
        "the missing old state falls back to the replacement graph's initial state"
    );
    let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(
        brain.activity_timer(0),
        Some(0.0),
        "a replacement is a state entry even when its resolved index is unchanged"
    );
    let slot = brain.combat_slot.expect("short-attack combat slot");
    assert!(
        distance_xz(slot, stale_slam_slot) > 1.0e-4,
        "a graph replacement cannot retain the prior graph's incumbent"
    );
    assert_approx_distance(
        distance_xz(slot, player_pos),
        2.0,
        "the replacement slot uses the reseated short attack's standoff",
    );
    assert_eq!(
        brain.combat_slot_hold_ticks, COMBAT_SLOT_HOLD_TICKS,
        "the replacement assignment starts a fresh hold window"
    );
}

// Regression: a player can jump into a collision-bounded corral that has no
// navigation entrance for an enemy. Combat positioning must not keep a
// reachable exterior-side ring point while steering falsely reports arrival on
// the unreachable raw target.
#[test]
fn ai_corral_target_rejects_wall_side_slots_and_reports_raw_destination_blocked() {
    let world = JumpableCorral::collision_world();
    let graph = JumpableCorral::nav_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let rest_y = chaser_rest_y();
    let player_pos = Vec3::new(5.5, rest_y, 6.0);
    let enemy_pos = Vec3::new(2.0, rest_y, 6.0);
    let player = spawn_player(&mut reg, player_pos);
    let enemy = spawn_enemy(
        &mut reg,
        enemy_pos,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );

    assert!(
        player_movement_descriptor().air.jump_velocity.powi(2) / (2.0 * -STEER_GRAVITY)
            > JumpableCorral::WALL_HEIGHT,
        "fixture wall must be physically jumpable by the player"
    );
    assert!(
        find_path(&graph, enemy_pos, player_pos).is_none(),
        "fixture's raw target destination must be nav-unreachable"
    );

    for tick_index in 0..3 {
        run_ai_tick_with_navigation(&mut reg, &mut runtime, STEER_DT, Some(&graph), Some(&world));
        let tick = agent_steering::tick(
            &mut reg,
            &world,
            Some(&graph),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            STEER_DT,
        );
        if tick_index == 0 {
            assert_eq!(
                tick.replans, 1,
                "the initial raw-target route must be replanned and rejected"
            );
        }

        let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
        assert_eq!(brain.acquired_target, Some(player));
        assert_eq!(
            brain.combat_slot, None,
            "no wall-side slot is tactically reachable"
        );

        let agent = reg.get_component::<AgentComponent>(enemy).unwrap();
        assert_eq!(
            agent.destination,
            Some(player_pos),
            "slot rejection falls back to the raw target"
        );
        assert_eq!(agent.planned_destination, Some(player_pos));

        let state = agent_steering::path_state(&reg, enemy).unwrap();
        assert!(state.has_destination);
        assert!(
            state.blocked && !state.has_path && !state.arrived,
            "unreachable raw destination must expose a blocked, pathless live state on tick {tick_index}: {state:?}"
        );
        assert!(
            !(state.arrived && !state.blocked && state.has_path),
            "unreachable raw destination must never retain the misleading arrived/path state"
        );
    }
}

#[test]
fn ai_combat_positioning_scarce_slots_leave_extras_on_raw_target_chase() {
    let world = OpenFloor { extent: 4.0 }.collision_world();
    let graph = small_nav_graph(vec![NavRegion {
        x0: 2,
        z0: 0,
        x1: 3,
        z1: 2,
        floor_y_min: 0.0,
        floor_y_max: 0.25,
        slope_deg: 0.0,
    }]);

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let player_pos = Vec3::new(1.0, chaser_rest_y(), 1.0);
    spawn_player(&mut reg, player_pos);
    let enemies = [
        spawn_chaser(&mut reg, 2.2, 0.2),
        spawn_chaser(&mut reg, 2.8, 0.2),
    ];

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));

    let slots: Vec<Option<Vec3>> = enemies
        .iter()
        .map(|&enemy| enemy_combat_slot(&reg, enemy))
        .collect();
    assert_eq!(
        slots.iter().filter(|slot| slot.is_some()).count(),
        1,
        "only the single valid slot should be claimed: {slots:?}"
    );
    assert_eq!(
        slots.iter().filter(|slot| slot.is_none()).count(),
        1,
        "the extra enemy should fall back instead of duplicating a slot"
    );

    for (&enemy, slot) in enemies.iter().zip(slots.iter()) {
        let path = agent_steering::path_state(&reg, enemy).expect("agent");
        let expected = slot.unwrap_or(player_pos);
        assert_approx_distance(
            path.distance_to_destination,
            distance_xz(path.position, expected),
            "scarce-slot destination",
        );
    }
}

#[test]
fn ai_combat_positioning_uses_each_enemy_selected_target_position() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let player_a_pos = Vec3::new(8.0, chaser_rest_y(), 8.0);
    let player_b_pos = Vec3::new(30.0, chaser_rest_y(), 30.0);
    let player_a = spawn_player(&mut reg, player_a_pos);
    let player_b = spawn_player(&mut reg, player_b_pos);
    let enemy_a = spawn_chaser(&mut reg, 8.0, 16.0);
    let enemy_b = spawn_chaser(&mut reg, 30.0, 22.0);

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));

    let brain_a = reg.get_component::<BrainComponent>(enemy_a).unwrap();
    let brain_b = reg.get_component::<BrainComponent>(enemy_b).unwrap();
    assert_eq!(brain_a.acquired_target, Some(player_a));
    assert_eq!(brain_b.acquired_target, Some(player_b));

    let slot_a = brain_a.combat_slot.expect("slot around player A");
    let slot_b = brain_b.combat_slot.expect("slot around player B");
    assert!(
        distance_xz(slot_a, player_a_pos) <= TEST_ATTACK_RANGE * 1.25 + 1.0e-4
            && distance_xz(slot_a, player_b_pos) > 10.0,
        "enemy A slot should be generated around its selected target: {slot_a:?}"
    );
    assert!(
        distance_xz(slot_b, player_b_pos) <= TEST_ATTACK_RANGE * 1.25 + 1.0e-4
            && distance_xz(slot_b, player_a_pos) > 10.0,
        "enemy B slot should be generated around its selected target: {slot_b:?}"
    );
}

#[test]
fn ai_combat_positioning_retains_same_target_incumbent_and_decrements_hold() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    let player = spawn_player(&mut reg, player_pos);
    let incumbent = player_pos + Vec3::new(TEST_ATTACK_RANGE * 1.25, 0.0, 0.0);
    let mut brain = brain_with(tuning(), TEST_ALERT_STATE);
    brain.acquired_target = Some(player);
    brain.combat_slot = Some(incumbent);
    brain.combat_slot_hold_ticks = 3;
    let enemy = spawn_enemy(&mut reg, player_pos, brain, 50.0);

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));

    let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
    let slot = brain.combat_slot.expect("retained combat slot");
    assert!(
        distance_xz(slot, incumbent) <= 1.0e-4,
        "same-target incumbent should be retained inside the switch margin"
    );
    assert_eq!(
        brain.combat_slot_hold_ticks, 2,
        "retained incumbents should spend one hold tick"
    );
}

#[test]
fn ai_combat_positioning_clears_stale_slot_when_selector_surfaces_are_absent() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let player_pos = Vec3::new(8.0, chaser_rest_y(), 8.0);
    let player = spawn_player(&mut reg, player_pos);
    let mut brain = brain_with(tuning(), TEST_ALERT_STATE);
    brain.acquired_target = Some(player);
    brain.combat_slot = Some(player_pos + Vec3::new(TEST_ATTACK_RANGE, 0.0, 0.0));
    brain.combat_slot_hold_ticks = COMBAT_SLOT_HOLD_TICKS;
    let enemy = spawn_enemy(&mut reg, Vec3::new(8.0, chaser_rest_y(), 12.0), brain, 50.0);

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, None, None);

    let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(
        brain.combat_slot, None,
        "no-nav/no-collision fallback must not preserve stale tactical slots"
    );
    assert_eq!(brain.combat_slot_hold_ticks, 0);
}

#[test]
fn ai_combat_positioning_invalidates_stale_incumbent_on_target_switch() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let old_player_pos = Vec3::new(40.0, chaser_rest_y(), 8.0);
    let new_player_pos = Vec3::new(8.0, chaser_rest_y(), 8.0);
    let old_player = spawn_player(&mut reg, old_player_pos);
    let new_player = spawn_player(&mut reg, new_player_pos);
    let enemy_pos = Vec3::new(8.0, chaser_rest_y(), 12.0);
    let stale_slot = new_player_pos + Vec3::new(TEST_ATTACK_RANGE + 0.9, 0.0, 0.0);
    let mut brain = brain_with(tuning(), TEST_ALERT_STATE);
    brain.acquired_target = Some(old_player);
    brain.combat_slot = Some(stale_slot);
    brain.combat_slot_hold_ticks = COMBAT_SLOT_HOLD_TICKS;
    let enemy = spawn_enemy(&mut reg, enemy_pos, brain, 50.0);

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));

    let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(brain.acquired_target, Some(new_player));
    let slot = brain.combat_slot.expect("new-target combat slot");
    assert!(
        distance_xz(slot, stale_slot) > 1.0e-4,
        "slot from the old target must not be retained as a new-target incumbent"
    );
    assert!(
        distance_xz(slot, new_player_pos) <= TEST_ATTACK_RANGE * 1.25 + 1.0e-4,
        "replacement slot should be generated around the newly selected target"
    );
    assert_eq!(
        brain.combat_slot_hold_ticks, COMBAT_SLOT_HOLD_TICKS,
        "newly selected replacement slots should reset the hold countdown"
    );
}

#[test]
fn ai_combat_positioning_ignores_inactive_stale_slot_claims() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    let player = spawn_player(&mut reg, player_pos);
    let expected_slot = player_pos - Vec3::new(TEST_ATTACK_RANGE, 0.0, 0.0);

    let mut inactive = brain_with(tuning(), TEST_IDLE_STATE);
    inactive.acquired_target = Some(player);
    inactive.combat_slot = Some(expected_slot);
    inactive.combat_slot_hold_ticks = COMBAT_SLOT_HOLD_TICKS;
    spawn_enemy(
        &mut reg,
        Vec3::new(40.0, chaser_rest_y(), 40.0),
        inactive,
        50.0,
    );
    let active = spawn_chaser(&mut reg, 14.0, 20.0);

    run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));

    let active_slot = enemy_combat_slot(&reg, active).expect("active combat slot");
    assert!(
        distance_xz(active_slot, expected_slot) <= 1.0e-4,
        "inactive stale slot claims should not block active claimants"
    );
}

#[test]
fn integrated_chase_loop_keeps_all_chasers_moving_past_replan_budget() {
    // Regression: set_destination wiped the path and forced a replan every tick,
    // so chasers beyond REPLAN_BUDGET_PER_TICK froze and a stationary target
    // replanned each tick. This drives the real loop (FSM tick + steering tick)
    // and proves (a) every chaser keeps moving and (b) the path is preserved /
    // replans stay bounded for a near-stationary player.
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // A stationary player within the direct graph's 18-unit detection range of
    // the entire cluster, but far enough away that the chasers remain in the
    // pursuit phase for this short run.
    let player_pos = Vec3::new(20.0, 0.0, 14.0);
    let player = spawn_player(&mut reg, player_pos);

    // More chasers than the per-tick replan budget, clustered near the far end.
    let chaser_count = agent_steering::REPLAN_BUDGET_PER_TICK + 3;
    let mut chasers: Vec<EntityId> = Vec::new();
    for i in 0..chaser_count {
        let id = spawn_chaser(&mut reg, 14.0 + i as f32 * 0.6, 30.0);
        chasers.push(id);
    }

    // Record each chaser's start position to prove forward progress later.
    let start_pos: Vec<Vec3> = chasers
        .iter()
        .map(|&id| agent_steering::path_state(&reg, id).unwrap().position)
        .collect();

    // Run the integrated no-navigation fallback loop for many ticks: FSM tick
    // (issues raw-target set_destination because no selector inputs are
    // supplied) then the steering tick.
    let mut total_replans = 0u32;
    let mut path_present_ticks = 0u32;
    let ticks = 200;
    for tick_index in 0..ticks {
        run_ai_tick(&mut reg, &mut warned, STEER_DT);
        let result = agent_steering::tick(
            &mut reg,
            &world,
            Some(&graph),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            STEER_DT,
        );
        total_replans += result.replans;

        // After the first few ticks every chaser should hold a live path toward
        // the stationary player (the path is preserved, not wiped each tick).
        if tick_index >= 5 {
            let all_have_path = chasers.iter().all(|&id| {
                agent_steering::path_state(&reg, id)
                    .map(|s| s.has_path)
                    .unwrap_or(false)
            });
            if all_have_path {
                path_present_ticks += 1;
            }
        }
    }

    // (a) No chaser froze: every one moved measurably toward the player. A frozen
    // agent (path wiped, goal_velocity == ZERO) would not advance at all.
    for (&id, &start) in chasers.iter().zip(start_pos.iter()) {
        let state = agent_steering::path_state(&reg, id).unwrap();
        let moved = distance_xz(start, state.position);
        assert!(
            moved > 0.5,
            "chaser {id} should have advanced toward the player, moved only {moved} \
             (start {start:?}, end {:?}) — frozen by a wiped path?",
            state.position
        );
        // It moved toward, not away from, the (stationary) player.
        assert!(
            distance_xz(state.position, player_pos) < distance_xz(start, player_pos),
            "chaser {id} should be closer to the player than at start",
        );
    }

    // (b) A stationary target does not force a replan every tick. Without the fix,
    // every chaser would replan up to the budget EVERY tick — ~budget * ticks
    // total. With the fix, after the initial plan each chaser only replans on the
    // staleness window (REPLAN_STALENESS_TICKS), so the total is far lower.
    let unbounded = agent_steering::REPLAN_BUDGET_PER_TICK * ticks;
    let staleness_bound = chaser_count * (ticks / agent_steering::REPLAN_STALENESS_TICKS + 2);
    assert!(
        total_replans <= staleness_bound,
        "stationary target replanned too often: {total_replans} replans over {ticks} ticks \
         (staleness bound {staleness_bound}, per-tick-budget unbounded would be {unbounded})",
    );

    // And the preserved path held across the run for the stationary target.
    assert!(
        path_present_ticks > 0,
        "chasers should hold a live path across ticks toward a stationary player",
    );

    // Sanity: the player took damage or stayed put — either way it is still the
    // chase target and the loop ran without panicking.
    let _ = player_hp(&reg, player);
}

/// Set the player pawn's XZ position (keeps Y), so a test can walk the target a
/// fixed step each tick.
fn move_player_to(reg: &mut EntityRegistry, pawn: EntityId, x: f32, z: f32) {
    let mut t = *reg.get_component::<Transform>(pawn).unwrap();
    t.position = Vec3::new(x, t.position.y, z);
    reg.set_component(pawn, t).unwrap();
}

#[test]
fn integrated_chase_loop_closes_distance_for_all_chasers_when_player_moves() {
    // Regression (the bug the stationary-player test missed): without selector
    // inputs the FSM re-issues the raw player position to `set_destination` EVERY
    // fallback chase tick. The old `set_destination` wiped each chaser's path on
    // every call; the per-tick replan budget then only replanned
    // REPLAN_BUDGET_PER_TICK of them, so the OVERFLOW chasers ended every tick
    // with an empty path → goal_velocity ZERO → permanent freeze. The fix
    // preserves the path and lets a budget-loss chaser keep following its
    // stale-but-valid route. This test spawns MORE chasers than the budget and a
    // player that moves ~0.12 u/tick (a real per-tick step), and asserts EVERY
    // chaser — overflow included — keeps moving (the load-bearing `moved > 1.0`
    // check). It FAILS pre-fix: overflow chasers freeze (~0.27 u).
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player starts far down the floor; it will walk TOWARD the chaser cluster so
    // both sides converge regardless of relative speed — what we assert is that
    // no chaser is frozen, not a fleeing-race outcome.
    let player_start = Vec3::new(20.0, 0.0, 8.0);
    let player = spawn_player(&mut reg, player_start);

    // More chasers than the per-tick replan budget, clustered at the far end.
    let chaser_count = agent_steering::REPLAN_BUDGET_PER_TICK + 3;
    let mut chasers: Vec<EntityId> = Vec::new();
    for i in 0..chaser_count {
        let id = spawn_chaser(&mut reg, 14.0 + i as f32 * 0.6, 30.0);
        chasers.push(id);
    }

    let start_pos: Vec<Vec3> = chasers
        .iter()
        .map(|&id| agent_steering::path_state(&reg, id).unwrap().position)
        .collect();
    let start_dist_to_player: Vec<f32> = start_pos
        .iter()
        .map(|&p| distance_xz(p, player_start))
        .collect();

    // Per-tick player step: ~0.12 u/tick — a real per-tick move (the old
    // path-wiping set_destination cleared on any change), yet small enough that
    // the cluster stays inside detection range.
    const PLAYER_STEP_PER_TICK: f32 = 0.12;
    let ticks = 200u32;

    for _ in 0..ticks {
        // Walk the player in +Z toward the cluster, clamped to the floor bounds so
        // it stays on the navmesh (the chasers' destination must stay routable).
        let p = reg.get_component::<Transform>(player).unwrap().position;
        let next_z = (p.z + PLAYER_STEP_PER_TICK).min(floor.extent - 2.0);
        move_player_to(&mut reg, player, p.x, next_z);

        run_ai_tick(&mut reg, &mut warned, STEER_DT);
        agent_steering::tick(
            &mut reg,
            &world,
            Some(&graph),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            STEER_DT,
        );
    }

    let player_end = reg.get_component::<Transform>(player).unwrap().position;

    // EVERY chaser — including the overflow ones beyond the budget — must have
    // moved a real amount (well above the gravity/separation settle noise floor).
    // The `moved > 1.0` check is the load-bearing freeze guard: a frozen overflow
    // chaser (path wiped, goal_velocity ZERO) advances essentially zero (~0.27 u
    // of settle). The distance-closed check is a secondary sanity assert (with the
    // player advancing toward the cluster it is weaker than `moved`, but it pins
    // that the chasers track the live target rather than wandering).
    for (idx, &id) in chasers.iter().enumerate() {
        let state = agent_steering::path_state(&reg, id).unwrap();
        let moved = distance_xz(start_pos[idx], state.position);
        assert!(
            moved > 1.0,
            "chaser {id} (index {idx}) barely moved ({moved} u) — frozen by a wiped \
             path? start {:?}, end {:?}",
            start_pos[idx],
            state.position
        );
        let end_dist = distance_xz(state.position, player_end);
        assert!(
            end_dist + 1.0 < start_dist_to_player[idx],
            "chaser {id} (index {idx}) did not close distance to the moving player: \
             start dist {}, end dist {end_dist}",
            start_dist_to_player[idx],
        );
    }
}

// ---------------------------------------------------------------------------
// Facing: the enemy orients believably. Nothing else writes the enemy's
// `Transform` rotation, so the AI tick owns yaw — face velocity when moving,
// face the player when stopped-but-engaged, leave Idle/Death facing untouched,
// and never write a NaN yaw from a zero-length direction.
// ---------------------------------------------------------------------------

/// Assert two normalized XZ directions point the same way (dot ≈ 1).
fn assert_faces(actual: Vec3, expected: Vec3, ctx: &str) {
    let dot = actual.normalize().dot(expected.normalize());
    assert!(
        dot > 0.999,
        "{ctx}: expected facing {expected:?}, got {actual:?} (dot {dot})"
    );
}

fn run_ticks_until_facing_converges(
    reg: &mut EntityRegistry,
    warned: &mut AiRuntime,
    enemy: EntityId,
    expected: Vec3,
    ctx: &str,
) {
    for _ in 0..16 {
        run_ai_tick(reg, warned, 0.016);
        if enemy_forward_xz(reg, enemy)
            .normalize()
            .dot(expected.normalize())
            > 0.999
        {
            return;
        }
    }
    assert_faces(enemy_forward_xz(reg, enemy), expected, ctx);
}

#[test]
fn facing_turn_rate_is_at_least_steering_turn_rate() {
    const {
        assert!(
            FACING_TURN_RATE >= agent_steering::MAX_TURN_RATE,
            "enemy facing must keep up with path steering"
        );
    }
}

#[test]
fn stopped_engaged_enemy_faces_the_player() {
    // An enemy in attack range (so it reaches `attack`) with near-zero velocity
    // must face the player, not its spawn heading. Player off to +X.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let player = spawn_player(&mut reg, Vec3::new(1.5, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    // Stopped (arrived/swinging): zero velocity.
    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ATTACK_STATE);

    // Player is at +X from the enemy → the enemy faces +X.
    let to_player = reg.get_component::<Transform>(player).unwrap().position - Vec3::ZERO;
    run_ticks_until_facing_converges(
        &mut reg,
        &mut warned,
        enemy,
        to_player,
        "stopped engaged enemy faces the player",
    );
    assert_faces(
        enemy_forward_xz(&reg, enemy),
        to_player,
        "stopped engaged enemy faces the player",
    );
}

#[test]
fn stopped_engaged_enemy_front_meets_player_not_its_back() {
    // Regression for the 180°-backward facing bug: the facing rotation must point
    // the model's VISUAL FRONT (`+Z` in model space) at the player, not its back.
    // The earlier helper measured the camera-forward axis (`-Z`), so a model that
    // was actually facing AWAY still "passed". This test pins the model-forward
    // axis directly and explicitly rejects the back-facing case, so a regression
    // to the old `-Z` (camera-forward) convention fails here.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player off to +X within attack range so the enemy reaches `attack`.
    spawn_player(&mut reg, Vec3::new(1.5, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ATTACK_STATE);

    // The model's authored front (`+Z` rotated by the stored quaternion) points at
    // the player (+X): dot ≈ +1.
    let to_player = Vec3::new(1.0, 0.0, 0.0);
    run_ticks_until_facing_converges(
        &mut reg,
        &mut warned,
        enemy,
        to_player,
        "stopped engaged enemy front meets the player",
    );
    let front = enemy_forward_xz(&reg, enemy);
    let dot = front.dot(to_player);
    assert!(
        dot > 0.999,
        "the model's FRONT must meet the player, dot {dot} (front {front:?})",
    );
    // And it is NOT facing away (the precise failure mode of the old bug): the
    // back would give dot ≈ -1.
    assert!(
        dot > 0.0,
        "the enemy must not show the player its BACK (dot {dot} ⇒ ~180° error)",
    );
}

#[test]
fn moving_enemy_faces_its_velocity_direction() {
    // A moving enemy (XZ speed above the epsilon) faces where it is going — its
    // velocity direction — even if that differs from the bee-line to the player.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player inside detection (so the enemy is engaged/alert) along +Z.
    spawn_player(&mut reg, Vec3::new(0.0, 0.0, 10.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );
    // Velocity points toward +X (routing around an obstacle), NOT toward the
    // player bee-line — the facing must follow the velocity.
    let vel = Vec3::new(4.0, 0.0, 0.0);
    set_agent_velocity(&mut reg, enemy, vel);

    run_ai_tick(&mut reg, &mut warned, 0.016);
    run_ticks_until_facing_converges(
        &mut reg,
        &mut warned,
        enemy,
        vel,
        "moving enemy faces its velocity, not the player bee-line",
    );
    assert_faces(
        enemy_forward_xz(&reg, enemy),
        vel,
        "moving enemy faces its velocity, not the player bee-line",
    );
}

#[test]
fn moving_alert_enemy_facing_is_rate_limited_per_tick() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );
    set_enemy_yaw(&mut reg, enemy, 0.0);
    set_agent_velocity(&mut reg, enemy, Vec3::new(4.0, 0.0, 0.0));

    let before = enemy_yaw(&reg, enemy);
    run_ai_tick(&mut reg, &mut warned, 0.016);

    let after = enemy_yaw(&reg, enemy);
    let target = std::f32::consts::FRAC_PI_2;
    assert!(
        yaw_distance(before, after) <= FACING_TURN_RATE * 0.016 + EPS,
        "one tick must not rotate farther than the facing-rate budget"
    );
    assert!(
        yaw_distance(after, target) > 0.1,
        "one tick should slew toward the velocity heading, not snap to it"
    );
}

#[test]
fn idle_enemy_facing_is_left_unchanged() {
    // An idle enemy (no target) must not have its facing written: the spawn
    // rotation is preserved.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // No player in detection range → stays idle.
    spawn_player(&mut reg, Vec3::new(100.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    // Give it a distinctive non-identity spawn rotation, and a velocity that
    // WOULD turn it if idle facing were (incorrectly) written.
    let spawn_rot = glam::Quat::from_rotation_y(1.2);
    let mut t = *reg.get_component::<Transform>(enemy).unwrap();
    t.rotation = spawn_rot;
    reg.set_component(enemy, t).unwrap();
    set_agent_velocity(&mut reg, enemy, Vec3::new(3.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_IDLE_STATE);
    let rot_after = reg.get_component::<Transform>(enemy).unwrap().rotation;
    assert!(
        rot_after.angle_between(spawn_rot) < 1e-5,
        "an idle enemy's facing must be left unchanged (was {spawn_rot:?}, now {rot_after:?})",
    );
}

#[test]
fn death_enemy_facing_is_left_unchanged() {
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    spawn_player(&mut reg, Vec3::new(1.5, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_DEATH_STATE),
        0.0,
    );
    let spawn_rot = glam::Quat::from_rotation_y(1.2);
    let mut transform = *reg.get_component::<Transform>(enemy).unwrap();
    transform.rotation = spawn_rot;
    reg.set_component(enemy, transform).unwrap();
    set_agent_velocity(&mut reg, enemy, Vec3::new(3.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_DEATH_STATE);
    let rot_after = reg.get_component::<Transform>(enemy).unwrap().rotation;
    assert!(
        rot_after.angle_between(spawn_rot) < 1e-5,
        "a freeze-state enemy's facing must be left unchanged (was {spawn_rot:?}, now {rot_after:?})",
    );
}

#[test]
fn stopped_engaged_enemy_on_top_of_player_writes_no_nan_facing() {
    // Degenerate: a stopped engaged enemy at the SAME XZ as the player → the
    // to-player direction is zero-length. The facing guard must skip the write,
    // leaving the prior rotation finite (no NaN quaternion).
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player co-located (within attack range, distance 0) → enemy reaches attack.
    spawn_player(&mut reg, Vec3::ZERO);
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );
    set_enemy_yaw(&mut reg, enemy, 1.2);
    let rot_before = reg.get_component::<Transform>(enemy).unwrap().rotation;
    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);

    run_ai_tick(&mut reg, &mut warned, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ATTACK_STATE);
    let rot = reg.get_component::<Transform>(enemy).unwrap().rotation;
    assert!(
        rot.x.is_finite() && rot.y.is_finite() && rot.z.is_finite() && rot.w.is_finite(),
        "zero-length facing direction must not write a NaN rotation (got {rot:?})",
    );
    assert!(
        rot.angle_between(rot_before) < 1e-5,
        "zero-length facing direction must leave the existing rotation unchanged",
    );
}

// ---------------------------------------------------------------------------
// Attack clips and onEnter remain entry-edge driven. Damage uses the
// fire-once-per-firing-leaf-dwell latch.
// ---------------------------------------------------------------------------

#[test]
fn held_attack_activity_does_not_restart_or_refire_after_cooldown() {
    // Drive the enemy into `attack`, let the cooldown elapse, and confirm that
    // the held activity has no second swing without an activity re-entry.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    let dt = 0.1; // 100ms/tick; cooldown 1000ms → 10 ticks between swings.

    // Tick 1: idle→attack, with the entry edge firing exactly once.
    let events = run_ai_tick(&mut reg, &mut warned, dt);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT], "first swing lands");
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ATTACK_STATE);
    assert_eq!(enemy_animation(&reg, enemy), "attack");
    assert!(
        enemy_anim_entered_at(&reg, enemy).is_none(),
        "entry switch leaves the attack clip stamp pending (frame 0)",
    );

    // Resolve the animation stamps (the per-frame resolve pass) so the attack
    // clip's entry stamp is filled — steady state, clip playing.
    postretro_entities::components::mesh::resolve_pending_animation_stamps(&mut reg, 5.0);
    assert_eq!(
        enemy_anim_entered_at(&reg, enemy),
        Some(5.0),
        "resolve pass fills the attack clip's entry stamp",
    );

    // Ticks 2..=10: still in `attack`, cooldown not elapsed → NO swing, so NO
    // restart. The resolved stamp must remain (no double/spurious restart).
    for _ in 0..9 {
        let events = run_ai_tick(&mut reg, &mut warned, dt);
        assert!(events.is_empty(), "no swing during cooldown");
    }
    assert_eq!(
        enemy_anim_entered_at(&reg, enemy),
        Some(5.0),
        "no in-state restart while the cooldown gates the swing",
    );

    // Tick 11: cooldown elapsed but there was no re-entry, so no swing or clip
    // restart occurs.
    let events = run_ai_tick(&mut reg, &mut warned, dt);
    assert!(
        events.is_empty(),
        "a held activity does not re-fire its entry edge"
    );
    assert_eq!(
        enemy_state_name(&reg, enemy),
        TEST_ATTACK_STATE,
        "the activity remains held",
    );
    assert_eq!(
        enemy_anim_entered_at(&reg, enemy),
        Some(5.0),
        "the held activity does not restart its clip",
    );

    // The original edge remains the only attack.
    assert_eq!(
        player_hp(&reg, pawn),
        92.0,
        "a held attack cannot produce a second cooldown-gated hit",
    );
}

#[test]
fn attack_entry_tick_does_not_double_restart_the_clip() {
    // The entry tick into `attack` plays the clip via the `state_changed` switch
    // ONLY — the restart path is guarded off on that tick. Observed: after the
    // entry tick the fade bookkeeping reflects a single switch (no
    // `previous_state` from a redundant restart-over-switch), and a subsequent
    // resolve cleanly fills one entry stamp.
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    // Player inside attack range so idle→attack happens on tick 1 WITH a swing.
    spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    let events = run_ai_tick(&mut reg, &mut warned, 0.1);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(enemy_state_name(&reg, enemy), TEST_ATTACK_STATE);

    let anim = reg
        .get_component::<MeshComponent>(enemy)
        .unwrap()
        .animation
        .as_ref()
        .unwrap()
        .clone();
    // idle→attack is a hard cut here (test clips use crossfade 0), so the switch
    // records no `previous_state`. The key invariant: the entry tick produced one
    // clean pending entry stamp and no half-applied restart state on top of it.
    assert_eq!(anim.current_state, "attack");
    assert!(
        anim.entered_at.is_none(),
        "entry switch leaves a single pending stamp (frame 0)",
    );
    assert_eq!(
        anim.previous_state, None,
        "the entry tick switches once; the restart path is guarded off",
    );
}

// ---------------------------------------------------------------------------
// End-to-end pursuit around a corner: the live-play freeze regression.
//
// Observed in play: an enemy chasing the player froze mid-pursuit with
// `state:alert speed:0.00 arrived:false blocked:true has_path:false` after the
// player rounded a corner (and again when the player moved farther away while
// still inside its graph's authored pursuit range). Root cause: navmesh erosion
// leaves a wall-margin band
// that capsules legitimately occupy (an agent pushed wall-ward by full-speed
// corner rounding; a player hugging a corner to peek), and `find_path` returned
// `None` for any endpoint in that band — the steering tick then latched
// `blocked`, wiped the path, and held position forever. This test drives the
// REAL loop (FSM tick + steering tick, combat slots active) on a corner arena
// whose navmesh carries the eroded margin, with the enemy STARTING inside the
// band and the player peeking back into it, and asserts the pursuit lifecycle
// end to end.
// ---------------------------------------------------------------------------

/// Corner arena: a 12x12 floor with a solid box in the +X/-Z corner
/// (x in [5,12], z in [0,5]), so pursuit from the south-west must round the
/// box's corner. The navmesh (cell 0.5) leaves a half-unit ERODED MARGIN along
/// the two exposed box faces — exactly what the capsule-radius erosion bake
/// produces — so positions hugging those walls are off every region.
struct CornerArena;

impl CornerArena {
    const EXTENT: f32 = 12.0;
    const WALL_X: f32 = 5.0; // box -X face (z in [0, 5])
    const WALL_Z: f32 = 5.0; // box +Z face (x in [5, 12])
    const HEIGHT: f32 = 3.0;

    fn collision_world() -> CollisionWorld {
        let mut points: Vec<Vec3> = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(Self::EXTENT, 0.0, 0.0),
            Vec3::new(Self::EXTENT, 0.0, Self::EXTENT),
            Vec3::new(0.0, 0.0, Self::EXTENT),
        ];
        let mut tris: Vec<[u32; 3]> = vec![[0, 1, 2], [0, 2, 3]];

        let mut push_wall = |x0: f32, z0: f32, x1: f32, z1: f32| {
            let base = points.len() as u32;
            points.push(Vec3::new(x0, 0.0, z0));
            points.push(Vec3::new(x1, 0.0, z1));
            points.push(Vec3::new(x1, Self::HEIGHT, z1));
            points.push(Vec3::new(x0, Self::HEIGHT, z0));
            tris.push([base, base + 1, base + 2]);
            tris.push([base, base + 2, base + 3]);
            tris.push([base, base + 2, base + 1]);
            tris.push([base, base + 3, base + 2]);
        };
        push_wall(Self::WALL_X, 0.0, Self::WALL_X, Self::WALL_Z); // box -X face
        push_wall(Self::WALL_X, Self::WALL_Z, Self::EXTENT, Self::WALL_Z); // box +Z face

        CollisionWorld::from_triangles_for_test(points, tris)
    }

    /// Regions stop half a unit short of the box faces (cell 0.5):
    ///   region 0 (west lane):  x [0, 4.5],  z [0, 5.5]
    ///   region 1 (north half): x [0, 12],   z [5.5, 12]
    /// joined along z = 5.5, x [0, 4.5].
    fn nav_graph() -> NavGraph {
        NavGraph::from_section(&NavMeshSection {
            version: NAVMESH_VERSION,
            origin: [0.0, 0.0, 0.0],
            cell_size: 0.5,
            dim_x: 24,
            dim_z: 24,
            agent_radius: 0.35,
            agent_height: 1.8,
            step_height: 0.4,
            max_slope_deg: 45.0,
            regions: vec![
                NavRegion {
                    x0: 0,
                    z0: 0,
                    x1: 9,
                    z1: 11,
                    floor_y_min: 0.0,
                    floor_y_max: 0.25,
                    slope_deg: 0.0,
                },
                NavRegion {
                    x0: 0,
                    z0: 11,
                    x1: 24,
                    z1: 24,
                    floor_y_min: 0.0,
                    floor_y_max: 0.25,
                    slope_deg: 0.0,
                },
            ],
            portals: vec![NavPortal {
                region_a: 0,
                region_b: 1,
                left: [0.0, 0.0, 5.5],
                right: [4.5, 0.0, 5.5],
            }],
            gates: Vec::new(),
            links: Vec::new(),
        })
    }
}

#[test]
fn e2e_pursuit_around_corner_never_freezes_and_closes_on_the_target() {
    let world = CornerArena::collision_world();
    let graph = CornerArena::nav_graph();
    let mut reg = EntityRegistry::new();
    let mut warned = AiRuntime::deciding_every_tick();

    let ry = chaser_rest_y();
    // The player: acquired in the open, rounds the corner through the west
    // lane, then peeks back around it — coming to rest HUGGING the box's +Z
    // face, inside the eroded margin (off every region) yet physically on
    // walkable floor, farther from the enemy's start but inside the graph's
    // authored aggro range.
    let player_waypoints = [
        Vec3::new(1.0, ry, 1.0),
        Vec3::new(1.5, ry, 6.5),
        Vec3::new(7.5, ry, 5.3),
    ];
    let player = spawn_player(&mut reg, player_waypoints[0]);
    set_hp(&mut reg, player, 1.0e6); // swings may land; the target must stay live

    // The enemy starts INSIDE the eroded margin beside the box's -X face —
    // exactly where full-speed corner rounding / collide-and-slide leaves a
    // pursuing capsule — in idle, so acquisition is exercised too.
    let enemy_start = Vec3::new(4.6, ry, 2.0);
    let enemy = spawn_enemy(
        &mut reg,
        enemy_start,
        brain_with(tuning(), TEST_IDLE_STATE),
        50.0,
    );

    // Fixture preconditions: both freeze-inducing positions sit OFF every
    // region (in the eroded band) — the exact inputs that latched the
    // permanent blocked state pre-fix.
    assert_eq!(graph.region_at(enemy_start), None);
    assert_eq!(graph.region_at(player_waypoints[2]), None);

    let player_speed = 2.0_f32;
    let player_at = |elapsed: f32| -> Vec3 {
        let mut budget = elapsed * player_speed;
        for seg in player_waypoints.windows(2) {
            let len = distance_xz(seg[0], seg[1]);
            if budget <= len || len <= 1e-6 {
                let t = if len <= 1e-6 { 0.0 } else { budget / len };
                return seg[0].lerp(seg[1], t);
            }
            budget -= len;
        }
        *player_waypoints.last().unwrap()
    };

    let attack_range = TEST_ATTACK_RANGE;
    let aggro_range = TEST_AGGRO_RANGE;
    let mut acquired = false;
    let mut planned = false;
    let mut min_distance = f32::INFINITY;

    for tick_index in 0..1200 {
        let p = player_at(tick_index as f32 * STEER_DT);
        move_player_to(&mut reg, player, p.x, p.z);

        // The REAL per-tick loop: FSM (with combat-slot selector inputs, as the
        // sim runs it) then steering.
        run_ai_tick_with_navigation(&mut reg, &mut warned, STEER_DT, Some(&graph), Some(&world));
        agent_steering::tick(
            &mut reg,
            &world,
            Some(&graph),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            STEER_DT,
        );

        let state = agent_steering::path_state(&reg, enemy).unwrap();
        let brain_state = enemy_state_name(&reg, enemy);
        let dist = distance_xz(state.position, p);
        min_distance = min_distance.min(dist);
        assert!(
            dist <= aggro_range,
            "fixture must keep the target inside the authored aggro range (tick {tick_index}, dist {dist})"
        );

        if brain_state != TEST_IDLE_STATE {
            acquired = true;
        }
        if acquired {
            // INV6: within its authored aggro range, a live target never de-aggros.
            assert_ne!(
                brain_state, TEST_IDLE_STATE,
                "enemy dropped aggro inside its authored range on tick {tick_index}"
            );
            // INV1: the frozen state — blocked, no path, not moving — is not a
            // legal resting state on ANY tick while the target is live and
            // inside its graph's authored pursuit range. This is the exact HUD
            // signature from live play.
            let speed_xz =
                (state.velocity.x * state.velocity.x + state.velocity.z * state.velocity.z).sqrt();
            let frozen = state.blocked && !state.has_path && speed_xz < 1.0e-3;
            assert!(
                !frozen,
                "enemy froze (blocked, no path, speed 0) on tick {tick_index}: pos={:?}, target={p:?}",
                state.position,
            );
        }
        if state.has_path {
            planned = true;
        }
    }

    assert!(acquired, "enemy must acquire the target (Idle -> Alert)");
    assert!(planned, "enemy must plan a route during the pursuit");
    assert!(
        min_distance <= attack_range + 0.75,
        "enemy never closed toward attack range around the corner: \
         closest approach {min_distance:.3} (attack range {attack_range})"
    );
}

// ---------------------------------------------------------------------------
// Acceptance: focused authored behavior-graph contracts
//
// The fixtures below exercise author-controlled policies that intentionally
// differ from the shared pursuit graph: interrupts, commitment windows, and
// entry events.
// ---------------------------------------------------------------------------

fn brain_input(name: &str) -> IrNode {
    IrNode::Input {
        name: name.to_string(),
        owner: None,
    }
}

fn target_within(distance: f32) -> IrNode {
    IrNode::Le {
        a: Box::new(brain_input(BRAIN_TARGET_DISTANCE_INPUT)),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(distance),
        }),
    }
}

fn target_beyond(distance: f32) -> IrNode {
    IrNode::Gt {
        a: Box::new(brain_input(BRAIN_TARGET_DISTANCE_INPUT)),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(distance),
        }),
    }
}

fn anchor_within(distance: f32) -> IrNode {
    IrNode::Le {
        a: Box::new(brain_input(BRAIN_DISTANCE_FROM_ANCHOR_INPUT)),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(distance),
        }),
    }
}

fn anchor_beyond(distance: f32) -> IrNode {
    IrNode::Gt {
        a: Box::new(brain_input(BRAIN_DISTANCE_FROM_ANCHOR_INPUT)),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(distance),
        }),
    }
}

fn when_acquisition_due(inner: IrNode) -> IrNode {
    IrNode::Select {
        cond: Box::new(brain_input(BRAIN_ACQUISITION_DUE_INPUT)),
        a: Box::new(inner),
        b: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
    }
}

fn target_lost() -> IrNode {
    IrNode::Select {
        cond: Box::new(brain_input(BRAIN_HAS_TARGET_INPUT)),
        a: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Bool(true),
        }),
    }
}

fn target_is_not_hostile() -> IrNode {
    IrNode::Select {
        cond: Box::new(brain_input(BRAIN_TARGET_HOSTILE_INPUT)),
        a: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Bool(true),
        }),
    }
}

fn candidate_is_alive_within(distance: f32) -> IrNode {
    IrNode::Select {
        cond: Box::new(brain_input(CANDIDATE_DIED_INPUT)),
        a: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
        b: Box::new(IrNode::Le {
            a: Box::new(brain_input(CANDIDATE_DISTANCE_INPUT)),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(distance),
            }),
        }),
    }
}

fn authored_state(
    animation: &str,
    motion: MotionVerb,
    action: Option<ActionVerb>,
) -> BehaviorActivityDescriptor {
    BehaviorActivityDescriptor {
        pose: None,
        flinch_to: None,
        staggered: false,
        passes: None,
        sound: None,
        animation: Some(animation.to_string()),
        motion: Some(motion),
        action,
        on_enter: None,
        facing: None,
        reposition: None,
        attack_turn: None,
        speed: None,
        layers: BTreeMap::new(),
    }
}

fn edge(to: &str, when: IrNode) -> GuardedRow {
    GuardedRow {
        release_after: None,
        queue: None,
        after_moment: false,
        to: to.to_string(),
        when,
    }
}

/// Minimal authored graph for the damage-recency fact. It intentionally does
/// not reuse the shipped reference enemy: this proves a hand-authored guard
/// can observe the new input without coupling its behavior to target policy.
fn damage_recency_graph() -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "rest".to_string(),
        activities: BTreeMap::from([
            (
                "rest".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
            (
                "recent_damage".to_string(),
                authored_state("death", MotionVerb::Hold, None),
            ),
        ]),
        transitions: BTreeMap::from([(
            "rest".to_string(),
            vec![edge(
                "recent_damage",
                IrNode::Le {
                    a: Box::new(brain_input(BRAIN_TIME_SINCE_DAMAGE_MS_INPUT)),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(100.0),
                    }),
                },
            )],
        )]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    })
}

#[test]
fn time_since_damage_fact_ages_from_each_damage_chokepoint_and_clamps() {
    const DT: f32 = 0.016;
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&damage_recency_graph()),
        50.0,
    );

    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy has a brain")
            .time_since_damage_ms,
        BRAIN_NO_TARGET_DISTANCE,
        "a fresh brain has never taken damage rather than reading as a recent hit"
    );
    run_ai_tick(&mut registry, &mut runtime, DT);
    assert_eq!(enemy_state_name(&registry, enemy), "rest");
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy has a brain")
            .time_since_damage_ms,
        BRAIN_NO_TARGET_DISTANCE,
        "the never-hit sentinel stays clamped on ordinary AI ticks"
    );

    // The player-hitscan apply arm reaches the same chokepoint after resolving
    // a concrete entity impact. The weapon id is only attribution here; the
    // `WeaponImpact` is the fully resolved hitscan result this stage consumes.
    let hitscan_weapon = registry.spawn(Transform::default());
    crate::sim::apply_authorized_weapon_impact_damage(
        &mut registry,
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        hitscan_weapon,
        None,
        &crate::weapon::WeaponImpact {
            point: Vec3::ZERO,
            normal: Vec3::Y,
            target: Some(enemy),
            zone: None,
            outcome: crate::weapon::ActivationOutcome::Hit(DamagePayload {
                amount: 1.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            }),
        },
        "test.player-hitscan".to_string(),
        1.0,
    );
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy has a brain")
            .time_since_damage_ms,
        0.0,
        "a player hitscan resets recency through the weapon impact path"
    );
    run_ai_tick(&mut registry, &mut runtime, DT);
    let after_hitscan = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy has a brain")
        .time_since_damage_ms;
    assert!((after_hitscan - DT * 1000.0).abs() <= EPS);
    assert_eq!(
        enemy_state_name(&registry, enemy),
        "recent_damage",
        "the hand-authored guard sees the first post-hit AI snapshot"
    );

    // Entity contact/melee already invokes the chokepoint directly.
    assert!(apply_damage_with_context(
        &mut registry,
        enemy,
        &DamagePayload {
            amount: 1.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        },
        DamageContext::new("test.entity-melee", DamageProducer::InTick),
    ));
    run_ai_tick(&mut registry, &mut runtime, DT);
    let after_melee = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy has a brain")
        .time_since_damage_ms;
    assert!((after_melee - DT * 1000.0).abs() <= EPS);

    // The `applyDamage` reaction is the app-drain arm and must retain the same
    // reset semantics even though its later impact-policy treatment differs.
    crate::health::reactions::dispatch(
        &mut registry,
        &[enemy],
        &crate::health::reactions::ApplyDamageArgs {
            amount: 1.0,
            damage_type: None,
        },
    )
    .expect("applyDamage reaction succeeds for a health-bearing enemy");
    run_ai_tick(&mut registry, &mut runtime, DT);
    let after_script = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy has a brain")
        .time_since_damage_ms;
    assert!((after_script - DT * 1000.0).abs() <= EPS);

    let mut brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy has a brain")
        .clone();
    brain.time_since_damage_ms = BRAIN_NO_TARGET_DISTANCE - 1.0;
    registry.set_component(enemy, brain).unwrap();
    run_ai_tick(&mut registry, &mut runtime, DT);
    let clamped = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy has a brain")
        .time_since_damage_ms;
    assert_eq!(clamped, BRAIN_NO_TARGET_DISTANCE);
    run_ai_tick(&mut registry, &mut runtime, DT);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy has a brain")
            .time_since_damage_ms,
        BRAIN_NO_TARGET_DISTANCE,
        "once clamped, recency cannot increase past its never-hit sentinel"
    );
}

#[test]
fn candidate_damage_recency_matches_the_brain_fact_on_the_same_ai_tick() {
    const DT: f32 = 0.016;
    let mut graph = damage_recency_graph();
    graph.envelope.transitions.clear();
    graph
        .envelope
        .activities
        .get_mut("rest")
        .expect("fixture declares rest")
        .motion = Some(MotionVerb::ChaseTarget);
    // This predicate admits the attacker only when candidate refresh has seen
    // the post-tick recency age. If the ledger aged at the old downstream brain
    // fact site, it would still read zero here and the target would be rejected.
    graph.candidate_filter = Some(IrNode::And {
        a: Box::new(IrNode::Ge {
            a: Box::new(brain_input(CANDIDATE_DAMAGE_DEALT_TO_ME_INPUT)),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(7.0),
            }),
        }),
        b: Box::new(IrNode::Ge {
            a: Box::new(brain_input(
                CANDIDATE_TIME_SINCE_DAMAGE_FROM_CANDIDATE_INPUT,
            )),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(DT * 1000.0),
            }),
        }),
    });

    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let attacker = spawn_player(&mut registry, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );
    let mut context = DamageContext::new("test.attacker-ledger", DamageProducer::InTick);
    context.attacker = Some(attacker);
    assert!(apply_damage_with_context(
        &mut registry,
        enemy,
        &DamagePayload {
            amount: 7.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        },
        context,
    ));

    run_ai_tick(&mut registry, &mut runtime, DT);

    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy keeps its brain");
    assert_eq!(brain.acquired_target, Some(attacker));
    let attacker_record = brain
        .recent_attacker(attacker)
        .expect("attacker is retained");
    assert_eq!(brain.time_since_damage_ms, DT * 1000.0);
    assert_eq!(
        attacker_record.time_since_damage_ms,
        brain.time_since_damage_ms
    );
    assert_eq!(attacker_record.accumulated_damage, 7.0);
}

// Regression: an earlier-applied enemy's contact hit was overwritten when the
// victim's pre-hit brain snapshot was published later in the same apply pass.
#[test]
fn same_tick_contact_damage_survives_a_later_brain_outcome_publish() {
    const DT: f32 = 0.016;
    let attacker_position = Vec3::ZERO;
    let victim_position = Vec3::X;
    let mut registry = EntityRegistry::new();
    let attacker = spawn_enemy(
        &mut registry,
        attacker_position,
        BrainComponent::from_graph(&standing_attack_graph()),
        50.0,
    );
    let victim = spawn_enemy(
        &mut registry,
        victim_position,
        BrainComponent::from_graph(&damage_recency_graph()),
        50.0,
    );
    // No descriptor makes a pawn with a brain. One stands in here for any
    // target that remembers who hit it.
    registry
        .set_component(
            victim,
            PlayerMovementComponent::from_descriptor(&player_movement_descriptor()),
        )
        .unwrap();
    registry
        .entity_state_mut(victim)
        .expect("spawned victim carries entity state")
        .set(FACTION_STATE_FIELD, 0.0);

    let mut runtime = AiRuntime::deciding_every_tick();
    let events = run_ai_tick(&mut registry, &mut runtime, DT);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert!((player_hp(&registry, victim) - 42.0).abs() <= EPS);

    let damaged = registry
        .get_component::<BrainComponent>(victim)
        .expect("contact victim retains its brain");
    assert!(damaged.time_since_damage_ms.abs() <= EPS);
    assert!(damaged.damage_source_known);
    assert_eq!(damaged.last_known_target_pos, Some(attacker_position));
    assert!(
        (damaged.damage_bearing.abs() - std::f32::consts::PI).abs() <= EPS,
        "the latest hit keeps its attacker-relative bearing"
    );

    run_ai_tick(&mut registry, &mut runtime, DT);
    let next_tick = registry
        .get_component::<BrainComponent>(victim)
        .expect("contact victim retains its brain on the next tick");
    assert!((next_tick.time_since_damage_ms - DT * 1000.0).abs() <= EPS);
    assert!(next_tick.damage_source_known);
    assert_eq!(next_tick.last_known_target_pos, Some(attacker_position));
    assert_eq!(enemy_state_name(&registry, victim), "recent_damage");
    assert_eq!(enemy_acquired_target(&registry, attacker), Some(victim));
}

fn last_known_memory_graph() -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "chase".to_string(),
        activities: BTreeMap::from([(
            "chase".to_string(),
            authored_state("walk", MotionVerb::ChaseTarget, None),
        )]),
        transitions: BTreeMap::new(),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    })
}

#[test]
fn visible_target_memory_overrides_damage_seed_tracks_live_position_then_ages_and_freezes_after_los_grace()
 {
    const DT: f32 = 0.016;
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let first_position = Vec3::new(2.0, 0.0, 0.0);
    let player = spawn_player(&mut registry, first_position);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&last_known_memory_graph()),
        50.0,
    );
    let unseen_attacker_position = Vec3::new(-8.0, 0.0, 0.0);
    let unseen_attacker = registry.spawn(Transform {
        position: unseen_attacker_position,
        ..Transform::default()
    });
    let mut damage_context = DamageContext::new("test.unseen-attacker", DamageProducer::InTick);
    damage_context.attacker = Some(unseen_attacker);
    assert!(apply_damage_with_context(
        &mut registry,
        enemy,
        &DamagePayload {
            amount: 1.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        },
        damage_context,
    ));
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("enemy retains its brain")
            .last_known_target_pos,
        Some(unseen_attacker_position),
        "damage seeds an unseen attacker's position before the next AI compute pass"
    );

    run_ai_tick_with_navigation(
        &mut registry,
        &mut runtime,
        DT,
        None,
        Some(&CollisionWorld::new()),
    );
    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy retains its brain");
    assert_eq!(
        brain.last_known_target_pos,
        Some(first_position),
        "the visible selected-target cache overrides an earlier damage seed"
    );
    assert_eq!(brain.time_since_target_visible, 0.0);

    let second_position = Vec3::new(3.0, 0.0, 0.0);
    let mut transform = *registry
        .get_component::<Transform>(player)
        .expect("player carries a transform");
    transform.position = second_position;
    registry.set_component(player, transform).unwrap();
    run_ai_tick_with_navigation(
        &mut registry,
        &mut runtime,
        DT,
        None,
        Some(&CollisionWorld::new()),
    );
    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy retains its brain");
    assert_eq!(
        brain.last_known_target_pos,
        Some(second_position),
        "a visible selected target refreshes the remembered live position each tick"
    );
    assert_eq!(brain.time_since_target_visible, 0.0);

    let wall = wall_world(1.5, -1.0, 2.0);
    for _ in 0..=perception::LOS_GRACE_TICKS {
        run_ai_tick_with_navigation(&mut registry, &mut runtime, DT, None, Some(&wall));
    }
    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy retains its brain");
    assert_eq!(
        brain.last_known_target_pos,
        Some(second_position),
        "after the debounced verdict closes, memory freezes at the final visible position"
    );
    assert!((brain.time_since_target_visible - DT * 1000.0).abs() <= EPS);
    assert!(
        (distance_xz(
            Vec3::ZERO,
            brain.last_known_target_pos.expect("memory exists")
        ) - 3.0)
            .abs()
            <= EPS,
        "the remembered position remains the source of the last-known distance"
    );
}

#[test]
fn never_seen_brain_keeps_search_memory_and_timer_at_the_no_memory_sentinels() {
    const DT: f32 = 0.016;
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&last_known_memory_graph()),
        50.0,
    );

    run_ai_tick(&mut registry, &mut runtime, DT);
    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy retains its brain");
    assert_eq!(brain.last_known_target_pos, None);
    assert_eq!(brain.time_since_target_visible, BRAIN_NO_TARGET_DISTANCE);
}

/// A three-state pursuit graph over the shared `enemy_mesh` animation names:
/// `rest` (stand still) → `charge` (travel) → `strike` (contact damage), with
/// `strike` announcing its entry.
fn pursuit_graph() -> BehaviorGraphDescriptor {
    let mut strike = authored_state(
        "attack",
        MotionVerb::ChaseTarget,
        Some(ActionVerb::Attack {
            name: "attack".to_string(),
            at: None,
            at_default: false,
        }),
    );
    strike.on_enter = Some("gruntSwings".to_string());
    test_behavior_graph!({
        initial: "rest".to_string(),
        activities: BTreeMap::from([
            (
                "rest".to_string(),
                authored_state(
                    "idle",
                    MotionVerb::Hold,
                    None,
                ),
            ),
            (
                "charge".to_string(),
                authored_state(
                    "locomotion",
                    MotionVerb::ChaseTarget,
                    None,
                ),
            ),
            ("strike".to_string(), strike),
        ]),
        transitions: BTreeMap::from([
            (
                "rest".to_string(),
                vec![edge("charge", target_within(16.0))],
            ),
            (
                "charge".to_string(),
                vec![edge("strike", target_within(2.0))],
            ),
            (
                "strike".to_string(),
                vec![edge("charge", target_beyond(2.0))],
            ),
        ]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(8.0),
                max_range: Some(2.0),
                cooldown_ms: Some(1000.0),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: None,
        move_speed: 3.5,
    })
}

fn authored_brain(graph: &BehaviorGraphDescriptor, state: &str) -> BrainComponent {
    let mut brain = BrainComponent::from_graph(graph);
    assert!(brain.enter_activity_at(
        0,
        graph_activity_index(graph, state).expect("the authored graph declares the activity"),
    ));
    brain
}

#[test]
fn graph_candidate_filter_excludes_a_dead_pawn_and_acquires_a_live_one() {
    let mut graph = pursuit_graph();
    graph.candidate_filter = Some(IrNode::Select {
        cond: Box::new(IrNode::Input {
            name: "@candidate.died".into(),
            owner: None,
        }),
        a: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Bool(true),
        }),
    });
    let mut registry = EntityRegistry::new();
    let dead = spawn_player(&mut registry, Vec3::new(2.0, 0.0, 0.0));
    let live = spawn_player(&mut registry, Vec3::new(4.0, 0.0, 0.0));
    let mut dead_health = registry
        .get_component::<HealthComponent>(dead)
        .unwrap()
        .clone();
    dead_health.death_handled = true;
    registry.set_component(dead, dead_health).unwrap();
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "rest"),
        50.0,
    );
    let mut runtime = AiRuntime::deciding_every_tick();

    run_ai_tick(&mut registry, &mut runtime, 0.016);

    assert_eq!(enemy_acquired_target(&registry, enemy), Some(live));
    assert_eq!(enemy_state_name(&registry, enemy), "charge");
}

#[test]
fn death_interrupt_releases_a_latched_target_and_filter_reacquires_a_live_pawn() {
    let mut graph = pursuit_graph();
    graph.envelope.transitions.insert(
        "*".to_string(),
        vec![edge(
            "rest",
            IrNode::Input {
                name: BRAIN_TARGET_DIED_INPUT.into(),
                owner: None,
            },
        )],
    );
    graph.candidate_filter = Some(IrNode::Select {
        cond: Box::new(IrNode::Input {
            name: "@candidate.died".into(),
            owner: None,
        }),
        a: Box::new(IrNode::Const {
            value: IrValue::Bool(false),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Bool(true),
        }),
    });
    let mut registry = EntityRegistry::new();
    let dying = spawn_player(&mut registry, Vec3::new(2.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "rest"),
        50.0,
    );
    let mut runtime = AiRuntime::deciding_every_tick();

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(dying));

    // The death sweep is a separate system. Latch it between AI ticks exactly
    // as the production sweep does, then offer another live pawn.
    let mut health = registry
        .get_component::<HealthComponent>(dying)
        .unwrap()
        .clone();
    health.current = 0.0;
    health.death_handled = true;
    registry.set_component(dying, health).unwrap();
    let live = spawn_player(&mut registry, Vec3::new(3.0, 0.0, 0.0));

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&registry, enemy), "rest");
    assert_eq!(enemy_acquired_target(&registry, enemy), None);

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(live));
    assert_eq!(enemy_state_name(&registry, enemy), "charge");
}

#[test]
fn target_died_latch_becomes_visible_after_a_same_ai_tick_kill_and_sweep() {
    let observer_graph = test_behavior_graph!({
        initial: "rest".to_string(),
        activities: BTreeMap::from([
            (
                "rest".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
            (
                "watch".to_string(),
                authored_state("locomotion", MotionVerb::ChaseTarget, None),
            ),
        ]),
        transitions: BTreeMap::from([(
            "*".to_string(),
            vec![edge(
                "rest",
                IrNode::Input {
                    name: BRAIN_TARGET_DIED_INPUT.into(),
                    owner: None,
                },
            )],
        )]),
        candidate_filter: Some(IrNode::Select {
            cond: Box::new(IrNode::Input {
                name: CANDIDATE_DIED_INPUT.into(),
                owner: None,
            }),
            a: Box::new(IrNode::Const {
                value: IrValue::Bool(false),
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Bool(true),
            }),
        }),
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: 3.5,
    });
    let mut attacker_graph = pursuit_graph();
    attacker_graph.attacks.insert(
        "attack".to_string(),
        AttackParams {
            strike: None,
            sound: None,
            weapon: None,
            damage: Some(100.0),
            max_range: Some(2.0),
            cooldown_ms: Some(1000.0),
            engagement_radius: None,
            standoff_distance: None,
            queue_range: None,
            damage_type: None,
            draws: None,
            mode: None,
        },
    );

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let mut observer_brain = authored_brain(&observer_graph, "watch");
    observer_brain.acquired_target = Some(pawn);
    let observer = spawn_enemy(&mut registry, Vec3::ZERO, observer_brain, 50.0);
    let mut attacker_brain = authored_brain(&attacker_graph, "strike");
    attacker_brain.acquired_target = Some(pawn);
    spawn_enemy(&mut registry, Vec3::ZERO, attacker_brain, 50.0);
    let mut runtime = AiRuntime::deciding_every_tick();

    run_ai_tick(&mut registry, &mut runtime, 0.016);

    let health = registry.get_component::<HealthComponent>(pawn).unwrap();
    assert_eq!(health.current, 0.0, "the other enemy killed the pawn");
    assert!(
        !health.death_handled,
        "damage in the AI apply pass does not preempt the later death sweep"
    );
    assert_eq!(
        enemy_state_name(&registry, observer),
        "watch",
        "all brains read targetDied=false during the compute pass before damage lands"
    );

    crate::scripting_systems::health::sweep_deaths_for_test(&mut registry);
    assert!(
        registry
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .death_handled,
        "the death sweep commits the latch between AI ticks"
    );

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&registry, observer), "rest");
    assert_eq!(enemy_acquired_target(&registry, observer), None);
}

fn enemy_time_in_activity(reg: &EntityRegistry, enemy: EntityId) -> f32 {
    reg.get_component::<BrainComponent>(enemy)
        .unwrap()
        .activity_timer(0)
        .unwrap()
}

// An entered activity is an emission even with no `onEnter`: it fires no
// reaction, but its path names the activity whose entry sound plays.
#[test]
fn entering_an_activity_without_on_enter_emits_its_path_and_no_address() {
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut graph = pursuit_graph();
    graph
        .envelope
        .activities
        .get_mut("strike")
        .expect("strike is declared")
        .on_enter = None;
    spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );
    let tick = |reg: &mut EntityRegistry, runtime: &mut AiRuntime| {
        run_ai_tick_with_navigation_and_impact(
            reg,
            runtime,
            0.016,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &FactionRegistry::default(),
                faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        )
    };

    tick(&mut reg, &mut runtime); // initial seating, then charge
    let entered = tick(&mut reg, &mut runtime);
    assert_eq!(enemy_state_name(&reg, enemy), "strike");
    let entry = entered
        .events
        .iter()
        .find(|emission| matches!(emission.cue, postretro_entities::AiCue::Entered { .. }))
        .expect("entering strike is an emission");
    assert_eq!(entry.address, None, "no onEnter, so no reaction fires");
    let postretro_entities::AiCue::Entered { graph, path } = &entry.cue else {
        unreachable!();
    };
    let (name, _) = postretro_entities::components::brain::activity_at_path(graph, path)
        .expect("the path resolves in the emitted graph");
    assert_eq!(name, "strike");
    assert_eq!(event_addresses(&entered.events), vec![ENEMY_ATTACK_EVENT]);
}

#[test]
fn an_authored_graph_walks_its_states_and_raises_the_entered_state_on_enter() {
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut graph = pursuit_graph();
    graph
        .envelope
        .activities
        .get_mut("rest")
        .expect("rest is declared")
        .on_enter = Some("initialRest".to_string());

    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );

    // Regression: fresh seating does not latch guard evaluation off. The
    // initial activity remains event-silent even when its first edge fires.
    let first = run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "charge");
    assert!(
        first.is_empty(),
        "initial seating drives presentation but does not emit onEnter"
    );
    assert_eq!(enemy_animation(&reg, enemy), "idle", "stopped travel rests");

    let second = run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "strike");
    assert_eq!(
        second,
        vec![
            Cow::Owned("gruntSwings".to_string()),
            Cow::Borrowed(ENEMY_ATTACK_EVENT),
        ],
        "the entry event precedes the action the entered state takes"
    );
    assert_eq!(player_hp(&reg, pawn), 92.0);
    assert_eq!(
        enemy_animation(&reg, enemy),
        "attack",
        "an acting state keeps its own animation at a standstill"
    );

    // Entering is what raises `on_enter`: staying does not re-raise it.
    let third = run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "strike");
    assert!(
        third.is_empty(),
        "no re-entry, no event, no in-cooldown swing"
    );
}

#[test]
fn an_aggro_gate_reseat_emits_the_initial_leaf_on_enter() {
    let mut graph = pursuit_graph();
    graph
        .envelope
        .activities
        .get_mut("rest")
        .expect("rest is declared")
        .on_enter = Some("stoodDown".to_string());
    let mut brain = authored_brain(&graph, "charge");
    let _ = brain.take_entry_pending();
    let _ = brain.take_entry_event_pending();
    brain.aggro_armed = false;

    let mut reg = EntityRegistry::new();
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    let events = run_ai_tick(&mut reg, &mut AiRuntime::deciding_every_tick(), 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), "rest");
    assert_eq!(
        events,
        vec![Cow::<'static, str>::Owned("stoodDown".to_string())]
    );
}

// Regression: a same-tick child transition replaced the fresh parent's pending
// entry depth, dropping its offense action before the action pass could see it.
#[test]
fn an_immediate_child_transition_preserves_a_fresh_parent_selector_action_once() {
    let phase = BehaviorGraphEnvelope {
        rest_exits: Default::default(),
        initial: "first".to_string(),
        activities: BTreeMap::from([
            (
                "first".to_string(),
                BehaviorActivityDescriptor {
                    pose: None,
                    flinch_to: None,
                    staggered: false,
                    passes: None,
                    sound: None,
                    animation: Some("idle".to_string()),
                    motion: None,
                    action: None,
                    on_enter: None,
                    facing: None,
                    reposition: None,
                    attack_turn: None,
                    speed: None,
                    layers: BTreeMap::new(),
                },
            ),
            (
                "second".to_string(),
                BehaviorActivityDescriptor {
                    pose: None,
                    flinch_to: None,
                    staggered: false,
                    passes: None,
                    sound: None,
                    animation: Some("idle".to_string()),
                    motion: None,
                    action: None,
                    on_enter: Some("secondEntered".to_string()),
                    facing: None,
                    reposition: None,
                    attack_turn: None,
                    speed: None,
                    layers: BTreeMap::new(),
                },
            ),
        ]),
        transitions: BTreeMap::from([(
            "first".to_string(),
            vec![edge(
                "second",
                IrNode::Const {
                    value: IrValue::Bool(true),
                },
            )],
        )]),
    };
    let offense =
        BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(BehaviorSelectorRow {
            when: None,
            motion: None,
            action: Some(ActionVerb::Attack {
                name: "attack".to_string(),
                at: None,
                at_default: false,
            }),
        })]);
    let graph = test_behavior_graph!({
        initial: "engage".to_string(),
        activities: BTreeMap::from([(
            "engage".to_string(),
            BehaviorActivityDescriptor {
                pose: None,
                flinch_to: None,
                staggered: false,
                passes: None,
                sound: None,
                animation: Some("idle".to_string()),
                motion: None,
                action: None,
                on_enter: None,
                facing: None,
                reposition: None,
                attack_turn: None,
                speed: None,
                layers: BTreeMap::from([
                    ("offense".to_string(), offense),
                    ("phase".to_string(), BehaviorLayerDescriptor::Graph(phase)),
                ]),
            },
        )]),
        transitions: BTreeMap::new(),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(8.0),
                max_range: Some(2.0),
                cooldown_ms: Some(0.0),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: None,
        move_speed: 3.5,
    });

    let mut reg = EntityRegistry::new();
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );
    let mut runtime = AiRuntime::deciding_every_tick();

    let first = run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        first,
        vec![
            Cow::Owned("secondEntered".to_string()),
            Cow::Borrowed(ENEMY_ATTACK_EVENT),
        ],
        "the child onEnter precedes the fresh parent's one entry action"
    );
    assert_eq!(player_hp(&reg, pawn), 92.0);
    assert_eq!(enemy_state_path(&reg, enemy), "engage/phase/second");

    let second = run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert!(second.is_empty());
    assert_eq!(enemy_state_path(&reg, enemy), "engage/phase/second");
    assert_eq!(
        player_hp(&reg, pawn),
        92.0,
        "the child entry does not count as re-entering the parent offense selector"
    );
}

// Regression: restored paths were checked only at the root, so an over-cap
// length could panic and a stale child beneath a root leaf survived until a
// later walker failed.
#[test]
fn malformed_restored_paths_reseat_before_any_ai_consumer_walks_them() {
    fn restored_with_path(
        graph: &BehaviorGraphDescriptor,
        len: usize,
        path: [usize; postretro_foundation::MAX_BEHAVIOR_NESTING_DEPTH],
    ) -> BrainComponent {
        let mut value = serde_json::to_value(BrainComponent::from_graph(graph)).unwrap();
        let object = value
            .as_object_mut()
            .expect("brain serializes as an object");
        object.insert(
            "active_activity_path_len".to_string(),
            serde_json::json!(len),
        );
        object.insert(
            "active_activity_path".to_string(),
            serde_json::to_value(path).unwrap(),
        );
        object.insert("entry_pending".to_string(), serde_json::json!(false));
        object.insert("entry_event_pending".to_string(), serde_json::json!(false));
        serde_json::from_value(value).expect("host-only persisted brain decodes")
    }

    let graph = pursuit_graph();
    let rest = graph_activity_index(&graph, "rest").unwrap();
    let mut stale_nested = [0; postretro_foundation::MAX_BEHAVIOR_NESTING_DEPTH];
    stale_nested[0] = rest;
    stale_nested[1] = 0;

    let mut reg = EntityRegistry::new();
    let too_long = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        restored_with_path(&graph, usize::MAX, stale_nested),
        50.0,
    );
    let stale_child = spawn_enemy(
        &mut reg,
        Vec3::new(0.0, 0.0, 1.0),
        restored_with_path(&graph, 2, stale_nested),
        50.0,
    );

    run_ai_tick(&mut reg, &mut AiRuntime::deciding_every_tick(), 0.016);

    for enemy in [too_long, stale_child] {
        let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
        assert!(brain.has_valid_active_path());
        assert_eq!(brain.active_path_names(), ["rest"]);
        assert_eq!(brain.activity_timer(0), Some(0.0));
    }
}

#[test]
fn a_guard_fires_mid_attack_cooldown_and_mid_one_shot_clip() {
    // Interruptible by default: nothing an enemy is doing — a one-shot attack
    // clip, an armed cooldown — defers guard evaluation to a later tick.
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let graph = pursuit_graph();

    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "strike"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "strike");
    assert!(
        reg.get_component::<BrainComponent>(enemy)
            .unwrap()
            .attack_cooldown_remaining_ms
            .get("attack")
            .copied()
            .unwrap_or(0.0)
            > 900.0,
        "the swing armed a full cooldown"
    );
    // Stage the one-shot swing clip as the live animation: the brain was seeded
    // straight into `strike`, so no entry switch requested it.
    set_enemy_animation(&mut reg, enemy, "attack");

    // The pawn steps out of contact range with ~984ms of cooldown left and the
    // one-shot clip still on screen.
    let mut transform = *reg.get_component::<Transform>(pawn).unwrap();
    transform.position = Vec3::new(6.0, 0.0, 0.0);
    reg.set_component(pawn, transform).unwrap();

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "charge",
        "the exit guard fires on the tick it becomes true, not after the cooldown"
    );
}

#[test]
fn a_time_in_activity_guard_exits_on_the_first_tick_the_window_elapses() {
    const WINDOW_MS: f32 = 500.0;
    const TICK_DT: f32 = 0.016;

    let graph = test_behavior_graph!({
        initial: "rest".to_string(),
        activities: BTreeMap::from([
            (
                "rest".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
            (
                "commit".to_string(),
                authored_state("attack", MotionVerb::Freeze, None),
            ),
        ]),
        transitions: BTreeMap::from([
            (
                "rest".to_string(),
                vec![edge("commit", target_within(16.0))],
            ),
            (
                "commit".to_string(),
                vec![edge(
                    "rest",
                    IrNode::Ge {
                        a: Box::new(brain_input(BRAIN_TIME_IN_ACTIVITY_MS_INPUT)),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(WINDOW_MS),
                        }),
                    },
                )],
            ),
        ]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: 3.5,
    });

    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, TICK_DT);
    assert_eq!(
        enemy_state_name(&reg, enemy),
        "commit",
        "fresh seating still evaluates a true guard on its first armed tick"
    );
    assert_eq!(
        enemy_time_in_activity(&reg, enemy),
        0.0,
        "entering a state restarts its clock"
    );

    // The window is a whole number of ticks plus a remainder, so the exit lands
    // on the first tick whose accrued time reaches it — never before.
    let ticks_to_elapse = (WINDOW_MS / (TICK_DT * 1000.0)).ceil() as u32;
    for tick in 1..ticks_to_elapse {
        run_ai_tick(&mut reg, &mut runtime, TICK_DT);
        assert_eq!(
            enemy_state_name(&reg, enemy),
            "commit",
            "the commitment window still holds at tick {tick}"
        );
    }
    run_ai_tick(&mut reg, &mut runtime, TICK_DT);
    assert_eq!(
        enemy_state_name(&reg, enemy),
        "rest",
        "the exit fires on the first tick the window elapses"
    );
}

/// A graph whose `rest` activity has a source-keyed edge that is true whenever
/// the listed wildcard rows are, so precedence is observable in one tick.
fn interrupt_graph(wildcard_rows: Vec<GuardedRow>) -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "rest".to_string(),
        activities: BTreeMap::from([
            (
                "rest".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
            (
                "charge".to_string(),
                authored_state("locomotion", MotionVerb::ChaseTarget, None),
            ),
            (
                "flee".to_string(),
                authored_state("death", MotionVerb::Hold, None),
            ),
            (
                "panic".to_string(),
                authored_state("attack", MotionVerb::Freeze, None),
            ),
        ]),
        transitions: BTreeMap::from([
            (
                "rest".to_string(),
                vec![edge("charge", target_within(16.0))],
            ),
            ("*".to_string(), wildcard_rows),
        ]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: 3.5,
    })
}

#[test]
fn an_interrupt_wins_over_a_simultaneously_true_state_local_edge_in_declaration_order() {
    let graph = interrupt_graph(vec![
        edge("flee", target_within(16.0)),
        edge("panic", target_within(16.0)),
    ]);
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "flee",
        "wildcard rows precede the active activity's own rows, and the first \
         declared wildcard row wins"
    );
}

#[test]
fn an_interrupt_fires_from_any_state() {
    // The same interrupt set, entered from a state that declares no edges at
    // all: any-state means any state.
    let graph = interrupt_graph(vec![edge("panic", target_within(16.0))]);
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "charge"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), "panic");
}

#[test]
fn a_self_targeting_interrupt_is_skipped_rather_than_re_entering_its_own_state() {
    let graph = interrupt_graph(vec![edge("rest", target_within(16.0))]);
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "charge",
        "a wildcard row back into the active activity is skipped, so the \
         source-keyed row behind it still decides the tick"
    );
}

#[test]
fn a_closed_aggro_gate_forces_an_authored_graph_to_its_initial_state() {
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let graph = pursuit_graph();

    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "charge");
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination
    );

    set_enemy_aggro_armed(&mut reg, enemy, false);
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        graph.envelope.initial,
        "a closed gate stands the brain down to its authored initial state"
    );
    assert_eq!(enemy_acquired_target(&reg, enemy), None);
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "standing down clears steering"
    );

    set_enemy_aggro_armed(&mut reg, enemy, true);
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "charge",
        "re-arming resumes ordinary evaluation"
    );
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination
    );
}

#[test]
fn an_authored_state_with_an_undeclared_animation_keeps_the_prior_one() {
    let mut graph = pursuit_graph();
    graph
        .envelope
        .activities
        .get_mut("charge")
        .unwrap()
        .animation = Some("sprint".to_string());

    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);
    set_enemy_animation(&mut reg, enemy, "death");
    // Moving, so the travel animation is requested rather than the rest
    // substitution — the unresolvable name is what the tick tries to switch to.
    set_agent_velocity(&mut reg, enemy, Vec3::new(3.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), "charge");
    assert_eq!(
        enemy_animation(&reg, enemy),
        "death",
        "an undeclared animation name keeps the prior animation"
    );
    assert!(runtime.warned.contains("anim:sprint"));

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        runtime
            .warned
            .iter()
            .filter(|key| *key == "anim:sprint")
            .count(),
        1,
        "warned once per distinct name"
    );
}

#[test]
fn standing_down_clears_steering_even_when_the_initial_state_chases() {
    // The engine floor clears steering outright when it forces the resting
    // state: with no target to pursue, the resting state's motion verb has
    // nothing to act on.
    let mut graph = pursuit_graph();
    graph.envelope.initial = "charge".to_string();

    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "charge"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination
    );

    set_enemy_aggro_armed(&mut reg, enemy, false);
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), "charge");
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "a closed gate clears steering regardless of the resting state's verb"
    );
}

/// A chase-then-petrify graph: `charge` pursues, and a per-entity `halt` field
/// drops it into a `freeze` state that declares no exits. `stop` takes no action
/// and does not chase, so entering it also releases the enemy's combat slot.
fn petrifying_graph() -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "charge".to_string(),
        activities: BTreeMap::from([
            (
                "charge".to_string(),
                authored_state(
                    "locomotion",
                    MotionVerb::ChaseTarget,
                    None,
                ),
            ),
            (
                "stop".to_string(),
                authored_state("death", MotionVerb::Freeze, None),
            ),
        ]),
        transitions: BTreeMap::from([(
            "charge".to_string(),
            vec![edge(
                "stop",
                IrNode::Ge {
                    a: Box::new(brain_input("@state.halt")),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(1.0),
                    }),
                },
            )],
        )]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: 3.5,
    })
}

#[test]
fn entering_a_freeze_state_stops_path_following_and_releases_the_combat_slot() {
    // `freeze` touches steering exactly once, on ENTRY. Without that clear, a
    // `set_destination` that deliberately preserves the existing path would keep
    // walking the agent into ground it has just surrendered to the slot solver.
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();

    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let behavior = petrifying_graph();
    let player_pos = Vec3::new(20.0, chaser_rest_y(), 20.0);
    spawn_player(&mut reg, player_pos);
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::new(14.0, chaser_rest_y(), 20.0),
        authored_brain(&behavior, "charge"),
        50.0,
    );

    // Actively chasing: a destination is issued and a combat slot is claimed.
    run_ai_tick_with_navigation(&mut reg, &mut runtime, STEER_DT, Some(&graph), Some(&world));
    assert_eq!(enemy_state_name(&reg, enemy), "charge");
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "the chasing state steers before the freeze",
    );
    assert!(
        enemy_combat_slot(&reg, enemy).is_some(),
        "an engaged chaser claims a slot around its target",
    );

    // The transition into the freeze state.
    reg.entity_state_mut(enemy)
        .expect("spawn seeds entity state")
        .set("halt", 1.0);
    run_ai_tick_with_navigation(&mut reg, &mut runtime, STEER_DT, Some(&graph), Some(&world));

    assert_eq!(enemy_state_name(&reg, enemy), "stop");
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "entering a freeze state stops path-following",
    );
    assert_eq!(
        enemy_combat_slot(&reg, enemy),
        None,
        "a frozen enemy is no longer engaged, so its slot is surrendered",
    );
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        None,
        "and it no longer holds the pawn it was chasing",
    );

    // ...and touches nothing thereafter. A destination written by something else
    // (a scripted mover, a death slide) must survive: the clear is on entry, not
    // per tick.
    agent_steering::set_destination(&mut reg, enemy, Vec3::new(24.0, chaser_rest_y(), 20.0));
    run_ai_tick_with_navigation(&mut reg, &mut runtime, STEER_DT, Some(&graph), Some(&world));

    assert_eq!(enemy_state_name(&reg, enemy), "stop");
    assert!(
        agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "a settled freeze state leaves steering alone — the clear fires on entry only",
    );
}

// ---------------------------------------------------------------------------
// Acceptance: the shipped direct-graph reference enemy
//
// `sdk/behaviors/reference/entities.{ts,luau}` ships the reference enemy as an
// explicit `components.behavior` graph. These restate its graph in Rust and
// pin the direct authoring against the shipped Luau source.
// ---------------------------------------------------------------------------

/// The pre-statechart reference policy, restated with recursive activities and
/// source-keyed rows: the same phases, the same
/// declaration order, and the same guards `sdk/behaviors/reference/entities.ts`
/// builds through `runtime.select` / `runtime.le` / `runtime.gt` over `brain.*`.
///
/// Detection is conjoined with `@brain.acquisitionDue` (the IR has no `and`
/// opcode, so conjunction is `select(cond, inner, false)`). The ordered
/// interrupts stand down into the active untargeted patrol, first for target
/// loss and then for a retained target that turns friendly. The transient idle
/// initial state supplies the rest pose before handing off to patrol. Alert
/// routes to the short jab before the long slam when both distance guards are
/// true; either attack enters the authored anchor-distance retreat, whose only
/// local exit resumes the ping-pong patrol.
///
/// This is the source-shape oracle, so a drifted transcription would assert
/// nothing —
/// [`the_reference_oracle_matches_the_shipped_authored_graph`] pins it against
/// the shipped Luau source so the drift cannot happen silently.
fn legacy_reference_behavior_graph() -> BehaviorGraphDescriptor {
    const DETECTION_RANGE: f32 = 16.0;
    const JAB_RANGE: f32 = 2.0;
    const SLAM_RANGE: f32 = 3.5;
    const LEASH_RANGE: f32 = 100.0;
    const RETURN_ARRIVAL_EPSILON: f32 = 1.0;
    test_behavior_graph!({
        initial: "idle".to_string(),
        activities: BTreeMap::from([
            (
                "idle".to_string(),
                authored_state(
                    "idle",
                    MotionVerb::Hold,
                    None,
                ),
            ),
            (
                "patrol".to_string(),
                authored_state(
                    "walk",
                    MotionVerb::Patrol,
                    None,
                ),
            ),
            (
                "alert".to_string(),
                authored_state(
                    "walk",
                    MotionVerb::ChaseTarget,
                    None,
                ),
            ),
            (
                "attack_jab".to_string(),
                authored_state(
                    "attack_jab",
                    MotionVerb::ChaseTarget,
                    Some(ActionVerb::attack("jab")),
                ),
            ),
            (
                "attack_slam".to_string(),
                authored_state(
                    "attack_slam",
                    MotionVerb::ChaseTarget,
                    Some(ActionVerb::attack("slam")),
                ),
            ),
            (
                "retreat".to_string(),
                authored_state(
                    "walk",
                    MotionVerb::MoveToAnchor,
                    None,
                ),
            ),
        ]),
        // This order is author-visible policy: target loss must precede the
        // untargeted-or-friendly polarity of targetHostile, and both must land
        // on the active untargeted resting state.
        transitions: BTreeMap::from([
            (
                "idle".to_string(),
                vec![edge(
                    "patrol",
                    IrNode::Const {
                        value: IrValue::Bool(true),
                    },
                )],
            ),
            (
                "patrol".to_string(),
                vec![edge(
                    "alert",
                    when_acquisition_due(target_within(DETECTION_RANGE)),
                )],
            ),
            (
                "alert".to_string(),
                vec![
                    edge("retreat", anchor_beyond(LEASH_RANGE)),
                    edge("attack_jab", target_within(JAB_RANGE)),
                    edge("attack_slam", target_within(SLAM_RANGE)),
                ],
            ),
            (
                "attack_jab".to_string(),
                vec![
                    edge("retreat", anchor_beyond(LEASH_RANGE)),
                    edge("alert", target_beyond(JAB_RANGE)),
                ],
            ),
            (
                "attack_slam".to_string(),
                vec![
                    edge("retreat", anchor_beyond(LEASH_RANGE)),
                    edge("attack_jab", target_within(JAB_RANGE)),
                    edge("alert", target_beyond(SLAM_RANGE)),
                ],
            ),
            (
                "retreat".to_string(),
                vec![edge("patrol", anchor_within(RETURN_ARRIVAL_EPSILON))],
            ),
            (
                "*".to_string(),
                vec![
                    edge("patrol", target_lost()),
                    edge("patrol", target_is_not_hostile()),
                ],
            ),
        ]),
        candidate_filter: None,
        retaliation: None,
        patrol: Some(PatrolDescriptor {
            points: vec![[0.0, 0.0], [6.0, 0.0], [6.0, 6.0]],
            mode: PatrolMode::PingPong,
        }),
        attacks: BTreeMap::from([
            (
                "jab".to_string(),
                AttackParams {
                    strike: None,
                    sound: None,
                    weapon: None,
                    damage: Some(8.0),
                    max_range: Some(JAB_RANGE),
                    cooldown_ms: Some(1200.0),
                    engagement_radius: None,
                    standoff_distance: None,
                    queue_range: None,
                    damage_type: None,
                    draws: None,
                    mode: None,
                },
            ),
            (
                "slam".to_string(),
                AttackParams {
                    strike: None,
                    sound: None,
                    weapon: None,
                    damage: Some(14.0),
                    max_range: Some(SLAM_RANGE),
                    cooldown_ms: Some(1800.0),
                    engagement_radius: Some(SLAM_RANGE),
                    standoff_distance: None,
                    queue_range: None,
                    damage_type: None,
                    draws: None,
                    mode: None,
                },
            ),
        ]),
        engagement_radius: Some(JAB_RANGE),
        move_speed: 3.0,
    })
}

/// AC2 deliberately traces the pre-existing, single-entry cadence. The full
/// shipped graph above has a slam too; removing it here keeps the new attack
/// from accidentally changing the original jab's numeric trace.
fn reference_single_attack_graph() -> BehaviorGraphDescriptor {
    let mut graph = legacy_reference_behavior_graph();
    graph.attacks.remove("slam");
    graph.envelope.activities.remove("attack_slam");
    graph.envelope.transitions.insert(
        "alert".to_string(),
        vec![
            edge("retreat", anchor_beyond(100.0)),
            edge("attack_jab", target_within(2.0)),
        ],
    );
    graph
}

/// The recursive dev reference enemy, hand-transcribed from
/// `content/dev/scripts/reference-enemy.{ts,luau}` and lowered by hand from
/// the stance rules (`entity_model.md` §7c, Stances and attacks): each rest
/// leads with its `breakOn` row, then its authored rows, a row to an attack
/// queued and aimed at the attack's hold; each hold breaks, falls back to its
/// rest without its turn, and releases after its drawn time; each release
/// waits on its moment; each recover enters the attack's ending stance. The
/// twin parser guard and the Luau oracle below keep this executable fixture
/// honest.
fn reference_behavior_graph() -> BehaviorGraphDescriptor {
    use postretro_foundation::attack_budget::TokenDraw;
    use postretro_foundation::stance_defaults::DEFAULT_RECOVERY_MS;
    use postretro_foundation::{
        ATTACK_TURN_HELD_INPUT_PREFIX, BRAIN_ACTIVITY_ROLL_INPUT, BRAIN_ANIMATION_DONE_INPUT,
        BRAIN_DAMAGE_IN_ACTIVITY_INPUT,
    };

    const DETECTION_RANGE: f32 = 16.0;
    const ALERT_MS: f32 = 4000.0;
    const SEARCH_AFTER_MS: f32 = 800.0;
    const ARRIVE: f32 = 1.0;
    const HALF_PI: f32 = std::f32::consts::FRAC_PI_2;
    const STARTLE_MS: f32 = 200.0;
    const JAB_RANGE: f32 = 2.0;
    const LUNGE_RANGE: f32 = 3.0;
    const SLAM_RANGE: f32 = 3.5;
    const CHARGE_REACH: f32 = 2.5;
    const CLOSE_STANDOFF: f32 = 1.5;
    const LEASH_RANGE: f32 = 100.0;
    const RETURN_ARRIVAL_EPSILON: f32 = 1.0;
    const STROLL: f32 = 0.4;
    const OVERHEAD_SHARE: f32 = 0.4;
    const BELLOW_FROM: f32 = 0.85;
    const SLAM_SHARE: f32 = 0.5;
    const OVERHEAD_WAIT_MS: f32 = 3000.0;
    const COCK_WAIT_MS: f32 = 2000.0;
    const BELLOW_WAIT_MS: f32 = 2500.0;
    const COIL_MS: f32 = 500.0;
    const FLINCH_MS: f32 = 700.0;
    const CHARGE_MS: f32 = 1200.0;
    const CHARGE_RECOVER_MS: f32 = 500.0;
    const LEAP_QUEUE_RANGE: f32 = 50.0;
    const LEAP_MAX_SPEED: f32 = 14.0;
    const LEAP_SHARE: f32 = 0.25;
    const FLURRY_FROM: f32 = 0.65;
    const PRESS_BELLOW_FROM: f32 = 0.75;
    const PRESS_FLURRY_FROM: f32 = 0.4;
    const PRESS_STALL_MS: f32 = 3000.0;
    const CROUCH_WAIT_MS: f32 = 3000.0;
    const COMBO_RECOVER_MS: f32 = 400.0;
    const LEAP_RECOVER_MS: f32 = 600.0;

    let number = |value: f32| {
        Box::new(IrNode::Const {
            value: IrValue::Number(value),
        })
    };
    let always = || IrNode::Const {
        value: IrValue::Bool(true),
    };
    let and = |a: IrNode, b: IrNode| IrNode::And {
        a: Box::new(a),
        b: Box::new(b),
    };
    let at_least = |input: &str, value: f32| IrNode::Ge {
        a: Box::new(brain_input(input)),
        b: number(value),
    };
    let in_activity_ms = |ms: f32| at_least(BRAIN_TIME_IN_ACTIVITY_MS_INPUT, ms);
    let roll_below = |share: f32| IrNode::Lt {
        a: Box::new(brain_input(BRAIN_ACTIVITY_ROLL_INPUT)),
        b: number(share),
    };
    let roll_from = |share: f32| at_least(BRAIN_ACTIVITY_ROLL_INPUT, share);

    // A plain activity of the offense level, and a lowered one: every rest,
    // hold, release and recover stands its ground unless its release moves.
    let activity = |animation: &str, motion: Option<MotionVerb>| BehaviorActivityDescriptor {
        pose: None,
        flinch_to: None,
        staggered: false,
        passes: None,
        sound: None,
        animation: Some(animation.to_string()),
        motion,
        action: None,
        on_enter: None,
        facing: None,
        reposition: None,
        attack_turn: None,
        speed: None,
        layers: BTreeMap::new(),
    };
    let rest = |animation: &str, stance: &str, sound: &str| BehaviorActivityDescriptor {
        pose: Some(stance.to_string()),
        sound: Some(sound.to_string()),
        ..activity(animation, Some(MotionVerb::Hold))
    };
    let hold = |animation: &str, stance: &str, attack: &str| BehaviorActivityDescriptor {
        pose: Some(stance.to_string()),
        attack_turn: Some(attack.to_string()),
        ..activity(animation, Some(MotionVerb::Hold))
    };
    // Slam, lunge and jab name no `at`: lowering defaults it to `hit`.
    let release = |animation: &str, attack: &str, ending: &str| BehaviorActivityDescriptor {
        action: Some(ActionVerb::Attack {
            name: attack.to_string(),
            at: Some("hit".to_string()),
            at_default: true,
        }),
        attack_turn: Some(attack.to_string()),
        flinch_to: Some(ending.to_string()),
        staggered: false,
        passes: None,
        ..activity(animation, Some(MotionVerb::Hold))
    };
    let recover = |animation: &str, attack: &str, ending: &str| BehaviorActivityDescriptor {
        attack_turn: Some(attack.to_string()),
        flinch_to: Some(ending.to_string()),
        staggered: false,
        passes: None,
        ..activity(animation, Some(MotionVerb::Hold))
    };

    let break_row = |damage: f32| edge("flinch", at_least(BRAIN_DAMAGE_IN_ACTIVITY_INPUT, damage));
    let queued = |hold: &str, attack: &str, when: IrNode| GuardedRow {
        queue: Some(attack.to_string()),
        ..edge(hold, when)
    };
    // A hold's rows: its stance's break, back to the rest without the turn,
    // and the release once the pose has lasted its drawn time.
    let hold_rows = |stance: &str, attack: &str, damage: f32, hold_ms: [f32; 2]| {
        vec![
            break_row(damage),
            edge(
                stance,
                IrNode::Not {
                    x: Box::new(brain_input(&format!(
                        "{ATTACK_TURN_HELD_INPUT_PREFIX}{attack}"
                    ))),
                },
            ),
            GuardedRow {
                release_after: Some(hold_ms),
                ..edge(&format!("{attack}_release"), always())
            },
        ]
    };
    let after_moment = |attack: &str, when: IrNode| {
        vec![GuardedRow {
            after_moment: true,
            ..edge(&format!("{attack}_recover"), when)
        }]
    };
    // The default recover: its clip plays through, or the default duration.
    let default_recover = |ending: &str| {
        vec![edge(
            ending,
            IrNode::Or {
                a: Box::new(brain_input(BRAIN_ANIMATION_DONE_INPUT)),
                b: Box::new(in_activity_ms(DEFAULT_RECOVERY_MS)),
            },
        )]
    };

    const OVERHEAD_HOLD: [f32; 2] = [500.0, 1100.0];
    const COCK_HOLD: [f32; 2] = [400.0, 800.0];
    const BELLOW_HOLD: [f32; 2] = [800.0, 1400.0];
    // The combo's tell holds exactly 2,000 ms, the leap's exactly 666 ms.
    const FLURRY_HOLD: [f32; 2] = [2000.0, 2000.0];
    const CROUCH_HOLD: [f32; 2] = [666.0, 666.0];
    const OVERHEAD_BREAK: f32 = 30.0;
    const COCK_BREAK: f32 = 20.0;
    const BELLOW_BREAK: f32 = 40.0;
    const FLURRY_BREAK: f32 = 20.0;
    const CROUCH_BREAK: f32 = 30.0;

    let mut charge_release = BehaviorActivityDescriptor {
        // `at: false`: the charge's contact fires on reach.
        action: Some(ActionVerb::Attack {
            name: "charge".to_string(),
            at: None,
            at_default: false,
        }),
        ..release("run", "charge", "cock")
    };
    charge_release.motion = Some(MotionVerb::ChaseTarget);
    charge_release.speed = Some(2.0);
    // `repeat: 3`: three passes of the looping `jab_combo`, a jab at each.
    let combo_release = BehaviorActivityDescriptor {
        passes: Some(3),
        ..release("jab_combo", "combo", "coil")
    };
    // The leap flies to the spot it fixes on takeoff, landing at its jump
    // attack's `hit`, at up to 14x its pace.
    let leap_release = BehaviorActivityDescriptor {
        motion: Some(MotionVerb::Leap),
        speed: Some(LEAP_MAX_SPEED),
        ..release("leap_strike", "leap", "coil")
    };

    let move_selector = BehaviorLayerDescriptor::Selector(vec![
        BehaviorSelectorEntry::Row(BehaviorSelectorRow {
            when: Some(target_within(JAB_RANGE)),
            motion: Some(MotionVerb::Hold),
            action: None,
        }),
        BehaviorSelectorEntry::Motion(MotionVerb::ChaseTarget),
    ]);
    // Authored rest exits in source order, without the generated breakOn
    // flinch rows. Keep this independent transcription beside the oracle.
    let exits = |targets: &[&str]| targets.iter().map(|target| (*target).to_string()).collect();
    let offense = BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
        rest_exits: BTreeMap::from([
            (
                "overhead".to_string(),
                exits(&["slam_overhead", "lunge_overhead", "approach", "approach"]),
            ),
            (
                "cock".to_string(),
                exits(&["jab_cock", "approach", "approach"]),
            ),
            ("bellow".to_string(), exits(&["charge_bellow", "approach"])),
            (
                "flurry".to_string(),
                exits(&["combo_flurry", "approach", "approach"]),
            ),
            (
                "crouch".to_string(),
                exits(&["leap_crouch", "approach", "approach"]),
            ),
            ("coil".to_string(), exits(&["approach"])),
        ]),
        initial: "approach".to_string(),
        activities: BTreeMap::from([
            ("approach".to_string(), activity("run", None)),
            ("press".to_string(), activity("run", None)),
            (
                "flinch".to_string(),
                activity("flinch", Some(MotionVerb::Hold)),
            ),
            // Rests.
            (
                "overhead".to_string(),
                rest("smash_windup", "overhead", "fixtures/jump"),
            ),
            (
                "coil".to_string(),
                rest("swipe_windup", "coil", "fixtures/land"),
            ),
            (
                "cock".to_string(),
                rest("punch_windup", "cock", "fixtures/bite"),
            ),
            (
                "bellow".to_string(),
                rest("roar", "bellow", "fixtures/growl"),
            ),
            (
                "flurry".to_string(),
                rest("punch_windup", "flurry", "fixtures/pellet_hit"),
            ),
            (
                "crouch".to_string(),
                rest("smash_windup", "crouch", "fixtures/jump"),
            ),
            // Strikes: hold, release, recover.
            (
                "slam_overhead".to_string(),
                hold("smash_windup", "overhead", "slam"),
            ),
            (
                "slam_release".to_string(),
                release("smash_strike", "slam", "coil"),
            ),
            (
                "slam_recover".to_string(),
                recover("smash_strike", "slam", "coil"),
            ),
            (
                "lunge_overhead".to_string(),
                hold("smash_windup", "overhead", "lunge"),
            ),
            (
                "lunge_release".to_string(),
                release("swipe_strike", "lunge", "cock"),
            ),
            (
                "lunge_recover".to_string(),
                recover("swipe_strike", "lunge", "cock"),
            ),
            ("jab_cock".to_string(), hold("punch_windup", "cock", "jab")),
            (
                "jab_release".to_string(),
                release("punch_strike", "jab", "overhead"),
            ),
            (
                "jab_recover".to_string(),
                recover("punch_strike", "jab", "overhead"),
            ),
            (
                "charge_bellow".to_string(),
                hold("roar", "bellow", "charge"),
            ),
            ("charge_release".to_string(), charge_release),
            (
                "charge_recover".to_string(),
                recover("idle", "charge", "cock"),
            ),
            (
                "combo_flurry".to_string(),
                hold("punch_windup", "flurry", "combo"),
            ),
            ("combo_release".to_string(), combo_release),
            (
                "combo_recover".to_string(),
                recover("swipe_windup", "combo", "coil"),
            ),
            (
                "leap_crouch".to_string(),
                hold("smash_windup", "crouch", "leap"),
            ),
            ("leap_release".to_string(), leap_release),
            ("leap_recover".to_string(), recover("idle", "leap", "coil")),
        ]),
        transitions: BTreeMap::from([
            (
                "approach".to_string(),
                vec![
                    edge(
                        "overhead",
                        and(target_within(SLAM_RANGE), roll_below(OVERHEAD_SHARE)),
                    ),
                    edge(
                        "crouch",
                        and(target_within(LEAP_QUEUE_RANGE), roll_below(LEAP_SHARE)),
                    ),
                    edge(
                        "bellow",
                        and(target_within(CHARGE_REACH), roll_from(BELLOW_FROM)),
                    ),
                    edge(
                        "flurry",
                        and(target_within(JAB_RANGE), roll_from(FLURRY_FROM)),
                    ),
                    edge("cock", target_within(JAB_RANGE)),
                    edge("press", target_within(SLAM_RANGE)),
                ],
            ),
            (
                "press".to_string(),
                vec![
                    edge("approach", target_beyond(SLAM_RANGE + 1.0)),
                    edge(
                        "bellow",
                        and(target_within(CHARGE_REACH), roll_from(PRESS_BELLOW_FROM)),
                    ),
                    edge(
                        "flurry",
                        and(target_within(JAB_RANGE), roll_from(PRESS_FLURRY_FROM)),
                    ),
                    edge("cock", target_within(JAB_RANGE)),
                    edge(
                        "overhead",
                        and(target_within(SLAM_RANGE), in_activity_ms(PRESS_STALL_MS)),
                    ),
                ],
            ),
            (
                "overhead".to_string(),
                vec![
                    break_row(OVERHEAD_BREAK),
                    queued("slam_overhead", "slam", roll_below(SLAM_SHARE)),
                    queued("lunge_overhead", "lunge", always()),
                    edge("approach", target_beyond(SLAM_RANGE + 1.0)),
                    edge("approach", in_activity_ms(OVERHEAD_WAIT_MS)),
                ],
            ),
            (
                "cock".to_string(),
                vec![
                    break_row(COCK_BREAK),
                    queued("jab_cock", "jab", always()),
                    edge("approach", target_beyond(JAB_RANGE + 1.0)),
                    edge("approach", in_activity_ms(COCK_WAIT_MS)),
                ],
            ),
            (
                "bellow".to_string(),
                vec![
                    break_row(BELLOW_BREAK),
                    queued("charge_bellow", "charge", always()),
                    edge("approach", in_activity_ms(BELLOW_WAIT_MS)),
                ],
            ),
            (
                "flurry".to_string(),
                vec![
                    break_row(FLURRY_BREAK),
                    queued("combo_flurry", "combo", always()),
                    edge("approach", target_beyond(JAB_RANGE + 1.0)),
                    edge("approach", in_activity_ms(COCK_WAIT_MS)),
                ],
            ),
            (
                "crouch".to_string(),
                vec![
                    break_row(CROUCH_BREAK),
                    queued("leap_crouch", "leap", always()),
                    edge("approach", target_beyond(LEAP_QUEUE_RANGE)),
                    edge("approach", in_activity_ms(CROUCH_WAIT_MS)),
                ],
            ),
            // No strike begins in `coil` and it breaks on nothing.
            (
                "coil".to_string(),
                vec![edge("approach", in_activity_ms(COIL_MS))],
            ),
            (
                "flinch".to_string(),
                vec![edge("approach", in_activity_ms(FLINCH_MS))],
            ),
            (
                "slam_overhead".to_string(),
                hold_rows("overhead", "slam", OVERHEAD_BREAK, OVERHEAD_HOLD),
            ),
            ("slam_release".to_string(), after_moment("slam", always())),
            ("slam_recover".to_string(), default_recover("coil")),
            (
                "lunge_overhead".to_string(),
                hold_rows("overhead", "lunge", OVERHEAD_BREAK, OVERHEAD_HOLD),
            ),
            ("lunge_release".to_string(), after_moment("lunge", always())),
            ("lunge_recover".to_string(), default_recover("cock")),
            (
                "jab_cock".to_string(),
                hold_rows("cock", "jab", COCK_BREAK, COCK_HOLD),
            ),
            ("jab_release".to_string(), after_moment("jab", always())),
            ("jab_recover".to_string(), default_recover("overhead")),
            (
                "charge_bellow".to_string(),
                hold_rows("bellow", "charge", BELLOW_BREAK, BELLOW_HOLD),
            ),
            // The charge's authored `ms` holds it at least that long, and its
            // authored recover lasts its own `ms`.
            (
                "charge_release".to_string(),
                after_moment("charge", in_activity_ms(CHARGE_MS)),
            ),
            (
                "charge_recover".to_string(),
                vec![edge("cock", in_activity_ms(CHARGE_RECOVER_MS))],
            ),
            (
                "combo_flurry".to_string(),
                hold_rows("flurry", "combo", FLURRY_BREAK, FLURRY_HOLD),
            ),
            ("combo_release".to_string(), after_moment("combo", always())),
            (
                "combo_recover".to_string(),
                vec![edge("coil", in_activity_ms(COMBO_RECOVER_MS))],
            ),
            (
                "leap_crouch".to_string(),
                hold_rows("crouch", "leap", CROUCH_BREAK, CROUCH_HOLD),
            ),
            ("leap_release".to_string(), after_moment("leap", always())),
            (
                "leap_recover".to_string(),
                vec![edge("coil", in_activity_ms(LEAP_RECOVER_MS))],
            ),
        ]),
    });
    let token = |name: &str| serde_json::json!({ "kind": "attackToken", "name": name });
    let contact =
        |damage: f32, max_range: f32, cooldown_ms: f32, draws: Vec<TokenDraw>| AttackParams {
            strike: None,
            sound: None,
            weapon: None,
            damage: Some(damage),
            max_range: Some(max_range),
            cooldown_ms: Some(cooldown_ms),
            engagement_radius: None,
            standoff_distance: None,
            queue_range: None,
            damage_type: None,
            draws: Some(draws),
            mode: None,
        };
    // The same attack swinging a strike of its damage and reach.
    let striking = |name: &str, arc: f32, attack: AttackParams| AttackParams {
        strike: Some(Box::new(
            serde_json::from_value(serde_json::json!({
                "name": name, "arc": arc, "reach": attack.max_range, "damage": attack.damage,
            }))
            .expect("a valid strike"),
        )),
        damage: None,
        max_range: None,
        ..attack
    };
    let strolling = |motion: MotionVerb| BehaviorActivityDescriptor {
        speed: Some(STROLL),
        ..authored_state("walk", motion, None)
    };

    BehaviorGraphDescriptor {
        ai: Default::default(),
        envelope: BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "idle".to_string(),
            activities: BTreeMap::from([
                (
                    "idle".to_string(),
                    authored_state("idle", MotionVerb::Hold, None),
                ),
                ("patrol".to_string(), strolling(MotionVerb::Patrol)),
                (
                    "engage".to_string(),
                    BehaviorActivityDescriptor {
                        layers: BTreeMap::from([
                            ("move".to_string(), move_selector),
                            ("offense".to_string(), offense),
                        ]),
                        ..activity("run", None)
                    },
                ),
                (
                    "investigate".to_string(),
                    strolling(MotionVerb::MoveToLastKnown),
                ),
                (
                    "startle".to_string(),
                    authored_state("flinch", MotionVerb::Hold, None),
                ),
                (
                    "retreat".to_string(),
                    authored_state("run", MotionVerb::MoveToAnchor, None),
                ),
            ]),
            transitions: BTreeMap::from([
                (
                    "*".to_string(),
                    vec![
                        edge("patrol", brain_input(BRAIN_TARGET_DIED_INPUT)),
                        edge(
                            "patrol",
                            IrNode::And {
                                a: Box::new(IrNode::And {
                                    a: Box::new(IrNode::Not {
                                        x: Box::new(brain_input(BRAIN_HAS_TARGET_INPUT)),
                                    }),
                                    b: Box::new(IrNode::Gt {
                                        a: Box::new(brain_input(BRAIN_TIME_SINCE_DAMAGE_MS_INPUT)),
                                        b: Box::new(IrNode::Const {
                                            value: IrValue::Number(ALERT_MS),
                                        }),
                                    }),
                                }),
                                b: Box::new(IrNode::Le {
                                    a: Box::new(brain_input(BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT)),
                                    b: Box::new(IrNode::Const {
                                        value: IrValue::Number(ARRIVE),
                                    }),
                                }),
                            },
                        ),
                        edge(
                            "startle",
                            IrNode::And {
                                a: Box::new(IrNode::And {
                                    a: Box::new(brain_input(BRAIN_DAMAGE_SOURCE_KNOWN_INPUT)),
                                    b: Box::new(IrNode::Le {
                                        a: Box::new(brain_input(BRAIN_TIME_SINCE_DAMAGE_MS_INPUT)),
                                        b: Box::new(IrNode::Const {
                                            value: IrValue::Number(STARTLE_MS),
                                        }),
                                    }),
                                }),
                                b: Box::new(IrNode::Or {
                                    a: Box::new(IrNode::Gt {
                                        a: Box::new(brain_input(BRAIN_DAMAGE_BEARING_INPUT)),
                                        b: Box::new(IrNode::Const {
                                            value: IrValue::Number(HALF_PI),
                                        }),
                                    }),
                                    b: Box::new(IrNode::Lt {
                                        a: Box::new(brain_input(BRAIN_DAMAGE_BEARING_INPUT)),
                                        b: Box::new(IrNode::Const {
                                            value: IrValue::Number(-HALF_PI),
                                        }),
                                    }),
                                }),
                            },
                        ),
                    ],
                ),
                (
                    "idle".to_string(),
                    vec![edge(
                        "patrol",
                        IrNode::Const {
                            value: IrValue::Bool(true),
                        },
                    )],
                ),
                (
                    "patrol".to_string(),
                    vec![
                        edge(
                            "engage",
                            IrNode::And {
                                a: Box::new(brain_input(BRAIN_ACQUISITION_DUE_INPUT)),
                                b: Box::new(target_within(DETECTION_RANGE)),
                            },
                        ),
                        edge(
                            "investigate",
                            IrNode::And {
                                a: Box::new(IrNode::And {
                                    a: Box::new(brain_input(BRAIN_DAMAGE_SOURCE_KNOWN_INPUT)),
                                    b: Box::new(IrNode::Le {
                                        a: Box::new(brain_input(BRAIN_TIME_SINCE_DAMAGE_MS_INPUT)),
                                        b: Box::new(IrNode::Const {
                                            value: IrValue::Number(ALERT_MS),
                                        }),
                                    }),
                                }),
                                b: Box::new(IrNode::Gt {
                                    a: Box::new(brain_input(BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT)),
                                    b: Box::new(IrNode::Const {
                                        value: IrValue::Number(ARRIVE),
                                    }),
                                }),
                            },
                        ),
                    ],
                ),
                (
                    "engage".to_string(),
                    vec![
                        edge("retreat", anchor_beyond(LEASH_RANGE)),
                        // Its own armor broken: `defense(armor).current.le(0)`.
                        edge(
                            "retreat",
                            IrNode::Le {
                                a: Box::new(IrNode::Input {
                                    name: "@defense.armor".to_string(),
                                    owner: None,
                                }),
                                b: Box::new(IrNode::Const {
                                    value: IrValue::Number(0.0),
                                }),
                            },
                        ),
                        edge(
                            "investigate",
                            IrNode::Ge {
                                a: Box::new(brain_input(BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT)),
                                b: Box::new(IrNode::Const {
                                    value: IrValue::Number(SEARCH_AFTER_MS),
                                }),
                            },
                        ),
                    ],
                ),
                (
                    "investigate".to_string(),
                    vec![
                        edge("engage", brain_input(BRAIN_TARGET_VISIBLE_INPUT)),
                        edge(
                            "patrol",
                            IrNode::Le {
                                a: Box::new(brain_input(BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT)),
                                b: Box::new(IrNode::Const {
                                    value: IrValue::Number(ARRIVE),
                                }),
                            },
                        ),
                    ],
                ),
                (
                    "startle".to_string(),
                    vec![edge(
                        "patrol",
                        IrNode::Ge {
                            a: Box::new(brain_input(BRAIN_TIME_IN_ACTIVITY_MS_INPUT)),
                            b: Box::new(IrNode::Const {
                                value: IrValue::Number(STARTLE_MS),
                            }),
                        },
                    )],
                ),
                (
                    "retreat".to_string(),
                    vec![edge("patrol", anchor_within(RETURN_ARRIVAL_EPSILON))],
                ),
            ]),
        },
        candidate_filter: Some(IrNode::Not {
            x: Box::new(brain_input(CANDIDATE_DIED_INPUT)),
        }),
        retaliation: None,
        patrol: Some(PatrolDescriptor {
            points: vec![[0.0, 0.0], [6.0, 0.0], [6.0, 6.0]],
            mode: PatrolMode::PingPong,
        }),
        attacks: BTreeMap::from([
            (
                "jab".to_string(),
                striking(
                    "jabStrike",
                    90.0,
                    contact(8.0, JAB_RANGE, 800.0, vec![TokenDraw(token("melee"))]),
                ),
            ),
            (
                "slam".to_string(),
                contact(
                    14.0,
                    SLAM_RANGE,
                    1800.0,
                    vec![
                        TokenDraw(serde_json::json!({ "token": token("melee"), "cost": 2 })),
                        TokenDraw(token("heavy")),
                    ],
                ),
            ),
            (
                "lunge".to_string(),
                contact(10.0, LUNGE_RANGE, 1500.0, vec![TokenDraw(token("melee"))]),
            ),
            (
                "charge".to_string(),
                AttackParams {
                    // The charge runs for a slot inside its own reach.
                    standoff_distance: Some(CLOSE_STANDOFF),
                    ..striking(
                        "chargeStrike",
                        120.0,
                        contact(16.0, CHARGE_REACH, 5000.0, vec![TokenDraw(token("heavy"))]),
                    )
                },
            ),
            (
                "combo".to_string(),
                contact(5.0, JAB_RANGE, 2400.0, vec![TokenDraw(token("melee"))]),
            ),
            (
                "leap".to_string(),
                AttackParams {
                    strike: None,
                    // It queues from 50 m and lands its standoff short of the target.
                    standoff_distance: Some(CLOSE_STANDOFF),
                    queue_range: Some(LEAP_QUEUE_RANGE),
                    ..contact(
                        18.0,
                        SLAM_RANGE,
                        6000.0,
                        vec![
                            TokenDraw(serde_json::json!({ "token": token("melee"), "cost": 2 })),
                            TokenDraw(token("heavy")),
                        ],
                    )
                },
            ),
            (
                "claw".to_string(),
                AttackParams {
                    strike: None,
                    sound: None,
                    weapon: None,
                    damage: Some(15.0),
                    max_range: Some(2.0),
                    cooldown_ms: Some(800.0),
                    engagement_radius: None,
                    standoff_distance: None,
                    queue_range: None,
                    damage_type: Some(postretro_foundation::AuthoredHandle(serde_json::json!({
                        "kind": "damageType",
                        "name": "corrosive",
                    }))),
                    draws: None,
                    mode: None,
                },
            ),
        ]),
        engagement_radius: Some(CLOSE_STANDOFF),
        move_speed: 3.0,
    }
}

/// The reference enemy's `components.behavior` block as the SHIPPED
/// `content/dev/scripts/reference-enemy.luau` actually authors it.
///
/// The module is evaluated verbatim against the same SDK helper modules the
/// engine's Luau prelude installs (`sdk/lib/runtime.luau` for the IR builders,
/// `sdk/lib/brain.luau` for the `@brain.*` leaves,
/// `sdk/lib/data_script/attacks.luau` for `defineAttack` and `defineStance`),
/// with `defineEntity` stubbed to the identity it is for a plain descriptor,
/// and read through the engine's Luau entity reader, so its attack and stance
/// handles lower as they do at mod load. Reading the guards out of the real
/// source is the whole point: a second hand-written copy would prove only that
/// someone edited both.
fn shipped_reference_behavior_graph() -> BehaviorGraphDescriptor {
    const RUNTIME_LUAU_SRC: &str = include_str!("../../../sdk/lib/runtime.luau");
    const BRAIN_LUAU_SRC: &str = include_str!("../../../sdk/lib/brain.luau");
    const ATTACKS_LUAU_SRC: &str = include_str!("../../../sdk/lib/data_script/attacks.luau");
    const ENTITIES_LUAU_SRC: &str =
        include_str!("../../../content/dev/scripts/reference-enemy.luau");

    let lua = mlua::Lua::new();
    let runtime: mlua::Table = lua
        .load(RUNTIME_LUAU_SRC)
        .set_name("sdk/lib/runtime.luau")
        .eval()
        .expect("runtime.luau evaluates");
    let globals = lua.globals();
    globals.set("runtime", runtime).unwrap();
    let brain_sdk: mlua::Table = lua
        .load(BRAIN_LUAU_SRC)
        .set_name("sdk/lib/brain.luau")
        .eval()
        .expect("brain.luau evaluates");
    let brain: mlua::Table = brain_sdk.get("brain").expect("brain.luau exports `brain`");
    let candidate: mlua::Table = brain_sdk
        .get("candidate")
        .expect("brain.luau exports `candidate`");
    let define_entity = lua
        .create_function(|_, descriptor: mlua::Table| Ok(descriptor))
        .expect("stub defineEntity");
    let defense: mlua::Function = brain_sdk
        .get("defense")
        .expect("brain.luau exports `defense`");
    globals.set("brain", brain).unwrap();
    globals.set("candidate", candidate).unwrap();
    globals.set("defense", defense).unwrap();
    for read in ["attackTurnFree", "attackTurnHeld"] {
        let function: mlua::Function = brain_sdk
            .get(read)
            .unwrap_or_else(|_| panic!("brain.luau exports `{read}`"));
        globals.set(read, function).unwrap();
    }
    globals.set("defineEntity", define_entity).unwrap();
    let attacks_sdk: mlua::Table = lua
        .load(ATTACKS_LUAU_SRC)
        .set_name("sdk/lib/data_script/attacks.luau")
        .eval()
        .expect("attacks.luau evaluates");
    let attack_builders: mlua::Table = attacks_sdk
        .get("builders")
        .expect("attacks.luau exports its builders");
    let define_attack: mlua::Function = attack_builders
        .get("defineAttack")
        .expect("attacks.luau exports `defineAttack`");
    globals.set("defineAttack", define_attack).unwrap();
    let define_stance: mlua::Function = attack_builders
        .get("defineStance")
        .expect("attacks.luau exports `defineStance`");
    globals.set("defineStance", define_stance).unwrap();
    let define_strike: mlua::Function = attack_builders
        .get("defineStrike")
        .expect("attacks.luau exports `defineStrike`");
    globals.set("defineStrike", define_strike).unwrap();
    // A token handle's `with` lives on its metatable, off the wire, as the
    // SDK's does.
    let token_methods: mlua::Table = lua
        .load(
            "return { __index = { with = function(self, fields) \
             local reference = table.clone(fields) reference.token = self \
             return reference end } }",
        )
        .eval()
        .expect("token handle methods");
    // No prelude, so no `require`: the enemy's three vocabulary modules
    // resolve to tables of name-carrying handles, as the real modules return.
    let require = lua
        .create_function(move |lua, path: String| {
            let handles = lua.create_table()?;
            let (kind, names): (&str, &[&str]) = match path.as_str() {
                "./scripts/attack-tokens.luau" => ("attackToken", &["melee", "ranged", "heavy"]),
                "./scripts/defenses.luau" => ("defenseLayer", &["shield", "armor"]),
                "./scripts/damage-types.luau" => (
                    "damageType",
                    &[
                        "ballistic",
                        "plasma",
                        "explosive",
                        "shock",
                        "corrosive",
                        "flechette",
                    ],
                ),
                other => {
                    return Err(mlua::Error::RuntimeError(format!(
                        "unexpected require `{other}`"
                    )));
                }
            };
            for name in names {
                let handle = lua.create_table()?;
                handle.set("kind", kind)?;
                handle.set("name", *name)?;
                if kind == "attackToken" {
                    handle.set_metatable(Some(token_methods.clone()))?;
                }
                handles.set(*name, handle)?;
            }
            Ok(handles)
        })
        .expect("stub require");
    globals.set("require", require).unwrap();

    let module: mlua::Table = lua
        .load(ENTITIES_LUAU_SRC)
        .set_name("content/dev/scripts/reference-enemy.luau")
        .eval()
        .expect("the shipped reference entities module evaluates");
    let entity: mlua::Value = module
        .get("referenceEnemyEntity")
        .expect("the module exports `referenceEnemyEntity`");
    postretro_scripting_core::data_descriptors::entity_descriptor_from_lua(entity)
        .expect("the shipped reference enemy reads through the engine's Luau reader")
        .behavior
        .expect("the reference enemy is authored as a behavior graph")
}

/// The oracle below is a Rust hand-transcription of a graph that ships as
/// TypeScript and Luau. This is what stops it becoming fiction: retune a range,
/// reorder an edge, or drop the stand-down interrupt in the shipped source and
/// this fails instead of a stale hand transcription silently remaining green.
///
/// It reads the Luau authoring; that the TypeScript twin says the same thing is
/// `the_shipped_reference_enemy_graph_is_identical_in_both_authorings`
/// (`scripting-core`, where the twin-parser machinery lives). Together the two
/// close the loop: TS ≡ Luau ≡ this oracle.
#[test]
fn the_reference_oracle_matches_the_shipped_authored_graph() {
    assert_eq!(
        reference_behavior_graph(),
        shipped_reference_behavior_graph(),
        "the Rust oracle has drifted from `content/dev/scripts/reference-enemy.luau`",
    );
}

/// Evaluate one transition against the shipped reference graph's expanded
/// perception-fact surface. This keeps the graph assertions below at the
/// authoring seam: the real binding and graph evaluator run, but a full AI
/// tick is unnecessary for fixed fact snapshots.
#[allow(clippy::too_many_arguments)]
fn step_reference_enemy_graph(
    current: &str,
    target_distance: Option<f32>,
    time_since_damage_ms: f32,
    damage_source_known: bool,
    time_since_target_visible: f32,
    distance_to_last_known: f32,
    damage_bearing: f32,
    target_visible: bool,
    time_in_activity_ms: f32,
) -> String {
    step_reference_enemy_graph_with_hostility(
        current,
        target_distance,
        time_since_damage_ms,
        damage_source_known,
        time_since_target_visible,
        distance_to_last_known,
        damage_bearing,
        true,
        target_visible,
        time_in_activity_ms,
    )
}

#[allow(clippy::too_many_arguments)]
fn step_reference_enemy_graph_with_hostility(
    current: &str,
    target_distance: Option<f32>,
    time_since_damage_ms: f32,
    damage_source_known: bool,
    time_since_target_visible: f32,
    distance_to_last_known: f32,
    damage_bearing: f32,
    target_hostile: bool,
    target_visible: bool,
    time_in_activity_ms: f32,
) -> String {
    let graph = reference_behavior_graph();
    let mut registry = EntityRegistry::new();
    install_dev_attack_tokens(&mut registry);
    let enemy = registry.spawn(Transform::default());
    registry
        .set_component(enemy, BrainComponent::from_graph(&graph))
        .expect("fresh enemy is live");
    give_reference_armor(&mut registry, enemy);

    let mut programs = BrainPrograms::new();
    let mut warned = HashSet::new();
    programs.sync(&registry, &[], 0, &mut warned);
    assert!(warned.is_empty(), "the reference graph binds every fact");
    programs.scope_mut().refresh(
        &registry,
        enemy,
        BrainFacts {
            target: target_distance.map(|distance| (enemy, distance, Vec3::ZERO)),
            awareness: if target_distance.is_some() { 1.0 } else { 0.0 },
            attack_cooldown_ms: 0.0,
            time_since_damage_ms,
            damage_source_known,
            time_since_target_visible,
            distance_to_last_known,
            damage_bearing,
            acquisition_due: true,
            distance_from_anchor: 0.0,
            target_hostile,
            target_reachable: true,
            target_visible,
            attacks_fired_in_activity: 0,
            attacks_held_in_activity: 0,
            has_attack_turn: false,
            animation_done: false,
        },
    );

    let mut brain = BrainComponent::from_graph(&graph);
    assert!(brain.enter_activity_at(
        0,
        graph_activity_index(&graph, current).expect("reference state is declared"),
    ));
    brain.time_in_activity_ms[0] = time_in_activity_ms;
    let _ = programs.with_entry_scope(enemy, |bound, scope| {
        select_transition_path(bound, scope, &mut brain)
    });
    brain
        .activity_at_depth(0)
        .expect("reference graph keeps a root activity")
        .0
        .to_string()
}

// Regression: a neutral peer selected through retaliation was immediately
// discarded by the fixture's `targetHostile` stand-down guard.
#[test]
fn reference_enemy_keeps_an_engaged_neutral_retaliation_target() {
    assert_eq!(
        step_reference_enemy_graph_with_hostility(
            "engage",
            Some(4.0),
            BRAIN_NO_TARGET_DISTANCE,
            false,
            0.0,
            0.0,
            0.0,
            false,
            true,
            0.0,
        ),
        "engage",
        "a selected neutral retaliation target remains engaged"
    );
}

#[test]
fn reference_enemy_investigates_only_recent_unreached_damage_memory() {
    const ALERT_MS: f32 = 4000.0;
    const ARRIVE: f32 = 1.0;

    assert_eq!(
        step_reference_enemy_graph(
            "patrol",
            None,
            ALERT_MS,
            true,
            BRAIN_NO_TARGET_DISTANCE,
            ARRIVE + 1.0,
            0.0,
            false,
            0.0,
        ),
        "investigate",
        "recent damage with an unreached remembered position starts a search"
    );
    assert_eq!(
        step_reference_enemy_graph(
            "patrol",
            None,
            BRAIN_NO_TARGET_DISTANCE,
            false,
            BRAIN_NO_TARGET_DISTANCE,
            BRAIN_NO_TARGET_DISTANCE,
            0.0,
            false,
            0.0,
        ),
        "patrol",
        "the no-memory distance sentinel alone cannot start investigation"
    );
    // Regression: contextless applyDamage reset recency and sent patrol toward
    // an unrelated position retained from an earlier sighting.
    assert_eq!(
        step_reference_enemy_graph(
            "patrol",
            None,
            0.0,
            false,
            BRAIN_NO_TARGET_DISTANCE,
            ARRIVE + 10.0,
            0.0,
            false,
            0.0,
        ),
        "patrol",
        "recent contextless damage cannot investigate stale spatial memory"
    );
}

// Regression: contextless applyDamage paired fresh damage recency with an
// unrelated last-seen position and trapped the reference enemy in investigate.
#[test]
fn contextless_apply_damage_does_not_send_reference_enemy_to_stale_memory() {
    const DT: f32 = 0.016;

    let graph = reference_behavior_graph();
    let mut brain = BrainComponent::from_graph(&graph);
    assert!(brain.enter_activity_at(
        0,
        graph_activity_index(&graph, "patrol").expect("patrol is declared"),
    ));
    let stale_sight_memory = Vec3::new(12.0, 0.0, 0.0);
    brain.last_known_target_pos = Some(stale_sight_memory);
    brain.damage_source_known = true;

    let mut registry = EntityRegistry::new();
    let enemy = spawn_enemy(&mut registry, Vec3::ZERO, brain, 70.0);
    crate::health::reactions::dispatch(
        &mut registry,
        &[enemy],
        &crate::health::reactions::ApplyDamageArgs {
            amount: 1.0,
            damage_type: None,
        },
    )
    .expect("applyDamage reaction succeeds for a health-bearing enemy");

    let damaged_brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy keeps its brain");
    assert_eq!(damaged_brain.time_since_damage_ms, 0.0);
    assert!(!damaged_brain.damage_source_known);
    assert_eq!(
        damaged_brain.last_known_target_pos,
        Some(stale_sight_memory)
    );

    let mut sourced_brain = BrainComponent::from_graph(&graph);
    assert!(sourced_brain.enter_activity_at(
        0,
        graph_activity_index(&graph, "patrol").expect("patrol is declared"),
    ));
    let sourced_enemy = spawn_enemy(
        &mut registry,
        Vec3::new(20.0, 0.0, 0.0),
        sourced_brain,
        70.0,
    );
    let attacker = registry.spawn(Transform {
        position: Vec3::new(20.0, 0.0, 12.0),
        ..Transform::default()
    });
    let mut context = DamageContext::new("test.spatial-hit", DamageProducer::InTick);
    context.attacker = Some(attacker);
    assert!(apply_damage_with_context(
        &mut registry,
        sourced_enemy,
        &DamagePayload {
            amount: 1.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        },
        context,
    ));

    let mut runtime = AiRuntime::deciding_every_tick();
    run_ai_tick(&mut registry, &mut runtime, DT);
    assert_eq!(
        enemy_state_name(&registry, enemy),
        "patrol",
        "anonymous damage cannot drive investigation of unrelated sight memory"
    );
    assert_eq!(
        enemy_state_name(&registry, sourced_enemy),
        "investigate",
        "fresh spatially sourced damage drives investigation of its seeded position"
    );
}

#[test]
fn reference_enemy_searches_after_lost_sight_then_reengages_or_gives_up() {
    const SEARCH_AFTER_MS: f32 = 800.0;
    const ARRIVE: f32 = 1.0;

    assert_eq!(
        step_reference_enemy_graph(
            "engage",
            Some(4.0),
            BRAIN_NO_TARGET_DISTANCE,
            false,
            SEARCH_AFTER_MS,
            ARRIVE + 1.0,
            0.0,
            false,
            0.0,
        ),
        "investigate",
        "lost sight beyond the authored search delay switches from engagement to investigation"
    );
    assert_eq!(
        step_reference_enemy_graph(
            "investigate",
            Some(4.0),
            BRAIN_NO_TARGET_DISTANCE,
            false,
            0.0,
            ARRIVE + 1.0,
            0.0,
            true,
            0.0,
        ),
        "engage",
        "re-sighting a retained target immediately resumes engagement"
    );
    assert_eq!(
        step_reference_enemy_graph(
            "investigate",
            Some(4.0),
            BRAIN_NO_TARGET_DISTANCE,
            false,
            SEARCH_AFTER_MS,
            ARRIVE,
            0.0,
            false,
            0.0,
        ),
        "patrol",
        "arriving at an empty remembered position ends the search"
    );
}

#[test]
fn reference_enemy_startles_only_for_recent_side_or_rear_damage() {
    const STARTLE_MS: f32 = 200.0;
    const ARRIVE: f32 = 1.0;
    const HALF_PI: f32 = std::f32::consts::FRAC_PI_2;

    assert_eq!(
        step_reference_enemy_graph(
            "patrol",
            None,
            STARTLE_MS,
            true,
            BRAIN_NO_TARGET_DISTANCE,
            ARRIVE + 1.0,
            HALF_PI + 0.1,
            false,
            0.0,
        ),
        "startle",
        "a recent side or rear hit enters the distinct startle beat"
    );
    assert_eq!(
        step_reference_enemy_graph(
            "patrol",
            None,
            STARTLE_MS,
            true,
            BRAIN_NO_TARGET_DISTANCE,
            ARRIVE + 1.0,
            0.0,
            false,
            0.0,
        ),
        "investigate",
        "front damage keeps the ordinary recent-memory investigation path"
    );
    assert_eq!(
        step_reference_enemy_graph(
            "startle",
            None,
            STARTLE_MS + 1.0,
            true,
            BRAIN_NO_TARGET_DISTANCE,
            ARRIVE + 1.0,
            HALF_PI + 0.1,
            false,
            STARTLE_MS,
        ),
        "patrol",
        "the startle activity exits after its authored short commitment window"
    );
    assert_eq!(
        step_reference_enemy_graph(
            "patrol",
            None,
            0.0,
            false,
            BRAIN_NO_TARGET_DISTANCE,
            ARRIVE + 1.0,
            HALF_PI + 0.1,
            false,
            0.0,
        ),
        "patrol",
        "contextless damage cannot reuse an older directional bearing"
    );
}

/// AC12 review gate: statecharts remain host-only and may resolve only the one
/// replicated mesh-state string. Constructing and destructuring without `..`
/// makes any extra wire-mirror field a compile-time review failure.
#[test]
fn statecharts_keep_the_wire_animation_mirror_as_one_current_state_string() {
    let payload = ComponentPayload::MeshAnimationState(WireMeshAnimationState {
        current_state: "engage/offense/commit".to_string(),
        rate_scale: 1.0,
    });
    let ComponentPayload::MeshAnimationState(WireMeshAnimationState { current_state, .. }) =
        payload
    else {
        panic!("the mesh animation payload keeps its established wire variant");
    };
    assert_eq!(current_state, "engage/offense/commit");
}

/// One tick of observable brain output: its full root-to-leaf activity path,
/// damage, animation, and steering state.
#[derive(Debug, Clone, PartialEq)]
struct BrainTrace {
    state: String,
    player_hp: f32,
    animation: String,
    has_destination: bool,
    acquired: bool,
    connect_distance: f32,
    jab_cooldown_ms: f32,
}

/// Where the player stands on `tick` — out of detection, inside detection,
/// in contact long enough for a slam and the jabs that follow it, backing off,
/// and finally past its authored stand-down range.
fn reference_player_x(tick: u32) -> f32 {
    match tick {
        0..=9 => 30.0,
        10..=39 => 10.0,
        40..=239 => 1.5,
        240..=269 => 6.0,
        _ => 80.0,
    }
}

/// Run the scripted approach against one brain and record its per-tick output.
/// The shipped reference enemy spawns with 120 armor: without it, its own
/// armor reads 0 and its `defense(armor)` guard sends it straight to retreat.
fn give_reference_armor(registry: &mut EntityRegistry, enemy: EntityId) {
    use postretro_entities::components::defense_layers::{DefenseLayer, DefenseLayersComponent};
    registry
        .set_component(
            enemy,
            DefenseLayersComponent {
                descriptor: None,
                layers: vec![DefenseLayer {
                    name: "armor".to_string(),
                    value: 120.0,
                    capacity: 120.0,
                    recharge_delay_ms: 3_000.0,
                    recharge_rate: 0.0,
                    resist: Vec::new(),
                    refill: Default::default(),
                }],
                health_resist: Vec::new(),
                last_hit_tick: None,
            },
        )
        .expect("the enemy is live");
}

fn trace_reference_fixture(brain: BrainComponent) -> Vec<BrainTrace> {
    const TICKS: u32 = 300;
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    // The shipped draws, under the dev mod's tokens: alone on its target, the
    // brute is granted every turn it asks for.
    install_dev_attack_tokens(&mut reg);
    let pawn = spawn_player(&mut reg, Vec3::new(reference_player_x(0), 0.0, 0.0));
    // The dev player's, for the brute's strikes to land on.
    set_enemy_hitbox(
        &mut reg,
        pawn,
        Hitbox {
            half_extents: Vec3::new(0.2, 1.0, 0.2),
            offset: Vec3::ZERO,
        },
    );
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    give_reference_armor(&mut reg, enemy);
    // The shipped brute's states, each played once. With no clip store their
    // clips do not resolve, so each has played through (`brain.animationDone`)
    // and a release's defaulted moment resolves on its entry tick.
    let mut mesh = reg.get_component::<MeshComponent>(enemy).unwrap().clone();
    let states = &mut mesh.animation.as_mut().unwrap().states;
    for (index, state) in [
        "run",
        "smash_windup",
        "swipe_windup",
        "punch_windup",
        "roar",
        "smash_strike",
        "swipe_strike",
        "punch_strike",
        "jab_combo",
        "leap_strike",
        "flinch",
    ]
    .into_iter()
    .enumerate()
    {
        let mut once = usable_state(state, 4 + index);
        once.looping = ["run", "jab_combo"].contains(&state);
        states.insert(state.to_string(), once);
    }
    reg.set_component(enemy, mesh).unwrap();

    (0..TICKS)
        .map(|tick| {
            let mut transform = *reg.get_component::<Transform>(pawn).unwrap();
            transform.position = Vec3::new(reference_player_x(tick), 0.0, 0.0);
            reg.set_component(pawn, transform).unwrap();

            run_ai_tick(&mut reg, &mut runtime, 0.016);

            BrainTrace {
                state: enemy_state_path(&reg, enemy),
                player_hp: player_hp(&reg, pawn),
                animation: enemy_animation(&reg, enemy),
                has_destination: agent_steering::path_state(&reg, enemy)
                    .expect("agent present")
                    .has_destination,
                acquired: enemy_acquired_target(&reg, enemy).is_some(),
                connect_distance: distance_xz(
                    reg.get_component::<Transform>(enemy)
                        .expect("enemy keeps its transform")
                        .position,
                    reg.get_component::<Transform>(pawn)
                        .expect("pawn keeps its transform")
                        .position,
                ),
                jab_cooldown_ms: reg
                    .get_component::<BrainComponent>(enemy)
                    .expect("enemy keeps its brain")
                    .attack_cooldown_remaining_ms
                    .get("jab")
                    .copied()
                    .unwrap_or(0.0),
            }
        })
        .collect()
}

// The brute takes a tell in reach of its target, strikes from it, and lands
// in its strike's ending stance: every phase reports its full nested path.
#[test]
fn reference_trace_reports_full_nested_paths_through_stances_and_strikes() {
    let authored = trace_reference_fixture(BrainComponent::from_graph(&reference_behavior_graph()));

    const OFFENSE: &str = "engage/offense/";
    const APPROACH: &str = "engage/offense/approach";
    let states: std::collections::BTreeSet<&str> =
        authored.iter().map(|row| row.state.as_str()).collect();
    let leaf = |state: &str| state.strip_prefix(OFFENSE).unwrap_or(state).to_string();
    // The fixture has to visit a tell and a whole strike, or the full-path
    // assertion is vacuous.
    for phase in ["rest", "hold", "release", "recover"] {
        let visited = states.iter().any(|state| {
            let leaf = leaf(state);
            state.starts_with(OFFENSE)
                && match phase {
                    "rest" => ["overhead", "coil", "cock", "bellow", "flurry", "crouch"]
                        .contains(&leaf.as_str()),
                    "hold" => ["_overhead", "_cock", "_bellow", "_flurry", "_crouch"]
                        .iter()
                        .any(|suffix| leaf.ends_with(suffix)),
                    other => leaf.ends_with(&format!("_{other}")),
                }
        });
        assert!(
            visited,
            "the trace records a {phase} at its full path: {states:?}"
        );
    }
    assert!(states.contains(APPROACH), "{states:?}");
    assert!(
        states
            .iter()
            .all(|state| *state == "patrol" || state.starts_with(OFFENSE)),
        "the trace must record the root-to-leaf activity path for every nested phase: {states:?}"
    );

    let damage_ticks: Vec<usize> = authored
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[1].player_hp < pair[0].player_hp)
        .map(|(index, _)| index + 1)
        .collect();
    assert!(
        damage_ticks.len() >= 2,
        "two strikes land: {damage_ticks:?}"
    );
    assert!(
        damage_ticks
            .iter()
            .all(|&tick| authored[tick].state.ends_with("_release")),
        "every hit lands from a release: {damage_ticks:?}"
    );
    assert!(
        authored
            .iter()
            .any(|row| row.state == APPROACH && row.has_destination),
        "the engage.move fallback chases while the target is outside jab reach"
    );
    assert!(
        authored
            .iter()
            .filter(|row| row.state.starts_with(OFFENSE))
            .filter(|row| {
                ![
                    APPROACH,
                    "engage/offense/charge_release",
                    "engage/offense/leap_release",
                ]
                .contains(&row.state.as_str())
            })
            .all(|row| !row.has_destination),
        "every pose and planted strike holds its ground; only the charge and the leap run"
    );
}

#[test]
fn reference_enemy_routes_slam_only_and_jab_ranges_to_their_named_attacks() {
    let graph = legacy_reference_behavior_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(3.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "alert"), 50.0);
    // Routing, not pacing: the slam's held turn would space the jab out.
    opt_out_of_attack_budget(&mut reg, &mut runtime, enemy);

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "attack_slam");
    assert_eq!(enemy_animation(&reg, enemy), "attack_slam");
    assert_approx_distance(
        player_hp(&reg, pawn),
        86.0,
        "the slam-only reach applies the slam's damage",
    );

    let mut pawn_transform = *reg.get_component::<Transform>(pawn).unwrap();
    pawn_transform.position.x = 1.5;
    reg.set_component(pawn, pawn_transform).unwrap();
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "attack_jab",
        "the short-reach row is declared first and wins when both ranges are true"
    );
    assert_eq!(enemy_animation(&reg, enemy), "attack_jab");
    assert_approx_distance(
        player_hp(&reg, pawn),
        78.0,
        "the close-range routing applies the jab's distinct damage",
    );
}

#[test]
fn named_attack_cooldowns_decrement_independently_across_a_state_switch() {
    let graph = legacy_reference_behavior_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(1.5, 0.0, 0.0));
    let mut brain = authored_brain(&graph, "attack_jab");
    brain
        .attack_cooldown_remaining_ms
        .insert("slam".to_string(), 500.0);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    let cooldowns = &reg
        .get_component::<BrainComponent>(enemy)
        .unwrap()
        .attack_cooldown_remaining_ms;
    assert_approx_distance(cooldowns["jab"], 1200.0, "jab re-arms only itself");
    assert_approx_distance(
        cooldowns["slam"],
        484.0,
        "the idle slam timer only receives this tick's decrement",
    );

    let mut pawn_transform = *reg.get_component::<Transform>(pawn).unwrap();
    pawn_transform.position.x = 3.0;
    reg.set_component(pawn, pawn_transform).unwrap();
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "alert");
    let cooldowns = &reg
        .get_component::<BrainComponent>(enemy)
        .unwrap()
        .attack_cooldown_remaining_ms;
    assert_approx_distance(
        cooldowns["jab"],
        1184.0,
        "jab keeps counting while inactive",
    );
    assert_approx_distance(cooldowns["slam"], 468.0, "slam keeps its own schedule");

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "attack_slam");
    let cooldowns = &reg
        .get_component::<BrainComponent>(enemy)
        .unwrap()
        .attack_cooldown_remaining_ms;
    assert_approx_distance(
        cooldowns["jab"],
        1168.0,
        "switching to slam cannot reset jab's timer",
    );
    assert_approx_distance(
        cooldowns["slam"],
        452.0,
        "switching to slam does not re-arm its still-cooling timer",
    );
}

#[test]
fn named_attack_cooldowns_keep_decrementing_while_aggro_is_closed() {
    let graph = legacy_reference_behavior_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut brain = authored_brain(&graph, "attack_jab");
    brain.aggro_armed = false;
    brain
        .attack_cooldown_remaining_ms
        .insert("jab".to_string(), 400.0);
    brain
        .attack_cooldown_remaining_ms
        .insert("slam".to_string(), 725.0);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.1);

    let cooldowns = &reg
        .get_component::<BrainComponent>(enemy)
        .unwrap()
        .attack_cooldown_remaining_ms;
    assert_approx_distance(
        cooldowns["jab"],
        300.0,
        "the closed aggro gate does not freeze the current attack's timer",
    );
    assert_approx_distance(
        cooldowns["slam"],
        625.0,
        "the closed aggro gate does not freeze an inactive attack's timer",
    );
}

#[test]
fn graph_reseat_preserves_same_name_and_dead_cooldown_entries() {
    let original = legacy_reference_behavior_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        authored_brain(&original, "alert"),
        50.0,
    );
    run_ai_tick(&mut reg, &mut runtime, 0.0);

    let replacement = reference_single_attack_graph();
    let mut brain = reg.get_component::<BrainComponent>(enemy).unwrap().clone();
    brain.graph = BrainComponent::from_graph(&replacement).graph;
    assert!(brain.enter_activity_at(0, graph_activity_index(&replacement, "alert").unwrap(),));
    brain
        .attack_cooldown_remaining_ms
        .insert("jab".to_string(), 400.0);
    brain
        .attack_cooldown_remaining_ms
        .insert("slam".to_string(), 725.0);
    reg.set_component(enemy, brain).unwrap();

    run_ai_tick(&mut reg, &mut runtime, 0.1);

    let cooldowns = &reg
        .get_component::<BrainComponent>(enemy)
        .unwrap()
        .attack_cooldown_remaining_ms;
    assert_approx_distance(
        cooldowns["jab"],
        300.0,
        "a same-named attack inherits its timer through a graph reseat",
    );
    assert_approx_distance(
        cooldowns["slam"],
        625.0,
        "an attack removed by the reseat remains as a harmless counting-down entry",
    );
}

#[test]
fn attack_cooldown_fact_uses_the_pretransition_attack_and_zero_for_nonattack_states() {
    let graph = test_behavior_graph!({
        initial: "jab".to_string(),
        activities: BTreeMap::from([
            (
                "jab".to_string(),
                authored_state(
                    "attack_jab",
                    MotionVerb::Hold,
                    Some(ActionVerb::attack("jab")),
                ),
            ),
            (
                "slam".to_string(),
                authored_state(
                    "attack_slam",
                    MotionVerb::Hold,
                    Some(ActionVerb::attack("slam")),
                ),
            ),
            (
                "rest".to_string(),
                authored_state(
                    "idle",
                    MotionVerb::Hold,
                    None,
                ),
            ),
            (
                "observed_zero".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
            (
                "unseeded_slam".to_string(),
                authored_state(
                    "attack_slam",
                    MotionVerb::Hold,
                    Some(ActionVerb::attack("slam")),
                ),
            ),
        ]),
        transitions: BTreeMap::from([
            (
                "jab".to_string(),
                vec![edge(
                    "slam",
                    IrNode::Gt {
                        a: Box::new(brain_input("@brain.attackCooldownMs")),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(250.0),
                        }),
                    },
                )],
            ),
            (
                "rest".to_string(),
                vec![edge(
                    "observed_zero",
                    IrNode::Le {
                        a: Box::new(brain_input("@brain.attackCooldownMs")),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(0.0),
                        }),
                    },
                )],
            ),
            (
                "unseeded_slam".to_string(),
                vec![edge(
                    "observed_zero",
                    IrNode::Le {
                        a: Box::new(brain_input("@brain.attackCooldownMs")),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(0.0),
                        }),
                    },
                )],
            ),
        ]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([
            (
                "jab".to_string(),
                AttackParams {
                    strike: None,
                    sound: None,
                    weapon: None,
                    damage: Some(8.0),
                    max_range: Some(2.0),
                    cooldown_ms: Some(1200.0),
                    engagement_radius: None,
                    standoff_distance: None,
                    queue_range: None,
                    damage_type: None,
                    draws: None,
                    mode: None,
                },
            ),
            (
                "slam".to_string(),
                AttackParams {
                    strike: None,
                    sound: None,
                    weapon: None,
                    damage: Some(14.0),
                    max_range: Some(3.5),
                    cooldown_ms: Some(1800.0),
                    engagement_radius: Some(3.5),
                    standoff_distance: None,
                    queue_range: None,
                    damage_type: None,
                    draws: None,
                    mode: None,
                },
            ),
        ]),
        engagement_radius: None,
        move_speed: 3.0,
    });

    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(1.5, 0.0, 0.0));
    let mut brain = authored_brain(&graph, "jab");
    brain
        .attack_cooldown_remaining_ms
        .insert("jab".to_string(), 400.0);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.1);
    let brain = reg.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(brain.state_name(), Some("slam"));
    assert_approx_distance(
        brain.attack_cooldown_remaining_ms["jab"],
        300.0,
        "the transition guard saw the pre-transition jab timer after this tick's decrement",
    );
    assert_approx_distance(
        brain.attack_cooldown_remaining_ms["slam"],
        1800.0,
        "the post-transition slam is the attack that fires and re-arms",
    );
    assert_approx_distance(
        player_hp(&reg, pawn),
        86.0,
        "post-transition slam damage lands",
    );

    let mut zero_fact_brain = authored_brain(&graph, "rest");
    zero_fact_brain
        .attack_cooldown_remaining_ms
        .insert("jab".to_string(), 400.0);
    let zero_fact_enemy = spawn_enemy(&mut reg, Vec3::new(8.0, 0.0, 0.0), zero_fact_brain, 50.0);
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        reg.get_component::<BrainComponent>(zero_fact_enemy)
            .unwrap()
            .state_name(),
        Some("observed_zero"),
        "a non-attack state feeds zero regardless of another named timer"
    );

    let mut missing_entry_brain = authored_brain(&graph, "unseeded_slam");
    missing_entry_brain
        .attack_cooldown_remaining_ms
        .insert("jab".to_string(), 400.0);
    let missing_entry_enemy = spawn_enemy(
        &mut reg,
        Vec3::new(12.0, 0.0, 0.0),
        missing_entry_brain,
        50.0,
    );
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    let missing_entry_brain = reg
        .get_component::<BrainComponent>(missing_entry_enemy)
        .unwrap();
    assert_eq!(
        missing_entry_brain.state_name(),
        Some("observed_zero"),
        "the current attack state reads zero when its named timer has no map entry"
    );
    assert!(
        !missing_entry_brain
            .attack_cooldown_remaining_ms
            .contains_key("slam"),
        "reading the missing cooldown fact does not materialize an entry"
    );
}

/// Target loss must stand the graph down into its active patrol in one tick
/// rather than walking `attack_jab` through an unrelated local exit first.
#[test]
fn reference_graph_stands_down_from_attack_in_one_tick_when_the_target_is_lost() {
    let graph = legacy_reference_behavior_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    // No player pawn is spawned at all — the disconnect / level-transition /
    // last-co-op-pawn-leaves case.
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        authored_brain(&graph, "attack_jab"),
        50.0,
    );
    assert_eq!(enemy_state_name(&reg, enemy), "attack_jab");

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "patrol",
        "losing the target must stand the brain down in ONE tick, not walk it \
         back through the pursuit state on the distance sentinel",
    );
    assert_eq!(
        enemy_animation(&reg, enemy),
        graph.envelope.activities[&graph.envelope.initial]
            .animation
            .as_deref()
            .unwrap(),
        "a stationary patrol substitutes the graph's distinct rest animation",
    );
    assert_eq!(
        enemy_destination(&reg, enemy),
        Some(Vec3::new(6.0, 0.0, 0.0)),
        "the active patrol stand-down resumes its persisted route instead of parking",
    );
}

#[test]
fn reference_graph_enters_retreat_from_chase_and_either_attack_beyond_its_authored_leash() {
    for state in ["alert", "attack_jab", "attack_slam"] {
        let graph = legacy_reference_behavior_graph();
        let mut reg = EntityRegistry::new();
        let mut runtime = AiRuntime::deciding_every_tick();
        let target = spawn_player(&mut reg, Vec3::new(105.0, 0.0, 0.0));
        let mut brain = authored_brain(&graph, state);
        brain.acquired_target = Some(target);
        let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
        set_enemy_position(&mut reg, enemy, Vec3::new(101.0, 0.0, 0.0));

        run_ai_tick(&mut reg, &mut runtime, 0.016);

        assert_eq!(
            enemy_state_name(&reg, enemy),
            "retreat",
            "the authored distanceFromAnchor leash must route `{state}` to retreat in one tick",
        );
        assert_eq!(enemy_acquired_target(&reg, enemy), None);
        assert_eq!(
            enemy_destination(&reg, enemy),
            Some(Vec3::ZERO),
            "retreat from `{state}` begins steering toward the spawn anchor",
        );
    }
}

#[test]
fn reference_alert_prioritizes_leash_retreat_when_attack_range_is_also_true() {
    let graph = legacy_reference_behavior_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let target = spawn_player(&mut reg, Vec3::new(101.5, 0.0, 0.0));
    let mut brain = authored_brain(&graph, "alert");
    brain.acquired_target = Some(target);
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    set_enemy_position(&mut reg, enemy, Vec3::new(101.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "retreat",
        "first-true-wins must choose the leash edge before the simultaneously true attack edge",
    );
    assert_eq!(enemy_acquired_target(&reg, enemy), None);
    assert_eq!(enemy_destination(&reg, enemy), Some(Vec3::ZERO));
}

// ---------------------------------------------------------------------------
// Acceptance: impact policy writes `@state.*`, an authored interrupt reads it
// ---------------------------------------------------------------------------

/// The flinch shape: `pursuit_graph` plus a `flinch` state and the any-state
/// interrupt that enters it when a per-entity `flinched` field is set.
fn flinchable_graph() -> BehaviorGraphDescriptor {
    let mut graph = pursuit_graph();
    graph.envelope.activities.insert(
        "flinch".to_string(),
        authored_state("death", MotionVerb::Hold, None),
    );
    graph.envelope.transitions.insert(
        "*".to_string(),
        vec![edge(
            "flinch",
            IrNode::Ge {
                a: Box::new(brain_input("@state.flinched")),
                b: Box::new(IrNode::Const {
                    value: IrValue::Number(1.0),
                }),
            },
        )],
    );
    graph
}

/// An impact policy that sets `@state.flinched` on any `flinchable` entity
/// the damage chokepoint reports a hit on — the authored half of the flinch
/// shape, exactly as a mod would declare it.
fn flinch_impact_policy() -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: "reference_flinch".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some("flinchable".to_string()),
        policy: vec![serde_json::json!({
            "primitive": "setState",
            "target": "@impact.target",
            "args": {
                "name": "flinched",
                "value": { "op": "const", "value": 1.0 },
            },
        })],
    }
}

#[test]
fn an_impact_policy_write_fires_an_authored_state_interrupt_on_the_next_tick() {
    let graph = flinchable_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);
    reg.set_tags(enemy, vec!["flinchable".to_string()])
        .expect("enemy is live");

    let mut policies = ImpactPolicyRuntime::new(ScriptCtx::new());
    policies.replace_global_events(vec![flinch_impact_policy()]);

    // Baseline: nothing has written the field, so the interrupt stays false and
    // the state-local edge decides the tick.
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&reg, enemy), "charge");

    // A weapon lands on the enemy. The chokepoint publishes the dispatch and
    // the policy writes `@state.flinched` inside the same tick.
    apply_damage_with_context(
        &mut reg,
        enemy,
        &DamagePayload {
            amount: 5.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        },
        DamageContext::new("test.weapon", DamageProducer::InTick),
    );
    policies.evaluate_pending_in_registry(&mut reg);
    assert_eq!(
        reg.get_component::<EntityStateComponent>(enemy)
            .expect("spawn seeds entity state")
            .get("flinched"),
        1.0,
        "the impact policy wrote the per-entity field the guard reads"
    );

    // Next AI tick: the authored wildcard row reads that field and wins over
    // the active activity's own rows.
    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        enemy_state_name(&reg, enemy),
        "flinch",
        "an authored `@state` interrupt fires on the first AI tick after the write"
    );
}

// ---------------------------------------------------------------------------
// Acceptance: guards run on every armed tick, with or without a target
//
// The aggro gate is the ONE thing upstream of guard evaluation. Having no pawn
// to chase is not: the brain evaluates its whole guard set against the no-target
// facts (`@brain.hasTarget` false, `@brain.targetDistance` at its sentinel).
// These drive the real tick — evaluating the scope directly would not prove the
// tick ever reaches it.
// ---------------------------------------------------------------------------

#[test]
fn an_armed_enemy_with_no_target_still_fires_its_interrupts() {
    // The monster-closet shape: a sealed enemy nobody is standing in front of
    // takes a hit and must still flinch. Before guards ran without a target this
    // was unreachable — the aggro gate is open, there is simply nobody to chase.
    let graph = flinchable_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    // Deliberately no player pawn: nothing for the engine floor to acquire.
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        enemy_state_name(&reg, enemy),
        "rest",
        "no guard is true yet, so the brain stays where it is"
    );

    reg.entity_state_mut(enemy)
        .expect("spawn seeds entity state")
        .set("flinched", 1.0);
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "flinch",
        "an interrupt reaches a brain that has no target to chase"
    );
}

/// `pursuit_graph` with `rest` re-armed to expose what a guard SEES when there
/// is no target: one edge reads `@brain.hasTarget` directly, the other is a bare
/// range guard that has to read false through the no-target sentinel.
fn target_probe_graph() -> BehaviorGraphDescriptor {
    let mut graph = pursuit_graph();
    graph.envelope.transitions.insert(
        "rest".to_string(),
        vec![
            edge("charge", brain_input(BRAIN_HAS_TARGET_INPUT)),
            edge("strike", target_within(16.0)),
        ],
    );
    graph
}

#[test]
fn with_no_target_a_has_target_guard_and_a_bare_range_guard_both_read_false() {
    let graph = target_probe_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "rest"), 50.0);

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "rest",
        "`hasTarget` is false and the sentinel distance fails a bare range \
         guard, so neither edge fires"
    );

    // The same two guards, now with a pawn to read: `hasTarget` is declared
    // first, so it is the one that wins.
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(enemy_state_name(&reg, enemy), "charge");
}

#[test]
fn a_closed_aggro_gate_evaluates_no_guards_at_all() {
    // An interrupt that cannot be false: if the gate consulted the guards for
    // any reason, this brain would land in `panic`. It must land in `initial`.
    let graph = interrupt_graph(vec![edge(
        "panic",
        IrNode::Const {
            value: IrValue::Bool(true),
        },
    )]);
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let mut brain = authored_brain(&graph, "charge");
    brain.aggro_armed = false;
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    // A stale destination from before the gate closed, so the stand-down's
    // clear is observable.
    agent_steering::set_destination(&mut reg, enemy, Vec3::new(5.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        graph.envelope.initial,
        "a closed gate forces `initial` without consulting a single guard"
    );
    assert_eq!(enemy_acquired_target(&reg, enemy), None);
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "standing down clears steering"
    );

    set_enemy_aggro_armed(&mut reg, enemy, true);
    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "panic",
        "re-arming lets the same interrupt through immediately"
    );
}

#[test]
fn a_brain_seated_outside_its_graph_recovers_to_the_initial_state() {
    // A graph swapped under a persisted activity-path slot leaves the brain
    // pointing at no declared activity. The tick is TOTAL: it re-seats rather than wedging,
    // and warns once for the enemy.
    let graph = pursuit_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut brain = authored_brain(&graph, "rest");
    brain.active_activity_path[0] = 99;
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, brain, 50.0);
    spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));

    run_ai_tick(&mut reg, &mut runtime, 0.016);

    assert_eq!(
        enemy_state_name(&reg, enemy),
        "charge",
        "the invalid path re-seats through the initial activity, whose true guard is evaluated immediately"
    );
    assert!(
        runtime.reseat_warned.contains(&enemy),
        "the re-seat reports through the entity-keyed warn latch: {:?}",
        runtime.reseat_warned
    );
    assert!(
        runtime.warned.is_empty(),
        "the re-seat is entity-keyed, so it must not add a per-spawn string to \
         the content latch: {:?}",
        runtime.warned
    );
}

// ---------------------------------------------------------------------------
// Acceptance: a named attack's `maxRange` gates damage, and engagement is not
// motion-shaped
// ---------------------------------------------------------------------------

/// A stand-and-swing graph: one state, `hold` motion plus the `attack` action
/// and no exits at all. Nothing but the engine's named `maxRange` gate can stop it
/// dealing damage, and nothing but the ENGAGED test can make it hold a target or
/// turn toward one.
fn standing_attack_graph() -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "strike".to_string(),
        activities: BTreeMap::from([(
            "strike".to_string(),
            authored_state(
                "attack",
                MotionVerb::Hold,
                Some(ActionVerb::attack("attack")),
            ),
        )]),
        transitions: BTreeMap::new(),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(8.0),
                max_range: Some(2.0),
                cooldown_ms: Some(1000.0),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: None,
        move_speed: 3.5,
    })
}

fn standing_projectile_attack_graph(weapon_name: &str) -> BehaviorGraphDescriptor {
    let mut graph = standing_attack_graph();
    graph.attacks.insert(
        "attack".to_string(),
        AttackParams {
            strike: None,
            sound: None,
            weapon: Some(weapon_name.to_string()),
            damage: None,
            max_range: None,
            cooldown_ms: None,
            engagement_radius: None,
            standoff_distance: None,
            queue_range: None,
            damage_type: None,
            draws: None,
            mode: None,
        },
    );
    graph
}

fn projectile_weapon_descriptor(
    canonical_name: &str,
    range: f32,
    damage: f32,
    cooldown_ms: f32,
) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(canonical_name.to_string()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: Some(WeaponDescriptor {
            secondary_route: None,
            sounds: None,
            knockback: None,
            damage,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            range,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                cooldown_ms,
            ),
            secondary: None,
            resolution: ResolutionMode::Projectile,
            projectile: Some(ProjectileDescriptor {
                ghost: false,
                speed: 18.0,
                radius: 0.1,
                lifetime_ms: 1_000.0,
                visual: ProjectileVisual {
                    body: ProjectileBodyVisual::Sprite {
                        sprite: "sprites/projectiles/test-bolt.png".to_string(),
                        size: 0.25,
                        opacity: 1.0,
                        rotation: 0.0,
                        tint: [1.0, 1.0, 1.0],
                        emissive: 0.0,
                        frame_duration_ms: None,
                    },
                    trail: None,
                    light: None,
                    impact_light: None,
                },
            }),
            splash: None,
            credit_source: Some("enemy.rifle".to_string()),
            viewmodel: None,
            placement: None,
            viewmodel_motion: None,
            clips: None,
            glow: None,
            muzzle_offset: None,
            resource: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        }),
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

fn projectile_ids(registry: &EntityRegistry) -> Vec<EntityId> {
    registry
        .iter_with_kind(postretro_entities::ComponentKind::Projectile)
        .map(|(id, _)| id)
        .collect()
}

fn reset_enemy_fire_latch(registry: &mut EntityRegistry, enemy: EntityId) {
    let mut brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("test enemy carries a brain")
        .clone();
    brain.attacks_fired_in_activity.fill(0);
    brain.attack_cooldown_remaining_ms.clear();
    registry
        .set_component(enemy, brain)
        .expect("test enemy remains live");
}

/// A minimal hold-at-standoff offense cycle. Its nested `aim` leaf deliberately
/// exposes no action while the parent move selector remains capable of chasing,
/// matching the committed ranged-aim shape without relying on demo content.
fn committed_aim_graph(aim_ms: f32, fire_ms: f32) -> BehaviorGraphDescriptor {
    let elapsed_at_least = |duration_ms| IrNode::Ge {
        a: Box::new(brain_input(BRAIN_TIME_IN_ACTIVITY_MS_INPUT)),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(duration_ms),
        }),
    };
    let offense = BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
        rest_exits: Default::default(),
        initial: "aim".to_string(),
        activities: BTreeMap::from([
            (
                "aim".to_string(),
                authored_state("idle_aiming", MotionVerb::Hold, None),
            ),
            (
                "fire".to_string(),
                authored_state(
                    "shoot",
                    MotionVerb::Hold,
                    Some(ActionVerb::Attack {
                        name: "shoot".to_string(),
                        at: None,
                        at_default: false,
                    }),
                ),
            ),
        ]),
        transitions: BTreeMap::from([
            (
                "aim".to_string(),
                vec![edge("fire", elapsed_at_least(aim_ms))],
            ),
            (
                "fire".to_string(),
                vec![edge("aim", elapsed_at_least(fire_ms))],
            ),
        ]),
    });
    test_behavior_graph!({
        initial: "engage".to_string(),
        activities: BTreeMap::from([(
            "engage".to_string(),
            BehaviorActivityDescriptor {
                pose: None,
                flinch_to: None,
                staggered: false,
                passes: None,
                sound: None,
                animation: Some("idle_aiming".to_string()),
                motion: None,
                action: None,
                on_enter: None,
                facing: None,
                reposition: None,
                attack_turn: None,
                speed: None,
                layers: BTreeMap::from([
                    (
                        "move".to_string(),
                        BehaviorLayerDescriptor::Selector(vec![
                            BehaviorSelectorEntry::Row(BehaviorSelectorRow {
                                when: Some(IrNode::Const {
                                    value: IrValue::Bool(true),
                                }),
                                motion: Some(MotionVerb::Hold),
                                action: None,
                            }),
                            BehaviorSelectorEntry::Motion(MotionVerb::ChaseTarget),
                        ]),
                    ),
                    ("offense".to_string(), offense),
                ]),
            },
        )]),
        transitions: BTreeMap::new(),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "shoot".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(TEST_ATTACK_DAMAGE),
                max_range: Some(5.0),
                cooldown_ms: Some(0.0),
                engagement_radius: Some(5.0),
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: Some(5.0),
        move_speed: TEST_MOVE_SPEED,
    })
}

#[test]
fn an_attack_state_deals_no_damage_outside_attack_range() {
    let graph = standing_attack_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "strike"), 50.0);

    let events = run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert!(
        events.is_empty(),
        "an out-of-range swing raises no attack event"
    );
    assert_eq!(
        player_hp(&reg, pawn),
        100.0,
        "the named attack's `maxRange` gates damage, not just the authored transitions"
    );
    assert_eq!(
        enemy_state_name(&reg, enemy),
        "strike",
        "the state is unchanged: only the action was gated"
    );
    set_enemy_yaw(&mut reg, enemy, std::f32::consts::PI);
    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);
    run_ticks_until_facing_converges(
        &mut reg,
        &mut runtime,
        enemy,
        Vec3::X,
        "an out-of-range, stopped attack state still faces its retained target",
    );
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "a hold attack state outside every maxRange keeps its standoff instead of chasing"
    );

    // The same state, the same cooldown, the pawn now inside the range.
    let mut transform = *reg.get_component::<Transform>(pawn).unwrap();
    transform.position = Vec3::new(1.0, 0.0, 0.0);
    reg.set_component(pawn, transform).unwrap();

    let events = run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        events,
        vec![ENEMY_ATTACK_EVENT],
        "the dwell latch fires once when its range gate first opens"
    );
    assert_eq!(player_hp(&reg, pawn), 92.0);
}

#[test]
fn projectile_weapon_attack_uses_resolved_range_and_damages_on_later_projectile_tick() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::new(3.0, 0.0, 0.0));
    let mut player_health = registry
        .get_component::<HealthComponent>(pawn)
        .expect("test pawn carries health")
        .clone();
    player_health.hitbox = Some(Hitbox {
        half_extents: Vec3::new(0.25, 1.0, 0.25),
        offset: Vec3::ZERO,
    });
    registry
        .set_component(pawn, player_health)
        .expect("test pawn remains live");
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );

    let events = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    )
    .events
    .into_iter()
    .filter_map(|emission| emission.address)
    .collect::<Vec<_>>();
    assert!(
        events.is_empty(),
        "the resolved weapon range gates the fire"
    );
    assert!(projectile_ids(&registry).is_empty());
    assert_eq!(player_hp(&registry, pawn), 100.0);

    let mut pawn_transform = *registry
        .get_component::<Transform>(pawn)
        .expect("test pawn has a transform");
    pawn_transform.position = Vec3::X;
    registry
        .set_component(pawn, pawn_transform)
        .expect("test pawn remains live");

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );
    assert_eq!(event_addresses(&result.events), vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(
        player_hp(&registry, pawn),
        100.0,
        "a projectile fire tick does not apply contact damage"
    );
    let projectiles = projectile_ids(&registry);
    let [projectile] = projectiles.as_slice() else {
        panic!("the resolved projectile attack must materialize exactly one projectile");
    };
    let projectile = *projectile;
    assert_eq!(
        result.projectile_spawns,
        vec![crate::sim::EnemyProjectilePresentationSpawn {
            projectile,
            descriptor_class: "enemy.rifle".to_string(),
        }],
        "the AI stage surfaces the gameplay id with its resolved weapon class for the host mirror"
    );
    let component = registry
        .get_component::<postretro_entities::components::projectile::ProjectileComponent>(
            projectile,
        )
        .expect("enemy fire attaches the common projectile component");
    assert_eq!(component.owner_pawn, enemy);
    assert_eq!(component.owner_weapon, enemy);
    assert_eq!(component.predicted_shot_id, None);
    assert!(
        component.spawned,
        "the common spawn grace owns the fire tick"
    );
    assert_eq!(component.credit_source, "enemy.rifle");
    assert!((component.damage - 13.0).abs() <= EPS);
    assert!((component.remaining_range - 2.0).abs() <= EPS);
    assert_eq!(
        registry
            .get_component::<Transform>(projectile)
            .expect("projectile carries the enemy-eye origin")
            .position,
        // With no hitbox and no navmesh, the eye is at the feet.
        Vec3::new(0.0, -0.9, 0.0)
    );
    assert!(
        (Vec3::from_array(component.direction) - Vec3::new(1.0, 1.4, 0.0).normalize()).length()
            <= EPS,
        "projectile direction follows the same enemy-eye-to-target-aim segment as the fire gate"
    );

    let registry = Rc::new(RefCell::new(registry));
    let world = CollisionWorld::new();
    let hit_zones = HitZoneStore::new();
    let mut ignore_impact = |_: &mut EntityRegistry| {};
    crate::sim::advance(
        &registry,
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        &postretro_physics::collision::moving::CombinedCollisionWorld::static_only(
            &world,
            postretro_physics::collision::MovingBody::Nobody,
        ),
        &hit_zones,
        0.0,
        1.0 / 60.0,
        &mut ignore_impact,
    );
    assert_eq!(
        player_hp(&registry.borrow(), pawn),
        100.0,
        "spawn grace prevents an impact during the fire tick's projectile pass"
    );

    crate::sim::advance(
        &registry,
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        &postretro_physics::collision::moving::CombinedCollisionWorld::static_only(
            &world,
            postretro_physics::collision::MovingBody::Nobody,
        ),
        &hit_zones,
        0.0,
        1.0,
        &mut ignore_impact,
    );
    let registry = registry.borrow();
    assert_eq!(player_hp(&registry, pawn), 87.0);
    assert!(!registry.exists(projectile));
    let [credit] = registry
        .get_component::<HealthComponent>(pawn)
        .expect("target keeps health after the impact")
        .contributor_ledger
        .entries()
    else {
        panic!("projectile impact must reach the shared damage chokepoint");
    };
    assert_eq!(credit.source_id, "enemy.rifle");
    assert_eq!(credit.last_attacker, Some(enemy));
    assert_eq!(credit.last_weapon, Some(enemy));
}

// Regression: a failed projectile spawn used to consume the AI fire latch and
// publish presentation/event work even though the registry rejected the body.
#[test]
fn registry_exhaustion_rejects_projectile_attack_without_fire_side_effects() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let mut descriptor = projectile_weapon_descriptor("enemy.rifle", 2.0, 13.0, 300.0);
    descriptor.weapon.as_mut().unwrap().resource = Some(
        serde_json::from_value(serde_json::json!({
            "kind": "ammo", "type": "bullets", "magazine": 3, "reserve": 0
        }))
        .unwrap(),
    );
    let descriptors = [descriptor];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let _pawn = spawn_player(&mut registry, Vec3::X);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    registry.set_test_capacity_limit(2);

    let capture = LogCapture::start();
    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 1,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );

    capture.assert_logged_once(
        Level::Warn,
        "[Weapon] entity registry exhausted; dropping projectile launch",
    );
    assert!(event_addresses(&result.events).is_empty());
    assert!(result.projectile_spawns.is_empty());
    assert!(projectile_ids(&registry).is_empty());
    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("rejected actor keeps its brain");
    assert_eq!(brain.activity_attack_count(0), Some(0));
    assert!(!brain.attack_cooldown_remaining_ms.contains_key("attack"));
    let weapon = runtime.weapons.weapon(enemy, "enemy.rifle").unwrap();
    assert_eq!(weapon.magazine, 3);
    assert_eq!(
        weapon.state,
        postretro_entities::components::wieldable_state::WieldableState::Idle
    );
    assert!(weapon.cooldown_remaining_ms.abs() <= EPS);
    assert!(weapon.bloom_idle_ms.abs() <= EPS);
    assert_eq!(weapon.shells_fired, 0);
    assert!(weapon.activation_programs.primary.is_some());
    let installed = std::sync::Arc::clone(weapon.activation_programs.primary.as_ref().unwrap());
    registry.set_test_capacity_limit(3);
    let retried = tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1);
    assert_eq!(retried.projectile_spawns.len(), 1);
    let weapon = runtime.weapons.weapon(enemy, "enemy.rifle").unwrap();
    assert_eq!(weapon.magazine, 2);
    assert_eq!(weapon.shells_fired, 1);
    assert!(std::sync::Arc::ptr_eq(
        weapon.activation_programs.primary.as_ref().unwrap(),
        &installed
    ));
}

#[test]
fn live_projectile_attack_refreshes_reloaded_weapon_and_disables_invalid_replacements() {
    // Regression: weapon-only hot reload left a live enemy firing the prior
    // resolved tuning and visual, including after the weapon became invalid.
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let mut data = DataRegistry::new();
    data.replace_entity_types(vec![projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        3.0,
        500.0,
    )]);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let _pawn = spawn_player(&mut registry, Vec3::X);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );

    let first = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &data.entities,
            descriptor_generation: data.entity_types_generation(),
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );
    assert_eq!(event_addresses(&first.events), vec![ENEMY_ATTACK_EVENT]);
    reset_enemy_fire_latch(&mut registry, enemy);

    let mut reloaded = projectile_weapon_descriptor("enemy.rifle", 12.0, 19.0, 125.0);
    let weapon = reloaded
        .weapon
        .as_mut()
        .expect("test descriptor has weapon");
    weapon.credit_source = Some("enemy.rifle.reloaded".to_string());
    let projectile = weapon
        .projectile
        .as_mut()
        .expect("test descriptor has projectile tuning");
    projectile.speed = 42.0;
    projectile.radius = 0.3;
    projectile.lifetime_ms = 2_500.0;
    projectile.visual.body = ProjectileBodyVisual::Sprite {
        sprite: "sprites/projectiles/test-bolt.png".to_string(),
        size: 0.5,
        opacity: 0.75,
        rotation: 0.25,
        tint: [0.2, 0.4, 1.0],
        emissive: 3.0,
        frame_duration_ms: Some(50.0),
    };
    data.replace_entity_types(vec![reloaded.clone()]);

    let refreshed = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        // The canonical component preserves the earlier 500 ms recovery even
        // though this fixture cleared the separate brain attack latch.
        0.5,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &data.entities,
            descriptor_generation: data.entity_types_generation(),
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );
    assert_eq!(event_addresses(&refreshed.events), vec![ENEMY_ATTACK_EVENT]);
    let refreshed_projectile = refreshed
        .projectile_spawns
        .first()
        .expect("reloaded weapon still fires")
        .projectile;
    let component = registry
        .get_component::<postretro_entities::components::projectile::ProjectileComponent>(
            refreshed_projectile,
        )
        .expect("reloaded shot carries projectile state");
    assert!((component.remaining_range - 12.0).abs() <= EPS);
    assert!((component.damage - 19.0).abs() <= EPS);
    assert!((component.speed - 42.0).abs() <= EPS);
    assert!((component.radius - 0.3).abs() <= EPS);
    assert!((component.remaining_lifetime - 2.5).abs() <= EPS);
    assert_eq!(component.credit_source, "enemy.rifle.reloaded");
    let visual = registry
        .get_component::<SpriteVisual>(refreshed_projectile)
        .expect("reloaded projectile materializes its refreshed visual");
    assert_eq!(
        visual.collection,
        derive_collection_id(
            "sprites/projectiles/test-bolt.png",
            None,
            Some(50.0),
            3.0,
            None,
            None,
        )
    );
    assert!((visual.size - 0.5).abs() <= EPS);
    assert!((visual.opacity - 0.75).abs() <= EPS);
    assert!((visual.rotation - 0.25).abs() <= EPS);
    assert!(
        visual
            .tint
            .iter()
            .zip([0.2, 0.4, 1.0])
            .all(|(actual, expected)| (*actual - expected).abs() <= EPS)
    );
    assert!(
        (registry
            .get_component::<BrainComponent>(enemy)
            .expect("live enemy keeps its brain")
            .attack_cooldown_remaining_ms["attack"]
            - 125.0)
            .abs()
            <= EPS
    );

    let mut nonprojectile = reloaded;
    let weapon = nonprojectile
        .weapon
        .as_mut()
        .expect("test descriptor has weapon");
    weapon.resolution = ResolutionMode::Hitscan;
    weapon.projectile = None;
    data.replace_entity_types(vec![nonprojectile]);
    reset_enemy_fire_latch(&mut registry, enemy);
    let projectile_count = projectile_ids(&registry).len();
    let disabled_nonprojectile = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &data.entities,
            descriptor_generation: data.entity_types_generation(),
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );
    assert!(event_addresses(&disabled_nonprojectile.events).is_empty());
    assert_eq!(projectile_ids(&registry).len(), projectile_count);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .expect("live enemy keeps its brain")
            .activity_attack_count(0),
        Some(0)
    );

    data.replace_entity_types(Vec::new());
    reset_enemy_fire_latch(&mut registry, enemy);
    let disabled_missing = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &data.entities,
            descriptor_generation: data.entity_types_generation(),
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );
    assert!(event_addresses(&disabled_missing.events).is_empty());
    assert_eq!(projectile_ids(&registry).len(), projectile_count);
    assert!(
        !registry
            .get_component::<BrainComponent>(enemy)
            .expect("live enemy keeps its brain")
            .attack_cooldown_remaining_ms
            .contains_key("attack"),
        "invalid reload does not consume cooldown"
    );
}

fn tick_persistent_enemy_weapon(
    registry: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    descriptors: &[EntityTypeDescriptor],
    generation: u64,
) -> AiTickResult {
    run_ai_tick_with_navigation_and_impact(
        registry,
        runtime,
        1.0 / 60.0,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors,
            descriptor_generation: generation,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    )
}

#[test]
fn persistent_enemy_weapon_commits_waits_and_spends_each_accepted_shot() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let mut descriptor = projectile_weapon_descriptor("enemy.rifle", 2.0, 13.0, 300.0);
    let weapon = descriptor.weapon.as_mut().unwrap();
    weapon.primary = serde_json::from_value(serde_json::json!({
        "trigger": "press", "recoveryMs": 300,
        "steps": [{"kind":"shot"}, {"kind":"wait", "durationMs":20},
            {"kind":"shot"}, {"kind":"wait", "durationMs":20}, {"kind":"shot"}]
    }))
    .unwrap();
    weapon.resource = Some(
        serde_json::from_value(serde_json::json!({
            "kind": "ammo", "type": "bullets", "magazine": 2, "reserve": 0
        }))
        .unwrap(),
    );
    let descriptors = [descriptor];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::X);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    let mut shots = Vec::new();
    for tick in 0..8 {
        let result = tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1);
        for spawn in result.projectile_spawns {
            let projectile = registry
                .get_component::<ProjectileComponent>(spawn.projectile)
                .unwrap();
            shots.push((tick, projectile.source_shot.unwrap()));
        }
    }
    assert_eq!(
        shots.iter().map(|(tick, _)| *tick).collect::<Vec<_>>(),
        vec![0, 2]
    );
    assert_eq!(
        shots.iter().map(|(_, id)| id.ordinal).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(shots[0].1.activation(), shots[1].1.activation());
    let weapon = runtime.weapons.weapon(enemy, "enemy.rifle").unwrap();
    assert_eq!(weapon.magazine, 0);
    assert_eq!(weapon.shells_fired, 2);
    assert!(weapon.state.activation_cursor().is_none());
    assert!(weapon.cooldown_remaining_ms > 0.0);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .unwrap()
            .activity_attack_count(0),
        Some(2)
    );
}

#[test]
fn persistent_enemy_weapon_shared_attack_aliases_release_at_full_and_regenerate_once_per_tick() {
    // Regression: separate descriptor Arcs for two attack aliases repeatedly
    // refreshed/cancelled their one canonical component before charge completed.
    let mut graph = standing_projectile_attack_graph("enemy.rifle");
    graph
        .attacks
        .insert("same-weapon".to_string(), graph.attacks["attack"].clone());
    let mut descriptor = projectile_weapon_descriptor("enemy.rifle", 2.0, 10.0, 300.0);
    let weapon = descriptor.weapon.as_mut().unwrap();
    weapon.primary = serde_json::from_value(serde_json::json!({
        "trigger": "press", "recoveryMs": 300,
        "charge": {"minMs": 0, "fullMs": 50},
        "steps": [{"kind":"shot", "scale":{"damage":3}}]
    }))
    .unwrap();
    weapon.resource = Some(
        serde_json::from_value(serde_json::json!({
            "kind":"cell", "capacity":10, "costPerShot":2,
            "regenPerSecond":60, "regenDelayMs":0
        }))
        .unwrap(),
    );
    let descriptors = [descriptor];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::X);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    let first = tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1);
    assert!(first.projectile_spawns.is_empty());
    runtime
        .weapons
        .weapon_mut(enemy, "enemy.rifle")
        .unwrap()
        .cell
        .as_mut()
        .unwrap()
        .charge = 0.0;
    for _ in 0..2 {
        assert!(
            tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1)
                .projectile_spawns
                .is_empty()
        );
    }
    let fired = tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1);
    let [spawn] = fired.projectile_spawns.as_slice() else {
        panic!("one full-charge launch")
    };
    let projectile = registry
        .get_component::<ProjectileComponent>(spawn.projectile)
        .unwrap();
    assert!((projectile.damage - 30.0).abs() <= EPS);
    assert!(projectile.source_action.as_ref().unwrap().charge.is_some());
    let weapon = runtime.weapons.weapon(enemy, "enemy.rifle").unwrap();
    assert!((weapon.cell.unwrap().charge - 1.0).abs() <= EPS);
    assert_eq!(weapon.shells_fired, 1);
    assert!(weapon.state.activation_cursor().is_none());
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .unwrap()
            .activity_attack_count(0),
        Some(1)
    );
}

#[test]
fn persistent_enemy_weapon_replacement_cancels_waits_and_death_releases_storage() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let mut descriptor = projectile_weapon_descriptor("enemy.rifle", 2.0, 13.0, 300.0);
    let weapon = descriptor.weapon.as_mut().unwrap();
    weapon.primary = serde_json::from_value(serde_json::json!({
        "trigger":"press", "recoveryMs":300,
        "steps":[{"kind":"shot"}, {"kind":"wait", "durationMs":80}, {"kind":"shot"}]
    }))
    .unwrap();
    weapon.resource = Some(
        serde_json::from_value(serde_json::json!({
            "kind":"ammo", "type":"bullets", "magazine":5, "reserve":0
        }))
        .unwrap(),
    );
    let mut descriptors = [descriptor];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::X);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    let first = tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1);
    let launched = first.projectile_spawns[0].projectile;
    let original_action = registry
        .get_component::<ProjectileComponent>(launched)
        .unwrap()
        .source_action
        .clone()
        .unwrap();
    descriptors[0].weapon.as_mut().unwrap().damage = 50.0;
    for _ in 0..8 {
        assert!(
            tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 2)
                .projectile_spawns
                .is_empty()
        );
    }
    let weapon = runtime.weapons.weapon(enemy, "enemy.rifle").unwrap();
    assert_eq!(weapon.magazine, 4);
    assert!(weapon.state.activation_cursor().is_none());
    assert!(weapon.cooldown_remaining_ms > 0.0);
    let projectile = registry
        .get_component::<ProjectileComponent>(launched)
        .unwrap();
    assert!((projectile.damage - 13.0).abs() <= EPS);
    assert!(std::sync::Arc::ptr_eq(
        projectile.source_action.as_ref().unwrap(),
        &original_action
    ));
    let mut health = registry
        .get_component::<HealthComponent>(enemy)
        .unwrap()
        .clone();
    health.current = 0.0;
    registry.set_component(enemy, health).unwrap();
    assert!(
        tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 2)
            .projectile_spawns
            .is_empty()
    );
    assert!(
        runtime.weapons.weapon(enemy, "enemy.rifle").is_some(),
        "zero HP before the death sweep retains resources"
    );
    crate::scripting_systems::health::sweep_deaths_for_test(&mut registry);
    assert!(registry.npc_death_has_settled(enemy));
    tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 2);
    assert!(runtime.weapons.weapon(enemy, "enemy.rifle").is_none());
}

#[test]
fn persistent_enemy_weapon_suspension_cancels_without_refund_or_reinstall() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let mut descriptor = projectile_weapon_descriptor("enemy.rifle", 2.0, 13.0, 300.0);
    let weapon = descriptor.weapon.as_mut().unwrap();
    weapon.primary = serde_json::from_value(serde_json::json!({
        "trigger":"press", "recoveryMs":300,
        "steps":[{"kind":"shot"}, {"kind":"wait", "durationMs":80}, {"kind":"shot"}]
    }))
    .unwrap();
    weapon.resource = Some(
        serde_json::from_value(serde_json::json!({
            "kind":"ammo", "type":"bullets", "magazine":5, "reserve":0
        }))
        .unwrap(),
    );
    let descriptors = [descriptor];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::X);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    assert_eq!(
        tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1)
            .projectile_spawns
            .len(),
        1
    );
    let weapon = runtime.weapons.weapon(enemy, "enemy.rifle").unwrap();
    let installed = std::sync::Arc::clone(weapon.activation_programs.primary.as_ref().unwrap());
    let recovery = weapon.cooldown_remaining_ms;
    runtime.cancel_weapon_activations();
    let weapon = runtime.weapons.weapon(enemy, "enemy.rifle").unwrap();
    assert_eq!(weapon.magazine, 4);
    assert!((weapon.cooldown_remaining_ms - recovery).abs() <= EPS);
    assert!(weapon.state.activation_cursor().is_none());
    assert!(std::sync::Arc::ptr_eq(
        weapon.activation_programs.primary.as_ref().unwrap(),
        &installed
    ));
    for _ in 0..8 {
        assert!(
            tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1)
                .projectile_spawns
                .is_empty()
        );
    }
    assert_eq!(
        runtime
            .weapons
            .weapon(enemy, "enemy.rifle")
            .unwrap()
            .magazine,
        4
    );
}

#[test]
fn projectile_attack_rejects_degenerate_aim_before_fire_side_effects() {
    // Regression: a zero eye-to-aim vector spawned a malformed projectile and
    // consumed the attack latch, cooldown, and event.
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    // Its aim point, 0.5 m up, on the enemy's eye at its feet.
    let _pawn = spawn_player(&mut registry, Vec3::new(0.0, -1.4, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 1,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );

    assert!(event_addresses(&result.events).is_empty());
    assert!(result.projectile_spawns.is_empty());
    assert!(projectile_ids(&registry).is_empty());
    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("test enemy keeps its brain");
    assert_eq!(brain.activity_attack_count(0), Some(0));
    assert!(!brain.attack_cooldown_remaining_ms.contains_key("attack"));
}

#[test]
fn projectile_attack_accepts_finite_vertical_aim_direction() {
    // Regression: rejecting degenerate aim must not reject a finite vertical
    // direction, whose yaw gate intentionally preserves established behavior.
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let _pawn = spawn_player(&mut registry, Vec3::new(0.0, 0.5, 0.0));
    let _enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 1,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );

    assert_eq!(event_addresses(&result.events), vec![ENEMY_ATTACK_EVENT]);
    let projectile = result
        .projectile_spawns
        .first()
        .expect("vertical finite aim fires")
        .projectile;
    let component = registry
        .get_component::<postretro_entities::components::projectile::ProjectileComponent>(
            projectile,
        )
        .expect("vertical shot carries projectile state");
    assert!((Vec3::from_array(component.direction) - Vec3::Y).length() <= EPS);
}

// An enemy attack carries the attack it fired and the graph it came from, and
// its projectile records the weapon, so every sound resolves by descriptor.
#[test]
fn enemy_projectile_attack_emits_its_attack_cue_and_records_its_weapon() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::new(0.0, 0.5, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );

    let result = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 1,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    );

    let attacks: Vec<_> = result
        .events
        .iter()
        .filter(|emission| matches!(emission.cue, postretro_entities::AiCue::Attack { .. }))
        .collect();
    let [attack] = attacks.as_slice() else {
        panic!("one attack emission, got {:?}", result.events);
    };
    assert_eq!(attack.address.as_deref(), Some(ENEMY_ATTACK_EVENT));
    assert!(
        matches!(attack.emitter, postretro_entities::Emitter::Entity { id, .. } if id == enemy),
        "an enemy attack sounds from the enemy",
    );
    let postretro_entities::AiCue::Attack {
        graph: fired_from,
        attack: name,
    } = &attack.cue
    else {
        panic!("attack cue, got {:?}", attack.cue);
    };
    assert_eq!(name, "attack");
    assert_eq!(
        fired_from.attacks[name].weapon.as_deref(),
        Some("enemy.rifle"),
        "the cue's graph resolves the attack's weapon",
    );

    let projectile = result.projectile_spawns[0].projectile;
    let component = registry
        .get_component::<postretro_entities::components::projectile::ProjectileComponent>(
            projectile,
        )
        .expect("the attack spawned a projectile");
    assert_eq!(component.source_weapon.as_deref(), Some("enemy.rifle"));
    assert_eq!(attack.shot_id, component.source_shot);
    assert!(std::sync::Arc::ptr_eq(
        attack.action.as_ref().expect("fire retains its action"),
        component
            .source_action
            .as_ref()
            .expect("flight retains its action"),
    ));
}

#[test]
fn projectile_weapon_attack_into_a_wall_despawns_without_damage() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::X);
    let mut player_health = registry
        .get_component::<HealthComponent>(pawn)
        .expect("test pawn carries health")
        .clone();
    player_health.hitbox = Some(Hitbox {
        half_extents: Vec3::new(0.25, 1.0, 0.25),
        offset: Vec3::ZERO,
    });
    registry
        .set_component(pawn, player_health)
        .expect("test pawn remains live");
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );

    let events = run_ai_tick_with_navigation_and_impact(
        &mut registry,
        &mut runtime,
        0.016,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &descriptors,
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    )
    .events
    .into_iter()
    .filter_map(|emission| emission.address)
    .collect::<Vec<_>>();
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    let projectiles = projectile_ids(&registry);
    let [projectile] = projectiles.as_slice() else {
        panic!("enemy fire must create a projectile before it can be occluded");
    };
    let projectile = *projectile;
    let registry = Rc::new(RefCell::new(registry));
    let wall = wall_world(0.5, -1.0, 2.0);
    let hit_zones = HitZoneStore::new();
    let mut ignore_impact = |_: &mut EntityRegistry| {};
    crate::sim::advance(
        &registry,
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        &postretro_physics::collision::moving::CombinedCollisionWorld::static_only(
            &wall,
            postretro_physics::collision::MovingBody::Nobody,
        ),
        &hit_zones,
        0.0,
        1.0 / 60.0,
        &mut ignore_impact,
    );
    crate::sim::advance(
        &registry,
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        &postretro_physics::collision::moving::CombinedCollisionWorld::static_only(
            &wall,
            postretro_physics::collision::MovingBody::Nobody,
        ),
        &hit_zones,
        0.0,
        1.0,
        &mut ignore_impact,
    );

    let registry = registry.borrow();
    assert!(!registry.exists(projectile));
    assert_eq!(player_hp(&registry, pawn), 100.0);
    assert_eq!(
        registry
            .get_component::<HealthComponent>(pawn)
            .expect("target remains live")
            .contributor_ledger
            .entries()
            .len(),
        0,
        "world impact never routes damage through the target chokepoint"
    );
    assert!(registry.exists(enemy));
}

#[test]
fn latched_firing_leaf_rechecks_blocked_los_and_fires_once_when_clear() {
    // P1: a blocked entry keeps its per-leaf latch open. Once the shared
    // debounced verdict clears, the same dwell fires exactly once.
    let graph = standing_attack_graph();
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    set_enemy_yaw(&mut registry, enemy, std::f32::consts::FRAC_PI_2);
    let wall = wall_world(0.5, -1.0, 2.0);

    for _ in 0..=perception::LOS_GRACE_TICKS {
        let events =
            run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&wall));
        assert!(
            events.is_empty(),
            "covered firing dwell must not land damage"
        );
    }
    assert_eq!(player_hp(&registry, pawn), 100.0);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .unwrap()
            .activity_attack_count(0),
        Some(0),
        "a closed LOS gate leaves the current firing dwell unlatched"
    );

    let events = run_ai_tick_with_navigation(
        &mut registry,
        &mut runtime,
        0.016,
        None,
        Some(&CollisionWorld::new()),
    );
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(player_hp(&registry, pawn), 92.0);

    let events = run_ai_tick_with_navigation(
        &mut registry,
        &mut runtime,
        0.016,
        None,
        Some(&CollisionWorld::new()),
    );
    assert!(
        events.is_empty(),
        "one firing-leaf dwell lands at most one shot"
    );
    assert_eq!(player_hp(&registry, pawn), 92.0);
}

#[test]
fn occluded_candidate_is_not_acquired_on_a_decide() {
    // A decide tick's eligibility rejects a candidate whose line of sight is
    // blocked, though `acquisitionDue` reads true on it.
    let graph = test_behavior_graph!({
        initial: "rest".to_string(),
        activities: BTreeMap::from([
            (
                "rest".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
            (
                "due".to_string(),
                authored_state("idle", MotionVerb::Hold, None),
            ),
        ]),
        transitions: BTreeMap::from([(
            "rest".to_string(),
            vec![edge("due", brain_input(BRAIN_ACQUISITION_DUE_INPUT))],
        )]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    });
    let mut registry = EntityRegistry::new();
    let candidate_position = Vec3::new(35.0, 0.0, 0.0);
    let candidate = spawn_player(&mut registry, candidate_position);
    let mut brain = authored_brain(&graph, "rest");
    brain.schedule_identity = Some(identity_deciding_on(1));
    let enemy = spawn_enemy(&mut registry, Vec3::ZERO, brain, 50.0);
    let wall = wall_world(17.0, -1.0, 2.0);
    let mut runtime = AiRuntime::new();

    run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&wall));
    assert_eq!(
        enemy_state_name(&registry, enemy),
        "due",
        "acquisition ran on the decide",
    );
    assert_eq!(
        enemy_acquired_target(&registry, enemy),
        None,
        "the blocked hostile is ineligible on its decide",
    );
    assert_ne!(enemy_acquired_target(&registry, enemy), Some(candidate));
}

#[test]
fn retained_target_survives_los_loss_and_fire_grace_then_holds() {
    // P7: only fresh candidacy uses raw LOS. A target selected while clear stays
    // retained, and the existing debounced fire verdict alone controls shots.
    let graph = test_behavior_graph!({
        initial: "fire_a".to_string(),
        activities: BTreeMap::from([
            (
                "fire_a".to_string(),
                authored_state(
                    "attack",
                    MotionVerb::Hold,
                    Some(ActionVerb::attack("attack")),
                ),
            ),
            (
                "fire_b".to_string(),
                authored_state(
                    "attack",
                    MotionVerb::Hold,
                    Some(ActionVerb::attack("attack")),
                ),
            ),
        ]),
        transitions: BTreeMap::from([
            (
                "fire_a".to_string(),
                vec![edge(
                    "fire_b",
                    IrNode::Const {
                        value: IrValue::Bool(true),
                    },
                )],
            ),
            (
                "fire_b".to_string(),
                vec![edge(
                    "fire_a",
                    IrNode::Const {
                        value: IrValue::Bool(true),
                    },
                )],
            ),
        ]),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(TEST_ATTACK_DAMAGE),
                max_range: Some(TEST_ATTACK_RANGE),
                cooldown_ms: Some(0.0),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    });
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let target = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );
    let wall = wall_world(0.5, -1.0, 2.0);

    let events = run_ai_tick_with_navigation(
        &mut registry,
        &mut runtime,
        0.016,
        None,
        Some(&CollisionWorld::new()),
    );
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(target));

    for grace_tick in 1..=perception::LOS_GRACE_TICKS {
        let events =
            run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&wall));
        assert_eq!(
            events,
            vec![ENEMY_ATTACK_EVENT],
            "covered tick {grace_tick} remains inside the selected target's loss grace",
        );
        assert_eq!(enemy_acquired_target(&registry, enemy), Some(target));
    }

    let events = run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&wall));
    assert!(
        events.is_empty(),
        "the active attack state holds once the debounced verdict has expired",
    );
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(target));
}

// Regression: an in-range actionless aim cleared the retained target before
// covered LOS could reach the shared loss-grace verdict.
#[test]
fn actionless_committed_aim_retains_target_and_fires_through_los_grace() {
    let graph = committed_aim_graph(16.0, 1000.0);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let target = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );

    let events = run_ai_tick_with_navigation(
        &mut registry,
        &mut runtime,
        0.016,
        None,
        Some(&CollisionWorld::new()),
    );
    assert!(events.is_empty(), "the committed aim leaf has no action");
    assert_eq!(enemy_state_path(&registry, enemy), "engage/offense/aim");
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(target));

    let wall = wall_world(0.5, -1.0, 2.0);
    let events = run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&wall));
    assert_eq!(enemy_state_path(&registry, enemy), "engage/offense/fire");
    assert_eq!(enemy_acquired_target(&registry, enemy), Some(target));
    assert_eq!(
        events,
        vec![ENEMY_ATTACK_EVENT],
        "cover loss after an actionless committed aim reaches the retained target's LOS grace",
    );
    assert_eq!(player_hp(&registry, target), 92.0);
}

#[test]
fn retained_target_does_not_switch_to_a_closer_occluded_candidate_on_due_tick() {
    // P8: a due rescan can replace the incumbent only with an eligible fresh
    // candidate. LOS must gate this branch too, without LOS-gating A itself.
    let graph = pursuit_graph();
    let mut registry = EntityRegistry::new();
    let retained_position = Vec3::new(10.0, 0.0, 30.0);
    let retained = spawn_player(&mut registry, retained_position);
    let occluded = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let mut brain = authored_brain(&graph, "charge");
    brain.acquired_target = Some(retained);
    let enemy = spawn_enemy(&mut registry, Vec3::ZERO, brain, 50.0);
    // The narrow wall catches B's ray at z=0 but A's ray crosses its x-plane at
    // z=1.5, beyond the wall edge, so the incumbent is still plainly visible.
    let wall = wall_world(0.5, -1.0, 2.0);
    let mut runtime = AiRuntime::deciding_every_tick();

    run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&wall));

    assert_eq!(enemy_acquired_target(&registry, enemy), Some(retained));
    assert_ne!(enemy_acquired_target(&registry, enemy), Some(occluded));
}

#[test]
fn fully_disengaged_enemy_does_not_reacquire_a_nearby_occluded_target() {
    // P9: standing down clears the retained id. Re-arming reaches the pure
    // fresh scan, whose raw LOS gate prevents the nearby covered target waking
    // the enemy back up.
    let graph = pursuit_graph();
    let mut registry = EntityRegistry::new();
    let target = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let mut brain = authored_brain(&graph, "charge");
    brain.acquired_target = Some(target);
    let enemy = spawn_enemy(&mut registry, Vec3::ZERO, brain, 50.0);
    let mut runtime = AiRuntime::deciding_every_tick();

    set_enemy_aggro_armed(&mut registry, enemy, false);
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_acquired_target(&registry, enemy), None);
    assert_eq!(enemy_state_name(&registry, enemy), "rest");

    set_enemy_aggro_armed(&mut registry, enemy, true);
    let wall = wall_world(0.5, -1.0, 2.0);
    run_ai_tick_with_navigation(&mut registry, &mut runtime, 0.016, None, Some(&wall));

    assert_eq!(enemy_acquired_target(&registry, enemy), None);
    assert_eq!(
        enemy_state_name(&registry, enemy),
        "rest",
        "the fresh scan must not reacquire a nearby hostile through cover",
    );
}

#[test]
fn committed_aim_tracks_a_moving_target_then_latches_the_first_facing_clear_fire_tick() {
    // P2: the actionless hold-at-standoff aim still slews, including after the
    // target changes heading; entering fire beyond tolerance waits rather than
    // dropping the dwell's shot.
    let graph = committed_aim_graph(32.0, 1000.0);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::new(2.0, 0.0, 0.0));
    let brain = BrainComponent::from_graph(&graph);
    assert!(
        engages_active(&brain),
        "the hold-at-standoff aim's parent remains an engaged activity"
    );
    let enemy = spawn_enemy(&mut registry, Vec3::ZERO, brain, 50.0);
    set_enemy_yaw(&mut registry, enemy, std::f32::consts::PI);

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    let yaw_before_target_moves = enemy_yaw(&registry, enemy);
    set_enemy_position(&mut registry, pawn, Vec3::new(1.0, 0.0, 1.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    let yaw_after_target_moves = enemy_yaw(&registry, enemy);
    let moved_target_yaw = std::f32::consts::FRAC_PI_4;
    assert!(
        yaw_distance(yaw_after_target_moves, moved_target_yaw)
            < yaw_distance(yaw_before_target_moves, moved_target_yaw),
        "the actionless aim leaf slews toward the target's new heading: before \
         {yaw_before_target_moves}, after {yaw_after_target_moves}, target {moved_target_yaw}, \
         state {}, acquired {:?}",
        enemy_state_path(&registry, enemy),
        enemy_acquired_target(&registry, enemy),
    );

    let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert!(
        events.is_empty(),
        "the firing leaf stays latched-open while its post-slew heading is outside tolerance"
    );
    let mut fired = false;
    for _ in 0..20 {
        let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
        if events == vec![ENEMY_ATTACK_EVENT] {
            fired = true;
            break;
        }
        assert!(events.is_empty());
    }
    assert!(
        fired,
        "the firing dwell lands on its first facing-clear tick"
    );
    assert_eq!(player_hp(&registry, pawn), 92.0);
}

#[test]
fn firing_gate_reads_the_heading_reached_by_this_ticks_slew() {
    // P3: configure the initial yaw so one slew step lands exactly on the
    // inclusive attack tolerance boundary. A prior-tick yaw read would miss.
    let graph = standing_attack_graph();
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "strike"),
        50.0,
    );
    let target_yaw = std::f32::consts::FRAC_PI_2;
    set_enemy_yaw(
        &mut registry,
        enemy,
        target_yaw - facing::ATTACK_FACING_TOLERANCE_RADIANS - FACING_TURN_RATE * 0.016,
    );

    let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        events,
        vec![ENEMY_ATTACK_EVENT],
        "yaw after slew {}, target {target_yaw}, residual {}, tolerance {}",
        enemy_yaw(&registry, enemy),
        yaw_distance(enemy_yaw(&registry, enemy), target_yaw),
        facing::ATTACK_FACING_TOLERANCE_RADIANS,
    );
    assert!(
        (yaw_distance(enemy_yaw(&registry, enemy), target_yaw)
            - facing::ATTACK_FACING_TOLERANCE_RADIANS)
            .abs()
            < 1e-5,
        "the apply pass must write the same boundary heading the fire gate read"
    );
    assert_eq!(player_hp(&registry, pawn), 92.0);
}

#[test]
fn zero_duration_aim_transitions_to_a_firing_dwell_that_can_still_fire() {
    // P12: a zero-duration aim must not consume the future firing leaf's latch.
    let graph = committed_aim_graph(0.0, 100.0);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );

    let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(enemy_state_path(&registry, enemy), "engage/offense/fire");
    assert_eq!(player_hp(&registry, pawn), 92.0);
}

#[test]
fn zero_duration_fire_dwell_fires_on_its_entry_tick() {
    // P13: the transition out of `fire` is evaluated next tick, so a zero-ms
    // dwell still exposes the action for one fire-latch decision.
    let graph = committed_aim_graph(0.0, 0.0);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );

    let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(enemy_state_path(&registry, enemy), "engage/offense/fire");
    assert_eq!(player_hp(&registry, pawn), 92.0);
}

#[test]
fn dead_target_in_a_committed_aim_cycle_never_receives_damage_or_an_attack_event() {
    // P14: a corpse retains movement/transform identity through the target
    // selection path, but the engine-floor aliveness gate remains authoritative.
    let graph = committed_aim_graph(0.0, 100.0);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    set_hp(&mut registry, pawn, 0.0);
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        BrainComponent::from_graph(&graph),
        50.0,
    );

    let events = run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert!(events.is_empty());
    assert_eq!(enemy_state_path(&registry, enemy), "engage/offense/fire");
    assert_eq!(player_hp(&registry, pawn), 0.0);
}

#[test]
fn a_standing_attack_state_retains_its_target_and_faces_it() {
    // Engagement is not motion-shaped: a state that holds its ground and swings
    // keeps its acquired pawn and turns toward it, exactly as a chasing state
    // does. Otherwise it swings at whatever its spawn heading happened to be.
    let graph = standing_attack_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, Vec3::new(1.5, 0.0, 0.0));
    let enemy = spawn_enemy(&mut reg, Vec3::ZERO, authored_brain(&graph, "strike"), 50.0);
    // Facing away, and stopped — `hold` never gives the agent a destination.
    set_enemy_yaw(&mut reg, enemy, std::f32::consts::PI);
    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);

    run_ai_tick(&mut reg, &mut runtime, 0.016);
    assert_eq!(
        enemy_acquired_target(&reg, enemy),
        Some(pawn),
        "a swinging state is engaged, so it retains its pawn across ticks"
    );

    run_ticks_until_facing_converges(
        &mut reg,
        &mut runtime,
        enemy,
        Vec3::X,
        "a standing attacker turns to face what it is hitting",
    );
    assert_faces(
        enemy_forward_xz(&reg, enemy),
        Vec3::X,
        "a standing attacker turns to face what it is hitting",
    );
    assert!(
        !agent_steering::path_state(&reg, enemy)
            .expect("agent present")
            .has_destination,
        "engagement turns and retains; it does not steer — that stays the \
         motion verb's job"
    );
}

// ---------------------------------------------------------------------------
// Position-goal motion verbs: anchor return and authored patrol routes.
// ---------------------------------------------------------------------------

fn position_goal_graph(
    motion: MotionVerb,
    patrol: Option<PatrolDescriptor>,
) -> BehaviorGraphDescriptor {
    test_behavior_graph!({
        initial: "position".to_string(),
        activities: BTreeMap::from([(
            "position".to_string(),
            authored_state("locomotion", motion, None),
        )]),
        transitions: BTreeMap::new(),
        candidate_filter: None,
        retaliation: None,
        patrol: patrol,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    })
}

fn patrol_graph(points: Vec<[f32; 2]>, mode: PatrolMode) -> BehaviorGraphDescriptor {
    position_goal_graph(MotionVerb::Patrol, Some(PatrolDescriptor { points, mode }))
}

/// The reference enemy's authored policy in a compact test fixture: patrol is
/// the active untargeted state, engagement may cross the authored leash, and a
/// position-goal retreat returns to the persistent route.
fn retreat_patrol_graph() -> BehaviorGraphDescriptor {
    const DETECTION: f32 = 16.0;
    const ATTACK_RANGE: f32 = 2.0;
    const LEASH: f32 = 4.0;
    const ARRIVAL: f32 = 1.0;

    test_behavior_graph!({
        initial: "patrol".to_string(),
        activities: BTreeMap::from([
            (
                "patrol".to_string(),
                authored_state(
                    "locomotion",
                    MotionVerb::Patrol,
                    None,
                ),
            ),
            (
                "alert".to_string(),
                authored_state(
                    "locomotion",
                    MotionVerb::ChaseTarget,
                    None,
                ),
            ),
            (
                "attack".to_string(),
                authored_state(
                    "attack",
                    MotionVerb::ChaseTarget,
                    Some(ActionVerb::attack("attack")),
                ),
            ),
            (
                "retreat".to_string(),
                authored_state(
                    "locomotion",
                    MotionVerb::MoveToAnchor,
                    None,
                ),
            ),
        ]),
        // The lost-target row deliberately precedes the friendly-flip row.
        // Both must target patrol, the active untargeted state, to avoid a
        // patrol/rest oscillation after the target disappears.
        transitions: BTreeMap::from([
            (
                "patrol".to_string(),
                vec![edge(
                    "alert",
                    when_acquisition_due(target_within(DETECTION)),
                )],
            ),
            (
                "alert".to_string(),
                vec![
                    edge("attack", target_within(ATTACK_RANGE)),
                    edge("retreat", anchor_beyond(LEASH)),
                ],
            ),
            (
                "attack".to_string(),
                vec![
                    edge("retreat", anchor_beyond(LEASH)),
                    edge("alert", target_beyond(ATTACK_RANGE)),
                ],
            ),
            (
                "retreat".to_string(),
                vec![edge("patrol", anchor_within(ARRIVAL))],
            ),
            (
                "*".to_string(),
                vec![
                    edge("patrol", target_lost()),
                    edge("patrol", target_is_not_hostile()),
                ],
            ),
        ]),
        candidate_filter: None,
        retaliation: None,
        patrol: Some(PatrolDescriptor {
            points: vec![[0.0, 0.0], [3.0, 0.0]],
            mode: PatrolMode::PingPong,
        }),
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(TEST_ATTACK_DAMAGE),
                max_range: Some(ATTACK_RANGE),
                cooldown_ms: Some(TEST_ATTACK_COOLDOWN_MS),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: Some(ATTACK_RANGE),
        move_speed: TEST_MOVE_SPEED,
    })
}

fn enemy_destination(registry: &EntityRegistry, enemy: EntityId) -> Option<Vec3> {
    registry
        .get_component::<AgentComponent>(enemy)
        .expect("enemy has an agent")
        .destination
}

#[test]
fn position_goal_modes_are_locomotion_states_when_they_take_no_action() {
    for (motion, patrol) in [
        (MotionVerb::MoveToAnchor, None),
        (MotionVerb::MoveToLastKnown, None),
        (
            MotionVerb::Patrol,
            Some(PatrolDescriptor {
                points: vec![[0.0, 0.0]],
                mode: PatrolMode::Loop,
            }),
        ),
    ] {
        let mut graph = position_goal_graph(motion, patrol);
        graph.envelope.initial = "idle".to_string();
        graph.envelope.activities.insert(
            "idle".to_string(),
            authored_state("idle", MotionVerb::Hold, None),
        );
        assert_eq!(
            rest_animation(&graph),
            Some("idle"),
            "{motion:?} yields its travel clip to the rest pose when stopped"
        );
        assert_eq!(
            graph.envelope.activities["position"].animation.as_deref(),
            Some("locomotion")
        );
        assert_eq!(locomotion_animation(&graph), Some("locomotion"));
        let mut brain = BrainComponent::from_graph(&graph);
        assert!(brain.enter_activity_at(
            0,
            graph_activity_index(&graph, "position").expect("position activity exists")
        ));
        assert_eq!(
            animation_for_path(&brain, false),
            Some("idle"),
            "{motion:?} uses the initial rest clip at a standstill"
        );
        assert_eq!(
            animation_for_path(&brain, true),
            Some("locomotion"),
            "{motion:?} uses its travel clip while moving"
        );
    }
}

#[test]
fn a_composite_move_selector_supplies_the_shared_locomotion_animation() {
    let graph = reference_behavior_graph();
    let engage = &graph.envelope.activities["engage"];
    assert!(matches!(
        engage.layers.get("move"),
        Some(BehaviorLayerDescriptor::Selector(_))
    ));
    assert_eq!(engage.animation.as_deref(), Some("run"));
    assert_eq!(
        locomotion_animation(&graph),
        Some("run"),
        "host playback scaling and remote animation caching share the composite move clip"
    );
}

// Regression: an action on a position goal made the evaluator retain targets
// and claim combat slots even though position-goal states are non-engaged.
#[test]
fn position_goal_states_stay_non_engaged_for_unvalidated_graphs() {
    for (motion, patrol) in [
        (MotionVerb::MoveToAnchor, None),
        (MotionVerb::MoveToLastKnown, None),
        (
            MotionVerb::Patrol,
            Some(PatrolDescriptor {
                points: vec![[0.0, 0.0]],
                mode: PatrolMode::Loop,
            }),
        ),
    ] {
        let mut graph = position_goal_graph(motion, patrol);
        graph
            .envelope
            .activities
            .get_mut("position")
            .unwrap()
            .action = Some(ActionVerb::Attack {
            name: "attack".to_string(),
            at: None,
            at_default: false,
        });
        graph.attacks.insert(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(TEST_ATTACK_DAMAGE),
                max_range: Some(TEST_ATTACK_RANGE),
                cooldown_ms: Some(TEST_ATTACK_COOLDOWN_MS),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        );
        assert!(matches!(
            graph.envelope.activities["position"].motion,
            Some(MotionVerb::MoveToAnchor | MotionVerb::MoveToLastKnown | MotionVerb::Patrol)
        ));
        assert!(
            !engages_active(&BrainComponent::from_graph(&graph)),
            "{motion:?} remains non-engaged even when an unvalidated graph carries an action",
        );
    }

    let mut chase = position_goal_graph(MotionVerb::ChaseTarget, None);
    chase
        .envelope
        .activities
        .get_mut("position")
        .unwrap()
        .action = Some(ActionVerb::Attack {
        name: "attack".to_string(),
        at: None,
        at_default: false,
    });
    assert!(matches!(
        chase.envelope.activities["position"].action,
        Some(ActionVerb::Attack { ref name, .. }) if name == "attack"
    ));
}

// Regression: a composite move selector could resolve `moveToLastKnown` while
// an independent offense selector retained the target, claimed a slot, and fired.
#[test]
fn composite_move_to_last_known_suppresses_target_slot_and_action_at_runtime() {
    let graph = test_behavior_graph!({
        initial: "composite".to_string(),
        activities: BTreeMap::from([(
            "composite".to_string(),
            BehaviorActivityDescriptor {
                pose: None,
                flinch_to: None,
                staggered: false,
                passes: None,
                sound: None,
                animation: Some("locomotion".to_string()),
                motion: None,
                action: None,
                on_enter: None,
                facing: None,
                reposition: None,
                attack_turn: None,
                speed: None,
                layers: BTreeMap::from([
                    (
                        "move".to_string(),
                        BehaviorLayerDescriptor::Selector(vec![
                            BehaviorSelectorEntry::Motion(MotionVerb::MoveToLastKnown),
                        ]),
                    ),
                    (
                        "offense".to_string(),
                        BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(
                            BehaviorSelectorRow {
                                when: None,
                                motion: None,
                                action: Some(ActionVerb::attack("attack")),
                            },
                        )]),
                    ),
                ]),
            },
        )]),
        transitions: BTreeMap::new(),
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([(
            "attack".to_string(),
            AttackParams {
                strike: None,
                sound: None,
                weapon: None,
                damage: Some(TEST_ATTACK_DAMAGE),
                max_range: Some(TEST_ATTACK_RANGE),
                cooldown_ms: Some(TEST_ATTACK_COOLDOWN_MS),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]),
        engagement_radius: None,
        move_speed: TEST_MOVE_SPEED,
    });
    let floor = OpenFloor::new();
    let collision_world = floor.collision_world();
    let nav_graph = floor.nav_graph();
    let enemy_position = Vec3::new(20.0, chaser_rest_y(), 20.0);
    let player_position = enemy_position + Vec3::X;

    let mut registry = EntityRegistry::new();
    let mut brain = BrainComponent::from_graph(&graph);
    brain.last_known_target_pos = Some(enemy_position + Vec3::Z * 5.0);
    let enemy = spawn_enemy(&mut registry, enemy_position, brain, 50.0);
    let player = spawn_player(&mut registry, player_position);
    let mut runtime = AiRuntime::deciding_every_tick();

    let events = run_ai_tick_with_navigation(
        &mut registry,
        &mut runtime,
        STEER_DT,
        Some(&nav_graph),
        Some(&collision_world),
    );

    assert!(
        events.is_empty(),
        "a position goal cannot fire the composite offense selector"
    );
    assert_eq!(
        registry
            .get_component::<HealthComponent>(player)
            .expect("player keeps health")
            .current,
        100.0,
        "the suppressed action cannot damage the selected pawn"
    );
    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy keeps brain");
    assert_eq!(
        brain.acquired_target, None,
        "the resolved position goal cannot retain the transient target"
    );
    assert_eq!(
        brain.combat_slot, None,
        "the resolved position goal cannot claim a combat slot"
    );
    assert_eq!(
        enemy_destination(&registry, enemy),
        Some(player_position),
        "visible-target memory remains the position-goal destination"
    );
}

#[test]
fn move_to_anchor_clears_on_arrival_and_reissues_after_a_later_push() {
    let graph = position_goal_graph(MotionVerb::MoveToAnchor, None);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "position"),
        50.0,
    );
    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));

    set_enemy_position(&mut registry, enemy, Vec3::new(2.0, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_destination(&registry, enemy), Some(Vec3::ZERO));
    let brain = registry.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(
        brain.acquired_target, None,
        "position goals are non-engaged"
    );
    assert_eq!(
        brain.combat_slot, None,
        "position goals claim no combat slot"
    );
    assert_ne!(brain.acquired_target, Some(pawn));

    set_enemy_position(
        &mut registry,
        enemy,
        Vec3::new(POSITION_GOAL_ARRIVAL_EPSILON, 0.0, 0.0),
    );
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        enemy_destination(&registry, enemy),
        None,
        "arrival clears rather than latches a stale destination"
    );
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        enemy_destination(&registry, enemy),
        None,
        "still arrived stays clear"
    );

    set_enemy_position(&mut registry, enemy, Vec3::new(1.0, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        enemy_destination(&registry, enemy),
        Some(Vec3::ZERO),
        "a later external push past epsilon reissues the anchor goal"
    );
}

#[test]
fn move_to_last_known_uses_memory_then_clears_on_arrival_or_without_memory() {
    let graph = position_goal_graph(MotionVerb::MoveToLastKnown, None);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "position"),
        50.0,
    );
    agent_steering::set_destination(&mut registry, enemy, Vec3::new(9.0, 0.0, 0.0));

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        enemy_destination(&registry, enemy),
        None,
        "an absent last-known position clears a stale destination"
    );
    let goal = Vec3::new(3.0, 0.0, 0.0);
    let mut brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy has brain")
        .clone();
    brain.last_known_target_pos = Some(goal);
    registry.set_component(enemy, brain).unwrap();
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        enemy_destination(&registry, enemy),
        Some(goal),
        "a remembered position becomes the navigation destination"
    );

    set_enemy_position(
        &mut registry,
        enemy,
        goal - Vec3::X * POSITION_GOAL_ARRIVAL_EPSILON,
    );
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        enemy_destination(&registry, enemy),
        None,
        "arrival at the last-known position clears the destination"
    );

    let pawn = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    let brain = registry.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(
        brain.acquired_target, None,
        "position goals retain no target"
    );
    assert_eq!(
        brain.combat_slot, None,
        "position goals claim no combat slot"
    );
    assert_ne!(brain.acquired_target, Some(pawn));
}

#[test]
fn patrol_loop_and_ping_pong_advance_cursor_through_anchor_relative_points() {
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let loop_graph = patrol_graph(vec![[0.0, 0.0], [2.0, 0.0]], PatrolMode::Loop);
    let loop_enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&loop_graph, "position"),
        50.0,
    );

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(loop_enemy)
            .unwrap()
            .patrol_cursor,
        1
    );
    assert_eq!(
        enemy_destination(&registry, loop_enemy),
        Some(Vec3::new(2.0, 0.0, 0.0))
    );
    set_enemy_position(&mut registry, loop_enemy, Vec3::new(2.0, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(loop_enemy)
            .unwrap()
            .patrol_cursor,
        0,
        "loop wraps after the final point"
    );
    assert_eq!(enemy_destination(&registry, loop_enemy), Some(Vec3::ZERO));

    let ping_graph = patrol_graph(
        vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]],
        PatrolMode::PingPong,
    );
    let ping_enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&ping_graph, "position"),
        50.0,
    );
    for (position, cursor, direction, destination) in [
        (Vec3::ZERO, 1, 1, Vec3::new(1.0, 0.0, 0.0)),
        (Vec3::new(1.0, 0.0, 0.0), 2, 1, Vec3::new(2.0, 0.0, 0.0)),
        (Vec3::new(2.0, 0.0, 0.0), 1, -1, Vec3::new(1.0, 0.0, 0.0)),
        (Vec3::new(1.0, 0.0, 0.0), 0, -1, Vec3::ZERO),
        (Vec3::ZERO, 1, 1, Vec3::new(1.0, 0.0, 0.0)),
    ] {
        set_enemy_position(&mut registry, ping_enemy, position);
        run_ai_tick(&mut registry, &mut runtime, 0.016);
        let brain = registry
            .get_component::<BrainComponent>(ping_enemy)
            .unwrap();
        assert_eq!(brain.patrol_cursor, cursor);
        assert_eq!(brain.patrol_direction, direction);
        assert_eq!(enemy_destination(&registry, ping_enemy), Some(destination));
    }
}

#[test]
fn patrol_single_point_persists_cursor_and_clamps_a_stale_saved_cursor() {
    let graph = patrol_graph(vec![[0.0, 0.0]], PatrolMode::PingPong);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut brain = authored_brain(&graph, "position");
    brain.patrol_cursor = 99;
    let enemy = spawn_enemy(&mut registry, Vec3::ZERO, brain, 50.0);
    agent_steering::set_destination(&mut registry, enemy, Vec3::new(5.0, 0.0, 0.0));

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    let brain = registry.get_component::<BrainComponent>(enemy).unwrap();
    assert_eq!(
        brain.patrol_cursor, 0,
        "a stale cursor is normalized before indexing"
    );
    assert_eq!(
        brain.patrol_direction, 1,
        "a fresh ping-pong route starts forward"
    );
    assert_eq!(
        enemy_destination(&registry, enemy),
        None,
        "an arrived one-point patrol clears a stale destination and stands still"
    );

    let mut graph = patrol_graph(vec![[0.0, 0.0], [3.0, 0.0]], PatrolMode::Loop);
    graph.envelope.activities.insert(
        "rest".to_string(),
        authored_state("idle", MotionVerb::Hold, None),
    );
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "position"),
        50.0,
    );
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .unwrap()
            .patrol_cursor,
        1
    );
    let mut brain = registry
        .get_component::<BrainComponent>(enemy)
        .unwrap()
        .clone();
    assert!(brain.enter_activity_at(0, graph_activity_index(&graph, "rest").unwrap()));
    registry.set_component(enemy, brain).unwrap();
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    let mut brain = registry
        .get_component::<BrainComponent>(enemy)
        .unwrap()
        .clone();
    assert!(brain.enter_activity_at(0, graph_activity_index(&graph, "position").unwrap()));
    registry.set_component(enemy, brain).unwrap();
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(
        registry
            .get_component::<BrainComponent>(enemy)
            .unwrap()
            .patrol_cursor,
        1,
        "leaving and re-entering patrol preserves its route phase"
    );
    assert_eq!(
        enemy_destination(&registry, enemy),
        Some(Vec3::new(3.0, 0.0, 0.0))
    );
}

#[test]
fn position_goal_facing_uses_travel_only_and_never_falls_through_to_a_target() {
    let graph = position_goal_graph(MotionVerb::MoveToAnchor, None);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::new(0.0, 0.0, 2.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "position"),
        50.0,
    );
    set_enemy_yaw(&mut registry, enemy, std::f32::consts::PI);
    set_agent_velocity(&mut registry, enemy, Vec3::ZERO);

    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert!(
        yaw_distance(enemy_yaw(&registry, enemy), std::f32::consts::PI) < EPS,
        "an arrived position goal must not turn toward the nearest scanned pawn"
    );

    set_enemy_position(&mut registry, enemy, Vec3::new(2.0, 0.0, 0.0));
    set_agent_velocity(&mut registry, enemy, Vec3::NEG_X);
    run_ticks_until_facing_converges(
        &mut registry,
        &mut runtime,
        enemy,
        Vec3::NEG_X,
        "a travelling position goal faces its travel velocity",
    );
    assert_eq!(
        enemy_acquired_target(&registry, enemy),
        None,
        "position-goal facing does not make the state engaged"
    );
}

#[test]
fn patrol_stand_down_interrupt_is_skipped_while_the_route_cursor_advances() {
    let mut graph = patrol_graph(vec![[0.0, 0.0], [3.0, 0.0]], PatrolMode::PingPong);
    graph
        .envelope
        .transitions
        .insert("*".to_string(), vec![edge("position", target_lost())]);
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "position"),
        50.0,
    );

    run_ai_tick(&mut registry, &mut runtime, 0.016);

    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy keeps its brain");
    assert_eq!(brain.state_name(), Some("position"));
    assert_eq!(brain.patrol_cursor, 1);
    assert_eq!(
        enemy_destination(&registry, enemy),
        Some(Vec3::new(3.0, 0.0, 0.0))
    );
}

#[test]
fn retreat_returns_to_patrol_at_the_anchor_and_resumes_its_route() {
    let graph = retreat_patrol_graph();
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "alert"),
        50.0,
    );

    // The target drew the engaged enemy farther than its graph-authored leash.
    // Alert chooses retreat and the position goal points directly at home.
    set_enemy_position(&mut registry, enemy, Vec3::new(5.0, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&registry, enemy), "retreat");
    assert_eq!(enemy_destination(&registry, enemy), Some(Vec3::ZERO));
    assert_eq!(enemy_acquired_target(&registry, enemy), None);

    // The authored guard uses 1 m, safely above the engine's 0.5 m resolver
    // epsilon. Arrival switches to patrol, whose cursor continues with point 1.
    set_enemy_position(&mut registry, enemy, Vec3::new(0.5, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    assert_eq!(enemy_state_name(&registry, enemy), "patrol");
    assert_eq!(enemy_acquired_target(&registry, enemy), None);
    assert_eq!(
        enemy_destination(&registry, enemy),
        Some(Vec3::new(3.0, 0.0, 0.0))
    );
}

fn retreat_patrol_tick_trace() -> (String, usize, i8, Option<Vec3>) {
    let graph = retreat_patrol_graph();
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "alert"),
        50.0,
    );

    set_enemy_position(&mut registry, enemy, Vec3::new(5.0, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);
    set_enemy_position(&mut registry, enemy, Vec3::new(0.5, 0.0, 0.0));
    run_ai_tick(&mut registry, &mut runtime, 0.016);

    let brain = registry
        .get_component::<BrainComponent>(enemy)
        .expect("enemy keeps its brain");
    (
        brain.state_name().expect("declared state").to_string(),
        brain.patrol_cursor,
        brain.patrol_direction,
        enemy_destination(&registry, enemy),
    )
}

#[test]
fn retreat_and_patrol_ticks_are_deterministic_for_identical_host_inputs() {
    assert_eq!(retreat_patrol_tick_trace(), retreat_patrol_tick_trace());
}

#[test]
fn an_arrival_guard_below_the_engine_epsilon_leaves_a_position_goal_wedged() {
    let mut graph = position_goal_graph(MotionVerb::MoveToAnchor, None);
    graph.envelope.transitions.insert(
        "position".to_string(),
        vec![edge(
            "done",
            anchor_within(POSITION_GOAL_ARRIVAL_EPSILON * 0.5),
        )],
    );
    graph.envelope.activities.insert(
        "done".to_string(),
        authored_state("idle", MotionVerb::Hold, None),
    );
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(&graph, "position"),
        50.0,
    );
    set_enemy_position(
        &mut registry,
        enemy,
        Vec3::new(POSITION_GOAL_ARRIVAL_EPSILON, 0.0, 0.0),
    );

    run_ai_tick(&mut registry, &mut runtime, 0.016);

    assert_eq!(enemy_state_name(&registry, enemy), "position");
    assert_eq!(enemy_destination(&registry, enemy), None);
}

/// The addresses a tick's enemy emissions fire, in order. Entry emissions for
/// activities that author no `on_enter` fire nothing and are skipped.
/// Bind `enemy`'s graph now and make every one of its attacks draw nothing,
/// as `draws: []` does: always granted, never counted.
/// Register the dev mod's attack tokens (`content/dev/scripts/attack-tokens.ts`),
/// which the shipped reference enemy's `draws` name, as its manifest does.
fn install_dev_attack_tokens(reg: &mut EntityRegistry) {
    let declare = |name: &str, budget: serde_json::Value| serde_json::json!({ "kind": "attackToken", "name": name, "budget": budget });
    let vocabulary = postretro_foundation::attack_budget::AttackBudgetVocabulary::from_manifest(
        Some(&serde_json::json!([
            declare("melee", serde_json::json!({ "limit": 3 })),
            declare("ranged", serde_json::json!({ "limit": 2 })),
            declare(
                "heavy",
                serde_json::json!({ "limit": 1, "refreshMs": 4000 })
            ),
        ])),
        None,
    )
    .expect("the dev tokens register");
    reg.set_attack_budgets(std::sync::Arc::new(vocabulary));
}

fn opt_out_of_attack_budget(reg: &mut EntityRegistry, runtime: &mut AiRuntime, enemy: EntityId) {
    let mut warned = HashSet::new();
    runtime.programs.sync(reg, &[], 0, &mut warned);
    let attacks = reg
        .get_component::<BrainComponent>(enemy)
        .expect("the enemy carries a brain")
        .graph
        .attacks
        .len();
    for attack in 0..attacks {
        runtime.programs.set_attack_draws_for_test(
            enemy,
            attack as u16,
            postretro_entities::components::brain::ResolvedDraws::NONE,
        );
    }
}

fn event_addresses(events: &[postretro_entities::AiEmission]) -> Vec<Cow<'static, str>> {
    events
        .iter()
        .filter_map(|emission| emission.address.clone())
        .collect()
}

#[path = "held_world_participation_tests.rs"]
mod held_world_participation;

#[path = "engaged_motion_tests.rs"]
mod engaged_motion;

#[path = "attack_turns/tests/tick/mod.rs"]
mod attack_turn_ticks;

#[path = "clip_timed_tests.rs"]
mod clip_timed;

#[path = "decide_tests.rs"]
mod decide;

#[path = "awareness_tests.rs"]
mod awareness;
#[path = "blocking_volume_tests.rs"]
mod blocking_volumes;
#[path = "mover_sight_tests.rs"]
mod mover_sight;
#[path = "see_through_sight_tests.rs"]
mod see_through_sight;
#[path = "see_through_slot_tests.rs"]
mod see_through_slot;

#[path = "tier_tests.rs"]
mod tier;

#[path = "stance_pose_tests.rs"]
mod stance_pose;

#[path = "targeting_equivalence_tests.rs"]
mod targeting_equivalence;

#[test]
fn contact_attack_deals_its_damage_type() {
    let mut reg = EntityRegistry::new();
    reg.set_defense_vocabulary(std::sync::Arc::new(
        postretro_foundation::defense::DefenseVocabulary {
            layers: Vec::new(),
            damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                name: "heavy".to_string(),
                matrix: std::collections::BTreeMap::from([(
                    "health".to_string(),
                    postretro_foundation::defense::PoolMultiplier::Scale(2.0),
                )]),
            }],
            default_damage_type: None,
            statuses: Vec::new(),
        },
    ));
    let mut warned = AiRuntime::deciding_every_tick();
    let mut graph = tuning();
    for attack in graph.attacks.values_mut() {
        attack.damage_type = Some(postretro_foundation::AuthoredHandle(
            serde_json::json!({ "kind": "damageType", "name": "heavy" }),
        ));
    }
    let pawn = spawn_player(&mut reg, Vec3::new(1.0, 0.0, 0.0));
    spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(graph, TEST_IDLE_STATE),
        50.0,
    );

    let events = run_ai_tick(&mut reg, &mut warned, 0.1);
    assert_eq!(events, vec![ENEMY_ATTACK_EVENT]);
    assert_eq!(
        player_hp(&reg, pawn),
        100.0 - 2.0 * TEST_ATTACK_DAMAGE,
        "a heavy contact attack is ×2 on health"
    );
}

// D1 (melee): a contact attack lands through the AI host's damage chokepoint,
// so the struck enemy's `damageInActivity` counts the points it dealt across
// armor and health. The struck brain is a cross-faction enemy, since only a
// brained target carries the sum.
#[test]
fn contact_attack_counts_toward_the_struck_enemys_damage_in_activity() {
    use postretro_entities::components::defense_layers::{DefenseLayer, DefenseLayersComponent};

    let factions = crossfire_factions();
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut attacker_graph = tuning();
    attacker_graph.candidate_filter = None;
    let attacker = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        brain_with(attacker_graph, TEST_IDLE_STATE),
        50.0,
    );
    // The victim holds still: no rows, so its activity never changes and its
    // sum is the whole engagement's.
    let mut victim_graph = tuning();
    victim_graph.envelope.transitions.clear();
    victim_graph.candidate_filter = None;
    let victim = spawn_enemy(
        &mut registry,
        Vec3::new(1.0, 0.0, 0.0),
        brain_with(victim_graph, TEST_IDLE_STATE),
        50.0,
    );
    set_crossfire_faction(&mut registry, attacker, CROSSFIRE_RAIDER_FACTION);
    set_crossfire_faction(&mut registry, victim, CROSSFIRE_SENTINEL_FACTION);
    // Less armor than one blow, so the hit crosses armor into health.
    registry
        .set_component(
            victim,
            DefenseLayersComponent {
                descriptor: None,
                layers: vec![DefenseLayer {
                    name: "armor".to_string(),
                    value: 5.0,
                    capacity: 5.0,
                    recharge_delay_ms: 3_000.0,
                    recharge_rate: 0.0,
                    resist: Vec::new(),
                    refill: Default::default(),
                }],
                health_resist: Vec::new(),
                last_hit_tick: None,
            },
        )
        .expect("the victim is live");

    run_crossfire_tick(&mut registry, &mut runtime, &factions, 0.1);

    let armor = registry
        .get_component::<DefenseLayersComponent>(victim)
        .expect("the victim keeps its layers")
        .layers[0]
        .value;
    let health = registry
        .get_component::<HealthComponent>(victim)
        .expect("the victim keeps its health")
        .current;
    assert_eq!(armor, 0.0, "the blow empties the armor");
    assert_eq!(
        health,
        50.0 - (TEST_ATTACK_DAMAGE - 5.0),
        "and spills into health"
    );
    let brain = registry
        .get_component::<BrainComponent>(victim)
        .expect("the victim keeps its brain");
    assert_eq!(brain.active_path_names(), [TEST_IDLE_STATE]);
    assert_eq!(
        brain.damage_in_activity(0),
        Some(TEST_ATTACK_DAMAGE),
        "absorbed plus health loss"
    );
}

// A raider hostile to the sentinels by sentiment, whose friendly-fire row
// toward them is `{ damage: 0 }`, still strikes a sentinel in reach; the strike
// lands nothing. The same strike under the engine's cross-faction row lands.
#[test]
fn contact_strike_reads_the_row() {
    for protected in [true, false] {
        let rows = protected.then(|| FriendlyFireDescriptor {
            from_faction: "crossfire.raiders".to_string(),
            to_faction: "crossfire.sentinels".to_string(),
            row: FriendlyFireRowDescriptor::damage(0.0),
        });
        let factions = crossfire_sentiments()
            .with_friendly_fire(
                rows.into_iter().collect::<Vec<_>>(),
                &FriendlyFireDefaultsDescriptor::default(),
            )
            .expect("the raider row resolves");
        let mut registry = EntityRegistry::new();
        let mut runtime = AiRuntime::deciding_every_tick();
        let mut attacker_graph = tuning();
        attacker_graph.candidate_filter = None;
        let attacker = spawn_enemy(
            &mut registry,
            Vec3::ZERO,
            brain_with(attacker_graph, TEST_IDLE_STATE),
            50.0,
        );
        let mut victim_graph = tuning();
        victim_graph.envelope.transitions.clear();
        victim_graph.candidate_filter = None;
        let victim = spawn_enemy(
            &mut registry,
            Vec3::new(1.0, 0.0, 0.0),
            brain_with(victim_graph, TEST_IDLE_STATE),
            50.0,
        );
        set_crossfire_faction(&mut registry, attacker, CROSSFIRE_RAIDER_FACTION);
        set_crossfire_faction(&mut registry, victim, CROSSFIRE_SENTINEL_FACTION);

        let events = run_ai_tick_with_navigation_and_impact(
            &mut registry,
            &mut runtime,
            0.1,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &factions,
                faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        )
        .events;

        assert!(
            events
                .iter()
                .any(|event| event.address.as_deref() == Some(ENEMY_ATTACK_EVENT)),
            "protected {protected}: the raider strikes"
        );
        let health = registry
            .get_component::<HealthComponent>(victim)
            .expect("the sentinel lives")
            .current;
        let dispatches = registry.take_impact_dispatches();
        let brain = registry
            .get_component::<BrainComponent>(victim)
            .expect("the sentinel keeps its brain");
        let meter_hit = brain
            .awareness
            .meter(attacker)
            .is_some_and(|meter| meter.hit_since_run);
        if protected {
            assert_eq!(health, 50.0, "the strike deals nothing");
            assert!(dispatches.is_empty(), "and dispatches nothing");
            assert!(!meter_hit, "the sentinel's meter is not set by a hit");
            assert!(brain.time_since_damage_ms > 0.0, "its damage clock runs on");
            assert!(brain.recent_attackers.iter().all(Option::is_none));
        } else {
            assert_eq!(health, 50.0 - TEST_ATTACK_DAMAGE);
            assert_eq!(dispatches.len(), 1);
            assert!(meter_hit);
            assert_eq!(brain.time_since_damage_ms, 0.0);
        }
    }
}

// The scripting-surface betrayal steps, drained at frame end, turn a
// drone on the players: it acquires one, and its strike lands.
#[test]
fn betrayal_steps_turn_a_drone() {
    use crate::scripting_systems::system_reactions::apply_set_friendly_fire;
    use postretro_entities::{PLAYER_FACTION_INDEX, PLAYER_FACTION_NAME};
    let ctx = ScriptCtx::new();
    let factions = FactionRegistry::from_descriptors(vec![FactionDescriptor {
        name: "drones".to_string(),
    }])
    .expect("valid factions")
    .with_sentiments([FactionSentimentDescriptor {
        from_faction: "drones".to_string(),
        to_faction: PLAYER_FACTION_NAME.to_string(),
        sentiment: 1.0,
        tolerance: None,
        decay: None,
    }])
    .expect("the reserved name resolves")
    .with_friendly_fire(
        [FriendlyFireDescriptor {
            from_faction: "drones".to_string(),
            to_faction: PLAYER_FACTION_NAME.to_string(),
            row: FriendlyFireRowDescriptor::damage(0.0),
        }],
        &FriendlyFireDefaultsDescriptor::default(),
    )
    .expect("the reserved name resolves");
    ctx.data_registry.borrow_mut().replace_factions(
        factions,
        &mut ctx.faction_sentiment.borrow_mut(),
        &mut ctx.friendly_fire.borrow_mut(),
    );
    let mut registry = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut graph = tuning();
    graph.candidate_filter = None;
    let drone = spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        brain_with(graph, TEST_IDLE_STATE),
        50.0,
    );
    set_crossfire_faction(&mut registry, drone, 2.0);
    let player = spawn_player(&mut registry, Vec3::new(1.0, 0.0, 0.0));
    set_crossfire_faction(&mut registry, player, PLAYER_FACTION_INDEX);
    let tick = |registry: &mut EntityRegistry, runtime: &mut AiRuntime| {
        let data = ctx.data_registry.borrow();
        let overlay = ctx.friendly_fire.borrow();
        run_ai_tick_with_friendly_fire_and_impact(
            registry,
            runtime,
            0.1,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: None,
                descriptors: &[],
                descriptor_generation: 0,
                factions: &data.factions,
                faction_sentiment: &ctx.faction_sentiment,
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            LiveFriendlyFire::new(&data.factions, &overlay),
            |_| {},
        )
    };
    let health = |registry: &EntityRegistry| {
        registry
            .get_component::<HealthComponent>(player)
            .expect("the player lives")
            .current
    };

    for _ in 0..3 {
        tick(&mut registry, &mut runtime);
    }
    assert_eq!(enemy_acquired_target(&registry, drone), None);
    assert_eq!(health(&registry), 100.0);

    // `setFriendlyFire(drones.name, playerFaction, { damage: 1 })` and
    // `setSentiment(drones.name, playerFaction, -1)`, as the drain applies them.
    apply_set_friendly_fire(
        &ctx,
        "drones",
        PLAYER_FACTION_NAME,
        &FriendlyFireRowDescriptor::damage(1.0),
    )
    .expect("the betrayal row applies");
    apply_set_sentiment(&ctx, "drones", PLAYER_FACTION_NAME, -1.0)
        .expect("the betrayal sentiment applies");

    let events = tick(&mut registry, &mut runtime).events;
    assert_eq!(enemy_acquired_target(&registry, drone), Some(player));
    assert!(
        events
            .iter()
            .any(|event| event.address.as_deref() == Some(ENEMY_ATTACK_EVENT)),
        "the drone strikes"
    );
    assert_eq!(health(&registry), 100.0 - TEST_ATTACK_DAMAGE);
}

// An NPC in `@postretro.player`, and one in a faction at sentiment +1
// toward it, never takes the nearer player as a candidate; each acquires a
// hostile monster farther away, and the monster acquires it over the player.
#[test]
fn player_faction_npc_targets_as_an_ally() {
    use postretro_entities::{PLAYER_FACTION_INDEX, PLAYER_FACTION_NAME};
    let factions = FactionRegistry::from_descriptors(vec![FactionDescriptor {
        name: "drones".to_string(),
    }])
    .expect("valid factions")
    .with_sentiments([FactionSentimentDescriptor {
        from_faction: "drones".to_string(),
        to_faction: PLAYER_FACTION_NAME.to_string(),
        sentiment: 1.0,
        tolerance: None,
        decay: None,
    }])
    .expect("the reserved name resolves");
    let drones = factions.index_for_name("drones").expect("drones resolve");

    for ally_faction in [PLAYER_FACTION_INDEX, drones] {
        let mut registry = EntityRegistry::new();
        let mut runtime = AiRuntime::deciding_every_tick();
        let mut graph = tuning();
        graph.candidate_filter = None;
        let player = spawn_player(&mut registry, Vec3::ZERO);
        set_crossfire_faction(&mut registry, player, PLAYER_FACTION_INDEX);
        let ally = spawn_enemy(
            &mut registry,
            Vec3::new(2.0, 0.0, 0.0),
            brain_with(graph.clone(), TEST_IDLE_STATE),
            50.0,
        );
        set_crossfire_faction(&mut registry, ally, ally_faction);

        for _ in 0..3 {
            run_crossfire_tick(&mut registry, &mut runtime, &factions, 0.1);
            assert_eq!(
                enemy_acquired_target(&registry, ally),
                None,
                "faction {ally_faction}: the player 2 m away is never a candidate"
            );
        }

        let monster = spawn_enemy(
            &mut registry,
            Vec3::new(6.0, 0.0, 0.0),
            brain_with(graph, TEST_IDLE_STATE),
            50.0,
        );
        run_crossfire_tick(&mut registry, &mut runtime, &factions, 0.1);
        assert_eq!(
            enemy_acquired_target(&registry, ally),
            Some(monster),
            "faction {ally_faction}: the ally acquires the monster 4 m away"
        );
        assert_eq!(
            enemy_acquired_target(&registry, monster),
            Some(ally),
            "faction {ally_faction}: the monster acquires the nearer ally"
        );
    }
}

// ---------------------------------------------------------------------------
// Knockback launch: facing and stride read steering velocity alone; a launch
// holds its impact yaw and plays `jump_loop` after the player's fall delay.
// ---------------------------------------------------------------------------

/// `enemy_mesh` plus a resolved `jump_loop` state.
fn enemy_mesh_with_jump_loop() -> MeshComponent {
    let mut mesh = enemy_mesh();
    mesh.animation
        .as_mut()
        .unwrap()
        .states
        .insert("jump_loop".to_string(), usable_state("jump_loop_clip", 4));
    mesh
}

fn enemy_agent(reg: &EntityRegistry, enemy: EntityId) -> AgentComponent {
    reg.get_component::<AgentComponent>(enemy).unwrap().clone()
}

/// Land a knockback impulse on the enemy through the agent's own entry point, as
/// the damage chokepoint does before the AI tick reads it.
fn launch_enemy(reg: &mut EntityRegistry, enemy: EntityId, impulse: Vec3) {
    let mut agent = enemy_agent(reg, enemy);
    assert!(agent.add_knockback(impulse), "the impulse must apply");
    reg.set_component(enemy, agent).unwrap();
}

/// One fixed tick in sim order: the AI pass, then steering.
fn ai_then_steering_tick(
    reg: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    world: &CollisionWorld,
    graph: &NavGraph,
) {
    run_ai_tick_with_navigation(reg, runtime, STEER_DT, Some(graph), Some(world));
    agent_steering::tick(
        reg,
        world,
        Some(graph),
        postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
        STEER_DT,
    );
}

/// A grounded chaser pursuing a player far ahead along +Z, already travelling
/// and facing its travel.
fn travelling_chaser(
    reg: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    world: &CollisionWorld,
    graph: &NavGraph,
    mesh: MeshComponent,
) -> EntityId {
    spawn_player(reg, Vec3::new(10.0, chaser_rest_y(), 26.0));
    let enemy = spawn_chaser(reg, 10.0, 10.0);
    reg.set_component(enemy, mesh).unwrap();
    set_enemy_yaw(reg, enemy, 0.0);
    for _ in 0..30 {
        ai_then_steering_tick(reg, runtime, world, graph);
    }
    let agent = enemy_agent(reg, enemy);
    assert!(
        agent.is_grounded(),
        "fixture: the chaser settles on the floor"
    );
    assert!(
        LocomotionIntent::from_velocity(agent.velocity).moving,
        "fixture: the chaser travels"
    );
    assert_eq!(enemy_state_name(reg, enemy), TEST_ALERT_STATE);
    assert_eq!(enemy_animation(reg, enemy), "locomotion");
    enemy
}

#[test]
fn launched_enemy_holds_impact_yaw_while_steering_runs() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = travelling_chaser(&mut reg, &mut runtime, &world, &graph, enemy_mesh());

    // A sideways rocket hit: the flight path points along +X while the chase
    // travels +Z, so facing the combined velocity would turn the enemy.
    launch_enemy(&mut reg, enemy, Vec3::new(9.0, 6.0, 0.0));
    let impact_yaw = enemy_yaw(&reg, enemy);
    let launch_x = reg.get_component::<Transform>(enemy).unwrap().position.x;

    let mut launched_ticks = 0;
    while enemy_agent(&reg, enemy).knockback_velocity != Vec3::ZERO {
        assert!(launched_ticks < 600, "the knockback must end on the floor");
        ai_then_steering_tick(&mut reg, &mut runtime, &world, &graph);
        launched_ticks += 1;
        assert!(
            yaw_distance(enemy_yaw(&reg, enemy), impact_yaw) <= 1.0e-5,
            "launched tick {launched_ticks}: yaw {} left the impact yaw {impact_yaw}",
            enemy_yaw(&reg, enemy),
        );
        let agent = enemy_agent(&reg, enemy);
        assert!(
            agent.destination.is_some() && agent.steer_velocity.length() > 0.1,
            "launched tick {launched_ticks}: steering keeps running under the launch",
        );
        assert_eq!(enemy_state_name(&reg, enemy), TEST_ALERT_STATE);
    }
    assert!(
        launched_ticks > 1,
        "fixture: the launch lasts several ticks"
    );
    assert!(
        reg.get_component::<Transform>(enemy).unwrap().position.x - launch_x > 1.0,
        "fixture: the hit carried the enemy sideways off its +Z chase",
    );

    // Once the knockback ends, facing follows steering travel again.
    let held = enemy_yaw(&reg, enemy);
    ai_then_steering_tick(&mut reg, &mut runtime, &world, &graph);
    let travel = enemy_agent(&reg, enemy).steer_velocity;
    let travel_yaw = travel.x.atan2(travel.z);
    if yaw_distance(held, travel_yaw) > 1.0e-3 {
        assert!(
            yaw_distance(enemy_yaw(&reg, enemy), held) > 1.0e-4,
            "after the knockback ends the enemy turns toward its travel again",
        );
    }
}

#[test]
fn launched_target_facing_enemy_slews_at_facing_rate() {
    // An engaged chaser whose steering stands still faces its target. Every
    // bit of its velocity here is knockback pointing away from the target, so
    // reading the combined velocity would turn it toward the flight.
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );
    set_enemy_yaw(&mut reg, enemy, 0.0);
    set_agent_velocity(&mut reg, enemy, Vec3::ZERO);
    launch_enemy(&mut reg, enemy, Vec3::new(-6.0, 0.0, 0.0));

    let target_yaw = std::f32::consts::FRAC_PI_2;
    let step = FACING_TURN_RATE * STEER_DT;
    let mut remaining = yaw_distance(enemy_yaw(&reg, enemy), target_yaw);
    let mut ticks = 0;
    while remaining > 1.0e-5 {
        assert!(ticks < 60, "the enemy must reach its target heading");
        let before = enemy_yaw(&reg, enemy);
        run_ai_tick(&mut reg, &mut runtime, STEER_DT);
        ticks += 1;
        assert_ne!(
            enemy_agent(&reg, enemy).knockback_velocity,
            Vec3::ZERO,
            "fixture: the enemy stays launched"
        );
        let after = enemy_yaw(&reg, enemy);
        assert!(
            yaw_distance(before, after) <= step + 1.0e-5,
            "tick {ticks}: one tick turns no farther than the facing rate",
        );
        let now = yaw_distance(after, target_yaw);
        assert!(
            (now - (remaining - step).max(0.0)).abs() <= 1.0e-4,
            "tick {ticks}: the launched enemy re-aims at the full facing rate \
             (remaining {remaining} -> {now})",
        );
        remaining = now;
    }
    assert!(
        ticks > 1,
        "a quarter turn spans several ticks at the facing rate"
    );
}

/// Drive one launch from the impact tick to landing and return the clip the AI
/// requested on each tick, paired with whether the body was airborne when the
/// tick began.
fn clips_through_vertical_launch(
    reg: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    world: &CollisionWorld,
    graph: &NavGraph,
    enemy: EntityId,
) -> Vec<(bool, String)> {
    launch_enemy(reg, enemy, Vec3::new(0.0, 7.0, 0.0));
    let mut clips = Vec::new();
    for _ in 0..240 {
        let airborne = !enemy_agent(reg, enemy).is_grounded();
        run_ai_tick_with_navigation(reg, runtime, STEER_DT, Some(graph), Some(world));
        assert_eq!(
            enemy_state_name(reg, enemy),
            TEST_ALERT_STATE,
            "the activity stays unchanged through the launch"
        );
        clips.push((airborne, enemy_animation(reg, enemy)));
        if !airborne {
            return clips;
        }
        agent_steering::tick(
            reg,
            world,
            Some(graph),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            STEER_DT,
        );
    }
    panic!("the launched enemy must land");
}

#[test]
fn airborne_launch_plays_jump_loop_after_fall_delay_then_lands() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = travelling_chaser(
        &mut reg,
        &mut runtime,
        &world,
        &graph,
        enemy_mesh_with_jump_loop(),
    );

    let clips = clips_through_vertical_launch(&mut reg, &mut runtime, &world, &graph, enemy);
    let air_ticks = clips.iter().filter(|(airborne, _)| *airborne).count() as u32;
    assert!(
        air_ticks > crate::launch::NPC_FALL_DELAY_TICKS,
        "fixture: the flight outlasts the fall delay ({air_ticks} ticks)"
    );
    for (tick, (airborne, clip)) in clips.iter().enumerate() {
        let air_tick = tick as u32 + 1;
        let expected = if !airborne {
            // Landing returns to the activity's resolved clip: still travelling.
            "locomotion"
        } else if air_tick >= crate::launch::NPC_FALL_DELAY_TICKS {
            "jump_loop"
        } else {
            "locomotion"
        };
        assert_eq!(clip, expected, "AI tick {air_tick} after the launch");
    }
    assert!(
        !clips.last().unwrap().0,
        "the last tick reads the landed body"
    );
}

#[test]
fn airborne_launch_without_jump_loop_keeps_current_clip() {
    let floor = OpenFloor::new();
    let world = floor.collision_world();
    let graph = floor.nav_graph();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let enemy = travelling_chaser(&mut reg, &mut runtime, &world, &graph, enemy_mesh());

    let clips = clips_through_vertical_launch(&mut reg, &mut runtime, &world, &graph, enemy);
    assert!(clips.len() as u32 > crate::launch::NPC_FALL_DELAY_TICKS);
    assert!(
        clips.iter().all(|(_, clip)| clip == "locomotion"),
        "a mesh without `jump_loop` keeps its clip through the launch: {clips:?}"
    );
    assert!(
        !runtime.warned.contains("anim:jump_loop"),
        "an undeclared airborne clip is never requested, so nothing warns"
    );
}

#[test]
fn horizontal_shove_keeps_ground_clip() {
    // A stopped chaser rests on its graph's rest clip. A grounded horizontal
    // shove moves it fast, but knockback never picks a stride: the clip and the
    // locomotion latch stay put, and a grounded launch never plays `jump_loop`.
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, Vec3::new(10.0, 0.0, 0.0));
    let enemy = spawn_enemy(
        &mut reg,
        Vec3::ZERO,
        brain_with(tuning(), TEST_ALERT_STATE),
        50.0,
    );
    reg.set_component(enemy, enemy_mesh_with_jump_loop())
        .unwrap();
    let mut agent = enemy_agent(&reg, enemy);
    agent.ground = postretro_foundation::GroundRef::World;
    agent.velocity = Vec3::ZERO;
    reg.set_component(enemy, agent).unwrap();

    run_ai_tick(&mut reg, &mut runtime, STEER_DT);
    assert_eq!(enemy_animation(&reg, enemy), "idle", "fixture: rest clip");

    launch_enemy(&mut reg, enemy, Vec3::new(6.0, 0.0, 0.0));
    for tick in 0..(2 * crate::launch::NPC_FALL_DELAY_TICKS) {
        run_ai_tick(&mut reg, &mut runtime, STEER_DT);
        assert!(enemy_agent(&reg, enemy).is_grounded());
        assert_eq!(
            enemy_animation(&reg, enemy),
            "idle",
            "tick {tick}: a shove keeps the ground clip"
        );
        assert!(
            !enemy_locomotion_moving(&reg, enemy),
            "tick {tick}: knockback never sets the stride latch"
        );
    }
}

/// A respawn in place, as the respawn drain leaves it for the AI: the pawn's
/// life counter moves on (`sim::respawn::drain` bumps it; its own tests pin
/// that), so every NPC runs the respawn drop at its next run.
fn respawn_in_place(reg: &mut EntityRegistry, pawn: EntityId) {
    let mut movement = reg
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .clone();
    movement.life_counter = movement.life_counter.wrapping_add(1);
    reg.set_component(pawn, movement).unwrap();
}

/// An NPC brain already engaged on `target` in its life `life`.
fn engaged_on(mut brain: BrainComponent, target: EntityId, life: u32) -> BrainComponent {
    brain.acquired_target = Some(target);
    brain.acquired_target_life = life;
    brain
}

#[path = "attack_mode_tests.rs"]
mod attack_modes;
