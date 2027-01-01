// Additive and subtractive resource grants for existing entity capabilities.
// See: context/lib/items.md §1, §2 · context/lib/entity_model.md §2

use crate::components::ammo_reserve::AmmoReserve;
use crate::components::defense_layers::DefenseLayersComponent;
use crate::components::health::{HealthComponent, set_health_absolute};
use crate::registry::{EntityId, EntityRegistry};

/// The observable result of a resource grant or take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantOutcome {
    Applied,
    /// The target carried the component and the amount was valid, but clamping
    /// or a zero amount left the recipient's value unchanged.
    Unchanged,
    SkippedNoComponent,
    SkippedInvalidAmount,
    SkippedRevive,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum HealthGrantPlan {
    Change(f32),
    StatelessReviveRefused(f32),
    Outcome(GrantOutcome),
}

fn evaluate_health_max_on_demand(registry: &mut EntityRegistry, recipient: EntityId) {
    let Ok(health) = registry.get_component::<HealthComponent>(recipient) else {
        return;
    };
    let descriptor_name = registry
        .get_component::<crate::provenance::DescriptorProvenance>(recipient)
        .ok()
        .map(|p| p.canonical_name.clone());
    let (Some(source), Some(descriptor)) = (
        registry.defense_parameters().cloned(),
        descriptor_name.as_deref(),
    ) else {
        return;
    };
    let mut component = health.clone();
    let mut evaluated_max = component.max;
    source.evaluate_health_max(registry, recipient, descriptor, &mut evaluated_max, None);
    component.apply_evaluated_max(evaluated_max);
    let _ = registry.set_component(recipient, component);
}

fn evaluate_health_grant(
    registry: &EntityRegistry,
    recipient: EntityId,
    amount: f32,
    allow_zero_hp_revive: bool,
    warn_on_skip: bool,
) -> HealthGrantPlan {
    if !amount.is_finite() || amount < 0.0 {
        if warn_on_skip {
            log::warn!("[Grant] grantHealth: amount {amount} is negative or non-finite; no-op");
        }
        return HealthGrantPlan::Outcome(GrantOutcome::SkippedInvalidAmount);
    }

    let Ok(health) = registry.get_component::<HealthComponent>(recipient) else {
        if warn_on_skip {
            log::warn!("[Grant] grantHealth: entity {recipient} has no HealthComponent; skipping");
        }
        return HealthGrantPlan::Outcome(GrantOutcome::SkippedNoComponent);
    };

    if !allow_zero_hp_revive && health.current <= 0.0 {
        return HealthGrantPlan::Outcome(GrantOutcome::SkippedRevive);
    }

    let mut effective_max = health.max;
    let descriptor_name = registry
        .get_component::<crate::provenance::DescriptorProvenance>(recipient)
        .ok()
        .map(|p| p.canonical_name.as_str());
    if let (Some(source), Some(descriptor)) =
        (registry.defense_parameters().cloned(), descriptor_name)
    {
        source.evaluate_health_max(registry, recipient, descriptor, &mut effective_max, None);
        if effective_max.is_finite() {
            effective_max = effective_max.max(1.0);
        } else {
            effective_max = health.max;
        }
    }

    let next = (health.current + amount).min(effective_max);
    if amount == 0.0 || next <= health.current {
        return HealthGrantPlan::Outcome(GrantOutcome::Unchanged);
    }

    if registry.would_refuse_stateless_revive(recipient, next) {
        return HealthGrantPlan::StatelessReviveRefused(next);
    }

    HealthGrantPlan::Change(next)
}

/// Whether an item or transaction health give of `amount` would raise
/// `recipient`'s health. Shares [`evaluate_health_grant`] with
/// [`apply_item_health_grant`] and [`grant_health`] so prompt, refusal, and
/// application cannot disagree.
pub fn would_grant_health_from_item(
    registry: &EntityRegistry,
    recipient: EntityId,
    amount: f32,
) -> bool {
    matches!(
        evaluate_health_grant(registry, recipient, amount, false, false),
        HealthGrantPlan::Change(_)
    )
}

/// Apply an item or transaction health give of `amount`, refusing zero-HP
/// recipients (`items.md` §2: no item or sale gives health to a player at zero
/// health).
pub fn apply_item_health_grant(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    amount: f32,
) -> GrantOutcome {
    evaluate_health_max_on_demand(registry, recipient);
    match evaluate_health_grant(registry, recipient, amount, false, true) {
        HealthGrantPlan::Change(next) => {
            set_health_absolute(registry, recipient, next);
            GrantOutcome::Applied
        }
        HealthGrantPlan::StatelessReviveRefused(next) => {
            let _ = registry.refuses_stateless_revive(recipient, next);
            GrantOutcome::SkippedRevive
        }
        HealthGrantPlan::Outcome(outcome) => outcome,
    }
}

