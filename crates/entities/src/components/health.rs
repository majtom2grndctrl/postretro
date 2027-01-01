// Health component: descriptor-authored hit points plus the damage chokepoint.
// Spawn and hot reload set `max` and the optional hitbox; `current` is live HP
// that damage mutates and a later death sweep resolves. Health is the last
// pool a hit reaches: any defense layers on the entity drain first.
//
// See: context/lib/entity_model.md §2 (Health component), §7 (Collision / hit targeting)

use std::collections::HashMap;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::ComponentKind;
use crate::components::allegiance::AllegianceStamp;
use crate::components::deferred_effect::{DeferredEffectComponent, DeferredEffectKind};
use crate::data_descriptors::HealthDescriptor;
use crate::registry::{EntityId, EntityRegistry};
use postretro_foundation::DamagePayload;
use postretro_foundation::defense::DrainOutcome;

/// One world-aligned AABB hitbox, fixed per archetype. Health-bearing entities
/// are valid hitscan and swept-projectile targets when they carry this hitbox
/// or use a zone-bearing skinned model. `offset` shifts the box center from the
/// entity's `Transform.position`; entity rotation is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hitbox {
    pub half_extents: Vec3,
    pub offset: Vec3,
}

/// Which way a hit met its contact point.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HitFacing {
    /// Away from what was struck; zero where the producer knows none.
    pub normal: Vec3,
    /// The unit way the shot was flying; zero for a hit that was no shot.
    pub direction: Vec3,
}

/// Attribution facts that travel beside a [`DamagePayload`] at the health
/// chokepoint. The foundation-owned payload carries hit effects; entity
/// identity stays here in `postretro-entities`.
#[derive(Debug, Clone, PartialEq)]
pub struct DamageContext {
    pub source_id: String,
    pub attacker: Option<EntityId>,
    pub weapon: Option<EntityId>,
    pub zone: Option<String>,
    /// Identifies which engine arm reached the common damage chokepoint. This
    /// is evaluator-only data, never an IR input or command-target token.
    pub producer: DamageProducer,
    /// World-space contact point (engine coordinates, no offset applied) when
    /// the producer has one. Splash, script and crush damage leave it
    /// `None`. Evaluator-only data, like `producer`.
    pub point: Option<Vec3>,
    /// Which way the hit met `point`. Evaluator-only data, like `producer`.
    pub facing: HitFacing,
    /// The attacker's life counter when its shot was fired, for a shot that
    /// lands later (a projectile, its splash, a remote declaration). A shot
    /// fired before its pawn's latest respawn touches no NPC's awareness
    /// meter, attacker ledger or damage bearing. `None`: the hit lands as it is fired.
    pub attacker_life: Option<u32>,
    /// The registered status this hit is a tick of, `None` for any other hit.
    /// Evaluator-only data: `impact.status(h)` reads it.
    pub status: Option<u16>,
    /// The friendly-fire row's damage scale for this hit, 1 when no row
    /// applies. It scales every pool's drain as a type multiplier does; at 0
    /// nothing drains, so no layer's last-hit stamp moves.
    pub damage_scale: f32,
    /// Whether this hit registers: the contributor ledger, damage perception
    /// and impact dispatch. `false` still drains layers and health.
    pub registers: bool,
    /// The hit's allegiance stamp, which a status its impact applies inherits.
    /// `None` for a hit with no attacker or an unaligned one.
    pub stamp: Option<AllegianceStamp>,
}

impl DamageContext {
    pub fn new(source_id: impl Into<String>, producer: DamageProducer) -> Self {
        Self {
            source_id: source_id.into(),
            attacker: None,
            weapon: None,
            zone: None,
            producer,
            point: None,
            facing: HitFacing::default(),
            attacker_life: None,
            status: None,
            damage_scale: 1.0,
            registers: true,
            stamp: None,
        }
    }
}

/// The engine arm that applied a damage payload at the health chokepoint.
///
/// Impact policies evaluate hits from both the in-tick and app-drain arms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageProducer {
    InTick,
    AppDrain,
}

pub use super::contributor_ledger::{
    CONTRIBUTOR_LEDGER_CAPACITY, ContributorLedger, ContributorLedgerEntry,
    ContributorLedgerOverflow, ContributorLedgerRecord, PendingKillCredit,
};
pub use super::impact_dispatch::{
    IMPACT_ABSORBED_INPUT, IMPACT_AMOUNT_INPUT, IMPACT_BROKE_INPUT, IMPACT_DAMAGE_SCALE_INPUT,
    IMPACT_DISPATCH_INPUTS, IMPACT_HEALTH_AFTER_INPUT, IMPACT_HEALTH_BEFORE_INPUT,
    IMPACT_MAX_HEALTH_INPUT, IMPACT_RAW_INPUT, IMPACT_SOURCE_TOKEN, IMPACT_STATUS_INPUT_PREFIX,
    IMPACT_TARGET_TOKEN, IMPACT_TYPE_INPUT_PREFIX, ImpactDispatch,
};

/// Pending spawn / carry / join-seed initialization for [`HealthComponent`]
/// when `health.max` is an expression (P7).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum HealthPendingSettle {
    #[default]
    None,
    Fill,
    IfFull,
    Restore {
        carried: f32,
        warn_on_clamp: bool,
    },
}

// Not `Copy`: `zone_multipliers` carries a heap-backed `HashMap`, so
// `HealthComponent` clones rather than copies. (`max`/`current`/`hitbox` stay
// scalar; the map is the sole heap field.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthComponent {
    pub max: f32,
    pub current: f32,
    pub hitbox: Option<Hitbox>,
    /// One-shot latch set when a player's health first reaches zero or an NPC's
    /// death settles. Corpse state can also set it at positive HP. It makes
    /// `playerDied` one-shot for players and freezes non-player kill credit.
    /// Positive absolute health clears it for players and non-corpse NPCs;
    /// leaving corpse status through an NPC state change governs re-arming for
    /// a corpse.
    #[serde(default)]
    pub death_handled: bool,
    /// Transient non-player credit frozen with `death_handled`. The deferred
    /// frame-end removal pass reads it before destruction; direct despawns drop
    /// it silently. Skipped for serde like the live contributor ledger.
    #[serde(skip)]
    pub pending_kill_credit: Option<PendingKillCredit>,
    /// Per-skeletal-zone damage multipliers, tag → factor, materialized from the
    /// descriptor. The damage site scales the payload by `zone_multipliers[tag]`
    /// for the struck zone (absent zone OR absent entry ⇒ `1.0`). Reseeded on
    /// hot reload so multiplier edits land on live entities without respawn.
    #[serde(default)]
    pub zone_multipliers: HashMap<String, f32>,
    /// Transient per-target combat attribution. Skipped for serde so component
    /// serialization and future replication snapshots do not accidentally
    /// persist combat history; despawn/level reload clear it by dropping this
    /// component.
    #[serde(skip)]
    pub contributor_ledger: ContributorLedger,
}

