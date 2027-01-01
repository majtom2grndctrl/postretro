// Bound defense-layer parameters: each expression binds once per descriptor
// and field, at install and hot reload; a literal binds to a constant and is
// never evaluated. Spawn, grants, respawn and reload evaluate on demand, and
// the tick-start step evaluates every layered entity.
// See: context/lib/scripting.md §11 (Defense layers)

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use postretro_entities::ScriptCtx;
use postretro_entities::components::defense_layers::{
    DefenseLayersComponent, DefenseParameterSource, Resist,
};
use postretro_entities::registry::{EntityId, EntityRegistry};
use postretro_foundation::defense::{
    LAYER_CAPACITY_RANGE, LAYER_DELAY_MS_RANGE, LAYER_RATE_RANGE, MULTIPLIER_RANGE,
};
use postretro_foundation::{HEALTH_MAX_RANGE, HealthDescriptor, NumberOrIr};
use postretro_scripting_core::ir_layer_validation::{LAYER_PARAMETER, LayerScopeEntity};

use super::entity_expressions::{BoundValue, EntityExpressions};

struct BoundLayer {
    name: String,
    capacity: BoundValue,
    delay: BoundValue,
    rate: BoundValue,
    resist: Vec<(String, BoundValue)>,
}

struct BoundDescriptor {
    health_max: BoundValue,
    layers: Vec<BoundLayer>,
    health_resist: Vec<(String, BoundValue)>,
    /// Every layer and resist parameter literal: nothing in `DefenseLayersComponent` to evaluate.
    literal: bool,
}

/// The host's bound layer parameters, keyed by descriptor canonical name.
pub struct DefenseParameters {
    /// The host / single-player role gate (`owner_slot_writes_enabled`): a
    /// connected client evaluates no layer parameter.
    authoritative: Rc<Cell<bool>>,
    expressions: EntityExpressions,
    entries: HashMap<String, BoundDescriptor>,
    has_any_dynamic_health_max: bool,
}

impl DefenseParameters {
    /// Bind every layer parameter of the active descriptors. Binding is
    /// role-free; evaluation reads the role gate on every call.
    pub fn bind(ctx: &ScriptCtx) -> Self {
        let expressions =
            EntityExpressions::new("Defense", LAYER_PARAMETER, ctx.slot_table.clone());
        let mut entries = HashMap::new();
        let data_registry = ctx.data_registry.borrow();
        for descriptor in &data_registry.entities {
            let (Some(name), Some(health)) = (
                descriptor.canonical_name.as_deref(),
                descriptor.health.as_ref(),
            ) else {
                continue;
            };
            if health.max_expr.is_none() && health.layers.is_empty() && health.resist.is_empty() {
                continue;
            }
            expressions.bind_for(if descriptor.movement.is_some() {
                LayerScopeEntity::Player
            } else {
                LayerScopeEntity::Other
            });
            entries.insert(
                name.to_string(),
                bind_descriptor(&expressions, name, health),
            );
        }
        let has_any_dynamic_health_max =
            entries.values().any(|bound| !bound.health_max.is_literal());
        Self {
            authoritative: ctx.owner_slot_writes_enabled.clone(),
            expressions,
            entries,
            has_any_dynamic_health_max,
        }
    }

    /// Bind and install the evaluator on the registry, replacing any earlier
    /// one and re-arming its fault warnings. Also refreshes bound carrier
    /// resource parameters from the same `ScriptCtx`.
    pub fn install(ctx: &ScriptCtx) {
        let source: Rc<dyn DefenseParameterSource> = Rc::new(Self::bind(ctx));
        ctx.registry
            .borrow_mut()
            .set_defense_parameters(Some(source));
        super::resource_parameters::ResourceParameters::install(ctx);
        super::inventory_slots::InventorySlotParameters::install(ctx);
    }

    fn evaluate_resists(
        &self,
        bound: &[(String, BoundValue)],
        resists: &mut [Resist],
        shared_tick: Option<u64>,
    ) {
        for (damage_type, value) in bound {
            if let Some(resist) = resists
                .iter_mut()
                .find(|resist| resist.damage_type == *damage_type)
            {
                self.expressions.evaluate_into(
                    value,
                    MULTIPLIER_RANGE,
                    &mut resist.value,
                    shared_tick,
                );
            }
        }
    }

