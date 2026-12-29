// Registry capture into the registry-blind net snapshot mirrors.
// See: context/lib/networking.md

use super::*;
use crate::weapon_action_records::active_weapon_mode;
use postretro_entities::components::mesh::clamp_rate_scale;

/// Produce the owned post-tick snapshots for the net tracker. Borrows the registry
/// immutably, copies each replicable entity's wire-mirror state into an owned
/// [`EntitySnapshot`] keyed by `NetworkId`, then returns — the caller releases the
/// borrow before handing these to `postretro-net`.
///
/// Stamps each replicable `EntityId` to its stable `NetworkId` via the allocator.
/// Only registered entities are produced; component payload order is stable so the
/// net crate's wire-mirror equality dirty-check is order-stable.
#[cfg(any(test, feature = "test-support"))]
#[allow(dead_code)]
pub(crate) fn produce_owned_snapshots(
    registry: &EntityRegistry,
    set: &ReplicableSet,
    allocator: &mut NetworkIdAllocator,
    owners: &MovementOwners,
    command_queues: &HostCommandQueues,
) -> Vec<EntitySnapshot> {
    produce_owned_snapshots_with_host_aim(
        registry,
        set,
        allocator,
        owners,
        command_queues,
        None,
        &PresentationOverrides::default(),
    )
}

/// Production listen-host variant. Remote-owned pawn pitch comes from the resolved
/// command queue; the host pawn has no `MovementOwners` entry and therefore receives
/// its directly-authorized local camera pitch through this explicit source.
#[allow(clippy::too_many_arguments)]
pub fn produce_owned_snapshots_with_host_aim(
    registry: &EntityRegistry,
    set: &ReplicableSet,
    allocator: &mut NetworkIdAllocator,
    owners: &MovementOwners,
    command_queues: &HostCommandQueues,
    host_aim: Option<(EntityId, f32)>,
    overrides: &PresentationOverrides,
) -> Vec<EntitySnapshot> {
    let mut snapshots = Vec::new();
    for id in set.iter() {
        if !registry.exists(id) {
            // A registered-but-vanished entity: skip. The net tracker sees it absent
            // from this tick and despawns it (the registration cleanup is the game
            // logic's job; the predicate just does not produce a payload). Its
            // equipment cache entry goes with it.
            set.npc_equipment.borrow_mut().remove(&id);
            continue;
        }
        let owner_client_id = owners.owner_of(id);
        let aim_pitch = if host_aim.is_some_and(|(host_pawn, _)| host_pawn == id) {
            host_aim.map_or(0.0, |(_, pitch)| pitch)
        } else {
            owner_client_id
                .and_then(|client_id| command_queues.current_aim_pitch(client_id))
                .unwrap_or(0.0)
        };
        let binding = set.bound_identities.get(&id).copied();
        let mut components = if binding.is_some() {
            Vec::new()
        } else {
            collect_payloads(registry, id, aim_pitch)
        };
        for kind in [
            ComponentKind::Light,
            ComponentKind::FogVolume,
            ComponentKind::BillboardEmitter,
            ComponentKind::EmissiveVolume,
        ] {
            let key = (id, kind);
            let Some(record) = overrides.records.get(&key) else {
                if binding.is_some()
                    && let Some(payload) = set.last_valid_payloads.borrow().get(&key).cloned()
                {
                    components.push(payload);
                }
                continue;
            };
            let payload = if let Some(payload) = presentation_override_payload(record) {
                set.last_valid_payloads
                    .borrow_mut()
                    .insert(key, payload.clone());
                Some(payload)
            } else {
                set.last_valid_payloads.borrow().get(&key).cloned()
            };
            if let Some(payload) = payload {
                components.push(payload);
            }
        }
        // A first invalid bound write has never entered the tracker. Once valid,
        // the cached payload keeps it present even if defensive validation fails.
        if binding.is_some() && components.is_empty() {
            continue;
        }
        let network_id = allocator.stamp(id).0;
        allocator.note_body(registry, id);
        // Movement-authority metadata (M15 Phase 3): a pawn owned by a client carries
        // its owner id + resolved command cursor. Unowned entities (the Transform-only
        // fixtures, the demo mover) carry neither — produced as an `unowned` snapshot.
        let last_processed_client_tick =
            owner_client_id.and_then(|cid| command_queues.resolved_cursor(cid));
        // Descriptor class the entity was materialized from, so the recipient can
        // materialize the matching descriptor-backed component locally. Read from the
        // entity's own `DescriptorProvenance`: a net-slot movement pawn stamps
        // `canonical_name` (the resolved `entity_class`, default `"player"`); a
        // networked AI enemy stamps its descriptor class on any record carrying
        // finite `Transform` data. A world item follows the same descriptor class
        // path. A non-descriptor entity stays `None`.
        let entity_class = descriptor_entity_class(registry, id, &components);
        let active_weapon_archetype = active_weapon_archetype(registry, id, &components);
        // Both belong to the weapon the record names, but for what the quick-melee
        // weapon does. Only pawns have either.
        let weapon_action = set
            .weapon_action(id)
            .filter(|action| active_weapon_archetype.is_some() || action.kind.is_quick());
        let weapon_mode = active_weapon_archetype
            .as_ref()
            .map_or(0, |_| active_weapon_mode(registry, id));
        let npc_equipment = capture_npc_equipment(registry, set, id, entity_class.as_deref());
        snapshots.push(EntitySnapshot {
            network_id,
            components,
            owner_client_id,
            last_processed_client_tick,
            entity_class,
            active_weapon_archetype,
            npc_equipment,
            projectile_presentation: set.projectile_presentations.get(&id).copied(),
            presentation_binding: binding,
            rays_pass: registry.rays_pass(id),
            takes_up_space: taken_up_space(registry, id),
            weapon_action,
            weapon_mode,
        });
    }
    snapshots
}

