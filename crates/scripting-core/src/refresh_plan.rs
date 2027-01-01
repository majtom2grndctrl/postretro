// Hot-reload refresh planner for live descriptor-authored components.
// See: context/lib/boot_sequence.md §6 (Hot reload)

mod combat;
mod equipment;
mod movement;
#[cfg(test)]
mod movement_capsule_tests;
mod npc_movement;
mod presentation;
mod weapon_speed;

use combat::*;
use movement::*;
use presentation::*;

use std::collections::HashMap;

use crate::components::billboard_emitter::{BillboardEmitterComponent, is_rate_scale};
use crate::components::defense_layers::DefenseLayersComponent;
use crate::components::health::HealthComponent;
use crate::components::light::{FalloffKind, LightComponent, LightKind};
use crate::components::mesh::MeshComponent;
use crate::components::player_movement::{MovementState, PlayerMovementComponent};
use crate::components::touchable::TouchableComponent;
use crate::components::weapon::WeaponComponent;
use crate::data_descriptors::{EntityTypeDescriptor, LightDescriptor};
use crate::provenance::{
    DescriptorComponentKind, DescriptorMapOverride, DescriptorProvenance, parse_bool,
    parse_nonneg_f32, parse_vec3,
};
use crate::registry::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, RegistryError, Transform,
};
use postretro_foundation::SharedMovementParams;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq)]
pub struct DescriptorRefreshPlan {
    pub actions: Vec<DescriptorRefreshAction>,
    pub diagnostics: Vec<DescriptorRefreshDiagnostic>,
}

