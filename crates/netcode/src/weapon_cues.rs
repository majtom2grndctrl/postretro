// Observer weapon cue records: host-tick publication, freezing, and the impact
// bursts spawned from them.
// See: context/lib/networking.md §Presentation events vs. replicated state ·
// context/lib/audio.md · context/lib/scripting.md §12

use glam::Vec3;
use postretro_entities::reactions::emitter::{ContactHit, Emitter, ImpactContact, shot_direction};
use postretro_entities::{AiCue, EntityId, EntityRegistry, EntityTypeDescriptor};
use postretro_foundation::{ShotId, WeaponActivationDescriptor};
use postretro_net::wire::{self, NetworkId, WeaponCue, WeaponCueAnchor, WeaponCueContact};

use super::{
    ClientReplication, HostProjectilePresentations, MovementOwners, NetEndpoint, NetServer,
    NetworkIdAllocator,
};
use crate::carried_name::carried_name;
pub use postretro_net::wire::WeaponCueKind;

mod bursts;
mod shot;
#[cfg(test)]
mod shot_tests;
pub use bursts::{ObserverScene, cue_late_secs, spawn_observer_impact_bursts};
pub use shot::CueShot;

/// Normalize an explicitly identified producer pawn once at publication. Callers
/// retain the returned id with delayed contacts instead of reinterpreting raw ids.
pub fn observer_shot_id(
    allocator: &mut NetworkIdAllocator,
    owner_pawn: EntityId,
    mut shot_id: ShotId,
) -> ShotId {
    shot_id.pawn = allocator.stamp(owner_pawn).0;
    shot_id
}

/// The player pawns an impact damaged, as its cue names them: network ids in
/// ascending order, each once, at most the seat count. A pawn with no network
/// id never replicated, so no observer could resolve it.
pub fn damaged_pawn_ids(
    pawns: impl IntoIterator<Item = EntityId>,
    allocator: &NetworkIdAllocator,
) -> Vec<NetworkId> {
    let mut ids: Vec<NetworkId> = pawns
        .into_iter()
        .filter_map(|pawn| allocator.network_id_for_entity(pawn))
        .collect();
    ids.sort_unstable_by_key(|id| id.0);
    ids.dedup();
    ids.truncate(wire::MAX_WEAPON_CUE_DAMAGED_PAWNS);
    ids
}

