//! Shared, VM-free state for fixed-tick `entity_spawner` execution.
//!
//! The context is session-owned because reaction registries retain closures
//! across level reloads. Its per-level interior is replaced atomically during
//! lifecycle install, leaving the later fixed-tick executor no reason to enter
//! a script context or data registry.
//!
//! See: context/lib/scripting.md §12 (reaction dispatch — `spawnFromSpawner`);
//!      context/lib/entity_model.md (entity materialization)

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::map_ordinal::MapOrdinal;
use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, ScriptCtx, Transform};
use postretro_foundation::{BehaviorDrawSalt, NavAgentParams};
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;
use postretro_scripting_core::reaction_registry::ReactionPrimitiveRegistry;
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

use crate::blocked_placement::warn_if_inside_volume;
use crate::collision::NpcVolumes;
use crate::scripting::builtins::data_archetype::{
    DescriptorSpawnInputs, ai_capsule_center_from_feet_offset, attach_descriptor_components,
};
use crate::scripting::builtins::descriptor_materializes_ai_enemy;
use crate::scripting::map_entity::MapEntity;

/// Fixed enemy attack windup after runtime spawn, in milliseconds.
///
/// This is gameplay policy, not interpolation policy. It intentionally starts
/// at the present interpolation ceiling (250 ms) but may grow independently.
pub const SPAWN_ATTACK_WINDUP_MS: f32 = 250.0;

#[cfg(any(test, feature = "test-support"))]
pub fn spawn_windup_covers_interpolation_ceiling(
    windup_ms: f32,
    interpolation_ceiling_micros: u64,
) -> bool {
    windup_ms >= interpolation_ceiling_micros as f32 / 1000.0
}

#[derive(Debug)]
pub struct SpawnContextState {
    pub(crate) resolved_enemy_descriptors: HashMap<String, EntityTypeDescriptor>,
    pub(crate) resolved_item_descriptors: HashMap<String, EntityTypeDescriptor>,
    pub(crate) agent_params: Option<NavAgentParams>,
    /// Weapon archetype names from the level's whole descriptor table. A
    /// spawn's equipment resolves its weapons here, and weapons never enter
    /// the AI-only descriptor cache.
    weapon_names: Arc<BTreeSet<String>>,
    /// One zero-match warn per distinct tag per level; cleared on level refill.
    pub(crate) warned_zero_match_tags: HashSet<String>,
    /// Runtime-spawned mesh entities awaiting their already-built install-time
    /// clip table. Drained once by the host after attachment.
    pending_mesh_clip_resolves: Vec<EntityId>,
    /// Enemies each spawner has released this level: the count half of a
    /// runtime spawn's behavior draw salt. Level install resets it with the
    /// rest of the per-level state, as a level's spawns restart.
    spawn_counts: HashMap<EntityId, u32>,
    warned_capacity_exhaustion: bool,
    /// The loaded level's volumes that stop NPCs, for the warning about a spawn
    /// inside one.
    npc_volumes: NpcVolumes,
    /// Spawners that have warned of a spawn inside a volume this level: each
    /// batch lands on the same spots, so one warning says it all.
    warned_inside_volume: HashSet<EntityId>,
    /// Connected clients keep their local spawner context for map preload, but
    /// must materialize runtime enemies only from host snapshots.
    can_materialize_runtime_spawns: bool,
}

impl Default for SpawnContextState {
    fn default() -> Self {
        Self {
            resolved_enemy_descriptors: HashMap::new(),
            resolved_item_descriptors: HashMap::new(),
            agent_params: None,
            weapon_names: Default::default(),
            warned_zero_match_tags: HashSet::new(),
            pending_mesh_clip_resolves: Vec::new(),
            spawn_counts: HashMap::new(),
            warned_capacity_exhaustion: false,
            npc_volumes: NpcVolumes::default(),
            warned_inside_volume: HashSet::new(),
            // Outside a connected-client session, spawning is authoritative.
            can_materialize_runtime_spawns: true,
        }
    }
}

/// Session-built shared handle supplied to both trigger and app-side command
/// routes. It is intentionally not an ECS component and therefore is not part
/// of the serde component vocabulary.
#[derive(Debug, Clone, Default)]
pub struct SpawnContext {
    state: Rc<RefCell<SpawnContextState>>,
}

impl SpawnContext {
    /// `resolved_enemy_descriptors` holds only the level's AI spawn archetypes.
    /// `descriptors` is the unfiltered table: it supplies the weapon names
    /// those archetypes' equipment resolves against.
    pub fn replace_level_data(
        &self,
        resolved_enemy_descriptors: HashMap<String, EntityTypeDescriptor>,
        agent_params: Option<NavAgentParams>,
        descriptors: &[EntityTypeDescriptor],
    ) {
        let (can_materialize_runtime_spawns, npc_volumes, resolved_item_descriptors) = {
            let state = self.state.borrow();
            (
                state.can_materialize_runtime_spawns,
                state.npc_volumes.clone(),
                state.resolved_item_descriptors.clone(),
            )
        };
        *self.state.borrow_mut() = SpawnContextState {
            resolved_enemy_descriptors,
            resolved_item_descriptors,
            agent_params,
            weapon_names: Arc::new(
                crate::scripting::builtins::npc_equipment::resolved_weapon_names(descriptors),
            ),
            warned_zero_match_tags: HashSet::new(),
            pending_mesh_clip_resolves: Vec::new(),
            spawn_counts: HashMap::new(),
            warned_capacity_exhaustion: false,
            npc_volumes,
            warned_inside_volume: HashSet::new(),
            can_materialize_runtime_spawns,
        };
    }

    /// Refresh future spawns from the committed active snapshot. Its visual
    /// fields already reflect level-resource deferral. Counts, warning scopes
    /// and pending binding work remain owned by this level's context.
    pub fn refresh_npc_descriptors(&self, descriptors: &[EntityTypeDescriptor]) {
        let mut state = self.state.borrow_mut();
        state.weapon_names =
            Arc::new(crate::scripting::builtins::npc_equipment::resolved_weapon_names(descriptors));
        for (name, cached) in &mut state.resolved_enemy_descriptors {
            match descriptors
                .iter()
                .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
            {
                // Install admits only AI enemies to this cache. A reload that
                // drops `behavior` must not turn the spawner into a prop source.
                Some(active) if descriptor_materializes_ai_enemy(active) => {
                    *cached = active.clone();
                }
                // Retain the level-resolved spawn entry until the next level
                // load. A still-registered archetype keeps supplying its
                // lifecycle table; a removed one's table stops applying.
                Some(active) => {
                    cached.life_states = active.life_states.clone();
                }
                None => {
                    cached.life_states = None;
                }
            }
        }
        for (name, cached) in &mut state.resolved_item_descriptors {
            if let Some(active) = descriptors
                .iter()
                .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
                && active.touchable.is_some()
                && !descriptor_materializes_ai_enemy(active)
            {
                *cached = active.clone();
            }
        }
    }

