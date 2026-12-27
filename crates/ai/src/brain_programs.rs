// Evaluator-owned, bind-time-flattened behavior-statechart programs.
//
// The retained descriptor is recursive; this side table is not. Every
// envelope receives one stable vector index during `sync`, so the tick walks
// only existing slices and fixed brain-path entries.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use postretro_entities::components::brain::ResolvedDraws;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, EntityTypeDescriptor,
};
use postretro_foundation::attack_budget::AttackBudgetVocabulary;
use postretro_foundation::{
    AwarenessDescriptor, BakedIr, BehaviorActivityDescriptor, BehaviorGraphDescriptor,
    BehaviorGraphEnvelope, BehaviorLayerDescriptor, BehaviorSelectorEntry, BoundProgram,
    CURRENT_IR_VERSION, GuardedRow, IrType, bind,
};
use postretro_physics::movement::body_spacing::{BodySize, min_body_distance};

use super::attack_turns::{
    ATTACK_DRAW_WARNING, live_behavior, live_descriptor, resolve_graph_draws,
};
use super::brain_scope::BrainScope;
use super::candidate_scope::CandidateScope;

mod attack_rows;
pub(crate) mod equipment;
mod projectile_attacks;
mod strike_attacks;
pub(crate) use attack_rows::RowLead;
use attack_rows::row_leads;
pub(crate) use projectile_attacks::ResolvedProjectileAttack;
use projectile_attacks::resolve_projectile_attacks;
use strike_attacks::resolve_strike_attacks;
pub(crate) use strike_attacks::{ResolvedStrikeAttack, StrikeAttacks, StrikeWeapon};

/// Guards for one descriptor envelope. `wildcard` and every activity's `rows`
/// remain in their authored declaration order. `None` is a disabled edge. Each
/// list's `leads` say, row for row, what a flinch holds.
pub(crate) struct BoundEnvelope {
    pub(crate) wildcard: Vec<Option<BoundProgram<BrainScope>>>,
    pub(crate) wildcard_leads: Vec<RowLead>,
    pub(crate) activities: Vec<BoundActivity>,
}

pub(crate) struct BoundActivity {
    pub(crate) rows: Vec<Option<BoundProgram<BrainScope>>>,
    pub(crate) leads: Vec<RowLead>,
    /// Parallel to the descriptor activity's `layers` BTreeMap. Selector guards
    /// bind here for the AI-owned `move`/`offense` names; other selectors keep
    /// `None` slots for alignment. A nested graph stores its flattened
    /// child-envelope index.
    pub(crate) layers: Vec<BoundLayer>,
}

pub(crate) enum BoundLayer {
    Selector(Vec<Option<BoundProgram<BrainScope>>>),
    Graph(usize),
}

pub(crate) struct BrainEntityPrograms {
    graph: Arc<BehaviorGraphDescriptor>,
    equipment: equipment::EquipmentSnapshot,
    descriptor_generation: u64,
    envelopes: Vec<BoundEnvelope>,
    candidate_filter: Option<BoundProgram<CandidateScope>>,
    resolved_projectile_attacks: HashMap<String, ResolvedProjectileAttack>,
    strike_attacks: StrikeAttacks,
    /// Each attack's resolved draws, in the graph's attack-name order.
    attack_draws: Vec<ResolvedDraws>,
    /// The entity's clip-timed attacks were checked against its bound clips.
    clips_checked: bool,
    /// Its tactical line in metres, from the live descriptor.
    tactical_range_m: f32,
    /// Its awareness rates, from the live descriptor.
    awareness: AwarenessDescriptor,
}

impl BrainEntityPrograms {
    pub(crate) fn installation(&self) -> (&Arc<BehaviorGraphDescriptor>, u64) {
        (&self.graph, self.descriptor_generation)
    }

    pub(crate) fn envelope(&self, index: usize) -> Option<&BoundEnvelope> {
        self.envelopes.get(index)
    }

    pub(crate) fn candidate_filter(&self) -> Option<&BoundProgram<CandidateScope>> {
        self.candidate_filter.as_ref()
    }

    /// Lookup is by the graph's authored attack name, so the fire evaluator
    /// never repeats cross-descriptor resolution in its per-tick path.
    pub(crate) fn resolved_projectile_attack(
        &self,
        attack_name: &str,
    ) -> Option<&ResolvedProjectileAttack> {
        self.resolved_projectile_attacks.get(attack_name)
    }

    /// The tactical line in metres: the live archetype's `tacticalRange`
    /// raised to its largest attack standoff plus the margin.
    pub(crate) fn tactical_range_m(&self) -> f32 {
        self.tactical_range_m
    }

    /// The live archetype's awareness rates: a reload keeps every meter's
    /// value and applies its rates from the next check.
    pub(crate) fn awareness(&self) -> AwarenessDescriptor {
        self.awareness
    }

    /// What the attack at `attack` (its index in the graph's attacks) draws.
    pub(crate) fn attack_draws(&self, attack: u16) -> Option<ResolvedDraws> {
        self.attack_draws.get(attack as usize).copied()
    }
}