    /// Evaluate every expression parameter of `component` for `entity`.
    /// `shared_tick` is set only by the tick-start step.
    fn evaluate_with(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut DefenseLayersComponent,
        shared_tick: Option<u64>,
    ) {
        if !self.authoritative.get() {
            return;
        }
        let Some(bound) = component
            .descriptor
            .as_deref()
            .and_then(|name| self.entries.get(name))
        else {
            return;
        };
        if bound.literal {
            return;
        }
        self.expressions.seed(registry, entity);
        for layer in &mut component.layers {
            let Some(bound_layer) = bound.layers.iter().find(|bound| bound.name == layer.name)
            else {
                continue;
            };
            // Set edits do not unequip a live instance. Its worn literal
            // override also survives a newly expression-authored base.
            if registry.npc_equipment(entity).is_none_or(|equipment| {
                !equipment.items().layer_capacities.contains_key(&layer.name)
            }) {
                self.expressions.evaluate_into(
                    &bound_layer.capacity,
                    LAYER_CAPACITY_RANGE,
                    &mut layer.capacity,
                    shared_tick,
                );
            }
            self.expressions.evaluate_into(
                &bound_layer.delay,
                LAYER_DELAY_MS_RANGE,
                &mut layer.recharge_delay_ms,
                shared_tick,
            );
            self.expressions.evaluate_into(
                &bound_layer.rate,
                LAYER_RATE_RANGE,
                &mut layer.recharge_rate,
                shared_tick,
            );
            self.evaluate_resists(&bound_layer.resist, &mut layer.resist, shared_tick);
        }
        self.evaluate_resists(
            &bound.health_resist,
            &mut component.health_resist,
            shared_tick,
        );
    }
}

impl DefenseParameterSource for DefenseParameters {
    fn evaluate(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut DefenseLayersComponent,
    ) {
        self.evaluate_with(registry, entity, component, None);
    }

    fn evaluate_at_tick_start(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut DefenseLayersComponent,
    ) {
        self.evaluate_with(registry, entity, component, Some(registry.host_tick()));
    }

    fn evaluate_capacity(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut DefenseLayersComponent,
        index: usize,
    ) {
        if !self.authoritative.get() {
            return;
        }
        let Some(bound) = component
            .descriptor
            .as_deref()
            .and_then(|name| self.entries.get(name))
        else {
            return;
        };
        let Some(layer) = component.layers.get_mut(index) else {
            return;
        };
        let Some(bound_layer) = bound.layers.iter().find(|bound| bound.name == layer.name) else {
            return;
        };
        if bound_layer.capacity.is_literal()
            || registry.npc_equipment(entity).is_some_and(|equipment| {
                equipment.items().layer_capacities.contains_key(&layer.name)
            })
        {
            return;
        }
        self.expressions.seed(registry, entity);
        self.expressions.evaluate_into(
            &bound_layer.capacity,
            LAYER_CAPACITY_RANGE,
            &mut layer.capacity,
            None,
        );
    }

    fn evaluate_health_max(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        descriptor: &str,
        max: &mut f32,
        shared_tick: Option<u64>,
    ) {
        if !self.authoritative.get() {
            return;
        }
        let Some(bound) = self.entries.get(descriptor) else {
            return;
        };
        if bound.health_max.is_literal() {
            return;
        }
        self.expressions.seed(registry, entity);
        self.expressions
            .evaluate_into(&bound.health_max, HEALTH_MAX_RANGE, max, shared_tick);
    }

    fn has_dynamic_health_max(&self, descriptor: &str) -> bool {
        self.entries
            .get(descriptor)
            .is_some_and(|bound| !bound.health_max.is_literal())
    }

    fn has_any_dynamic_health_max(&self) -> bool {
        self.has_any_dynamic_health_max
    }
}

fn bind_descriptor(
    expressions: &EntityExpressions,
    name: &str,
    health: &HealthDescriptor,
) -> BoundDescriptor {
    let authored_max = health.authored_max();
    let health_max = expressions.bind_entry(name, "components.health.max", Some(&authored_max));
    let mut literal = true;
    let mut bind = |path: String, value: Option<&NumberOrIr>| {
        let bound = expressions.bind_entry(name, &path, value);
        literal &= bound.is_literal();
        bound
    };
    let layers = health
        .layers
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let path = format!("components.health.layers[{index}]");
            BoundLayer {
                name: entry
                    .layer
                    .handle("layer")
                    .map(|handle| handle.name().to_string())
                    .unwrap_or_default(),
                capacity: bind(format!("{path}.capacity"), Some(&entry.capacity)),
                delay: bind(
                    format!("{path}.rechargeDelayMs"),
                    entry.recharge_delay_ms.as_ref(),
                ),
                rate: bind(format!("{path}.rechargeRate"), entry.recharge_rate.as_ref()),
                resist: entry
                    .resist
                    .iter()
                    .map(|(ty, value)| {
                        (ty.clone(), bind(format!("{path}.resist.{ty}"), Some(value)))
                    })
                    .collect(),
            }
        })
        .collect();
    let health_resist = health
        .resist
        .iter()
        .map(|(ty, value)| {
            (
                ty.clone(),
                bind(format!("components.health.resist.{ty}"), Some(value)),
            )
        })
        .collect();
    BoundDescriptor {
        health_max,
        layers,
        health_resist,
        literal,
    }
}