/// The space `id` takes up on the host, the recipient's own pawn included: a
/// client cannot tell on its own who takes up space.
fn taken_up_space(registry: &EntityRegistry, id: EntityId) -> Option<WireSpacedBody> {
    let body = postretro_sim::body_spacing::spaced_body(registry, id)?;
    Some(WireSpacedBody {
        // The id host movement orders bodies by.
        order: id.to_raw(),
        radius: body.size.radius,
        reach: body.size.reach,
        half_extent: body.half_extent,
        player: body.size.kind == BodyKind::Player,
    })
}

/// Collect the wire-mirror payloads for one replicable entity, in a stable order:
/// `Transform` first, then `PlayerMovementState` and mesh animation state if
/// present. Descriptor-owned presentation data is not collected here; the producer
/// appends validated presentation overrides separately. Mesh payload carries only
/// the current authoritative animation state and the scale it plays at.
fn collect_payloads(
    registry: &EntityRegistry,
    id: EntityId,
    aim_pitch: f32,
) -> Vec<ComponentPayload> {
    let mut payloads = Vec::new();
    if let Ok(transform) = registry.get_component::<Transform>(id) {
        // Pull only the wire-bound authoritative state: transform, optional
        // movement, and optional current mesh animation state.
        let payload = ComponentPayload::Transform(transform_to_wire(transform));
        // Live cross-check of the engine->wire discriminant mapping (the drift-guard
        // tests pin it both sides; a divergence would mis-tag replication).
        debug_assert_eq!(
            component_kind_discriminant(ComponentKind::Transform),
            payload.kind(),
            "engine/wire component discriminant diverged"
        );
        payloads.push(payload);
    }
    // Append the movement payload (M15 Phase 3) in stable order after Transform, when
    // the entity carries a live `PlayerMovementComponent` (a descriptor-backed net-slot
    // pawn). The Transform-only fixtures and the demo mover lack the component, so they
    // still emit Transform alone. `movement_state_to_wire` extracts only the mutable
    // tick subset; descriptor tuning stays local on both peers.
    if let Ok(movement) = registry.get_component::<PlayerMovementComponent>(id) {
        let payload =
            ComponentPayload::PlayerMovementState(movement_state_to_wire(movement, aim_pitch));
        debug_assert_eq!(
            component_kind_discriminant(ComponentKind::PlayerMovement),
            payload.kind(),
            "engine/wire movement discriminant diverged"
        );
        payloads.push(payload);
    }
    if let Ok(mover) = registry.get_component::<KinematicMoverComponent>(id) {
        let payload = ComponentPayload::KinematicMoverState(kinematic_mover_state_to_wire(mover));
        debug_assert_eq!(
            component_kind_discriminant(ComponentKind::KinematicMover),
            payload.kind(),
            "engine/wire kinematic mover discriminant diverged"
        );
        payloads.push(payload);
    }
    if let Ok(mesh) = registry.get_component::<MeshComponent>(id)
        && let Some(animation) = mesh.animation.as_ref()
    {
        let payload = ComponentPayload::MeshAnimationState(WireMeshAnimationState {
            current_state: animation.current_state.clone(),
            // A NaN would differ from itself and mint a baseline every tick.
            rate_scale: clamp_rate_scale(animation.rate_scale),
        });
        debug_assert_eq!(
            component_kind_discriminant(ComponentKind::Mesh),
            payload.kind(),
            "engine/wire mesh discriminant diverged"
        );
        payloads.push(payload);
    }
    if let Ok(teleporter) = registry.get_component::<postretro_entities::TeleporterComponent>(id) {
        let payload = ComponentPayload::TeleporterState(postretro_net::wire::WireTeleporterState {
            index: teleporter.index,
            source_entity: teleporter.source_entity,
            armed: teleporter.armed,
        });
        debug_assert_eq!(
            component_kind_discriminant(ComponentKind::Teleporter),
            payload.kind(),
            "engine/wire teleporter discriminant diverged"
        );
        payloads.push(payload);
    }
    // Status presence: one bit per live host status kind; none while no
    // status is live, so an unafflicted entity costs nothing on the wire.
    let presence = registry.status_presence_bits(id);
    if presence != 0 {
        let payload = ComponentPayload::StatusPresence(postretro_net::wire::WireStatusPresence {
            bits: presence,
        });
        debug_assert_eq!(
            component_kind_discriminant(ComponentKind::StatusPresence),
            payload.kind(),
            "engine/wire status presence discriminant diverged"
        );
        payloads.push(payload);
    }
    if let Ok(link) = registry.get_component::<postretro_entities::GhostLinkComponent>(id) {
        // Always on: armed state, member categories, and each look field a
        // script has set, with its unclamped ramp.
        let payload = ComponentPayload::GhostLinkState(crate::ghost_link_state_to_wire(link));
        debug_assert_eq!(
            component_kind_discriminant(ComponentKind::GhostLink),
            payload.kind(),
            "engine/wire ghost link discriminant diverged"
        );
        payloads.push(payload);
    }
    payloads
}