/// The evaluator's programs and reusable live binding scopes.
pub(crate) struct BrainPrograms {
    /// The committed attack-token vocabulary every entry's draws resolved
    /// against. A new commit re-resolves them without reseating any brain.
    attack_budgets: Arc<AttackBudgetVocabulary>,
    scope: BrainScope,
    candidate_scope: CandidateScope,
    entries: HashMap<EntityId, BrainEntityPrograms>,
    /// Graph replacement always restarts at the new root initial descent. An
    /// old numeric state would smuggle forbidden flat history into statecharts.
    pending_reseats: HashSet<EntityId>,
    live: HashSet<EntityId>,
}

impl BrainPrograms {
    pub(crate) fn new() -> Self {
        Self {
            attack_budgets: AttackBudgetVocabulary::shared_default(),
            scope: BrainScope::for_validation(),
            candidate_scope: CandidateScope::for_validation(),
            entries: HashMap::new(),
            pending_reseats: HashSet::new(),
            live: HashSet::new(),
        }
    }

    pub(crate) fn scope_mut(&mut self) -> &mut BrainScope {
        &mut self.scope
    }

    pub(crate) fn get(&self, entity: EntityId) -> Option<&BrainEntityPrograms> {
        self.entries.get(&entity)
    }

    /// Borrow the immutable bound table and the reusable mutable scope at once
    /// without cloning either. Every path evaluator uses this seam so selector
    /// and transition evaluation share the same refreshed facts.
    pub(crate) fn with_entry_scope<R>(
        &mut self,
        entity: EntityId,
        evaluate: impl FnOnce(&BrainEntityPrograms, &mut BrainScope) -> R,
    ) -> Option<R> {
        let (entries, scope) = (&self.entries, &mut self.scope);
        entries.get(&entity).map(|entry| {
            scope.seed_equipment(entry.equipment());
            evaluate(entry, scope)
        })
    }

    /// Override what one attack draws, standing in for authored `draws`.
    #[cfg(test)]
    pub(crate) fn set_attack_draws_for_test(
        &mut self,
        entity: EntityId,
        attack: u16,
        draws: ResolvedDraws,
    ) {
        let entry = self.entries.get_mut(&entity).expect("the entity is bound");
        entry.attack_draws[attack as usize] = draws;
    }

    pub(crate) fn take_reseat(&mut self, entity: EntityId) -> bool {
        self.pending_reseats.remove(&entity)
    }

    pub(crate) fn candidate_filter_context(
        &mut self,
        entity: EntityId,
    ) -> (Option<&BoundProgram<CandidateScope>>, &mut CandidateScope) {
        let (entries, candidate_scope) = (&self.entries, &mut self.candidate_scope);
        let filter = entries
            .get(&entity)
            .and_then(BrainEntityPrograms::candidate_filter);
        (filter, candidate_scope)
    }

    /// Check each newly bound entity's clip-timed attacks once its clips bind
    /// (its model is loaded), warning for a clip that cannot time one, for an
    /// explicit wield event its clip cannot time, and for a repeating release
    /// that cannot strike once per pass at a tick of `tick_dt` seconds. An entity whose model has not loaded yet is checked
    /// on a later tick.
    pub(crate) fn warn_unclipped_moments(
        &mut self,
        registry: &EntityRegistry,
        clips: &crate::scripting_systems::hit_zones::HitZoneStore,
        tick_dt: f32,
        warned: &mut HashSet<String>,
    ) {
        for (&entity, entry) in &mut self.entries {
            if entry.clips_checked || !crate::clip_clock::clips_bound(registry, clips, entity) {
                continue;
            }
            entry.clips_checked = true;
            crate::clip_clock::warn_unclipped_moments(
                &entry.graph,
                registry,
                clips,
                entity,
                tick_dt,
                warned,
            );
        }
    }

