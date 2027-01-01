// Settles player deaths and NPC deaths or corpse states after damage.
// See: context/lib/entity_model.md §7c (Life states and corpses)

use postretro_entities::components::health::{
    ContributorLedger, ContributorLedgerEntry, ContributorLedgerOverflow, HealthComponent,
    PendingKillCredit,
};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::registry::{ComponentKind, ComponentValue, EntityId, EntityRegistry};

/// Event name fired once when the player pawn's HP reaches zero. Latched by
/// `HealthComponent::death_handled` so a persisting zero-HP pawn never re-fires.
pub(crate) const PLAYER_DIED_EVENT: &str = "playerDied";

pub use postretro_entities::components::health::is_terminally_committed_to_removal;
pub(crate) use postretro_entities::components::health::{is_depleted, is_quiescent};

/// A damage target must carry Health, not be held with its level, and have no
/// terminal lifecycle commitment or inventory ownership. Declared player life
/// profiles supply damageability; all other targets retain the
/// positive-finite-health gate. Explicit script mutations use their existing
/// health chokepoint independently of this spatial target gate.
pub fn is_damage_target_eligible(registry: &EntityRegistry, entity: EntityId) -> bool {
    registry.npc_body(entity) == postretro_entities::NpcBody::Living
        && registry
            .get_component::<HealthComponent>(entity)
            .is_ok_and(|health| {
                crate::sim::player_life::pawn_capability(
                    registry,
                    entity,
                    postretro_foundation::Capability::Damageable,
                )
                .unwrap_or(!is_depleted(health))
            })
        && !registry.is_inventory_owned(entity)
        && !registry.is_held(entity)
        && !is_terminally_committed_to_removal(registry, entity)
}

pub fn shot_damage_eligible(registry: &EntityRegistry, entity: EntityId, projectile: bool) -> bool {
    if registry.rays_pass(entity)
        || registry.is_leaving_frame(entity)
        || registry.is_inventory_owned(entity)
    {
        return false;
    }
    if registry.npc_is_body(entity) {
        return registry.get_component::<HealthComponent>(entity).is_ok();
    }
    if projectile {
        return is_damage_target_eligible(registry, entity);
    }
    registry.get_component::<HealthComponent>(entity).is_ok()
        && !is_terminally_committed_to_removal(registry, entity)
}

pub(crate) fn splash_damage_eligible(registry: &EntityRegistry, entity: EntityId) -> bool {
    if registry.npc_is_body(entity) {
        return !registry.is_leaving_frame(entity)
            && !registry.npc_splash_pass(entity)
            && !registry.is_inventory_owned(entity)
            && !registry.is_held(entity)
            && registry.get_component::<HealthComponent>(entity).is_ok();
    }
    is_damage_target_eligible(registry, entity)
}

/// What one death sweep observed, returned to the caller because the sweep
/// cannot reach the event-dispatch path itself. Non-player kill credit stays on
/// `HealthComponent` until a deferred removal actually succeeds; only the
/// player branch still produces a zero-HP event here.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct DeathReport {
    /// Set once on the tick the player pawn first reaches zero HP. The
    /// `death_handled` latch guarantees later sweeps leave this `false`.
    pub(crate) player_died: bool,
    /// Contributor ledger captured when the player death latch flips. Present
    /// exactly when `player_died` is true.
    pub(crate) player_contributor_ledger: Option<ContributorLedgerSnapshot>,
}

/// Owned contributor facts handed to report consumers. Player credit is cloned
/// by this sweep; non-player credit is frozen at first-zero HP and converted
/// from the pending component state when deferred removal succeeds.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ContributorLedgerSnapshot {
    pub(crate) entries: Vec<ContributorLedgerEntry>,
    pub(crate) overflow: Option<ContributorLedgerOverflow>,
}

impl ContributorLedgerSnapshot {
    fn from_health(health: &HealthComponent) -> Self {
        Self::from_contributor_ledger(&health.contributor_ledger)
    }

    pub(crate) fn from_contributor_ledger(contributor_ledger: &ContributorLedger) -> Self {
        Self {
            entries: contributor_ledger.entries().to_vec(),
            overflow: contributor_ledger.overflow().cloned(),
        }
    }
}