impl HealthComponent {
    /// Materialize from a descriptor at spawn. `current` initializes to `max`.
    pub fn from_descriptor(desc: &HealthDescriptor) -> Self {
        Self {
            max: desc.max,
            current: desc.max,
            hitbox: desc.hitbox.as_ref().map(|h| Hitbox {
                half_extents: Vec3::from_array(h.half_extents),
                offset: Vec3::from_array(h.offset.unwrap_or([0.0, 0.0, 0.0])),
            }),
            death_handled: false,
            pending_kill_credit: None,
            zone_multipliers: desc.zone_multipliers.clone(),
            contributor_ledger: ContributorLedger::default(),
        }
    }

    /// Hot-reload refresh: `max`, `hitbox`, and `zone_multipliers` reseed from
    /// the new descriptor; `current` clamps to a literal new max so an authored
    /// max reduction cannot leave HP above the cap (an expression `max` keeps
    /// its last evaluated `self.max` until [`DefenseParameterSource`] evaluates
    /// it). `death_handled` and its frozen pending kill credit are live state
    /// and are preserved.
    pub fn refresh_from_descriptor(&mut self, desc: &HealthDescriptor) {
        if desc.max_expr.is_none() {
            self.max = desc.max;
            self.current = self.current.min(desc.max);
        }
        self.hitbox = desc.hitbox.as_ref().map(|h| Hitbox {
            half_extents: Vec3::from_array(h.half_extents),
            offset: Vec3::from_array(h.offset.unwrap_or([0.0, 0.0, 0.0])),
        });
        self.zone_multipliers = desc.zone_multipliers.clone();
    }

    /// Apply a newly evaluated `max` (`>= 1.0`): a rise heals nobody, and a
    /// drop lowers `current` to `self.max` directly without dealing damage or
    /// firing death events (`items.md` §1, AC 14).
    pub fn apply_evaluated_max(&mut self, new_max: f32) {
        let clamped_max = if new_max.is_finite() {
            new_max.max(1.0)
        } else {
            self.max.max(1.0)
        };
        self.max = clamped_max;
        if self.current > self.max {
            self.current = self.max;
        }
    }

    pub fn settle_with_pending(&mut self, entity: EntityId, pending: HealthPendingSettle) {
        match pending {
            HealthPendingSettle::Fill => {
                self.current = self.max;
            }
            HealthPendingSettle::Restore {
                carried,
                warn_on_clamp,
            } => {
                if carried > self.max && warn_on_clamp {
                    log::warn!(
                        "[State] entity {entity}: clamped carried health from {carried} to the player's maximum {}",
                        self.max
                    );
                }
                self.current = carried.clamp(0.0, self.max);
            }
            HealthPendingSettle::None | HealthPendingSettle::IfFull => {
                if self.current > self.max {
                    self.current = self.max;
                }
            }
        }
    }

    /// Apply an absolute health value from an impact effect.
    ///
    /// This is intentionally distinct from damage: it emits no impact dispatch
    /// and does not touch contributor attribution. Non-finite values resolve to
    /// the nearest bound so `current` remains within the component's valid
    /// `[0, max]` range.
    pub fn set_current_absolute(&mut self, value: f32) {
        self.current = if value.is_nan() {
            0.0
        } else {
            value.clamp(0.0, self.max)
        };
    }

    pub fn record_contributor_damage(&mut self, record: ContributorLedgerRecord) {
        self.contributor_ledger.record(record);
    }
}

/// Evaluate `id`'s `health.max` expression now and settle any pending spawn/carry
/// initialization (P7).
pub fn settle_health_now(
    registry: &mut EntityRegistry,
    id: EntityId,
    prepare: impl FnOnce(&mut HealthPendingSettle),
) {
    let Ok(component) = registry.get_component::<HealthComponent>(id) else {
        return;
    };
    let mut component = component.clone();
    let mut pending = registry.health_pending_settle(id);
    prepare(&mut pending);
    if pending == HealthPendingSettle::IfFull {
        pending = if component.current >= component.max {
            HealthPendingSettle::Fill
        } else {
            HealthPendingSettle::None
        };
    }
    let descriptor_name = registry
        .get_component::<crate::provenance::DescriptorProvenance>(id)
        .ok()
        .map(|p| p.canonical_name.clone());
    let source = registry.defense_parameters().cloned();
    let has_dynamic_max = match (&source, descriptor_name.as_deref()) {
        (Some(source), Some(descriptor)) => {
            let mut evaluated_max = component.max;
            source.evaluate_health_max(registry, id, descriptor, &mut evaluated_max, None);
            component.apply_evaluated_max(evaluated_max);
            source.has_dynamic_health_max(descriptor)
        }
        _ => false,
    };
    let is_unseated_player = matches!(
        registry.has_component_kind(id, ComponentKind::PlayerMovement),
        Ok(true)
    ) && registry.seat_for_pawn(id).is_none();
    if is_unseated_player && has_dynamic_max {
        match pending {
            HealthPendingSettle::Fill => component.current = component.max,
            HealthPendingSettle::Restore { carried, .. } => {
                component.current = carried.clamp(0.0, component.max);
            }
            HealthPendingSettle::None | HealthPendingSettle::IfFull => {}
        }
        registry.set_health_pending_settle(id, pending);
    } else {
        component.settle_with_pending(id, pending);
        registry.set_health_pending_settle(id, HealthPendingSettle::None);
    }
    let _ = registry.set_component(id, component);
}

