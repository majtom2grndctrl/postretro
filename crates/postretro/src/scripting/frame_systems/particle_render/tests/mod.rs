// Shared worlds, spawners and views for the particle collector tests.

use super::*;
use glam::Vec3;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::sprite_visual::SpriteVisual;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::registry::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
use postretro_level_loader::{CellData, LevelWorld};
use postretro_render_cpu::planar_reflection::MirrorCamera;
use postretro_render_cpu::smoke::{SPRITE_INSTANCE_SIZE, SpriteInstance};
use postretro_sim::particle_pool::ParticlePool;
use postretro_visibility::{Frustum, VisibleCells};

mod bodies;
mod culling;
mod look;
mod mirror;
mod registration;
mod scale;

// The collector culls each billboard by the runtime cell of *its own* world
// position against the frame's visible set. The membership half mirrors the
// mesh path (`postretro_render_cpu::mesh_pass::mesh_visible_in_cell`), whose
// own tests pin the membership decision against a synthetic visible-set.
//
// `single_cell_world` is a minimal world where cell 0 spans all space, so any
// position lands in cell 0; a visible set of `Culled([0])` includes it and
// `Culled([1])` culls it. Used by the position-agnostic packing/fallback
// tests where every particle shares one cell.
fn single_cell_world() -> LevelWorld {
    LevelWorld {
        vertices: vec![],
        indices: vec![],
        face_meta: vec![],
        cells: vec![CellData {
            bounds_min: Vec3::splat(-1.0e6),
            bounds_max: Vec3::splat(1.0e6),
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        }],
        cell_portal_refs: vec![],
        cell_locator_root: postretro_level_loader::CellLocatorChild::Cell(0),
        cell_locator_nodes: vec![],
        portals: vec![],
        has_portals: false,
        portal_planes: Default::default(),
        cell_visibility: None,
        texture_names: vec![],
        texture_cache_keys: TextureCacheKeysSection { keys: vec![] },
        emissive: Default::default(),
        area_glow: Default::default(),
        surface_classes: Default::default(),
        sky: None,
        bvh: postretro_render_data::geometry::BvhTree {
            nodes: vec![],
            leaves: vec![],
            root_node_index: 0,
        },
        lights: vec![],
        light_influences: vec![],
        sh_volume: None,
        sh_storage: postretro_level_loader::ShStorage::Legacy,
        probe_depth_tiles: None,
        mover_probe_channel: None,
        lightmap: None,
        lightmap_mode: postretro_level_loader::LightmapMode::Shadowed,
        sdf_atlas: None,
        chunk_light_list: None,
        animated_light_chunks: None,
        animated_light_weight_maps: None,
        delta_sh_volumes: None,
        direct_sh_volume: None,
        direct_sh_delta_volumes: None,
        animated_direct_sh_delta_volumes: None,
        billboard_direct_scatter_volume: None,
        animated_billboard_direct_scatter_delta_volumes: None,
        entity_shadow_lights: vec![],
        shadowmask_atlas: None,
        vertex_spec_owners: Vec::new(),
        vertex_emissive_volumes: Vec::new(),
        gpu_lighting_payloads: Default::default(),
        lightmap_storage: Default::default(),
        data_script: None,
        map_entities: Vec::new(),
        kinematic_geometry: postretro_level_loader::KinematicGeometry::default(),
        trigger_volumes: Vec::new(),
        fog_volumes: Vec::new(),
        fog_pixel_scale: 4,
        environment_volumes: Default::default(),
        teleporters: Default::default(),
        ghost_links: Default::default(),
        seams: Default::default(),
        blocking_volumes: Vec::new(),
        assemblies: Default::default(),
        environment_push_forces: Vec::new(),
        reflection_probes: None,
        reflection_probe_streaming: Default::default(),
        reflection_probe_stream: None,
        fog_cell_masks: None,
        navmesh: None,
        cell_draw_index: None,
        cluster_directory: None,
        cell_residency_set: None,
        prl_read_counters: None,
    }
}