    pub(crate) fn replace_item_level_data(
        &self,
        resolved_item_descriptors: HashMap<String, EntityTypeDescriptor>,
        agent_params: Option<NavAgentParams>,
        descriptors: &[EntityTypeDescriptor],
    ) {
        let mut state = self.state.borrow_mut();
        state.resolved_item_descriptors = resolved_item_descriptors;
        if state.agent_params.is_none() {
            state.agent_params = agent_params;
        }
        state.weapon_names =
            Arc::new(crate::scripting::builtins::npc_equipment::resolved_weapon_names(descriptors));
    }

    pub(crate) fn item_spawn_inputs(
        &self,
        item_name: &str,
    ) -> Option<(
        EntityTypeDescriptor,
        Option<NavAgentParams>,
        Arc<BTreeSet<String>>,
    )> {
        let state = self.state.borrow();
        let descriptor = state.resolved_item_descriptors.get(item_name)?.clone();
        Some((descriptor, state.agent_params, state.weapon_names.clone()))
    }

    pub fn clear(&self) {
        let can_materialize_runtime_spawns = self.state.borrow().can_materialize_runtime_spawns;
        *self.state.borrow_mut() = SpawnContextState {
            can_materialize_runtime_spawns,
            ..Default::default()
        };
    }

    /// Whether this session materializes runtime spawns: the authority's role.
    pub fn runtime_spawn_authority(&self) -> bool {
        self.state.borrow().can_materialize_runtime_spawns
    }

    pub fn set_runtime_spawn_authority(&self, enabled: bool) {
        self.state.borrow_mut().can_materialize_runtime_spawns = enabled;
    }

    /// Install the level's volumes that stop NPCs. The host sets them once the
    /// level's collision world is built, before anything is placed.
    pub fn set_npc_volumes(&self, volumes: NpcVolumes) {
        self.state.borrow_mut().npc_volumes = volumes;
    }

    pub fn npc_volumes(&self) -> NpcVolumes {
        self.state.borrow().npc_volumes.clone()
    }