/// Freeze the exact keys/alias and captured anchor while the originating action
/// is available. `shot_pawn` is the producer's retained network identity, including
/// on impacts whose firing entity has already despawned. Owner routing is separate.
/// `tick` comes from [`crate::observer_cue_tick`] for the event's fixed tick.
/// `projectile` and `damaged_pawns` are stated by the producer, never inferred
/// here; an activate cue carrying either is refused. `shot` is the producer's
/// too; what of it the wire refuses is left out alone.
#[allow(clippy::too_many_arguments)]
pub fn freeze_observer_weapon_cue(
    shot_id: ShotId,
    shot_pawn: NetworkId,
    kind: WeaponCueKind,
    action: Option<&WeaponActivationDescriptor>,
    fallback_sound: Option<&str>,
    additional_sound: Option<&str>,
    shot: CueShot<'_>,
    emitter: &Emitter,
    allocator: &NetworkIdAllocator,
    tick: u32,
    projectile: Option<NetworkId>,
    damaged_pawns: Vec<NetworkId>,
) -> Option<WeaponCue> {
    let action_sound =
        action
            .and_then(|action| action.sounds.as_ref())
            .and_then(|sounds| match kind {
                WeaponCueKind::Activate => sounds.fire.as_deref(),
                WeaponCueKind::Impact => sounds.impact.as_deref(),
            });
    let alias = action
        .and_then(|action| action.emits.as_ref())
        .and_then(|emits| match kind {
            WeaponCueKind::Activate => emits.activate.as_deref(),
            WeaponCueKind::Impact => emits.impact.as_deref(),
        });
    let anchor = match emitter {
        Emitter::Entity { id, origin } => match allocator.network_id_for_entity(*id) {
            Some(entity) => WeaponCueAnchor::Entity {
                entity,
                origin: origin.to_array(),
            },
            None => WeaponCueAnchor::Contacts(vec![WeaponCueContact {
                point: origin.to_array(),
                normal: [0.0; 3],
                target: None,
            }]),
        },
        Emitter::Contacts(contacts) => {
            if contacts.is_empty() || contacts.len() > wire::MAX_WEAPON_CUE_CONTACTS {
                return None;
            }
            WeaponCueAnchor::Contacts(
                contacts
                    .iter()
                    .map(|contact| WeaponCueContact {
                        point: contact.point.to_array(),
                        normal: contact.normal.to_array(),
                        target: match contact.hit {
                            ContactHit::Entity(id) => allocator.network_id_for_entity(id),
                            ContactHit::AbsentBody(id) => Some(NetworkId(id)),
                            ContactHit::World => None,
                        },
                    })
                    .collect(),
            )
        }
    };
    let mut wire_id = super::wire_convert::shot_id_to_wire(shot_id);
    wire_id.pawn = shot_pawn.0;
    let cue = WeaponCue {
        shot_id: wire_id,
        kind,
        sound: action_sound.or(fallback_sound).map(str::to_owned),
        additional_sound: additional_sound.map(str::to_owned),
        alias: alias.map(str::to_owned),
        anchor,
        tick,
        projectile,
        damaged_pawns,
        weapon: carried_name("shot cues", "weapon", shot.weapon),
        damage_type: carried_name("shot cues", "damage type", shot.damage_type),
        origin: shot
            .origin
            .filter(|origin| kind == WeaponCueKind::Impact && origin.is_finite())
            .map(|origin| origin.to_array()),
    };
    cue.is_valid().then_some(cue)
}

/// Publish one host fixed tick's activate and impact cues, before producer
/// ownership or identity can retire. `in_tick_counter` is the host tick
/// counter while that tick runs. Remote HIT contacts were published at host
/// ingestion and are not in `events`.
pub fn publish_host_tick_cues(
    server: &mut NetServer,
    allocator: &mut NetworkIdAllocator,
    owners: &MovementOwners,
    presentations: &HostProjectilePresentations,
    in_tick_counter: u32,
    events: &crate::sim::TickEvents,
) {
    for (cue, owner) in host_tick_cues(allocator, owners, presentations, in_tick_counter, events) {
        send_observer_weapon_cue_to_server(server, owner, cue);
    }
}

