// Host-owned replicated projectile-flight presentation and descriptor materialization.
// See: context/lib/networking.md §Game-logic-owned apply invariant, §Phase boundaries

use std::collections::{BTreeSet, HashMap};

use glam::Vec3;
use postretro_combat_model::ShotId;
use postretro_entities::components::billboard_emitter::{BillboardEmitterComponent, LifetimeCurve};
use postretro_entities::components::light::{LightComponent, LightKind};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::sprite_visual::SpriteVisual;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{ProjectileBodyVisual, ProjectileDescriptor, ProjectileImpactLight};
use postretro_net::replication::ServerReplication;
use postretro_net::wire::{NetworkId, WireProjectilePresentation};

use crate::sim::{
    EnemyProjectilePresentationSpawn, RemoteProjectilePresentationLaunch,
    projectile_model_body_rotation,
};
use crate::sprite_collection::derive_collection_id;
use crate::weapon;

use super::{
    MarchRelease, NetworkIdAllocator, OpenAuthorizedShots, PROJECTILE_CONTACT_DESPAWN_REASON,
    ReplicableSet,
};

#[derive(Debug)]
enum PresentationFlight {
    /// The listen host already owns the gameplay projectile. Its hidden replica
    /// copies that source exactly so remote peers see the host's real trajectory.
    FollowGameplay {
        network_id: NetworkId,
        /// The source's normalized shot id, when it carries one.
        shot_id: Option<ShotId>,
        source: EntityId,
        pose_dirty: bool,
        contact_point: Option<Vec3>,
        endpoint: Option<EndpointPublication>,
    },
    /// A connected client's authority projectile runs only on that client. The
    /// host advances this visual along the launch direction frozen from the
    /// authorized shot (a late-admitted start's captured aim), never the live
    /// pawn aim, until the path ends or its shot retires. A `marched` flight,
    /// a client splash shot's, stands at its host march's cursor instead.
    StraightLine {
        network_id: NetworkId,
        shot_id: ShotId,
        direction: Vec3,
        speed: f32,
        remaining_range: f32,
        remaining_lifetime: f32,
        path_finished: bool,
        pose_dirty: bool,
        contact_point: Option<Vec3>,
        endpoint: Option<EndpointPublication>,
        impact_light: Option<ProjectileImpactLight>,
        /// A client splash shot's flight follows its host march instead of
        /// flying free (`splash_march`). Its blast flashes once at the blast
        /// point; its end publishes on the march's release.
        marched: bool,
        /// How the march ended, from its release until the flight reads it.
        march_release: Option<MarchRelease>,
    },
}