/// A seat just bound `pawn`: evaluate `health.max` with the seat's per-owner
/// store values now (P7).
pub fn settle_health_on_seat_bind(registry: &mut EntityRegistry, pawn: EntityId) {
    settle_health_now(registry, pawn, |pending| {
        if *pending == HealthPendingSettle::None {
            *pending = HealthPendingSettle::IfFull;
        }
    });
}

/// Evaluate `pawn`'s `health.max` expression right before respawn chooses its
/// restored HP (AC 14, P7).
pub fn evaluate_health_max_on_respawn(registry: &mut EntityRegistry, pawn: EntityId) {
    settle_health_now(registry, pawn, |pending| {
        *pending = HealthPendingSettle::None;
    });
}

/// Locate the local player pawn and return it paired with its live `Health`
/// component, when both are present. The registry marker wins; older
/// fixtures/maps with no marker fall back to the first entity carrying
/// `PlayerMovement` that no other seat owns.
/// `None` when there is no resolved pawn or it carries no `Health` component.
/// Note: when the registry marker resolves a pawn that carries `PlayerMovement`
/// but lacks `Health`, this function returns `None` immediately — it does NOT
/// fall through to the legacy `PlayerMovement` iteration. The early return is
/// intentional: the marker is authoritative, so a different pawn is not
/// substituted when the marked pawn simply has no health component.
///
/// Shared by the `player.health` slot-range producers: the level-install path
/// (attaching `[0, max]` at materialization) and the hot-reload range-follow
/// hook both resolve the pawn the same way.
pub fn pawn_with_health(registry: &EntityRegistry) -> Option<(EntityId, HealthComponent)> {
    let pawn = registry.local_player_movement_pawn()?;
    registry
        .get_component::<HealthComponent>(pawn)
        .ok()
        .map(|health| (pawn, health.clone()))
}

/// The damage chokepoint every producer routes through. The payload's `amount`
/// is raw damage: it drains the entity's defense layers in order, then health,
/// and current HP floors at zero. Each pool's multiplier is its damage-type
/// matrix entry times that pool's own resist for the hit's type (a payload with
/// no type deals the mod's default type, or ×1 everywhere when there is none),
/// times the context's `damage_scale`. A layer takes raw × multiplier; when
/// that empties it, only the raw it could not absorb spills to the next pool,
/// and health takes the raw remainder times its multiplier.
///
/// A hit at `damage_scale` 0 drains nothing and, when it registers, only
/// publishes its impact dispatch. A hit that does not register drains but
/// skips the contributor ledger, damage perception and impact dispatch.
/// Returns whether the hit landed: it drained at a positive scale, or
/// published a dispatch-only hit. Non-positive/non-finite raw amounts, stale
/// entities, entities without `Health`, and held ones
/// ([`EntityRegistry::is_held`]) are no-ops.
///
/// Damage arrives only as a [`DamagePayload`] (never a bare scalar); spatial
/// info rides beside the payload, never inside it.
pub fn apply_damage_with_context(
    registry: &mut EntityRegistry,
    id: EntityId,
    payload: &DamagePayload,
    context: DamageContext,
) -> bool {
    // The gate reads raw, before the row's scale: a hit a layer fully absorbs,
    // a ×0 pool blocks, or a registered hit a row scales to 0, still lands,
    // dealing 0 points.
    let raw = payload.amount;
    if !raw.is_finite() || raw <= 0.0 {
        return false;
    }
    let drains = context.damage_scale > 0.0;
    if !drains && !context.registers {
        return false;
    }
    if registry.is_held(id) {
        return false;
    }
    let Ok(health) = registry.get_component::<HealthComponent>(id) else {
        return false;
    };
    let mut updated = health.clone();
    let health_before = updated.current;
    let max_health = updated.max;
    let target_was_live =
        !updated.death_handled && health_before.is_finite() && health_before > 0.0;
    let (drain, damage_type) = if drains {
        super::defense_layers::drain_hit(
            registry,
            id,
            raw,
            context.damage_scale,
            payload.damage_type,
        )
    } else {
        let damage_type = registry
            .defense_vocabulary()
            .dealt_type_index(payload.damage_type);
        (
            DrainOutcome {
                raw,
                ..DrainOutcome::default()
            },
            damage_type,
        )
    };
    let health_after = health_before - drain.health_loss;
    if drains {
        updated.current = health_after.max(0.0);
        // The sweep owns the death latch and report timing, but attribution
        // must stop at the lethal transition itself. Multiple impacts can land
        // before that later sweep; only hits whose pre-impact HP was still
        // alive belong to this down.
        if target_was_live && context.registers {
            let mut record =
                ContributorLedgerRecord::new(context.source_id.clone(), drain.points_dealt);
            record.zone = context.zone;
            record.attacker = context.attacker;
            record.weapon = context.weapon;
            updated.record_contributor_damage(record);
        }
        // `set_component` only fails on a stale id, which `get_component`
        // already ruled out above.
        let _ = registry.set_component(id, updated);
        if health_before > 0.0 && health_after <= 0.0 {
            registry.record_stateless_npc_zero_crossing(id);
        }
    }
    if !context.registers {
        return true;
    }
    // Damage perception belongs at the one health chokepoint so hitscan,
    // swings, and script reactions share identical recency behavior.
    // A Health-only entity has no brain to update, which is intentionally a
    // no-op rather than a modelling error. Post-mortem hits must not revise
    // the perception state frozen by the lethal hit, and a dispatch-only hit
    // never turns its target toward the attacker.
    if target_was_live && drains {
        super::damage_perception::record_damage_perception(
            registry,
            id,
            context.attacker,
            context.attacker_life,
            drain.points_dealt,
        );
    }
    registry.push_impact_dispatch(ImpactDispatch {
        amount: drain.points_dealt,
        raw,
        absorbed: drain.absorbed,
        broke: drain.broke,
        damage_type,
        damage_scale: context.damage_scale,
        health_before,
        health_after,
        max_health,
        target: id,
        source: context.attacker,
        source_id: context.source_id,
        status: context.status,
        stamp: context.stamp,
        producer: context.producer,
        point: context.point,
        facing: context.facing,
    });
    true
}