    /// Bind changed graphs, refresh descriptor-derived attacks, and release
    /// dead entries. All growth happens here, outside the hot evaluator and
    /// its zero-allocation probe window.
    ///
    /// A reload reseats no live brain, so its `graph` keeps the spawn-time
    /// attacks. Draws therefore resolve from the live descriptor the entity
    /// was materialized from, on a new descriptor generation or vocabulary.
    pub(crate) fn sync(
        &mut self,
        registry: &EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
        descriptor_generation: u64,
        warned: &mut HashSet<String>,
    ) {
        let committed = registry.attack_budgets();
        let budgets_changed = !Arc::ptr_eq(&self.attack_budgets, committed);
        if budgets_changed {
            self.attack_budgets = Arc::clone(committed);
            // A reload that drops a token warns again for every attack still
            // drawing it, though an earlier vocabulary already warned.
            warned.retain(|key| !key.starts_with(ATTACK_DRAW_WARNING));
        }
        self.live.clear();
        for (entity, value) in registry.iter_with_kind(ComponentKind::Brain) {
            let ComponentValue::Brain(brain) = value else {
                continue;
            };
            self.live.insert(entity);
            let graph_unchanged = self
                .entries
                .get(&entity)
                .is_some_and(|entry| Arc::ptr_eq(&entry.graph, &brain.graph));
            if !graph_unchanged {
                if self.entries.contains_key(&entity) {
                    self.pending_reseats.insert(entity);
                }
                self.entries.insert(
                    entity,
                    bind_graph(
                        &self.scope,
                        &self.candidate_scope,
                        Arc::clone(&brain.graph),
                        live_behavior(registry, entity, descriptors),
                        descriptors,
                        descriptor_generation,
                        &self.attack_budgets,
                        warned,
                    ),
                );
                if let Some(entry) = self.entries.get_mut(&entity) {
                    entry.configure_equipment(registry, entity, descriptors);
                    entry.strike_attacks = resolve_strike_attacks(
                        registry,
                        entity,
                        &brain.graph,
                        descriptors,
                        descriptor_generation,
                        warned,
                    );
                    warn_unreachable_contact_attacks(
                        registry,
                        entity,
                        &brain.graph,
                        descriptors,
                        descriptor_generation,
                        warned,
                    );
                    entry.tactical_range_m = tactical_range_m(
                        registry,
                        entity,
                        &brain.graph,
                        descriptors,
                        descriptor_generation,
                        warned,
                    );
                    entry.awareness = live_behavior(registry, entity, descriptors)
                        .unwrap_or(&brain.graph)
                        .awareness();
                }
                continue;
            }
            let Some(entry) = self.entries.get_mut(&entity) else {
                continue;
            };
            let generation_changed = entry.descriptor_generation != descriptor_generation;
            if generation_changed {
                entry.configure_equipment(registry, entity, descriptors);
                entry.strike_attacks = resolve_strike_attacks(
                    registry,
                    entity,
                    &brain.graph,
                    descriptors,
                    descriptor_generation,
                    warned,
                );
                warn_unreachable_contact_attacks(
                    registry,
                    entity,
                    &brain.graph,
                    descriptors,
                    descriptor_generation,
                    warned,
                );
                entry.tactical_range_m = tactical_range_m(
                    registry,
                    entity,
                    &brain.graph,
                    descriptors,
                    descriptor_generation,
                    warned,
                );
                entry.awareness = live_behavior(registry, entity, descriptors)
                    .unwrap_or(&brain.graph)
                    .awareness();
                entry.resolved_projectile_attacks = resolve_projectile_attacks(
                    &brain.graph,
                    live_behavior(registry, entity, descriptors),
                    descriptors,
                    warned,
                );
                entry.descriptor_generation = descriptor_generation;
            }
            if generation_changed || budgets_changed {
                entry.attack_draws = resolve_graph_draws(
                    &brain.graph,
                    live_behavior(registry, entity, descriptors),
                    &self.attack_budgets,
                    warned,
                );
            }
        }
        self.refresh_equipment_state(registry);
        self.entries.retain(|entity, _| self.live.contains(entity));
        self.pending_reseats
            .retain(|entity| self.live.contains(entity));
    }
}

#[allow(clippy::too_many_arguments)] // each derived table names its own source.
pub(super) fn bind_graph(
    scope: &BrainScope,
    candidate_scope: &CandidateScope,
    graph: Arc<BehaviorGraphDescriptor>,
    live: Option<&BehaviorGraphDescriptor>,
    descriptors: &[EntityTypeDescriptor],
    descriptor_generation: u64,
    attack_budgets: &AttackBudgetVocabulary,
    warned: &mut HashSet<String>,
) -> BrainEntityPrograms {
    let mut envelopes = Vec::new();
    bind_envelope(
        scope,
        &graph,
        &graph.envelope,
        &mut Vec::new(),
        &mut envelopes,
        warned,
    );
    let candidate_filter = graph
        .candidate_filter
        .as_ref()
        .and_then(|filter| bind_candidate_filter(scope, candidate_scope, filter, warned));
    let resolved_projectile_attacks = resolve_projectile_attacks(&graph, live, descriptors, warned);
    let attack_draws = resolve_graph_draws(&graph, live, attack_budgets, warned);
    let equipment = equipment::EquipmentSnapshot::bind(&graph, descriptors, None);
    BrainEntityPrograms {
        equipment,
        graph,
        descriptor_generation,
        envelopes,
        candidate_filter,
        resolved_projectile_attacks,
        strike_attacks: StrikeAttacks::default(),
        attack_draws,
        clips_checked: false,
        tactical_range_m: BehaviorGraphDescriptor::DEFAULT_TACTICAL_RANGE_M,
        awareness: AwarenessDescriptor::default(),
    }
}

/// Prefix of the warn-once keys for a tactical range raised to its floor:
/// one per archetype and descriptor generation, so load warns once and every
/// committed reload warns again.
pub(crate) const TACTICAL_RANGE_WARNING: &str = "tactical-range:";

/// The entity's tactical line, from the live descriptor it was materialized
/// from (else its spawn-time graph). A range raised to its attacks' floor
/// warns once per archetype and generation.
fn tactical_range_m(
    registry: &EntityRegistry,
    entity: postretro_entities::EntityId,
    graph: &BehaviorGraphDescriptor,
    descriptors: &[EntityTypeDescriptor],
    descriptor_generation: u64,
    warned: &mut HashSet<String>,
) -> f32 {
    let behavior = live_behavior(registry, entity, descriptors).unwrap_or(graph);
    let line = behavior.tactical_line();
    if line.raised() {
        let archetype = registry
            .get_component::<postretro_entities::provenance::DescriptorProvenance>(entity)
            .map_or("<unnamed>", |provenance| provenance.canonical_name.as_str());
        if warned.insert(format!(
            "{TACTICAL_RANGE_WARNING}{archetype}:{descriptor_generation}"
        )) {
            // Name the field only when the author wrote it.
            let range = match behavior.ai.tactical_range {
                Some(_) => format!("tacticalRange {} m", line.requested),
                None => format!("the default tactical range ({} m)", line.requested),
            };
            log::warn!(
                "[AI] `{archetype}`: {range} is inside its largest attack standoff plus {} m; \
                 using {} m",
                BehaviorGraphDescriptor::TACTICAL_RANGE_MARGIN_M,
                line.metres,
            );
        }
    }
    line.metres
}

