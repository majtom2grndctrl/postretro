// Bound carrier resource parameters (`defineResource({ max, refill })`) and
// per-tick self-refill step.
// See: context/lib/items.md §1 · context/lib/scripting.md §11

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use postretro_entities::ScriptCtx;
use postretro_entities::components::ammo_reserve::{
    AmmoReserve, RESOURCE_MAX_EVAL_RANGE, RESOURCE_REFILL_DELAY_EVAL_RANGE,
    RESOURCE_REFILL_RATE_EVAL_RANGE, ResourceParameterSource,
};
use postretro_entities::registry::{ComponentKind, EntityId, EntityRegistry};
use postretro_foundation::ir::{
    BakedIr, CURRENT_IR_VERSION, IrNode, IrType, IrValue, bind, eval_value_checked,
};
use postretro_foundation::resources::{ResourceDeclaration, clamp_resource_max};
use postretro_scripting_core::ir_layer_validation::LayerScopeEntity;
use postretro_scripting_core::ir_player_scope::PlayerConditionScope;

use super::entity_expressions::{BoundValue, EntityExpressions};

struct BoundResource {
    max: BoundValue,
    refill_per_second: BoundValue,
    refill_delay_ms: BoundValue,
    literal: bool,
}

/// The host's bound resource parameters (`max`, `refill.perSecond`, `refill.delayMs`),
/// keyed by resource name.
pub struct ResourceParameters {
    ctx: ScriptCtx,
    authoritative: Rc<Cell<bool>>,
    expressions: EntityExpressions,
    entries: HashMap<String, BoundResource>,
    all_literal: bool,
}

impl ResourceParameters {
    pub fn bind(ctx: &ScriptCtx) -> Self {
        let expressions =
            EntityExpressions::new("Resources", "resource parameter", ctx.slot_table.clone())
                .with_non_player_per_owner_defaults();
        expressions.bind_for(LayerScopeEntity::Player);
        let resources = ctx.registry.borrow().resources().clone();
        let mut entries = HashMap::with_capacity(resources.resources.len());
        let mut all_literal = true;
        for (index, decl) in resources.resources.iter().enumerate() {
            let bound = bind_resource(&expressions, index, decl);
            all_literal &= bound.literal;
            entries.insert(decl.name.clone(), bound);
        }
        Self {
            ctx: ctx.clone(),
            authoritative: ctx.owner_slot_writes_enabled.clone(),
            expressions,
            entries,
            all_literal,
        }
    }

    pub fn install(ctx: &ScriptCtx) {
        let source: Rc<dyn ResourceParameterSource> = Rc::new(Self::bind(ctx));
        ctx.registry
            .borrow_mut()
            .set_resource_parameters(Some(source));
    }

    fn evaluate_with(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        reserve: &mut AmmoReserve,
        shared_tick: Option<u64>,
    ) {
        if !self.authoritative.get() || self.all_literal {
            return;
        }
        self.expressions.seed(registry, entity);
        for entry in reserve.entries_mut() {
            let Some(bound) = self.entries.get(entry.name()) else {
                continue;
            };
            if bound.literal {
                continue;
            }
            if !bound.max.is_literal() {
                let mut evaluated = entry.max as f32;
                self.expressions.evaluate_into(
                    &bound.max,
                    RESOURCE_MAX_EVAL_RANGE,
                    &mut evaluated,
                    shared_tick,
                );
                entry.max = clamp_resource_max(evaluated);
            }
            if entry.has_refill {
                self.expressions.evaluate_into(
                    &bound.refill_per_second,
                    RESOURCE_REFILL_RATE_EVAL_RANGE,
                    &mut entry.refill_per_second,
                    shared_tick,
                );
                self.expressions.evaluate_into(
                    &bound.refill_delay_ms,
                    RESOURCE_REFILL_DELAY_EVAL_RANGE,
                    &mut entry.refill_delay_ms,
                    shared_tick,
                );
            }
        }
    }
}

impl ResourceParameterSource for ResourceParameters {
    fn evaluate(&self, registry: &EntityRegistry, entity: EntityId, reserve: &mut AmmoReserve) {
        self.evaluate_with(registry, entity, reserve, None);
    }

