// Shared batch/live observability vocabulary: dump filters, output documents,
// and deterministic JSON serialization. Batch driver: `driver::run_headless`.
// See: context/plans/done/agentic-observability

#[cfg(all(feature = "observability", feature = "capture"))]
mod capture_run;
#[cfg(feature = "observability")]
mod commands;
mod document;
#[cfg(feature = "observability")]
mod driver;
mod live_memory;
#[cfg(all(test, feature = "observability"))]
mod npc_fixture;
#[cfg(feature = "observability")]
mod player_look;
#[cfg(all(test, feature = "observability"))]
mod player_test_fixtures;
mod runspec;
mod strikes;
#[cfg(feature = "observability")]
mod tick_loop;
#[cfg(all(test, feature = "observability"))]
mod weapon_command_tests;

#[cfg(feature = "observability")]
pub(crate) use driver::run_headless;

#[cfg(feature = "observe-live")]
pub(crate) use document::{OutOfFrame, OutputDocument};
#[cfg(feature = "observability")]
pub(crate) use document::{TickEventRecord, slot_dump};
pub(crate) use document::{build_output_document, build_player_summary};
#[cfg(feature = "observe-live")]
pub(crate) use live_memory::LiveMemorySection;
#[cfg(feature = "observe-live")]
pub(crate) use runspec::DumpSpec;
#[cfg(feature = "observability")]
pub(crate) use runspec::{AimCommand, CommandEntry, RunSpec, parse_runspec};

use postretro_entities::ComponentKind;
use serde::Serialize;
use thiserror::Error;

/// Failure applying a [`runspec::DumpSpec`] against a registry. The only currently
/// possible failure is an unrecognized component-kind filter string; it is a
/// bad *value* (not a malformed document), so it surfaces here at dump time
/// rather than at runspec-parse time. The headless driver exits non-zero on it.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum DumpError {
    #[error("unknown component-kind filter {0:?}")]
    UnknownComponentKind(String),
}

/// Every component kind, in `ComponentKind` discriminant order. The array length
/// is pinned to [`ComponentKind::COUNT`], so adding a variant without extending
/// this list is a compile error (length mismatch) — the dump's kind iteration
/// can never silently skip a new component.
const ALL_KINDS: [ComponentKind; ComponentKind::COUNT] = [
    ComponentKind::Transform,
    ComponentKind::Light,
    ComponentKind::BillboardEmitter,
    ComponentKind::SpriteVisual,
    ComponentKind::FogVolume,
    ComponentKind::PlayerMovement,
    ComponentKind::Weapon,
    ComponentKind::DescriptorProvenance,
    ComponentKind::Mesh,
    ComponentKind::Health,
    ComponentKind::Agent,
    ComponentKind::Brain,
    ComponentKind::KinematicMover,
    ComponentKind::TriggerVolume,
    ComponentKind::AmmoReserve,
    ComponentKind::Spawner,
    ComponentKind::EntityState,
    ComponentKind::DeferredEffect,
    ComponentKind::Inventory,
    ComponentKind::Touchable,
    ComponentKind::Projectile,
    ComponentKind::HitVolume,
    ComponentKind::MapOrdinal,
    ComponentKind::Immersion,
    ComponentKind::Teleporter,
    ComponentKind::ProjectileTrap,
    ComponentKind::GhostLink,
    ComponentKind::DefenseLayers,
    ComponentKind::AttackPool,
    ComponentKind::Seam,
    ComponentKind::StatusPresence,
    ComponentKind::EmissiveVolume,
    ComponentKind::WeaponSpeed,
];