impl DescriptorRefreshPlan {
    fn new() -> Self {
        Self {
            actions: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn diagnostic(
        &mut self,
        entity: EntityId,
        descriptor: &str,
        component: Option<DescriptorComponentKind>,
        message: impl Into<String>,
    ) {
        self.diagnostics.push(DescriptorRefreshDiagnostic {
            entity,
            descriptor: descriptor.to_string(),
            component,
            message: message.into(),
        });
    }

    fn keep_old(
        &mut self,
        entity: EntityId,
        descriptor: &str,
        component: DescriptorComponentKind,
        reason: impl Into<String>,
    ) {
        let reason = reason.into();
        self.actions.push(DescriptorRefreshAction::KeepOld {
            entity,
            component,
            reason: reason.clone(),
        });
        self.diagnostic(entity, descriptor, Some(component), reason);
    }
}

// These actions are built and drained in small batches during descriptor
// hot-reload, not stored in bulk, so boxing `Replace` (which carries a full
// `ComponentValue`) to satisfy the size heuristic would add heap indirection
// for no real benefit.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum DescriptorRefreshAction {
    /// Reload-only equipment toggle/implicit attack-repoint exception. Original
    /// spawn provenance remains in the registry, without selected set identity.
    NpcEquipment {
        entity: EntityId,
        items: crate::registry::NpcEquipmentItems,
        declared: bool,
        archetype: String,
        warning: Option<String>,
    },
    /// A live NPC takes the reloaded `movement` block, or the defaults where
    /// the reload dropped it.
    NpcMovement {
        entity: EntityId,
        movement: SharedMovementParams,
    },
    Replace {
        entity: EntityId,
        component: ComponentValue,
    },
    Remove {
        entity: EntityId,
        kind: ComponentKind,
    },
    KeepOld {
        entity: EntityId,
        component: DescriptorComponentKind,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescriptorRefreshDiagnostic {
    pub entity: EntityId,
    pub descriptor: String,
    pub component: Option<DescriptorComponentKind>,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DescriptorRefreshApplySummary {
    pub applied_actions: usize,
    pub kept_old_actions: usize,
    pub dropped_missing_targets: usize,
    /// Movement components actually replaced or removed by this apply pass.
    /// App-side presentation uses this lifecycle signal to discard transient
    /// camera impulses that belonged to the component's pre-refresh state.
    pub changed_movement_entities: Vec<EntityId>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DescriptorRefreshApplyError {
    #[error("refresh action target {entity} no longer has component {kind:?}")]
    ComponentMissing {
        entity: EntityId,
        kind: ComponentKind,
    },
    #[error("unexpected registry error while applying descriptor refresh action: {0}")]
    Registry(RegistryError),
}

pub fn plan_descriptor_refresh(
    old_descriptors: &[EntityTypeDescriptor],
    new_descriptors: &[EntityTypeDescriptor],
    registry: &EntityRegistry,
) -> DescriptorRefreshPlan {
    let old_by_name = descriptor_map(old_descriptors);
    let new_by_name = descriptor_map(new_descriptors);
    let mut plan = DescriptorRefreshPlan::new();

    let provenance_rows: Vec<(EntityId, DescriptorProvenance)> = registry
        .iter_with_kind(ComponentKind::DescriptorProvenance)
        .filter_map(|(id, value)| match value {
            ComponentValue::DescriptorProvenance(p) => Some((id, p.clone())),
            _ => None,
        })
        .collect();

    for (entity, provenance) in provenance_rows {
        let name = provenance.canonical_name.as_str();
        let old_descriptor = old_by_name.get(name).copied();
        let new_descriptor = new_by_name.get(name).copied();

        if old_descriptor.is_none() {
            plan.diagnostic(
                entity,
                name,
                None,
                "source descriptor was absent from the previous snapshot",
            );
        }

        match new_descriptor {
            Some(new_descriptor) => {
                let Some(old_descriptor) = old_descriptor else {
                    // No prior descriptor snapshot to diff against, so we cannot
                    // tell which live components this provenance row actually
                    // owned. Applying the new descriptor blind could overwrite
                    // components that were never descriptor-owned; skip the
                    // refresh and leave the live entity untouched.
                    continue;
                };
                equipment::plan_equipment(
                    entity,
                    new_descriptor,
                    new_descriptors,
                    registry,
                    &mut plan,
                );
                npc_movement::plan_npc_movement(entity, new_descriptor, registry, &mut plan);
                weapon_speed::plan_weapon_speed(entity, Some(new_descriptor), registry, &mut plan);
                plan_existing_descriptor(
                    entity,
                    &provenance,
                    old_descriptor,
                    new_descriptor,
                    registry,
                    &mut plan,
                );
            }
            None => {
                weapon_speed::plan_weapon_speed(entity, None, registry, &mut plan);
                plan_removed_descriptor(entity, &provenance, registry, &mut plan);
            }
        }
    }

    plan
}

pub fn apply_descriptor_refresh_plan(
    plan: &DescriptorRefreshPlan,
    registry: &mut EntityRegistry,
) -> Result<DescriptorRefreshApplySummary, DescriptorRefreshApplyError> {
    preflight_descriptor_refresh_plan(plan, registry)?;

    let mut summary = DescriptorRefreshApplySummary::default();
    for action in &plan.actions {
        match action {
            DescriptorRefreshAction::NpcEquipment {
                entity,
                items,
                declared,
                archetype,
                warning,
            } => {
                if !registry.exists(*entity) {
                    log::warn!(
                        "[Scripting] dropping descriptor refresh action for missing entity {entity}",
                    );
                    summary.dropped_missing_targets += 1;
                    continue;
                }
                equipment::apply_equipment(
                    registry,
                    *entity,
                    items,
                    *declared,
                    archetype,
                    warning.as_deref(),
                );
                summary.applied_actions += 1;
            }
            DescriptorRefreshAction::NpcMovement { entity, movement } => {
                if !registry.exists(*entity) {
                    log::warn!(
                        "[Scripting] dropping descriptor refresh action for missing entity {entity}",
                    );
                    summary.dropped_missing_targets += 1;
                    continue;
                }
                npc_movement::apply_npc_movement(registry, *entity, movement)
                    .map_err(DescriptorRefreshApplyError::Registry)?;
                summary.applied_actions += 1;
            }
            DescriptorRefreshAction::KeepOld { .. } => {
                summary.kept_old_actions += 1;
            }
            DescriptorRefreshAction::Replace { entity, component } => {
                if !registry.exists(*entity) {
                    log::warn!(
                        "[Scripting] dropping descriptor refresh action for missing entity {entity}",
                    );
                    summary.dropped_missing_targets += 1;
                    continue;
                }
                let rise = registry
                    .get_component::<PlayerMovementComponent>(*entity)
                    .map_or(0.0, |live| feet_kept_rise(live, component));
                registry
                    .set_component_value(*entity, component.clone())
                    .map_err(DescriptorRefreshApplyError::Registry)?;
                if rise != 0.0
                    && let Ok(mut transform) = registry.get_component::<Transform>(*entity).copied()
                {
                    transform.position.y += rise;
                    registry
                        .set_component(*entity, transform)
                        .map_err(DescriptorRefreshApplyError::Registry)?;
                }
                if component.kind() == ComponentKind::PlayerMovement {
                    summary.changed_movement_entities.push(*entity);
                }
                summary.applied_actions += 1;
            }
            DescriptorRefreshAction::Remove { entity, kind } => {
                if !registry.exists(*entity) {
                    log::warn!(
                        "[Scripting] dropping descriptor refresh action for missing entity {entity}",
                    );
                    summary.dropped_missing_targets += 1;
                    continue;
                }
                registry
                    .remove_component_kind(*entity, *kind)
                    .map_err(|err| match err {
                        RegistryError::ComponentNotFound { .. } => {
                            DescriptorRefreshApplyError::ComponentMissing {
                                entity: *entity,
                                kind: *kind,
                            }
                        }
                        other => DescriptorRefreshApplyError::Registry(other),
                    })?;
                if *kind == ComponentKind::PlayerMovement {
                    summary.changed_movement_entities.push(*entity);
                }
                summary.applied_actions += 1;
            }
        }
    }

    Ok(summary)
}

fn preflight_descriptor_refresh_plan(
    plan: &DescriptorRefreshPlan,
    registry: &EntityRegistry,
) -> Result<(), DescriptorRefreshApplyError> {
    for action in &plan.actions {
        let DescriptorRefreshAction::Remove { entity, kind } = action else {
            continue;
        };
        if !registry.exists(*entity) {
            continue;
        }
        if !registry
            .has_component_kind(*entity, *kind)
            .map_err(DescriptorRefreshApplyError::Registry)?
        {
            return Err(DescriptorRefreshApplyError::ComponentMissing {
                entity: *entity,
                kind: *kind,
            });
        }
    }
    Ok(())
}

fn descriptor_map(descriptors: &[EntityTypeDescriptor]) -> HashMap<&str, &EntityTypeDescriptor> {
    descriptors
        .iter()
        .filter_map(|descriptor| {
            descriptor
                .canonical_name
                .as_deref()
                .map(|name| (name, descriptor))
        })
        .collect()
}

fn plan_existing_descriptor(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    old_descriptor: &EntityTypeDescriptor,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
    plan: &mut DescriptorRefreshPlan,
) {
    for component in DescriptorComponentKind::ALL {
        let new_declares = new_descriptor.declares(component);
        let live_exists = live_component_exists(registry, entity, component);

        if new_declares {
            if !provenance.owns(component) {
                plan.keep_old(
                    entity,
                    &provenance.canonical_name,
                    component,
                    "new descriptor declares component but provenance does not prove descriptor ownership",
                );
                continue;
            }
            if !live_exists {
                plan.keep_old(
                    entity,
                    &provenance.canonical_name,
                    component,
                    "new descriptor declares component but the live component is missing",
                );
                continue;
            }
            plan_component_replace(
                entity,
                provenance,
                old_descriptor,
                new_descriptor,
                registry,
                component,
                plan,
            );
        } else if provenance.owns(component) {
            if live_exists {
                log::debug!(
                    "[Scripting] descriptor refresh will remove {:?} from entity {} for `{}`: component no longer declared and provenance proves ownership",
                    component,
                    entity,
                    provenance.canonical_name,
                );
                plan.actions.push(DescriptorRefreshAction::Remove {
                    entity,
                    kind: component.component_kind(),
                });
                plan_defense_layers_removal(entity, component, registry, plan);
            }
        } else if live_exists {
            plan.diagnostic(
                entity,
                &provenance.canonical_name,
                Some(component),
                "new descriptor no longer declares component, but provenance does not prove ownership; preserving live component",
            );
        }
    }
}

fn plan_removed_descriptor(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    registry: &EntityRegistry,
    plan: &mut DescriptorRefreshPlan,
) {
    let mut removed_any = false;
    for component in DescriptorComponentKind::ALL {
        let live_exists = live_component_exists(registry, entity, component);
        if provenance.owns(component) {
            if live_exists {
                log::debug!(
                    "[Scripting] descriptor refresh will remove {:?} from entity {} for `{}`: source descriptor was removed",
                    component,
                    entity,
                    provenance.canonical_name,
                );
                plan.actions.push(DescriptorRefreshAction::Remove {
                    entity,
                    kind: component.component_kind(),
                });
                plan_defense_layers_removal(entity, component, registry, plan);
                removed_any = true;
            }
        } else if live_exists {
            plan.diagnostic(
                entity,
                &provenance.canonical_name,
                Some(component),
                "descriptor was removed, but provenance does not prove component ownership; preserving live component",
            );
        }
    }

    if !removed_any && provenance.owned_components.is_empty() {
        plan.diagnostic(
            entity,
            &provenance.canonical_name,
            None,
            "descriptor was removed, but provenance recorded no descriptor-owned components",
        );
    }
}

fn live_component_exists(
    registry: &EntityRegistry,
    entity: EntityId,
    component: DescriptorComponentKind,
) -> bool {
    match component {
        DescriptorComponentKind::Weapon => {
            registry.get_component::<WeaponComponent>(entity).is_ok()
        }
        DescriptorComponentKind::Movement => registry
            .get_component::<PlayerMovementComponent>(entity)
            .is_ok(),
        DescriptorComponentKind::Light => registry.get_component::<LightComponent>(entity).is_ok(),
        DescriptorComponentKind::Emitter => registry
            .get_component::<BillboardEmitterComponent>(entity)
            .is_ok(),
        DescriptorComponentKind::Mesh => registry.get_component::<MeshComponent>(entity).is_ok(),
        DescriptorComponentKind::Health => {
            registry.get_component::<HealthComponent>(entity).is_ok()
        }
        DescriptorComponentKind::Touchable => {
            registry.get_component::<TouchableComponent>(entity).is_ok()
        }
    }
}

fn plan_component_replace(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    old_descriptor: &EntityTypeDescriptor,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
    component: DescriptorComponentKind,
    plan: &mut DescriptorRefreshPlan,
) {
    let result = match component {
        DescriptorComponentKind::Weapon => plan_weapon_replace(entity, new_descriptor, registry),
        DescriptorComponentKind::Movement => {
            plan_movement_replace(entity, new_descriptor, registry)
        }
        DescriptorComponentKind::Light => {
            plan_light_replace(entity, provenance, new_descriptor, registry)
        }
        DescriptorComponentKind::Emitter => {
            plan_emitter_replace(entity, provenance, old_descriptor, new_descriptor, registry)
        }
        // Mesh component hot-reload refresh is declined: the per-entity animation
        // runtime carries live state (current state, entry stamps, in-flight
        // fades) that an in-place field copy would clobber. The planner keeps the
        // existing live component (no replace action). A dedicated mesh-refresh
        // path can land later if hot-reload of the animation surface is needed.
        DescriptorComponentKind::Mesh => Err("mesh component refresh is not supported".to_string()),
        DescriptorComponentKind::Health => plan_health_replace(entity, new_descriptor, registry),
        DescriptorComponentKind::Touchable => {
            plan_touchable_replace(entity, new_descriptor, registry)
        }
    };

    match result {
        Ok(refreshed) => {
            log::debug!(
                "[Scripting] descriptor refresh will replace {:?} on entity {} for `{}`: compatible refreshed descriptor",
                refreshed.kind(),
                entity,
                provenance.canonical_name,
            );
            plan.actions.push(DescriptorRefreshAction::Replace {
                entity,
                component: refreshed,
            });
            if component == DescriptorComponentKind::Health {
                plan_defense_layers_refresh(entity, provenance, new_descriptor, registry, plan);
            }
        }
        Err(reason) => plan.keep_old(entity, &provenance.canonical_name, component, reason),
    }
}

fn plan_touchable_replace(
    entity: EntityId,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
) -> Result<ComponentValue, String> {
    let descriptor = new_descriptor
        .touchable
        .as_ref()
        .ok_or_else(|| "new descriptor has no touchable component".to_string())?;
    let _ = registry
        .get_component::<TouchableComponent>(entity)
        .map_err(|err| format!("live touchable component unavailable: {err}"))?;
    Ok(ComponentValue::Touchable(
        TouchableComponent::from_descriptor(descriptor),
    ))
}

fn override_raw(
    entity: EntityId,
    registry: &EntityRegistry,
    field: DescriptorMapOverride,
) -> Result<String, String> {
    registry
        .get_map_kvp(entity, field.key())
        .map_err(|err| format!("map override `{}` unavailable: {err}", field.key()))?
        .ok_or_else(|| {
            format!(
                "map override `{}` was recorded but no longer exists",
                field.key()
            )
        })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use glam::Vec3;

    use super::*;
    use crate::components::player_movement::MovementState;
    use crate::components::wieldable_state::WieldableState;
    use crate::data_descriptors::{
        AirParams, CapsuleParams, DashParams, FallParams, GroundParams, PlayerMovementDescriptor,
        ResolutionMode, SlopeParams, SpeedParams, WeaponDescriptor,
    };
    use crate::provenance::{DescriptorMapOverride, DescriptorSpawnPath};
    use crate::registry::Transform;

    fn weapon_descriptor(name: &str, damage: f32) -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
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
                range: 100.0,
                primary: postretro_foundation::WeaponActivationDescriptor::single(
                    postretro_foundation::ActivationTrigger::Press,
                    250.0,
                ),
                secondary: None,
                resolution: ResolutionMode::Hitscan,
                projectile: None,
                splash: None,
                credit_source: None,
                viewmodel: None,
                placement: None,
                viewmodel_motion: None,
                quick_melee: Default::default(),
                clips: None,
                glow: None,
                impact: None,
                muzzle_offset: None,
                ammo: None,
                heat: None,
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

    fn light_descriptor(name: &str, is_dynamic: bool) -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
            inventory: None,
            light: Some(LightDescriptor {
                color: [0.1, 0.2, 0.3],
                intensity: 2.0,
                range: 8.0,
                is_dynamic,
            }),
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    fn emitter_component(particles: &str, rate_scale: f32) -> BillboardEmitterComponent {
        BillboardEmitterComponent {
            particles: particles.to_string(),
            rate_scale,
        }
    }

    fn emitter_descriptor(name: &str, particles: &str, rate_scale: f32) -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
            inventory: None,
            light: None,
            emitter: Some(emitter_component(particles, rate_scale)),
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    fn movement_descriptor(name: &str, jumps: u32) -> EntityTypeDescriptor {
        movement_descriptor_with_capsule(name, jumps, 0.35, 0.9, 1.1)
    }

    pub(super) fn movement_descriptor_with_capsule(
        name: &str,
        jumps: u32,
        radius: f32,
        half_height: f32,
        eye_height: f32,
    ) -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: Some(PlayerMovementDescriptor {
                sounds: None,
                shared: SlopeParams::footing_only(45.0).into(),
                capsule: CapsuleParams {
                    radius,
                    half_height,
                    eye_height,
                },
                ground: GroundParams {
                    speed: SpeedParams {
                        walk: 7.0,
                        run: 11.0,
                        crouch: 3.0,
                    },
                    accel: 12.0,
                    step_height: 0.35,
                    friction: GroundParams::DEFAULT_FRICTION,
                    stop_speed: GroundParams::DEFAULT_STOP_SPEED,
                },
                air: AirParams {
                    forward_steer: 0.3,
                    accel: 2.0,
                    max_control_speed: 4.0,
                    bunny_hop: true,
                    jumps,
                    jump_velocity: 5.0,
                    climb_jump_cap: 5.0,
                    jump_ceiling: 2.0,
                },
                fall: FallParams {
                    terminal_velocity: 50.0,
                },
                stuck_stop_enabled: true,
                stuck_stop_threshold: 0.001,
                dash: None,
                forgiveness: None,
                crouch: None,
                slide: None,
                swim: None,
                vault: None,
                view_feel: None,
            }),
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    /// A movement descriptor with dash enabled and a given air-dash budget.
    /// `jumps` seeds `air.jumps` so the live `air_jumps_remaining` clamp can be
    /// kept compatible across the refresh. Used to exercise the hot-reload
    /// dash-state reset.
    fn movement_descriptor_with_dash(
        name: &str,
        jumps: u32,
        air_dashes: u32,
    ) -> EntityTypeDescriptor {
        let mut descriptor = movement_descriptor(name, jumps);
        descriptor.movement.as_mut().unwrap().dash = Some(DashParams {
            boost_speed: 12.0.into(),
            momentum_retention: 0.5.into(),
            steer_control: 0.5.into(),
            dash_drag: 8.0.into(),
            cooldown_ms: 600.0.into(),
            air_dashes,
            preserve_vertical: false.into(),
        });
        descriptor
    }

    pub(super) fn provenance(
        name: &str,
        owned: &[DescriptorComponentKind],
    ) -> DescriptorProvenance {
        DescriptorProvenance {
            canonical_name: name.to_string(),
            owned_components: owned.iter().copied().collect(),
            map_overrides: BTreeSet::new(),
            spawn_path: DescriptorSpawnPath::MapPlacement,
        }
    }

    fn health_descriptor(name: &str, max: f32) -> EntityTypeDescriptor {
        use crate::data_descriptors::HealthDescriptor;
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: Some(HealthDescriptor {
                max,
                hitbox: None,
                zone_multipliers: std::collections::HashMap::new(),
                ..Default::default()
            }),
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    #[test]
    fn health_refresh_updates_max_and_clamps_current() {
        let old = vec![health_descriptor("dummy", 100.0)];
        let new = vec![health_descriptor("dummy", 40.0)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        let mut live = HealthComponent::from_descriptor(old[0].health.as_ref().unwrap());
        live.current = 90.0;
        registry.set_component(id, live).unwrap();
        registry
            .set_component(id, provenance("dummy", &[DescriptorComponentKind::Health]))
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::Health(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected health replacement");
        };
        assert_eq!(component.max, 40.0);
        assert_eq!(component.current, 40.0, "current clamps to the new max");
    }

    #[test]
    fn held_descriptor_lifecycle_refresh_preserves_ownership_and_retained_state() {
        use crate::components::inventory::Inventory;
        use crate::data_descriptors::{
            HealthDescriptor, MeshDescriptor, TouchMode, TouchableDescriptor,
        };

        for feed in ["ammo", "heat"] {
            let mut descriptor = weapon_descriptor("held", 10.0);
            if feed == "ammo" {
                descriptor.weapon.as_mut().unwrap().ammo = Some(
                    serde_json::from_value(serde_json::json!({
                        "resource": { "kind": "resource", "name": "rounds" },
                        "magazine": 10,
                        "reserve": 0
                    }))
                    .unwrap(),
                );
            } else {
                descriptor.weapon.as_mut().unwrap().heat = Some(
                    serde_json::from_value(serde_json::json!({
                        "perShot": 10,
                        "overheatAt": 100,
                        "coolPerSecond": 5
                    }))
                    .unwrap(),
                );
            }
            descriptor.health = Some(HealthDescriptor {
                max: 80.0,
                hitbox: None,
                zone_multipliers: Default::default(),
                ..Default::default()
            });
            descriptor.touchable = Some(TouchableDescriptor {
                mode: TouchMode::Auto,
                radius: 1.0,
                ..TouchableDescriptor::default()
            });
            descriptor.mesh = Some(MeshDescriptor {
                model: "held.gltf".into(),
                shadow_only: false,
                attachments: Default::default(),
                shadow_bias_scale: 1.0,
                animations: Default::default(),
                default_state: None,
                locomotion: None,
                mounts: None,
                glow: None,
            });
            let old = [descriptor];
            let mut new = old.clone();
            new[0].weapon.as_mut().unwrap().damage = 25.0;
            new[0].health.as_mut().unwrap().max = 60.0;
            new[0].touchable.as_mut().unwrap().radius = 2.0;
            new[0].mesh.as_mut().unwrap().model = "changed.gltf".into();
            let mut registry = EntityRegistry::new();
            let holder = registry.spawn(Transform::default());
            let item = registry.spawn(Transform::default());
            let mut weapon = WeaponComponent::from_descriptor(old[0].weapon.as_ref().unwrap());
            weapon.magazine = 3;
            weapon.cooldown_remaining_ms = 87.0;
            weapon.state = WieldableState::Reloading;
            weapon.state_remaining_ms = 123;
            weapon.state_total_ms = 300;
            if let Some(heat) = weapon.heat.as_mut() {
                heat.heat = 75.0;
                heat.idle_ms = 12.0;
                heat.overheated = true;
            }
            registry.set_component(item, weapon.clone()).unwrap();
            let mut health = HealthComponent::from_descriptor(old[0].health.as_ref().unwrap());
            health.current = 37.0;
            registry.set_component(item, health).unwrap();
            registry
                .set_component(
                    item,
                    provenance(
                        "held",
                        &[
                            DescriptorComponentKind::Weapon,
                            DescriptorComponentKind::Health,
                            DescriptorComponentKind::Mesh,
                            DescriptorComponentKind::Touchable,
                        ],
                    ),
                )
                .unwrap();
            // Pickup removed Mesh/Touchable but kept their descriptor provenance.
            // The holstered slot, rather than missing components, owns the item.
            let mut inventory = Inventory::default();
            inventory.wieldables[6] = Some(item);
            registry.set_component(holder, inventory.clone()).unwrap();

            let plan = plan_descriptor_refresh(&old, &new, &registry);
            let summary = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
            assert_eq!(summary.applied_actions, 2);
            assert_eq!(summary.kept_old_actions, 2);
            assert_eq!(registry.inventory_owner(item), Some((holder, 6)));
            assert_eq!(
                registry.get_component::<Inventory>(holder).unwrap(),
                &inventory
            );
            assert!(registry.get_component::<MeshComponent>(item).is_err());
            assert!(registry.get_component::<TouchableComponent>(item).is_err());
            let after = registry.get_component::<WeaponComponent>(item).unwrap();
            assert!((after.damage - 25.0).abs() < f32::EPSILON);
            assert_eq!(
                after.magazine,
                if weapon.heat.is_some() {
                    0
                } else {
                    weapon.magazine
                }
            );
            assert_eq!(after.heat, weapon.heat);
            assert!(
                (after.cooldown_remaining_ms - weapon.cooldown_remaining_ms).abs() < f32::EPSILON
            );
            assert_eq!(after.state, weapon.state);
            assert_eq!(after.state_remaining_ms, weapon.state_remaining_ms);
            assert_eq!(after.state_total_ms, weapon.state_total_ms);
            let health = registry.get_component::<HealthComponent>(item).unwrap();
            assert!((health.current - 37.0).abs() < f32::EPSILON);
            assert!((health.max - 60.0).abs() < f32::EPSILON);

            let mut without_health = new.clone();
            without_health[0].health = None;
            let plan = plan_descriptor_refresh(&new, &without_health, &registry);
            apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
            assert!(registry.get_component::<HealthComponent>(item).is_err());
            assert_eq!(registry.inventory_owner(item), Some((holder, 6)));
            let plan = plan_descriptor_refresh(&without_health, &new, &registry);
            apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
            assert!(
                registry.get_component::<HealthComponent>(item).is_err(),
                "refresh does not recreate a missing live component"
            );
            assert!(registry.get_component::<MeshComponent>(item).is_err());
            assert!(registry.get_component::<TouchableComponent>(item).is_err());
            assert_eq!(registry.inventory_owner(item), Some((holder, 6)));
            assert_eq!(
                registry.get_component::<Inventory>(holder).unwrap(),
                &inventory
            );
        }
    }

    #[test]
    fn weapon_refresh_preserves_runtime_state() {
        let mut old = vec![weapon_descriptor("pistol", 10.0)];
        old[0].weapon.as_mut().unwrap().pellet_count = 2;
        old[0].weapon.as_mut().unwrap().spread_degrees = 1.0;
        let mut new = vec![weapon_descriptor("pistol", 25.0)];
        new[0].weapon.as_mut().unwrap().pellet_count = 8;
        new[0].weapon.as_mut().unwrap().spread_degrees = 4.0;
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        let mut weapon = WeaponComponent::from_descriptor_with_canonical(
            old[0].weapon.as_ref().unwrap(),
            old[0].canonical_name.as_deref(),
        );
        weapon.cooldown_remaining_ms = 42.0;
        weapon.shoot_press_consumed = true;
        weapon.magazine = 3;
        weapon.state = WieldableState::Reloading;
        weapon.shells_fired = 7;
        registry.set_component(id, weapon).unwrap();
        registry
            .set_component(id, provenance("pistol", &[DescriptorComponentKind::Weapon]))
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        assert_eq!(plan.actions.len(), 1);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::Weapon(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected weapon replacement");
        };
        assert_eq!(component.damage, 25.0);
        assert_eq!(component.pellet_count, 8);
        assert_eq!(component.spread_degrees, 4.0);
        assert_eq!(component.cooldown_remaining_ms, 42.0);
        assert!(component.shoot_press_consumed);
        assert_eq!(component.magazine, 3);
        assert_eq!(component.state, WieldableState::Reloading);
        assert_eq!(component.shells_fired, 7);
        assert_eq!(component.credit_source, "pistol");
    }

    #[test]
    fn weapon_replacement_cancels_execution_preserving_debt_resources_and_prior_projectile() {
        use postretro_entities::components::projectile::ProjectileComponent;
        use postretro_foundation::{
            ActivationCursor, ActivationLane, ActivationPhase, ActivationToken,
        };

        for charging in [true, false] {
            for feed in ["none", "ammo", "heat"] {
                let mut old = vec![weapon_descriptor("ion", 10.0)];
                if feed == "ammo" {
                    old[0].weapon.as_mut().unwrap().ammo = Some(
                        serde_json::from_value(serde_json::json!({
                            "resource": { "kind": "resource", "name": "rounds" },
                            "magazine": 10,
                            "reserve": 0
                        }))
                        .unwrap(),
                    );
                } else if feed == "heat" {
                    old[0].weapon.as_mut().unwrap().heat = Some(
                        serde_json::from_value(serde_json::json!({
                            "perShot": 10,
                            "overheatAt": 100,
                            "coolPerSecond": 5
                        }))
                        .unwrap(),
                    );
                }
                let mut new = old.clone();
                let descriptor = new[0].weapon.as_mut().unwrap();
                descriptor.damage = 25.0;
                descriptor.primary = serde_json::from_value(serde_json::json!({
                    "trigger": "press", "recoveryMs": 600,
                    "steps": [{ "kind": "shot" }, { "kind": "wait", "durationMs": 100 }, { "kind": "shot" }],
                })).unwrap();
                let new_primary = descriptor.primary.clone();
                let mut registry = EntityRegistry::new();
                let pawn = registry.spawn(Transform::default());
                let id = registry.spawn(Transform::default());
                let mut weapon = WeaponComponent::from_descriptor_with_canonical(
                    old[0].weapon.as_ref().unwrap(),
                    Some("ion"),
                );
                weapon.magazine = 4;
                weapon.cooldown_remaining_ms = 87.0;
                if let Some(heat) = weapon.heat.as_mut() {
                    heat.heat = 100.0;
                    heat.overheated = true;
                    heat.idle_ms = 12.0;
                }
                let cursor = ActivationCursor {
                    token: ActivationToken {
                        start_tick: 12,
                        lane: ActivationLane::Primary,
                    },
                    pawn: pawn.to_raw(),
                    accepted_tick: 12,
                    last_real_tick: 13,
                    last_advanced_tick: Some(13),
                    phase: if charging {
                        ActivationPhase::Charging
                    } else {
                        ActivationPhase::Executing
                    },
                    step: 0,
                    ordinal: 0,
                    due_tick: 20,
                    charge: 0.5,
                    mode: None,
                    strike: None,
                };
                weapon.state = if charging {
                    WieldableState::Charging(cursor)
                } else {
                    WieldableState::Executing(cursor)
                };
                registry.set_component(id, weapon.clone()).unwrap();
                registry
                    .set_component(id, provenance("ion", &[DescriptorComponentKind::Weapon]))
                    .unwrap();
                let projectile = registry.spawn(Transform::default());
                let snapshot: ProjectileComponent = serde_json::from_value(serde_json::json!({
                    "direction": [0.0, 0.0, -1.0], "speed": 30.0, "radius": 0.2,
                    "remaining_range": 45.0, "remaining_lifetime": 2.0, "damage": 100.0,
                    "credit_source": "ion", "owner_pawn": pawn, "owner_weapon": id,
                    "spawned": false, "source_weapon": "ion",
                }))
                .unwrap();
                registry
                    .set_component(projectile, snapshot.clone())
                    .unwrap();

                let plan = plan_descriptor_refresh(&old, &new, &registry);

                assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
                assert_eq!(
                    registry.get_component::<WeaponComponent>(id).unwrap(),
                    &weapon,
                    "planning is read-only"
                );
                let summary = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
                assert_eq!(summary.applied_actions, 1);
                let refreshed = registry.get_component::<WeaponComponent>(id).unwrap();
                assert_eq!(refreshed.state, WieldableState::Idle);
                assert_eq!(refreshed.damage, 25.0);
                assert_eq!(refreshed.primary.as_ref(), &new_primary);
                assert_eq!(
                    refreshed.cooldown_remaining_ms,
                    weapon.cooldown_remaining_ms
                );
                assert_eq!(
                    refreshed.magazine,
                    if weapon.heat.is_some() {
                        0
                    } else {
                        weapon.magazine
                    }
                );
                assert_eq!(refreshed.heat, weapon.heat);
                assert_eq!(
                    refreshed
                        .activation_programs
                        .primary
                        .as_ref()
                        .unwrap()
                        .timing
                        .steps
                        .len(),
                    new_primary.steps.len(),
                    "the replacement installs the new bounded execution program"
                );
                assert_eq!(
                    registry
                        .get_component::<ProjectileComponent>(projectile)
                        .unwrap(),
                    &snapshot
                );
            }
        }
    }

    #[test]
    fn light_refresh_forces_descriptor_spawned_light_dynamic() {
        let old = vec![light_descriptor("lamp", true)];
        let new = vec![light_descriptor("lamp", false)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        let mut live = LightComponent {
            origin: [1.0, 2.0, 3.0],
            light_type: LightKind::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffKind::InverseSquared,
            falloff_range: 5.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            is_dynamic: true,
            animated_slot: None,
            follow_transform: false,
            carrier: None,
            animation: None,
            follow_glow: false,
        };
        live.is_dynamic = false;
        registry.set_component(id, live).unwrap();
        registry
            .set_component(id, provenance("lamp", &[DescriptorComponentKind::Light]))
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::Light(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected light replacement");
        };
        assert!(component.is_dynamic);
        assert_eq!(component.intensity, 2.0);
        assert_eq!(component.falloff_range, 8.0);
    }

    fn standing_pawn_transform() -> Transform {
        Transform {
            position: Vec3::new(0.0, 2.0, 0.0),
            ..Transform::default()
        }
    }

    #[test]
    fn movement_refresh_preserves_compatible_runtime_state() {
        let old = vec![movement_descriptor("player", 2)];
        let new = vec![movement_descriptor("player", 3)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.velocity = Vec3::new(1.0, 2.0, 3.0);
        live.set_grounded(true);
        live.air_jumps_remaining = 1;
        live.air_ticks = 7;
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::PlayerMovement(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected movement replacement");
        };
        assert_eq!(component.air.jumps, 3);
        assert_eq!(component.velocity, Vec3::new(1.0, 2.0, 3.0));
        assert!(component.is_grounded());
        // The air-jump budget reseeds from the new descriptor (was live=1), so an
        // authored jump-count change takes effect on save, not only after landing.
        assert_eq!(component.air_jumps_remaining, 3);
        assert_eq!(component.air_ticks, 7);
    }

    // Regression: a hot reload rebuilt the movement component with zero
    // assist progress, flickering a listen host's assist bars until the next
    // accumulator pass.
    #[test]
    fn movement_refresh_carries_live_assist_progress() {
        let old = vec![movement_descriptor("player", 2)];
        let new = vec![movement_descriptor("player", 3)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.assist_progress = 0.4;
        live.assist_received_progress = 0.7;
        // The accumulator keys on the entry count; a rebuilt 0 would read as a
        // fresh entry and restart progress.
        live.life_state_entry = 5;
        // A reload is no respawn: the life counter rides the rebuild.
        live.life_counter = 4;
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::PlayerMovement(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected movement replacement");
        };
        assert_eq!(component.assist_progress, 0.4);
        assert_eq!(component.assist_received_progress, 0.7);
        assert_eq!(component.life_state_entry, 5);
        assert_eq!(component.life_counter, 4);
    }

    #[test]
    fn knockback_movement_refresh_preserves_live_impulse_and_updates_response() {
        let old = vec![movement_descriptor("player", 1)];
        let mut new = old.clone();
        let response = &mut new[0].movement.as_mut().unwrap().shared.knockback;
        response.scale = 0.5;
        response.air_drag = 2.0;
        response.control = 0.25;
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.velocity = Vec3::new(3.0, 0.0, 0.0);
        let impulse = Vec3::new(12.0, 6.0, 0.0);
        assert!(live.add_knockback(impulse));
        let total_velocity = live.velocity;
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);
        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::PlayerMovement(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected movement replacement")
        };
        assert!((component.velocity - total_velocity).length() < 1.0e-6);
        assert!((component.knockback_velocity - impulse).length() < 1.0e-6);
        assert!((component.knockback.scale - 0.5).abs() < f32::EPSILON);
        assert!((component.knockback.air_drag - 2.0).abs() < f32::EPSILON);
        assert!((component.knockback.control - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn movement_refresh_raises_air_jumps_to_new_descriptor_max() {
        // Regression: authoring a higher `air.jumps` and saving must make the new
        // jump budget usable immediately on hot-reload — not only after the next
        // landing, and not requiring an engine reboot. The live
        // `air_jumps_remaining` reseeds from the new descriptor's max.
        let old = vec![movement_descriptor("player", 2)];
        let new = vec![movement_descriptor("player", 5)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.set_grounded(true);
        live.air_jumps_remaining = 2; // grounded, at the OLD max
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::PlayerMovement(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected movement replacement");
        };
        assert_eq!(component.air.jumps, 5, "new max cap applied");
        assert_eq!(
            component.air_jumps_remaining, 5,
            "live air-jump budget reseeds to the new max on reload"
        );
    }

    #[test]
    fn movement_refresh_resets_dash_state_to_normal() {
        // Hot-reload is a descriptor swap, not a mid-game resume: an in-flight
        // `Dash` (with a spent air-dash budget and an armed cooldown) must not
        // survive the refresh, since the dash ability state reseeds from the new
        // descriptor. The component would otherwise carry a `Dash` state with a
        // refilled budget and a cleared cooldown.
        let old = vec![movement_descriptor_with_dash("player", 2, 2)];
        let new = vec![movement_descriptor_with_dash("player", 3, 3)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.velocity = Vec3::new(1.0, 2.0, 3.0);
        live.set_grounded(true);
        live.air_jumps_remaining = 1;
        live.air_ticks = 7;
        live.air_dashes_remaining = 0;
        live.dash_cooldown_ms = 500.0;
        live.movement_state = MovementState::Dash {
            elapsed_ms: 40.0,
            boost: Vec3::new(9.0, 0.0, 0.0),
        };
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::PlayerMovement(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected movement replacement");
        };
        // All ability budgets reseed from the new descriptor; movement_state
        // drops back to Normal.
        assert_eq!(component.movement_state, MovementState::Normal);
        assert_eq!(component.dash_cooldown_ms, 0.0);
        assert_eq!(component.air_dashes_remaining, 3);
        assert_eq!(component.air_jumps_remaining, 3);
        // Physics-integration state is still preserved across the refresh.
        assert_eq!(component.velocity, Vec3::new(1.0, 2.0, 3.0));
        assert!(component.is_grounded());
        assert_eq!(component.air_ticks, 7);
    }

    fn swim_params() -> postretro_foundation::SwimParams {
        postretro_foundation::SwimParams {
            speed: 4.5,
            accel: 6.0,
            sink_speed: 0.8,
            enter_depth: 0.5,
            exit_depth: 0.35,
            fluid_jump_velocity: Some(6.5),
        }
    }

    /// Plan the movement refresh of one pawn whose live component is `live`,
    /// from `old` to `new`, and return the replacement component.
    fn refreshed_movement(
        old: &[EntityTypeDescriptor],
        new: &[EntityTypeDescriptor],
        live: PlayerMovementComponent,
    ) -> PlayerMovementComponent {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();
        let plan = plan_descriptor_refresh(old, new, &registry);
        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::PlayerMovement(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected movement replacement");
        };
        (**component).clone()
    }

    // Review panel 1: hot reload of a swimming pawn keeps `Swim`, its fluid, the
    // 3D drift layer and the re-entry latch, so the next movement tick takes no
    // swim edge and re-emits no `swim_started`.
    #[test]
    fn movement_refresh_keeps_a_swimmer_swimming_with_its_drift_and_latch() {
        let mut old = vec![movement_descriptor_with_dash("player", 2, 2)];
        old[0].movement.as_mut().unwrap().swim = Some(swim_params());
        let mut new = vec![movement_descriptor_with_dash("player", 3, 2)];
        new[0].movement.as_mut().unwrap().swim = Some(swim_params());
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.velocity = Vec3::new(0.5, 1.2, 0.0);
        live.push_velocity = Vec3::new(0.25, 2.0, 0.0);
        live.movement_state = MovementState::Swim { fluid: 3 };
        live.swim_reentry_latched = true;

        let component = refreshed_movement(&old, &new, live);
        assert_eq!(component.movement_state, MovementState::Swim { fluid: 3 });
        assert_eq!(component.push_velocity, Vec3::new(0.25, 2.0, 0.0));
        assert_eq!(component.velocity, Vec3::new(0.5, 1.2, 0.0));
        assert!(component.swim_reentry_latched);
        assert_eq!(component.dash.as_ref().unwrap().air_dashes, 2);
        assert_eq!(component.air.jumps, 3, "tuning still reseeds");
    }

    // Regression: a reload rebuilt a crouched pawn standing about its centre,
    // so a pawn crouched on a floor came back with its feet sunk into it; and a
    // crouched swimmer losing its swim block left as `Normal`, a state that
    // never resizes, holding the crouched capsule.
    #[test]
    fn movement_refresh_keeps_a_crouched_capsule_bounded_by_the_new_crouch() {
        let crouch = |half_height| postretro_foundation::CrouchParams {
            half_height,
            eye_height: 0.3,
            transition_rate: 8.0,
        };
        let mut old = vec![movement_descriptor_with_dash("player", 2, 2)];
        old[0].movement.as_mut().unwrap().crouch = Some(crouch(0.4));
        old[0].movement.as_mut().unwrap().swim = Some(swim_params());
        let mut new = old.clone();
        new[0].movement.as_mut().unwrap().air.jumps = 3;
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.capsule.half_height = 0.4;
        live.capsule.eye_height = 0.5;
        live.movement_state = MovementState::Sliding {
            elapsed_ms: 120.0,
            boost: Vec3::new(6.0, 0.0, 0.0),
            eye_current: 0.5,
        };

        let component = refreshed_movement(&old, &new, live.clone());
        assert_eq!(component.air.jumps, 3, "tuning still reseeds");
        assert_eq!(
            component.movement_state,
            MovementState::Crouching { eye_current: 0.5 }
        );
        assert_eq!(component.capsule.half_height, 0.4);
        assert_eq!(component.capsule.eye_height, 0.5);

        // A smaller new crouch bounds the carried capsule: a shrink about the
        // centre, which never overlaps.
        let mut smaller = new.clone();
        smaller[0].movement.as_mut().unwrap().crouch = Some(crouch(0.3));
        let component = refreshed_movement(&old, &smaller, live.clone());
        assert_eq!(component.capsule.half_height, 0.3);

        // A crouched swimmer keeps `Swim` while the new descriptor swims, and
        // leaves it into `Crouching` when it does not.
        live.movement_state = MovementState::Swim { fluid: 3 };
        let component = refreshed_movement(&old, &new, live.clone());
        assert_eq!(component.movement_state, MovementState::Swim { fluid: 3 });
        assert_eq!(component.capsule.half_height, 0.4);
        new[0].movement.as_mut().unwrap().swim = None;
        let component = refreshed_movement(&old, &new, live);
        assert_eq!(
            component.movement_state,
            MovementState::Crouching { eye_current: 0.5 }
        );
        assert_eq!(component.capsule.half_height, 0.4);
    }

    // A reload mid-vault ends it early, as death does: `Normal`, the path
    // velocity dropped with knockback kept, and a swim-entered vault's latch
    // cleared so a pawn still in deep water can swim again.
    #[test]
    fn movement_refresh_drops_a_vault_to_normal() {
        let old = vec![movement_descriptor_with_dash("player", 2, 2)];
        let new = vec![movement_descriptor_with_dash("player", 3, 2)];
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.movement_state = MovementState::Vault {
            elapsed_ms: 48.0,
            target: Vec3::new(5.4, 1.2, 0.0),
            start_offset: Vec3::new(-0.8, -0.7, 0.0),
            mover: None,
            entry_speed: 7.0,
        };
        let knockback = Vec3::new(0.0, 0.0, 3.0);
        live.knockback_velocity = knockback;
        live.velocity = Vec3::new(1.5, 9.0, 0.0) + knockback;
        live.swim_reentry_latched = true;
        live.vault_barred = true;
        let component = refreshed_movement(&old, &new, live);
        assert_eq!(component.movement_state, MovementState::Normal);
        assert_eq!(component.velocity, knockback, "only the knockback stays");
        assert!(!component.swim_reentry_latched);
        assert!(
            component.vault_barred,
            "the liveness bar survives the reload"
        );
    }

    // A reload that removes the swim block leaves swim as an exit does: `Normal`,
    // the vertical drift folded into total velocity, the latch cleared.
    #[test]
    fn movement_refresh_without_a_swim_block_drops_swim_to_normal_and_folds_vertical_drift() {
        let mut old = vec![movement_descriptor_with_dash("player", 2, 2)];
        old[0].movement.as_mut().unwrap().swim = Some(swim_params());
        let new = vec![movement_descriptor_with_dash("player", 3, 2)];
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.velocity = Vec3::new(0.5, -0.8, 0.0);
        live.push_velocity = Vec3::new(0.25, 1.5, 0.0);
        live.movement_state = MovementState::Swim { fluid: 0 };
        live.swim_reentry_latched = true;

        let component = refreshed_movement(&old, &new, live);
        assert_eq!(component.movement_state, MovementState::Normal);
        assert_eq!(component.push_velocity, Vec3::new(0.25, 0.0, 0.0));
        assert_eq!(
            component.velocity,
            Vec3::new(0.5, -0.8, 0.0),
            "total velocity is unchanged; the drift's y is now locomotion"
        );
        assert!(!component.swim_reentry_latched);
    }

    // The latch is live position history: a non-swimming pawn mid-leap keeps it
    // across a reload that still swims.
    #[test]
    fn movement_refresh_keeps_the_reentry_latch_of_a_leaping_pawn() {
        let mut old = vec![movement_descriptor_with_dash("player", 2, 2)];
        old[0].movement.as_mut().unwrap().swim = Some(swim_params());
        let new = old.clone();
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.velocity = Vec3::new(0.0, 5.0, 0.0);
        live.swim_reentry_latched = true;

        let component = refreshed_movement(&old, &new, live);
        assert_eq!(component.movement_state, MovementState::Normal);
        assert!(component.swim_reentry_latched);
    }

    // Regression: movement hot reload reset gameplay state without invalidating its presentation impulses.
    #[test]
    fn apply_refresh_reports_changed_movement_entity() {
        let old = vec![movement_descriptor_with_dash("player", 2, 2)];
        let new = vec![movement_descriptor_with_dash("player", 3, 2)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        let mut live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        live.movement_state = MovementState::Dash {
            elapsed_ms: 40.0,
            boost: Vec3::new(9.0, 0.0, 0.0),
        };
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);
        let summary = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

        assert_eq!(summary.changed_movement_entities, vec![id]);
        assert_eq!(
            registry
                .get_component::<PlayerMovementComponent>(id)
                .unwrap()
                .movement_state,
            MovementState::Normal,
        );
    }

    #[test]
    fn movement_refresh_rebinds_edited_dash_expression() {
        // AC: hot-reloading an edited expression in the player descriptor updates
        // live dash behavior. The refresh-plan path rebuilds the component via
        // `from_descriptor`, which rebinds the dash programs from the NEW
        // descriptor — no dedicated refresh hook is needed. A
        // literal `boostSpeed` reloads to an expression form: the refreshed
        // component must carry a bound `boost_speed` program (was `None`).
        use crate::data_descriptors::NumberOrIr;
        use crate::ir::{IrNode, IrValue};

        let old = vec![movement_descriptor_with_dash("player", 2, 2)];
        // New descriptor: boostSpeed authored as an expression `speed + 5`.
        let mut new = vec![movement_descriptor_with_dash("player", 2, 2)];
        new[0]
            .movement
            .as_mut()
            .unwrap()
            .dash
            .as_mut()
            .unwrap()
            .boost_speed = NumberOrIr::Ir(IrNode::Add {
            a: Box::new(IrNode::Input {
                name: "speed".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(5.0),
            }),
        });

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(standing_pawn_transform());
        let live = PlayerMovementComponent::from_descriptor(old[0].movement.as_ref().unwrap());
        // Old (literal) component binds no boost_speed program.
        assert!(live.dash_programs.boost_speed.is_none());
        registry.set_component(id, live).unwrap();
        registry
            .set_component(
                id,
                provenance("player", &[DescriptorComponentKind::Movement]),
            )
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);
        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        let DescriptorRefreshAction::Replace {
            component: ComponentValue::PlayerMovement(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected movement replacement");
        };
        // The edited expression rebinds on reload: the refreshed component now
        // carries a bound boost_speed program, and the dash field is the Ir form.
        assert!(
            component.dash_programs.boost_speed.is_some(),
            "refreshed component must rebind the edited dash expression"
        );
        assert!(matches!(
            component.dash.as_ref().unwrap().boost_speed,
            NumberOrIr::Ir(_)
        ));
    }

    #[test]
    fn emitter_refresh_replaces_only_the_emitter_configuration() {
        let old = vec![emitter_descriptor("vent", "smoke", 0.5)];
        let new = vec![emitter_descriptor("vent", "steam", 2.0)];
        let mut registry = EntityRegistry::new();
        let emitter_id = registry.spawn(Transform::default());
        registry
            .set_component(emitter_id, old[0].emitter.clone().unwrap())
            .unwrap();
        registry
            .set_component(
                emitter_id,
                provenance("vent", &[DescriptorComponentKind::Emitter]),
            )
            .unwrap();
        let plan = plan_descriptor_refresh(&old, &new, &registry);
        let summary = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

        assert_eq!(summary.applied_actions, 1);
        assert_eq!(
            registry
                .get_component::<BillboardEmitterComponent>(emitter_id)
                .unwrap(),
            &emitter_component("steam", 2.0),
        );
        assert_eq!(registry.iter_with_kind(ComponentKind::Transform).count(), 1);
        assert_eq!(
            registry
                .iter_with_kind(ComponentKind::BillboardEmitter)
                .count(),
            1
        );
    }

    #[test]
    fn emitter_refresh_leaves_a_live_rate_scale_unless_the_authored_one_was_edited() {
        let old = vec![emitter_descriptor("vent", "smoke", 0.5)];
        for (edited, expected) in [
            (emitter_descriptor("vent", "smoke", 0.5), ("smoke", 0.0)),
            (emitter_descriptor("vent", "steam", 0.5), ("steam", 0.0)),
            (emitter_descriptor("vent", "smoke", 2.0), ("smoke", 2.0)),
        ] {
            let mut registry = EntityRegistry::new();
            let id = registry.spawn(Transform::default());
            // Stopped by `setEmitterRate`.
            registry
                .set_component(id, emitter_component("smoke", 0.0))
                .unwrap();
            registry
                .set_component(id, provenance("vent", &[DescriptorComponentKind::Emitter]))
                .unwrap();
            let plan = plan_descriptor_refresh(&old, &[edited], &registry);
            apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
            assert_eq!(
                registry
                    .get_component::<BillboardEmitterComponent>(id)
                    .unwrap(),
                &emitter_component(expected.0, expected.1),
            );
        }
    }

    #[test]
    fn descriptor_component_removal_requires_provenance_ownership() {
        let old = vec![emitter_descriptor("smoke", "smoke", 5.0)];
        let mut new = old[0].clone();
        new.emitter = None;
        let new = vec![new];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(id, old[0].emitter.clone().unwrap())
            .unwrap();
        registry
            .set_component(id, provenance("smoke", &[DescriptorComponentKind::Emitter]))
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert_eq!(
            plan.actions,
            vec![DescriptorRefreshAction::Remove {
                entity: id,
                kind: ComponentKind::BillboardEmitter,
            }]
        );
    }

    #[test]
    fn component_without_ownership_is_not_removed() {
        let old = vec![emitter_descriptor("smoke", "smoke", 5.0)];
        let mut new = old[0].clone();
        new.emitter = None;
        let new = vec![new];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(id, old[0].emitter.clone().unwrap())
            .unwrap();
        registry
            .set_component(id, provenance("smoke", &[]))
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert!(plan.actions.is_empty());
        assert_eq!(plan.diagnostics.len(), 1);
        assert!(
            plan.diagnostics[0]
                .message
                .contains("does not prove ownership")
        );
    }

    #[test]
    fn light_refresh_reapplies_recorded_map_override() {
        let old = vec![light_descriptor("lamp", true)];
        let new = vec![light_descriptor("lamp", true)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_map_kvps(
                id,
                HashMap::from([("initial_intensity".to_string(), "9.0".to_string())]),
            )
            .unwrap();
        registry
            .set_component(
                id,
                LightComponent {
                    origin: [0.0, 0.0, 0.0],
                    light_type: LightKind::Point,
                    intensity: 9.0,
                    color: [1.0, 1.0, 1.0],
                    falloff_model: FalloffKind::InverseSquared,
                    falloff_range: 5.0,
                    cone_angle_inner: None,
                    cone_angle_outer: None,
                    cone_direction: None,
                    is_dynamic: true,
                    animated_slot: None,
                    follow_transform: false,
                    carrier: None,
                    animation: None,
                    follow_glow: false,
                },
            )
            .unwrap();
        let mut prov = provenance("lamp", &[DescriptorComponentKind::Light]);
        prov.map_overrides
            .insert(DescriptorMapOverride::LightInitialIntensity);
        registry.set_component(id, prov).unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        let DescriptorRefreshAction::Replace {
            component: ComponentValue::Light(component),
            ..
        } = &plan.actions[0]
        else {
            panic!("expected light replacement");
        };
        assert_eq!(component.intensity, 9.0);
    }

    #[test]
    fn emitter_refresh_keeps_old_when_recorded_override_no_longer_validates() {
        let old = vec![emitter_descriptor("smoke", "smoke", 5.0)];
        let new = vec![emitter_descriptor("smoke", "smoke", 12.0)];
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_map_kvps(
                id,
                HashMap::from([("initial_rate_scale".to_string(), "-1.0".to_string())]),
            )
            .unwrap();
        registry
            .set_component(id, old[0].emitter.clone().unwrap())
            .unwrap();
        let mut prov = provenance("smoke", &[DescriptorComponentKind::Emitter]);
        prov.map_overrides
            .insert(DescriptorMapOverride::EmitterInitialRateScale);
        registry.set_component(id, prov).unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert_eq!(plan.actions.len(), 1);
        let DescriptorRefreshAction::KeepOld { reason, .. } = &plan.actions[0] else {
            panic!("expected keep-old action");
        };
        assert!(reason.contains("initial_rate_scale"));
        assert_eq!(plan.diagnostics.len(), 1);
    }

    #[test]
    fn apply_refresh_plan_drops_actions_for_missing_entities() {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry.despawn(id).unwrap();
        let plan = DescriptorRefreshPlan {
            actions: vec![DescriptorRefreshAction::Replace {
                entity: id,
                component: ComponentValue::Weapon(WeaponComponent::from_descriptor(
                    weapon_descriptor("pistol", 10.0).weapon.as_ref().unwrap(),
                )),
            }],
            diagnostics: Vec::new(),
        };

        let summary = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

        assert_eq!(summary.applied_actions, 0);
        assert_eq!(summary.dropped_missing_targets, 1);
    }

    #[test]
    fn mesh_descriptor_refresh_declines_and_keeps_live_animation_state() {
        // Regression: a hot-reload of a descriptor whose `components.mesh` would
        // refresh must decline (KeepOld) rather than clobbering the live animation
        // runtime state (current state, entry stamps, in-flight fade) with a
        // freshly-spawned default.
        use crate::components::mesh::{AnimationState, FadeSourceKind, MeshAnimation};
        use crate::data_descriptors::MeshDescriptor;
        use std::collections::HashMap;

        // Build a minimal MeshDescriptor (the authored descriptor surface).
        // `clip_index` stays `None` here — it is unresolved at descriptor parse
        // time, exactly as the real JS/Luau parsers produce.
        let descriptor_states: HashMap<String, AnimationState> = [
            (
                "idle".to_string(),
                AnimationState {
                    clip: "idle_clip".into(),
                    looping: true,
                    crossfade_ms: 150.0,
                    interrupt: crate::components::mesh::InterruptPolicy::Smooth,
                    travel_speed: None,
                    max_playback_rate: None,
                    scale_with_speed: true,
                    playback_rate: None,
                    clip_index: None,
                    glow: None,
                },
            ),
            (
                "attack".to_string(),
                AnimationState {
                    clip: "attack_clip".into(),
                    looping: false,
                    crossfade_ms: 150.0,
                    interrupt: crate::components::mesh::InterruptPolicy::Smooth,
                    travel_speed: None,
                    max_playback_rate: None,
                    scale_with_speed: true,
                    playback_rate: None,
                    clip_index: None,
                    glow: None,
                },
            ),
        ]
        .into_iter()
        .collect();

        let mesh_descriptor = MeshDescriptor {
            model: "decraniated".into(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: descriptor_states,
            default_state: Some("idle".into()),
            locomotion: None,
            mounts: None,
            glow: None,
        };

        let make_descriptor = |name: &str| EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: Some(mesh_descriptor.clone()),
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        };

        let old = vec![make_descriptor("robot")];
        let new = vec![make_descriptor("robot")];

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());

        // Construct a live MeshComponent with non-default animation runtime state:
        // current_state has advanced to "attack", a resolved entry stamp is set,
        // and a previous-state fade is in flight. Live states carry resolved
        // clip_index values (filled at level load), unlike the descriptor states.
        let live_states: HashMap<String, AnimationState> = [
            (
                "idle".to_string(),
                AnimationState {
                    clip: "idle_clip".into(),
                    looping: true,
                    crossfade_ms: 150.0,
                    interrupt: crate::components::mesh::InterruptPolicy::Smooth,
                    travel_speed: None,
                    max_playback_rate: None,
                    scale_with_speed: true,
                    playback_rate: None,
                    clip_index: Some(0),
                    glow: None,
                },
            ),
            (
                "attack".to_string(),
                AnimationState {
                    clip: "attack_clip".into(),
                    looping: false,
                    crossfade_ms: 150.0,
                    interrupt: crate::components::mesh::InterruptPolicy::Smooth,
                    travel_speed: None,
                    max_playback_rate: None,
                    scale_with_speed: true,
                    playback_rate: None,
                    clip_index: Some(1),
                    glow: None,
                },
            ),
        ]
        .into_iter()
        .collect();
        let live_anim = MeshAnimation {
            states: live_states,
            default_state: "idle".into(),
            current_state: "attack".into(),
            entered_at: Some(42.0),
            previous_state: Some("idle".into()),
            previous_entered_at: Some(10.0),
            rate: 1.0,
            rate_scale: 1.0,
            rebase_time: Some(42.0),
            rebase_elapsed: 0.0,
            previous_rate: 1.0,
            previous_rebase_time: Some(10.0),
            previous_rebase_elapsed: 0.0,
            fade_source: FadeSourceKind::Clip,
            interrupted_outgoing: None,
            speed_scale: true,
            locomotion_direction: Default::default(),
            locomotion_jump: Default::default(),
            switches: Default::default(),
            zero_phase_states: Default::default(),
            declares_glow: false,
            action: Default::default(),
        };
        let live = MeshComponent {
            model: "decraniated".into(),
            animation: Some(live_anim),
            origin_offset: glam::Vec3::ZERO,
            shadow_bias_scale: 1.0,
            shadow_only: false,
            attachments: Vec::new(),
            pose_inputs: None,
            body_frame: Default::default(),
            glow: None,
        };
        registry.set_component(id, live).unwrap();
        registry
            .set_component(id, provenance("robot", &[DescriptorComponentKind::Mesh]))
            .unwrap();

        let plan = plan_descriptor_refresh(&old, &new, &registry);

        assert_eq!(plan.actions.len(), 1);
        let DescriptorRefreshAction::KeepOld {
            entity,
            component,
            reason,
        } = &plan.actions[0]
        else {
            panic!("expected keep-old action, got {:?}", plan.actions[0]);
        };
        assert_eq!(*entity, id);
        assert_eq!(*component, DescriptorComponentKind::Mesh);
        assert!(
            reason.contains("mesh"),
            "unexpected keep-old reason: {reason}"
        );
        // The live component must be untouched: the registry still holds the
        // original non-default animation state (KeepOld records no Replace).
        let preserved = registry.get_component::<MeshComponent>(id).unwrap();
        let preserved_anim = preserved.animation.as_ref().unwrap();
        assert_eq!(preserved_anim.current_state, "attack");
        assert_eq!(preserved_anim.entered_at, Some(42.0));
        assert_eq!(preserved_anim.previous_state.as_deref(), Some("idle"));
        assert_eq!(preserved_anim.previous_entered_at, Some(10.0));
        assert_eq!(plan.diagnostics.len(), 1);
    }

    #[test]
    fn apply_refresh_plan_replaces_and_removes_components() {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                WeaponComponent::from_descriptor(
                    weapon_descriptor("pistol", 10.0).weapon.as_ref().unwrap(),
                ),
            )
            .unwrap();
        registry
            .set_component(id, emitter_component("smoke", 5.0))
            .unwrap();
        let replacement = WeaponComponent::from_descriptor(
            weapon_descriptor("pistol", 25.0).weapon.as_ref().unwrap(),
        );
        let plan = DescriptorRefreshPlan {
            actions: vec![
                DescriptorRefreshAction::Replace {
                    entity: id,
                    component: ComponentValue::Weapon(replacement.clone()),
                },
                DescriptorRefreshAction::Remove {
                    entity: id,
                    kind: ComponentKind::BillboardEmitter,
                },
            ],
            diagnostics: Vec::new(),
        };

        let summary = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

        assert_eq!(summary.applied_actions, 2);
        assert_eq!(
            registry.get_component::<WeaponComponent>(id).unwrap(),
            &replacement
        );
        assert!(matches!(
            registry.get_component::<BillboardEmitterComponent>(id),
            Err(RegistryError::ComponentNotFound {
                kind: ComponentKind::BillboardEmitter,
                ..
            })
        ));
    }

    fn npc_reload_fixture(declared: bool) -> (EntityRegistry, EntityTypeDescriptor, EntityId) {
        use crate::components::brain::BrainComponent;
        use crate::registry::{NpcEquipmentItems, NpcEquipmentSpawn};
        let mut d = health_descriptor("guard", 100.0);
        d.health = Some(
            serde_json::from_value(serde_json::json!({
                "max": 100,
                "layers": [{"layer": {"kind": "defenseLayer", "name": "armor"}, "capacity": 0}]
            }))
            .unwrap(),
        );
        d.behavior = Some(
            serde_json::from_value(serde_json::json!({
                "initial": "idle",
                "moveSpeed": 1,
                "activities": {"idle": {"motion": "hold"}},
                "transitions": {},
                "attacks": {"shot": {"weapon": "rifle"}}
            }))
            .unwrap(),
        );
        if declared {
            d.equipment = Some(
                serde_json::from_value(serde_json::json!([{
                    "set": {
                        "name": "kit",
                        "weapons": ["rifle"],
                        "gear": ["visor"],
                        "layers": [{"layer": "armor", "capacity": 40}]
                    }
                }]))
                .unwrap(),
            );
        }
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                HealthComponent::from_descriptor(d.health.as_ref().unwrap()),
            )
            .unwrap();
        registry
            .set_component(id, BrainComponent::from_graph(d.behavior.as_ref().unwrap()))
            .unwrap();
        registry
            .set_component(id, provenance("guard", &[DescriptorComponentKind::Health]))
            .unwrap();
        let mut layers =
            DefenseLayersComponent::from_descriptor(d.health.as_ref().unwrap()).unwrap();
        if declared {
            layers.layers[0].capacity = 40.0;
            layers.layers[0].value = 30.0;
        }
        layers.last_hit_tick = Some(7);
        registry.set_component(id, layers).unwrap();
        registry
            .install_npc_equipment(
                id,
                NpcEquipmentItems {
                    carried_weapons: vec!["rifle".into()],
                    wielded_weapon: Some("rifle".into()),
                    worn_gear: if declared {
                        vec!["visor".into()]
                    } else {
                        vec![]
                    },
                    layer_capacities: if declared {
                        std::collections::BTreeMap::from([("armor".into(), 40.0)])
                    } else {
                        Default::default()
                    },
                },
                NpcEquipmentSpawn {
                    draw_seed: 123,
                    key: Some("kit".into()),
                    spawner: None,
                },
            )
            .unwrap();
        registry.set_npc_equipment_declared(id, declared);
        (registry, d, id)
    }

    fn assert_layer_reads(
        layer: &crate::components::defense_layers::DefenseLayer,
        value: f32,
        capacity: f32,
    ) {
        assert!(
            (layer.value - value).abs() < f32::EPSILON
                && (layer.capacity - capacity).abs() < f32::EPSILON,
            "layer `{}` reads {} of {}, expected {value} of {capacity}",
            layer.name,
            layer.value,
            layer.capacity
        );
    }

    #[test]
    fn npc_equipment_reload_keeps_worn_override_before_clamp_and_ignores_set_edits() {
        for base_capacity in [0.0, 5.0] {
            let (mut registry, old, id) = npc_reload_fixture(true);
            let before = registry.npc_equipment(id).unwrap().clone();
            let mut new = old.clone();
            new.equipment.as_mut().unwrap()[0].set.layers[0].capacity = 80.0;
            new.equipment.as_mut().unwrap()[0].set.gear.clear();
            new.health.as_mut().unwrap().layers[0].capacity =
                postretro_foundation::NumberOrIr::Literal(base_capacity);
            let plan = plan_descriptor_refresh(&[old], &[new], &registry);
            assert_eq!(
                registry.npc_equipment(id).unwrap(),
                &before,
                "planning is read-only"
            );
            apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
            assert_eq!(registry.npc_equipment(id).unwrap(), &before);
            let layers = registry
                .get_component::<DefenseLayersComponent>(id)
                .unwrap();
            assert_layer_reads(&layers.layers[0], 30.0, 40.0);
            assert_eq!(layers.last_hit_tick, Some(7));
        }
    }

    #[test]
    fn npc_equipment_reload_removal_restores_base_clamps_drops_gear_and_cancels_switch() {
        let (mut registry, old, id) = npc_reload_fixture(true);
        let mut items = registry.npc_equipment(id).unwrap().items().clone();
        items.carried_weapons.push("pistol".into());
        registry.replace_npc_equipment_items(id, items);
        registry.begin_npc_equipment_switch(id, "pistol", None);
        let mut new = old.clone();
        new.equipment = None;
        let plan = plan_descriptor_refresh(&[old], &[new], &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        let state = registry.npc_equipment(id).unwrap();
        assert!(!state.has_declared_equipment());
        assert!(!state.switching());
        assert_eq!(state.items().carried_weapons, ["rifle"]);
        assert!(state.items().worn_gear.is_empty());
        assert!(state.items().layer_capacities.is_empty());
        let layer = &registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .layers[0];
        assert_layer_reads(layer, 0.0, 0.0);
    }

    #[test]
    fn npc_equipment_reload_addition_uses_original_zero_weight_key_and_fills_changed_capacity() {
        let (mut registry, old, id) = npc_reload_fixture(false);
        let source = registry.npc_equipment(id).unwrap().spawn().clone();
        let mut new = old.clone();
        new.equipment = Some(
            serde_json::from_value(serde_json::json!([
                {"set": {"name": "default", "weapons": ["rifle"]}},
                {
                    "set": {
                        "name": "kit",
                        "weapons": ["pistol"],
                        "gear": ["visor"],
                        "layers": [{"layer": "armor", "capacity": 70}]
                    },
                    "weight": 0
                }
            ]))
            .unwrap(),
        );
        let weapons = [
            weapon_descriptor("rifle", 1.0),
            weapon_descriptor("pistol", 1.0),
        ];
        let before = [old, weapons[0].clone(), weapons[1].clone()];
        let after = [new, weapons[0].clone(), weapons[1].clone()];
        let plan = plan_descriptor_refresh(&before, &after, &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        let state = registry.npc_equipment(id).unwrap();
        assert!(state.has_declared_equipment());
        assert_eq!(state.spawn(), &source);
        assert_eq!(state.items().wielded_weapon.as_deref(), Some("pistol"));
        let layer = &registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .layers[0];
        assert_layer_reads(layer, 70.0, 70.0);
        assert!(
            !registry
                .has_component_kind(id, ComponentKind::Inventory)
                .unwrap()
        );
    }

    #[test]
    fn npc_equipment_reload_implicit_repoint_is_immediate_and_apply_rejection_is_atomic() {
        let (mut registry, old, id) = npc_reload_fixture(false);
        let before = registry.npc_equipment(id).unwrap().clone();
        let mut new = old.clone();
        std::sync::Arc::make_mut(new.behavior.as_mut().unwrap())
            .attacks
            .get_mut("shot")
            .unwrap()
            .weapon = Some("pistol".into());
        let mut plan = plan_descriptor_refresh(&[old], &[new], &registry);
        plan.actions.push(DescriptorRefreshAction::Remove {
            entity: id,
            kind: ComponentKind::Light,
        });
        assert!(apply_descriptor_refresh_plan(&plan, &mut registry).is_err());
        assert_eq!(registry.npc_equipment(id).unwrap(), &before);
        plan.actions.pop();
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        let state = registry.npc_equipment(id).unwrap();
        assert_eq!(state.items().carried_weapons, ["pistol"]);
        assert_eq!(state.items().wielded_weapon.as_deref(), Some("pistol"));
        assert!(!state.switching());
        assert_eq!(state.spawn(), before.spawn());
    }

    // Regression: the implicit repoint read the reloaded graph's attacks, but
    // a live NPC runs the graph it spawned with, so a renamed attack left it
    // carrying a weapon it never fires and dropped the one it does.
    #[test]
    fn npc_equipment_reload_implicit_repoint_resolves_the_running_graph_by_attack_name() {
        let (mut registry, old, id) = npc_reload_fixture(false);
        let before = registry.npc_equipment(id).unwrap().clone();
        let mut renamed = old.clone();
        let attacks = &mut std::sync::Arc::make_mut(renamed.behavior.as_mut().unwrap()).attacks;
        let mut blast = attacks.remove("shot").unwrap();
        blast.weapon = Some("plasma".into());
        attacks.insert("blast".into(), blast);
        let plan = plan_descriptor_refresh(std::slice::from_ref(&old), &[renamed], &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        assert_eq!(
            registry.npc_equipment(id).unwrap(),
            &before,
            "the running `shot` keeps its spawn-time rifle"
        );

        // A same-name repoint still moves the hand (pin E-31); an attack only
        // the reloaded graph declares adds nothing.
        let mut repointed = old.clone();
        let attacks = &mut std::sync::Arc::make_mut(repointed.behavior.as_mut().unwrap()).attacks;
        attacks.get_mut("shot").unwrap().weapon = Some("pistol".into());
        let mut blast = attacks["shot"].clone();
        blast.weapon = Some("plasma".into());
        attacks.insert("blast".into(), blast);
        let plan = plan_descriptor_refresh(&[old], &[repointed], &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        let state = registry.npc_equipment(id).unwrap();
        assert_eq!(state.items().carried_weapons, ["pistol"]);
        assert_eq!(state.items().wielded_weapon.as_deref(), Some("pistol"));
        assert!(!state.switching());
    }

    // A settled corpse is not a live instance: a reload that adds or removes
    // `equipment` leaves what it carried and wore.
    #[test]
    fn npc_equipment_reload_adding_or_removing_equipment_leaves_a_settled_corpse_as_it_was() {
        for declared in [false, true] {
            let (mut registry, old, id) = npc_reload_fixture(declared);
            let mut health = registry
                .get_component::<HealthComponent>(id)
                .unwrap()
                .clone();
            health.current = 0.0;
            health.death_handled = true;
            registry.set_component(id, health).unwrap();
            assert!(registry.npc_death_has_settled(id));
            let before = registry.npc_equipment(id).unwrap().clone();
            let mut new = old.clone();
            new.equipment = if declared {
                None
            } else {
                Some(
                    serde_json::from_value(serde_json::json!([
                        {"set": {"name": "kit", "weapons": ["pistol"], "gear": ["visor"]}}
                    ]))
                    .unwrap(),
                )
            };
            let weapons = [
                weapon_descriptor("rifle", 1.0),
                weapon_descriptor("pistol", 1.0),
            ];
            let previous = [old, weapons[0].clone(), weapons[1].clone()];
            let next = [new, weapons[0].clone(), weapons[1].clone()];

            let plan = plan_descriptor_refresh(&previous, &next, &registry);
            apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

            assert_eq!(
                registry.npc_equipment(id).unwrap(),
                &before,
                "declared: {declared}"
            );
        }
    }

    // The spawner keeps arming new copies from its level entry when a reload
    // drops `behavior`; live copies must not be disarmed beside them.
    #[test]
    fn npc_equipment_reload_that_drops_behavior_keeps_live_items() {
        for declared in [false, true] {
            let (mut registry, old, id) = npc_reload_fixture(declared);
            let before = registry.npc_equipment(id).unwrap().clone();
            let mut new = old.clone();
            new.behavior = None;
            // The readers drop `equipment` beside no `behavior`.
            new.equipment = None;
            let weapon = weapon_descriptor("rifle", 1.0);

            let plan = plan_descriptor_refresh(&[old, weapon.clone()], &[new, weapon], &registry);
            apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

            assert_eq!(
                registry.npc_equipment(id).unwrap(),
                &before,
                "declared: {declared}"
            );
        }
    }

    #[test]
    fn npc_equipment_reload_new_expression_layer_retains_deferred_fill_when_equipment_is_added() {
        let (mut registry, old, id) = npc_reload_fixture(false);
        let mut new = old.clone();
        new.equipment = Some(
            serde_json::from_value(serde_json::json!([{"set":{"name":"kit","weapons":["rifle"]}}]))
                .unwrap(),
        );
        let mut shield = new.health.as_ref().unwrap().layers[0].clone();
        shield.layer =
            serde_json::from_value(serde_json::json!({"kind":"defenseLayer","name":"shield"}))
                .unwrap();
        shield.capacity =
            postretro_foundation::NumberOrIr::Ir(postretro_foundation::IrNode::Const {
                value: postretro_foundation::IrValue::Number(25.0),
            });
        new.health.as_mut().unwrap().layers.push(shield);
        let weapon = weapon_descriptor("rifle", 1.0);
        let plan = plan_descriptor_refresh(&[old, weapon.clone()], &[new, weapon], &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        let shield = registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .layer("shield")
            .unwrap();
        assert_eq!(
            shield.refill,
            crate::components::defense_layers::LayerRefill::Fill
        );
    }

    // Spawn and `equip` store an override past the base capacity range
    // unclamped; a reload must not cut it, whatever the reload edits.
    #[test]
    fn npc_equipment_reload_keeps_worn_override_above_base_capacity_range_on_unrelated_edit() {
        let (mut registry, mut old, id) = npc_reload_fixture(true);
        old.equipment.as_mut().unwrap()[0].set.layers[0].capacity = 1.0e300;
        let mut items = registry.npc_equipment(id).unwrap().items().clone();
        items.layer_capacities.insert("armor".into(), 1.0e300);
        registry.replace_npc_equipment_items(id, items);
        let mut layers = registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .clone();
        layers.layers[0].capacity = f32::MAX;
        layers.layers[0].value = f32::MAX;
        registry.set_component(id, layers).unwrap();
        let before = [old.clone(), weapon_descriptor("rifle", 1.0)];
        let after = [old, weapon_descriptor("rifle", 2.0)];

        let plan = plan_descriptor_refresh(&before, &after, &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

        let layer = &registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .layers[0];
        assert_layer_reads(layer, f32::MAX, f32::MAX);
    }

    #[test]
    fn npc_equipment_reload_addition_fills_override_above_base_capacity_range_as_spawn_does() {
        let (mut registry, old, id) = npc_reload_fixture(false);
        let mut new = old.clone();
        new.equipment = Some(
            serde_json::from_value(serde_json::json!([{
                "set": {
                    "name": "kit",
                    "weapons": ["rifle"],
                    "layers": [{"layer": "armor", "capacity": 1.0e300}]
                }
            }]))
            .unwrap(),
        );
        let weapon = weapon_descriptor("rifle", 1.0);

        let plan = plan_descriptor_refresh(&[old, weapon.clone()], &[new, weapon], &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();

        let layer = &registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .layers[0];
        assert_layer_reads(layer, f32::MAX, f32::MAX);
    }
}