/// Absolute-health chokepoint for impact effects.
///
/// Like damage, a stale id, an entity without `HealthComponent` or a held one is
/// a no-op. The write is immediate and clamps to `[0, max]`; it deliberately does
/// not publish a damage impact. A finite, positive stored result re-arms the death
/// latch and discards all credit from a recovered player or non-corpse NPC. A
/// corpse keeps its latch and credit at positive health; its NPC state change
/// governs leaving corpse status. Zero, negative, or NaN preserves the latch.
/// Raising a depleted entity restarts its brain's damage clock as if never hit,
/// and hands a brain it brings back its mesh.
pub fn set_health_absolute(registry: &mut EntityRegistry, id: EntityId, value: f32) {
    if registry.is_held(id) {
        return;
    }
    let Ok(health) = registry.get_component::<HealthComponent>(id) else {
        return;
    };
    let was_depleted = is_depleted(health);
    let mut updated = health.clone();
    let was_quiescent = is_quiescent(registry, id);
    updated.set_current_absolute(value);
    let alive = updated.current.is_finite() && updated.current > 0.0;
    if alive && registry.npc_body(id) != crate::NpcBody::Corpse {
        updated.death_handled = false;
        updated.pending_kill_credit = None;
        updated.contributor_ledger = ContributorLedger::default();
    }
    let _ = registry.set_component(id, updated);
    if !was_depleted && !alive {
        registry.record_stateless_npc_zero_crossing(id);
    }
    if was_depleted && alive {
        super::damage_perception::restart_damage_clock(registry, id);
    }
    super::brain::note_brain_recovered(registry, id, was_quiescent);
}

/// One health predicate shared by the pre-sweep simulation gates and the death
/// sweep. A missing Health component is not depleted.
pub fn is_depleted(health: &HealthComponent) -> bool {
    health.current <= 0.0 || !health.current.is_finite()
}

/// Whether deferred lifecycle state has committed this entity to removal.
/// The registry id remains live until the frame-end pass, so consumers must
/// inspect this state before applying a precomputed target outcome.
///
/// This is a narrow cross-crate read seam: netcode must reject late hit
/// declarations for an entity whose deferred removal is already committed,
/// even though the registry id remains live until the frame-end pass.
pub fn is_terminally_committed_to_removal(registry: &EntityRegistry, entity: EntityId) -> bool {
    registry
        .get_component::<DeferredEffectComponent>(entity)
        .is_ok_and(|effects| {
            effects.inert
                || effects
                    .pending
                    .iter()
                    .any(|effect| effect.kind == DeferredEffectKind::Despawn)
        })
}