/// Prefix of the warn-once keys for a contact attack body spacing keeps out of
/// reach: one per archetype, attack and descriptor generation.
const SPACING_REACH_WARNING: &str = "spacing-reach:";

/// Warns of each contact attack that cannot reach a player, because the
/// archetype's `movement.spacingRadius` holds them farther apart than its
/// `maxRange`.
fn warn_unreachable_contact_attacks(
    registry: &EntityRegistry,
    entity: postretro_entities::EntityId,
    graph: &BehaviorGraphDescriptor,
    descriptors: &[EntityTypeDescriptor],
    descriptor_generation: u64,
    warned: &mut HashSet<String>,
) {
    let descriptor = live_descriptor(registry, entity, descriptors);
    let Some(authored) = descriptor
        .and_then(|descriptor| descriptor.npc_movement.as_ref())
        .and_then(|movement| movement.shared.spacing_radius)
    else {
        return;
    };
    let behavior = descriptor
        .and_then(|descriptor| descriptor.behavior.as_ref())
        .unwrap_or(graph);
    let size = registry
        .get_component::<postretro_entities::components::agent::AgentComponent>(entity)
        .map_or(BodySize::npc(0.0), |agent| BodySize::npc(agent.radius))
        .reaching(Some(authored));
    // The least distance to a player of any size.
    let distance = min_body_distance(BodySize::player(0.0), size);
    for (name, attack) in &behavior.attacks {
        let Some(reach) = attack.max_range.filter(|reach| *reach <= distance) else {
            continue;
        };
        let archetype = registry
            .get_component::<postretro_entities::provenance::DescriptorProvenance>(entity)
            .map_or("<unnamed>", |provenance| provenance.canonical_name.as_str());
        if warned.insert(format!(
            "{SPACING_REACH_WARNING}{archetype}:{name}:{descriptor_generation}"
        )) {
            log::warn!(
                "[AI] `{archetype}`: attack `{name}` cannot reach a player; its maxRange {reach} m \
                 is within the {distance:.2} m that spacingRadius {authored} m keeps them away",
            );
        }
    }
}

/// Bind `envelope` and everything nested in it. `enclosing` is every activity
/// around it, root first.
fn bind_envelope<'g>(
    scope: &BrainScope,
    graph: &BehaviorGraphDescriptor,
    envelope: &'g BehaviorGraphEnvelope,
    enclosing: &mut Vec<&'g BehaviorActivityDescriptor>,
    envelopes: &mut Vec<BoundEnvelope>,
    warned: &mut HashSet<String>,
) -> usize {
    let index = envelopes.len();
    let wildcard = envelope
        .transitions
        .get("*")
        .map(Vec::as_slice)
        .unwrap_or_default();
    envelopes.push(BoundEnvelope {
        wildcard: bind_rows(scope, wildcard, warned),
        wildcard_leads: row_leads(graph, enclosing, envelope, wildcard),
        activities: Vec::new(),
    });

    let mut activities = Vec::with_capacity(envelope.activities.len());
    for (name, activity) in &envelope.activities {
        let local = envelope
            .transitions
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let rows = bind_rows(scope, local, warned);
        let leads = row_leads(graph, enclosing, envelope, local);
        let mut layers = Vec::with_capacity(activity.layers.len());
        for (layer_name, layer) in &activity.layers {
            match layer {
                BehaviorLayerDescriptor::Selector(entries) => {
                    let programs = if matches!(layer_name.as_str(), "move" | "offense") {
                        entries
                            .iter()
                            .map(|entry| match entry {
                                BehaviorSelectorEntry::Row(row) => row
                                    .when
                                    .as_ref()
                                    .and_then(|when| bind_guard(scope, when, warned)),
                                BehaviorSelectorEntry::Motion(_) => None,
                            })
                            .collect()
                    } else {
                        let mut programs = Vec::with_capacity(entries.len());
                        programs.resize_with(entries.len(), || None);
                        programs
                    };
                    layers.push(BoundLayer::Selector(programs));
                }
                BehaviorLayerDescriptor::Graph(child) => {
                    enclosing.push(activity);
                    layers.push(BoundLayer::Graph(bind_envelope(
                        scope, graph, child, enclosing, envelopes, warned,
                    )));
                    enclosing.pop();
                }
            }
        }
        activities.push(BoundActivity {
            rows,
            leads,
            layers,
        });
    }
    envelopes[index].activities = activities;
    index
}

fn bind_rows(
    scope: &BrainScope,
    rows: &[GuardedRow],
    warned: &mut HashSet<String>,
) -> Vec<Option<BoundProgram<BrainScope>>> {
    rows.iter()
        .map(|row| bind_guard(scope, &row.when, warned))
        .collect()
}