    fn state(&self) -> std::cell::Ref<'_, SpawnContextState> {
        self.state.borrow()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resolved_enemy_descriptors_for_test(
        &self,
    ) -> std::cell::Ref<'_, HashMap<String, EntityTypeDescriptor>> {
        std::cell::Ref::map(self.state.borrow(), |state| {
            &state.resolved_enemy_descriptors
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn agent_params_for_test(&self) -> Option<NavAgentParams> {
        self.state.borrow().agent_params
    }

    pub fn take_pending_mesh_clip_resolves(&self) -> Vec<EntityId> {
        std::mem::take(&mut self.state.borrow_mut().pending_mesh_clip_resolves)
    }

    pub(crate) fn queue_mesh_clip_resolve(&self, id: EntityId) {
        self.state.borrow_mut().pending_mesh_clip_resolves.push(id);
    }

    fn spawn_count(&self, spawner: EntityId) -> u32 {
        self.state
            .borrow()
            .spawn_counts
            .get(&spawner)
            .copied()
            .unwrap_or(0)
    }

    /// Claim the next spawn count of `spawner` this level.
    fn next_spawn_count(&self, spawner: EntityId) -> u32 {
        let mut state = self.state.borrow_mut();
        let count = state.spawn_counts.entry(spawner).or_insert(0);
        let claimed = *count;
        *count = count.saturating_add(1);
        claimed
    }

    fn warn_zero_match_tag_once(&self, tag: &str) {
        if self
            .state
            .borrow_mut()
            .warned_zero_match_tags
            .insert(tag.to_string())
        {
            log::warn!("[Spawner] tag `{tag}` matched no entity_spawner entities; skipping");
        }
    }

    pub(crate) fn warn_capacity_exhaustion_once(&self) {
        let mut state = self.state.borrow_mut();
        if !state.warned_capacity_exhaustion {
            state.warned_capacity_exhaustion = true;
            log::warn!("[Spawner] entity registry exhausted while spawning; stopping batch");
        }
    }

    /// Warn once per spawner that its spawns land inside a volume.
    fn warn_spawn_inside_volume_once(
        &self,
        registry: &EntityRegistry,
        spawner: EntityId,
        enemy: EntityId,
    ) {
        let mut state = self.state.borrow_mut();
        if state.npc_volumes.is_empty() || state.warned_inside_volume.contains(&spawner) {
            return;
        }
        if warn_if_inside_volume(&state.npc_volumes, registry, enemy) {
            state.warned_inside_volume.insert(spawner);
        }
    }

    fn can_materialize_runtime_spawns(&self) -> bool {
        self.state.borrow().can_materialize_runtime_spawns
    }
}

/// Trigger tags resolve only against the Spawner column: an unrelated entity
/// sharing a tag never becomes a spawn target.
pub(crate) fn spawn_from_spawner_tag(
    registry: &mut EntityRegistry,
    tag: &str,
    context: &SpawnContext,
) {
    if tag.is_empty() {
        log::warn!("[Spawner] spawnFromSpawner requires a non-empty fire-time tag; skipping");
        return;
    }
    if !context.can_materialize_runtime_spawns() {
        return;
    }
    let targets: Vec<_> = registry
        .query_by_component_and_tag(ComponentKind::Spawner, Some(tag))
        .map(|(id, _)| id)
        .collect();
    if targets.is_empty() {
        context.warn_zero_match_tag_once(tag);
        return;
    }
    spawn_from_spawner_targets(registry, &targets, context);
}

/// The ordinary named-event drain already resolved Transform targets. Retain
/// only spawners, then converge on the same executor as the trigger route.
#[cfg(not(feature = "test-support"))]
pub(crate) fn spawn_from_spawner_targets(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    context: &SpawnContext,
) {
    spawn_from_spawner_targets_inner(registry, targets, context);
}

/// Test-support access for binary-owned spawner materialization tests.
#[cfg(feature = "test-support")]
pub fn spawn_from_spawner_targets(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    context: &SpawnContext,
) {
    spawn_from_spawner_targets_inner(registry, targets, context);
}

fn spawn_from_spawner_targets_inner(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    context: &SpawnContext,
) {
    if !context.can_materialize_runtime_spawns() {
        return;
    }
    let spawners: Vec<_> = targets
        .iter()
        .copied()
        .filter_map(|id| {
            let spawner = registry.get_component::<SpawnerComponent>(id).ok()?.clone();
            let transform = *registry.get_component::<Transform>(id).ok()?;
            Some(ResolvedSpawner {
                id,
                spawner,
                transform,
            })
        })
        .collect();
    spawn_resolved_spawners(registry, spawners, context);
}

/// A spawner member step (`s.fire()`): spawn from exactly this spawner, never
/// from a sibling sharing its tag. The caller has already generation-checked
/// `id`; an id that is live but carries no spawner warns and spawns nothing.
/// Named dispatch, a scheduler landing and the trigger tick all land here.
pub(crate) fn spawn_from_spawner_member(
    registry: &mut EntityRegistry,
    id: EntityId,
    context: &SpawnContext,
) {
    if !matches!(
        registry.has_component_kind(id, ComponentKind::Spawner),
        Ok(true)
    ) {
        log::warn!("[Spawner] spawnFromSpawner step target {id:?} is not a spawner; skipping");
        return;
    }
    spawn_from_spawner_targets_inner(registry, &[id], context);
}

/// Register the id-keyed `spawnFromSpawner` sequence step that a spawner
/// member's `fire()` emits. Steps are not deduplicated: two `fire()` steps on
/// one member spawn two batches. `SpawnContext` runtime-spawn authority still
/// gates materialization.
pub fn register_sequenced_spawner_primitives(
    registry: &mut SequencedPrimitiveRegistry,
    ctx: ScriptCtx,
    context: SpawnContext,
) {
    registry.register("spawnFromSpawner", move |id, _args| {
        spawn_from_spawner_member(&mut ctx.registry.borrow_mut(), id, &context);
        Ok(())
    });
}

struct ResolvedSpawner {
    id: EntityId,
    spawner: SpawnerComponent,
    transform: Transform,
}

fn spawn_resolved_spawners(
    registry: &mut EntityRegistry,
    spawners: Vec<ResolvedSpawner>,
    context: &SpawnContext,
) {
    for ResolvedSpawner {
        id: spawner_id,
        spawner,
        transform: spawner_transform,
    } in spawners
    {
        if !spawner.resolved || spawner.count == 0 {
            continue;
        }
        // Each NPC carries the spawner's `spawned_tags`, so `npcs({ tag })`
        // reaches a closet's output. The spawner's own tags never pass on: a
        // spawner never dies, and a `progress` over its output's tag must not
        // count it.
        let tags = &spawner.spawned_tags;
        let Some((descriptor, agent_params, weapon_names)) = ({
            let state = context.state();
            state
                .resolved_enemy_descriptors
                .get(&spawner.archetype_name)
                .cloned()
                .map(|descriptor| (descriptor, state.agent_params, state.weapon_names.clone()))
        }) else {
            log::debug!(
                "[Spawner] {spawner_id} resolved archetype `{}` is absent from this level cache; skipping",
                spawner.archetype_name
            );
            continue;
        };

        let radius = agent_params
            .unwrap_or(crate::scripting::builtins::data_archetype::DEFAULT_AGENT_PARAMS)
            .radius;
        // The spawner origin authors the enemy's feet, matching the map-placement
        // path (`spawn_descriptor_instance`). Raise the base to the AI capsule
        // center so the shared `attach_descriptor_components` mesh offset and
        // hitbox rebase — both of which assume a center-origin Transform — land a
        // spawner-spawned enemy identically to a map-placed one of the same
        // archetype (otherwise it sinks ~half a capsule into the floor).
        let origin_shift = ai_capsule_center_from_feet_offset(&descriptor, agent_params);
        // The spawner carries a model frame (front `+Z`, up `+Y`), so its `+X`
        // is the front's left: copies fan out to the left of the map arrow.
        let fan_axis = spawner_transform.rotation * Vec3::X;
        // The spawner's authored entity index salts its enemies' behavior
        // draws, so same-descriptor spawns differ by spawner and spawn count
        // and replay the same whatever else spawned first.
        let spawner_ordinal = registry
            .get_component::<MapOrdinal>(spawner_id)
            .ok()
            .map(|ordinal| ordinal.0);
        let equipment_key = registry.get_map_kvp(spawner_id, "equipment").ok().flatten();
        for index in 0..spawner.count {
            // The spawner origin authors the enemy's feet; copies fan out along
            // `fan_axis`. This feet position is the synthetic MapEntity
            // `origin` — the un-raised value — so descriptor components that stamp
            // straight from `MapEntity.origin` (e.g. a `light` block) land at the
            // feet, exactly as a map-placed instance does (`spawn_descriptor_instance`
            // passes the raw feet origin while raising only the Transform). The
            // Transform below is the raised capsule center.
            let feet_position =
                spawner_transform.position + fan_axis * (index as f32 * 2.0 * radius);
            let transform = Transform {
                position: feet_position + origin_shift,
                rotation: spawner_transform.rotation,
                scale: spawner_transform.scale,
            };
            let Some(enemy) = registry.try_spawn(transform, tags) else {
                context.warn_capacity_exhaustion_once();
                return;
            };
            let count = context.spawn_count(spawner_id);
            let draw_salt =
                spawner_ordinal.map(|spawner| BehaviorDrawSalt::Spawned { spawner, count });
            let mut key_values: std::collections::HashMap<_, _> =
                [("enabled_on_spawn".to_owned(), "true".to_owned())]
                    .into_iter()
                    .collect();
            if let Some(key) = &equipment_key {
                key_values.insert("equipment".into(), key.clone());
            }
            let synthetic_map_entity = MapEntity {
                map_ordinal: None,
                classname: spawner.archetype_name.clone(),
                origin: feet_position,
                angles: Vec3::ZERO,
                key_values,
                tags: tags.clone(),
            };
            attach_descriptor_components(
                registry,
                enemy,
                &descriptor,
                &synthetic_map_entity,
                DescriptorSpawnInputs {
                    attach_weapon: false,
                    spawn_path: DescriptorSpawnPath::RuntimeSpawn,
                    agent_params,
                    known_weapons: &weapon_names,
                    draw_salt,
                    spawner: Some(spawner_id),
                },
            );
            context.warn_spawn_inside_volume_once(registry, spawner_id, enemy);
            if spawner.keep_corpse {
                registry.set_keep_corpse(enemy);
            }
            if matches!(
                registry.has_component_kind(enemy, ComponentKind::Mesh),
                Ok(true)
            ) {
                // The model was uploaded and its clip table was built during
                // level install from the resolved spawner archetype. Queue only
                // this new entity for a host-side index fill; never upload in
                // the fixed-tick path.
                context.queue_mesh_clip_resolve(enemy);
            }
            // Behavior-graph attachment initializes cooldowns empty. Seed every
            // declared attack only after descriptor attachment so a newly spawned
            // enemy cannot attack before remote interpolation's maximum delay
            // has elapsed and the remote presentation has had time to arrive.
            //
            // Attach used the final salt for both the brain and equipment.
            // Claim only a copy that actually materialized a brain.
            if let Ok(mut brain) = registry.get_component::<BrainComponent>(enemy).cloned() {
                context.next_spawn_count(spawner_id);
                let windup_ms = SPAWN_ATTACK_WINDUP_MS;
                for attack_name in brain.graph.attacks.keys() {
                    brain
                        .attack_cooldown_remaining_ms
                        .entry(attack_name.clone())
                        .and_modify(|remaining_ms| *remaining_ms = remaining_ms.max(windup_ms))
                        .or_insert(windup_ms);
                }
                let _ = registry.set_component(enemy, brain);
            }
            // A tagged spawn joins the latest-started running pool whose
            // member tag it carries, in issue order beside pool requests.
            crate::attack_pools::queue_spawn_join(registry, enemy);
        }
    }
}

pub(crate) fn register_spawner_reaction_primitives(
    registry: &mut ReactionPrimitiveRegistry,
    context: SpawnContext,
) {
    registry.register_tagged("spawnFromSpawner", move |registry, tag, targets, _args| {
        if tag.is_empty() {
            log::warn!("[Spawner] spawnFromSpawner requires a non-empty fire-time tag; skipping");
            return Ok(());
        }
        if targets.iter().any(|id| {
            registry
                .has_component_kind(*id, ComponentKind::Spawner)
                .unwrap_or(false)
        }) {
            spawn_from_spawner_targets(registry, targets, &context);
        } else {
            // The generic app-side dispatcher resolves Transform targets. Use the
            // authored tag to retain zero-match diagnostics when those targets
            // are absent or all belong to non-spawner entities.
            spawn_from_spawner_tag(registry, tag, &context);
        }
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    use glam::Quat;
    use postretro_entities::components::agent::AgentComponent;
    use postretro_entities::components::brain::BrainComponent;
    use postretro_entities::components::health::{HealthComponent, Hitbox};
    use postretro_entities::components::light::LightComponent;
    use postretro_entities::components::player_movement::PlayerMovementComponent;
    use postretro_entities::provenance::DescriptorProvenance;
    use postretro_scripting_core::data_descriptors::{
        ActionVerb, AirParams, BehaviorActivityDescriptor, CapsuleParams, EntityTypeDescriptor,
        FallParams, GroundParams, LightDescriptor, MotionVerb, NamedReaction,
        PlayerMovementDescriptor, ProgressDescriptor, ReactionDescriptor, SlopeParams, SpeedParams,
    };
    use postretro_scripting_core::data_registry::DataRegistry;
    use postretro_scripting_core::reaction_dispatch::ProgressTracker;

    use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
    use postretro_ai::run_ai_tick;

    const TAG: &str = "closet";

    fn context() -> SpawnContext {
        context_with_descriptor(behavior_enemy_descriptor("cultist"))
    }

    fn test_agent_params() -> NavAgentParams {
        NavAgentParams {
            radius: 0.4,
            height: 1.8,
            step_height: 0.4,
            max_slope_deg: 45.0,
        }
    }

    /// The feet→center raise the materialization path applies to the `cultist`
    /// AI archetype under the shared test agent params. Computed via the same
    /// offset helper the production path uses so these assertions track any
    /// params change rather than hard-coding the raise.
    fn cultist_feet_to_center_shift() -> Vec3 {
        ai_capsule_center_from_feet_offset(
            &behavior_enemy_descriptor("cultist"),
            Some(test_agent_params()),
        )
    }

    fn context_with_descriptor(descriptor: EntityTypeDescriptor) -> SpawnContext {
        let context = SpawnContext::default();
        context.replace_level_data(
            [("cultist".to_string(), descriptor)].into_iter().collect(),
            Some(test_agent_params()),
            &[],
        );
        context
    }

    fn add_spawner(
        registry: &mut EntityRegistry,
        tag: &str,
        count: u32,
        resolved: bool,
        transform: Transform,
    ) -> EntityId {
        let id = registry.try_spawn(transform, &[tag.to_string()]).unwrap();
        registry
            .set_component(
                id,
                SpawnerComponent {
                    archetype_name: "cultist".to_string(),
                    count,
                    spawned_tags: Vec::new(),
                    keep_corpse: false,
                    resolved,
                },
            )
            .unwrap();
        id
    }

    fn spawned(registry: &EntityRegistry) -> Vec<EntityId> {
        registry
            .iter_with_kind(ComponentKind::Brain)
            .map(|(id, _)| id)
            .collect()
    }

    fn player_movement() -> PlayerMovementComponent {
        PlayerMovementComponent::from_descriptor(&PlayerMovementDescriptor {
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
            forgiveness: None,
            crouch: None,
            slide: None,
            swim: None,
            vault: None,
            view_feel: None,
        })
    }

    fn spawn_attackable_player(registry: &mut EntityRegistry) -> EntityId {
        let player = registry.spawn(Transform {
            position: Vec3::X,
            ..Transform::default()
        });
        registry.set_component(player, player_movement()).unwrap();
        registry
            .set_component(
                player,
                HealthComponent {
                    max: 100.0,
                    current: 100.0,
                    hitbox: Some(Hitbox {
                        half_extents: Vec3::new(0.3, 0.9, 0.3),
                        offset: Vec3::ZERO,
                    }),
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .unwrap();
        player
    }

    // R8 (P13): enemies one spawner releases on one tick read different rolls
    // on their first evaluation, salted by the spawner's authored index and
    // spawn count rather than registry ids.
    #[test]
    fn same_tick_spawns_draw_rolls_salted_by_spawner_placement_and_count() {
        let rolls_after_two_fires = |unrelated_entities_first: usize| {
            let mut registry = EntityRegistry::new();
            for _ in 0..unrelated_entities_first {
                registry.spawn(Transform::default());
            }
            let spawner = add_spawner(&mut registry, TAG, 2, true, Transform::default());
            registry.set_component(spawner, MapOrdinal(12)).unwrap();
            let context = context();
            spawn_from_spawner_tag(&mut registry, TAG, &context);
            spawn_from_spawner_tag(&mut registry, TAG, &context);
            spawned(&registry)
                .into_iter()
                .map(|id| {
                    registry
                        .get_component::<BrainComponent>(id)
                        .unwrap()
                        .activity_roll(0)
                        .expect("the initial activity is seated")
                })
                .collect::<Vec<_>>()
        };

        let rolls = rolls_after_two_fires(0);
        assert_eq!(rolls.len(), 4, "two fires of a count-2 spawner");
        for (index, roll) in rolls.iter().enumerate() {
            assert!((0.0..1.0).contains(roll));
            assert!(
                !rolls[index + 1..].contains(roll),
                "every spawn draws its own roll: {rolls:?}"
            );
        }
        assert_eq!(
            rolls_after_two_fires(3),
            rolls,
            "shifted registry ids leave each spawn's roll unchanged"
        );
    }

    fn set_spawned_tags(registry: &mut EntityRegistry, spawner: EntityId, tags: &[&str]) {
        let mut component = registry
            .get_component::<SpawnerComponent>(spawner)
            .unwrap()
            .clone();
        component.spawned_tags = tags.iter().map(|tag| tag.to_string()).collect();
        registry.set_component(spawner, component).unwrap();
    }

    // An NPC spawned by a spawner whose `spawned_tags` include `x` carries
    // exactly those tags (never the spawner's own), and `npcs({ tag: x })`
    // reaches it. Firing stays stateless across repeats.
    #[test]
    fn repeated_fire_is_stateless_and_spawned_npcs_carry_the_spawned_tags() {
        let mut registry = EntityRegistry::new();
        let spawner = add_spawner(&mut registry, TAG, 2, true, Transform::default());
        set_spawned_tags(&mut registry, spawner, &["wing_b", "wave_1"]);
        let context = context();

        spawn_from_spawner_tag(&mut registry, TAG, &context);
        spawn_from_spawner_tag(&mut registry, TAG, &context);

        let enemies = spawned(&registry);
        assert_eq!(enemies.len(), 4);
        for &enemy in &enemies {
            assert_eq!(
                registry.get_tags(enemy).unwrap(),
                &["wing_b".to_string(), "wave_1".to_string()],
                "each spawned NPC carries the spawner's `spawned_tags`, not its own `_tags`"
            );
            assert_eq!(
                registry
                    .get_component::<DescriptorProvenance>(enemy)
                    .unwrap()
                    .spawn_path,
                DescriptorSpawnPath::RuntimeSpawn
            );
            assert!(registry.get_component::<AgentComponent>(enemy).is_ok());
        }
        let group = postretro_scripting_core::group_resolution::resolve_group(
            &registry,
            &postretro_entities::GroupTarget {
                kind: postretro_entities::GroupKind::Npc,
                tag: Some("wing_b".to_string()),
            },
        );
        assert_eq!(group, enemies, "`npcs({{ tag }})` reaches the spawned NPCs");
    }

    #[test]
    fn keep_corpse_applies_to_every_spawn_from_its_placement() {
        use crate::scripting::builtins::{
            apply_data_archetype_dispatch, data_archetype_test_fixtures::placement, entity_spawner,
            handle_in_next_slot,
        };
        use postretro_entities::{
            HealthDescriptor, LifeStatesDescriptor, NpcBody, NpcLifeStateProfile,
        };
        use std::collections::{BTreeMap, HashSet};

        let mut registry = EntityRegistry::new();
        let place_spawner = |registry: &mut EntityRegistry, key_values: &[(&str, &str)]| {
            let mut entity = placement("entity_spawner", key_values);
            entity.tags.push("story".to_string());
            let id = handle_in_next_slot(entity_spawner::handle, &entity, registry).unwrap();
            let mut spawner = registry
                .get_component::<SpawnerComponent>(id)
                .unwrap()
                .clone();
            spawner.resolved = true;
            registry.set_component(id, spawner).unwrap();
            id
        };
        let common = [("archetype", "cultist"), ("count", "2")];
        let exempt = place_spawner(&mut registry, &[common[0], common[1], ("keep_corpse", "1")]);
        let ordinary = place_spawner(&mut registry, &common);
        let mut descriptor = behavior_enemy_descriptor("cultist");
        descriptor.health = Some(HealthDescriptor {
            max: 10.0,
            ..Default::default()
        });
        descriptor.life_states = Some(LifeStatesDescriptor {
            initial: "alive".into(),
            states: Default::default(),
            npc_states: BTreeMap::from([
                ("alive".into(), NpcLifeStateProfile::default()),
                (
                    "dead".into(),
                    NpcLifeStateProfile {
                        body: NpcBody::Corpse,
                        shots_pass: true,
                        splash_pass: false,
                    },
                ),
            ])
            .into(),
            state_ids: BTreeMap::from([("alive".into(), 0), ("dead".into(), 1)]).into(),
            rejoin: Default::default(),
            table_revision: 0,
        });
        let context = context_with_descriptor(descriptor.clone());
        let map = [None, Some("0"), Some("1")].map(|value| {
            let args: Vec<_> = value
                .into_iter()
                .map(|value| ("keep_corpse", value))
                .collect();
            placement("cultist", &args)
        });
        apply_data_archetype_dispatch(&map, &[descriptor], &HashSet::new(), &mut registry, None);
        let [unset, zero, story] = spawned(&registry).try_into().unwrap();
        let mut progress = ProgressTracker::new();
        registry.set_map_corpse_budget(Some(2));
        for id in [unset, zero, story] {
            assert_eq!(registry.npc_life_state_id(id), Some(0));
            assert!(!registry.enter_npc_life_state(id, "alive"));
        }
        assert!(registry.take_npc_life_state_entries().is_empty());
        for id in [unset, zero] {
            assert!(registry.enter_npc_life_state(id, "dead"));
        }
        crate::npc_lifecycle::sweep(&mut registry, &mut progress, None);
        assert_eq!(registry.counted_corpse_count(), 2);
        assert!(registry.enter_npc_life_state(story, "dead"));
        crate::npc_lifecycle::sweep(&mut registry, &mut progress, None);
        assert_eq!(registry.counted_corpse_count(), 2);
        assert!(!registry.is_leaving_frame(story));
        assert!(!registry.is_leaving_frame(unset));
        assert!(!registry.is_leaving_frame(zero));
        registry.take_npc_life_state_entries();

        spawn_from_spawner_member(&mut registry, exempt, &context);
        spawn_from_spawner_member(&mut registry, ordinary, &context);
        spawn_from_spawner_member(&mut registry, exempt, &context);

        let all = spawned(&registry);
        let enemies = &all[3..];
        assert_eq!(
            enemies
                .iter()
                .map(|&enemy| registry.keep_corpse(enemy))
                .collect::<Vec<_>>(),
            [true, true, false, false, true, true]
        );
        assert!(
            enemies
                .iter()
                .all(|&enemy| registry.get_tags(enemy).unwrap().is_empty())
        );
        for &enemy in enemies {
            assert_eq!(registry.npc_life_state_id(enemy), Some(0));
            assert!(!registry.enter_npc_life_state(enemy, "alive"));
        }
        assert!(registry.take_npc_life_state_entries().is_empty());
        for &enemy in enemies {
            assert!(registry.enter_npc_life_state(enemy, "dead"));
        }
        crate::npc_lifecycle::sweep(&mut registry, &mut progress, None);
        assert!(registry.is_leaving_frame(unset));
        assert!(registry.is_leaving_frame(zero));
        assert_eq!(registry.counted_corpse_count(), 2);
        assert!(
            enemies
                .iter()
                .all(|&enemy| !registry.is_leaving_frame(enemy))
        );
        registry.set_map_corpse_budget(Some(0));
        crate::npc_lifecycle::sweep(&mut registry, &mut progress, None);
        assert_eq!(registry.counted_corpse_count(), 0);
        assert!(
            enemies
                .iter()
                .all(|&enemy| registry.is_leaving_frame(enemy) != registry.keep_corpse(enemy))
        );
        assert!(!registry.is_leaving_frame(story));
    }

    #[test]
    fn spawner_refresh_uses_the_new_life_state_ids_and_preserves_exemption_and_draw_count() {
        use postretro_entities::{LifeStatesDescriptor, NpcLifeStateProfile};

        let mut registry = EntityRegistry::new();
        let spawner = add_spawner(&mut registry, TAG, 1, true, Transform::default());
        let mut component = registry
            .get_component::<SpawnerComponent>(spawner)
            .unwrap()
            .clone();
        component.keep_corpse = true;
        registry.set_component(spawner, component).unwrap();
        let context = context();
        let mut descriptor = context.resolved_enemy_descriptors_for_test()["cultist"].clone();
        let state = |name: &str, id: u8| LifeStatesDescriptor {
            initial: name.to_owned(),
            states: Default::default(),
            npc_states: std::collections::BTreeMap::from([(
                name.to_owned(),
                NpcLifeStateProfile::default(),
            )])
            .into(),
            state_ids: std::collections::BTreeMap::from([(name.to_owned(), id)]).into(),
            rejoin: Default::default(),
            table_revision: 0,
        };
        descriptor.life_states = Some(state("alive", 0));
        context.refresh_npc_descriptors(std::slice::from_ref(&descriptor));
        spawn_from_spawner_member(&mut registry, spawner, &context);
        let first = spawned(&registry)[0];
        assert_eq!(registry.npc_life_state_id(first), Some(0));

        descriptor.life_states = Some(state("ready", 3));
        context.refresh_npc_descriptors(&[descriptor]);
        spawn_from_spawner_member(&mut registry, spawner, &context);
        let second = spawned(&registry)[1];
        assert_eq!(registry.npc_life_state_id(second), Some(3));
        assert!(registry.keep_corpse(first) && registry.keep_corpse(second));
        assert_eq!(context.state().spawn_counts[&spawner], 2);
        assert!(registry.take_npc_life_state_entries().is_empty());
    }

    // Regression: a reload that stripped `behavior` from a cached archetype
    // made its spawner release brainless props.
    #[test]
    fn spawner_refresh_keeps_level_ai_entry_when_reload_drops_behavior() {
        let mut registry = EntityRegistry::new();
        let spawner = add_spawner(&mut registry, TAG, 1, true, Transform::default());
        let context = context();
        let mut brainless = behavior_enemy_descriptor("cultist");
        brainless.behavior = None;
        let life_states = postretro_entities::LifeStatesDescriptor {
            initial: "ready".to_owned(),
            states: Default::default(),
            npc_states: std::collections::BTreeMap::from([(
                "ready".to_owned(),
                postretro_entities::NpcLifeStateProfile::default(),
            )])
            .into(),
            state_ids: std::collections::BTreeMap::from([("ready".to_owned(), 3_u8)]).into(),
            rejoin: Default::default(),
            table_revision: 0,
        };
        brainless.life_states = Some(life_states.clone());

        context.refresh_npc_descriptors(&[brainless]);
        spawn_from_spawner_member(&mut registry, spawner, &context);

        let enemies = spawned(&registry);
        assert_eq!(enemies.len(), 1, "the spawner still releases its AI enemy");
        let cached = context.resolved_enemy_descriptors_for_test();
        assert!(cached["cultist"].behavior.is_some());
        assert_eq!(
            cached["cultist"].life_states,
            Some(life_states),
            "a still-registered archetype keeps supplying its lifecycle table"
        );
        assert_eq!(registry.npc_life_state_id(enemies[0]), Some(3));
    }

    // A spawner tagged `x` with no `spawned_tags` spawns untagged NPCs; its
    // own tag never passes on.
    #[test]
    fn spawner_without_spawned_tags_spawns_untagged_npcs() {
        let mut registry = EntityRegistry::new();
        let spawner = add_spawner(&mut registry, TAG, 2, true, Transform::default());
        let context = context();

        spawn_from_spawner_member(&mut registry, spawner, &context);

        let enemies = spawned(&registry);
        assert_eq!(enemies.len(), 2);
        for &enemy in &enemies {
            assert!(registry.get_tags(enemy).unwrap().is_empty());
        }
        let group = postretro_scripting_core::group_resolution::resolve_group(
            &registry,
            &postretro_entities::GroupTarget {
                kind: postretro_entities::GroupKind::Npc,
                tag: Some(TAG.to_string()),
            },
        );
        assert!(group.is_empty(), "the spawner's `{TAG}` reaches no spawn");
    }

    #[test]
    fn spawned_enemy_latches_first_eligible_fire_after_interpolation_windup() {
        let mut registry = EntityRegistry::new();
        add_spawner(
            &mut registry,
            TAG,
            1,
            true,
            Transform {
                rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                ..Transform::default()
            },
        );
        let mut descriptor = behavior_enemy_descriptor("cultist");
        let behavior = Arc::make_mut(
            descriptor
                .behavior
                .as_mut()
                .expect("behavior enemy fixture declares a graph"),
        );
        behavior.attacks.insert(
            "slam".to_string(),
            crate::scripting::builtins::data_archetype_test_fixtures::body_strike_attack(
                12.0, 2.0, 0.0,
            ),
        );
        behavior
            .envelope
            .transitions
            .get_mut("idle")
            .expect("fixture declares its initial activity")[0]
            .to = "slam".to_string();
        behavior.envelope.activities.insert(
            "slam".to_string(),
            BehaviorActivityDescriptor {
                pose: None,
                flinch_to: None,
                staggered: false,
                passes: None,
                sound: None,
                animation: Some("attack".to_string()),
                motion: Some(MotionVerb::ChaseTarget),
                action: Some(ActionVerb::Attack {
                    name: "slam".to_string(),
                    at: None,
                    at_default: false,
                }),
                on_enter: None,
                facing: None,
                reposition: None,
                attack_turn: None,
                speed: None,
                layers: Default::default(),
            },
        );
        let declared_attack_names: Vec<_> = behavior.attacks.keys().cloned().collect();
        assert_eq!(
            declared_attack_names.len(),
            2,
            "the fixture exercises a two-attack graph"
        );
        let context = context_with_descriptor(descriptor);
        let player = spawn_attackable_player(&mut registry);

        spawn_from_spawner_tag(&mut registry, TAG, &context);
        let enemy = spawned(&registry).pop().expect("one spawned enemy");
        let spawned_forward = registry
            .get_component::<Transform>(enemy)
            .expect("spawned enemy retains its transform")
            .rotation
            * Vec3::Z;
        assert!(
            (spawned_forward - Vec3::X).length() < 1e-5,
            "the fixture starts the spawned enemy facing its live target"
        );
        let seed = SPAWN_ATTACK_WINDUP_MS;
        let cooldowns = &registry
            .get_component::<BrainComponent>(enemy)
            .expect("spawned enemy retains its brain")
            .attack_cooldown_remaining_ms;
        assert_eq!(
            cooldowns.len(),
            declared_attack_names.len(),
            "the spawn windup creates one cooldown entry for every declared attack"
        );
        for attack_name in &declared_attack_names {
            assert!(
                cooldowns.get(attack_name).copied().unwrap_or_default() >= seed,
                "the descriptor attachment must seed `{attack_name}` with the interpolation windup"
            );
        }

        let mut warned = postretro_ai::AiRuntime::noticing_on_sight();
        let dt_secs = 0.05;
        let windup_ticks = (seed / (dt_secs * 1000.0)).ceil() as usize;
        for tick in 1..windup_ticks {
            assert!(
                run_ai_tick(&mut registry, &mut warned, dt_secs).is_empty(),
                "no attack event may land while the {} ms interpolation windup gate is closed",
                seed
            );
            if tick == 1 {
                assert_eq!(
                    registry
                        .get_component::<BrainComponent>(enemy)
                        .expect("spawned enemy retains its brain")
                        .state_name(),
                    Some("slam"),
                    "the spawned enemy routes into the second, non-initial firing state"
                );
            }
        }
        assert_eq!(
            registry
                .get_component::<HealthComponent>(player)
                .unwrap()
                .current,
            100.0,
            "the player remains unharmed before the windup expires"
        );

        // The only gate that changes in this bounded scenario is the spawned
        // cooldown. The player stays alive, no collision world means clear LOS,
        // and the spawner authored the enemy already facing the target. The
        // active `slam` leaf must therefore fire on its first open dwell tick.
        let events = run_ai_tick(&mut registry, &mut warned, dt_secs);
        assert_eq!(
            events
                .iter()
                .map(|event| event.as_ref())
                .collect::<Vec<_>>(),
            vec![postretro_ai::ENEMY_ATTACK_EVENT],
            "the first post-windup eligible tick fires exactly once"
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(player)
                .unwrap()
                .current,
            88.0,
            "the first open firing dwell tick applies the declared damage"
        );

        // `slam` has no authored cooldown after firing. Empty later ticks
        // therefore demonstrate the active leaf's one-fire latch, not a
        // separate cooldown gate.
        for tick in 1..=2 {
            assert!(
                run_ai_tick(&mut registry, &mut warned, dt_secs).is_empty(),
                "same firing-leaf dwell does not emit a second event on later tick {tick}"
            );
            assert_eq!(
                registry
                    .get_component::<HealthComponent>(player)
                    .unwrap()
                    .current,
                88.0,
                "same firing-leaf dwell does not apply a second hit on later tick {tick}"
            );
        }
    }

    // `progress` counts kills only among the entities carrying its tag at
    // install. NPCs a spawner releases later carry `wave` through its
    // `spawned_tags` yet neither raise the total nor count.
    #[test]
    fn progress_counts_only_install_time_members_not_later_spawns_carrying_the_tag() {
        const WAVE: &str = "wave";
        let mut registry = EntityRegistry::new();
        let placed: Vec<EntityId> = (0..2)
            .map(|_| {
                registry
                    .try_spawn(Transform::default(), &[WAVE.to_string()])
                    .unwrap()
            })
            .collect();
        let spawner = add_spawner(&mut registry, TAG, 2, true, Transform::default());
        set_spawned_tags(&mut registry, spawner, &[WAVE]);
        let context = context();

        let mut data = DataRegistry::new();
        data.reactions.push(NamedReaction {
            name: "waveProgress".to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Progress(ProgressDescriptor {
                tag: WAVE.to_string(),
                // Install-time members: the two placed NPCs only (the
                // spawner carries `closet`, not `wave`), so 2/2 crosses and
                // 1/2 does not. Counting the two spawns toward the total would
                // hold two placed kills at 2/4.
                at: 0.6,
                fire: "release".to_string(),
            }),
        });
        let mut progress = ProgressTracker::new();
        progress.initialize(&data, &registry);

        spawn_from_spawner_member(&mut registry, spawner, &context);
        let released = spawned(&registry);
        assert_eq!(released.len(), 2);
        for &npc in &released {
            assert!(
                registry.get_tags(npc).unwrap().contains(&WAVE.to_string()),
                "the released NPC carries `wave` from `spawned_tags`"
            );
            assert!(
                progress.on_entity_killed(npc).is_empty(),
                "a later spawn carrying `wave` never counts"
            );
        }
        assert!(
            progress.on_entity_killed(placed[0]).is_empty(),
            "one placed kill is half the install-time total"
        );
        assert_eq!(
            progress.on_entity_killed(placed[1]),
            vec!["release".to_string()],
            "the total stays the two install-time members"
        );
    }

    // Seam: the member path spawns from that spawner only, and every
    // call is a fresh batch.
    #[test]
    fn member_spawn_ignores_a_sibling_sharing_the_tag_and_repeats_are_two_batches() {
        let mut registry = EntityRegistry::new();
        let chosen = add_spawner(&mut registry, TAG, 2, true, Transform::default());
        let sibling = add_spawner(
            &mut registry,
            TAG,
            3,
            true,
            Transform {
                position: Vec3::new(10.0, 0.0, 0.0),
                ..Transform::default()
            },
        );
        let context = context();

        spawn_from_spawner_member(&mut registry, chosen, &context);
        spawn_from_spawner_member(&mut registry, chosen, &context);

        assert_eq!(spawned(&registry).len(), 4, "two batches of `chosen`'s 2");
        let sibling_x = registry
            .get_component::<Transform>(sibling)
            .unwrap()
            .position
            .x;
        assert!(
            spawned(&registry).iter().all(|&id| {
                registry.get_component::<Transform>(id).unwrap().position.x < sibling_x - 1.0
            }),
            "nothing spawns at the sibling"
        );
    }

    #[test]
    fn member_spawn_on_a_non_spawner_warns_and_spawns_nothing() {
        let mut registry = EntityRegistry::new();
        let not_a_spawner = registry
            .try_spawn(Transform::default(), &[TAG.to_string()])
            .unwrap();
        let context = context();

        let capture = postretro_test_log_capture::LogCapture::start();
        spawn_from_spawner_member(&mut registry, not_a_spawner, &context);

        assert!(spawned(&registry).is_empty());
        assert!(capture.records().iter().any(|record| {
            record.level == log::Level::Warn && record.message.contains("is not a spawner")
        }));
    }

    #[test]
    fn zero_match_is_deduped_and_non_spawner_targets_do_not_qualify() {
        let mut registry = EntityRegistry::new();
        registry
            .try_spawn(Transform::default(), &[TAG.to_string()])
            .unwrap();
        let context = context();

        spawn_from_spawner_tag(&mut registry, TAG, &context);
        spawn_from_spawner_tag(&mut registry, TAG, &context);

        assert!(spawned(&registry).is_empty());
        assert_eq!(
            context.state().warned_zero_match_tags,
            [TAG.to_string()].into()
        );
    }

    #[test]
    fn authored_rotation_sets_facing_and_fan_axis_spawn_offset() {
        let mut registry = EntityRegistry::new();
        let transform = Transform {
            position: Vec3::new(10.0, 2.0, -3.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: Vec3::ONE,
        };
        add_spawner(&mut registry, TAG, 2, true, transform);
        let context = context();

        spawn_from_spawner_tag(&mut registry, TAG, &context);

        let enemies = spawned(&registry);
        assert_eq!(enemies.len(), 2);
        let first = registry.get_component::<Transform>(enemies[0]).unwrap();
        let second = registry.get_component::<Transform>(enemies[1]).unwrap();
        assert_eq!(first.rotation, transform.rotation);
        assert_eq!(second.rotation, transform.rotation);
        // The base sits at the AI capsule center (feet→center raise); the
        // horizontal `fan_axis` spacing is unchanged.
        let shift = cultist_feet_to_center_shift();
        assert!((first.position - (transform.position + shift)).length() < 1e-5);
        assert!(
            (second.position - (transform.position + shift + transform.rotation * Vec3::X * 0.8))
                .length()
                < 1e-5
        );
    }

    #[test]
    fn spawn_raises_feet_origin_to_ai_capsule_center() {
        // A spawner authors its origin at the enemy's feet; materialization must
        // raise the Transform to the capsule center so the shared
        // `attach_descriptor_components` mesh offset and hitbox rebase (both of
        // which assume a center-origin Transform) land a spawner-spawned enemy
        // identically to a map-placed one. Without the raise the enemy sinks
        // ~half a capsule into the floor. Asserting against the same offset
        // helper the production path uses keeps this honest if params change.
        let mut registry = EntityRegistry::new();
        let origin = Vec3::new(5.0, 1.0, -2.0);
        add_spawner(
            &mut registry,
            TAG,
            1,
            true,
            Transform {
                position: origin,
                ..Transform::default()
            },
        );
        let context = context();

        spawn_from_spawner_tag(&mut registry, TAG, &context);

        let enemy = spawned(&registry).pop().expect("one spawned enemy");
        let position = registry.get_component::<Transform>(enemy).unwrap().position;
        let shift = cultist_feet_to_center_shift();
        assert!(
            shift.length() > 1e-5,
            "an `ai` archetype must raise off its feet — a zero shift would make this test vacuous"
        );
        assert!(
            (position - (origin + shift)).length() < 1e-5,
            "the spawned Transform sits at the capsule center, not the raw feet origin"
        );
        assert!(
            (position - origin).length() > 1e-5,
            "the raw spawner origin would sink the enemy ~half a capsule into the floor"
        );
    }

    #[test]
    fn unresolved_and_zero_count_spawners_are_inert() {
        let mut registry = EntityRegistry::new();
        add_spawner(&mut registry, "unresolved", 2, false, Transform::default());
        add_spawner(&mut registry, "zero", 0, true, Transform::default());
        let context = context();

        spawn_from_spawner_tag(&mut registry, "unresolved", &context);
        spawn_from_spawner_tag(&mut registry, "zero", &context);

        assert!(spawned(&registry).is_empty());
    }

    #[test]
    fn capacity_exhaustion_spawns_what_fits_without_panicking() {
        let mut registry = EntityRegistry::new();
        add_spawner(&mut registry, TAG, 3, true, Transform::default());
        registry.set_test_capacity_limit(2);
        let context = context();

        spawn_from_spawner_tag(&mut registry, TAG, &context);

        assert_eq!(spawned(&registry).len(), 1);
        assert!(context.state().warned_capacity_exhaustion);
    }

    #[test]
    fn app_drain_registration_uses_the_same_spawner_executor() {
        let mut registry = EntityRegistry::new();
        let spawner = add_spawner(&mut registry, TAG, 1, true, Transform::default());
        let context = context();
        let mut reactions = ReactionPrimitiveRegistry::new();
        register_spawner_reaction_primitives(&mut reactions, context);

        assert!(
            reactions
                .dispatch_tagged(
                    "spawnFromSpawner",
                    &mut registry,
                    TAG,
                    &[spawner],
                    &serde_json::json!({})
                )
                .unwrap()
        );
        assert_eq!(spawned(&registry).len(), 1);
    }

    #[test]
    fn app_drain_zero_or_non_spawner_matches_warn_once_by_authored_tag() {
        let mut registry = EntityRegistry::new();
        let non_spawner = registry
            .try_spawn(Transform::default(), &[TAG.to_string()])
            .unwrap();
        let context = context();
        let mut reactions = ReactionPrimitiveRegistry::new();
        register_spawner_reaction_primitives(&mut reactions, context.clone());
        let no_targets = [];
        let non_spawner_targets = [non_spawner];

        for targets in [&no_targets[..], &non_spawner_targets[..]] {
            assert!(
                reactions
                    .dispatch_tagged(
                        "spawnFromSpawner",
                        &mut registry,
                        TAG,
                        targets,
                        &serde_json::json!({}),
                    )
                    .unwrap()
            );
        }

        assert!(spawned(&registry).is_empty());
        assert_eq!(
            context.state().warned_zero_match_tags,
            [TAG.to_string()].into()
        );
    }

    #[test]
    fn client_authority_gate_keeps_spawners_without_materializing_enemies() {
        let mut registry = EntityRegistry::new();
        add_spawner(&mut registry, TAG, 1, true, Transform::default());
        let context = context();
        context.set_runtime_spawn_authority(false);

        spawn_from_spawner_tag(&mut registry, TAG, &context);

        assert!(spawned(&registry).is_empty());
    }

    #[test]
    fn descriptor_lights_follow_each_offset_runtime_spawn() {
        let mut descriptor = behavior_enemy_descriptor("cultist");
        descriptor.light = Some(LightDescriptor {
            color: [1.0, 0.5, 0.25],
            intensity: 3.0,
            range: 12.0,
            is_dynamic: true,
        });
        let context = context_with_descriptor(descriptor);
        let mut registry = EntityRegistry::new();
        let transform = Transform {
            position: Vec3::new(4.0, 2.0, -1.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: Vec3::ONE,
        };
        add_spawner(&mut registry, TAG, 2, true, transform);

        spawn_from_spawner_tag(&mut registry, TAG, &context);

        let lights: Vec<_> = registry
            .iter_with_kind(ComponentKind::Light)
            .filter_map(|(id, _)| registry.get_component::<LightComponent>(id).ok())
            .collect();
        assert_eq!(lights.len(), 2);
        // A descriptor light stamps from the synthetic `MapEntity.origin`, which
        // mirrors map placement: the FEET position (no capsule-center raise), so
        // a spawner-spawned light lands identically to a map-placed one of the
        // same archetype. The capsule shift raises only the Transform, not the
        // light. The horizontal `fan_axis` spacing is preserved.
        let fan_axis = transform.rotation * Vec3::X;
        assert!((Vec3::from_array(lights[0].origin) - transform.position).length() < 1e-5);
        assert!(
            (Vec3::from_array(lights[1].origin) - (transform.position + fan_axis * 0.8)).length()
                < 1e-5
        );
    }
}

#[cfg(test)]
#[path = "spawner/refresh_tests.rs"]
mod refresh_tests;