    fn evaluate_at_tick_start(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        reserve: &mut AmmoReserve,
    ) {
        self.evaluate_with(registry, entity, reserve, Some(registry.host_tick()));
    }

    fn evaluate_max(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        reserve: &mut AmmoReserve,
        index: usize,
    ) {
        if !self.authoritative.get() {
            return;
        }
        let Some(entry) = reserve.entries_mut().get_mut(index) else {
            return;
        };
        let Some(bound) = self.entries.get(entry.name()) else {
            return;
        };
        if bound.max.is_literal() {
            return;
        }
        self.expressions.seed(registry, entity);
        let mut evaluated = entry.max as f32;
        self.expressions
            .evaluate_into(&bound.max, RESOURCE_MAX_EVAL_RANGE, &mut evaluated, None);
        entry.max = clamp_resource_max(evaluated);
    }

    fn evaluate_taker_number(
        &self,
        registry: &EntityRegistry,
        pawn: EntityId,
        expr: &IrNode,
    ) -> Option<f32> {
        if !self.authoritative.get() {
            return None;
        }
        let scope = PlayerConditionScope::new(self.ctx.clone());
        scope.begin_condition();
        let baked = BakedIr {
            version: CURRENT_IR_VERSION,
            output: None,
            root: expr.clone(),
        };
        let program = bind(&baked, &scope).ok()?;
        if program.root_type != IrType::Number {
            return None;
        }
        let inputs = scope.finish_condition();
        {
            let slot_table = self.ctx.slot_table.borrow();
            scope.seed_player(registry, &slot_table, pawn, registry.seat_for_pawn(pawn));
        }
        if !scope.observes(&inputs) {
            return None;
        }
        match eval_value_checked(&program, &scope) {
            Ok(IrValue::Number(value)) if value.is_finite() => Some(value),
            _ => None,
        }
    }
}

fn bind_resource(
    expressions: &EntityExpressions,
    index: usize,
    decl: &ResourceDeclaration,
) -> BoundResource {
    let prefix = format!("resources[{index}] (`{}`)", decl.name);
    let max = expressions.bind_labeled(format!("{prefix} `max`"), Some(&decl.max));
    let (refill_per_second, refill_delay_ms) = match &decl.refill {
        Some(refill) => (
            expressions.bind_labeled(
                format!("{prefix} `refill.perSecond`"),
                Some(&refill.per_second),
            ),
            expressions.bind_labeled(format!("{prefix} `refill.delayMs`"), Some(&refill.delay_ms)),
        ),
        None => (BoundValue::Literal, BoundValue::Literal),
    };
    let literal =
        max.is_literal() && refill_per_second.is_literal() && refill_delay_ms.is_literal();
    BoundResource {
        max,
        refill_per_second,
        refill_delay_ms,
        literal,
    }
}

/// Run at tick start alongside `recharge_defense_layers`: evaluate expression
/// `max` and `refill` parameters and settle pending spawn/carry initialization.
/// A held carrier's wait with its level.
pub fn evaluate_resource_parameters(registry: &mut EntityRegistry) {
    let source = registry.resource_parameters().cloned();
    registry.for_each_ammo_reserve_lent(|registry, id, reserve| {
        if registry.is_held(id) {
            return;
        }
        reserve.resolve_pending_before_eval();
        if let Some(source) = &source {
            source.evaluate_at_tick_start(registry, id, reserve);
        }
        let is_unseated_player = matches!(
            registry.has_component_kind(id, ComponentKind::PlayerMovement),
            Ok(true)
        ) && registry.seat_for_pawn(id).is_none();
        reserve.settle_ready(id, is_unseated_player);
    });
}

/// Advance self-refilling counts on every carrier (players and enemies alike)
/// once per authoritative tick. A held carrier's wait with its level.
pub fn tick_carrier_resources(registry: &mut EntityRegistry, tick_dt: f32) {
    let dt_ms = tick_dt.max(0.0) * 1000.0;
    if dt_ms == 0.0 {
        return;
    }
    registry.for_each_ammo_reserve_lent(|registry, id, reserve| {
        if !registry.is_held(id) {
            reserve.advance_refill(dt_ms);
        }
    });
}