/// Shared-visible active-weapon identity for a replicated movement pawn. The
/// pawn inventory provides the active instance; the weapon's descriptor provenance
/// provides the canonical archetype name clients use for presentation. A missing
/// inventory entry, provenance, or empty name means no equipped weapon on the wire.
fn active_weapon_archetype(
    registry: &EntityRegistry,
    pawn: EntityId,
    components: &[ComponentPayload],
) -> Option<String> {
    let carries_movement = components
        .iter()
        .any(|component| matches!(component, ComponentPayload::PlayerMovementState(_)));
    if !carries_movement {
        return None;
    }
    let weapon = crate::active_wieldable_for_pawn(registry, pawn)?;
    registry
        .get_component::<DescriptorProvenance>(weapon)
        .ok()
        .map(|provenance| provenance.canonical_name.clone())
        .filter(|archetype| !archetype.is_empty())
}

/// Capture current carried state, never the authored set or its selection provenance.
fn capture_npc_equipment(
    registry: &EntityRegistry,
    set: &ReplicableSet,
    id: EntityId,
    class: Option<&str>,
) -> Option<postretro_net::wire::WireNpcEquipment> {
    if !class.is_some_and(|class| class.starts_with("descriptor:")) {
        set.npc_equipment.borrow_mut().remove(&id);
        return None;
    }
    let Some(equipment) = registry.npc_equipment(id) else {
        set.npc_equipment.borrow_mut().remove(&id);
        return None;
    };
    let mut cache = set.npc_equipment.borrow_mut();
    if let Some((revision, items)) = cache.get(&id)
        && *revision == equipment.revision()
    {
        return items.clone();
    }
    // An archetype without an `equipment` block sends absent, and the client
    // composes its attack weapons; a declared set, even an empty one, sends its
    // lists.
    let items = equipment.has_declared_equipment().then(|| {
        let items = equipment.items();
        let mut carried_weapons = items.carried_weapons.clone();
        let mut worn_gear = items.worn_gear.clone();
        carried_weapons.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        carried_weapons.dedup();
        worn_gear.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        worn_gear.dedup();
        postretro_net::wire::WireNpcEquipment {
            wielded_weapon: items.wielded_weapon.clone().unwrap_or_default(),
            carried_weapons,
            worn_gear,
        }
    });
    cache.insert(id, (equipment.revision(), items.clone()));
    items
}