/// One host fixed tick's cues, each with its firing owner, in publication
/// order. Every cue carries [`crate::observer_cue_tick`] of `in_tick_counter`.
/// An impact names its shot's projectile presentation exactly when it came
/// from projectile contacts, and the player pawns the shot damaged.
pub(crate) fn host_tick_cues(
    allocator: &mut NetworkIdAllocator,
    owners: &MovementOwners,
    presentations: &HostProjectilePresentations,
    in_tick_counter: u32,
    events: &crate::sim::TickEvents,
) -> Vec<(WeaponCue, Option<u64>)> {
    let tick = crate::observer_cue_tick(in_tick_counter);
    let mut cues = Vec::new();
    let mut produced = Vec::<(ShotId, ShotId, Option<u64>)>::new();
    for emission in events.weapon.iter().filter(|e| e.address == "activate") {
        let (Some(raw), Emitter::Entity { id: pawn, .. }) = (emission.shot_id, &emission.emitter)
        else {
            continue;
        };
        let shot = observer_shot_id(allocator, *pawn, raw);
        let owner = owners.owner_of(*pawn);
        produced.push((raw, shot, owner));
        if let Some(cue) = freeze_observer_weapon_cue(
            shot,
            NetworkId(shot.pawn),
            WeaponCueKind::Activate,
            emission.action.as_deref(),
            emission.sounds.as_ref().and_then(|s| s.fire.as_deref()),
            None,
            CueShot::of_weapon(emission),
            &emission.emitter,
            allocator,
            tick,
            None,
            Vec::new(),
        ) {
            cues.push((cue, owner));
        }
    }
    for emission in &events.ai {
        let (Some(raw), Emitter::Entity { id: pawn, .. }) = (emission.shot_id, &emission.emitter)
        else {
            continue;
        };
        let shot = observer_shot_id(allocator, *pawn, raw);
        let owner = owners.owner_of(*pawn);
        produced.push((raw, shot, owner));
        let extra = match &emission.cue {
            AiCue::Attack { graph, attack } => {
                graph.attacks.get(attack).and_then(|a| a.sound.as_deref())
            }
            _ => None,
        };
        if let Some(cue) = freeze_observer_weapon_cue(
            shot,
            NetworkId(shot.pawn),
            WeaponCueKind::Activate,
            emission.action.as_deref(),
            emission.sounds.as_ref().and_then(|s| s.fire.as_deref()),
            extra,
            CueShot::of_ai(emission),
            &emission.emitter,
            allocator,
            tick,
            None,
            Vec::new(),
        ) {
            cues.push((cue, owner));
        }
    }
    for emission in events.weapon.iter().filter(|e| e.address == "impact") {
        let Some(raw) = emission.shot_id else {
            continue;
        };
        // Same-tick hitscan uses the explicitly identified producer above.
        // Later gameplay flights were normalized at mirror registration;
        // they are local/AI authoritative flights (remote flights use HIT).
        let (shot, owner) = produced
            .iter()
            .find(|(id, _, _)| *id == raw)
            .map(|(_, shot, owner)| (*shot, *owner))
            .unwrap_or((raw, None));
        let from_projectile = events
            .local_projectile_contacts
            .iter()
            .any(|contact| contact.source_shot == Some(raw));
        let projectile = from_projectile
            .then(|| presentations.presentation_for_shot(shot))
            .flatten();
        let damaged_pawns = damaged_pawn_ids(
            events
                .shot_damaged_pawns
                .iter()
                .filter(|damaged| damaged.shot == raw)
                .map(|damaged| damaged.pawn),
            allocator,
        );
        if let Some(cue) = freeze_observer_weapon_cue(
            shot,
            NetworkId(shot.pawn),
            WeaponCueKind::Impact,
            emission.action.as_deref(),
            emission.sounds.as_ref().and_then(|s| s.impact.as_deref()),
            None,
            CueShot::of_weapon(emission),
            &emission.emitter,
            allocator,
            tick,
            projectile,
            damaged_pawns,
        ) {
            cues.push((cue, owner));
        }
    }
    cues
}

/// Send immediately for every accepted shot/contact, independently of snapshot
/// cadence. Reliable transport is the only retained outbound cue queue.
pub fn send_observer_weapon_cue(
    endpoint: &mut NetEndpoint,
    firing_owner_client_id: Option<u64>,
    cue: WeaponCue,
) -> usize {
    let NetEndpoint::Host { server, .. } = endpoint else {
        return 0;
    };
    send_observer_weapon_cue_to_server(server, firing_owner_client_id, cue)
}

/// Server-borrow variant for host HIT ingestion and fixed-tick binary glue.
pub fn send_observer_weapon_cue_to_server(
    server: &mut NetServer,
    firing_owner_client_id: Option<u64>,
    cue: WeaponCue,
) -> usize {
    if !cue.is_valid() {
        return 0;
    }
    let mut recipients = 0;
    for client_id in server.participating_clients() {
        if Some(client_id) == firing_owner_client_id {
            continue;
        }
        recipients += usize::from(server.send_weapon_cues(client_id, vec![cue.clone()]));
    }
    recipients
}

/// Ready for the binary's local sound/alias delivery, without a descriptor lookup.
pub struct ObserverWeaponCueDelivery {
    pub shot_id: ShotId,
    pub kind: WeaponCueKind,
    /// The host tick of the event, in the snapshot stamp's unit.
    pub tick: u32,
    pub sound: Option<String>,
    pub additional_sound: Option<String>,
    pub alias: Option<String>,
    pub emitter: Emitter,
    /// The shot's weapon by canonical name; `None` when the cue names none.
    pub weapon: Option<String>,
    /// The type the shot deals, by name; `None` when the cue names none.
    pub damage_type: Option<std::sync::Arc<str>>,
}

