//! One level with something of everything a host registers, for tests that take
//! the commit's stages apart: a mover, a teleporter, a ghost link, a player
//! start, placed descriptor entities, a spawner and a data script.
//! See: context/lib/boot_sequence.md §3

use std::collections::BTreeMap;
use std::path::Path;

use glam::Vec3;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityTypeDescriptor, Transform,
};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_format::ghost_links::{GhostLinkRecord, GhostMembers};
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_level_format::teleporters::{TeleportMode, TeleporterRecord};
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::data_descriptors::{
    HealthDescriptor, InventoryDescriptor, LightDescriptor, TriggerEventDescriptor,
};

use super::lifecycle_commit_tests::{MODEL, host_level_change};
use super::lifecycle_test_fixtures::{descriptor, script_ctx};
use super::*;
use crate::netcode::NetEndpoint;
use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
use crate::scripting::builtins::entity_spawner;
use crate::spawn_pose::tests::movement_descriptor;

pub(super) const GRUNT: &str = "stage_grunt";
pub(super) const LAMP: &str = "stage_lamp";
pub(super) const RAIDER: &str = "stage_raider";
pub(super) const WAVE: &str = "stage_wave";
pub(super) const LAMP_SPRITE: &str = "stage_lamp_smoke";
pub(super) const RAIDER_SPRITE: &str = "stage_raider_smoke";
pub(super) const PUFF_SPRITE: &str = "stage_puff_smoke";
/// The gun [`arm_players`] hands out, how fast it shoots, and what it sounds
/// like.
const GUN: &str = "stage_gun";
pub(super) const SHOT_SPEED: f32 = 60.0;
pub(super) const SHOT_SOUND: &str = "fixtures/jump";
/// The placed lamp's authored emitter rate.
pub(super) const LAMP_RATE: f32 = 3.0;

fn emitter(sprite: &str) -> BillboardEmitterComponent {
    BillboardEmitterComponent {
        rate: 1.0,
        burst: None,
        spread: 0.0,
        lifetime: 0.5,
        velocity: [0.0; 3],
        buoyancy: 0.0,
        drag: 0.0,
        size_over_lifetime: vec![1.0].into(),
        opacity_over_lifetime: vec![1.0].into(),
        color: [1.0; 3],
        sprite: sprite.to_string(),
        spin_rate: 0.0,
        spin_animation: None,
    }
}

pub(super) fn trail() -> BillboardEmitterComponent {
    emitter(PUFF_SPRITE)
}

/// The collection id an emitter of `sprite` draws from.
pub(super) fn collection_id(sprite: &str) -> String {
    crate::sprite_collection::derive_collection_id(sprite, Some(0.5), None, 0.0, None, None)
}

fn enemy(classname: &str) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor(classname);
    descriptor.mesh.as_mut().unwrap().model = MODEL.to_string();
    descriptor
}

fn stage_descriptors() -> Vec<EntityTypeDescriptor> {
    let mut lamp = enemy(LAMP);
    lamp.behavior = None;
    lamp.health = Some(HealthDescriptor {
        max: 10.0,
        hitbox: None,
        zone_multipliers: Default::default(),
        ..Default::default()
    });
    lamp.emitter = Some(emitter(LAMP_SPRITE));
    let mut raider = enemy(RAIDER);
    raider.emitter = Some(emitter(RAIDER_SPRITE));
    raider.light = Some(LightDescriptor {
        color: [1.0, 0.5, 0.2],
        intensity: 2.0,
        range: 4.0,
        is_dynamic: true,
    });
    vec![
        movement_descriptor("player", 0.4, 0.8, 0.5),
        enemy(GRUNT),
        lamp,
        raider,
    ]
}

pub(super) fn placement(
    classname: &str,
    x: f32,
    tags: &[&str],
    keys: &[(&str, &str)],
) -> MapEntityRecord {
    MapEntityRecord {
        classname: classname.to_string(),
        origin: [x, 1.0, 0.0],
        angles: [0.0; 3],
        key_values: keys
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
    }
}

/// A mover, a teleporter, a ghost link, a player start, two placed descriptor
/// entities and a spawner: something of everything a host registers.
pub(super) fn furnish(world: &mut LevelWorld) {
    world.kinematic_geometry = crate::runtime_movers::spawn_state_tests::door(
        Vec3::new(30.0, 1.0, 0.0),
        Vec3::new(30.0, 9.0, 0.0),
    );
    let brushes = vec![EnvironmentBrush {
        aabb_min: [40.0, 0.0, 0.0],
        aabb_max: [42.0, 2.0, 2.0],
        planes: Vec::new(),
    }];
    world.teleporters.teleporters = vec![TeleporterRecord {
        source_entity: 900,
        mode: TeleportMode::Seamless,
        enabled_on_spawn: false,
        brushes: brushes.clone(),
        destination_origin: [50.0, 0.0, 0.0],
        destination_yaw: 0.0,
        landmark_origin: [41.0, 0.0, 0.0],
        landmark_yaw: 0.0,
        arrival_sound: String::new(),
        on_teleport: String::new(),
    }];
    world.ghost_links.links = vec![GhostLinkRecord {
        source_entity: 901,
        enabled_on_spawn: true,
        members: GhostMembers::all(),
        style: String::new(),
        brushes,
        landmark_origin: [41.0, 0.0, 0.0],
        landmark_yaw: 0.0,
        target_origin: [50.0, 0.0, 0.0],
        target_yaw: 0.0,
        ghost_tags: Vec::new(),
    }];
    let rate = LAMP_RATE.to_string();
    world.map_entities.extend([
        placement("player_spawn", 0.0, &[], &[]),
        placement(GRUNT, 4.0, &[], &[]),
        placement(LAMP, 6.0, &["lamp"], &[("initial_rate", &rate)]),
        placement(
            entity_spawner::CLASSNAME,
            20.0,
            &[WAVE],
            &[("archetype", RAIDER), ("count", "2")],
        ),
    ]);
}