/// Snake_case name for a component kind, matching `ComponentValue`'s serde
/// envelope `"kind"` tag exactly. `ComponentKind`'s own derive is PascalCase, so
/// this module owns the snake_case mapping rather than touching that derive.
///
/// Exhaustive `match` with no `_` arm on purpose: a new component kind is a
/// compile error here, forcing the author to give it a stable filter string
/// rather than have the dump filter silently miss it.
fn component_kind_snake(kind: ComponentKind) -> &'static str {
    match kind {
        ComponentKind::Transform => "transform",
        ComponentKind::Light => "light",
        ComponentKind::BillboardEmitter => "billboard_emitter",
        ComponentKind::SpriteVisual => "sprite_visual",
        ComponentKind::FogVolume => "fog_volume",
        ComponentKind::PlayerMovement => "player_movement",
        ComponentKind::Weapon => "weapon",
        ComponentKind::DescriptorProvenance => "descriptor_provenance",
        ComponentKind::Mesh => "mesh",
        ComponentKind::Health => "health",
        ComponentKind::Agent => "agent",
        ComponentKind::Brain => "brain",
        ComponentKind::KinematicMover => "kinematic_mover",
        ComponentKind::TriggerVolume => "trigger_volume",
        ComponentKind::AmmoReserve => "ammo_reserve",
        ComponentKind::Spawner => "spawner",
        ComponentKind::EntityState => "entity_state",
        ComponentKind::DeferredEffect => "deferred_effect",
        ComponentKind::Inventory => "inventory",
        ComponentKind::Touchable => "touchable",
        ComponentKind::Projectile => "projectile",
        ComponentKind::HitVolume => "hit_volume",
        ComponentKind::MapOrdinal => "map_ordinal",
        ComponentKind::Immersion => "immersion",
        ComponentKind::Teleporter => "teleporter",
        ComponentKind::ProjectileTrap => "projectile_trap",
        ComponentKind::GhostLink => "ghost_link",
        ComponentKind::DefenseLayers => "defense_layers",
        ComponentKind::AttackPool => "attack_pool",
        ComponentKind::Seam => "seam",
        ComponentKind::StatusPresence => "status_presence",
        ComponentKind::EmissiveVolume => "emissive_volume",
        ComponentKind::WeaponSpeed => "weapon_speed",
    }
}

/// Resolve a snake_case component-kind filter string to its [`ComponentKind`].
/// `None` when the string names no known kind (the caller maps that to a
/// [`DumpError::UnknownComponentKind`]).
fn parse_component_kind(name: &str) -> Option<ComponentKind> {
    ALL_KINDS
        .into_iter()
        .find(|kind| component_kind_snake(*kind) == name)
}

/// Serialize any value to pretty JSON with every map (object) key in sorted
/// order, recursively. This is the determinism guarantee for the dump: several
/// `ComponentValue` payloads carry std `HashMap` fields (health zone
/// multipliers, mesh animation states) whose serde iteration order is randomized
/// per process, so a direct `serde_json::to_string` would differ byte-for-byte
/// across runs. Going through a `serde_json::Value` and sorting object keys makes
/// the output stable regardless of the hasher seed or the serde_json
/// `preserve_order` feature. Array order is data-bearing and is left untouched.
pub(crate) fn to_deterministic_json<T: Serialize>(value: &T) -> Result<String, serde_json::Error> {
    let mut json = serde_json::to_value(value)?;
    sort_json_maps(&mut json);
    serde_json::to_string_pretty(&json)
}