/// Missing entities keep the producer's captured world position. Contacts keep
/// their original positions/normals even when their optional target retired,
/// and the retired target's name while this client remembers it. `descriptors`
/// are this client's own, for a projectile contact's radius.
pub fn materialize_observer_weapon_cue(
    cue: WeaponCue,
    replication: &ClientReplication,
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
) -> Option<ObserverWeaponCueDelivery> {
    if !cue.is_valid() {
        return None;
    }
    let shot_origin = cue.origin.map(Vec3::from_array);
    // A bolt whose flight this client never saw has a radius all the same.
    let radius = bursts::projectile_radius(descriptors, cue.weapon.as_deref());
    let emitter = match cue.anchor {
        WeaponCueAnchor::Entity { entity, origin } => {
            let origin = Vec3::from_array(origin);
            match replication
                .entity_for_network_id(entity)
                .filter(|id| registry.exists(*id))
            {
                Some(id) => Emitter::Entity { id, origin },
                None => Emitter::Contacts(vec![ImpactContact::new(origin, Vec3::ZERO, None)]),
            }
        }
        WeaponCueAnchor::Contacts(contacts) => Emitter::Contacts(
            contacts
                .into_iter()
                .map(|contact| {
                    let point = Vec3::from_array(contact.point);
                    ImpactContact {
                        point,
                        normal: Vec3::from_array(contact.normal),
                        hit: match contact.target {
                            Some(target) => replication
                                .entity_for_network_id(target)
                                .filter(|id| registry.exists(*id))
                                .map_or(ContactHit::AbsentBody(target.0), ContactHit::Entity),
                            None => ContactHit::World,
                        },
                        body: contact
                            .target
                            .and_then(|target| replication.body_name(registry, target)),
                        direction: shot_origin
                            .map_or(Vec3::ZERO, |origin| shot_direction(origin, point)),
                        radius,
                    }
                })
                .collect(),
        ),
    };
    Some(ObserverWeaponCueDelivery {
        shot_id: super::wire_convert::shot_id_from_wire(cue.shot_id),
        kind: cue.kind,
        tick: cue.tick,
        sound: cue.sound,
        additional_sound: cue.additional_sound,
        alias: cue.alias,
        emitter,
        damage_type: cue.damage_type.map(|name| registry.intern_name(&name)),
        weapon: cue.weapon,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::collision::CollisionWorld;
    use crate::collision::moving::EMPTY_MOVER_POSES;
    use postretro_foundation::{
        ActivationEmits, ActivationLane, ActivationSounds, ActivationTrigger,
    };

    /// A participating client of `server`, for observer cue tests.
    pub(crate) fn connect_observer(
        server: &mut NetServer,
        addr: std::net::SocketAddr,
        client_id: u64,
    ) -> super::super::NetClient {
        use std::{
            net::{Ipv4Addr, UdpSocket},
            time::Duration,
        };
        let mut client = super::super::NetClient::new(
            UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap(),
            addr,
            client_id,
            Duration::from_secs(1),
            None,
            None,
        )
        .unwrap();
        client.set_mod_identity("test".into(), "1".into());
        client.set_mod_digest(Some([7; 32]));
        client.set_level_parity(Some(("map".into(), [9; 32])));
        postretro_net::harness::reveal_both(server, &mut client, "map");
        server.add_relay_connection(client_id, None);
        client.set_connected();
        client.update_connections(Duration::from_millis(16));
        for packet in client.packets_to_send() {
            server.process_packet_from(&packet, client_id);
        }
        let _ = server.poll_handshakes();
        assert!(server.is_participating(client_id));
        for packet in server.packets_to_send(client_id) {
            client.process_packet(&packet);
        }
        let _ = client.drain_control();
        client
    }

    #[test]
    fn weapon_cues_authored_and_wire_name_bounds_match() {
        assert_eq!(
            postretro_foundation::MAX_DESCRIPTOR_CUE_NAME_BYTES,
            wire::MAX_WEAPON_CUE_NAME_BYTES
        );
        for length in [256, 257] {
            let key = "a".repeat(length);
            assert_eq!(
                postretro_foundation::validate_sound_key("weapon.sounds.fire", &key).is_ok(),
                length == 256
            );
            assert_eq!(
                postretro_foundation::validate_sound_key("behavior.attacks.shoot.sound", &key)
                    .is_ok(),
                length == 256
            );
            let mut action = WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                0.0,
            );
            action.emits = Some(postretro_foundation::ActivationEmits {
                activate: Some(key.clone()),
                impact: None,
            });
            assert_eq!(action.validate("primary").is_ok(), length == 256);
            let allocator = NetworkIdAllocator::new();
            let cue = freeze_observer_weapon_cue(
                ShotId {
                    pawn: 1,
                    start_tick: 1,
                    lane: postretro_foundation::ActivationLane::Primary,
                    ordinal: 0,
                },
                NetworkId(1),
                WeaponCueKind::Activate,
                Some(&action),
                Some(&key),
                Some(&key),
                CueShot::default(),
                &Emitter::Contacts(vec![ImpactContact::new(Vec3::ZERO, Vec3::Z, None)]),
                &allocator,
                0,
                None,
                Vec::new(),
            );
            assert_eq!(cue.is_some(), length == 256);
        }
    }
    #[test]
    fn weapon_cues_route_local_ai_and_remote_primary_secondary_without_owner_duplicate() {
        use std::{
            net::{Ipv4Addr, UdpSocket},
            time::Duration,
        };
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = socket.local_addr().unwrap();
        let mut server = NetServer::new(socket, addr, 8, Duration::from_secs(1), None).unwrap();
        server.set_mod_identity("test".into(), "1".into());
        server.set_mod_digest(Some([7; 32]));
        server.set_level_parity(Some(("map".into(), [9; 32])));
        let mut owner = connect_observer(&mut server, addr, 41);
        let mut observer = connect_observer(&mut server, addr, 42);
        for lane in [ActivationLane::Primary, ActivationLane::Secondary] {
            for kind in [WeaponCueKind::Activate, WeaponCueKind::Impact] {
                for (pawn, firing_owner) in [(7, Some(41)), (8, None), (9, None)] {
                    let cue = WeaponCue {
                        shot_id: wire::WireShotId {
                            pawn,
                            start_tick: 20,
                            lane: lane as u8,
                            ordinal: 0,
                        },
                        kind,
                        sound: Some("frozen_sound".into()),
                        additional_sound: (pawn == 9).then(|| "ai_attack".into()),
                        alias: Some("frozen_alias".into()),
                        anchor: WeaponCueAnchor::Entity {
                            entity: NetworkId(pawn),
                            origin: [1.0, 2.0, 3.0],
                        },
                        tick: 22,
                        projectile: None,
                        damaged_pawns: Vec::new(),
                        weapon: Some("rifle".into()),
                        damage_type: Some("kinetic".into()),
                        origin: (kind == WeaponCueKind::Impact).then_some([0.0, 2.0, 3.0]),
                    };
                    assert_eq!(
                        send_observer_weapon_cue_to_server(&mut server, firing_owner, cue.clone()),
                        if firing_owner.is_some() { 1 } else { 2 }
                    );
                    for (client_id, client) in [(41, &mut owner), (42, &mut observer)] {
                        for packet in server.packets_to_send(client_id) {
                            client.process_packet(&packet);
                        }
                        let messages = client.drain_input();
                        if Some(client_id) == firing_owner {
                            assert!(messages.is_empty());
                        } else {
                            assert_eq!(messages.len(), 1);
                            let wire::ServerMessage::WeaponCues(message) =
                                wire::decode(&messages[0]).unwrap()
                            else {
                                panic!("observer cue");
                            };
                            assert_eq!(message.cues, vec![cue.clone()]);
                        }
                        client.update_connections(Duration::from_millis(16));
                        for packet in client.packets_to_send() {
                            server.process_packet_from(&packet, client_id);
                        }
                    }
                    server.update_connections(Duration::from_millis(16));
                }
            }
        }
        assert_eq!(
            wire::MAX_WEAPON_CUE_CONTACTS as u32,
            postretro_foundation::MAX_PELLET_COUNT
        );
    }

    #[test]
    fn weapon_cues_freeze_originating_secondary_sound_and_alias_after_despawn() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Default::default());
        let mut allocator = NetworkIdAllocator::new();
        let mut action = WeaponActivationDescriptor::single(ActivationTrigger::Press, 300.0);
        action.sounds = Some(ActivationSounds {
            fire: Some("old_fire".into()),
            impact: Some("old_impact".into()),
        });
        action.emits = Some(ActivationEmits {
            activate: Some("alt_fire".into()),
            impact: Some("alt_impact".into()),
        });
        let id = observer_shot_id(
            &mut allocator,
            pawn,
            ShotId::from_parts(pawn.to_raw(), 20, ActivationLane::Secondary, 2),
        );
        let cue = freeze_observer_weapon_cue(
            id,
            NetworkId(id.pawn),
            WeaponCueKind::Impact,
            Some(&action),
            Some("common"),
            None,
            CueShot::default(),
            &Emitter::Contacts(vec![ImpactContact::new(
                Vec3::new(2.0, 3.0, 4.0),
                Vec3::Y,
                Some(pawn),
            )]),
            &allocator,
            0,
            None,
            Vec::new(),
        )
        .unwrap();
        action.sounds.as_mut().unwrap().impact = Some("new_impact".into());
        registry.despawn(pawn).unwrap();
        allocator.forget(pawn);
        let delivery =
            materialize_observer_weapon_cue(cue, &ClientReplication::new(), &mut registry, &[])
                .unwrap();
        assert_eq!(delivery.sound.as_deref(), Some("old_impact"));
        assert_eq!(delivery.alias.as_deref(), Some("alt_impact"));
        assert_eq!(delivery.shot_id, id);
        let Emitter::Contacts(contacts) = delivery.emitter else {
            panic!("contact emitter");
        };
        assert!(contacts[0].point.distance(Vec3::new(2.0, 3.0, 4.0)) < 1.0e-6);
        assert_eq!(
            contacts[0].hit,
            ContactHit::AbsentBody(id.pawn),
            "a retired body is still a body"
        );
    }

    #[test]
    fn weapon_cues_reject_empty_alias_and_oversized_contact_aggregation() {
        let allocator = NetworkIdAllocator::new();
        let id = ShotId::from_parts(7, 20, ActivationLane::Primary, 0);
        let mut action = WeaponActivationDescriptor::single(ActivationTrigger::Press, 100.0);
        action.emits = Some(ActivationEmits {
            activate: Some("activate".into()),
            impact: None,
        });
        assert!(
            freeze_observer_weapon_cue(
                id,
                NetworkId(7),
                WeaponCueKind::Activate,
                Some(&action),
                None,
                None,
                CueShot::default(),
                &Emitter::Contacts(vec![ImpactContact::new(Vec3::ZERO, Vec3::Y, None)]),
                &allocator,
                0,
                None,
                Vec::new(),
            )
            .is_none()
        );
        action.emits.as_mut().unwrap().activate = Some("  ".into());
        assert!(
            freeze_observer_weapon_cue(
                id,
                NetworkId(7),
                WeaponCueKind::Activate,
                Some(&action),
                None,
                None,
                CueShot::default(),
                &Emitter::Contacts(vec![ImpactContact::new(Vec3::ZERO, Vec3::Y, None)]),
                &allocator,
                0,
                None,
                Vec::new(),
            )
            .is_none()
        );
        assert!(
            freeze_observer_weapon_cue(
                id,
                NetworkId(7),
                WeaponCueKind::Impact,
                None,
                None,
                None,
                CueShot::default(),
                &Emitter::Contacts(vec![
                    ImpactContact::new(Vec3::ZERO, Vec3::Y, None);
                    wire::MAX_WEAPON_CUE_CONTACTS + 1
                ]),
                &allocator,
                0,
                None,
                Vec::new(),
            )
            .is_none()
        );
    }

    /// The point and normal of each burst the next frame draws.
    fn bursts_raised(registry: &mut EntityRegistry) -> Vec<(Vec3, Vec3)> {
        let mut bursts = Vec::new();
        registry.drain_impact_particle_requests_into(&mut bursts);
        bursts
            .iter()
            .map(|burst| (burst.point, burst.normal))
            .collect()
    }

    /// Freeze `emitter` as a cue of `kind`, then materialize it as a client would.
    fn delivered(kind: WeaponCueKind, emitter: &Emitter) -> ObserverWeaponCueDelivery {
        let allocator = NetworkIdAllocator::new();
        let id = ShotId::from_parts(7, 20, ActivationLane::Primary, 0);
        let cue = freeze_observer_weapon_cue(
            id,
            NetworkId(7),
            kind,
            None,
            Some("sound"),
            None,
            CueShot::default(),
            emitter,
            &allocator,
            0,
            None,
            Vec::new(),
        )
        .expect("valid cue");
        materialize_observer_weapon_cue(
            cue,
            &ClientReplication::new(),
            &mut EntityRegistry::new(),
            &[],
        )
        .expect("valid cue materializes")
    }

    /// Spawn `cues`' bursts in an empty level.
    fn burst(registry: &mut EntityRegistry, cues: &[ObserverWeaponCueDelivery]) {
        spawn_observer_impact_bursts(
            registry,
            cues,
            &mut ClientReplication::new(),
            &ObserverScene {
                level: &CollisionWorld::new(),
                movers: &[],
                poses: &EMPTY_MOVER_POSES,
                render_server_tick: None,
                tick_dt: 1.0 / 60.0,
            },
        );
    }

    #[test]
    fn observer_impact_cue_bursts_once_per_contact() {
        let contacts = vec![
            ImpactContact::new(Vec3::new(1.0, 0.0, 0.0), Vec3::X, None),
            ImpactContact::new(Vec3::new(2.0, 0.0, 0.0), Vec3::Y, None),
            ImpactContact::new(Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO, None),
        ];
        let cue = delivered(WeaponCueKind::Impact, &Emitter::Contacts(contacts));
        let mut registry = EntityRegistry::new();

        burst(&mut registry, &[cue]);

        assert_eq!(
            bursts_raised(&mut registry),
            [
                (Vec3::X, Vec3::X),
                (Vec3::X * 2.0, Vec3::Y),
                (Vec3::X * 3.0, Vec3::ZERO),
            ],
            "a contact with no normal still bursts"
        );
    }

    #[test]
    fn observer_cues_burst_once_per_cue_and_only_for_impact_contacts() {
        let one_contact = Emitter::Contacts(vec![ImpactContact::new(Vec3::ZERO, Vec3::Y, None)]);
        let impact = delivered(WeaponCueKind::Impact, &one_contact);
        let activate = delivered(WeaponCueKind::Activate, &one_contact);
        // A muzzle cue anchored on a missing entity materializes at its captured
        // origin, but it carries no surface and bursts nothing.
        let entity_anchored = delivered(
            WeaponCueKind::Activate,
            &Emitter::Entity {
                id: EntityId::from_raw(3),
                origin: Vec3::new(1.0, 2.0, 3.0),
            },
        );
        let mut registry = EntityRegistry::new();

        burst(&mut registry, &[activate, entity_anchored]);
        assert_eq!(bursts_raised(&mut registry).len(), 0);

        burst(&mut registry, &[impact]);
        assert_eq!(bursts_raised(&mut registry).len(), 1);
    }
}