impl PresentationFlight {
    /// The shot this flight presents and its replicated id, when it has a shot.
    fn shot(&self) -> Option<(ShotId, NetworkId)> {
        match self {
            Self::FollowGameplay {
                network_id,
                shot_id,
                ..
            } => shot_id.map(|shot_id| (shot_id, *network_id)),
            Self::StraightLine {
                network_id,
                shot_id,
                ..
            } => Some((*shot_id, *network_id)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct EndpointPublication {
    reason: u8,
    baseline_before: Option<u32>,
    requires_new_baseline: bool,
    required_baseline: Option<u32>,
}

/// Host-owned state for presentation-only flight entities. The entities themselves
/// carry only Transform, provenance, and visual components; this side table is the
/// deliberately non-gameplay flight driver.
#[derive(Debug, Default)]
pub struct HostProjectilePresentations {
    flights: HashMap<EntityId, PresentationFlight>,
    /// Shots whose flight retired, so an impact cue published after the
    /// retirement still names its projectile: kept through the tick it retired
    /// on, and while its shot's authorization or march stays open, so a late
    /// HIT or a march released after its flight ended still finds it.
    retired_shots: Vec<(ShotId, NetworkId)>,
}

/// Host-local source facts for one gameplay projectile mirror. The source's class
/// becomes the existing snapshot `entity_class`; it never alters gameplay state.
pub(crate) struct GameplayProjectilePresentationSource<'a> {
    pub(crate) projectile_id: EntityId,
    pub(crate) descriptor_class: &'a str,
    pub(crate) spawn_tick: u32,
}

impl HostProjectilePresentations {
    /// Despawn every presentation flight: the host ended its session, so no
    /// remote peer watches them and nothing will advance them again.
    pub fn despawn_all(&mut self, registry: &mut EntityRegistry) {
        for (id, _) in self.flights.drain() {
            let _ = registry.despawn(id);
        }
        self.retired_shots.clear();
    }

    /// The network id of the projectile presentation flying `shot_id`, the
    /// shot's whole normalized id, also once that flight retired (see
    /// `retired_shots`). `None` for a shot with no presentation: hitscan, or a
    /// mirror never made because no client was registered.
    pub fn presentation_for_shot(&self, shot_id: ShotId) -> Option<NetworkId> {
        self.flights
            .values()
            .filter_map(PresentationFlight::shot)
            .chain(self.retired_shots.iter().copied())
            .find_map(|(shot, network_id)| (shot == shot_id).then_some(network_id))
    }

    /// Retain a validated contact endpoint on the matching remote-fire visual.
    /// Unknown or already-retired shots are ignored, so contact state cannot leak
    /// forward into a later presentation.
    pub fn note_contact(&mut self, shot_id: ShotId, point: Vec3) {
        for flight in self.flights.values_mut() {
            if let PresentationFlight::StraightLine {
                shot_id: live,
                contact_point,
                ..
            } = flight
                && *live == shot_id
            {
                *contact_point = Some(point);
                return;
            }
        }
    }

    /// Retain how a client splash shot's march ended on its marched flight.
    /// Unknown or already-retired shots are ignored.
    pub fn note_march_release(&mut self, shot_id: ShotId, release: MarchRelease) {
        for flight in self.flights.values_mut() {
            if let PresentationFlight::StraightLine {
                shot_id: live,
                march_release,
                ..
            } = flight
                && *live == shot_id
            {
                *march_release = Some(release);
                return;
            }
        }
    }

    /// Record that a listen-host gameplay projectile resolved a real contact.
    /// Only a live matching mirror retains it; a host with no participants has no
    /// mirror and therefore no historic marker to replay after a later join.
    pub fn note_gameplay_contact(&mut self, projectile: EntityId, point: Vec3) {
        for flight in self.flights.values_mut() {
            if let PresentationFlight::FollowGameplay {
                source,
                contact_point,
                ..
            } = flight
                && *source == projectile
            {
                *contact_point = Some(point);
                return;
            }
        }
    }

    /// Spawn and register a remote-fire visual, excluding the firing client before
    /// that recipient's next snapshot can establish a baseline for it.
    pub fn spawn_remote(
        &mut self,
        registry: &mut EntityRegistry,
        allocator: &mut NetworkIdAllocator,
        replicable: &mut ReplicableSet,
        replication: &mut ServerReplication,
        launch: &RemoteProjectilePresentationLaunch,
        spawn_tick: u32,
    ) {
        let facts = WireProjectilePresentation {
            sprite_size: match &launch.projectile.visual.body {
                ProjectileBodyVisual::Sprite { size, .. } => Some(*size),
                ProjectileBodyVisual::Model { .. } => None,
            },
            model_scale: launch.model_scale,
            shot_id: Some(super::wire_convert::shot_id_to_wire(launch.shot_id)),
        };
        if !facts.is_valid() {
            return;
        }
        let Some(id) = spawn_presentation_entity(
            registry,
            Transform {
                position: launch.origin,
                rotation: projectile_model_body_rotation(
                    &launch.projectile.visual.body,
                    launch.direction,
                ),
                scale: if matches!(
                    launch.projectile.visual.body,
                    ProjectileBodyVisual::Model { .. }
                ) {
                    Vec3::splat(launch.model_scale)
                } else {
                    Vec3::ONE
                },
            },
            &launch.descriptor_class,
            Some(&launch.projectile),
            spawn_tick,
        ) else {
            return;
        };
        let network_id = allocator.stamp(id);
        replicable.register_projectile_presentation(id, facts);
        replication.exclude_entity_for_client(launch.owner_client_id, network_id.0);
        self.flights.insert(
            id,
            PresentationFlight::StraightLine {
                network_id,
                shot_id: launch.shot_id,
                direction: launch.direction,
                speed: launch.projectile.speed,
                remaining_range: launch.range,
                remaining_lifetime: launch.projectile.lifetime_ms / 1_000.0,
                path_finished: false,
                pose_dirty: true,
                contact_point: None,
                endpoint: None,
                impact_light: launch.projectile.visual.impact_light.clone(),
                marched: false,
                march_release: None,
            },
        );
    }

    /// Mirror a newly spawned listen-host gameplay projectile for clients. The host
    /// intentionally attaches no visual components to this entity: the host already
    /// renders the gameplay source, while recipients materialize visuals locally
    /// from the replicated descriptor class.
    pub fn mirror_local_gameplay_projectile(
        &mut self,
        registry: &mut EntityRegistry,
        allocator: &mut NetworkIdAllocator,
        replicable: &mut ReplicableSet,
        replication: &ServerReplication,
        projectile_id: EntityId,
        spawn_tick: u32,
    ) {
        let Some(descriptor_class) =
            local_projectile_presentation_descriptor_class(registry, projectile_id)
        else {
            return;
        };
        self.mirror_gameplay_projectile_with_descriptor_class(
            registry,
            allocator,
            replicable,
            replication,
            GameplayProjectilePresentationSource {
                projectile_id,
                descriptor_class: &descriptor_class,
                spawn_tick,
            },
        );
    }

    /// Mirror a host-authoritative gameplay projectile whose descriptor class is
    /// supplied by the producer. Enemy projectiles deliberately use the resolved
    /// weapon name here: their `owner_weapon` is the enemy damage-provenance id,
    /// not a descriptor-backed wieldable entity.
    pub(crate) fn mirror_gameplay_projectile_with_descriptor_class(
        &mut self,
        registry: &mut EntityRegistry,
        allocator: &mut NetworkIdAllocator,
        replicable: &mut ReplicableSet,
        replication: &ServerReplication,
        source: GameplayProjectilePresentationSource<'_>,
    ) {
        let Some(transform) = gameplay_projectile_transform(registry, source.projectile_id) else {
            return;
        };
        // Canonicalize once while the source owner still has its stable mapping.
        // Delayed contacts retain this id even if that owner later despawns.
        let Ok(mut projectile) = registry
            .get_component::<ProjectileComponent>(source.projectile_id)
            .cloned()
        else {
            return;
        };
        if let Some(shot_id) = projectile.source_shot {
            let shot_id =
                super::weapon_cues::observer_shot_id(allocator, projectile.owner_pawn, shot_id);
            projectile.source_shot = Some(shot_id);
            let _ = registry.set_component(source.projectile_id, projectile.clone());
        }
        let facts = WireProjectilePresentation {
            sprite_size: registry
                .get_component::<SpriteVisual>(source.projectile_id)
                .ok()
                .map(|visual| visual.size),
            model_scale: transform.scale.x,
            shot_id: projectile
                .source_shot
                .map(super::wire_convert::shot_id_to_wire),
        };
        if !facts.is_valid() {
            return;
        }

        if !replication.has_registered_clients() || source.descriptor_class.is_empty() {
            return;
        }
        let Some(id) = spawn_presentation_entity(
            registry,
            transform,
            source.descriptor_class,
            None,
            source.spawn_tick,
        ) else {
            return;
        };
        let network_id = allocator.stamp(id);
        replicable.register_projectile_presentation(id, facts);
        self.flights.insert(
            id,
            PresentationFlight::FollowGameplay {
                network_id,
                shot_id: projectile.source_shot,
                source: source.projectile_id,
                pose_dirty: true,
                contact_point: None,
                endpoint: None,
            },
        );
    }

    /// Mirror every enemy projectile surfaced by one fixed tick. Each source keeps
    /// its own resolved weapon class; registry exhaustion refuses only that mirror.
    pub fn mirror_enemy_gameplay_projectiles(
        &mut self,
        registry: &mut EntityRegistry,
        allocator: &mut NetworkIdAllocator,
        replicable: &mut ReplicableSet,
        replication: &ServerReplication,
        spawns: &[EnemyProjectilePresentationSpawn],
        spawn_tick: u32,
    ) {
        for spawn in spawns {
            self.mirror_gameplay_projectile_with_descriptor_class(
                registry,
                allocator,
                replicable,
                replication,
                GameplayProjectilePresentationSource {
                    projectile_id: spawn.projectile,
                    descriptor_class: &spawn.descriptor_class,
                    spawn_tick,
                },
            );
        }
    }

    /// Mark each live pose as represented by the baseline replication just
    /// ingested. This is not a delivery signal: endpoint retirement still waits
    /// for recipient acknowledgments of that exact-or-newer baseline.
    pub fn mark_current_poses_ingested(&mut self) {
        for flight in self.flights.values_mut() {
            match flight {
                PresentationFlight::FollowGameplay { pose_dirty, .. }
                | PresentationFlight::StraightLine { pose_dirty, .. } => {
                    *pose_dirty = false;
                }
            }
        }
    }

    /// Advance independent remote-fire visuals and host-local mirrors. Nominal path
    /// completion holds while shot authorization remains open, and a shot retired
    /// with no contact still flies to its nominal end. A marched flight instead
    /// stands at its march's cursor and ends where the march releases. A remote
    /// flight stops drawing on the host on the frame it reaches its contact. Every
    /// terminal pose then remains replicated until all intended recipients
    /// acknowledge its current baseline; only the following tombstone may retire it.
    pub fn advance(
        &mut self,
        registry: &mut EntityRegistry,
        allocator: &mut NetworkIdAllocator,
        replicable: &mut ReplicableSet,
        replication: &mut ServerReplication,
        open_shots: &OpenAuthorizedShots,
        dt: f32,
    ) {
        let mut despawn = Vec::new();
        let mut host_flashes = Vec::new();
        self.retired_shots.retain(|(shot, _)| {
            open_shots.get(*shot).is_some() || open_shots.march(*shot).is_some()
        });

        for (&id, flight) in &mut self.flights {
            let Some(network_id) = allocator.network_id_for_entity(id).map(|id| id.0) else {
                despawn.push((id, 0));
                continue;
            };
            let retire_reason = match flight {
                PresentationFlight::FollowGameplay {
                    source,
                    pose_dirty,
                    contact_point,
                    endpoint,
                    ..
                } => {
                    if endpoint.is_none() {
                        if let Some(point) = contact_point.take() {
                            let changed = set_presentation_endpoint(registry, id, point);
                            *pose_dirty |= changed;
                            *endpoint = Some(begin_endpoint_publication(
                                replication,
                                network_id,
                                PROJECTILE_CONTACT_DESPAWN_REASON,
                                *pose_dirty,
                            ));
                        } else if let Ok(transform) =
                            registry.get_component::<Transform>(*source).cloned()
                        {
                            let changed = registry
                                .get_component::<Transform>(id)
                                .is_ok_and(|current| *current != transform);
                            let _ = registry.set_component(id, transform);
                            *pose_dirty |= changed;
                        } else {
                            *endpoint = Some(begin_endpoint_publication(
                                replication,
                                network_id,
                                0,
                                *pose_dirty,
                            ));
                        }
                    }
                    endpoint
                        .as_mut()
                        .and_then(|endpoint| endpoint_ready(replication, network_id, endpoint))
                }
                PresentationFlight::StraightLine {
                    network_id: _,
                    shot_id,
                    direction,
                    speed,
                    remaining_range,
                    remaining_lifetime,
                    path_finished,
                    pose_dirty,
                    contact_point,
                    endpoint,
                    impact_light,
                    marched,
                    march_release,
                } => {
                    let march = open_shots.march(*shot_id);
                    // A march can release on the first tick this flight is
                    // advanced, before it was ever seen open.
                    *marched |= march.is_some() || march_release.is_some();
                    if *marched {
                        let pose = registry
                            .get_component::<Transform>(id)
                            .ok()
                            .map(|transform| transform.position);
                        if let Some(release) = march_release.take() {
                            if endpoint.is_none() {
                                let end = release.flight_end(pose, *direction);
                                *pose_dirty |= set_presentation_endpoint(registry, id, end.point);
                                *path_finished = true;
                                // The blast presents on its release: the host
                                // flashes it once at the blast point and stops
                                // drawing the flight there.
                                if let Some(blast) = release.blast {
                                    if let Some(config) = impact_light.clone() {
                                        host_flashes.push((blast, config));
                                    }
                                    let _ = registry.set_drawn(id, false);
                                }
                                // Observers flash from the contact reason at
                                // the end pose, so only an end at the blast
                                // carries it; one standing past the blast
                                // flashes at the blast through its matched
                                // impact cue instead.
                                *endpoint = Some(begin_endpoint_publication(
                                    replication,
                                    network_id,
                                    if end.at_blast {
                                        PROJECTILE_CONTACT_DESPAWN_REASON
                                    } else {
                                        0
                                    },
                                    *pose_dirty,
                                ));
                            }
                        } else if endpoint.is_none() {
                            match march {
                                // Stand at the cursor. A march that found its
                                // contact stops drawing there; the flight's end
                                // publishes on the release, which settles
                                // whether and where the blast lands.
                                Some(march) => {
                                    let cursor = march.cursor();
                                    *pose_dirty |= set_presentation_endpoint(registry, id, cursor);
                                    *path_finished = march.resolved();
                                    if march.contact.is_some() {
                                        let _ = registry.set_drawn(id, false);
                                    }
                                }
                                // One gone without a release ends it where it
                                // stands, unflashed.
                                None => {
                                    *path_finished = true;
                                    *endpoint = Some(begin_endpoint_publication(
                                        replication,
                                        network_id,
                                        0,
                                        *pose_dirty,
                                    ));
                                }
                            }
                        }
                        endpoint
                            .as_mut()
                            .and_then(|endpoint| endpoint_ready(replication, network_id, endpoint))
                    } else {
                        if endpoint.is_none()
                            && let Some(point) = contact_point.take()
                        {
                            let changed = set_presentation_endpoint(registry, id, point);
                            *pose_dirty |= changed;
                            *path_finished = true;
                            if let Some(config) = impact_light.clone() {
                                host_flashes.push((point, config));
                            }
                            // The body, trail and light stop drawing on the
                            // contact frame; the entity keeps replicating its
                            // end pose until every recipient acknowledges it.
                            let _ = registry.set_drawn(id, false);
                            *endpoint = Some(begin_endpoint_publication(
                                replication,
                                network_id,
                                PROJECTILE_CONTACT_DESPAWN_REASON,
                                *pose_dirty,
                            ));
                        }

                        if endpoint.is_none() && !*path_finished {
                            let before = registry
                                .get_component::<Transform>(id)
                                .ok()
                                .map(|transform| transform.position);
                            *path_finished = !advance_straight_line_visual(
                                registry,
                                id,
                                *direction,
                                *speed,
                                remaining_range,
                                remaining_lifetime,
                                dt,
                            );
                            let after = registry
                                .get_component::<Transform>(id)
                                .ok()
                                .map(|transform| transform.position);
                            *pose_dirty |= before != after;
                        }

                        // A finished path remains live while its authorized shot is
                        // retained. A later valid contact may still replace this nominal
                        // endpoint and must not lose its observer flash. A shot retired
                        // with no contact (an early empty declaration, a late-admitted
                        // FIRE) still flies to its nominal end before that end publishes.
                        if endpoint.is_none()
                            && *path_finished
                            && open_shots.get(*shot_id).is_none()
                        {
                            *endpoint = Some(begin_endpoint_publication(
                                replication,
                                network_id,
                                0,
                                *pose_dirty,
                            ));
                        }
                        endpoint
                            .as_mut()
                            .and_then(|endpoint| endpoint_ready(replication, network_id, endpoint))
                    }
                }
            };
            if let Some(reason) = retire_reason {
                despawn.push((id, reason));
            }
        }

        for (point, config) in host_flashes {
            weapon::spawn_projectile_impact_light(registry, point, &config);
        }
        for (id, despawn_reason) in despawn {
            if let Some(shot) = self.flights.remove(&id).and_then(|flight| flight.shot()) {
                self.retired_shots.push(shot);
            }
            if despawn_reason != 0
                && let Some(network_id) = allocator.network_id_for_entity(id)
            {
                replication.set_next_despawn_reason(network_id.0, despawn_reason);
            }
            let _ = registry.despawn(id);
            replicable.unregister(id);
            allocator.forget(id);
        }
    }
}

fn begin_endpoint_publication(
    replication: &ServerReplication,
    network_id: u32,
    reason: u8,
    requires_new_baseline: bool,
) -> EndpointPublication {
    EndpointPublication {
        reason,
        baseline_before: replication.current_baseline_id(network_id),
        requires_new_baseline,
        required_baseline: None,
    }
}

fn endpoint_ready(
    replication: &ServerReplication,
    network_id: u32,
    endpoint: &mut EndpointPublication,
) -> Option<u8> {
    let baseline_id = match endpoint.required_baseline {
        Some(baseline_id) => baseline_id,
        None => {
            let baseline_id = replication.current_baseline_id(network_id)?;
            if endpoint.requires_new_baseline && endpoint.baseline_before == Some(baseline_id) {
                return None;
            }
            endpoint.required_baseline = Some(baseline_id);
            baseline_id
        }
    };
    replication
        .baseline_acked_by_all_recipients(network_id, baseline_id)
        .then_some(endpoint.reason)
}

fn set_presentation_endpoint(registry: &mut EntityRegistry, id: EntityId, point: Vec3) -> bool {
    let Ok(mut transform) = registry.get_component::<Transform>(id).cloned() else {
        return false;
    };
    let changed = transform.position != point;
    transform.position = point;
    let _ = registry.set_component(id, transform);
    changed
}

fn local_projectile_presentation_descriptor_class(
    registry: &EntityRegistry,
    projectile_id: EntityId,
) -> Option<String> {
    let projectile = registry
        .get_component::<ProjectileComponent>(projectile_id)
        .ok()?;
    let descriptor_class = registry
        .get_component::<DescriptorProvenance>(projectile.owner_weapon)
        .ok()?
        .canonical_name
        .clone();
    (!descriptor_class.is_empty()).then_some(descriptor_class)
}

fn gameplay_projectile_transform(
    registry: &EntityRegistry,
    projectile_id: EntityId,
) -> Option<Transform> {
    registry
        .get_component::<ProjectileComponent>(projectile_id)
        .ok()?;
    registry
        .get_component::<Transform>(projectile_id)
        .ok()
        .copied()
}

fn advance_straight_line_visual(
    registry: &mut EntityRegistry,
    id: EntityId,
    direction: Vec3,
    speed: f32,
    remaining_range: &mut f32,
    remaining_lifetime: &mut f32,
    dt: f32,
) -> bool {
    if !dt.is_finite()
        || dt <= 0.0
        || !speed.is_finite()
        || speed <= 0.0
        || !remaining_range.is_finite()
        || !remaining_lifetime.is_finite()
        || *remaining_range <= 0.0
        || *remaining_lifetime <= 0.0
    {
        return false;
    }
    let max_step = (speed * dt)
        .min(*remaining_range)
        .min(speed * *remaining_lifetime);
    if !max_step.is_finite() || max_step <= 0.0 {
        return false;
    }
    let Ok(mut transform) = registry.get_component::<Transform>(id).cloned() else {
        return false;
    };
    transform.position += direction * max_step;
    let _ = registry.set_component(id, transform);
    *remaining_range -= max_step;
    *remaining_lifetime -= dt;

    *remaining_range > 0.0 && *remaining_lifetime > 0.0
}

fn spawn_presentation_entity(
    registry: &mut EntityRegistry,
    transform: Transform,
    descriptor_class: &str,
    visual: Option<&ProjectileDescriptor>,
    spawn_tick: u32,
) -> Option<EntityId> {
    let Some(id) = registry.try_spawn(transform, &[]) else {
        log::warn!("[Net] entity registry exhausted; dropping projectile presentation");
        return None;
    };
    let _ = registry.set_component(
        id,
        DescriptorProvenance {
            canonical_name: descriptor_class.to_string(),
            owned_components: BTreeSet::new(),
            map_overrides: BTreeSet::new(),
            spawn_path: DescriptorSpawnPath::ProjectilePresentation,
        },
    );
    if let Some(visual) = visual {
        attach_projectile_visual_components(registry, id, visual, spawn_tick);
    }
    Some(id)
}

/// Apply absolute frozen facts after local assets materialize or a delta arrives.
/// Sprite rendering reads SpriteVisual.size; mesh rendering reads Transform.scale.
pub(super) fn apply_projectile_presentation_facts(
    registry: &mut EntityRegistry,
    id: EntityId,
    facts: WireProjectilePresentation,
) {
    if let Some(size) = facts.sprite_size {
        if let Ok(mut visual) = registry.get_component::<SpriteVisual>(id).cloned() {
            visual.size = size;
            let _ = registry.set_component(id, visual);
        }
    } else if let Ok(mut transform) = registry.get_component::<Transform>(id).copied() {
        transform.scale = Vec3::splat(facts.model_scale);
        let _ = registry.set_component(id, transform);
    }
}

/// Attach the descriptor's body and optional trail without adding simulation state.
/// Both host remote-observer entities and client materialized copies use this exact
/// visual-only shape.
pub(super) fn attach_projectile_visual_components(
    registry: &mut EntityRegistry,
    id: EntityId,
    projectile: &ProjectileDescriptor,
    spawn_tick: u32,
) {
    match &projectile.visual.body {
        ProjectileBodyVisual::Sprite {
            sprite,
            size,
            opacity,
            rotation,
            tint,
            emissive,
            frame_duration_ms,
        } => {
            let _ = registry.set_component(
                id,
                SpriteVisual {
                    collection: derive_collection_id(
                        sprite,
                        None,
                        *frame_duration_ms,
                        *emissive,
                        None,
                        None,
                    ),
                    size: *size,
                    opacity: *opacity,
                    rotation: *rotation,
                    tint: *tint,
                },
            );
        }
        ProjectileBodyVisual::Model { model } => {
            let _ = registry.set_component(id, MeshComponent::stateless(model.clone()));
        }
    }
    if let Some(trail) = projectile.visual.trail.as_ref() {
        let _ = registry.set_component(
            id,
            BillboardEmitterComponent {
                rate: trail.rate,
                burst: trail.burst,
                spread: trail.spread,
                lifetime: trail.lifetime,
                velocity: trail.velocity,
                buoyancy: trail.buoyancy,
                drag: trail.drag,
                size_over_lifetime: LifetimeCurve::from(trail.size_over_lifetime.clone()),
                opacity_over_lifetime: LifetimeCurve::from(trail.opacity_over_lifetime.clone()),
                color: trail.color,
                sprite: trail.sprite.clone(),
                spin_rate: trail.spin_rate,
                spin_animation: trail.spin_animation.as_ref().map(|animation| {
                    postretro_entities::components::billboard_emitter::SpinAnimation {
                        duration: animation.duration,
                        rate_curve: animation.rate_curve.clone(),
                    }
                }),
            },
        );
    }
    if let Some(light) = projectile.visual.light.as_ref() {
        let origin = registry
            .get_component::<Transform>(id)
            .map(|transform| transform.position.to_array())
            .unwrap_or([0.0; 3]);
        let _ = registry.set_component(
            id,
            LightComponent {
                origin,
                light_type: LightKind::Point,
                intensity: light.intensity,
                color: light.color,
                falloff_model: light.falloff_model,
                falloff_range: light.falloff_range,
                cone_angle_inner: None,
                cone_angle_outer: None,
                cone_direction: None,
                is_dynamic: true,
                animated_slot: None,
                follow_transform: true,
                carrier: None,
                animation: None,
            },
        );
    }

    // This state is presentation-local: the body cadence comes from shared
    // descriptor content, while elapsed age is derived from the host's fixed-tick
    // epoch. Keeping it in the registry side table avoids a wire-format field.
    if registry.projectile_presentation_age(id).is_err() {
        let flipbook_active = matches!(
            &projectile.visual.body,
            ProjectileBodyVisual::Sprite {
                frame_duration_ms: Some(_),
                ..
            }
        );
        let _ = registry.set_projectile_presentation_age(
            id,
            postretro_entities::components::projectile::ProjectilePresentationAge {
                spawn_tick,
                flipbook_active,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netcode::replication::produce_owned_snapshots;
    use crate::netcode::{ClientReplication, HostCommandQueues, MovementOwners};
    use postretro_combat_model::AuthorizedShot;
    use postretro_entities::components::deferred_effect::{
        DeferredEffectComponent, DeferredEffectKind,
    };
    use postretro_entities::{ComponentKind, EntityTypeDescriptor};
    use postretro_foundation::{
        ProjectileBodyVisual, ProjectileImpactLight, ProjectileLight, ProjectileVisual,
        ResolutionMode, WeaponDescriptor,
    };
    use postretro_test_log_capture::LogCapture;

    const FIRING_CLIENT: u64 = 7;
    const OBSERVING_CLIENT: u64 = 8;

    fn descriptor() -> ProjectileDescriptor {
        ProjectileDescriptor {
            ghost: false,
            speed: 4.0,
            radius: 0.1,
            lifetime_ms: 1_000.0,
            visual: ProjectileVisual {
                body: ProjectileBodyVisual::Sprite {
                    sprite: "sprites/projectiles/remote-bolt.png".to_string(),
                    size: 0.2,
                    opacity: 1.0,
                    rotation: 0.0,
                    tint: [0.4, 0.8, 1.0],
                    emissive: 0.0,
                    frame_duration_ms: None,
                },
                trail: None,
                light: None,
                impact_light: None,
            },
        }
    }

    fn model_descriptor() -> ProjectileDescriptor {
        let mut descriptor = descriptor();
        descriptor.visual.body = ProjectileBodyVisual::Model {
            model: "models/projectiles/rocket.gltf".to_string(),
        };
        descriptor
    }

    fn projectile_body_collection_id(projectile: &ProjectileDescriptor) -> String {
        let ProjectileBodyVisual::Sprite {
            sprite,
            emissive,
            frame_duration_ms,
            ..
        } = &projectile.visual.body
        else {
            panic!("test fixture must use a sprite projectile body");
        };
        derive_collection_id(sprite, None, *frame_duration_ms, *emissive, None, None)
    }

    fn projectile_visual_descriptor() -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("test_remote_projectile".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            movement: None,
            weapon: Some(WeaponDescriptor {
                sounds: None,
                knockback: None,
                damage: 10.0,
                pellet_count: 1,
                spread_degrees: 0.0,
                bloom_per_shot_degrees: 0.0,
                bloom_max_degrees: 0.0,
                bloom_decay_degrees_per_second: 0.0,
                bloom_decay_delay_ms: 0.0,
                movement_spread_degrees: 0.0,
                spread_vertical_bias: 0.0,
                range: 12.0,
                primary: postretro_foundation::WeaponActivationDescriptor::single(
                    postretro_foundation::ActivationTrigger::Press,
                    1.0,
                ),
                secondary: None,
                resolution: ResolutionMode::Projectile,
                projectile: Some(descriptor()),
                splash: None,
                credit_source: None,
                viewmodel: None,
                placement: None,
                muzzle_offset: None,
                resource: None,
                lower_ms: 0,
                raise_ms: 0,
                block_during_reload: None,
                damage_type: None,
            }),
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
        }
    }

    fn model_projectile_visual_descriptor() -> EntityTypeDescriptor {
        let mut descriptor = projectile_visual_descriptor();
        descriptor
            .weapon
            .as_mut()
            .expect("test descriptor declares its projectile weapon")
            .projectile = Some(model_descriptor());
        descriptor
    }

    fn projectile_visual_descriptor_named(
        canonical_name: &str,
        sprite: &str,
    ) -> EntityTypeDescriptor {
        let mut descriptor = projectile_visual_descriptor();
        descriptor.canonical_name = Some(canonical_name.to_string());
        let body = &mut descriptor
            .weapon
            .as_mut()
            .expect("test descriptor declares a weapon")
            .projectile
            .as_mut()
            .expect("test weapon declares a projectile")
            .visual
            .body;
        let ProjectileBodyVisual::Sprite {
            sprite: body_sprite,
            ..
        } = body
        else {
            unreachable!("the shared test descriptor has a sprite body");
        };
        *body_sprite = sprite.to_string();
        descriptor
    }

    fn spawn_enemy_gameplay_projectile(
        registry: &mut EntityRegistry,
        owner: EntityId,
        position: Vec3,
    ) -> EntityId {
        let projectile = registry.spawn(Transform {
            position,
            ..Transform::default()
        });
        registry
            .set_component(
                projectile,
                ProjectileComponent {
                    source_sounds: None,
                    predicted_visible: true,
                    source_action: None,
                    source_shot: None,
                    knockback_impulse: [0.0; 3],
                    direction: Vec3::NEG_Z.to_array(),
                    speed: 4.0,
                    radius: 0.1,
                    remaining_range: 12.0,
                    remaining_lifetime: 1.0,
                    damage: 10.0,
                    credit_source: "enemy.rifle".to_string(),
                    owner_pawn: owner,
                    owner_life: 0,
                    owner_weapon: owner,
                    attackerless: false,
                    spawned: true,
                    predicted_shot_id: None,
                    elapsed_flight_age: 0.0,
                    flipbook_active: false,
                    impact_light: None,
                    splash: None,
                    source_weapon: None,
                    activation: None,
                    damage_type: None,
                },
            )
            .expect("gameplay projectile accepts the common component");
        projectile
    }

    fn ack_current_entity_baseline(
        replication: &mut ServerReplication,
        client_id: u64,
        network_id: u32,
        tick: u32,
    ) {
        let sequence = replication.begin_batch();
        let snapshot = replication
            .encode_in_batch(client_id, tick, sequence)
            .expect("registered test recipient")
            .validate()
            .expect("test snapshot validates");
        let baseline_id = snapshot
            .records
            .iter()
            .find_map(|record| match record {
                postretro_net::wire::EntityRecord::FullBaseline {
                    network_id: id,
                    baseline_id,
                    ..
                } if *id == network_id => Some(*baseline_id),
                postretro_net::wire::EntityRecord::Delta {
                    network_id: id,
                    new_baseline_id,
                    ..
                } if *id == network_id => Some(*new_baseline_id),
                _ => None,
            })
            .expect("current entity baseline is present for its unacked recipient");
        replication.apply_ack(client_id, sequence, &[(network_id, baseline_id)], &[]);
    }

    // Regression: remote projectile presentations started with an identity
    // transform, so rigid projectile models did not face their replicated aim.
    #[test]
    fn remote_model_projectile_presentation_preserves_aim_orientation_through_replication() {
        let mut registry = EntityRegistry::new();
        let shot_id = ShotId::from_parts(
            (postretro_net::wire::NetworkId(4)).0,
            31,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let direction = Vec3::new(2.0, 1.0, -3.0).normalize();
        let origin = Vec3::new(1.0, 2.0, 3.0);
        let launch = RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 2.0,
            owner_client_id: FIRING_CLIENT,
            shot_id,
            origin,
            direction,
            range: 12.0,
            descriptor_class: "test_remote_projectile".to_string(),
            projectile: model_descriptor(),
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();

        presentations.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &launch,
            0,
        );
        let visual = *presentations
            .flights
            .keys()
            .next()
            .expect("remote fire creates one presentation entity");
        let initial = *registry
            .get_component::<Transform>(visual)
            .expect("presentation has a transform");
        assert!(
            (initial.rotation * Vec3::Z).distance(direction) <= 1.0e-6,
            "the host presentation aims its model along the remote launch direction"
        );
        assert!(initial.scale.distance(Vec3::splat(2.0)) < 1.0e-6);
        assert_eq!(
            registry
                .get_component::<MeshComponent>(visual)
                .expect("host presentation materializes the model body")
                .model,
            "models/projectiles/rocket.gltf"
        );

        let mut open_shots = OpenAuthorizedShots::new();
        open_shots.record(
            AuthorizedShot {
                sounds: None,
                action: None,
                source_weapon: None,
                knockback: None,
                shot_id,
                pawn: EntityId::from_raw(1),
                pawn_life: 0,
                weapon: EntityId::from_raw(2),
                fire_tick: 1,
                damage: 10.0,
                range: 12.0,
                pellet_count: 1,
                credit_source: "weapon.test.remote".to_string(),
                splash: None,
                projectile_radius: None,
                projectile_direction: None,
                projectile_speed: None,
                projectile_lifetime_seconds: None,
                projectile_tick_seconds: None,
                splash_on_path_tolerance: None,
                is_projectile: true,
                fire_origin: origin,
                timeout_budget_ticks: 180,
                damage_type: None,
            },
            FIRING_CLIENT,
        );
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.25,
        );
        let advanced = *registry
            .get_component::<Transform>(visual)
            .expect("presentation remains live after a flight step");
        assert!(
            advanced.position.distance(origin + direction) <= 1.0e-6,
            "the observer presentation advances along the same direction it renders"
        );
        assert!(
            (advanced.rotation * Vec3::Z).distance(direction) <= 1.0e-6,
            "straight-line presentation retains its launch orientation while flying"
        );

        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(snapshots);
        presentations.mark_current_poses_ingested();
        let sequence = replication.begin_batch();
        let observer_snapshot = replication
            .encode_in_batch(OBSERVING_CLIENT, 1, sequence)
            .expect("observer is registered")
            .validate()
            .expect("observer snapshot is valid");
        let mut observer_registry = EntityRegistry::new();
        let mut observer_replication = ClientReplication::new();
        let outcome =
            observer_replication.apply_snapshot(&mut observer_registry, &observer_snapshot);
        let remote = outcome
            .remote_entities
            .into_iter()
            .next()
            .expect("observer materializes the presentation descriptor");
        assert!(
            super::super::remote_materialize::materialize_armed_remote_projectile(
                &remote,
                &[model_projectile_visual_descriptor()],
                &mut observer_registry,
                0,
                observer_replication.projectile_presentation(remote.network_id),
            )
        );
        let observer_transform = observer_registry
            .get_component::<Transform>(remote.entity_id)
            .expect("observer applies the host transform");
        assert!(
            observer_transform.scale.distance(Vec3::splat(2.0)) < 1.0e-6,
            "model scale applies once"
        );
        assert!(
            (observer_transform.rotation * Vec3::Z).distance(direction) <= 1.0e-6,
            "the replicated visual keeps the model aligned with the firing aim"
        );
        observer_replication.sample_into_registry(&mut observer_registry, 1.0, 0.0);
        let presented = observer_registry
            .interpolated_transform(remote.entity_id, 0.5)
            .unwrap();
        assert!(presented.scale.distance(Vec3::splat(2.0)) < 1.0e-6);
        assert!((presented.rotation * Vec3::Z).distance(direction) < 1.0e-6);
    }

    #[test]
    fn charged_projectile_absolute_size_reaches_delta_refresh_and_midflight_late_join() {
        use postretro_net::wire::{EntityRecord, NetworkId, WireProjectilePresentation};
        let mut registry = EntityRegistry::new();
        let mut projectile = descriptor();
        if let ProjectileBodyVisual::Sprite { size, .. } = &mut projectile.visual.body {
            *size = 0.4;
        }
        let shot_id = ShotId::from_parts(7, 20, postretro_foundation::ActivationLane::Secondary, 0);
        let launch = RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 2.0,
            owner_client_id: FIRING_CLIENT,
            shot_id,
            origin: Vec3::ZERO,
            direction: Vec3::NEG_Z,
            range: 12.0,
            descriptor_class: "test_remote_projectile".into(),
            projectile,
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut server = ServerReplication::new();
        server.register_client(OBSERVING_CLIENT);
        let mut flights = HostProjectilePresentations::default();
        flights.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut server,
            &launch,
            0,
        );
        let visual = *flights.flights.keys().next().unwrap();
        let network = allocator.network_id_for_entity(visual).unwrap();
        let mut client_registry = EntityRegistry::new();
        let mut client = ClientReplication::new();
        server.ingest_tick(produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        ));
        flights.mark_current_poses_ingested();
        let first = server
            .encode_for_client(OBSERVING_CLIENT, 1)
            .unwrap()
            .validate()
            .unwrap();
        let outcome = client.apply_snapshot(&mut client_registry, &first);
        let remote = &outcome.remote_entities[0];
        assert!(
            super::super::remote_materialize::materialize_armed_remote_projectile(
                remote,
                &[projectile_visual_descriptor()],
                &mut client_registry,
                0,
                client.projectile_presentation(network)
            )
        );
        let client_visual = remote.entity_id;
        assert!(
            (client_registry
                .get_component::<SpriteVisual>(client_visual)
                .unwrap()
                .size
                - 0.4)
                .abs()
                < 1.0e-6
        );
        let ack = outcome.ack.unwrap();
        server.apply_ack(
            OBSERVING_CLIENT,
            ack.latest_snapshot_sequence,
            &ack.entity_baselines,
            &ack.despawn_tombstones,
        );
        flights.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut server,
            &OpenAuthorizedShots::new(),
            0.25,
        );
        let position = registry
            .get_component::<Transform>(visual)
            .unwrap()
            .position;
        assert!(
            position.distance(Vec3::NEG_Z) < 1.0e-6,
            "size does not alter speed/range"
        );
        server.ingest_tick(produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        ));
        flights.mark_current_poses_ingested();
        let delta = server
            .encode_for_client(OBSERVING_CLIENT, 2)
            .unwrap()
            .validate()
            .unwrap();
        assert!(matches!(delta.records[0], EntityRecord::Delta { .. }));
        let delta_outcome = client.apply_snapshot(&mut client_registry, &delta);
        assert!(
            (client_registry
                .get_component::<SpriteVisual>(client_visual)
                .unwrap()
                .size
                - 0.4)
                .abs()
                < 1.0e-6
        );
        let ack = delta_outcome.ack.unwrap();
        server.apply_ack(
            OBSERVING_CLIENT,
            ack.latest_snapshot_sequence,
            &ack.entity_baselines,
            &ack.despawn_tombstones,
        );
        server.register_client(42);
        let late_seed = server.encode_for_client(42, 2).unwrap().validate().unwrap();
        let mut late_registry = EntityRegistry::new();
        let mut late_client = ClientReplication::new();
        let late_outcome = late_client.apply_snapshot(&mut late_registry, &late_seed);
        let late_remote = &late_outcome.remote_entities[0];
        assert!(
            super::super::remote_materialize::materialize_armed_remote_projectile(
                late_remote,
                &[projectile_visual_descriptor()],
                &mut late_registry,
                0,
                late_client.projectile_presentation(network)
            )
        );
        assert!(
            (late_registry
                .get_component::<SpriteVisual>(late_remote.entity_id)
                .unwrap()
                .size
                - 0.4)
                .abs()
                < 1.0e-6
        );
        assert!(
            late_registry
                .get_component::<Transform>(late_remote.entity_id)
                .unwrap()
                .position
                .distance(position)
                < 1.0e-6
        );
        assert_eq!(
            late_client
                .projectile_presentation(network)
                .unwrap()
                .shot_id,
            Some(super::super::wire_convert::shot_id_to_wire(shot_id))
        );
        server.request_refresh(OBSERVING_CLIENT, network.0, 0);
        let refresh = server
            .encode_for_client(OBSERVING_CLIENT, 3)
            .unwrap()
            .validate()
            .unwrap();
        assert!(matches!(
            refresh.records[0],
            EntityRecord::FullBaseline { .. }
        ));
        client.apply_snapshot(&mut client_registry, &refresh);
        assert!(
            (client_registry
                .get_component::<SpriteVisual>(client_visual)
                .unwrap()
                .size
                - 0.4)
                .abs()
                < 1.0e-6,
            "refresh cannot multiply an existing visual"
        );
        let WireProjectilePresentation {
            shot_id: frozen_id, ..
        } = client
            .projectile_presentation(NetworkId(network.0))
            .unwrap();
        assert_eq!(
            frozen_id,
            Some(super::super::wire_convert::shot_id_to_wire(shot_id))
        );
        let mut corrected = client.projectile_presentation(network).unwrap();
        corrected.sprite_size = Some(0.6);
        replicable.register_projectile_presentation(visual, corrected);
        server.ingest_tick(produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        ));
        let corrected = server
            .encode_for_client(OBSERVING_CLIENT, 4)
            .unwrap()
            .validate()
            .unwrap();
        client.apply_snapshot(&mut client_registry, &corrected);
        assert!(
            (client_registry
                .get_component::<SpriteVisual>(client_visual)
                .unwrap()
                .size
                - 0.6)
                .abs()
                < 1.0e-6,
            "changed facts update an already materialized body absolutely"
        );
        assert_eq!(
            client_registry
                .iter_with_kind(ComponentKind::Projectile)
                .count(),
            0
        );
    }

    #[test]
    fn enemy_gameplay_mirror_uses_the_resolved_weapon_class_not_enemy_provenance() {
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Transform::default());
        registry
            .set_component(
                enemy,
                DescriptorProvenance {
                    canonical_name: "limitator".to_string(),
                    owned_components: BTreeSet::new(),
                    map_overrides: BTreeSet::new(),
                    spawn_path: DescriptorSpawnPath::MapPlacement,
                },
            )
            .expect("enemy accepts its authored provenance");
        let source = registry.spawn(Transform {
            position: Vec3::new(1.0, 2.0, 3.0),
            ..Transform::default()
        });
        registry
            .set_component(
                source,
                ProjectileComponent {
                    source_sounds: None,
                    predicted_visible: true,
                    source_action: None,
                    source_shot: None,
                    knockback_impulse: [0.0; 3],
                    direction: Vec3::NEG_Z.to_array(),
                    speed: 4.0,
                    radius: 0.1,
                    remaining_range: 12.0,
                    remaining_lifetime: 1.0,
                    damage: 10.0,
                    credit_source: "enemy.rifle".to_string(),
                    owner_pawn: enemy,
                    owner_life: 0,
                    // Enemy projectiles preserve the enemy id for common impact
                    // damage provenance; it must never choose the visual class.
                    owner_weapon: enemy,
                    attackerless: false,
                    spawned: true,
                    predicted_shot_id: None,
                    elapsed_flight_age: 0.0,
                    flipbook_active: false,
                    impact_light: None,
                    splash: None,
                    source_weapon: None,
                    activation: None,
                    damage_type: None,
                },
            )
            .expect("gameplay projectile accepts the common component");
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();

        presentations.mirror_gameplay_projectile_with_descriptor_class(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &replication,
            GameplayProjectilePresentationSource {
                projectile_id: source,
                descriptor_class: "enemy_rifle",
                spawn_tick: 0,
            },
        );

        let visuals = presentations.flights.keys().copied().collect::<Vec<_>>();
        let [visual] = visuals.as_slice() else {
            panic!("enemy gameplay projectile creates one presentation mirror");
        };
        let host_provenance = registry
            .get_component::<DescriptorProvenance>(*visual)
            .expect("presentation carries a descriptor class");
        assert_eq!(host_provenance.canonical_name, "enemy_rifle");
        assert_ne!(host_provenance.canonical_name, "limitator");

        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(snapshots);
        let sequence = replication.begin_batch();
        let snapshot = replication
            .encode_in_batch(OBSERVING_CLIENT, 1, sequence)
            .expect("connected observer receives the mirror baseline")
            .validate()
            .expect("the existing snapshot layout accepts the mirror");
        assert!(snapshot.records.iter().any(|record| {
            matches!(
                record,
                postretro_net::wire::EntityRecord::FullBaseline {
                    entity_class: Some(entity_class),
                    ..
                } if entity_class == "projectile:enemy_rifle"
            )
        }));

        let mut observer_registry = EntityRegistry::new();
        let mut observer_replication = ClientReplication::new();
        let outcome = observer_replication.apply_snapshot(&mut observer_registry, &snapshot);
        let [remote] = outcome.remote_entities.as_slice() else {
            panic!("the existing Transform plus entity-class baseline creates one remote");
        };
        let mut weapon_descriptor = projectile_visual_descriptor();
        weapon_descriptor.canonical_name = Some("enemy_rifle".to_string());
        let expected_collection = projectile_body_collection_id(
            weapon_descriptor
                .weapon
                .as_ref()
                .expect("test descriptor declares a weapon")
                .projectile
                .as_ref()
                .expect("test weapon declares a projectile"),
        );
        assert!(
            super::super::remote_materialize::materialize_armed_remote_projectile(
                remote,
                &[weapon_descriptor],
                &mut observer_registry,
                0,
                observer_replication.projectile_presentation(remote.network_id),
            )
        );
        assert_eq!(
            observer_registry
                .get_component::<SpriteVisual>(remote.entity_id)
                .expect("client materializes the weapon projectile visual")
                .collection,
            expected_collection
        );
        assert_eq!(
            observer_registry
                .get_component::<DescriptorProvenance>(remote.entity_id)
                .expect("remote mirror retains its class")
                .canonical_name,
            "enemy_rifle"
        );
    }

    // Trap shots mirror exactly as enemy shots do, classed by the trap's
    // weapon. Each trap stamps its own network id into its shot id, so traps
    // firing on one tick carry distinct observer shot ids.
    #[test]
    fn same_tick_trap_shots_mirror_with_their_weapon_class_and_distinct_shot_ids() {
        use postretro_entities::components::projectile_trap::{
            ProjectileTrapComponent, TrapRequest,
        };
        let weapon =
            projectile_visual_descriptor_named("trap_bolt", "sprites/projectiles/bolt.png");
        let mut registry = EntityRegistry::new();
        let traps: Vec<EntityId> = (0..2)
            .map(|index| {
                let trap = registry.spawn(Transform {
                    position: Vec3::new(index as f32 * 3.0, 1.0, 0.0),
                    ..Transform::default()
                });
                registry
                    .set_component(
                        trap,
                        ProjectileTrapComponent::new("trap_bolt".into(), 1000.0, 0.0, false),
                    )
                    .unwrap();
                trap
            })
            .collect();
        postretro_sim::traps::install::resolve_traps_for_level(
            &mut registry,
            std::slice::from_ref(&weapon),
            true,
        );
        for &trap in &traps {
            postretro_sim::traps::issue_trap_request(&mut registry, trap, TrapRequest::Fire);
        }
        let output = postretro_sim::traps::run_trap_stage(&mut registry, 1.0 / 60.0);
        assert_eq!(output.projectile_spawns.len(), 2);
        for spawn in &output.projectile_spawns {
            assert_eq!(spawn.descriptor_class, "trap_bolt");
            attach_projectile_visual_components(
                &mut registry,
                spawn.projectile,
                weapon.weapon.as_ref().unwrap().projectile.as_ref().unwrap(),
                41,
            );
        }

        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        presentations.mirror_enemy_gameplay_projectiles(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &replication,
            &output.projectile_spawns,
            41,
        );
        assert_eq!(presentations.flights.len(), 2, "one mirror per trap shot");
        let shot_ids: Vec<ShotId> = output
            .projectile_spawns
            .iter()
            .map(|spawn| {
                let projectile = registry
                    .get_component::<ProjectileComponent>(spawn.projectile)
                    .unwrap();
                let trap_network = allocator
                    .network_id_for_entity(projectile.owner_pawn)
                    .unwrap();
                let shot = projectile
                    .source_shot
                    .expect("a trap shot carries its shot id");
                assert_eq!(
                    shot.pawn, trap_network.0,
                    "stamped with the trap's network id"
                );
                shot
            })
            .collect();
        assert_ne!(
            shot_ids[0], shot_ids[1],
            "same-tick traps carry distinct shot ids"
        );
    }

    // Trap state never crosses the wire: even a started trap forced into the
    // replicable set snapshots only its transform, since the wire payload
    // vocabulary has no trap component. The two version constants are pinned
    // here so a trap change that bumps either has to say so. Traps bumped
    // neither; the pinned values are ghost links' bump (wire 34, snapshot 22).
    #[test]
    fn started_trap_snapshot_carries_no_trap_state_and_versions_hold() {
        use postretro_entities::components::projectile_trap::{
            ProjectileTrapComponent, TrapRequest,
        };
        use postretro_net::wire::ComponentPayload;
        let weapon =
            projectile_visual_descriptor_named("trap_bolt", "sprites/projectiles/bolt.png");
        let mut registry = EntityRegistry::new();
        let trap = registry.spawn(Transform::default());
        registry
            .set_component(
                trap,
                ProjectileTrapComponent::new("trap_bolt".into(), 250.0, 0.0, false),
            )
            .unwrap();
        postretro_sim::traps::install::resolve_traps_for_level(
            &mut registry,
            std::slice::from_ref(&weapon),
            true,
        );
        postretro_sim::traps::issue_trap_request(
            &mut registry,
            trap,
            TrapRequest::Start {
                interval_ms: None,
                phase_ms: None,
            },
        );
        postretro_sim::traps::run_trap_stage(&mut registry, 1.0 / 60.0);
        assert!(
            registry
                .get_component::<ProjectileTrapComponent>(trap)
                .unwrap()
                .runtime
                .as_ref()
                .is_some_and(|runtime| runtime.schedule.is_some()),
            "the trap is started"
        );
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        allocator.stamp(trap);
        replicable.register(trap);
        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        for snapshot in &snapshots {
            for payload in &snapshot.components {
                assert_ne!(
                    payload.kind(),
                    postretro_net::wire::COMPONENT_KIND_PROJECTILE_TRAP,
                    "no trap payload reaches the wire"
                );
                assert!(
                    matches!(payload, ComponentPayload::Transform(_)),
                    "a trap snapshots nothing beyond its transform: {payload:?}"
                );
            }
        }
        const {
            assert!(postretro_net::handshake::WIRE_VERSION >= 34);
            assert!(postretro_net::wire::SNAPSHOT_VERSION >= 22);
        }
    }

    // Regression: multiple enemy shots surfaced by one AI tick had no seam-crossing
    // coverage for independent classes, interpolation state, and tombstone cleanup.
    #[test]
    fn same_tick_enemy_projectile_events_replicate_interpolate_and_retire_independently() {
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Transform::default());
        let starts = [Vec3::new(-2.0, 1.0, 3.0), Vec3::new(4.0, 2.0, -1.0)];
        let ends = [Vec3::new(-2.0, 1.0, -1.0), Vec3::new(8.0, 2.0, -1.0)];
        let sources = [
            spawn_enemy_gameplay_projectile(&mut registry, enemy, starts[0]),
            spawn_enemy_gameplay_projectile(&mut registry, enemy, starts[1]),
        ];
        for (ordinal, (source, size)) in sources.into_iter().zip([0.4, 0.7]).enumerate() {
            attach_projectile_visual_components(&mut registry, source, &descriptor(), 41);
            let mut visual = registry
                .get_component::<SpriteVisual>(source)
                .unwrap()
                .clone();
            visual.size = size;
            registry.set_component(source, visual).unwrap();
            let mut projectile = registry
                .get_component::<ProjectileComponent>(source)
                .unwrap()
                .clone();
            projectile.source_shot = Some(ShotId::from_parts(
                enemy.to_raw(),
                41,
                postretro_foundation::ActivationLane::Primary,
                ordinal as u8,
            ));
            registry.set_component(source, projectile).unwrap();
        }
        let tick_events = crate::sim::TickEvents {
            enemy_projectile_spawns: vec![
                EnemyProjectilePresentationSpawn {
                    projectile: sources[0],
                    descriptor_class: "enemy_plasma_blue".to_string(),
                },
                EnemyProjectilePresentationSpawn {
                    projectile: sources[1],
                    descriptor_class: "enemy_plasma_orange".to_string(),
                },
            ],
            ..Default::default()
        };
        let descriptors = [
            projectile_visual_descriptor_named("enemy_plasma_blue", "sprites/projectiles/blue.png"),
            projectile_visual_descriptor_named(
                "enemy_plasma_orange",
                "sprites/projectiles/orange.png",
            ),
        ];
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();

        presentations.mirror_enemy_gameplay_projectiles(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &replication,
            &tick_events.enemy_projectile_spawns,
            41,
        );
        assert_eq!(presentations.flights.len(), 2);
        assert_eq!(replicable.iter().count(), 2);
        let enemy_network = allocator.network_id_for_entity(enemy).unwrap();
        for source in sources {
            assert_eq!(
                registry
                    .get_component::<ProjectileComponent>(source)
                    .unwrap()
                    .source_shot
                    .unwrap()
                    .pawn,
                enemy_network.0
            );
        }

        replication.ingest_tick(produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        ));
        presentations.mark_current_poses_ingested();
        let sequence = replication.begin_batch();
        let baseline = replication
            .encode_in_batch(OBSERVING_CLIENT, 41, sequence)
            .expect("observer receives both same-tick enemy mirrors")
            .validate()
            .expect("same-tick mirror baseline validates");
        let mut observer_registry = EntityRegistry::new();
        let mut observer_replication = ClientReplication::new();
        let baseline_outcome =
            observer_replication.apply_snapshot(&mut observer_registry, &baseline);
        assert_eq!(baseline_outcome.remote_entities.len(), 2);

        let mut client_entities = HashMap::new();
        for remote in &baseline_outcome.remote_entities {
            assert!(
                super::super::remote_materialize::materialize_armed_remote_projectile(
                    remote,
                    &descriptors,
                    &mut observer_registry,
                    41,
                    observer_replication.projectile_presentation(remote.network_id),
                )
            );
            let class = observer_registry
                .get_component::<DescriptorProvenance>(remote.entity_id)
                .expect("materialized mirror retains its resolved weapon class")
                .canonical_name
                .clone();
            client_entities.insert(class, (remote.network_id, remote.entity_id));
        }
        assert_eq!(client_entities.len(), 2);
        for (class, size, ordinal) in [
            ("enemy_plasma_blue", 0.4, 0),
            ("enemy_plasma_orange", 0.7, 1),
        ] {
            let (network, entity) = client_entities[class];
            assert!(
                (observer_registry
                    .get_component::<SpriteVisual>(entity)
                    .unwrap()
                    .size
                    - size)
                    .abs()
                    < 1.0e-6
            );
            let id = observer_replication
                .projectile_presentation(network)
                .unwrap()
                .shot_id
                .unwrap();
            assert_eq!(id.pawn, enemy_network.0);
            assert_eq!(id.ordinal, ordinal);
        }
        for (class, expected_collection) in [
            (
                "enemy_plasma_blue",
                derive_collection_id("sprites/projectiles/blue.png", None, None, 0.0, None, None),
            ),
            (
                "enemy_plasma_orange",
                derive_collection_id(
                    "sprites/projectiles/orange.png",
                    None,
                    None,
                    0.0,
                    None,
                    None,
                ),
            ),
        ] {
            let (_, entity) = client_entities
                .get(class)
                .expect("each same-tick weapon class materializes once");
            assert_eq!(
                observer_registry
                    .get_component::<SpriteVisual>(*entity)
                    .expect("materialized mirror carries its projectile body")
                    .collection,
                expected_collection
            );
        }
        let baseline_ack = baseline_outcome
            .ack
            .expect("applied same-tick baseline produces an ack");
        replication.apply_ack(
            OBSERVING_CLIENT,
            baseline_ack.latest_snapshot_sequence,
            &baseline_ack.entity_baselines,
            &baseline_ack.despawn_tombstones,
        );

        for (source, position) in sources.into_iter().zip(ends) {
            registry
                .set_component(
                    source,
                    Transform {
                        position,
                        ..Transform::default()
                    },
                )
                .expect("gameplay source accepts its advanced pose");
        }
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &OpenAuthorizedShots::new(),
            0.0,
        );
        replication.ingest_tick(produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        ));
        presentations.mark_current_poses_ingested();
        let sequence = replication.begin_batch();
        let advanced = replication
            .encode_in_batch(OBSERVING_CLIENT, 43, sequence)
            .expect("observer receives both advanced enemy mirrors")
            .validate()
            .expect("advanced same-tick mirrors validate");
        let advanced_outcome =
            observer_replication.apply_snapshot(&mut observer_registry, &advanced);
        let advanced_ack = advanced_outcome
            .ack
            .expect("applied mirror deltas produce an ack");
        replication.apply_ack(
            OBSERVING_CLIENT,
            advanced_ack.latest_snapshot_sequence,
            &advanced_ack.entity_baselines,
            &advanced_ack.despawn_tombstones,
        );

        let stats = observer_replication.sample_into_registry(&mut observer_registry, 42.0, 0.0);
        assert_eq!(stats.presented, 2);
        for (index, class) in ["enemy_plasma_blue", "enemy_plasma_orange"]
            .into_iter()
            .enumerate()
        {
            let (_, entity) = client_entities
                .get(class)
                .expect("both classes keep independent interpolation identities");
            let expected = starts[index].lerp(ends[index], 0.5);
            let presented = observer_registry
                .get_component::<Transform>(*entity)
                .expect("interpolation writes the remote presentation pose");
            assert!(presented.position.distance(expected) <= 1.0e-6);
        }

        for source in sources {
            registry
                .despawn(source)
                .expect("gameplay projectile reaches its terminal state");
        }
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &OpenAuthorizedShots::new(),
            0.0,
        );
        assert!(presentations.flights.is_empty());
        replication.ingest_tick(Vec::new());
        let sequence = replication.begin_batch();
        let tombstones = replication
            .encode_in_batch(OBSERVING_CLIENT, 44, sequence)
            .expect("observer receives both mirror tombstones")
            .validate()
            .expect("same-tick mirror tombstones validate");
        assert_eq!(
            tombstones
                .records
                .iter()
                .filter(|record| {
                    matches!(record, postretro_net::wire::EntityRecord::Despawn { .. })
                })
                .count(),
            2
        );
        let retired = observer_replication.apply_snapshot(&mut observer_registry, &tombstones);
        assert_eq!(
            retired
                .ack
                .expect("tombstones are acked on receipt")
                .despawn_tombstones
                .len(),
            2
        );
        // The tombstone confirms the end: each body draws to its newest sample,
        // the retained end pose, and retires there unflashed (no contact).
        for (_, entity) in client_entities.values() {
            assert!(observer_registry.exists(*entity), "still flying to its end");
        }
        observer_replication.sample_into_registry(&mut observer_registry, 1.0e6, 0.0);
        assert!(observer_replication.take_projectile_flashes().is_empty());
        for (network_id, entity) in client_entities.values() {
            assert!(!observer_registry.exists(*entity));
            assert_eq!(observer_replication.sample_count(*network_id), 0);
        }
    }

    // Regression: mirror-capacity exhaustion lacked a deterministic contract for
    // preserving gameplay sources and already-created mirrors.
    #[test]
    fn same_tick_enemy_mirror_capacity_refuses_only_overflow_and_warns() {
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Transform::default());
        let sources = [
            spawn_enemy_gameplay_projectile(&mut registry, enemy, Vec3::ZERO),
            spawn_enemy_gameplay_projectile(&mut registry, enemy, Vec3::X),
        ];
        registry.set_test_capacity_limit(4);
        let tick_events = crate::sim::TickEvents {
            enemy_projectile_spawns: vec![
                EnemyProjectilePresentationSpawn {
                    projectile: sources[0],
                    descriptor_class: "enemy_plasma_blue".to_string(),
                },
                EnemyProjectilePresentationSpawn {
                    projectile: sources[1],
                    descriptor_class: "enemy_plasma_orange".to_string(),
                },
            ],
            ..Default::default()
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        let logs = LogCapture::start();

        presentations.mirror_enemy_gameplay_projectiles(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &replication,
            &tick_events.enemy_projectile_spawns,
            7,
        );

        assert_eq!(presentations.flights.len(), 1);
        assert_eq!(replicable.iter().count(), 1);
        assert!(registry.exists(sources[0]));
        assert!(registry.exists(sources[1]));
        assert!(presentations.flights.values().any(|flight| {
            matches!(
                flight,
                PresentationFlight::FollowGameplay { source, .. } if *source == sources[0]
            )
        }));
        assert!(presentations.flights.values().all(|flight| {
            !matches!(
                flight,
                PresentationFlight::FollowGameplay { source, .. } if *source == sources[1]
            )
        }));
        let mirrored = *presentations
            .flights
            .keys()
            .next()
            .expect("the first same-tick spawn fits presentation capacity");
        assert_eq!(
            registry
                .get_component::<DescriptorProvenance>(mirrored)
                .expect("accepted mirror keeps its own resolved class")
                .canonical_name,
            "enemy_plasma_blue"
        );
        logs.assert_logged_once(
            log::Level::Warn,
            "[Net] entity registry exhausted; dropping projectile presentation",
        );
    }

    #[test]
    fn remote_projectile_visual_is_hidden_from_firer_visible_to_observer_and_retires() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let shot_id = ShotId::from_parts(
            (postretro_net::wire::NetworkId(4)).0,
            19,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let mut open_shots = OpenAuthorizedShots::new();
        open_shots.record(
            AuthorizedShot {
                sounds: None,
                action: None,
                source_weapon: None,
                knockback: None,
                shot_id,
                pawn,
                pawn_life: 0,
                weapon,
                fire_tick: 1,
                damage: 10.0,
                range: 12.0,
                pellet_count: 1,
                credit_source: "weapon.test.remote".to_string(),
                splash: None,
                projectile_radius: None,
                projectile_direction: None,
                projectile_speed: None,
                projectile_lifetime_seconds: None,
                projectile_tick_seconds: None,
                splash_on_path_tolerance: None,
                is_projectile: true,
                fire_origin: Vec3::ZERO,
                timeout_budget_ticks: 180,
                damage_type: None,
            },
            FIRING_CLIENT,
        );
        let mut projectile = descriptor();
        let ProjectileBodyVisual::Sprite {
            emissive,
            frame_duration_ms,
            size,
            ..
        } = &mut projectile.visual.body
        else {
            unreachable!("the shared remote fixture starts with a sprite body");
        };
        *size = 0.4;
        *emissive = 3.0;
        *frame_duration_ms = Some(60.0);
        projectile.visual.light = Some(ProjectileLight {
            color: [0.2, 0.7, 1.0],
            intensity: 2.5,
            falloff_range: 6.0,
            falloff_model: postretro_foundation::FalloffKind::InverseSquared,
        });
        projectile.visual.impact_light = Some(ProjectileImpactLight {
            color: [0.55, 0.85, 1.0],
            intensity: 4.0,
            radius: 5.0,
            peak_radius: Some(9.0),
            fade_ms: 180.0,
        });
        let expected_collection = projectile_body_collection_id(&projectile);
        let competing_collection = derive_collection_id(
            "sprites/projectiles/remote-bolt.png",
            None,
            None,
            0.0,
            None,
            None,
        );
        assert_ne!(
            expected_collection, competing_collection,
            "one asset with a different projectile draw contract needs its own collection"
        );
        let local_projectile = crate::sim::spawn_projectile(
            &mut registry,
            pawn,
            weapon,
            weapon::ProjectileLaunch::for_test(
                Vec3::new(1.0, 2.0, 3.0),
                Vec3::NEG_Z,
                projectile.speed,
                projectile.radius,
                12.0,
                projectile.lifetime_ms / 1_000.0,
                10.0,
                Vec3::ZERO,
                "weapon.test.remote".to_string(),
                projectile.clone(),
                None,
            ),
            None,
            crate::sim::ProjectileSource::default(),
        )
        .expect("host local projectile spawns");
        assert_eq!(
            registry
                .get_component::<SpriteVisual>(local_projectile)
                .expect("host local projectile carries its descriptor sprite")
                .collection,
            expected_collection,
            "the host local shooter derives the collection from its descriptor"
        );
        let launch = RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 1.0,
            owner_client_id: FIRING_CLIENT,
            shot_id,
            origin: Vec3::new(1.0, 2.0, 3.0),
            direction: Vec3::NEG_Z,
            range: 12.0,
            descriptor_class: "test_remote_projectile".to_string(),
            projectile: projectile.clone(),
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(FIRING_CLIENT);
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();

        presentations.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &launch,
            0,
        );

        let visuals = presentations.flights.keys().copied().collect::<Vec<_>>();
        let [visual] = visuals.as_slice() else {
            panic!("remote projectile fire creates one presentation entity");
        };
        let visual = *visual;
        let visual_network_id = allocator
            .network_id_for_entity(visual)
            .expect("presentation entity is stamped for replication");
        assert!(replicable.contains(visual));
        assert_eq!(
            registry
                .get_component::<SpriteVisual>(visual)
                .expect("host presentation carries its descriptor sprite")
                .collection,
            expected_collection,
            "the host observer derives the same collection from the shared descriptor"
        );
        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(snapshots);
        presentations.mark_current_poses_ingested();
        let sequence = replication.begin_batch();
        let firer_snapshot = replication
            .encode_in_batch(FIRING_CLIENT, 1, sequence)
            .expect("firing recipient is registered");
        assert!(
            firer_snapshot
                .records
                .iter()
                .all(|record| record.network_id != visual_network_id.0),
            "the firing client keeps its predicted projectile and receives no duplicate baseline"
        );
        let observer_snapshot = replication
            .encode_in_batch(OBSERVING_CLIENT, 1, sequence)
            .expect("observing recipient is registered");
        assert!(
            observer_snapshot
                .records
                .iter()
                .any(|record| record.network_id == visual_network_id.0),
            "other peers receive the Transform plus entity-class visual"
        );

        let observer_snapshot = observer_snapshot
            .validate()
            .expect("host observer snapshot is structurally valid");
        let mut observer_registry = EntityRegistry::new();
        let mut observer_replication = ClientReplication::new();
        let observer_outcome =
            observer_replication.apply_snapshot(&mut observer_registry, &observer_snapshot);
        let observer_visual = {
            let [remote] = observer_outcome.remote_entities.as_slice() else {
                panic!("observer baseline requests one descriptor-backed materialization");
            };
            assert_eq!(remote.network_id, visual_network_id);
            let mut descriptor = projectile_visual_descriptor();
            descriptor
                .weapon
                .as_mut()
                .expect("test descriptor carries a weapon")
                .projectile = Some(projectile.clone());
            if let ProjectileBodyVisual::Sprite { size, .. } = &mut descriptor
                .weapon
                .as_mut()
                .unwrap()
                .projectile
                .as_mut()
                .unwrap()
                .visual
                .body
            {
                *size = 0.2;
            }
            assert!(
                super::super::remote_materialize::materialize_armed_remote_projectile(
                    remote,
                    &[descriptor],
                    &mut observer_registry,
                    0,
                    observer_replication.projectile_presentation(remote.network_id),
                )
            );
            remote.entity_id
        };
        assert!(observer_registry.exists(observer_visual));
        assert!(
            (observer_registry
                .get_component::<SpriteVisual>(observer_visual)
                .unwrap()
                .size
                - 0.4)
                .abs()
                < 1.0e-6,
            "frozen scaled body overrides local common size absolutely"
        );
        assert_eq!(
            observer_replication
                .projectile_presentation(visual_network_id)
                .unwrap()
                .shot_id,
            Some(super::super::wire_convert::shot_id_to_wire(shot_id))
        );
        assert_eq!(
            observer_registry
                .get_component::<SpriteVisual>(observer_visual)
                .expect("client materializes the descriptor sprite")
                .collection,
            expected_collection,
            "the client derives the same collection without a wire field"
        );
        let observer_light = observer_registry
            .get_component::<LightComponent>(observer_visual)
            .expect("observer materializes the descriptor travel light locally");
        assert!(observer_light.is_dynamic);
        assert!(observer_light.follow_transform);
        assert!(
            Vec3::from_array(observer_light.color).distance(Vec3::new(0.2, 0.7, 1.0)) <= 1.0e-6
        );
        let observer_timing = observer_registry
            .projectile_presentation_age(observer_visual)
            .expect("observer records the cadence-owned presentation clock");
        assert!(observer_timing.flipbook_active);
        assert_eq!(observer_timing.spawn_tick, 0);
        for kind in [
            ComponentKind::Projectile,
            ComponentKind::Health,
            ComponentKind::Weapon,
            ComponentKind::PlayerMovement,
        ] {
            assert_eq!(
                observer_registry.has_component_kind(observer_visual, kind),
                Ok(false),
                "observer projectile is visual-only and carries no {kind:?} gameplay state"
            );
        }
        let provenance = observer_registry
            .get_component::<DescriptorProvenance>(observer_visual)
            .expect("remote materialization marks the exact projectile-presentation shape");
        assert_eq!(
            provenance.spawn_path,
            DescriptorSpawnPath::ProjectilePresentation
        );
        let observer_ack = observer_outcome
            .ack
            .expect("applied observer baseline produces an ack");
        replication.apply_ack(
            OBSERVING_CLIENT,
            observer_ack.latest_snapshot_sequence,
            &observer_ack.entity_baselines,
            &observer_ack.despawn_tombstones,
        );

        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            1.0 / 60.0,
        );
        assert!(
            registry.exists(visual),
            "the launch pass does not retire the visual"
        );
        let advanced_snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(advanced_snapshots);
        presentations.mark_current_poses_ingested();
        let advanced_sequence = replication.begin_batch();
        let observer_advanced = replication
            .encode_in_batch(OBSERVING_CLIENT, 2, advanced_sequence)
            .expect("observer receives the advanced projectile state")
            .validate()
            .expect("advanced observer snapshot validates");
        assert!(
            observer_advanced.records.iter().any(|record| match record {
                postretro_net::wire::EntityRecord::FullBaseline { network_id, .. }
                | postretro_net::wire::EntityRecord::Delta { network_id, .. } => {
                    *network_id == visual_network_id.0
                }
                postretro_net::wire::EntityRecord::Despawn { .. } => false,
            }),
            "the observer sees flight motion before retirement"
        );
        let advanced_outcome =
            observer_replication.apply_snapshot(&mut observer_registry, &observer_advanced);
        let advanced_ack = advanced_outcome
            .ack
            .expect("applied endpoint baseline produces an ack");
        replication.apply_ack(
            OBSERVING_CLIENT,
            advanced_ack.latest_snapshot_sequence,
            &advanced_ack.entity_baselines,
            &advanced_ack.despawn_tombstones,
        );
        let contact_point = registry
            .get_component::<Transform>(visual)
            .expect("advanced presentation has a contact endpoint")
            .position;
        presentations.note_contact(shot_id, contact_point);
        open_shots.retire(shot_id);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            1.0 / 60.0,
        );
        assert!(!registry.exists(visual));
        assert!(!replicable.contains(visual));
        assert!(!allocator.maps_entity(visual));

        replication.ingest_tick(Vec::new());
        let despawn_sequence = replication.begin_batch();
        let observer_despawn = replication
            .encode_in_batch(OBSERVING_CLIENT, 3, despawn_sequence)
            .expect("observer remains registered for projectile retirement");
        let observer_despawn = observer_despawn
            .validate()
            .expect("host projectile retirement snapshot is structurally valid");
        assert!(
            observer_despawn.records.iter().any(|record| {
                matches!(
                    record,
                    postretro_net::wire::EntityRecord::Despawn {
                        network_id,
                        reason,
                        ..
                    } if *network_id == visual_network_id.0
                        && *reason == PROJECTILE_CONTACT_DESPAWN_REASON
                )
            }),
            "contact retirement rides the existing despawn reason byte"
        );
        let observer_despawn_outcome =
            observer_replication.apply_snapshot(&mut observer_registry, &observer_despawn);
        assert!(
            observer_registry.exists(observer_visual),
            "the tombstone confirms; the body flies on to its newest sample"
        );
        // With no matched cue, the body retires at its newest sample, the end
        // pose the host retained, and the contact tombstone flashes there.
        observer_replication.sample_into_registry(&mut observer_registry, 1.0e6, 0.0);
        let mut descriptor = projectile_visual_descriptor();
        descriptor
            .weapon
            .as_mut()
            .expect("test descriptor carries a weapon")
            .projectile = Some(projectile.clone());
        super::super::spawn_projectile_contact_flashes(
            &mut observer_registry,
            &[descriptor],
            &mut observer_replication,
        );
        let flash = observer_registry
            .iter_with_kind(ComponentKind::Light)
            .map(|(id, _)| id)
            .next()
            .expect("the contact tombstone flashes once");
        assert!(
            observer_registry
                .get_component::<Transform>(flash)
                .unwrap()
                .position
                .distance(Vec3::new(1.0, 2.0, 3.0 - 4.0 / 60.0))
                <= 1.0e-6,
            "the flash lands at the drawn end"
        );
        assert_eq!(
            observer_registry
                .iter_with_kind(ComponentKind::Light)
                .count(),
            1,
            "observer client spawns its impact flash locally at the drawn end"
        );
        assert!(
            !observer_registry.exists(observer_visual),
            "the observer applies the replicated retirement and removes its visual"
        );
        assert!(
            observer_despawn_outcome
                .ack
                .expect("applied despawn produces an ack")
                .despawn_tombstones
                .iter()
                .any(|(network_id, _)| *network_id == visual_network_id.0),
            "client acknowledges the remote projectile tombstone"
        );
    }

    #[test]
    fn contact_remote_presentation_retirement_spawns_configured_endpoint_flash() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let shot_id = ShotId::from_parts(
            (postretro_net::wire::NetworkId(4)).0,
            42,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let mut open_shots = OpenAuthorizedShots::new();
        open_shots.record(
            AuthorizedShot {
                sounds: None,
                action: None,
                source_weapon: None,
                knockback: None,
                shot_id,
                pawn,
                pawn_life: 0,
                weapon,
                fire_tick: 1,
                damage: 10.0,
                range: 12.0,
                pellet_count: 1,
                credit_source: "weapon.test.remote".to_string(),
                splash: None,
                projectile_radius: None,
                projectile_direction: None,
                projectile_speed: None,
                projectile_lifetime_seconds: None,
                projectile_tick_seconds: None,
                splash_on_path_tolerance: None,
                is_projectile: true,
                fire_origin: Vec3::ZERO,
                timeout_budget_ticks: 180,
                damage_type: None,
            },
            FIRING_CLIENT,
        );
        let impact_light = ProjectileImpactLight {
            color: [1.0, 0.5, 0.2],
            intensity: 6.0,
            radius: 7.0,
            peak_radius: Some(16.0),
            fade_ms: 240.0,
        };
        let mut projectile = descriptor();
        projectile.visual.impact_light = Some(impact_light.clone());
        let launch = RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 1.0,
            owner_client_id: FIRING_CLIENT,
            shot_id,
            origin: Vec3::ZERO,
            direction: Vec3::NEG_Z,
            range: 12.0,
            descriptor_class: "test_remote_projectile".to_string(),
            projectile,
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        presentations.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &launch,
            0,
        );
        let visual = *presentations
            .flights
            .keys()
            .next()
            .expect("remote fire creates one presentation entity");

        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.25,
        );
        let visual_network_id = allocator
            .network_id_for_entity(visual)
            .expect("presentation entity is stamped");
        replication.ingest_tick(produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        ));
        presentations.mark_current_poses_ingested();
        ack_current_entity_baseline(&mut replication, OBSERVING_CLIENT, visual_network_id.0, 1);
        let contact_point = registry
            .get_component::<Transform>(visual)
            .expect("advanced presentation has a contact endpoint")
            .position;
        presentations.note_contact(shot_id, contact_point);
        open_shots.retire(shot_id);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.0,
        );

        assert!(!registry.exists(visual));
        let flashes = registry
            .iter_with_kind(ComponentKind::Light)
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        let [flash] = flashes.as_slice() else {
            panic!("presentation retirement creates exactly one endpoint flash");
        };
        let light = registry
            .get_component::<LightComponent>(*flash)
            .expect("endpoint flash carries a dynamic point light");
        assert!(Vec3::from_array(light.origin).distance(Vec3::new(0.0, 0.0, -1.0)) <= 1.0e-6);
        assert!(!light.follow_transform);
        for (actual, expected) in light
            .animation
            .as_ref()
            .expect("endpoint flash animates")
            .radius
            .as_deref()
            .expect("endpoint flash expands")
            .iter()
            .zip([7.0, 16.0])
        {
            assert!((*actual - expected).abs() <= f32::EPSILON);
        }
        let deferred = registry
            .get_component::<DeferredEffectComponent>(*flash)
            .expect("endpoint flash self-despawns through deferred effects");
        assert_eq!(deferred.pending[0].kind, DeferredEffectKind::Despawn);
    }

    #[test]
    fn travel_bound_presentation_retirement_spawns_no_endpoint_flash_or_contact_reason() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let shot_id = ShotId::from_parts(
            (postretro_net::wire::NetworkId(4)).0,
            43,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let mut open_shots = OpenAuthorizedShots::new();
        open_shots.record(
            AuthorizedShot {
                sounds: None,
                action: None,
                source_weapon: None,
                knockback: None,
                shot_id,
                pawn,
                pawn_life: 0,
                weapon,
                fire_tick: 1,
                damage: 10.0,
                range: 0.5,
                pellet_count: 1,
                credit_source: "weapon.test.remote".to_string(),
                splash: None,
                projectile_radius: None,
                projectile_direction: None,
                projectile_speed: None,
                projectile_lifetime_seconds: None,
                projectile_tick_seconds: None,
                splash_on_path_tolerance: None,
                is_projectile: true,
                fire_origin: Vec3::ZERO,
                timeout_budget_ticks: 180,
                damage_type: None,
            },
            FIRING_CLIENT,
        );
        let mut projectile = descriptor();
        projectile.visual.impact_light = Some(ProjectileImpactLight {
            color: [1.0, 0.5, 0.2],
            intensity: 6.0,
            radius: 7.0,
            peak_radius: Some(16.0),
            fade_ms: 240.0,
        });
        let launch = RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 1.0,
            owner_client_id: FIRING_CLIENT,
            shot_id,
            origin: Vec3::ZERO,
            direction: Vec3::NEG_Z,
            range: 0.5,
            descriptor_class: "test_remote_projectile".to_string(),
            projectile,
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        presentations.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &launch,
            0,
        );
        let visual = *presentations
            .flights
            .keys()
            .next()
            .expect("remote fire creates one presentation entity");
        let visual_network_id = allocator
            .network_id_for_entity(visual)
            .expect("presentation entity is stamped");

        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.25,
        );
        assert!(
            registry.exists(visual),
            "path endpoint is held while its shot authorization remains open"
        );
        open_shots.retire(shot_id);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.0,
        );
        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(snapshots);
        presentations.mark_current_poses_ingested();
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.0,
        );
        assert!(
            registry.exists(visual),
            "an attempted endpoint snapshot is not treated as delivery"
        );
        ack_current_entity_baseline(&mut replication, OBSERVING_CLIENT, visual_network_id.0, 2);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.0,
        );

        assert!(!registry.exists(visual));
        assert_eq!(
            registry.iter_with_kind(ComponentKind::Light).count(),
            0,
            "travel-bound expiry must not spawn an impact flash"
        );
        replication.ingest_tick(Vec::new());
        let sequence = replication.begin_batch();
        let despawn = replication
            .encode_in_batch(OBSERVING_CLIENT, 3, sequence)
            .expect("observer receives retirement")
            .validate()
            .expect("retirement snapshot validates");
        assert!(
            despawn.records.iter().any(|record| {
                matches!(
                    record,
                    postretro_net::wire::EntityRecord::Despawn {
                        network_id,
                        reason: 0,
                        ..
                    } if *network_id == visual_network_id.0
                )
            }),
            "travel-bound expiry keeps the default despawn reason"
        );
    }

    #[test]
    fn local_gameplay_contact_mirror_retires_with_reason_without_duplicate_host_flash() {
        let mut registry = EntityRegistry::new();
        let weapon = registry.spawn(Transform::default());
        let _ = registry.set_component(
            weapon,
            DescriptorProvenance {
                canonical_name: "test_remote_projectile".to_string(),
                owned_components: BTreeSet::new(),
                map_overrides: BTreeSet::new(),
                spawn_path: DescriptorSpawnPath::DefaultWeapon,
            },
        );
        let source = registry.spawn(Transform::default());
        let owner_pawn = registry.spawn(Transform::default());
        let impact_light = ProjectileImpactLight {
            color: [1.0, 0.5, 0.2],
            intensity: 6.0,
            radius: 7.0,
            peak_radius: Some(16.0),
            fade_ms: 240.0,
        };
        let _ = registry.set_component(
            source,
            ProjectileComponent {
                source_sounds: None,
                predicted_visible: true,
                source_action: None,
                source_shot: None,
                knockback_impulse: [0.0; 3],
                direction: Vec3::NEG_Z.to_array(),
                speed: 4.0,
                radius: 0.1,
                remaining_range: 12.0,
                remaining_lifetime: 1.0,
                damage: 10.0,
                credit_source: "weapon.test.local".to_string(),
                owner_pawn,
                owner_life: 0,
                owner_weapon: weapon,
                attackerless: false,
                spawned: false,
                predicted_shot_id: None,
                elapsed_flight_age: 0.0,
                flipbook_active: false,
                impact_light: Some(impact_light),
                splash: None,
                source_weapon: None,
                activation: None,
                damage_type: None,
            },
        );
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        presentations.mirror_local_gameplay_projectile(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &replication,
            source,
            0,
        );
        let visual = *presentations
            .flights
            .keys()
            .next()
            .expect("local gameplay projectile creates one mirror");
        let visual_network_id = allocator
            .network_id_for_entity(visual)
            .expect("mirror is stamped for replication");
        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(snapshots);
        presentations.mark_current_poses_ingested();

        let contact_point = Vec3::new(2.0, 3.0, -4.0);
        presentations.note_gameplay_contact(source, contact_point);
        let _ = registry.despawn(source);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &OpenAuthorizedShots::new(),
            0.0,
        );
        assert!(registry.exists(visual));
        assert!(
            registry
                .get_component::<Transform>(visual)
                .expect("mirror keeps a contact endpoint")
                .position
                .distance(contact_point)
                <= 1.0e-6
        );
        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(snapshots);
        presentations.mark_current_poses_ingested();
        ack_current_entity_baseline(&mut replication, OBSERVING_CLIENT, visual_network_id.0, 2);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &OpenAuthorizedShots::new(),
            0.0,
        );

        assert!(!registry.exists(visual));
        assert_eq!(
            registry.iter_with_kind(ComponentKind::Light).count(),
            0,
            "authoritative host flash already exists; mirror retirement must not duplicate it"
        );
        replication.ingest_tick(Vec::new());
        let sequence = replication.begin_batch();
        let despawn = replication
            .encode_in_batch(OBSERVING_CLIENT, 3, sequence)
            .expect("observer receives mirror retirement")
            .validate()
            .expect("retirement snapshot validates");
        assert!(
            despawn.records.iter().any(|record| {
                matches!(
                    record,
                    postretro_net::wire::EntityRecord::Despawn {
                        network_id,
                        reason,
                        ..
                    } if *network_id == visual_network_id.0
                        && *reason == PROJECTILE_CONTACT_DESPAWN_REASON
                )
            }),
            "local gameplay contact mirror uses the contact despawn reason"
        );
    }

    #[test]
    fn listen_host_without_participants_keeps_no_mirror_or_historic_contact() {
        let mut registry = EntityRegistry::new();
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(
                weapon,
                DescriptorProvenance {
                    canonical_name: "test_remote_projectile".to_string(),
                    owned_components: BTreeSet::new(),
                    map_overrides: BTreeSet::new(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let owner_pawn = registry.spawn(Transform::default());
        let source = registry.spawn(Transform::default());
        registry
            .set_component(
                source,
                ProjectileComponent {
                    source_sounds: None,
                    predicted_visible: true,
                    source_action: None,
                    source_shot: None,
                    knockback_impulse: [0.0; 3],
                    direction: Vec3::NEG_Z.to_array(),
                    speed: 4.0,
                    radius: 0.1,
                    remaining_range: 12.0,
                    remaining_lifetime: 1.0,
                    damage: 10.0,
                    credit_source: "weapon.test.local".to_string(),
                    owner_pawn,
                    owner_life: 0,
                    owner_weapon: weapon,
                    attackerless: false,
                    spawned: false,
                    predicted_shot_id: None,
                    elapsed_flight_age: 0.0,
                    flipbook_active: false,
                    impact_light: None,
                    splash: None,
                    source_weapon: None,
                    activation: None,
                    damage_type: None,
                },
            )
            .unwrap();
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        let mut presentations = HostProjectilePresentations::default();

        presentations.mirror_local_gameplay_projectile(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &replication,
            source,
            0,
        );
        presentations.note_gameplay_contact(source, Vec3::new(1.0, 2.0, 3.0));
        replication.register_client(OBSERVING_CLIENT);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &OpenAuthorizedShots::new(),
            0.0,
        );

        assert!(presentations.flights.is_empty());
        assert_eq!(replicable.iter().count(), 0);
        assert_eq!(registry.iter_with_kind(ComponentKind::Light).count(), 0);
    }

    // Regression: a valid contact arriving after nominal visual completion was
    // erased as ordinary expiry before observers could materialize its flash.
    #[test]
    fn late_contact_after_nominal_path_end_survives_until_endpoint_ack() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let shot_id = ShotId::from_parts(
            (postretro_net::wire::NetworkId(4)).0,
            21,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let mut open_shots = OpenAuthorizedShots::new();
        open_shots.record(
            AuthorizedShot {
                sounds: None,
                action: None,
                source_weapon: None,
                knockback: None,
                shot_id,
                pawn,
                pawn_life: 0,
                weapon,
                fire_tick: 1,
                damage: 10.0,
                range: 0.01,
                pellet_count: 1,
                credit_source: "weapon.test.short".to_string(),
                splash: None,
                projectile_radius: None,
                projectile_direction: None,
                projectile_speed: None,
                projectile_lifetime_seconds: None,
                projectile_tick_seconds: None,
                splash_on_path_tolerance: None,
                is_projectile: true,
                fire_origin: Vec3::ZERO,
                timeout_budget_ticks: 180,
                damage_type: None,
            },
            FIRING_CLIENT,
        );
        let mut short_descriptor = descriptor();
        short_descriptor.speed = 100.0;
        short_descriptor.lifetime_ms = 1.0;
        short_descriptor.visual.impact_light = Some(ProjectileImpactLight {
            color: [1.0, 0.5, 0.2],
            intensity: 6.0,
            radius: 7.0,
            peak_radius: None,
            fade_ms: 240.0,
        });
        let launch = RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 1.0,
            owner_client_id: FIRING_CLIENT,
            shot_id,
            origin: Vec3::ZERO,
            direction: Vec3::NEG_Z,
            range: 0.01,
            descriptor_class: "test_remote_projectile".to_string(),
            projectile: short_descriptor,
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        presentations.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &launch,
            0,
        );
        let visual = *presentations
            .flights
            .keys()
            .next()
            .expect("short shot spawns one observer visual");
        let network_id = allocator
            .network_id_for_entity(visual)
            .expect("short observer visual is stamped");

        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            1.0 / 60.0,
        );
        assert!(registry.exists(visual));
        assert!(
            registry
                .get_component::<Transform>(visual)
                .expect("short shot endpoint remains live")
                .position
                .z
                < 0.0,
            "the presentation advances to its nominal endpoint"
        );
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            1.0 / 60.0,
        );
        assert!(
            registry.exists(visual),
            "the finished endpoint survives catch-up ticks before serialization"
        );

        let contact_point = registry
            .get_component::<Transform>(visual)
            .expect("finished path retains its endpoint")
            .position;
        presentations.note_contact(shot_id, contact_point);
        open_shots.retire(shot_id);
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            0.0,
        );
        assert_eq!(
            registry.iter_with_kind(ComponentKind::Light).count(),
            1,
            "late contact still produces the host observer's configured flash"
        );

        let snapshots = produce_owned_snapshots(
            &registry,
            &replicable,
            &mut allocator,
            &MovementOwners::new(),
            &HostCommandQueues::new(),
        );
        replication.ingest_tick(snapshots);
        presentations.mark_current_poses_ingested();
        let sequence = replication.begin_batch();
        let observer_snapshot = replication
            .encode_in_batch(OBSERVING_CLIENT, 2, sequence)
            .expect("observer receives the held short-shot endpoint");
        assert!(
            observer_snapshot
                .records
                .iter()
                .any(|record| record.network_id == network_id.0)
        );
        let observer_snapshot = observer_snapshot
            .validate()
            .expect("held short-shot endpoint snapshot validates");
        let mut observer_registry = EntityRegistry::new();
        let mut observer_replication = ClientReplication::new();
        let observer_outcome =
            observer_replication.apply_snapshot(&mut observer_registry, &observer_snapshot);
        let observer_visual = observer_replication
            .entity_for_network_id(network_id)
            .expect("observer maps the held short-shot endpoint");
        assert!(
            observer_registry
                .get_component::<Transform>(observer_visual)
                .expect("observer receives the contact endpoint transform")
                .position
                .distance(contact_point)
                <= 1.0e-6
        );
        let observer_ack = observer_outcome
            .ack
            .expect("applied short-shot endpoint produces an ack");
        let endpoint_baseline = replication
            .current_baseline_id(network_id.0)
            .expect("held short-shot endpoint has an ingested baseline");
        assert!(
            observer_ack
                .entity_baselines
                .contains(&(network_id.0, endpoint_baseline)),
            "the observer acknowledges the current contact endpoint baseline"
        );

        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            1.0 / 60.0,
        );
        assert!(
            registry.exists(visual),
            "sending one endpoint snapshot does not prove recipient delivery"
        );
        let pending_sequence = replication.begin_batch();
        let pending_snapshot = replication
            .encode_in_batch(OBSERVING_CLIENT, 3, pending_sequence)
            .expect("observer remains registered while its endpoint ack is withheld");
        assert!(
            pending_snapshot
                .records
                .iter()
                .all(|record| record.network_id != network_id.0),
            "the endpoint baseline is not resent while its original snapshot is in flight"
        );
        replication.apply_ack(
            OBSERVING_CLIENT,
            observer_ack.latest_snapshot_sequence,
            &observer_ack.entity_baselines,
            &observer_ack.despawn_tombstones,
        );
        presentations.advance(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &open_shots,
            1.0 / 60.0,
        );
        assert!(!registry.exists(visual));
        assert!(!replicable.contains(visual));
    }

    // P32: a client splash rocket's observer flight steps with the host march,
    // never passes the wall, and ends at the march's wall contact with no
    // flash; a later blast at the door behind that end shows only as its burst.
    #[test]
    fn client_splash_flight_follows_the_march_and_ends_without_a_flash() {
        use crate::collision::moving::CombinedCollisionWorld;
        use crate::collision::test_movers::{DoorPoses, door_slab};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let shot_id = ShotId::from_parts(
            (postretro_net::wire::NetworkId(4)).0,
            42,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let fire_tick = 1;
        let mut open_shots = OpenAuthorizedShots::new();
        open_shots.record(
            AuthorizedShot {
                sounds: None,
                action: None,
                source_weapon: None,
                knockback: None,
                shot_id,
                pawn,
                pawn_life: 0,
                weapon,
                fire_tick,
                damage: 10.0,
                range: 30.0,
                pellet_count: 1,
                credit_source: "weapon.test.remote".to_string(),
                splash: Some(postretro_foundation::SplashDescriptor {
                    knockback: None,
                    radius: 2.0,
                    min_fraction: 0.0,
                    self_damage: true,
                }),
                projectile_radius: Some(0.0),
                projectile_direction: Some(Vec3::X),
                projectile_speed: Some(60.0),
                projectile_lifetime_seconds: Some(10.0),
                projectile_tick_seconds: Some(1.0 / 60.0),
                splash_on_path_tolerance: Some(0.25),
                is_projectile: true,
                fire_origin: Vec3::ZERO,
                timeout_budget_ticks: 180,
                damage_type: None,
            },
            FIRING_CLIENT,
        );
        let mut projectile = descriptor();
        projectile.speed = 60.0;
        projectile.visual.impact_light = Some(ProjectileImpactLight {
            color: [1.0, 0.5, 0.2],
            intensity: 6.0,
            radius: 7.0,
            peak_radius: None,
            fade_ms: 240.0,
        });
        let launch = RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 1.0,
            owner_client_id: FIRING_CLIENT,
            shot_id,
            origin: Vec3::ZERO,
            direction: Vec3::X,
            range: 30.0,
            descriptor_class: "test_remote_projectile".to_string(),
            projectile,
        };
        let mut allocator = NetworkIdAllocator::new();
        let mut replicable = ReplicableSet::new();
        let mut replication = ServerReplication::new();
        replication.register_client(OBSERVING_CLIENT);
        let mut presentations = HostProjectilePresentations::default();
        presentations.spawn_remote(
            &mut registry,
            &mut allocator,
            &mut replicable,
            &mut replication,
            &launch,
            fire_tick,
        );
        let visual = *presentations.flights.keys().next().expect("one flight");
        let visual_net = allocator.network_id_for_entity(visual).unwrap().0;

        // A wall at x = 8 and, closing behind the march on tick 7, a door at 5.
        let wall = crate::collision::CollisionWorld::from_triangles_for_test(
            vec![
                Vec3::new(8.0, -2.0, -2.0),
                Vec3::new(8.0, 2.0, -2.0),
                Vec3::new(8.0, 2.0, 2.0),
                Vec3::new(8.0, -2.0, 2.0),
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        );
        let movers = [door_slab(3, 0.1, 4.0, 3.0)];
        let mut poses = DoorPoses::default();
        let hit_zones = crate::scripting_systems::hit_zones::HitZoneStore::new();
        let mut flight_end = None;
        for tick in fire_tick..fire_tick + 12 {
            if tick == fire_tick + 7 {
                poses.set(3, Vec3::new(5.0, -2.0, 0.0), glam::Quat::IDENTITY);
            }
            if tick == fire_tick + 10 {
                // The client saw the door close in front of it (P20); its
                // declaration arrives after the flight has ended.
                let march = open_shots.marches.get_mut(&shot_id).unwrap();
                march.bind(&postretro_net::wire::HitDeclaration {
                    shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
                    records: vec![postretro_net::wire::HitRecord {
                        normal: [-1.0, 0.0, 0.0],
                        target: crate::PRESENTATION_CONTACT_TARGET,
                        point: [4.9, 0.0, 0.0],
                        zone: None,
                    }],
                });
            }
            let world = CombinedCollisionWorld::new(&wall, &movers, &poses);
            for released in crate::splash_march::step_and_release(
                &mut registry,
                &world,
                &hit_zones,
                &allocator,
                &mut open_shots,
                tick,
                &mut |_| {},
            ) {
                assert_eq!(
                    tick,
                    fire_tick + 10,
                    "released when its declaration arrives"
                );
                let blast = released.result.projectile_contact.expect("a blast");
                assert!(blast.distance(Vec3::new(4.9, 0.0, 0.0)) <= 1.0e-4);
                presentations.note_march_release(shot_id, released.march_release());
            }
            presentations.advance(
                &mut registry,
                &mut allocator,
                &mut replicable,
                &mut replication,
                &open_shots,
                1.0 / 60.0,
            );
            if !registry.exists(visual) {
                break;
            }
            let position = registry
                .get_component::<Transform>(visual)
                .unwrap()
                .position;
            assert!(
                position.x <= 8.0 + 1.0e-4,
                "never past the wall: {position}"
            );
            if let Some(march) = open_shots.march(shot_id) {
                assert!(
                    position.distance(march.cursor()) <= 1.0e-4,
                    "tick {tick}: the flight stands at the march cursor"
                );
                if tick == fire_tick {
                    assert_eq!(position, Vec3::ZERO, "no lead on the FIRE tick");
                }
            }
            if flight_end.is_none() && open_shots.march(shot_id).is_some_and(|m| m.resolved()) {
                flight_end = Some(position);
            }
            replication.ingest_tick(produce_owned_snapshots(
                &registry,
                &replicable,
                &mut allocator,
                &MovementOwners::new(),
                &HostCommandQueues::new(),
            ));
            presentations.mark_current_poses_ingested();
            ack_current_entity_baseline(&mut replication, OBSERVING_CLIENT, visual_net, tick);
        }

        let end = flight_end.expect("the march reached the wall");
        assert!(end.distance(Vec3::new(8.0, 0.0, 0.0)) <= 1.0e-4, "{end}");
        assert!(!registry.exists(visual), "the flight retired");
        assert_eq!(
            registry.iter_with_kind(ComponentKind::Light).count(),
            0,
            "no contact flash"
        );
    }

    /// A client splash shot fired +X from the origin at one metre a host tick,
    /// its marched observer flight, and a wall at x = 8. Nothing acknowledges
    /// a baseline, so an ended flight stays to be read.
    struct MarchedFlightRig {
        registry: EntityRegistry,
        open_shots: OpenAuthorizedShots,
        presentations: HostProjectilePresentations,
        allocator: NetworkIdAllocator,
        replicable: ReplicableSet,
        replication: ServerReplication,
        wall: crate::collision::CollisionWorld,
        hit_zones: crate::scripting_systems::hit_zones::HitZoneStore,
        shot_id: ShotId,
        visual: EntityId,
        tick: u32,
    }

    impl MarchedFlightRig {
        fn new(range: f32) -> Self {
            let mut registry = EntityRegistry::new();
            let pawn = registry.spawn(Transform::default());
            let weapon = registry.spawn(Transform::default());
            let shot_id = ShotId::from_parts(
                (postretro_net::wire::NetworkId(4)).0,
                42,
                postretro_foundation::ActivationLane::Primary,
                0,
            );
            let fire_tick = 1;
            let mut open_shots = OpenAuthorizedShots::new();
            open_shots.record(
                AuthorizedShot {
                    sounds: None,
                    action: None,
                    source_weapon: None,
                    knockback: None,
                    shot_id,
                    pawn,
                    pawn_life: 0,
                    weapon,
                    fire_tick,
                    damage: 10.0,
                    range,
                    pellet_count: 1,
                    credit_source: "weapon.test.remote".to_string(),
                    splash: Some(postretro_foundation::SplashDescriptor {
                        knockback: None,
                        radius: 2.0,
                        min_fraction: 0.0,
                        self_damage: true,
                    }),
                    projectile_radius: Some(0.0),
                    projectile_direction: Some(Vec3::X),
                    projectile_speed: Some(60.0),
                    projectile_lifetime_seconds: Some(10.0),
                    projectile_tick_seconds: Some(1.0 / 60.0),
                    splash_on_path_tolerance: Some(0.25),
                    is_projectile: true,
                    fire_origin: Vec3::ZERO,
                    timeout_budget_ticks: 180,
                    damage_type: None,
                },
                FIRING_CLIENT,
            );
            let mut projectile = descriptor();
            projectile.speed = 60.0;
            projectile.visual.impact_light = Some(ProjectileImpactLight {
                color: [1.0, 0.5, 0.2],
                intensity: 6.0,
                radius: 7.0,
                peak_radius: None,
                fade_ms: 240.0,
            });
            let launch = RemoteProjectilePresentationLaunch {
                action: None,
                model_scale: 1.0,
                owner_client_id: FIRING_CLIENT,
                shot_id,
                origin: Vec3::ZERO,
                direction: Vec3::X,
                range,
                descriptor_class: "test_remote_projectile".to_string(),
                projectile,
            };
            let mut allocator = NetworkIdAllocator::new();
            let mut replicable = ReplicableSet::new();
            let mut replication = ServerReplication::new();
            replication.register_client(OBSERVING_CLIENT);
            let mut presentations = HostProjectilePresentations::default();
            presentations.spawn_remote(
                &mut registry,
                &mut allocator,
                &mut replicable,
                &mut replication,
                &launch,
                fire_tick,
            );
            let visual = *presentations.flights.keys().next().expect("one flight");
            let wall = crate::collision::CollisionWorld::from_triangles_for_test(
                vec![
                    Vec3::new(8.0, -2.0, -2.0),
                    Vec3::new(8.0, 2.0, -2.0),
                    Vec3::new(8.0, 2.0, 2.0),
                    Vec3::new(8.0, -2.0, 2.0),
                ],
                vec![[0, 1, 2], [0, 2, 3]],
            );
            let mut rig = Self {
                registry,
                open_shots,
                presentations,
                allocator,
                replicable,
                replication,
                wall,
                hit_zones: crate::scripting_systems::hit_zones::HitZoneStore::new(),
                shot_id,
                visual,
                tick: fire_tick,
            };
            rig.advance();
            rig
        }

        fn declare(&mut self, records: Vec<postretro_net::wire::HitRecord>) {
            assert!(self.open_shots.bind_splash_declaration(
                self.shot_id,
                &postretro_net::wire::HitDeclaration {
                    shot_id: crate::wire_convert::shot_id_to_wire(self.shot_id),
                    records,
                },
            ));
        }

        /// One host tick: the march steps and may release, then the flight
        /// advances. Whether the march released.
        fn step(&mut self) -> bool {
            self.tick += 1;
            let world = crate::collision::moving::CombinedCollisionWorld::static_only(&self.wall);
            let released = crate::splash_march::step_and_release(
                &mut self.registry,
                &world,
                &self.hit_zones,
                &self.allocator,
                &mut self.open_shots,
                self.tick,
                &mut |_| {},
            );
            for released in &released {
                self.presentations
                    .note_march_release(released.shot_id, released.march_release());
            }
            self.advance();
            !released.is_empty()
        }

        fn run_to_release(&mut self) {
            for _ in 0..60 {
                if self.step() {
                    return;
                }
            }
            panic!("the march releases");
        }

        fn advance(&mut self) {
            self.presentations.advance(
                &mut self.registry,
                &mut self.allocator,
                &mut self.replicable,
                &mut self.replication,
                &self.open_shots,
                1.0 / 60.0,
            );
        }

        fn position(&self) -> Vec3 {
            self.registry
                .get_component::<Transform>(self.visual)
                .expect("the ended flight stays until acknowledged")
                .position
        }

        /// The despawn reason the ended flight retires with.
        fn end_reason(&self) -> Option<u8> {
            match self.presentations.flights.get(&self.visual) {
                Some(PresentationFlight::StraightLine {
                    endpoint: Some(endpoint),
                    ..
                }) => Some(endpoint.reason),
                _ => None,
            }
        }

        fn host_flashes(&self) -> usize {
            self.registry.iter_with_kind(ComponentKind::Light).count()
        }
    }

    fn world_point(x: f32) -> postretro_net::wire::HitRecord {
        postretro_net::wire::HitRecord {
            normal: [-1.0, 0.0, 0.0],
            target: crate::PRESENTATION_CONTACT_TARGET,
            point: [x, 0.0, 0.0],
            zone: None,
        }
    }

    // A blast at the march's cursor ends the flight there with no contact
    // flash (the blast's burst shows the impact): on the tick the march
    // reaches the wall, or later, once the declaration arrives at a flight
    // that already ended there.
    #[test]
    fn marched_flight_ending_at_its_blast_ends_there_unflashed() {
        let mut rig = MarchedFlightRig::new(30.0);
        rig.declare(vec![world_point(8.0)]);
        rig.run_to_release();
        assert!(rig.position().distance(Vec3::new(8.0, 0.0, 0.0)) <= 1.0e-4);
        assert_eq!(rig.end_reason(), Some(0));
        assert_eq!(rig.host_flashes(), 0);

        let mut rig = MarchedFlightRig::new(30.0);
        for _ in 0..9 {
            assert!(!rig.step(), "no declaration yet");
        }
        assert_eq!(rig.end_reason(), Some(0), "ended at the wall, unflashed");
        rig.declare(vec![world_point(8.0)]);
        assert!(rig.step());
        assert!(rig.position().distance(Vec3::new(8.0, 0.0, 0.0)) <= 1.0e-4);
        assert_eq!(rig.end_reason(), Some(0));
        assert_eq!(rig.host_flashes(), 0);
    }

    // A declared point the march passed before its declaration arrived lands
    // behind the flight: the flight ends where it stands, never snapping
    // back, and does not flash.
    #[test]
    fn marched_flight_behind_its_blast_ends_where_it_stands_unflashed() {
        let mut rig = MarchedFlightRig::new(30.0);
        for _ in 0..5 {
            assert!(!rig.step());
        }
        let stands = rig.position();
        assert!(stands.distance(Vec3::new(5.0, 0.0, 0.0)) <= 1.0e-4);
        rig.declare(vec![world_point(4.0)]);
        assert!(rig.step(), "the march passed 4 m and releases there");
        assert!(rig.position().distance(stands) <= 1.0e-4, "no snap back");
        assert_eq!(rig.end_reason(), Some(0));
        assert_eq!(rig.host_flashes(), 0);
    }

    // A refused shot sets off no blast: the flight ends at the march's last
    // cursor, here the end of its range, with no flash.
    #[test]
    fn marched_flight_of_a_refused_shot_ends_at_the_last_cursor_unflashed() {
        let mut rig = MarchedFlightRig::new(5.5);
        // Off the host's path: only the host's own contact could count, and
        // the range ends before the wall.
        rig.declare(vec![postretro_net::wire::HitRecord {
            point: [4.0, 0.0, 2.0],
            ..world_point(4.0)
        }]);
        rig.run_to_release();
        assert!(rig.position().distance(Vec3::new(5.5, 0.0, 0.0)) <= 1.0e-4);
        assert_eq!(rig.end_reason(), Some(0));
        assert_eq!(rig.host_flashes(), 0);
    }
}