/// A world with two cells split by the `x = 0` plane: a position with
/// `x >= 0` lands in **cell 0** (front), `x < 0` lands in **cell 1** (back).
/// This lets a test place a particle and its emitter on opposite sides of
/// the plane so the cull decision keys on the particle's *own* cell, not the
/// emitter's.
fn two_cell_world() -> LevelWorld {
    let mut world = single_cell_world();
    world.cells = vec![
        CellData {
            bounds_min: Vec3::new(0.0, -1.0e6, -1.0e6),
            bounds_max: Vec3::splat(1.0e6),
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        },
        CellData {
            bounds_min: Vec3::splat(-1.0e6),
            bounds_max: Vec3::new(0.0, 1.0e6, 1.0e6),
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        },
    ];
    world.cell_locator_root = postretro_level_loader::CellLocatorChild::Node(0);
    world.cell_locator_nodes = vec![postretro_level_loader::CellLocatorNodeData {
        plane_normal: Vec3::new(1.0, 0.0, 0.0),
        plane_distance: 0.0,
        front: postretro_level_loader::CellLocatorChild::Cell(0),
        back: postretro_level_loader::CellLocatorChild::Cell(1),
    }];
    world
}

/// The sprites packed `bytes` hold.
fn unpacked(bytes: &[u8]) -> Vec<SpriteInstance> {
    let (instances, rest) = bytes.as_chunks::<SPRITE_INSTANCE_SIZE>();
    assert!(rest.is_empty(), "whole instances only");
    instances.iter().map(SpriteInstance::unpack).collect()
}

/// Spawn through the production pool path. Collection names resolve only here.
fn spawn_particle(
    pool: &mut ParticlePool,
    collector: &mut ParticleRenderCollector,
    position: Vec3,
    sprite: &str,
) {
    spawn_particle_for(pool, collector, position, sprite, None);
}

fn spawn_particle_for(
    pool: &mut ParticlePool,
    collector: &mut ParticleRenderCollector,
    position: Vec3,
    sprite: &str,
    emitter: Option<EntityId>,
) {
    let parameters = postretro_sim::particle_pool::ParticleParameters {
        lifetime: 10.0,
        buoyancy: 0.0,
        drag: 0.0,
        size_curve: [1.0].into(),
        opacity_curve: [0.5].into(),
        collection: collector.resolve_collection(sprite).unwrap_or(usize::MAX),
        tint: [1.0; 3],
    };
    assert!(pool.spawn_emitter(
        emitter.unwrap_or(EntityId::from_raw(1)),
        &parameters,
        position,
        Vec3::ZERO,
        0.0
    ));
}

/// Projectile flight stays in the registry and the body persists until impact.
fn spawn_projectile_sprite(
    registry: &mut EntityRegistry,
    position: Vec3,
    sprite: &str,
) -> EntityId {
    let id = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry
        .set_component(
            id,
            ProjectileComponent {
                source_sounds: None,
                predicted_visible: true,
                source_action: None,
                source_shot: None,
                knockback_impulse: [0.0; 3],
                direction: [0.0, 0.0, -1.0],
                speed: 40.0,
                radius: 0.2,
                remaining_range: 64.0,
                remaining_lifetime: 2.0,
                damage: 25.0,
                credit_source: "plasma.primary".to_string(),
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
                source_weapon: None,
                source_mode: None,
                activation: None,
                damage_type: None,
            },
        )
        .unwrap();
    registry
        .set_component(
            id,
            SpriteVisual {
                collection: sprite.into(),
                size: 0.4,
                opacity: 0.9,
                rotation: 0.25,
                tint: [0.2, 0.8, 1.0],
            },
        )
        .unwrap();
    id
}

/// Spawn a bare emitter entity (just a `Transform`) and return its id so a
/// particle can back-reference it. The emitter's position is *not* consulted
/// by the cull (that is per-particle now); these helpers place the emitter
/// only to prove the particle's own cell — not its emitter's — drives the
/// decision.
fn spawn_emitter(registry: &mut EntityRegistry, position: Vec3) -> EntityId {
    registry.spawn(Transform {
        position,
        ..Transform::default()
    })
}

/// The proof view over water at height 0: 2 m up, looking down and ahead,
/// 60° square, and its mirror camera.
fn mirror_proof_views() -> (glam::Mat4, MirrorCamera) {
    let eye = Vec3::new(0.0, 2.0, 0.0);
    let view = glam::camera::rh::view::look_at_mat4(eye, Vec3::new(0.0, 0.5, 5.0), Vec3::Y);
    let projection =
        glam::camera::rh::proj::directx::perspective(60.0_f32.to_radians(), 1.0, 0.1, 100.0);
    let camera =
        MirrorCamera::new(eye, view, projection, 0.0, None).expect("the eye is above the water");
    (projection * view, camera)
}