/// Resolve depleted entities and NPCs whose life-state profile is a corpse.
/// Two-pass: collect ids under an immutable borrow, then mutate the registry.
///
/// - **Player**: latch zero HP and report `player_died` once.
/// - **NPC with life states**: settle only in a corpse state, at any HP.
/// - **Stateless NPC**: settle at zero HP.
/// - **Other non-player entities**: latch zero HP for removal consumers.
///
/// NPC settlement freezes pending kill credit here. The shared death wrapper
/// reports NPC progress; pending credit remains for removal consumers.
///
/// A held entity dies on no tick of the hold.
///
/// Frame ordering: runs in the game-logic stage after the weapon fire tick, so
/// damage applied this frame is resolved before render reads entity state.
pub(crate) fn sweep_deaths(registry: &mut EntityRegistry) -> DeathReport {
    // Pass 1: collect ids at zero HP under the immutable iterator borrow, which
    // must be dropped before the latch writes below.
    let mut dead: Vec<EntityId> = Vec::new();
    for (id, value) in registry.iter_with_kind(ComponentKind::Health) {
        let ComponentValue::Health(health) = value else {
            continue;
        };
        if registry.is_held(id) {
            continue;
        }
        // `<= 0.0`, not `== 0.0`: the contextual damage chokepoint floors HP at
        // exactly `0.0`, so today HP never goes negative or non-finite.
        // The guard defends against a future direct write that could: a negative
        // OR a NaN `current` (`NaN <= 0.0` is false, which would otherwise leave a
        // corrupt entity immortal).
        if is_depleted(health) || registry.npc_body(id) == postretro_entities::NpcBody::Corpse {
            dead.push(id);
        }
    }

    let mut report = DeathReport::default();

    // Pass 2: mutate. Player vs. non-player is decided by the PlayerMovement
    // component per entity_model.md ("a player by virtue of carrying
    // PlayerMovement").
    for id in dead {
        // Cancel activations only when the shared fire gate refuses this pawn.
        // Undeclared zero-HP pawns fail its HP fallback; declared pawns follow
        // their fire capability, so fire-enabled pawns can keep firing or
        // charging at zero HP across repeated sweeps.
        if !crate::weapon::pawn_gate::pawn_can_fire(registry, id) {
            cancel_owned_weapon_activations(registry, id);
        }
        let is_player = registry
            .has_component_kind(id, ComponentKind::PlayerMovement)
            .unwrap_or(false);

        if is_player {
            // Read the latch; skip if death was already reported on an earlier
            // tick so `playerDied` fires exactly once.
            let Ok(health) = registry.get_component::<HealthComponent>(id) else {
                continue;
            };
            if health.death_handled {
                continue;
            }
            let mut updated = health.clone();
            updated.death_handled = true;
            let ledger = ContributorLedgerSnapshot::from_health(&updated);
            let _ = registry.set_component(id, updated);
            // The death latch clears statuses (`scripting.md` §2).
            registry.clear_statuses(id);
            report.player_died = true;
            report.player_contributor_ledger = Some(ledger);
            continue;
        }

        // Life-state NPCs settle only in a corpse state. Stateless NPCs settle
        // at zero HP; the shared wrapper reports progress after this sweep.
        let is_brain = registry
            .has_component_kind(id, ComponentKind::Brain)
            .unwrap_or(false);
        if is_brain {
            if !registry.npc_is_dead(id) {
                continue;
            }
            let Ok(health) = registry.get_component::<HealthComponent>(id) else {
                continue;
            };
            if health.death_handled {
                // The settled state remains latched until removal or revival.
                continue;
            }
            let mut updated = health.clone();
            updated.death_handled = true;
            let tags = registry
                .get_tags(id)
                .map(|tags| tags.to_vec())
                .unwrap_or_default();
            updated.pending_kill_credit = Some(PendingKillCredit {
                tags,
                contributor_ledger: updated.contributor_ledger.clone(),
            });
            let _ = registry.set_component(id, updated);
            registry.clear_statuses(id);
            continue;
        }

        // Other zero-HP non-player entities keep pending credit for removal.
        let Ok(health) = registry.get_component::<HealthComponent>(id) else {
            continue;
        };
        if health.death_handled {
            continue;
        }
        let mut updated = health.clone();
        updated.death_handled = true;
        let tags = registry
            .get_tags(id)
            .map(|tags| tags.to_vec())
            .unwrap_or_default();
        updated.pending_kill_credit = Some(PendingKillCredit {
            tags,
            contributor_ledger: updated.contributor_ledger.clone(),
        });
        let _ = registry.set_component(id, updated);
        registry.clear_statuses(id);
    }

    report
}

pub(crate) fn cancel_owned_weapon_activations(registry: &mut EntityRegistry, pawn: EntityId) {
    let Ok(inventory) = registry.get_component::<Inventory>(pawn).cloned() else {
        return;
    };
    for (_, weapon) in inventory.carried() {
        if let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        {
            component.cancel_activation();
        }
    }
}

