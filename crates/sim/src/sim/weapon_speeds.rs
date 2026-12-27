// Bound weapon speeds: the evaluator behind each wielder's switch, reload and
// attack speed, and the tick-start step that runs it before any of them can
// begin. Spawn, seat bind, join seed, respawn and hot reload evaluate on
// demand.
// See: context/lib/scripting.md §11 (Adopters) · context/lib/entity_model.md §Components

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use postretro_entities::ScriptCtx;
use postretro_entities::components::weapon_speed::{WeaponSpeedComponent, WeaponSpeedSource};
use postretro_entities::registry::{EntityId, EntityRegistry};
use postretro_foundation::WEAPON_SPEED_RANGE;
use postretro_scripting_core::ir_layer_validation::{LayerScopeEntity, WEAPON_SPEED_ENTRY};

use super::entity_expressions::{BoundValue, EntityExpressions};

struct BoundSpeeds {
    switch: BoundValue,
    reload: BoundValue,
    attack: BoundValue,
}

/// The host's bound weapon speeds, keyed by descriptor canonical name.
pub struct WeaponSpeeds {
    /// The host / single-player role gate (`owner_slot_writes_enabled`): a
    /// connected client evaluates no speed.
    authoritative: Rc<Cell<bool>>,
    expressions: EntityExpressions,
    /// Only descriptors with an expression: a literal is in force from spawn.
    entries: HashMap<String, BoundSpeeds>,
}

impl WeaponSpeeds {
    /// Bind every speed of the active descriptors. Binding is role-free;
    /// evaluation reads the role gate on every call.
    pub fn bind(ctx: &ScriptCtx) -> Self {
        let expressions =
            EntityExpressions::new("WeaponSpeed", WEAPON_SPEED_ENTRY, ctx.slot_table.clone());
        let mut entries = HashMap::new();
        for descriptor in &ctx.data_registry.borrow().entities {
            let (Some(name), Some(authored)) = (
                descriptor.canonical_name.as_deref(),
                descriptor.weapon_speed.as_ref(),
            ) else {
                continue;
            };
            expressions.bind_for(if descriptor.movement.is_some() {
                LayerScopeEntity::Player
            } else {
                LayerScopeEntity::Other
            });
            let [switch, reload, attack] = authored
                .entries()
                .map(|(path, value)| expressions.bind_entry(name, path, value));
            let bound = BoundSpeeds {
                switch,
                reload,
                attack,
            };
            if [&bound.switch, &bound.reload, &bound.attack]
                .into_iter()
                .all(BoundValue::is_literal)
            {
                continue;
            }
            entries.insert(name.to_string(), bound);
        }
        Self {
            authoritative: ctx.owner_slot_writes_enabled.clone(),
            expressions,
            entries,
        }
    }

    /// Bind and install the evaluator on the registry, replacing any earlier
    /// one and re-arming its fault warnings. Evaluates nothing itself.
    pub fn install(ctx: &ScriptCtx) {
        let source: Rc<dyn WeaponSpeedSource> = Rc::new(Self::bind(ctx));
        ctx.registry.borrow_mut().set_weapon_speeds(Some(source));
    }

    fn evaluate_with(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut WeaponSpeedComponent,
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
        self.expressions.seed(registry, entity);
        for (value, target) in [
            (&bound.switch, &mut component.switch),
            (&bound.reload, &mut component.reload),
            (&bound.attack, &mut component.attack),
        ] {
            self.expressions
                .evaluate_into(value, WEAPON_SPEED_RANGE, target, shared_tick);
        }
    }
}

impl WeaponSpeedSource for WeaponSpeeds {
    fn evaluate(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut WeaponSpeedComponent,
    ) {
        self.evaluate_with(registry, entity, component, None);
    }

    fn evaluate_at_tick_start(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut WeaponSpeedComponent,
    ) {
        self.evaluate_with(registry, entity, component, Some(registry.host_tick()));
    }
}

/// Run at tick start, beside the defense-layer step: after the respawn drain
/// and before any command, so an action begun this tick reads speeds evaluated
/// from everything written before it. Visits only wielders authoring
/// `weaponSpeed` and allocates nothing.
pub fn evaluate_weapon_speeds(registry: &mut EntityRegistry) {
    let Some(source) = registry.weapon_speeds().cloned() else {
        return;
    };
    registry.for_each_weapon_speed_lent(|registry, id, component| {
        source.evaluate_at_tick_start(registry, id, component);
    });
}

/// Evaluate every live wielder now, after a hot reload replaced the bound
/// expressions, so no action begins on a speed from the old ones.
pub fn reevaluate_weapon_speeds(registry: &mut EntityRegistry) {
    let Some(source) = registry.weapon_speeds().cloned() else {
        return;
    };
    registry.for_each_weapon_speed_lent(|registry, id, component| {
        source.evaluate(registry, id, component);
    });
}