fn bind_guard(
    scope: &BrainScope,
    node: &postretro_foundation::IrNode,
    warned: &mut HashSet<String>,
) -> Option<BoundProgram<BrainScope>> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: node.clone(),
    };
    match bind(&baked, scope) {
        Ok(program) if program.root_type == IrType::Bool => Some(program),
        Ok(program) => {
            let reason = format!("guard root is {:?}, not boolean", program.root_type);
            if warned.insert(format!("brain-guard:{reason}")) {
                log::warn!("[AI] behavior {reason}; the affected edge is disabled");
            }
            None
        }
        Err(error) => {
            let reason = error.to_string();
            if warned.insert(format!("brain-guard:{reason}")) {
                log::warn!(
                    "[AI] behavior guard could not be bound ({reason}); the affected edge is disabled"
                );
            }
            None
        }
    }
}

fn bind_candidate_filter(
    _brain_scope: &BrainScope,
    scope: &CandidateScope,
    filter: &postretro_foundation::IrNode,
    warned: &mut HashSet<String>,
) -> Option<BoundProgram<CandidateScope>> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: filter.clone(),
    };
    match bind(&baked, scope) {
        Ok(program) if program.root_type == IrType::Bool => Some(program),
        Ok(program) => {
            let reason = format!(
                "candidate filter root is {:?}, not boolean",
                program.root_type
            );
            if warned.insert(format!("candidate-filter:{reason}")) {
                log::warn!("[AI] behavior {reason}; candidate filtering is disabled");
            }
            None
        }
        Err(error) => {
            let reason = error.to_string();
            if warned.insert(format!("candidate-filter:{reason}")) {
                log::warn!("[AI] candidate filter could not be bound ({reason}); it is disabled");
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use postretro_foundation::ResolutionMode;
    use std::collections::BTreeMap;

    use log::Level;
    use postretro_entities::Transform;
    use postretro_entities::components::brain::BrainComponent;
    use postretro_foundation::{
        AttackParams, BehaviorActivityDescriptor, BehaviorGraphEnvelope, ProjectileBodyVisual,
        ProjectileDescriptor, ProjectileVisual, WeaponDescriptor,
    };
    use postretro_test_log_capture::LogCapture;

    use super::*;

    const FLOAT_EPSILON: f32 = 1e-6;

    fn assert_float_eq(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= FLOAT_EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    fn weapon_attack(weapon: &str) -> AttackParams {
        AttackParams {
            strike: None,
            sound: None,
            weapon: Some(weapon.to_string()),
            damage: None,
            max_range: None,
            cooldown_ms: None,
            engagement_radius: None,
            standoff_distance: None,
            queue_range: None,
            damage_type: None,
            draws: None,
            mode: None,
        }
    }

    fn graph_with_attacks(attacks: BTreeMap<String, AttackParams>) -> BehaviorGraphDescriptor {
        BehaviorGraphDescriptor {
            ai: Default::default(),
            envelope: BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: "idle".to_string(),
                activities: BTreeMap::from([(
                    "idle".to_string(),
                    BehaviorActivityDescriptor {
                        pose: None,
                        flinch_to: None,
                        staggered: false,
                        passes: None,
                        sound: None,
                        animation: None,
                        motion: None,
                        action: None,
                        on_enter: None,
                        facing: None,
                        reposition: None,
                        attack_turn: None,
                        speed: None,
                        layers: BTreeMap::new(),
                    },
                )]),
                transitions: BTreeMap::new(),
            },
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks,
            engagement_radius: None,
            move_speed: 0.0,
        }
    }

    fn projectile_descriptor() -> ProjectileDescriptor {
        ProjectileDescriptor {
            ghost: false,
            speed: 18.0,
            radius: 0.15,
            lifetime_ms: 1_500.0,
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
        }
    }

    fn weapon_descriptor(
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
                projectile: Some(projectile_descriptor()),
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

    fn registry_with_brain(graph: &BehaviorGraphDescriptor) -> (EntityRegistry, EntityId) {
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Transform::default());
        registry
            .set_component(enemy, BrainComponent::from_graph(graph))
            .expect("fresh enemy is live");
        (registry, enemy)
    }

    /// The same, materialized from `descriptor` by its canonical name.
    fn registry_with_archetype(descriptor: &EntityTypeDescriptor) -> (EntityRegistry, EntityId) {
        let graph = descriptor.behavior.as_ref().expect("an NPC descriptor");
        let (mut registry, enemy) = registry_with_brain(graph);
        registry
            .set_component(
                enemy,
                postretro_entities::provenance::DescriptorProvenance {
                    canonical_name: descriptor.canonical_name.clone().expect("a named NPC"),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: postretro_entities::provenance::DescriptorSpawnPath::MapPlacement,
                },
            )
            .unwrap();
        (registry, enemy)
    }

    #[test]
    fn a_contact_attack_inside_the_spacing_distance_warns_once_per_generation() {
        use postretro_sim::scripting::builtins::data_archetype_test_fixtures::{
            behavior_enemy_descriptor, repeating_release_graph,
        };

        // One 2.5 m attack.
        let mut descriptor = behavior_enemy_descriptor("jabber");
        descriptor.behavior = Some(repeating_release_graph("jab"));
        let mut count = |radius: Option<f32>, generations: &[u64]| {
            let mut movement = postretro_foundation::NpcMovementDescriptor::default();
            movement.shared.spacing_radius = radius;
            descriptor.npc_movement = Some(movement);
            let registry = registry_with_archetype(&descriptor).0;
            let mut programs = BrainPrograms::new();
            let mut warned = HashSet::new();
            let capture = LogCapture::start();
            for &generation in generations {
                programs.sync(
                    &registry,
                    std::slice::from_ref(&descriptor),
                    generation,
                    &mut warned,
                );
            }
            capture
                .records()
                .iter()
                .filter(|record| {
                    record.level == Level::Warn
                        && record
                            .message
                            .contains("attack `combo` cannot reach a player")
                })
                .count()
        };
        assert_eq!(count(None, &[1]), 0);
        assert_eq!(count(Some(0.75), &[1]), 0);
        assert_eq!(count(Some(2.3), &[1, 1]), 1);
        assert_eq!(count(Some(2.3), &[1, 2]), 2);
    }

    // AC 36: the tactical line follows the live descriptor on each committed
    // reload, and a range raised to its floor warns once at load and once on
    // every reload that commits it.
    #[test]
    fn tactical_range_reload_moves_the_line_and_warns_per_committed_generation() {
        use postretro_sim::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;

        let mut descriptor = behavior_enemy_descriptor("tactician");
        let behavior = descriptor.behavior.as_mut().unwrap();
        behavior.ai.tactical_range = Some(0.5);
        let floor = behavior
            .tactical_line()
            .floor
            .expect("the fixture has attacks");
        let (registry, enemy) = registry_with_archetype(&descriptor);
        let mut programs = BrainPrograms::new();
        let mut warned = HashSet::new();
        let capture = LogCapture::start();
        let warning = "`tactician`: tacticalRange 0.5 m is inside its largest attack standoff";

        programs.sync(&registry, std::slice::from_ref(&descriptor), 1, &mut warned);
        programs.sync(&registry, std::slice::from_ref(&descriptor), 1, &mut warned);
        assert_float_eq(programs.get(enemy).unwrap().tactical_range_m(), floor);
        capture.assert_logged_once(Level::Warn, warning);

        // The same value committed again by a reload warns again.
        programs.sync(&registry, std::slice::from_ref(&descriptor), 2, &mut warned);
        assert_eq!(
            capture
                .records()
                .iter()
                .filter(|record| record.level == Level::Warn && record.message.contains(warning))
                .count(),
            2
        );

        // A reload that moves the line moves it for the live NPC.
        descriptor.behavior.as_mut().unwrap().ai.tactical_range = Some(floor + 40.0);
        programs.sync(&registry, std::slice::from_ref(&descriptor), 3, &mut warned);
        assert_float_eq(
            programs.get(enemy).unwrap().tactical_range_m(),
            floor + 40.0,
        );
    }

    // AC 36: an unauthored `tacticalRange` raised to its attacks' floor warns
    // about the default it fell back to, never naming a field the author did
    // not write.
    #[test]
    fn unauthored_tactical_range_raised_to_its_floor_warns_about_the_default() {
        use postretro_sim::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;

        let mut descriptor = behavior_enemy_descriptor("sniper");
        let behavior = descriptor.behavior.as_mut().unwrap();
        behavior.ai.tactical_range = None;
        for attack in behavior.attacks.values_mut() {
            attack.standoff_distance = Some(120.0);
        }
        let line = behavior.tactical_line();
        assert!(line.raised(), "a 120 m standoff raises the 100 m default");
        let (mut registry, enemy) = registry_with_brain(descriptor.behavior.as_ref().unwrap());
        registry
            .set_component(
                enemy,
                postretro_entities::provenance::DescriptorProvenance {
                    canonical_name: "sniper".to_string(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: postretro_entities::provenance::DescriptorSpawnPath::MapPlacement,
                },
            )
            .unwrap();
        let mut programs = BrainPrograms::new();
        let mut warned = HashSet::new();
        let capture = LogCapture::start();

        programs.sync(&registry, std::slice::from_ref(&descriptor), 1, &mut warned);
        assert_float_eq(programs.get(enemy).unwrap().tactical_range_m(), line.metres);
        capture.assert_logged_once(
            Level::Warn,
            "`sniper`: the default tactical range (100 m) is inside its largest attack standoff",
        );
        assert!(
            !capture
                .records()
                .iter()
                .any(|record| record.message.contains("tacticalRange")),
            "an unauthored field is never named"
        );
    }

    #[test]
    fn npc_attack_resolution_matches_instance_resolution() {
        let bolt = |speed: f32| {
            serde_json::json!({
                "speed": speed, "radius": 0.1, "lifetimeMs": 1000.0,
                "visual": {"body": {"kind": "sprite", "sprite": "fx/bolt.png", "size": 0.2}},
            })
        };
        let mut launcher = weapon_descriptor("enemy-launcher", 24.0, 13.0, 350.0);
        launcher.weapon.as_mut().unwrap().modes = serde_json::from_value(serde_json::json!([
            {"name": "plain"},
            {"name": "long", "rangeScale": 1.5,
             "primary": {"trigger": "press", "recoveryMs": 600.0, "steps": [{"kind": "shot"}]}},
            {"name": "swap", "projectile": bolt(40.0)},
        ]))
        .unwrap();
        // A hitscan weapon resolves for an attack only in its projectile mode.
        let mut rifle = weapon_descriptor("enemy-hitscan", 30.0, 9.0, 200.0);
        let weapon = rifle.weapon.as_mut().unwrap();
        weapon.resolution = ResolutionMode::Hitscan;
        weapon.projectile = None;
        weapon.modes = serde_json::from_value(serde_json::json!([
            {"name": "semi"},
            {"name": "bolt", "rangeScale": 0.5, "projectile": bolt(25.0)},
        ]))
        .unwrap();
        let attack = |weapon: &str, mode: Option<&str>| {
            let mut attack = weapon_attack(weapon);
            attack.mode = mode.map(str::to_string);
            attack
        };
        let attacks = [
            ("plain", "enemy-launcher", None, Some(0)),
            ("long", "enemy-launcher", Some("long"), Some(1)),
            ("swap", "enemy-launcher", Some("swap"), Some(2)),
            ("bolt", "enemy-hitscan", Some("bolt"), Some(1)),
            ("semi", "enemy-hitscan", None, None),
        ];
        let graph = graph_with_attacks(
            attacks
                .iter()
                .map(|(name, weapon, mode, _)| (name.to_string(), attack(weapon, *mode)))
                .collect(),
        );
        let (registry, enemy) = registry_with_brain(&graph);
        let descriptors = [launcher, rifle];
        let mut programs = BrainPrograms::new();
        let mut warned = HashSet::new();
        programs.sync(&registry, &descriptors, 1, &mut warned);
        let entry = programs.get(enemy).unwrap();
        for (name, weapon, _, mode) in attacks {
            let resolved = entry.resolved_projectile_attack(name);
            let Some(mode) = mode else {
                assert!(
                    resolved.is_none(),
                    "`{name}` fires hitscan, which an NPC cannot"
                );
                continue;
            };
            let resolved = resolved.unwrap_or_else(|| panic!("`{name}` resolves"));
            let descriptor = descriptors
                .iter()
                .find(|d| d.canonical_name.as_deref() == Some(weapon))
                .and_then(|d| d.weapon.as_ref())
                .unwrap();
            let instance = postretro_entities::components::weapon::WeaponComponent::from_descriptor(
                descriptor,
            );
            let stats = instance.effective_in(Some(mode));
            assert_eq!(resolved.mode(), Some(mode), "`{name}`");
            assert_float_eq(resolved.range(), stats.range);
            assert_float_eq(resolved.cooldown_ms(), stats.primary.recovery_ms);
            assert_float_eq(resolved.projectile().speed, stats.projectile.unwrap().speed);
        }
    }

    #[test]
    fn sync_resolves_projectile_weapon_attack_stats_once() {
        let graph = graph_with_attacks(BTreeMap::from([(
            "shoot".to_string(),
            weapon_attack("enemy-rifle"),
        )]));
        let (registry, enemy) = registry_with_brain(&graph);
        let descriptors = [weapon_descriptor("enemy-rifle", 24.0, 13.0, 350.0)];
        let mut programs = BrainPrograms::new();
        let mut warned = HashSet::new();

        programs.sync(&registry, &descriptors, 1, &mut warned);

        let resolved = programs
            .get(enemy)
            .and_then(|entry| entry.resolved_projectile_attack("shoot"))
            .expect("projectile weapon attack resolves during sync");
        assert_eq!(resolved.canonical_weapon_name(), "enemy-rifle");
        assert_float_eq(resolved.range(), 24.0);
        assert_float_eq(resolved.damage(), 13.0);
        assert_float_eq(resolved.cooldown_ms(), 350.0);
        assert_eq!(resolved.credit_source(), Some("enemy.rifle"));
        assert_float_eq(resolved.projectile().speed, 18.0);
        assert!(warned.is_empty());
    }

    #[test]
    fn sync_refreshes_projectile_tuning_and_visual_when_descriptor_generation_changes() {
        // Regression: weapon-only hot reload left a live brain's derived
        // projectile stats and visual on the prior descriptor snapshot.
        let graph = graph_with_attacks(BTreeMap::from([(
            "shoot".to_string(),
            weapon_attack("enemy-rifle"),
        )]));
        let (registry, enemy) = registry_with_brain(&graph);
        let first = weapon_descriptor("enemy-rifle", 8.0, 3.0, 500.0);
        let mut next = weapon_descriptor("enemy-rifle", 30.0, 19.0, 200.0);
        let next_weapon = next.weapon.as_mut().expect("test descriptor has weapon");
        next_weapon.credit_source = Some("enemy.rifle.reloaded".to_string());
        let next_projectile = next_weapon
            .projectile
            .as_mut()
            .expect("test weapon is projectile-resolved");
        next_projectile.speed = 42.0;
        let ProjectileBodyVisual::Sprite { size, tint, .. } = &mut next_projectile.visual.body
        else {
            panic!("test projectile has a sprite body");
        };
        *size = 0.5;
        *tint = [0.2, 0.4, 1.0];
        let mut programs = BrainPrograms::new();
        let mut warned = HashSet::new();

        programs.sync(&registry, &[first], 1, &mut warned);
        let bound_graph = Arc::clone(&programs.get(enemy).expect("brain is bound").graph);

        programs.sync(&registry, &[next], 2, &mut warned);

        assert!(
            Arc::ptr_eq(
                &programs.get(enemy).expect("live brain remains bound").graph,
                &bound_graph,
            ),
            "descriptor refresh keeps the existing bound graph lifecycle"
        );
        assert!(
            !programs.take_reseat(enemy),
            "descriptor-only refresh does not restart graph activity"
        );
        let entry = programs.get(enemy).expect("live brain remains bound");
        let resolved = entry
            .resolved_projectile_attack("shoot")
            .expect("replacement descriptor refreshes the derived attack");
        assert_float_eq(resolved.range(), 30.0);
        assert_float_eq(resolved.damage(), 19.0);
        assert_float_eq(resolved.cooldown_ms(), 200.0);
        assert_eq!(resolved.credit_source(), Some("enemy.rifle.reloaded"));
        assert_float_eq(resolved.projectile().speed, 42.0);
        let ProjectileBodyVisual::Sprite { size, tint, .. } = &resolved.projectile().visual.body
        else {
            panic!("resolved projectile keeps its sprite body");
        };
        assert_float_eq(*size, 0.5);
        for (actual, expected) in tint.iter().zip([0.2, 0.4, 1.0]) {
            assert_float_eq(*actual, expected);
        }
        assert!(warned.is_empty());
    }

    #[test]
    fn sync_disables_attacks_when_reloaded_weapons_become_nonprojectile_or_missing() {
        // Regression: invalidated weapon descriptors left live enemies firing
        // the last resolved projectile after a descriptor-only hot reload.
        let graph = graph_with_attacks(BTreeMap::from([
            ("missing".to_string(), weapon_attack("missing-rifle")),
            ("hitscan".to_string(), weapon_attack("hitscan-rifle")),
        ]));
        let (registry, enemy) = registry_with_brain(&graph);
        let initially_valid = [
            weapon_descriptor("missing-rifle", 24.0, 13.0, 350.0),
            weapon_descriptor("hitscan-rifle", 24.0, 13.0, 350.0),
        ];
        let mut hitscan = weapon_descriptor("hitscan-rifle", 24.0, 13.0, 350.0);
        let weapon = hitscan
            .weapon
            .as_mut()
            .expect("test descriptor carries a weapon");
        weapon.resolution = ResolutionMode::Hitscan;
        weapon.projectile = None;
        let mut programs = BrainPrograms::new();
        let mut warned = HashSet::new();
        let capture = LogCapture::start();

        programs.sync(&registry, &initially_valid, 1, &mut warned);
        assert!(
            programs
                .get(enemy)
                .is_some_and(|entry| entry.resolved_projectile_attacks.len() == 2)
        );
        programs.sync(&registry, &[hitscan.clone()], 2, &mut warned);
        programs.sync(&registry, &[hitscan], 3, &mut warned);

        let entry = programs.get(enemy).expect("brain remains bound");
        assert!(entry.resolved_projectile_attack("missing").is_none());
        assert!(entry.resolved_projectile_attack("hitscan").is_none());
        capture.assert_logged_once(
            Level::Warn,
            "attack `missing` references weapon `missing-rifle`",
        );
        capture.assert_logged_once(
            Level::Warn,
            "attack `hitscan` references weapon `hitscan-rifle`",
        );
    }

    #[test]
    fn sync_rebuilds_resolved_weapon_stats_when_brain_graph_changes() {
        let first_graph = graph_with_attacks(BTreeMap::from([(
            "shoot".to_string(),
            weapon_attack("weak-rifle"),
        )]));
        let second_graph = graph_with_attacks(BTreeMap::from([(
            "shoot".to_string(),
            weapon_attack("strong-rifle"),
        )]));
        let (mut registry, enemy) = registry_with_brain(&first_graph);
        let descriptors = [
            weapon_descriptor("weak-rifle", 8.0, 3.0, 500.0),
            weapon_descriptor("strong-rifle", 30.0, 19.0, 200.0),
        ];
        let mut programs = BrainPrograms::new();
        let mut warned = HashSet::new();

        programs.sync(&registry, &descriptors, 1, &mut warned);
        assert_float_eq(
            programs
                .get(enemy)
                .and_then(|entry| entry.resolved_projectile_attack("shoot"))
                .expect("first graph resolves its attack")
                .range(),
            8.0,
        );

        registry
            .set_component(enemy, BrainComponent::from_graph(&second_graph))
            .expect("enemy remains live");
        programs.sync(&registry, &descriptors, 1, &mut warned);

        let resolved = programs
            .get(enemy)
            .and_then(|entry| entry.resolved_projectile_attack("shoot"))
            .expect("replacement graph rebuilds its derived table");
        assert_eq!(resolved.canonical_weapon_name(), "strong-rifle");
        assert_float_eq(resolved.range(), 30.0);
        assert_float_eq(resolved.damage(), 19.0);
        assert_float_eq(resolved.cooldown_ms(), 200.0);
    }
}
