// The allegiance example's mend sidearm in co-op: a listen host's mend hit on
// a wounded teammate heals it through the example's `mending` policy, and the
// teammate's client reads the heal on the next snapshot; a bullet from the
// same player passes the teammate and lands on the raider behind. A client's
// mend hit on the host's pawn is in `allegiance_pass_loopback_tests`.
// See: context/lib/entity_model.md §Components (Allegiance) · docs/scripting-reference.md (Friendly fire)

use std::path::Path;

use glam::Vec3;
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{
    EntityId, EntityRegistry, LiveFriendlyFire, ScriptCtx, SlotValue, Transform,
};
use postretro_foundation::{
    FACTION_STATE_FIELD, Seat, WeaponDescriptor, WeaponPlacementDescriptor,
};
use postretro_physics::collision::CollisionWorld;
use postretro_physics::collision::MovingBody;
use postretro_physics::collision::moving::CombinedCollisionWorld;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ModManifestResult, ScriptRuntime, ScriptRuntimeConfig};

use super::{ClientStateApply, HostStateReplication, ReplicatedSlotIdentity};
use crate::impact_policy::ImpactPolicyRuntime;
use crate::netcode::command_queue::{MovementOwners, WeaponOwners};
use crate::predict_reconcile_harness_test_fixtures::component as movement_component;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::allegiance::stamp_spawn_faction;
use crate::weapon::{
    ActivationOutcome, DamagePayload, FireButtonState, WeaponImpact, resolve_test_client_shot,
};

const CLIENT_A: u64 = 1;
pub(crate) const MEND_DAMAGE: f32 = 12.0;

/// The example as the Luau twin declares it, through a fresh runtime.
pub(crate) fn mend_manifest() -> ModManifestResult {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/scripts/mend-weapon.luau"),
    )
    .expect("mend-weapon.luau reads");
    static NEXT_ROOT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "postretro-mend-coop-{}-{}",
        std::process::id(),
        NEXT_ROOT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("start-script.luau"), source).unwrap();
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let mut runtime = ScriptRuntime::new(
        &primitives,
        &ScriptRuntimeConfig {
            skip_identity_enforcement: true,
            ..Default::default()
        },
        &ctx,
    )
    .expect("script runtime constructs");
    let init = runtime.run_mod_init(&root);
    let _ = std::fs::remove_dir_all(&root);
    init.expect("mend-weapon.luau initializes");
    runtime
        .mod_manifest()
        .expect("a committed manifest")
        .clone()
}