/// `levelLoad`, from a level data script: `reactions` as a raw manifest.
pub(super) fn data_script(reactions: serde_json::Value) -> DataScriptSection {
    data_script_of(&format!("return {{ reactions: {reactions} }};"))
}

/// A level data script whose `setupLevel` runs `body`.
pub(super) fn data_script_of(body: &str) -> DataScriptSection {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stages.ts");
    let source = format!("export function setupLevel() {{ {body} }}");
    std::fs::write(&path, source).unwrap();
    DataScriptSection {
        compiled_bytes: postretro_script_compiler::bundle_entry(&path)
            .expect("the data script bundles")
            .into_bytes(),
        source_path: "stages.ts".to_string(),
    }
}

/// The mod `furnish` places from, hosting a catalog level change.
pub(super) fn prepare_host(app: &mut App) {
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    data.entities = stage_descriptors();
    data.replace_global_trigger_events(vec![TriggerEventDescriptor {
        tag: "gate".to_string(),
        event: "enter".to_string(),
        fire: vec!["levelLoad".to_string()],
        levels: Vec::new(),
    }]);
    drop(data);
    let session = app.session.as_mut().unwrap();
    session.classname_dispatch = crate::scripting::builtins::ClassnameDispatch::new();
    crate::scripting::builtins::register_builtins(&mut session.classname_dispatch);
    let reactions = &mut session.scripting.reaction_registry;
    crate::scripting::reactions::registry::register_emitter_reaction_primitives(reactions);
    crate::scripting::reactions::registry::register_spawner_reaction_primitives(
        reactions,
        session.scripting.spawn_context.clone(),
    );
    reactions.register_tagged("stagePuff", |registry, _tag, _targets, _args| {
        let puff = registry.spawn(Transform::default());
        registry.set_component(puff, emitter(PUFF_SPRITE)).unwrap();
        Ok(())
    });
    session.seat_table = Some(crate::netcode::SeatTable::local_only());
    host_level_change(app, Path::new("content/dev/maps/e2m1.prl"));
}

/// The mod's players spawn with a gun that shoots projectiles.
pub(super) fn arm_players(app: &App) {
    let weapon = serde_json::json!({
        "damage": 5.0,
        "range": 100.0,
        "resolution": "projectile",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        "projectile": {
            "speed": SHOT_SPEED,
            "radius": 0.1,
            "lifetimeMs": 10000.0,
            "visual": {
                "body": { "kind": "sprite", "sprite": "sprites/projectiles/plasma.png", "size": 0.2 },
            },
        },
        "sounds": { "fire": SHOT_SOUND, "impact": SHOT_SOUND },
    });
    let mut gun = descriptor(GUN);
    gun.weapon = Some(serde_json::from_value(weapon).unwrap());
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    for player in &mut data.entities {
        if player.movement.is_some() {
            player.inventory = Some(InventoryDescriptor {
                loadout: vec![GUN.to_string()],
            });
        }
    }
    data.entities.push(gun);
}

/// A `levelLoad` that fires the spawner.
pub(super) fn spawn_the_wave() -> serde_json::Value {
    serde_json::json!({ "name": "levelLoad", "primitive": "spawnFromSpawner", "tag": WAVE })
}

pub(super) fn network_id(app: &App, id: EntityId) -> Option<u32> {
    match app.session.as_ref().unwrap().net_endpoint.as_ref() {
        Some(NetEndpoint::Host { allocator, .. }) => {
            allocator.network_id_for_entity(id).map(|id| id.0)
        }
        _ => panic!("a host endpoint"),
    }
}

/// What each registered entity is, by network id.
pub(super) fn registered(app: &App) -> BTreeMap<u32, String> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::Transform)
        .filter_map(|(id, _)| Some((network_id(app, id)?, id)))
        .map(|(network_id, id)| {
            let class = registry
                .get_component::<DescriptorProvenance>(id)
                .map(|provenance| provenance.canonical_name.clone());
            let what = class.unwrap_or_else(|_| {
                [
                    (ComponentKind::KinematicMover, "mover"),
                    (ComponentKind::Teleporter, "teleporter"),
                    (ComponentKind::GhostLink, "ghost link"),
                ]
                .into_iter()
                .find(|(kind, _)| registry.has_component_kind(id, *kind).unwrap_or(false))
                .map_or("?", |(_, name)| name)
                .to_string()
            });
            (network_id, what)
        })
        .collect()
}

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

/// Every component of every entity, ids included.
pub(super) fn registry_dump(app: &App) -> Vec<(EntityId, ComponentValue)> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    ALL_KINDS
        .into_iter()
        .flat_map(|kind| registry.iter_with_kind(kind))
        .map(|(id, value)| (id, value.clone()))
        .collect()
}