/// Add health to a recipient that already carries [`HealthComponent`].
///
/// The absolute-health chokepoint owns clamping and the positive-health
/// re-arm/attribution reset semantics, so this function deliberately performs
/// neither operation itself.
pub fn grant_health(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    amount: f32,
) -> GrantOutcome {
    evaluate_health_max_on_demand(registry, recipient);
    match evaluate_health_grant(registry, recipient, amount, true, true) {
        HealthGrantPlan::Change(next) => {
            set_health_absolute(registry, recipient, next);
            GrantOutcome::Applied
        }
        HealthGrantPlan::StatelessReviveRefused(next) => {
            let _ = registry.refuses_stateless_revive(recipient, next);
            GrantOutcome::SkippedRevive
        }
        HealthGrantPlan::Outcome(outcome) => outcome,
    }
}

/// Refill a recipient's defense layer of kind `layer`: `None` fills to
/// capacity, `Some(n)` adds `n`, clamped to capacity. The grant evaluates
/// the layer's capacity when it applies, so it sees writes made earlier in
/// the same body, and that evaluation holds from then on: the value clamps
/// to it, then the grant adds. It never touches the last-hit stamp, so a
/// grant leaves recharge timing alone.
pub fn grant_layer(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    layer: &str,
    amount: Option<f32>,
) -> GrantOutcome {
    if let Some(amount) = amount
        && (!amount.is_finite() || amount < 0.0)
    {
        log::warn!("[Grant] grantLayer: amount {amount} is negative or non-finite; no-op");
        return GrantOutcome::SkippedInvalidAmount;
    }
    let Ok(component) = registry.get_component::<DefenseLayersComponent>(recipient) else {
        log::warn!("[Grant] grantLayer: entity {recipient} has no `{layer}` layer; skipping");
        return GrantOutcome::SkippedNoComponent;
    };
    let mut component = component.clone();
    let Some(index) = component.layers.iter().position(|kind| kind.name == layer) else {
        log::warn!("[Grant] grantLayer: entity {recipient} has no `{layer}` layer; skipping");
        return GrantOutcome::SkippedNoComponent;
    };
    if let Some(source) = registry.defense_parameters().cloned() {
        source.evaluate_capacity(registry, recipient, &mut component, index);
    }
    let target = &mut component.layers[index];
    let before = target.value.min(target.capacity);
    target.value = match amount {
        None => target.capacity,
        Some(amount) => (before + amount).min(target.capacity),
    };
    let changed = target.value > before;
    let _ = registry.set_component(recipient, component);
    if changed {
        GrantOutcome::Applied
    } else {
        GrantOutcome::Unchanged
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResourceGrantPlan {
    Change(u32),
    Outcome(GrantOutcome),
}

/// Resolve `recipient`'s live `max` for `resource_name`, evaluating its bound
/// `max` expression when installed.
pub fn resolved_carrier_resource_max(
    registry: &EntityRegistry,
    recipient: EntityId,
    resource_name: &str,
) -> u32 {
    if let Ok(reserve) = registry.get_component::<AmmoReserve>(recipient) {
        if let Some(source) = registry.resource_parameters().cloned()
            && let Some(index) = reserve
                .entries()
                .iter()
                .position(|entry| entry.name() == resource_name)
        {
            let mut copy = reserve.clone();
            source.evaluate_max(registry, recipient, &mut copy, index);
            return copy.entries()[index].max;
        }
        if let Some(entry) = reserve.entry(resource_name)
            && entry.max != u32::MAX
        {
            return entry.max;
        }
    }
    registry.resources().resolved_literal_max(resource_name)
}

fn evaluate_resource_max_on_demand(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    resource_name: &str,
) -> Option<u32> {
    let Ok(reserve) = registry.get_component::<AmmoReserve>(recipient) else {
        return None;
    };
    let mut reserve = reserve.clone();
    if reserve.entry(resource_name).is_none() && !registry.resources().is_empty() {
        reserve.seed_from_vocabulary(registry.resources());
    }
    let index = reserve
        .entries()
        .iter()
        .position(|entry| entry.name() == resource_name);
    if let (Some(source), Some(index)) = (registry.resource_parameters().cloned(), index) {
        source.evaluate_max(registry, recipient, &mut reserve, index);
        let max = reserve.entries()[index].max;
        let _ = registry.set_component(recipient, reserve);
        return Some(max);
    }
    index
        .map(|i| reserve.entries()[i].max)
        .filter(|max| *max != u32::MAX)
}

fn evaluate_resource_grant(
    registry: &EntityRegistry,
    recipient: EntityId,
    resource_name: &str,
    amount: f32,
    max: u32,
    warn_on_skip: bool,
) -> ResourceGrantPlan {
    if !amount.is_finite() || amount < 0.0 {
        if warn_on_skip {
            log::warn!("[Grant] grantResource: amount {amount} is negative or non-finite; no-op");
        }
        return ResourceGrantPlan::Outcome(GrantOutcome::SkippedInvalidAmount);
    }

    let Ok(reserve) = registry.get_component::<AmmoReserve>(recipient) else {
        if warn_on_skip {
            log::warn!("[Grant] grantResource: entity {recipient} has no AmmoReserve; skipping");
        }
        return ResourceGrantPlan::Outcome(GrantOutcome::SkippedNoComponent);
    };

    let requested = amount.floor() as u32;
    let current = reserve.available(resource_name);
    if requested == 0 || current >= max {
        return ResourceGrantPlan::Outcome(GrantOutcome::Unchanged);
    }
    let added = requested.min(max - current);
    ResourceGrantPlan::Change(added)
}

/// Whether granting `amount` of `resource_name` capped at `max` would raise
/// `recipient`'s carried count. Shares [`evaluate_resource_grant`] with
/// [`grant_resource_capped`] and [`grant_resource`] so prompt, refusal, and
/// application cannot disagree.
pub fn would_grant_resource(
    registry: &EntityRegistry,
    recipient: EntityId,
    resource_name: &str,
    amount: f32,
    max: u32,
) -> bool {
    matches!(
        evaluate_resource_grant(registry, recipient, resource_name, amount, max, false),
        ResourceGrantPlan::Change(_)
    )
}

/// Add up to `amount` (floored, clamped to `max`) of `resource_name` to a
/// recipient carrying [`AmmoReserve`]. Never lowers a balance already above
/// `max` (`items.md` §1).
pub fn grant_resource_capped(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    resource_name: &str,
    amount: f32,
    max: u32,
) -> GrantOutcome {
    match evaluate_resource_grant(registry, recipient, resource_name, amount, max, true) {
        ResourceGrantPlan::Change(added) => {
            let mut updated = registry
                .get_component::<AmmoReserve>(recipient)
                .expect("evaluate_resource_grant verified AmmoReserve presence")
                .clone();
            updated.credit_capped(resource_name, added, max);
            let _ = registry.set_component(recipient, updated);
            GrantOutcome::Applied
        }
        ResourceGrantPlan::Outcome(outcome) => outcome,
    }
}

/// Add `amount` of `resource_name` to `recipient`, evaluating `resource_name`'s
/// limit on demand and clamping there (`items.md` §1).
pub fn grant_resource(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    resource_name: &str,
    amount: f32,
) -> GrantOutcome {
    let max =
        evaluate_resource_max_on_demand(registry, recipient, resource_name).unwrap_or_else(|| {
            registry.resources().get(resource_name).map_or(
                postretro_foundation::resources::DEFAULT_RESOURCE_MAX,
                |_| registry.resources().resolved_literal_max(resource_name),
            )
        });
    grant_resource_capped(registry, recipient, resource_name, amount, max)
}

/// Remove up to `amount` (floored) of `resource_name` from `recipient`,
/// clamping at zero without restarting the resource's refill delay
/// (`items.md` §1, P10, AC 15).
pub fn take_resource(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    resource_name: &str,
    amount: f32,
) -> GrantOutcome {
    if !amount.is_finite() || amount < 0.0 {
        log::warn!("[Grant] takeResource: amount {amount} is negative or non-finite; no-op");
        return GrantOutcome::SkippedInvalidAmount;
    }
    let Ok(reserve) = registry.get_component::<AmmoReserve>(recipient) else {
        log::warn!("[Grant] takeResource: entity {recipient} has no AmmoReserve; skipping");
        return GrantOutcome::SkippedNoComponent;
    };
    let requested = amount.floor() as u32;
    if requested == 0 || reserve.available(resource_name) == 0 {
        return GrantOutcome::Unchanged;
    }
    let mut updated = reserve.clone();
    let taken = updated.take_without_spend(resource_name, requested);
    let _ = registry.set_component(recipient, updated);
    if taken > 0 {
        GrantOutcome::Applied
    } else {
        GrantOutcome::Unchanged
    }
}

#[cfg(test)]
mod tests {
    use postretro_foundation::data_descriptors::HealthDescriptor;

    use super::*;
    use crate::components::health::{ContributorLedgerRecord, PendingKillCredit};
    use crate::registry::Transform;

    fn health_component(max: f32) -> HealthComponent {
        HealthComponent::from_descriptor(&HealthDescriptor {
            max,
            hitbox: None,
            zone_multipliers: Default::default(),
            ..Default::default()
        })
    }

    #[test]
    fn grant_health_clamps_at_component_maximum() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());
        let mut health = health_component(80.0);
        health.current = 70.0;
        registry.set_component(recipient, health).unwrap();

        assert_eq!(
            grant_health(&mut registry, recipient, 20.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(recipient)
                .unwrap()
                .current,
            80.0
        );
    }

    #[test]
    fn grant_health_uses_absolute_write_rearm_and_credit_reset() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());
        let mut health = health_component(80.0);
        health.current = 20.0;
        health.death_handled = true;
        health.record_contributor_damage(ContributorLedgerRecord::new("weapon.old", 12.0));
        health.pending_kill_credit = Some(PendingKillCredit {
            tags: vec!["downed".to_string()],
            contributor_ledger: health.contributor_ledger.clone(),
        });
        registry.set_component(recipient, health).unwrap();

        assert_eq!(
            grant_health(&mut registry, recipient, 5.0),
            GrantOutcome::Applied
        );

        let updated = registry
            .get_component::<HealthComponent>(recipient)
            .unwrap();
        assert_eq!(updated.current, 25.0);
        assert!(!updated.death_handled);
        assert!(updated.contributor_ledger.entries().is_empty());
        assert!(updated.pending_kill_credit.is_none());
    }

    #[test]
    fn grant_resource_truncates_and_clamps_to_default_max_and_take_clamps_at_zero() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());
        registry
            .set_component(recipient, AmmoReserve::new())
            .unwrap();

        assert_eq!(
            grant_resource(&mut registry, recipient, "cells", 3.9),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("cells"),
            3
        );

        assert_eq!(
            grant_resource(&mut registry, recipient, "cells", 1_000.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("cells"),
            250
        );
        assert_eq!(
            grant_resource(&mut registry, recipient, "cells", 1.0),
            GrantOutcome::Unchanged
        );

        assert_eq!(
            take_resource(&mut registry, recipient, "cells", 100.9),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("cells"),
            150
        );

        // Taking more than is held leaves zero (AC 15).
        assert_eq!(
            take_resource(&mut registry, recipient, "cells", 999.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("cells"),
            0
        );
        assert_eq!(
            take_resource(&mut registry, recipient, "cells", 10.0),
            GrantOutcome::Unchanged
        );
    }

    #[test]
    fn invalid_amounts_and_missing_components_are_no_ops() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());

        assert_eq!(
            grant_health(&mut registry, recipient, 10.0),
            GrantOutcome::SkippedNoComponent
        );
        assert_eq!(
            grant_resource(&mut registry, recipient, "cells", 10.0),
            GrantOutcome::SkippedNoComponent
        );
        assert_eq!(
            take_resource(&mut registry, recipient, "cells", 10.0),
            GrantOutcome::SkippedNoComponent
        );

        registry
            .set_component(recipient, health_component(100.0))
            .unwrap();
        registry
            .set_component(recipient, AmmoReserve::new())
            .unwrap();
        for bad in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                grant_health(&mut registry, recipient, bad),
                GrantOutcome::SkippedInvalidAmount
            );
            assert_eq!(
                grant_resource(&mut registry, recipient, "cells", bad),
                GrantOutcome::SkippedInvalidAmount
            );
            assert_eq!(
                take_resource(&mut registry, recipient, "cells", bad),
                GrantOutcome::SkippedInvalidAmount
            );
        }
    }
}

#[cfg(test)]
mod resource_counts_tests {
    use super::*;
    use crate::registry::Transform;

    #[test]
    fn take_clamps_at_zero() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());
        registry
            .set_component(recipient, AmmoReserve::new())
            .unwrap();
        assert_eq!(
            grant_resource(&mut registry, recipient, "shells", 5.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            take_resource(&mut registry, recipient, "shells", 99.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("shells"),
            0
        );
        assert_eq!(
            take_resource(&mut registry, recipient, "shells", 1.0),
            GrantOutcome::Unchanged
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("shells"),
            0
        );
    }
}