/// Shared pre-sweep gate for simulation systems that must stop an entity as
/// soon as it is depleted or committed to removal. Health is optional: an
/// entity without it remains active unless its deferred lifecycle is terminal.
/// An agent that reads true is a corpse: it rides and never blocks.
pub fn is_quiescent(registry: &EntityRegistry, entity: EntityId) -> bool {
    registry
        .get_component::<HealthComponent>(entity)
        .is_ok_and(is_depleted)
        || registry.npc_body(entity) != crate::NpcBody::Living
        || is_terminally_committed_to_removal(registry, entity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_descriptors::HitboxDescriptor;
    use crate::registry::Transform;
    use postretro_foundation::{IrType, IrValue};

    fn descriptor(max: f32) -> HealthDescriptor {
        HealthDescriptor {
            max,
            hitbox: None,
            zone_multipliers: HashMap::new(),
            ..Default::default()
        }
    }

    fn assert_number_approx_eq(actual: f32, expected: f32) {
        const EPSILON: f32 = 1.0e-6;
        assert!(
            (actual - expected).abs() <= EPSILON,
            "expected {expected} ± {EPSILON}, got {actual}"
        );
    }

    #[test]
    fn from_descriptor_initializes_current_to_max() {
        let component = HealthComponent::from_descriptor(&descriptor(80.0));
        assert_eq!(component.current, 80.0);
        assert_eq!(component.max, 80.0);
        assert!(component.hitbox.is_none());
        assert!(!component.death_handled);
        assert!(component.pending_kill_credit.is_none());
        assert!(component.contributor_ledger.entries().is_empty());
        assert!(component.contributor_ledger.overflow().is_none());
    }

    #[test]
    fn absolute_health_write_clamps_to_component_bounds() {
        let mut component = HealthComponent::from_descriptor(&descriptor(80.0));

        component.set_current_absolute(120.0);
        assert_number_approx_eq(component.current, 80.0);

        component.set_current_absolute(-5.0);
        assert_number_approx_eq(component.current, 0.0);

        component.set_current_absolute(f32::INFINITY);
        assert_number_approx_eq(component.current, 80.0);

        component.set_current_absolute(f32::NEG_INFINITY);
        assert_number_approx_eq(component.current, 0.0);

        component.set_current_absolute(f32::NAN);
        assert_number_approx_eq(component.current, 0.0);
    }

    #[test]
    fn positive_stored_absolute_health_rearms_and_clears_all_down_credit() {
        for (value, expected) in [(25.0, 25.0), (120.0, 80.0), (f32::INFINITY, 80.0)] {
            let mut reg = EntityRegistry::new();
            let id = reg.spawn(Transform::default());
            let mut component = HealthComponent::from_descriptor(&descriptor(80.0));
            component.current = 0.0;
            component.death_handled = true;
            component.record_contributor_damage(ContributorLedgerRecord::new("weapon.old", 80.0));
            component.pending_kill_credit = Some(PendingKillCredit {
                tags: vec!["downed".to_string()],
                contributor_ledger: component.contributor_ledger.clone(),
            });
            reg.set_component(id, component).unwrap();

            set_health_absolute(&mut reg, id, value);

            let health = reg.get_component::<HealthComponent>(id).unwrap();
            assert_number_approx_eq(health.current, expected);
            assert!(
                !health.death_handled,
                "setHealth({value:?}) must re-arm after storing positive HP",
            );
            assert!(
                health.pending_kill_credit.is_none(),
                "setHealth({value:?}) must discard frozen credit for the recovered down",
            );
            assert!(
                health.contributor_ledger.entries().is_empty(),
                "setHealth({value:?}) must discard live contributors from the recovered down",
            );
            assert!(health.contributor_ledger.overflow().is_none());
        }
    }

    #[test]
    fn non_resurrecting_absolute_health_writes_preserve_death_latch_and_credit() {
        for value in [0.0, -5.0, f32::NAN, f32::NEG_INFINITY] {
            let mut reg = EntityRegistry::new();
            let id = reg.spawn(Transform::default());
            let mut component = HealthComponent::from_descriptor(&descriptor(80.0));
            component.current = 0.0;
            component.death_handled = true;
            component.record_contributor_damage(ContributorLedgerRecord::new("weapon.old", 80.0));
            component.pending_kill_credit = Some(PendingKillCredit {
                tags: vec!["downed".to_string()],
                contributor_ledger: component.contributor_ledger.clone(),
            });
            reg.set_component(id, component).unwrap();

            set_health_absolute(&mut reg, id, value);

            let health = reg.get_component::<HealthComponent>(id).unwrap();
            assert_eq!(health.current, 0.0);
            assert!(
                health.death_handled,
                "setHealth({value:?}) must preserve the one-shot death latch",
            );
            assert!(
                health.pending_kill_credit.is_some(),
                "setHealth({value:?}) must preserve frozen kill credit",
            );
            assert_eq!(health.contributor_ledger.entries().len(), 1);
            assert_eq!(
                health.contributor_ledger.entries()[0].source_id,
                "weapon.old"
            );
        }
    }

    #[test]
    fn from_descriptor_carries_hitbox_with_default_offset() {
        let desc = HealthDescriptor {
            max: 50.0,
            hitbox: Some(HitboxDescriptor {
                half_extents: [0.5, 1.0, 0.5],
                offset: None,
            }),
            zone_multipliers: HashMap::new(),
            ..Default::default()
        };
        let component = HealthComponent::from_descriptor(&desc);
        let hitbox = component.hitbox.expect("hitbox materialized");
        assert_eq!(hitbox.half_extents, Vec3::new(0.5, 1.0, 0.5));
        assert_eq!(hitbox.offset, Vec3::ZERO, "absent offset defaults to zero");
    }

    #[test]
    fn refresh_clamps_current_to_new_lower_max() {
        let mut component = HealthComponent::from_descriptor(&descriptor(100.0));
        component.current = 90.0;
        component.refresh_from_descriptor(&descriptor(40.0));
        assert_eq!(component.max, 40.0);
        assert_eq!(component.current, 40.0, "current clamps to the new max");
    }

    #[test]
    fn refresh_preserves_current_below_new_max() {
        let mut component = HealthComponent::from_descriptor(&descriptor(100.0));
        component.current = 30.0;
        component.refresh_from_descriptor(&descriptor(200.0));
        assert_eq!(component.max, 200.0);
        assert_eq!(
            component.current, 30.0,
            "current under the cap is untouched"
        );
    }

    #[test]
    fn apply_damage_subtracts_amount() {
        let mut reg = EntityRegistry::new();
        let id = reg.spawn(Transform::default());
        reg.set_component(id, HealthComponent::from_descriptor(&descriptor(100.0)))
            .unwrap();

        assert!(apply_damage_with_context(
            &mut reg,
            id,
            &DamagePayload {
                amount: 25.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("test.health", DamageProducer::InTick),
        ));

        assert_eq!(
            reg.get_component::<HealthComponent>(id).unwrap().current,
            75.0
        );
    }

    #[test]
    fn apply_damage_floors_current_at_zero() {
        let mut reg = EntityRegistry::new();
        let id = reg.spawn(Transform::default());
        reg.set_component(id, HealthComponent::from_descriptor(&descriptor(10.0)))
            .unwrap();

        apply_damage_with_context(
            &mut reg,
            id,
            &DamagePayload {
                amount: 999.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("test.health", DamageProducer::InTick),
        );

        assert_eq!(
            reg.get_component::<HealthComponent>(id).unwrap().current,
            0.0,
            "HP never goes negative"
        );
    }

    #[test]
    fn damage_context_point_reaches_the_dispatch_and_defaults_to_none() {
        let mut reg = EntityRegistry::new();
        let target = reg.spawn(Transform::default());
        reg.set_component(target, HealthComponent::from_descriptor(&descriptor(100.0)))
            .unwrap();
        let payload = DamagePayload {
            amount: 1.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        };
        let contact = glam::Vec3::new(1.0, 2.0, 3.0);

        let mut with_point = DamageContext::new("test.point", DamageProducer::InTick);
        with_point.point = Some(contact);
        apply_damage_with_context(&mut reg, target, &payload, with_point);
        apply_damage_with_context(
            &mut reg,
            target,
            &payload,
            DamageContext::new("test.no-point", DamageProducer::InTick),
        );

        let points: Vec<_> = reg
            .take_impact_dispatches()
            .into_iter()
            .map(|dispatch| dispatch.point)
            .collect();
        assert_eq!(points, vec![Some(contact), None]);
    }

    #[test]
    fn damage_chokepoint_dispatches_exact_facts_tokens_and_unfloored_health() {
        let mut reg = EntityRegistry::new();
        let target = reg.spawn(Transform::default());
        let attacker = reg.spawn(Transform::default());
        reg.set_component(target, HealthComponent::from_descriptor(&descriptor(10.0)))
            .unwrap();

        apply_damage_with_context(
            &mut reg,
            target,
            &DamagePayload {
                amount: 25.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext {
                source_id: "weapon.test".to_string(),
                attacker: Some(attacker),
                weapon: None,
                zone: None,
                producer: DamageProducer::InTick,
                point: None,
                facing: Default::default(),
                attacker_life: None,
                status: None,
                damage_scale: 1.0,
                registers: true,
                stamp: None,
            },
        );

        assert_number_approx_eq(
            reg.get_component::<HealthComponent>(target)
                .unwrap()
                .current,
            0.0,
        );
        assert_eq!(
            IMPACT_DISPATCH_INPUTS,
            [
                ("@impact.amount", IrType::Number),
                ("@impact.healthBefore", IrType::Number),
                ("@impact.healthAfter", IrType::Number),
                ("@impact.maxHealth", IrType::Number),
                ("@impact.raw", IrType::Number),
                ("@impact.absorbed", IrType::Number),
                ("@impact.broke", IrType::Bool),
                ("@impact.damageScale", IrType::Number),
            ],
            "the fixed impact facts enter the IR vocabulary; per-type Bools bind by name"
        );
        assert_eq!(IMPACT_TARGET_TOKEN, "@impact.target");
        assert_eq!(IMPACT_SOURCE_TOKEN, "@impact.source");

        let dispatches = reg.take_impact_dispatches();
        assert_eq!(dispatches.len(), 1);
        let dispatch = &dispatches[0];
        assert_eq!(dispatch.target, target);
        assert_eq!(dispatch.source, Some(attacker));
        assert_eq!(dispatch.producer, DamageProducer::InTick);
        assert_number_approx_eq(dispatch.amount, 25.0);
        assert_number_approx_eq(dispatch.health_before, 10.0);
        assert_number_approx_eq(dispatch.health_after, -15.0);
        assert_number_approx_eq(dispatch.max_health, 10.0);
        let [
            (amount_name, IrValue::Number(amount)),
            (health_before_name, IrValue::Number(health_before)),
            (health_after_name, IrValue::Number(health_after)),
            (max_health_name, IrValue::Number(max_health)),
            (raw_name, IrValue::Number(raw)),
            (absorbed_name, IrValue::Number(absorbed)),
            (broke_name, IrValue::Bool(broke)),
            (damage_scale_name, IrValue::Number(damage_scale)),
        ] = dispatch.ir_values()
        else {
            panic!("impact dispatch must carry only numeric IR facts");
        };
        assert_eq!(
            [
                amount_name,
                health_before_name,
                health_after_name,
                max_health_name,
                raw_name,
                absorbed_name,
                broke_name,
                damage_scale_name,
            ],
            [
                IMPACT_AMOUNT_INPUT,
                IMPACT_HEALTH_BEFORE_INPUT,
                IMPACT_HEALTH_AFTER_INPUT,
                IMPACT_MAX_HEALTH_INPUT,
                IMPACT_RAW_INPUT,
                IMPACT_ABSORBED_INPUT,
                IMPACT_BROKE_INPUT,
                IMPACT_DAMAGE_SCALE_INPUT,
            ]
        );
        assert_number_approx_eq(amount, 25.0);
        assert_number_approx_eq(health_before, 10.0);
        assert_number_approx_eq(health_after, -15.0);
        assert_number_approx_eq(max_health, 10.0);
        // No layers: the whole raw amount is points dealt, none absorbed.
        assert_number_approx_eq(raw, 25.0);
        assert_number_approx_eq(absorbed, 0.0);
        assert!(!broke);
        assert_number_approx_eq(damage_scale, 1.0);
    }

    #[test]
    fn apply_damage_with_context_records_unclamped_post_mitigation_damage() {
        let mut reg = EntityRegistry::new();
        let target = reg.spawn(Transform::default());
        let attacker = EntityId::from_raw(11);
        let weapon = EntityId::from_raw(12);
        reg.set_component(target, HealthComponent::from_descriptor(&descriptor(100.0)))
            .unwrap();

        apply_damage_with_context(
            &mut reg,
            target,
            &DamagePayload {
                amount: 25.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext {
                source_id: "weapon.plasma".to_string(),
                attacker: Some(attacker),
                weapon: Some(weapon),
                zone: Some("torso".to_string()),
                producer: DamageProducer::InTick,
                point: None,
                facing: Default::default(),
                attacker_life: None,
                status: None,
                damage_scale: 1.0,
                registers: true,
                stamp: None,
            },
        );
        apply_damage_with_context(
            &mut reg,
            target,
            &DamagePayload {
                amount: 90.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext {
                source_id: "weapon.plasma".to_string(),
                attacker: Some(attacker),
                weapon: Some(weapon),
                zone: Some("head".to_string()),
                producer: DamageProducer::InTick,
                point: None,
                facing: Default::default(),
                attacker_life: None,
                status: None,
                damage_scale: 1.0,
                registers: true,
                stamp: None,
            },
        );

        let health = reg.get_component::<HealthComponent>(target).unwrap();
        assert_eq!(health.current, 0.0);
        let entries = health.contributor_ledger.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source_id, "weapon.plasma");
        assert_eq!(
            entries[0].accumulated_damage, 115.0,
            "ledger records points dealt, unclamped by remaining HP; with no layers and no type that equals the raw amount"
        );
        assert_eq!(entries[0].hit_count, 2);
        assert_eq!(entries[0].last_hit_damage, 90.0);
        assert_eq!(entries[0].last_hit_zone.as_deref(), Some("head"));
        assert_eq!(entries[0].last_attacker, Some(attacker));
        assert_eq!(entries[0].last_weapon, Some(weapon));
    }

    #[test]
    fn apply_damage_with_context_does_not_record_after_death_latch() {
        let mut reg = EntityRegistry::new();
        let target = reg.spawn(Transform::default());
        let mut component = HealthComponent::from_descriptor(&descriptor(100.0));
        component.death_handled = true;
        reg.set_component(target, component).unwrap();

        apply_damage_with_context(
            &mut reg,
            target,
            &DamagePayload {
                amount: 25.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext {
                source_id: "weapon.plasma".to_string(),
                attacker: None,
                weapon: None,
                zone: None,
                producer: DamageProducer::InTick,
                point: None,
                facing: Default::default(),
                attacker_life: None,
                status: None,
                damage_scale: 1.0,
                registers: true,
                stamp: None,
            },
        );

        let health = reg.get_component::<HealthComponent>(target).unwrap();
        assert_eq!(
            health.current, 75.0,
            "HP mutation still follows the chokepoint"
        );
        assert!(
            health.contributor_ledger.entries().is_empty(),
            "latched deaths must not accumulate later contributors"
        );
        assert!(health.contributor_ledger.overflow().is_none());
    }

    // Regression: a corpse hit arriving before the death sweep could steal
    // attribution because `death_handled` had not latched yet.
    #[test]
    fn apply_damage_freezes_contributors_at_first_zero_hp_transition() {
        let mut reg = EntityRegistry::new();
        let target = reg.spawn(Transform::default());
        reg.set_component(target, HealthComponent::from_descriptor(&descriptor(10.0)))
            .unwrap();

        apply_damage_with_context(
            &mut reg,
            target,
            &DamagePayload {
                amount: 10.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("weapon.lethal", DamageProducer::InTick),
        );
        apply_damage_with_context(
            &mut reg,
            target,
            &DamagePayload {
                amount: 50.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("weapon.corpse-hit", DamageProducer::InTick),
        );

        let health = reg.get_component::<HealthComponent>(target).unwrap();
        assert_eq!(health.current, 0.0);
        assert_eq!(health.contributor_ledger.entries().len(), 1);
        assert_eq!(
            health.contributor_ledger.entries()[0].source_id,
            "weapon.lethal"
        );
        assert_eq!(health.contributor_ledger.entries()[0].hit_count, 1);
        assert!(
            health
                .contributor_ledger
                .recorded_damage_by_source("weapon.corpse-hit")
                .is_none()
        );
        assert!(
            !health.death_handled,
            "damage freezes attribution without moving the later sweep latch",
        );
    }

    #[test]
    fn from_descriptor_carries_zone_multipliers() {
        let mut desc = descriptor(100.0);
        desc.zone_multipliers.insert("head".to_string(), 1.5);
        let component = HealthComponent::from_descriptor(&desc);
        assert_eq!(component.zone_multipliers.get("head"), Some(&1.5));
    }

    #[test]
    fn refresh_reseeds_zone_multipliers() {
        // Hot reload: a multiplier edit lands on the live component without a
        // respawn, mirroring how `max`/`hitbox` reseed.
        let mut start = descriptor(100.0);
        start.zone_multipliers.insert("head".to_string(), 1.5);
        let mut component = HealthComponent::from_descriptor(&start);
        component.current = 40.0;

        let mut reloaded = descriptor(100.0);
        reloaded.zone_multipliers.insert("head".to_string(), 2.0);
        reloaded.zone_multipliers.insert("leg".to_string(), 0.5);
        component.refresh_from_descriptor(&reloaded);

        assert_eq!(component.zone_multipliers.get("head"), Some(&2.0));
        assert_eq!(component.zone_multipliers.get("leg"), Some(&0.5));
        assert_eq!(component.current, 40.0, "live HP preserved across reload");
    }

    #[test]
    fn zone_multiplier_scales_payload_amount() {
        // Mirrors the damage-site computation: a listed tag scales the payload,
        // an unlisted tag and an absent zone both apply 1.0. The health
        // chokepoint consumes the resolved amount; scaling happens at the fire site.
        let mut desc = descriptor(100.0);
        desc.zone_multipliers.insert("head".to_string(), 1.5);
        let component = HealthComponent::from_descriptor(&desc);

        let base = 20.0_f32;
        let mult = |zone: Option<&str>| {
            zone.and_then(|tag| component.zone_multipliers.get(tag).copied())
                .unwrap_or(1.0)
        };
        assert_eq!(base * mult(Some("head")), 30.0, "head: 1.5x");
        assert_eq!(base * mult(Some("torso")), 20.0, "unlisted tag: 1.0x");
        assert_eq!(base * mult(None), 20.0, "absent zone: 1.0x");
    }

    // A row's damage scale multiplies every pool's type multiplier, so a half
    // row drains as half the raw would, while the dispatch keeps the full raw.
    #[test]
    fn row_scale_composes_with_type_multipliers_and_keeps_raw() {
        use crate::components::defense_layers::{
            DefenseLayer, DefenseLayersComponent, LayerRefill,
        };
        use postretro_foundation::defense::{
            DamageTypeDeclaration, DefenseVocabulary, HEALTH_POOL, PoolMultiplier,
        };
        use std::collections::BTreeMap;
        use std::sync::Arc;

        let mut reg = EntityRegistry::new();
        reg.set_defense_vocabulary(Arc::new(DefenseVocabulary {
            layers: vec!["shield".to_string()],
            damage_types: vec![DamageTypeDeclaration {
                name: "plasma".to_string(),
                matrix: BTreeMap::from([
                    ("shield".to_string(), PoolMultiplier::Scale(2.0)),
                    (HEALTH_POOL.to_string(), PoolMultiplier::Scale(3.0)),
                ]),
            }],
            default_damage_type: None,
            statuses: Vec::new(),
        }));
        let target = reg.spawn(Transform::default());
        reg.set_component(target, HealthComponent::from_descriptor(&descriptor(100.0)))
            .unwrap();
        reg.set_component(
            target,
            DefenseLayersComponent {
                layers: vec![DefenseLayer {
                    name: "shield".to_string(),
                    value: 4.0,
                    capacity: 4.0,
                    recharge_delay_ms: 0.0,
                    recharge_rate: 0.0,
                    resist: Vec::new(),
                    refill: LayerRefill::None,
                }],
                ..DefenseLayersComponent::default()
            },
        )
        .unwrap();
        let mut context = DamageContext::new("test.half", DamageProducer::InTick);
        context.damage_scale = 0.5;

        assert!(apply_damage_with_context(
            &mut reg,
            target,
            &DamagePayload {
                amount: 10.0,
                impulse: glam::Vec3::ZERO,
                damage_type: Some(0),
            },
            context,
        ));

        // As a raw of 5: the ×2 shield takes 4 of 10 and spills 3 raw, which
        // health takes at ×3.
        let dispatch = reg
            .take_impact_dispatches()
            .pop()
            .expect("the hit registers");
        assert_number_approx_eq(dispatch.absorbed, 4.0);
        assert_number_approx_eq(dispatch.amount, 13.0);
        assert_number_approx_eq(dispatch.health_after, 91.0);
        assert_eq!((dispatch.raw, dispatch.damage_scale), (10.0, 0.5));
        assert_eq!(
            reg.get_component::<HealthComponent>(target)
                .unwrap()
                .contributor_ledger
                .entries()
                .len(),
            1
        );
    }

    #[test]
    fn apply_damage_is_noop_without_health_component() {
        let mut reg = EntityRegistry::new();
        let id = reg.spawn(Transform::default());

        // No Health component attached: must not error, publish, or report a hit.
        assert!(!apply_damage_with_context(
            &mut reg,
            id,
            &DamagePayload {
                amount: 25.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("test.health", DamageProducer::InTick),
        ));

        assert!(reg.get_component::<HealthComponent>(id).is_err());
        assert!(reg.take_impact_dispatches().is_empty());
    }

    #[test]
    fn apply_damage_reports_no_impact_for_zero_amount() {
        let mut reg = EntityRegistry::new();
        let id = reg.spawn(Transform::default());
        reg.set_component(id, HealthComponent::from_descriptor(&descriptor(100.0)))
            .unwrap();

        assert!(!apply_damage_with_context(
            &mut reg,
            id,
            &DamagePayload {
                amount: 0.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("test.health", DamageProducer::InTick),
        ));
        assert_eq!(
            reg.get_component::<HealthComponent>(id).unwrap().current,
            100.0
        );
        assert!(reg.take_impact_dispatches().is_empty());
    }

    #[test]
    fn contributor_ledger_aggregates_repeated_source_and_last_hit_metadata() {
        let attacker = EntityId::from_raw(11);
        let weapon = EntityId::from_raw(12);
        let mut component = HealthComponent::from_descriptor(&descriptor(100.0));

        let mut first = ContributorLedgerRecord::new("weapon.plasma", 10.0);
        first.zone = Some("torso".to_string());
        first.attacker = Some(attacker);
        component.record_contributor_damage(first);

        let mut second = ContributorLedgerRecord::new("weapon.plasma", 15.0);
        second.zone = Some("head".to_string());
        second.weapon = Some(weapon);
        component.record_contributor_damage(second);

        let entries = component.contributor_ledger.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source_id, "weapon.plasma");
        assert_eq!(entries[0].accumulated_damage, 25.0);
        assert_eq!(entries[0].hit_count, 2);
        assert_eq!(entries[0].last_hit_damage, 15.0);
        assert_eq!(entries[0].last_hit_zone.as_deref(), Some("head"));
        assert_eq!(entries[0].last_attacker, None);
        assert_eq!(entries[0].last_weapon, Some(weapon));
        assert_eq!(
            component
                .contributor_ledger
                .recorded_damage_by_source("weapon.plasma"),
            Some(25.0)
        );
    }

    #[test]
    fn contributor_ledger_ignores_non_positive_and_non_finite_damage() {
        let mut component = HealthComponent::from_descriptor(&descriptor(100.0));

        for damage in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            component.record_contributor_damage(ContributorLedgerRecord::new(
                format!("source.{damage}"),
                damage,
            ));
        }

        assert!(component.contributor_ledger.entries().is_empty());
        assert!(component.contributor_ledger.overflow().is_none());
        assert_eq!(component.contributor_ledger.total_recorded_damage(), 0.0);
        assert_eq!(component.contributor_ledger.total_recorded_hits(), 0);
    }

    #[test]
    fn contributor_ledger_overflow_is_bounded_deterministic_and_keeps_exact_sources() {
        let mut component = HealthComponent::from_descriptor(&descriptor(100.0));

        for index in 0..CONTRIBUTOR_LEDGER_CAPACITY {
            component.record_contributor_damage(ContributorLedgerRecord::new(
                format!("source.{index}"),
                1.0,
            ));
        }

        component.record_contributor_damage(ContributorLedgerRecord::new("source.overflow-a", 4.0));
        component.record_contributor_damage(ContributorLedgerRecord::new("source.overflow-b", 5.0));
        component.record_contributor_damage(ContributorLedgerRecord::new("source.0", 7.0));

        let ledger = &component.contributor_ledger;
        assert_eq!(ledger.entries().len(), CONTRIBUTOR_LEDGER_CAPACITY);
        for (index, entry) in ledger.entries().iter().enumerate() {
            assert_eq!(
                entry.source_id,
                format!("source.{index}"),
                "retained source ids stay in first-seen order"
            );
        }

        let overflow = ledger.overflow().expect("overflow bucket should exist");
        assert_eq!(overflow.accumulated_damage, 9.0);
        assert_eq!(overflow.hit_count, 2);
        assert_eq!(overflow.last_hit_damage, 5.0);
        assert_eq!(ledger.recorded_damage_by_source("source.0"), Some(8.0));
        assert_eq!(ledger.recorded_damage_by_source("source.overflow-a"), None);
        assert_eq!(ledger.total_recorded_damage(), 24.0);
        assert_eq!(ledger.total_recorded_hits(), 11);
    }

    #[test]
    fn pawn_with_health_does_not_fallback_when_marked_movement_pawn_lacks_health() {
        use crate::components::player_movement::PlayerMovementComponent;
        use crate::data_descriptors::{
            AirParams, CapsuleParams, FallParams, GroundParams, PlayerMovementDescriptor,
            SlopeParams, SpeedParams,
        };

        fn movement_descriptor() -> PlayerMovementDescriptor {
            PlayerMovementDescriptor {
                sounds: None,
                shared: SlopeParams::footing_only(45.0).into(),
                capsule: CapsuleParams {
                    radius: 0.35,
                    half_height: 0.9,
                    eye_height: 1.1,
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
                    jumps: 1,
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
            }
        }

        let mut reg = EntityRegistry::new();
        let local = reg.spawn(Transform::default());
        reg.set_component(
            local,
            PlayerMovementComponent::from_descriptor(&movement_descriptor()),
        )
        .unwrap();
        reg.mark_local_player_pawn(local).unwrap();

        let remote = reg.spawn(Transform::default());
        reg.set_component(
            remote,
            PlayerMovementComponent::from_descriptor(&movement_descriptor()),
        )
        .unwrap();
        reg.set_component(remote, HealthComponent::from_descriptor(&descriptor(100.0)))
            .unwrap();

        assert_eq!(
            pawn_with_health(&reg),
            None,
            "a marked local movement pawn without Health must not fall back to a remote pawn"
        );
    }
}