/// Recursively reorder every JSON object's entries into ascending key order.
fn sort_json_maps(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries: Vec<(String, serde_json::Value)> =
                std::mem::take(map).into_iter().collect();
            for (_, child) in entries.iter_mut() {
                sort_json_maps(child);
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut sorted = serde_json::Map::new();
            for (key, child) in entries {
                sorted.insert(key, child);
            }
            *map = sorted;
        }
        serde_json::Value::Array(items) => {
            for item in items.iter_mut() {
                sort_json_maps(item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use postretro_entities::components::agent::AgentComponent;
    use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
    use postretro_entities::components::brain::BrainComponent;
    use postretro_entities::components::health::HealthComponent;
    use postretro_entities::components::light::{FalloffKind, LightComponent, LightKind};
    use postretro_entities::components::mesh::MeshComponent;
    use postretro_entities::components::player_movement::PlayerMovementComponent;
    use postretro_entities::components::projectile::ProjectileComponent;
    use postretro_entities::components::sprite_visual::SpriteVisual;
    use postretro_entities::components::weapon::WeaponComponent;
    use postretro_entities::{
        ActionVerb, AirParams, AmmoReserve, AttackParams, BehaviorActivityDescriptor,
        BehaviorGraphDescriptor, BehaviorGraphEnvelope, CapsuleParams, ComponentValue,
        DescriptorProvenance, DescriptorSpawnPath, EntityId, FallParams, FogVolumeComponent,
        GroundParams, KinematicMoverComponent, KinematicMoverMode, MotionVerb,
        PlayerMovementDescriptor, ResolutionMode, SlopeParams, SpeedParams, Transform,
        TriggerActivation, TriggerCommand, TriggerFireMode, TriggerVolumeComponent,
        WeaponDescriptor,
    };
    use std::collections::{BTreeSet, HashMap};

    /// Minimal valid movement descriptor for materializing a representative
    /// `PlayerMovementComponent` in [`sample_component_value`].
    fn sample_player_movement_descriptor() -> PlayerMovementDescriptor {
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
            vault: None,
            swim: None,
            view_feel: None,
        }
    }

    /// One representative, validly-shaped `ComponentValue` for each
    /// `ComponentKind`, used to derive the real serde `"kind"` tag. Exhaustive
    /// `match` with no `_` arm on purpose: a new component kind is a compile
    /// error here, so the drift guard below can never silently skip it.
    fn sample_component_value(kind: ComponentKind) -> ComponentValue {
        match kind {
            ComponentKind::Transform => ComponentValue::Transform(Transform::default()),
            ComponentKind::Light => ComponentValue::Light(LightComponent {
                origin: [0.0, 0.0, 0.0],
                light_type: LightKind::Point,
                intensity: 1.0,
                color: [1.0, 1.0, 1.0],
                falloff_model: FalloffKind::Linear,
                falloff_range: 10.0,
                cone_angle_inner: None,
                cone_angle_outer: None,
                cone_direction: None,
                is_dynamic: false,
                animated_slot: None,
                follow_transform: false,
                carrier: None,
                animation: None,
                follow_glow: false,
            }),
            ComponentKind::BillboardEmitter => {
                ComponentValue::BillboardEmitter(BillboardEmitterComponent {
                    rate: 1.0,
                    burst: None,
                    spread: 0.0,
                    lifetime: 1.0,
                    velocity: [0.0, 0.0, 0.0],
                    buoyancy: 0.0,
                    drag: 0.0,
                    size_over_lifetime: [1.0].into(),
                    opacity_over_lifetime: [1.0].into(),
                    color: [1.0, 1.0, 1.0],
                    sprite: "sprite".into(),
                    spin_rate: 0.0,
                    spin_animation: None,
                })
            }
            ComponentKind::SpriteVisual => ComponentValue::SpriteVisual(SpriteVisual {
                collection: "sprite".into(),
                size: 1.0,
                opacity: 1.0,
                rotation: 0.0,
                tint: [1.0, 1.0, 1.0],
            }),
            ComponentKind::FogVolume => ComponentValue::FogVolume(FogVolumeComponent {
                density: 0.1,
                glow: 0.0,
                edge_softness: 0.0,
                falloff: 1.0,
                tint: [1.0, 1.0, 1.0],
                saturation: 1.0,
                min_brightness: 0.0,
                light_range: 1.0,
                animation: None,
            }),
            ComponentKind::PlayerMovement => ComponentValue::PlayerMovement(Box::new(
                PlayerMovementComponent::from_descriptor(&sample_player_movement_descriptor()),
            )),
            ComponentKind::Weapon => {
                ComponentValue::Weapon(WeaponComponent::from_descriptor(&WeaponDescriptor {
                    secondary_route: None,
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
                    range: 20.0,
                    primary: postretro_foundation::WeaponActivationDescriptor::single(
                        postretro_foundation::ActivationTrigger::Press,
                        100.0,
                    ),
                    secondary: None,
                    resolution: ResolutionMode::Hitscan,
                    projectile: None,
                    splash: None,
                    credit_source: None,
                    viewmodel: None,
                    placement: None,
                    viewmodel_motion: None,
                    clips: None,
                    glow: None,
                    muzzle_offset: None,
                    resource: None,
                    lower_ms: 0,
                    raise_ms: 0,
                    block_during_reload: None,
                    damage_type: None,
                    modes: Vec::new(),
                    default_mode: None,
                    mode_switch_ms: 0,
                }))
            }
            ComponentKind::DescriptorProvenance => {
                ComponentValue::DescriptorProvenance(DescriptorProvenance {
                    canonical_name: "test_archetype".into(),
                    owned_components: BTreeSet::new(),
                    map_overrides: BTreeSet::new(),
                    spawn_path: DescriptorSpawnPath::MapPlacement,
                })
            }
            ComponentKind::Mesh => {
                ComponentValue::Mesh(Box::new(MeshComponent::stateless("test_model".into())))
            }
            ComponentKind::Health => ComponentValue::Health(HealthComponent {
                max: 1.0,
                current: 1.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: HashMap::new(),
                contributor_ledger: Default::default(),
            }),
            ComponentKind::Agent => ComponentValue::Agent(AgentComponent::new(0.3, 1.6, 0.35, 5.0)),
            ComponentKind::Brain => {
                ComponentValue::Brain(BrainComponent::from_graph(&BehaviorGraphDescriptor {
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
                                action: Some(ActionVerb::Attack {
                                    name: "attack".to_string(),
                                    at: None,
                                    at_default: false,
                                }),
                                on_enter: None,
                                facing: None,
                                reposition: None,
                                attack_turn: None,
                                speed: None,
                                layers: Default::default(),
                            },
                        )]),
                        transitions: Default::default(),
                    },
                    candidate_filter: None,
                    retaliation: None,
                    patrol: None,
                    attacks: std::collections::BTreeMap::from([(
                        "attack".to_string(),
                        AttackParams {
                            strike: None,
                            sound: None,
                            weapon: None,
                            damage: Some(5.0),
                            max_range: Some(2.0),
                            cooldown_ms: Some(500.0),
                            engagement_radius: None,
                            standoff_distance: None,
                            queue_range: None,
                            damage_type: None,
                            draws: None,
                            mode: None,
                        },
                    )]),
                    engagement_radius: None,
                    move_speed: 3.0,
                }))
            }
            ComponentKind::KinematicMover => {
                ComponentValue::KinematicMover(KinematicMoverComponent::new(
                    1,
                    postretro_entities::KinematicMoverConfig {
                        waypoints: vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)],
                        waypoint_names: vec!["a".to_string(), "b".to_string()],
                        speed_mps: 1.0,
                        wait_ms: 0.0,
                        mode: KinematicMoverMode::Once,
                        started: false,
                        spin_axis: Vec3::ZERO,
                        initial_spin_rate_rad_s: 0.0,
                        spin_accel_rad_s2: 0.0,
                        carry_yaw: false,
                    },
                ))
            }
            ComponentKind::TriggerVolume => {
                ComponentValue::TriggerVolume(TriggerVolumeComponent::new(
                    TriggerActivation::Touch,
                    "sample".to_string(),
                    String::new(),
                    String::new(),
                    TriggerCommand::Start,
                    TriggerFireMode::Once,
                    0.0,
                    true,
                ))
            }
            ComponentKind::AmmoReserve => ComponentValue::AmmoReserve(AmmoReserve::new()),
            ComponentKind::Spawner => {
                ComponentValue::Spawner(postretro_entities::components::spawner::SpawnerComponent {
                    archetype_name: String::new(),
                    count: 0,
                    spawned_tags: Vec::new(),
                    keep_corpse: false,
                    resolved: false,
                })
            }
            ComponentKind::EntityState => {
                ComponentValue::EntityState(postretro_entities::EntityStateComponent::default())
            }
            ComponentKind::DeferredEffect => ComponentValue::DeferredEffect(
                postretro_entities::DeferredEffectComponent::default(),
            ),
            ComponentKind::Inventory => ComponentValue::Inventory(
                postretro_entities::components::inventory::Inventory::default(),
            ),
            ComponentKind::Touchable => ComponentValue::Touchable(
                postretro_entities::components::touchable::TouchableComponent {
                    mode: postretro_foundation::data_descriptors::TouchMode::Auto,
                    radius: 40.0,
                },
            ),
            ComponentKind::MapOrdinal => ComponentValue::MapOrdinal(
                postretro_entities::components::map_ordinal::MapOrdinal(0),
            ),
            ComponentKind::Teleporter => {
                ComponentValue::Teleporter(postretro_entities::TeleporterComponent {
                    index: 0,
                    source_entity: 0,
                    armed: true,
                    arrival_sound: String::new(),
                    on_teleport: String::new(),
                })
            }
            ComponentKind::ProjectileTrap => ComponentValue::ProjectileTrap(
                postretro_entities::components::projectile_trap::ProjectileTrapComponent::new(
                    "enemy_rifle".to_string(),
                    1000.0,
                    0.0,
                    false,
                ),
            ),
            ComponentKind::GhostLink => {
                ComponentValue::GhostLink(postretro_entities::GhostLinkComponent {
                    index: 0,
                    source_entity: 0,
                    armed: true,
                    members: 0b1111,
                    filter: Default::default(),
                })
            }
            ComponentKind::DefenseLayers => ComponentValue::DefenseLayers(
                postretro_entities::components::defense_layers::DefenseLayersComponent::default(),
            ),
            ComponentKind::AttackPool => ComponentValue::AttackPool(
                postretro_entities::components::attack_pool::AttackPoolComponent::new(
                    "arena_guard".to_string(),
                    "arena".to_string(),
                ),
            ),
            ComponentKind::Seam => ComponentValue::Seam(postretro_entities::SeamComponent {
                index: 0,
                source_entity: 0,
                name: "sample".to_string(),
                armed: true,
                on_arrive: String::new(),
            }),
            ComponentKind::StatusPresence => ComponentValue::StatusPresence(
                postretro_entities::components::statuses::StatusPresenceComponent { bits: 1 },
            ),
            ComponentKind::EmissiveVolume => ComponentValue::EmissiveVolume(
                postretro_entities::EmissiveVolumeComponent::authored(0.0, 1.0, [1.0, 0.5, 0.0]),
            ),
            ComponentKind::WeaponSpeed => ComponentValue::WeaponSpeed(
                postretro_entities::components::weapon_speed::WeaponSpeedComponent {
                    descriptor: Some("player".to_string()),
                    switch: 1.5,
                    reload: 1.0,
                    attack: 1.0,
                },
            ),
            ComponentKind::Immersion => ComponentValue::Immersion(
                postretro_entities::components::immersion::ImmersionComponent {
                    immersion: 0.5,
                    fluid: None,
                },
            ),
            ComponentKind::HitVolume => ComponentValue::HitVolume(
                postretro_entities::components::hit_volume::HitVolumeComponent {
                    hitbox: postretro_entities::components::health::Hitbox {
                        half_extents: Vec3::ONE,
                        offset: Vec3::ZERO,
                    },
                    on_pawn: false,
                },
            ),
            ComponentKind::Projectile => ComponentValue::Projectile(ProjectileComponent {
                source_sounds: None,
                predicted_visible: true,
                source_action: None,
                source_shot: None,
                activation: None,
                source_weapon: None,
                source_mode: None,
                knockback_impulse: [0.0; 3],
                direction: [0.0, 0.0, -1.0],
                speed: 20.0,
                radius: 0.1,
                remaining_range: 64.0,
                remaining_lifetime: 1.0,
                damage: 10.0,
                credit_source: "test.projectile".to_string(),
                owner_pawn: EntityId::from_raw(1),
                owner_life: 0,
                owner_faction: None,
                owner_weapon: EntityId::from_raw(2),
                attackerless: false,
                spawned: false,
                predicted_shot_id: None,
                elapsed_flight_age: 0.0,
                flipbook_active: false,
                impact_light: None,
                splash: None,
                damage_type: None,
            }),
        }
    }

    #[test]
    fn component_kind_snake_matches_component_value_serde_tag_for_every_kind() {
        // Drift guard: for every ComponentKind, the hand-written filter string
        // must equal the `kind` tag ComponentValue's own serde envelope emits.
        // `sample_component_value`'s exhaustive match means a new variant is a
        // compile error there, not a silently-passing test here.
        for kind in ALL_KINDS {
            let value = sample_component_value(kind);
            let json = serde_json::to_value(&value).unwrap();
            let tag = json.get("kind").unwrap().as_str().unwrap();
            assert_eq!(tag, component_kind_snake(kind), "kind={kind:?}");
        }
    }

    #[test]
    fn parse_component_kind_round_trips_every_kind() {
        for kind in ALL_KINDS {
            assert_eq!(parse_component_kind(component_kind_snake(kind)), Some(kind));
        }
    }

    #[test]
    fn parse_component_kind_rejects_unknown_string() {
        assert_eq!(parse_component_kind("not_a_component"), None);
        // PascalCase (the raw `ComponentKind` derive) is deliberately NOT a
        // valid filter string — only the snake_case envelope tag is.
        assert_eq!(parse_component_kind("Health"), None);
    }

    fn health_with_multipliers(pairs: &[(&str, f32)]) -> ComponentValue {
        let mut zone_multipliers = HashMap::new();
        for (tag, factor) in pairs {
            zone_multipliers.insert((*tag).to_string(), *factor);
        }
        ComponentValue::Health(HealthComponent {
            max: 100.0,
            current: 100.0,
            hitbox: None,
            death_handled: false,
            pending_kill_credit: None,
            zone_multipliers,
            contributor_ledger: Default::default(),
        })
    }

    #[test]
    fn deterministic_json_sorts_hashmap_keys_regardless_of_insertion_order() {
        // The HashMap-order determinism constraint: two logically-identical
        // payloads whose `zone_multipliers` were inserted in different orders
        // must serialize byte-for-byte identically.
        let forward = health_with_multipliers(&[("head", 2.0), ("leg", 0.5), ("torso", 1.0)]);
        let reverse = health_with_multipliers(&[("torso", 1.0), ("leg", 0.5), ("head", 2.0)]);

        let a = to_deterministic_json(&forward).unwrap();
        let b = to_deterministic_json(&reverse).unwrap();
        assert_eq!(a, b, "map key order must not leak into serialized output");
    }

    #[test]
    fn deterministic_json_is_stable_across_repeated_calls() {
        let value = health_with_multipliers(&[("a", 1.0), ("b", 2.0), ("c", 3.0)]);
        let first = to_deterministic_json(&value).unwrap();
        let second = to_deterministic_json(&value).unwrap();
        assert_eq!(first, second);
    }
}