/// Cross-crate fixture seam for physics blocking tests.
#[cfg(feature = "test-support")]
pub fn sweep_deaths_for_test(registry: &mut EntityRegistry) {
    let _ = sweep_deaths(registry);
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::components::brain::attach_brain_graph;
    use postretro_entities::components::health::{
        ContributorLedgerRecord, DamageContext, DamageProducer, apply_damage_with_context,
        set_health_absolute,
    };
    use postretro_entities::components::player_movement::PlayerMovementComponent;
    use postretro_entities::registry::Transform;
    use postretro_foundation::DamagePayload;
    use postretro_scripting_core::data_descriptors::{
        AirParams, BehaviorActivityDescriptor, BehaviorGraphDescriptor, BehaviorGraphEnvelope,
        CapsuleParams, FallParams, GroundParams, HealthDescriptor, MotionVerb,
        PlayerMovementDescriptor, SlopeParams, SpeedParams,
    };

    /// Attach a Brain component, marking the entity as brain-bearing for the
    /// sweep. Mirrors `make_player`: the sweep branches on component *presence*.
    fn make_brain(registry: &mut EntityRegistry, id: EntityId) {
        let graph = BehaviorGraphDescriptor {
            ai: Default::default(),
            envelope: BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: "idle".to_string(),
                activities: std::collections::BTreeMap::from([(
                    "idle".to_string(),
                    BehaviorActivityDescriptor {
                        pose: None,
                        flinch_to: None,
                        staggered: false,
                        passes: None,
                        sound: None,
                        animation: Some("idle".to_string()),
                        motion: Some(MotionVerb::Hold),
                        action: None,
                        on_enter: None,
                        facing: None,
                        reposition: None,
                        attack_turn: None,
                        speed: None,
                        layers: std::collections::BTreeMap::new(),
                    },
                )]),
                transitions: std::collections::BTreeMap::new(),
            },
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks: Default::default(),
            engagement_radius: None,
            move_speed: 3.5,
        };
        attach_brain_graph(registry, id, std::sync::Arc::new(graph)).unwrap();
    }

    fn health(max: f32) -> HealthDescriptor {
        HealthDescriptor {
            max,
            hitbox: None,
            zone_multipliers: std::collections::HashMap::new(),
            ..Default::default()
        }
    }

    /// Spawn an entity carrying a Health component at the given current HP,
    /// optionally tagged. `current` is set after `from_descriptor` (which seeds
    /// current == max) so tests can place it directly at zero.
    fn spawn_health_entity(
        registry: &mut EntityRegistry,
        max: f32,
        current: f32,
        tags: &[&str],
    ) -> EntityId {
        let id = registry.spawn(Transform::default());
        let mut component = HealthComponent::from_descriptor(&health(max));
        component.current = current;
        registry.set_component(id, component).unwrap();
        if !tags.is_empty() {
            let owned: Vec<String> = tags.iter().map(|t| t.to_string()).collect();
            registry.set_tags(id, owned).unwrap();
        }
        id
    }

    fn record_contributor(
        registry: &mut EntityRegistry,
        id: EntityId,
        source_id: &str,
        damage: f32,
    ) {
        let mut health = registry
            .get_component::<HealthComponent>(id)
            .expect("health component should exist")
            .clone();
        health.record_contributor_damage(ContributorLedgerRecord::new(source_id, damage));
        registry.set_component(id, health).unwrap();
    }

    /// Attach a PlayerMovement component, marking the entity as the player pawn
    /// for the sweep's purposes. The sweep branches only on the component's
    /// *presence* (`entity_model.md`: "a player by virtue of carrying
    /// `PlayerMovement`"), so a minimal materialized descriptor suffices — the
    /// tuning values are never read here.
    fn make_player(registry: &mut EntityRegistry, id: EntityId) {
        let descriptor = PlayerMovementDescriptor {
            sounds: None,
            shared: SlopeParams::footing_only(45.0).into(),
            capsule: CapsuleParams {
                radius: 0.5,
                half_height: 0.9,
                eye_height: 0.7,
            },
            ground: GroundParams {
                speed: SpeedParams {
                    walk: 7.0,
                    run: 10.0,
                    crouch: 3.0,
                },
                accel: 60.0,
                step_height: 0.3,
                friction: GroundParams::DEFAULT_FRICTION,
                stop_speed: GroundParams::DEFAULT_STOP_SPEED,
            },
            air: AirParams {
                forward_steer: 1.0,
                accel: 10.0,
                max_control_speed: 10.0,
                bunny_hop: false,
                jumps: 1,
                jump_velocity: 6.0,
                climb_jump_cap: 6.0,
                jump_ceiling: 0.0,
            },
            fall: FallParams {
                terminal_velocity: 50.0,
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
        };
        registry
            .set_component(id, PlayerMovementComponent::from_descriptor(&descriptor))
            .unwrap();
    }

    #[test]
    fn held_world_participation_spatial_gate_preserves_explicit_health_mutation() {
        let mut registry = EntityRegistry::new();
        let holder = registry.spawn(Transform::default());
        let item = spawn_health_entity(&mut registry, 80.0, 37.0, &[]);
        let mut inventory = Inventory::default();
        inventory.wieldables[6] = Some(item);
        registry.set_component(holder, inventory).unwrap();
        assert!(!is_damage_target_eligible(&registry, item));
        assert!(
            !is_quiescent(&registry, item),
            "ownership is distinct from depletion"
        );
        apply_damage_with_context(
            &mut registry,
            item,
            &DamagePayload {
                amount: 7.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("script.explicit", DamageProducer::InTick),
        );
        assert!(
            (registry
                .get_component::<HealthComponent>(item)
                .unwrap()
                .current
                - 30.0)
                .abs()
                < f32::EPSILON
        );
        set_health_absolute(&mut registry, item, 45.0);
        assert!(
            (registry
                .get_component::<HealthComponent>(item)
                .unwrap()
                .current
                - 45.0)
                .abs()
                < f32::EPSILON
        );
        registry.remove_component::<Inventory>(holder).unwrap();
        assert!(is_damage_target_eligible(&registry, item));
    }

    // Production change this catches: a death sweep that settles what a level
    // holds still.
    #[test]
    fn a_held_entity_at_zero_health_dies_once_the_level_is_let_go() {
        let mut registry = EntityRegistry::new();
        let placed = spawn_health_entity(&mut registry, 100.0, 0.0, &[]);
        let settled = |registry: &EntityRegistry| {
            let health = registry.get_component::<HealthComponent>(placed).unwrap();
            health.death_handled && health.pending_kill_credit.is_some()
        };
        registry.hold_level();
        sweep_deaths(&mut registry);
        assert!(!settled(&registry));

        registry.release_level_hold();
        sweep_deaths(&mut registry);
        assert!(settled(&registry));
    }

    #[test]
    fn death_cancels_every_owned_activation_while_pawn_and_projectiles_persist() {
        use postretro_entities::components::projectile::ProjectileComponent;
        use postretro_entities::components::weapon::WeaponComponent;
        use postretro_entities::components::wieldable_state::WieldableState;
        use postretro_foundation::{
            ActivationCursor, ActivationLane, ActivationPhase, ActivationToken, WeaponDescriptor,
        };

        for player in [true, false] {
            let mut registry = EntityRegistry::new();
            let pawn = spawn_health_entity(&mut registry, 100.0, 0.0, &[]);
            if player {
                make_player(&mut registry, pawn);
            } else {
                make_brain(&mut registry, pawn);
            }
            let mut inventory = Inventory::default();
            let resources = [
                (serde_json::Value::Null, serde_json::Value::Null),
                (
                    serde_json::json!({ "resource": { "kind": "resource", "name": "rounds" }, "magazine": 10, "reserve": 0 }),
                    serde_json::Value::Null,
                ),
                (
                    serde_json::Value::Null,
                    serde_json::json!({ "perShot": 10, "overheatAt": 100, "coolPerSecond": 5 }),
                ),
                (
                    serde_json::json!({ "resource": { "kind": "resource", "name": "plasma" }, "costPerShot": 10 }),
                    serde_json::Value::Null,
                ),
            ];
            let mut expected = Vec::new();
            for (slot, (ammo, heat)) in resources.into_iter().enumerate() {
                let id = registry.spawn(Transform::default());
                inventory.wieldables[slot] = Some(id);
                let descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
                    "damage": 10, "range": 100, "resolution": "hitscan",
                    "primary": { "trigger": "press", "recoveryMs": 300, "steps": [{ "kind": "shot" }] },
                    "ammo": ammo,
                    "heat": heat,
                })).unwrap();
                let mut weapon =
                    WeaponComponent::from_descriptor_with_canonical(&descriptor, Some("ion"));
                weapon.magazine = 4;
                if let Some(heat) = weapon.heat.as_mut() {
                    heat.heat = 100.0;
                    heat.overheated = true;
                    heat.idle_ms = 12.0;
                }
                let charging = slot % 2 == 0;
                let cursor = ActivationCursor {
                    token: ActivationToken {
                        start_tick: 12,
                        lane: ActivationLane::Secondary,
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
                    step: 2,
                    ordinal: 1,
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
                weapon.cooldown_remaining_ms = 87.0;
                registry.set_component(id, weapon.clone()).unwrap();
                weapon.state = WieldableState::Idle;
                expected.push((id, weapon, cursor));
            }
            registry.set_component(pawn, inventory.clone()).unwrap();
            let projectile = registry.spawn(Transform::default());
            let snapshot: ProjectileComponent = serde_json::from_value(serde_json::json!({
                "direction": [0.0, 0.0, -1.0], "speed": 30.0, "radius": 0.2,
                "remaining_range": 45.0, "remaining_lifetime": 2.0, "damage": 100.0,
                "credit_source": "ion", "owner_pawn": pawn,
                "owner_weapon": inventory.active_wieldable().unwrap(),
                "spawned": false, "source_weapon": "ion",
            }))
            .unwrap();
            registry
                .set_component(projectile, snapshot.clone())
                .unwrap();

            assert_eq!(sweep_deaths(&mut registry).player_died, player);

            assert!(registry.exists(pawn));
            assert_eq!(
                registry.get_component::<Inventory>(pawn).unwrap(),
                &inventory
            );
            for (id, weapon, _) in &expected {
                assert_eq!(
                    registry.get_component::<WeaponComponent>(*id).unwrap(),
                    weapon
                );
            }
            assert_eq!(
                registry
                    .get_component::<ProjectileComponent>(projectile)
                    .unwrap(),
                &snapshot
            );

            // A restore into a corpse cannot bypass cleanup behind the report latch.
            let (id, weapon, cursor) = &expected[0];
            let mut restored = weapon.clone();
            restored.state = WieldableState::Charging(*cursor);
            registry.set_component(*id, restored).unwrap();
            assert_eq!(sweep_deaths(&mut registry), DeathReport::default());
            assert_eq!(
                registry.get_component::<WeaponComponent>(*id).unwrap(),
                weapon
            );
        }
    }

    #[test]
    fn nonplayer_at_zero_persists_latches_and_freezes_credit_without_a_report() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 50.0, 0.0, &["reactorMonster", "wave1"]);
        record_contributor(&mut reg, id, "weapon.test", 50.0);

        let report = sweep_deaths(&mut reg);

        assert!(
            reg.exists(id),
            "zero HP alone must not despawn a non-player"
        );
        assert!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled,
            "a persisting non-player must latch after its first zero-HP sweep"
        );
        assert_eq!(
            report,
            DeathReport::default(),
            "zero HP emits no kill report"
        );
        let credit = reg
            .get_component::<HealthComponent>(id)
            .unwrap()
            .pending_kill_credit
            .as_ref()
            .expect("first zero-HP latch freezes pending credit");
        assert_eq!(
            credit.tags,
            vec!["reactorMonster".to_string(), "wave1".to_string()]
        );
        assert_eq!(credit.contributor_ledger.entries().len(), 1);
        assert_eq!(
            credit.contributor_ledger.entries()[0].source_id,
            "weapon.test"
        );
        assert_eq!(
            credit.contributor_ledger.entries()[0].accumulated_damage,
            50.0
        );

        assert_eq!(
            sweep_deaths(&mut reg),
            DeathReport::default(),
            "the latch must suppress repeated reports while the entity persists",
        );
    }

    #[test]
    fn entity_above_zero_is_untouched() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 100.0, 1.0, &["mob"]);

        let report = sweep_deaths(&mut reg);

        assert!(reg.exists(id), "living entity must not be despawned");
        assert_eq!(report, DeathReport::default());
    }

    #[test]
    fn player_at_zero_is_not_despawned_and_reports_player_died_once() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 100.0, 0.0, &[]);
        record_contributor(&mut reg, id, "enemy.attack", 100.0);
        make_player(&mut reg, id);

        let first = sweep_deaths(&mut reg);
        assert!(reg.exists(id), "player pawn must never despawn from damage");
        assert!(first.player_died, "first zero-HP sweep reports playerDied");
        assert!(
            first.player_contributor_ledger.is_some(),
            "player death report captures the player's contributor ledger"
        );
        let player_ledger = first
            .player_contributor_ledger
            .as_ref()
            .expect("player contributor ledger");
        assert_eq!(player_ledger.entries.len(), 1);
        assert_eq!(player_ledger.entries[0].source_id, "enemy.attack");
        assert_eq!(player_ledger.entries[0].accumulated_damage, 100.0);
        assert!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled,
            "death_handled latch must be set after reporting"
        );

        // Second sweep with HP still at zero must report nothing (latch holds).
        let second = sweep_deaths(&mut reg);
        assert_eq!(
            second,
            DeathReport::default(),
            "latched player death must not re-report on a later sweep"
        );
        assert!(reg.exists(id));
    }

    #[test]
    fn zero_health_write_preserves_player_died_one_shot_latch() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 100.0, 0.0, &[]);
        make_player(&mut reg, id);

        assert!(sweep_deaths(&mut reg).player_died);
        set_health_absolute(&mut reg, id, 0.0);

        assert_eq!(
            sweep_deaths(&mut reg),
            DeathReport::default(),
            "setHealth(0) must not re-arm playerDied",
        );
        assert!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled
        );
    }

    #[test]
    fn multiple_dead_nonplayers_all_latch_without_a_report() {
        let mut reg = EntityRegistry::new();
        let a = spawn_health_entity(&mut reg, 10.0, 0.0, &["a"]);
        let b = spawn_health_entity(&mut reg, 10.0, 0.0, &["b"]);
        record_contributor(&mut reg, a, "source.a", 10.0);
        record_contributor(&mut reg, b, "source.b", 10.0);
        // A survivor to prove the sweep is selective.
        let alive = spawn_health_entity(&mut reg, 10.0, 5.0, &["c"]);

        let report = sweep_deaths(&mut reg);

        assert!(reg.exists(a));
        assert!(reg.exists(b));
        assert!(reg.exists(alive));
        assert!(!report.player_died);
        assert_eq!(report, DeathReport::default());
        for (id, tag, source) in [(a, "a", "source.a"), (b, "b", "source.b")] {
            let credit = reg
                .get_component::<HealthComponent>(id)
                .unwrap()
                .pending_kill_credit
                .as_ref()
                .expect("zero-HP non-player freezes credit");
            assert_eq!(credit.tags, vec![tag.to_string()]);
            assert_eq!(credit.contributor_ledger.entries()[0].source_id, source);
        }
    }

    #[test]
    fn untagged_dead_nonplayer_freezes_empty_tag_credit_without_a_report() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 10.0, 0.0, &[]);

        let report = sweep_deaths(&mut reg);

        assert!(reg.exists(id));
        assert!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled
        );
        assert_eq!(report, DeathReport::default());
        let credit = reg
            .get_component::<HealthComponent>(id)
            .unwrap()
            .pending_kill_credit
            .as_ref()
            .expect("zero-HP non-player freezes credit");
        assert!(credit.tags.is_empty());
        assert!(credit.contributor_ledger.entries().is_empty());
        assert!(credit.contributor_ledger.overflow().is_none());
    }

    #[test]
    fn brain_at_zero_latches_freezes_credit_and_stops_late_ledger_recording() {
        // A brain-bearing enemy at zero HP latches its credit but reports only
        // after an authored deferred despawn actually removes it.
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 30.0, 0.0, &["grunt", "wave1"]);
        record_contributor(&mut reg, id, "weapon.before-latch", 30.0);
        make_brain(&mut reg, id);

        let first = sweep_deaths(&mut reg);
        assert!(
            reg.exists(id),
            "a brain enemy is not despawned by the sweep"
        );
        assert_eq!(first, DeathReport::default());
        let credit = reg
            .get_component::<HealthComponent>(id)
            .unwrap()
            .pending_kill_credit
            .as_ref()
            .expect("zero-HP brain freezes credit");
        assert_eq!(credit.tags, vec!["grunt".to_string(), "wave1".to_string()]);
        assert_eq!(
            credit.contributor_ledger.entries()[0].source_id,
            "weapon.before-latch"
        );
        assert!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled,
            "the death_handled latch must be set when the sweep freezes credit"
        );

        apply_damage_with_context(
            &mut reg,
            id,
            &DamagePayload {
                amount: 5.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("script.after-latch", DamageProducer::InTick),
        );
        let latched_health = reg.get_component::<HealthComponent>(id).unwrap();
        assert_eq!(
            latched_health.contributor_ledger.entries().len(),
            1,
            "death-latched brain must not accumulate later damage"
        );
        assert!(
            latched_health
                .contributor_ledger
                .recorded_damage_by_source("script.after-latch")
                .is_none()
        );

        // The enemy persists at zero HP. A later sweep must NOT re-latch or
        // re-freeze credit (latch holds).
        let second = sweep_deaths(&mut reg);
        assert_eq!(
            second,
            DeathReport::default(),
            "a latched brain must not re-latch or re-freeze credit on a later sweep"
        );
        assert!(reg.exists(id), "still awaiting an authored despawn");
    }

    // Regression: a second impact before the later sweep could overwrite the
    // first-zero-HP contributor set.
    #[test]
    fn two_impacts_before_sweep_latch_only_the_lethal_hit_credit() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 10.0, 10.0, &["grunt"]);

        apply_damage_with_context(
            &mut reg,
            id,
            &DamagePayload {
                amount: 10.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("weapon.lethal", DamageProducer::InTick),
        );
        apply_damage_with_context(
            &mut reg,
            id,
            &DamagePayload {
                amount: 25.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("weapon.corpse-hit", DamageProducer::InTick),
        );

        let report = sweep_deaths(&mut reg);

        assert_eq!(report, DeathReport::default());
        let health = reg.get_component::<HealthComponent>(id).unwrap();
        assert!(health.death_handled);
        let credit = health
            .pending_kill_credit
            .as_ref()
            .expect("the sweep latches pending credit once");
        assert_eq!(credit.tags, vec!["grunt".to_string()]);
        assert_eq!(credit.contributor_ledger.entries().len(), 1);
        assert_eq!(
            credit.contributor_ledger.entries()[0].source_id,
            "weapon.lethal"
        );
        assert_eq!(credit.contributor_ledger.entries()[0].hit_count, 1);
        assert!(
            credit
                .contributor_ledger
                .recorded_damage_by_source("weapon.corpse-hit")
                .is_none()
        );

        assert_eq!(sweep_deaths(&mut reg), DeathReport::default());
        let credit_after_second_sweep = reg
            .get_component::<HealthComponent>(id)
            .unwrap()
            .pending_kill_credit
            .as_ref()
            .unwrap();
        assert_eq!(
            credit_after_second_sweep.contributor_ledger.entries().len(),
            1
        );
    }

    #[test]
    fn two_brain_kills_latch_each_credit_once_without_reports() {
        let mut reg = EntityRegistry::new();
        let a = spawn_health_entity(&mut reg, 30.0, 0.0, &["grunt"]);
        make_brain(&mut reg, a);
        let b = spawn_health_entity(&mut reg, 30.0, 0.0, &["grunt"]);
        make_brain(&mut reg, b);

        let report = sweep_deaths(&mut reg);
        assert_eq!(report, DeathReport::default());
        for id in [a, b] {
            assert_eq!(
                reg.get_component::<HealthComponent>(id)
                    .unwrap()
                    .pending_kill_credit
                    .as_ref()
                    .expect("zero-HP brain freezes credit")
                    .tags,
                vec!["grunt".to_string()]
            );
        }

        let second = sweep_deaths(&mut reg);
        assert_eq!(
            second,
            DeathReport::default(),
            "latched brain kills must not re-report on a later sweep",
        );
    }

    #[test]
    fn nonbrain_nonplayer_persists_and_latches() {
        // An entity with neither PlayerMovement nor Brain has the same one-shot
        // latch behavior as a brain and awaits an authored despawn.
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 10.0, 0.0, &["barrel"]);

        let report = sweep_deaths(&mut reg);

        assert!(reg.exists(id), "plain non-player persists at zero HP");
        assert!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled,
            "plain non-player latches its first zero-HP sweep",
        );
        assert_eq!(report, DeathReport::default());
        assert_eq!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .pending_kill_credit
                .as_ref()
                .expect("zero-HP non-player freezes credit")
                .tags,
            vec!["barrel".to_string()]
        );
    }

    #[test]
    fn non_finite_hp_is_treated_as_dead_by_the_sweep() {
        // Defensive: a corrupt NaN `current` (`NaN <= 0.0` is false on its own)
        // must not leave an entity immortal — the sweep's finiteness guard
        // collects it as dead.
        let mut reg = EntityRegistry::new();
        let id = spawn_health_entity(&mut reg, 10.0, f32::NAN, &["barrel"]);

        let report = sweep_deaths(&mut reg);

        assert!(reg.exists(id), "a NaN-HP entity is latched but not removed");
        assert!(
            reg.get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled
        );
        assert_eq!(report, DeathReport::default());
    }
    fn equipment_test_life_states() -> postretro_entities::LifeStatesDescriptor {
        use postretro_entities::{LifeStatesDescriptor, NpcBody, NpcLifeStateProfile};
        use std::collections::BTreeMap;
        use std::sync::Arc;
        LifeStatesDescriptor {
            initial: "living".into(),
            states: BTreeMap::new(),
            rejoin: BTreeMap::new(),
            npc_states: Arc::new(BTreeMap::from([
                ("living".into(), NpcLifeStateProfile::default()),
                (
                    "down".into(),
                    NpcLifeStateProfile {
                        body: NpcBody::Down,
                        ..Default::default()
                    },
                ),
                (
                    "corpse".into(),
                    NpcLifeStateProfile {
                        body: NpcBody::Corpse,
                        ..Default::default()
                    },
                ),
            ])),
            state_ids: Arc::new(BTreeMap::from([
                ("living".into(), 0),
                ("down".into(), 1),
                ("corpse".into(), 2),
            ])),
            table_revision: 1,
        }
    }

    #[test]
    fn npc_equipment_settled_death_waits_for_stateless_sweep() {
        let mut registry = EntityRegistry::new();
        let actor = spawn_health_entity(&mut registry, 100.0, 0.0, &[]);
        make_brain(&mut registry, actor);
        assert!(registry.npc_is_dead(actor));
        assert!(!registry.npc_death_has_settled(actor));
        sweep_deaths(&mut registry);
        assert!(registry.npc_death_has_settled(actor));
        assert!(registry.exists(actor));
        sweep_deaths(&mut registry);
        assert!(registry.npc_death_has_settled(actor));
    }

    #[test]
    fn npc_equipment_settled_death_preserves_living_zero_and_down_then_clears_on_raise() {
        let mut registry = EntityRegistry::new();
        let actor = spawn_health_entity(&mut registry, 100.0, 0.0, &[]);
        make_brain(&mut registry, actor);
        registry.bind_npc_life_states(actor, Some(&equipment_test_life_states()), None);
        sweep_deaths(&mut registry);
        assert!(
            !registry.npc_death_has_settled(actor),
            "zero health awaits policy"
        );
        assert!(registry.enter_npc_life_state(actor, "down"));
        sweep_deaths(&mut registry);
        assert!(!registry.npc_death_has_settled(actor), "down never settles");
        assert!(registry.enter_npc_life_state(actor, "corpse"));
        assert!(
            !registry.npc_death_has_settled(actor),
            "the corpse awaits the sweep"
        );
        sweep_deaths(&mut registry);
        assert!(registry.npc_death_has_settled(actor));
        assert!(registry.enter_npc_life_state(actor, "living"));
        assert!(!registry.npc_death_has_settled(actor));
        assert!(
            !registry
                .get_component::<HealthComponent>(actor)
                .unwrap()
                .death_handled
        );
        sweep_deaths(&mut registry);
        assert!(
            !registry.npc_death_has_settled(actor),
            "raised living zero still awaits policy"
        );
    }

    #[test]
    fn npc_equipment_settled_death_sweeps_positive_health_corpses_and_excludes_players() {
        let mut registry = EntityRegistry::new();
        let actor = spawn_health_entity(&mut registry, 100.0, 100.0, &[]);
        make_brain(&mut registry, actor);
        registry.bind_npc_life_states(actor, Some(&equipment_test_life_states()), None);
        assert!(registry.enter_npc_life_state(actor, "corpse"));
        assert!(!registry.npc_death_has_settled(actor));
        let player = spawn_health_entity(&mut registry, 100.0, 0.0, &[]);
        make_brain(&mut registry, player);
        make_player(&mut registry, player);
        sweep_deaths(&mut registry);
        assert!(registry.npc_death_has_settled(actor));
        assert_eq!(
            registry
                .get_component::<HealthComponent>(actor)
                .unwrap()
                .current,
            100.0
        );
        assert!(
            registry
                .get_component::<HealthComponent>(player)
                .unwrap()
                .death_handled
        );
        assert!(!registry.npc_death_has_settled(player));
    }

    #[test]
    fn npc_equipment_settled_death_without_health_follows_explicit_corpse_state() {
        let mut registry = EntityRegistry::new();
        let actor = registry.spawn(Transform::default());
        make_brain(&mut registry, actor);
        registry.bind_npc_life_states(actor, Some(&equipment_test_life_states()), None);
        assert!(!registry.npc_death_has_settled(actor));
        assert!(registry.enter_npc_life_state(actor, "corpse"));
        sweep_deaths(&mut registry);
        assert!(registry.npc_death_has_settled(actor));
        assert!(registry.enter_npc_life_state(actor, "down"));
        assert!(!registry.npc_death_has_settled(actor));
    }
}
