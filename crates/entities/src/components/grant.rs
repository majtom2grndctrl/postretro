// Additive resource grants for existing entity capabilities.
// See: context/lib/entity_model.md §2 (Health and AmmoReserve components)

use crate::components::ammo_reserve::AmmoReserve;
use crate::components::defense_layers::DefenseLayersComponent;
use crate::components::health::{HealthComponent, set_health_absolute};
use crate::registry::{EntityId, EntityRegistry};

/// The observable result of a resource grant.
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

    let next = (health.current + amount).min(health.max);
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
            log::warn!("[Grant] grantAmmo: amount {amount} is negative or non-finite; no-op");
        }
        return ResourceGrantPlan::Outcome(GrantOutcome::SkippedInvalidAmount);
    }

    let Ok(reserve) = registry.get_component::<AmmoReserve>(recipient) else {
        if warn_on_skip {
            log::warn!("[Grant] grantAmmo: entity {recipient} has no AmmoReserve; skipping");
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
/// [`grant_resource_capped`] and [`grant_ammo`] so prompt, refusal, and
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
            updated.credit(resource_name, added);
            let _ = registry.set_component(recipient, updated);
            GrantOutcome::Applied
        }
        ResourceGrantPlan::Outcome(outcome) => outcome,
    }
}

/// Add ammunition to a recipient that already carries an [`AmmoReserve`].
///
/// Amounts truncate toward zero, then [`AmmoReserve::credit`] handles
/// saturation. This is the sole post-spawn write path into a reserve.
pub fn grant_ammo(
    registry: &mut EntityRegistry,
    recipient: EntityId,
    ammo_type: &str,
    amount: f32,
) -> GrantOutcome {
    let max = registry.resources().get(ammo_type).map_or(u32::MAX, |_| {
        registry.resources().resolved_literal_max(ammo_type)
    });
    grant_resource_capped(registry, recipient, ammo_type, amount, max)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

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

        let health = registry
            .get_component::<HealthComponent>(recipient)
            .unwrap();
        assert_eq!(health.current, 25.0);
        assert!(!health.death_handled);
        assert!(health.pending_kill_credit.is_none());
        assert!(health.contributor_ledger.entries().is_empty());
        assert!(health.contributor_ledger.overflow().is_none());
    }

    #[test]
    fn grant_ammo_truncates_and_saturates() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());
        registry
            .set_component(recipient, AmmoReserve::new())
            .unwrap();

        assert_eq!(
            grant_ammo(&mut registry, recipient, "cells", 3.9),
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
            grant_ammo(&mut registry, recipient, "cells", u32::MAX as f32),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("cells"),
            u32::MAX
        );
    }

    #[test]
    fn invalid_grant_amounts_do_not_mutate_existing_components() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());
        let mut health = health_component(80.0);
        health.current = 20.0;
        registry.set_component(recipient, health).unwrap();
        registry
            .set_component(recipient, AmmoReserve::new())
            .unwrap();

        for amount in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                grant_health(&mut registry, recipient, amount),
                GrantOutcome::SkippedInvalidAmount
            );
            assert_eq!(
                grant_ammo(&mut registry, recipient, "cells", amount),
                GrantOutcome::SkippedInvalidAmount
            );
        }

        assert_eq!(
            registry
                .get_component::<HealthComponent>(recipient)
                .unwrap()
                .current,
            20.0
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("cells"),
            0
        );
    }

    #[test]
    fn zero_and_saturated_grants_report_unchanged_without_mutating_components() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());
        let mut health = health_component(80.0);
        health.current = 20.0;
        health.record_contributor_damage(ContributorLedgerRecord::new("weapon.old", 12.0));
        let expected_health = health.clone();
        let expected_reserve = AmmoReserve::new();
        registry.set_component(recipient, health).unwrap();
        registry
            .set_component(recipient, expected_reserve.clone())
            .unwrap();

        assert_eq!(
            grant_health(&mut registry, recipient, 0.0),
            GrantOutcome::Unchanged
        );
        assert_eq!(
            grant_ammo(&mut registry, recipient, "cells", 0.0),
            GrantOutcome::Unchanged
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(recipient)
                .unwrap(),
            &expected_health
        );
        assert_eq!(
            registry.get_component::<AmmoReserve>(recipient).unwrap(),
            &expected_reserve
        );

        let mut full_health = expected_health.clone();
        full_health.current = 80.0;
        registry.set_component(recipient, full_health).unwrap();
        assert!(!would_grant_health_from_item(&registry, recipient, 25.0));
        assert_eq!(
            apply_item_health_grant(&mut registry, recipient, 25.0),
            GrantOutcome::Unchanged
        );

        assert!(would_grant_resource(
            &registry, recipient, "shells", 8.0, 50
        ));
        assert_eq!(
            grant_resource_capped(&mut registry, recipient, "shells", 45.0, 50),
            GrantOutcome::Applied
        );
        assert_eq!(
            grant_resource_capped(&mut registry, recipient, "shells", 8.0, 50),
            GrantOutcome::Applied
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("shells"),
            50
        );
        assert!(!would_grant_resource(
            &registry, recipient, "shells", 8.0, 50
        ));
        assert_eq!(
            grant_resource_capped(&mut registry, recipient, "shells", 8.0, 50),
            GrantOutcome::Unchanged
        );
    }

    #[test]
    fn grants_skip_recipients_without_the_required_component() {
        let mut registry = EntityRegistry::new();
        let recipient = registry.spawn(Transform::default());

        assert_eq!(
            grant_health(&mut registry, recipient, 1.0),
            GrantOutcome::SkippedNoComponent
        );
        assert_eq!(
            grant_ammo(&mut registry, recipient, "cells", 1.0),
            GrantOutcome::SkippedNoComponent
        );
    }

    #[test]
    fn ammo_reserve_writes_have_only_grant_seed_and_carry_restore_non_test_call_sites() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let crates_dir = workspace_root.join("crates");
        let mut credit_call_sites = Vec::new();
        collect_method_call_sites(&crates_dir, &crates_dir, "credit", &mut credit_call_sites);
        credit_call_sites.sort();

        assert_eq!(
            credit_call_sites,
            vec![
                PathBuf::from("entities/src/components/grant.rs"),
                PathBuf::from("sim/src/scripting/builtins/wieldable_inventory.rs"),
            ],
            "post-spawn reserve writes must route through grant_ammo; descriptor spawn seeding is the sole exception"
        );

        let mut exact_write_call_sites = Vec::new();
        collect_method_call_sites(
            &crates_dir,
            &crates_dir,
            "set_exact",
            &mut exact_write_call_sites,
        );
        exact_write_call_sites.sort();

        assert_eq!(
            exact_write_call_sites,
            vec![
                PathBuf::from("sim/src/scripting/builtins/wieldable_inventory.rs"),
                // A character file's loadout restores into the carry it saved.
                PathBuf::from("sim/src/scripting/save_files/loadout.rs"),
            ],
            "exact reserve writes are reserved for carried-state restoration"
        );
    }

    fn collect_method_call_sites(
        root: &Path,
        path: &Path,
        method: &str,
        call_sites: &mut Vec<PathBuf>,
    ) {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };

        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                collect_method_call_sites(root, &path, method, call_sites);
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && !is_test_source_file(root, &path)
            {
                let Ok(source) = fs::read_to_string(&path) else {
                    continue;
                };
                let production_source = mask_test_only_blocks(&source);
                let relative_path = path.strip_prefix(root).map(PathBuf::from).unwrap_or(path);
                if method_call_count(&production_source, method) > 0 {
                    call_sites.push(relative_path.clone());
                }
            }
        }
    }

    fn is_test_source_file(root: &Path, path: &Path) -> bool {
        let Ok(relative_path) = path.strip_prefix(root) else {
            return false;
        };
        let is_in_integration_tests = relative_path
            .components()
            .any(|component| component.as_os_str() == "tests");
        let is_test_harness = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| {
                stem == "tests"
                    || stem.ends_with("_test")
                    || stem.ends_with("_tests")
                    || stem.ends_with("_test_fixtures")
            });

        is_in_integration_tests || is_test_harness
    }

    fn method_call_count(source: &str, method: &str) -> usize {
        let needle = format!(".{method}");
        source
            .match_indices(&needle)
            .filter(|(offset, _)| {
                source[*offset + needle.len()..]
                    .trim_start()
                    .starts_with('(')
            })
            .count()
    }

    fn mask_test_only_blocks(source: &str) -> String {
        let mut masked = mask_comments_and_string_literals(source);
        let mut search_start = 0;

        while let Some(attribute_offset) = masked[search_start..].find("#[cfg(test)]") {
            let attribute_start = search_start + attribute_offset;
            let Some(body_start) = masked[attribute_start..].find('{') else {
                break;
            };
            let body_start = attribute_start + body_start;
            let Some(body_end) = matching_brace_end(&masked, body_start) else {
                break;
            };
            masked.replace_range(
                attribute_start..body_end,
                &" ".repeat(body_end - attribute_start),
            );
            search_start = body_end;
        }

        masked
    }

    fn matching_brace_end(source: &str, opening_brace: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (offset, byte) in source[opening_brace..].bytes().enumerate() {
            match byte {
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(opening_brace + offset + 1);
                    }
                }
                _ => {}
            }
        }
        None
    }

    // Mirrors the source-scan masking precedent in
    // crates/postretro/src/scripting/mod.rs. The caller-count gate must ignore
    // examples and unit fixtures as well as comments.
    fn mask_comments_and_string_literals(source: &str) -> String {
        let mut masked = String::with_capacity(source.len());
        let mut chars = source.char_indices().peekable();
        let mut block_comment_depth = 0usize;
        let mut in_line_comment = false;
        let mut in_string = false;
        let mut string_escape = false;
        let mut raw_string_hashes: Option<usize> = None;

        while let Some((index, ch)) = chars.next() {
            let next = chars.peek().map(|(_, next)| *next);

            if in_line_comment {
                if ch == '\n' {
                    in_line_comment = false;
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                continue;
            }

            if block_comment_depth > 0 {
                if ch == '/' && next == Some('*') {
                    block_comment_depth += 1;
                    push_masked_char(&mut masked, ch);
                    if let Some((_, next_ch)) = chars.next() {
                        push_masked_char(&mut masked, next_ch);
                    }
                } else if ch == '*' && next == Some('/') {
                    block_comment_depth -= 1;
                    push_masked_char(&mut masked, ch);
                    if let Some((_, next_ch)) = chars.next() {
                        push_masked_char(&mut masked, next_ch);
                    }
                } else if ch == '\n' {
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                continue;
            }

            if let Some(hash_count) = raw_string_hashes {
                if raw_string_closes(source, index, hash_count) {
                    raw_string_hashes = None;
                    push_masked_char(&mut masked, ch);
                    for _ in 0..hash_count {
                        if let Some((_, next_ch)) = chars.next() {
                            push_masked_char(&mut masked, next_ch);
                        }
                    }
                } else if ch == '\n' {
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                continue;
            }

            if in_string {
                if ch == '\n' {
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                if string_escape {
                    string_escape = false;
                } else if ch == '\\' {
                    string_escape = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }

            if ch == '/' && next == Some('/') {
                in_line_comment = true;
                push_masked_char(&mut masked, ch);
                if let Some((_, next_ch)) = chars.next() {
                    push_masked_char(&mut masked, next_ch);
                }
            } else if ch == '/' && next == Some('*') {
                block_comment_depth = 1;
                push_masked_char(&mut masked, ch);
                if let Some((_, next_ch)) = chars.next() {
                    push_masked_char(&mut masked, next_ch);
                }
            } else if let Some(hash_count) = raw_string_start(source, index) {
                raw_string_hashes = Some(hash_count);
                push_masked_char(&mut masked, ch);
                for _ in 0..hash_count {
                    if let Some((_, next_ch)) = chars.next() {
                        push_masked_char(&mut masked, next_ch);
                    }
                }
                if let Some((_, next_ch)) = chars.next() {
                    push_masked_char(&mut masked, next_ch);
                }
            } else if ch == '"' {
                in_string = true;
                string_escape = false;
                push_masked_char(&mut masked, ch);
            } else {
                masked.push(ch);
            }
        }

        masked
    }

    fn push_masked_char(masked: &mut String, ch: char) {
        for _ in 0..ch.len_utf8() {
            masked.push(' ');
        }
    }

    fn raw_string_start(source: &str, index: usize) -> Option<usize> {
        let rest = source.get(index..)?;
        let mut chars = rest.chars();
        if chars.next()? != 'r' {
            return None;
        }

        let mut hash_count = 0usize;
        for ch in chars {
            match ch {
                '#' => hash_count += 1,
                '"' => return Some(hash_count),
                _ => return None,
            }
        }
        None
    }

    fn raw_string_closes(source: &str, index: usize, hash_count: usize) -> bool {
        let Some(rest) = source.get(index..) else {
            return false;
        };
        rest.starts_with('"') && rest[1..].starts_with(&"#".repeat(hash_count))
    }
}