fn body(registry: &mut EntityRegistry, position: Vec3, current: f32) -> EntityId {
    let entity = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry
        .set_component(
            entity,
            HealthComponent {
                max: 100.0,
                current,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::new(0.5, 1.0, 0.5),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: Default::default(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
    entity
}

/// A listen host whose pawn holds the mend sidearm at the origin, aiming
/// down -Z at client A's wounded pawn 5 m away, with a raider 3 m behind it.
struct Session {
    manifest: ModManifestResult,
    host: ScriptCtx,
    policies: ImpactPolicyRuntime,
    pistol: WeaponDescriptor,
    replication: HostStateReplication,
    owners: MovementOwners,
    client: ScriptCtx,
    apply: ClientStateApply,
    shooter: EntityId,
    teammate: EntityId,
    raider: EntityId,
    sequence: u32,
}

impl Session {
    fn new() -> Self {
        let manifest = mend_manifest();
        let host = ScriptCtx::new();
        {
            let mut registry = host.registry.borrow_mut();
            registry.set_defense_vocabulary(std::sync::Arc::new(manifest.defense.clone()));
            registry.advance_host_tick();
        }
        // Policies bind damage-type names against the installed vocabulary.
        let mut policies = ImpactPolicyRuntime::new(host.clone());
        policies.replace_global_events(manifest.events.clone());
        let raiders = manifest.factions.index_for_name("raiders").unwrap();
        let (shooter, teammate, raider) = {
            let mut registry = host.registry.borrow_mut();
            let shooter = registry.spawn(Transform::default());
            registry
                .set_component(shooter, movement_component())
                .unwrap();
            registry.mark_local_player_pawn(shooter).unwrap();
            stamp_spawn_faction(
                &mut registry,
                shooter,
                DescriptorSpawnPath::PlayerSpawn,
                None,
            );
            let teammate = body(&mut registry, Vec3::new(0.0, 0.0, -5.0), 40.0);
            registry
                .set_component(teammate, movement_component())
                .unwrap();
            registry.bind_pawn_seat(teammate, Seat(1));
            stamp_spawn_faction(
                &mut registry,
                teammate,
                DescriptorSpawnPath::NetworkSlot,
                None,
            );
            let raider = body(&mut registry, Vec3::new(0.0, 0.0, -8.0), 100.0);
            registry
                .entity_state_mut(raider)
                .unwrap()
                .set(FACTION_STATE_FIELD, raiders);
            (shooter, teammate, raider)
        };
        let pistol = manifest
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some("mend_pistol"))
            .and_then(|entity| entity.weapon.clone())
            .expect("the example declares the mend sidearm");
        let mut owners = MovementOwners::new();
        owners.set(teammate, CLIENT_A);
        let mut replication = HostStateReplication::new();
        replication.register_client(CLIENT_A);
        Self {
            manifest,
            host,
            policies,
            pistol,
            replication,
            owners,
            client: ScriptCtx::new(),
            apply: ClientStateApply::new(),
            shooter,
            teammate,
            raider,
            sequence: 0,
        }
    }

    /// One host snapshot to client A, applied and acked.
    fn snapshot(&mut self) {
        let identity = ReplicatedSlotIdentity::default();
        let fingerprint = self
            .replication
            .fingerprint(&self.host.slot_table.borrow(), &identity);
        self.replication.ingest_frame(
            &self.host.slot_table.borrow(),
            &identity,
            &self.host.registry.borrow(),
            &self.owners,
            &WeaponOwners::new(),
        );
        let sequence = self.sequence;
        self.sequence += 1;
        let records = self
            .replication
            .produce_for_client(CLIENT_A, sequence)
            .unwrap();
        let outcome = self.apply.apply_snapshot_state(
            &mut self.client.slot_table.borrow_mut(),
            &identity,
            sequence,
            &fingerprint,
            &records,
        );
        self.replication
            .apply_ack(CLIENT_A, sequence, &outcome.slot_baselines, None, None);
    }

    /// The teammate's health as its own client reads it.
    fn client_health(&self) -> Option<SlotValue> {
        self.client
            .slot_table
            .borrow()
            .get("player.health")
            .unwrap()
            .value
            .clone()
    }

    fn host_health(&self, entity: EntityId) -> f32 {
        self.host
            .registry
            .borrow()
            .get_component::<HealthComponent>(entity)
            .unwrap()
            .current
    }

    /// The host's shot with the sidearm, or with `bullet` the same sidearm
    /// dealing the mod's default type: resolved through the fire path host
    /// and client share, landed through the host's gate and chokepoint, its
    /// policies run. Returns the body it stopped on.
    fn shoot(&mut self, bullet: bool) -> Option<EntityId> {
        let mut descriptor = self.pistol.clone();
        if bullet {
            descriptor.damage_type = None;
        }
        let friendly_fire = LiveFriendlyFire::with_empty_overlay(&self.manifest.factions);
        let mut registry = self.host.registry.borrow_mut();
        let mut weapon_component = WeaponComponent::from_descriptor(&descriptor);
        let damage_type = registry.damage_type_index(weapon_component.damage_type.as_deref());
        let hit = resolve_test_client_shot(
            Some(self.shooter),
            &mut weapon_component,
            "mend_pistol",
            0,
            FireButtonState {
                pressed: true,
                active: true,
            },
            Vec3::ZERO,
            Vec3::NEG_Z,
            &WeaponPlacementDescriptor::default(),
            None,
            1,
            &[],
            &[],
            &CombinedCollisionWorld::static_only(&CollisionWorld::new(), MovingBody::Nobody),
            &registry,
            &HitZoneStore::new(),
            friendly_fire,
            0.0,
            1.0 / 60.0,
        )
        .expect("the sidearm fires")
        .hits
        .first()
        .cloned()?;
        let weapon = registry.spawn(Transform::default());
        crate::sim::apply_authorized_weapon_impact_damage(
            &mut registry,
            friendly_fire,
            weapon,
            Some(self.shooter),
            &WeaponImpact {
                point: hit.point,
                normal: hit.normal,
                direction: Vec3::ZERO,
                target: Some(hit.target),
                zone: hit.zone,
                outcome: ActivationOutcome::Hit(DamagePayload {
                    amount: MEND_DAMAGE,
                    impulse: Vec3::ZERO,
                    damage_type,
                }),
            },
            "mend_pistol".to_string(),
            MEND_DAMAGE,
        );
        self.policies.evaluate_pending_in_registry(&mut registry);
        Some(hit.target)
    }
}

// Co-op half: one player's mend hit heals a wounded teammate by the
// sidearm's damage, the teammate's client reads it on the next snapshot, and
// a bullet from the same player passes the teammate and deals it nothing.
#[test]
fn mend_hit_heals_a_teammate_whose_client_reads_it_on_the_next_snapshot() {
    let mut session = Session::new();
    session.snapshot();
    assert_eq!(session.client_health(), Some(SlotValue::Number(40.0)));

    assert_eq!(session.shoot(false), Some(session.teammate), "mend stops");
    assert_eq!(session.host_health(session.teammate), 40.0 + MEND_DAMAGE);
    session.snapshot();
    assert_eq!(
        session.client_health(),
        Some(SlotValue::Number(40.0 + MEND_DAMAGE)),
        "the teammate's client reads the heal on the next snapshot"
    );

    assert_eq!(session.shoot(true), Some(session.raider), "a bullet passes");
    assert_eq!(session.host_health(session.teammate), 40.0 + MEND_DAMAGE);
    assert_eq!(session.host_health(session.raider), 100.0 - MEND_DAMAGE);
    session.snapshot();
    assert_eq!(
        session.client_health(),
        Some(SlotValue::Number(40.0 + MEND_DAMAGE))
    );
}
