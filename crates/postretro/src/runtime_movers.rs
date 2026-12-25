//! Runtime consumption of PRL kinematic mover records.
//!
//! This module owns the load-spawn and collision-collider feed for section 43.
//! Network registration is owned by netcode/lifecycle, not this module.

use std::collections::{HashMap, HashSet};
use std::fmt;

use glam::Vec3;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, KinematicMoverComponent, Transform,
};
use postretro_level_format::environment_volumes::{
    EnvironmentBrush, EnvironmentPlane, EnvironmentVolumeRecord, EnvironmentVolumesSection,
};
use postretro_level_format::surface_class::SurfaceClassSection;
use postretro_level_loader::{KinematicGeometry, LevelWorld, LoadedKinematicMover, PortalData};
use postretro_renderer::ShSampleRegion;
use postretro_visibility::VisibleCells;

use crate::collision::moving::MoverCollider;
use crate::content_hash::{hash_f32, hash_len, hash_str, hash_u32, hash_vec3};
use crate::render::{KinematicMoverInstance, MoverOccluderAabb, MoverTravel};

mod blocking_volume_digest;
mod spawn_state;
#[cfg(test)]
pub(crate) mod spawn_state_tests;
mod travel;
#[cfg(test)]
mod travel_closet_tests;
#[cfg(test)]
mod travel_tests;
pub(crate) use spawn_state::SpawnStateMovers;
use spawn_state::spawn_transform;

/// Find a mover's entity by its level-stable mover id.
pub(crate) fn mover_entity(registry: &EntityRegistry, mover_id: u32) -> Option<EntityId> {
    registry
        .iter_with_kind(ComponentKind::KinematicMover)
        .find_map(|(id, value)| match value {
            ComponentValue::KinematicMover(mover) if mover.mover_id == mover_id => Some(id),
            _ => None,
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RuntimeMoverLoadError {
    message: String,
}

impl RuntimeMoverLoadError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for RuntimeMoverLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RuntimeMoverLoadError {}

pub(crate) const ENGINE_AUTO_CLOSE_MS: f32 = 0.0;

/// Spawn every loaded mover as one batch. Any failure removes entities already
/// created by this call before returning the original error.
#[cfg(any(test, feature = "capture"))]
pub(crate) fn spawn_loaded_kinematic_movers(
    registry: &mut EntityRegistry,
    world: &LevelWorld,
    mod_auto_close_ms: f32,
) -> Result<Vec<EntityId>, RuntimeMoverLoadError> {
    spawn_from_geometry_with_auto_close_default(
        registry,
        &world.kinematic_geometry,
        mod_auto_close_ms,
    )
}

pub(crate) fn build_loaded_mover_colliders(world: &LevelWorld) -> Vec<MoverCollider> {
    world
        .kinematic_geometry
        .movers
        .iter()
        .filter_map(|mover| build_mover_collider(mover, &world.surface_classes))
        .collect()
}

/// Canonical connection-time identity for every static input that can affect
/// deterministic prediction or collision. The net crate treats the digest as
/// opaque; keeping the byte recipe engine-side preserves that boundary.
pub(crate) fn level_content_digest(geometry: &KinematicGeometry, world: &LevelWorld) -> [u8; 32] {
    const FINGERPRINT_EPOCH: u32 = 6;

    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro-kinematic-static");
    hasher.update(&FINGERPRINT_EPOCH.to_le_bytes());
    hash_len(&mut hasher, geometry.movers.len());
    for mover in &geometry.movers {
        hasher.update(&mover.mover_id.to_le_bytes());
        hash_str(&mut hasher, &mover.name);
        hash_len(&mut hasher, mover.tags.len());
        for tag in &mover.tags {
            hash_str(&mut hasher, tag);
        }
        hash_vec3(&mut hasher, mover.origin);
        hash_str(&mut hasher, &mover.path);
        hash_f32(&mut hasher, mover.speed_mps);
        hash_f32(&mut hasher, mover.wait_ms);
        hasher.update(&[mover.move_mode, u8::from(mover.start_on_spawn)]);
        hash_vec3(&mut hasher, mover.spin_axis);
        hash_f32(&mut hasher, mover.spin_speed_deg_s);
        hash_f32(&mut hasher, mover.spin_accel_deg_s2);
        hasher.update(&[u8::from(mover.carry_yaw)]);

        hash_len(&mut hasher, mover.vertices.len());
        for vertex in &mover.vertices {
            for component in vertex.position {
                hash_f32(&mut hasher, component);
            }
        }
        hash_len(&mut hasher, mover.indices.len());
        for index in &mover.indices {
            hash_u32(&mut hasher, *index);
        }
        // As for a static triangle, below.
        let shots_pass = crate::collision::mover_shots_pass_by_triangle(
            &mover.indices,
            &mover.face_meta,
            |texture| world.surface_classes.texture(texture as usize),
        );
        for passes in shots_pass {
            hasher.update(&[u8::from(passes)]);
        }
    }

    hash_len(&mut hasher, geometry.waypoints.len());
    for waypoint in &geometry.waypoints {
        hash_str(&mut hasher, &waypoint.name);
        hash_str(&mut hasher, &waypoint.next);
        hash_vec3(&mut hasher, waypoint.origin);
    }

    // The client predicts movement and client-authoritative hit declarations
    // against this static trimesh. Hash only its collision inputs, not the
    // presentation and BSP-derived LevelWorld fields.
    hash_len(&mut hasher, world.vertices.len());
    for vertex in &world.vertices {
        for component in vertex.position {
            hash_f32(&mut hasher, component);
        }
    }
    hash_len(&mut hasher, world.indices.len());
    for index in &world.indices {
        hash_u32(&mut hasher, *index);
    }
    // A client predicts which triangles its shots pass, so that bit rides each
    // triangle: moving a cutout to another brush changes the digest. Sight only
    // the host reads and class only draws, so neither is hashed.
    for passes in crate::collision::shots_pass_by_triangle(world) {
        hasher.update(&[u8::from(passes)]);
    }

    hash_environment_volumes(&mut hasher, &world.environment_volumes);
    hash_push_forces(&mut hasher, world);
    crate::runtime_teleporters::hash_content(&mut hasher, world);
    blocking_volume_digest::hash_player_stopping_volumes(&mut hasher, &world.blocking_volumes);

    *hasher.finalize().as_bytes()
}

/// Every body resolves gravity, push and fluid against these records each
/// tick, so they are prediction inputs. Denylist recipe: each record is
/// destructured exhaustively, so a new field fails to compile until it is
/// hashed or named as a skip. Named skips: the header's `level_gravity`, which
/// the host sends (a client never predicts with its own), the host-only
/// `ai_wake_lead` and `corpse_budget`, and each volume's `surface_faces`,
/// which only draw. Fluid presentation lives in the mod manifest and never
/// reaches this function.
fn hash_environment_volumes(hasher: &mut blake3::Hasher, section: &EnvironmentVolumesSection) {
    let EnvironmentVolumesSection {
        level_gravity: _,
        ai_wake_lead: _,
        corpse_budget: _,
        volumes,
    } = section;
    hash_len(hasher, volumes.len());
    for volume in volumes {
        let EnvironmentVolumeRecord {
            source_entity,
            priority,
            gravity,
            push,
            fluid,
            brushes,
            surface_faces: _,
        } = volume;
        hash_u32(hasher, *source_entity);
        hasher.update(&priority.to_le_bytes());
        hasher.update(&[u8::from(gravity.is_some())]);
        hash_f32(hasher, gravity.unwrap_or(0.0));
        hasher.update(&[u8::from(push.is_some())]);
        hash_vec3(hasher, Vec3::from(push.unwrap_or([0.0; 3])));
        hash_str(hasher, fluid);
        hash_brushes(hasher, brushes);
    }
}

fn hash_brushes(hasher: &mut blake3::Hasher, brushes: &[EnvironmentBrush]) {
    hash_len(hasher, brushes.len());
    for brush in brushes {
        let EnvironmentBrush {
            aabb_min,
            aabb_max,
            planes,
        } = brush;
        hash_vec3(hasher, Vec3::from(*aabb_min));
        hash_vec3(hasher, Vec3::from(*aabb_max));
        hash_len(hasher, planes.len());
        for plane in planes {
            let EnvironmentPlane { normal, distance } = plane;
            hash_vec3(hasher, Vec3::from(*normal));
            hash_f32(hasher, *distance);
        }
    }
}

/// Push forces ride a sibling section the record destructure above cannot see,
/// so they are hashed here, explicitly. Only forces other than 1 enter, keyed
/// by record index: a map whose every force is 1 hashes the same with or
/// without a PushForces section, as before force existed.
fn hash_push_forces(hasher: &mut blake3::Hasher, world: &LevelWorld) {
    for index in 0..world.environment_volumes.volumes.len() {
        let force = world.push_force(index);
        if force != 1.0 {
            hash_len(hasher, index);
            hash_f32(hasher, force);
        }
    }
}

pub(crate) struct KinematicMoverRenderCollector {
    /// Camera-PVS-visible instances for the beauty pass.
    instances: Vec<KinematicMoverInstance>,
    /// Renderable movers sent to shadow-depth recording.
    shadow_instances: Vec<KinematicMoverInstance>,
    occluder_aabbs: Vec<MoverOccluderAabb>,
    /// World bounds sampled by camera-visible beauty draws only. Unlike
    /// `occluder_aabbs`, this excludes shadow-only movers and encloses the
    /// current-to-interpolated presentation sweep.
    sh_sample_regions: Vec<ShSampleRegion>,
    mover_bounds: HashMap<u32, postretro_render_data::cone_frustum::Aabb>,
    mover_bounds_source: Option<MoverListSource>,
    /// The main view's visible-cell bounds: what [`Self::visible_at`] culls
    /// against, so a ghost never reads the mirror's cells.
    visible_cell_bounds: Vec<(u32, Vec3, Vec3)>,
    /// The drawn set's cell bounds (main and mirror) when it differs from
    /// the main view's; beauty admission reads them. Reused across frames.
    drawn_cell_bounds: Vec<(u32, Vec3, Vec3)>,
    /// Every present mover's travel state, collected apart from the draw
    /// lists: culled and geometry-less movers included.
    travel: travel::MoverTravelCollector,
}

impl KinematicMoverRenderCollector {
    pub(crate) fn new() -> Self {
        Self {
            instances: Vec::new(),
            shadow_instances: Vec::new(),
            occluder_aabbs: Vec::new(),
            sh_sample_regions: Vec::new(),
            mover_bounds: HashMap::new(),
            mover_bounds_source: None,
            visible_cell_bounds: Vec::new(),
            drawn_cell_bounds: Vec::new(),
            travel: Default::default(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.instances.clear();
        self.shadow_instances.clear();
        self.occluder_aabbs.clear();
        self.sh_sample_regions.clear();
        self.mover_bounds.clear();
        self.mover_bounds_source = None;
        self.visible_cell_bounds.clear();
        self.drawn_cell_bounds.clear();
        self.travel.clear();
    }

    /// One frame's mover travel states: every present mover's ramped travel
    /// fraction from the final post-tick phase, read where the blocked
    /// portals rebuild from that phase. Allocates nothing once warm.
    pub(crate) fn collect_mover_travel(
        &mut self,
        registry: &EntityRegistry,
        world: Option<&LevelWorld>,
    ) {
        self.travel.collect(registry, world);
    }

    /// Collect this frame's mover travel states and hand them to `renderer`.
    /// Every presented frame calls it, world drawn or not (play, held,
    /// Loading and Frontend frames alike), so the renderer never keeps a
    /// stale state: with no level, it receives none.
    pub(crate) fn hand_over_mover_travel(
        &mut self,
        registry: &EntityRegistry,
        world: Option<&LevelWorld>,
        renderer: Option<&mut crate::render::Renderer>,
    ) {
        self.collect_mover_travel(registry, world);
        if let Some(renderer) = renderer {
            renderer.set_mover_travel(self.mover_travel());
        }
    }

    /// The states [`Self::collect_mover_travel`] last collected.
    pub(crate) fn mover_travel(&self) -> &[MoverTravel] {
        self.travel.states()
    }

    /// Test entry, with no planar mirror: [`Self::collect_with_mirror`] with
    /// `visible` as both sets.
    #[cfg(test)]
    pub(crate) fn collect(
        &mut self,
        registry: &EntityRegistry,
        world: &LevelWorld,
        visible: &VisibleCells,
        alpha: f32,
    ) {
        self.collect_with_mirror(registry, world, visible, visible, alpha);
    }

    /// One frame's movers. Beauty draws and SH sample regions admit against
    /// `drawn`, the frame's drawn set (`main` plus the planar mirror's
    /// cells), so a mover only the mirror sees still draws there. A mover
    /// gliding onto a correction also admits when its presented bounds are in
    /// `drawn`, so it draws where it is seen, not where it is simulated.
    /// [`Self::visible_at`] culls against `main` alone. Shadow casters ignore
    /// both.
    pub(crate) fn collect_with_mirror(
        &mut self,
        registry: &EntityRegistry,
        world: &LevelWorld,
        main: &VisibleCells,
        drawn: &VisibleCells,
        alpha: f32,
    ) {
        self.instances.clear();
        self.shadow_instances.clear();
        self.occluder_aabbs.clear();
        self.sh_sample_regions.clear();
        self.refresh_mover_bounds(world);
        rebuild_cell_bounds(world, main, &mut self.visible_cell_bounds);
        // The drawn set is `main` itself with no mirror view: share its bounds.
        let drawn_is_main = std::ptr::eq(main, drawn);
        if drawn_is_main {
            self.drawn_cell_bounds.clear();
        } else {
            rebuild_cell_bounds(world, drawn, &mut self.drawn_cell_bounds);
        }
        let drawn_cell_bounds = if drawn_is_main {
            &self.visible_cell_bounds
        } else {
            &self.drawn_cell_bounds
        };

        // Movers sit outside the remote presentation gate today, but read
        // through the presentation surface like every draw path so a hidden
        // one would draw, shadow and occlude nothing (`entity_model.md` §5).
        let surface = registry.presentation();
        for (id, value) in surface.iter_with_kind(ComponentKind::KinematicMover) {
            let ComponentValue::KinematicMover(mover) = value else {
                continue;
            };
            let Ok(current) = surface.transform(id) else {
                continue;
            };
            let Some(local_bounds) = self.mover_bounds.get(&mover.mover_id).copied() else {
                continue;
            };

            let current_model = transform_matrix(current);
            let current_world_aabb = local_bounds.transformed(&current_model);
            let interpolated = surface.interpolated_transform(id, alpha).unwrap_or(current);
            let transform = transform_matrix(interpolated);
            let world_aabb = local_bounds.transformed(&transform);
            let instance = KinematicMoverInstance {
                mover_id: mover.mover_id,
                transform,
            };
            // Shadow cones intentionally ignore camera PVS. A mover outside the
            // camera-visible cells can still shadow a visible receiver.
            self.shadow_instances.push(instance);
            self.occluder_aabbs.push(MoverOccluderAabb {
                mover_id: mover.mover_id,
                world_aabb,
            });

            let origin_cell = world.locate_cell(current.position) as u32;
            // A connected client gliding onto a correction draws the mover away
            // from its simulation pose, so a presented pose in view draws too.
            let presented_visible = || {
                registry.presentation_correction(id).is_some()
                    && mover_visible_against_cell_bounds(
                        drawn,
                        world.locate_cell(interpolated.position) as u32,
                        world_aabb.min,
                        world_aabb.max,
                        drawn_cell_bounds,
                    )
            };
            if mover_visible_against_cell_bounds(
                drawn,
                origin_cell,
                current_world_aabb.min,
                current_world_aabb.max,
                drawn_cell_bounds,
            ) || presented_visible()
                || docked_door_borders_visible_cell(drawn, mover, &world.portals)
            {
                self.instances.push(instance);
                self.sh_sample_regions.push(ShSampleRegion::new(
                    current_world_aabb.min.min(world_aabb.min),
                    current_world_aabb.max.max(world_aabb.max),
                ));
            }
        }
    }

    pub(crate) fn instances(&self) -> &[KinematicMoverInstance] {
        &self.instances
    }

    /// Interpolated transforms for renderable movers sent to shadow-depth recording.
    pub(crate) fn shadow_instances(&self) -> &[KinematicMoverInstance] {
        &self.shadow_instances
    }

    /// World bounds for renderable movers used by promotion and depth culling.
    pub(crate) fn occluder_aabbs(&self) -> &[MoverOccluderAabb] {
        &self.occluder_aabbs
    }

    pub(crate) fn sh_sample_regions(&self) -> &[ShSampleRegion] {
        &self.sh_sample_regions
    }

    /// World-space center of a mover's bounds under `pose`. Mover transforms are
    /// origin-relative, so the transform position alone is not where a door
    /// visibly is; this is the point its sounds come from (`audio.md` §4).
    pub(crate) fn world_bounds_center(
        &mut self,
        world: &LevelWorld,
        mover_id: u32,
        pose: Transform,
    ) -> Option<Vec3> {
        self.refresh_mover_bounds(world);
        let local = self.mover_bounds.get(&mover_id)?;
        Some(bounds_center_under((local.min + local.max) * 0.5, pose))
    }

    /// Whether mover `mover_id` drawn at `model` passes the main view's cull:
    /// its origin cell or its world bounds against this frame's main visible
    /// cells, never the planar mirror's. A ghost culls here at its mapped
    /// model, whatever the real mover's visibility. Reads the main view's
    /// cell bounds [`Self::collect_with_mirror`] rebuilt this frame, so it
    /// runs after the collect, with the same `visible` set as its `main`. A
    /// mover with no geometry draws nothing.
    pub(crate) fn visible_at(
        &self,
        world: &LevelWorld,
        visible: &VisibleCells,
        mover_id: u32,
        model: glam::Mat4,
    ) -> bool {
        let Some(local_bounds) = self.mover_bounds.get(&mover_id) else {
            return false;
        };
        let world_aabb = local_bounds.transformed(&model);
        let origin_cell = world.locate_cell(model.w_axis.truncate()) as u32;
        mover_visible_against_cell_bounds(
            visible,
            origin_cell,
            world_aabb.min,
            world_aabb.max,
            &self.visible_cell_bounds,
        )
    }

    fn refresh_mover_bounds(&mut self, world: &LevelWorld) {
        let source = MoverListSource::from_movers(&world.kinematic_geometry.movers);
        if self.mover_bounds_source == Some(source) {
            return;
        }

        self.mover_bounds.clear();
        self.mover_bounds
            .reserve(world.kinematic_geometry.movers.len());
        for mover in &world.kinematic_geometry.movers {
            if let Some(bounds) = mover_local_bounds(mover) {
                self.mover_bounds.insert(mover.mover_id, bounds);
            }
        }
        self.mover_bounds_source = Some(source);
    }
}

/// `visible`'s cell bounds into `out`, reused; empty for `DrawAll`, which
/// admits every mover without them.
fn rebuild_cell_bounds(
    world: &LevelWorld,
    visible: &VisibleCells,
    out: &mut Vec<(u32, Vec3, Vec3)>,
) {
    out.clear();
    let VisibleCells::Culled(cells) = visible else {
        return;
    };
    out.reserve(cells.len());
    out.extend(cells.iter().filter_map(|cell| {
        world
            .cell_bounds(*cell as usize)
            .map(|(min, max)| (*cell, min, max))
    }));
}

/// Which loaded mover list a per-level cache was built from. Teardown clears
/// each cache too; this key backs that up within a frame loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MoverListSource {
    ptr: usize,
    len: usize,
}

impl MoverListSource {
    fn from_movers(movers: &[LoadedKinematicMover]) -> Self {
        Self {
            ptr: movers.as_ptr() as usize,
            len: movers.len(),
        }
    }
}

#[cfg(test)]
fn spawn_from_geometry(
    registry: &mut EntityRegistry,
    geometry: &KinematicGeometry,
) -> Result<Vec<EntityId>, RuntimeMoverLoadError> {
    spawn_from_geometry_with_auto_close_default(registry, geometry, ENGINE_AUTO_CLOSE_MS)
}

#[cfg(any(test, feature = "capture"))]
fn spawn_from_geometry_with_auto_close_default(
    registry: &mut EntityRegistry,
    geometry: &KinematicGeometry,
    mod_auto_close_ms: f32,
) -> Result<Vec<EntityId>, RuntimeMoverLoadError> {
    let movers = SpawnStateMovers::resolve(geometry, mod_auto_close_ms)?;
    spawn_resolved_movers(registry, geometry, &movers, mod_auto_close_ms)
}

/// One entity per mover of `movers`, which `geometry` resolved to. Any failure
/// removes entities already created by this call before returning its error.
pub(crate) fn spawn_resolved_movers(
    registry: &mut EntityRegistry,
    geometry: &KinematicGeometry,
    movers: &SpawnStateMovers,
    mod_auto_close_ms: f32,
) -> Result<Vec<EntityId>, RuntimeMoverLoadError> {
    let mut spawned = Vec::with_capacity(geometry.movers.len());

    // An unknown crush type warns once per name per level load.
    let mut warned_crush_types = HashSet::new();
    let spawn_result = (|| {
        for (mover, component) in geometry.movers.iter().zip(movers.components()) {
            let Some(entity) = registry.try_spawn(spawn_transform(mover), &mover.tags) else {
                return Err(RuntimeMoverLoadError::new(format!(
                    "entity registry exhausted while spawning mover {} (`{}`)",
                    mover.mover_id, mover.name
                )));
            };
            // Track immediately: component installation can still fail, and the
            // batch must remain atomic for carried-light binding.
            spawned.push(entity);

            // The name is kept and resolved on each hit; this check only
            // warns. The level still loads, and the mover deals the default
            // type while the name stays unregistered.
            if let Some(name) = mover.crush_damage_type.as_deref()
                && registry.damage_type_index(Some(name)).is_none()
                && warned_crush_types.insert(name.to_string())
            {
                log::warn!(
                    "[Loader] kinematic mover {} (`{}`) names unknown crush_damage_type `{name}`; it crushes with the default damage type",
                    mover.mover_id,
                    mover.name
                );
            }
            if spawn_state::ignores_auto_close(mover, component, mod_auto_close_ms) {
                log::warn!(
                    "[Loader] kinematic mover {} (`{}`) ignores auto_close_ms because it has fewer than two waypoints",
                    mover.mover_id,
                    mover.name
                );
            }
            log::info!("{}", kinematic_mover_load_summary(mover, component));
            registry
                .set_component(entity, component.clone())
                .map_err(|err| RuntimeMoverLoadError::new(err.to_string()))?;
        }
        Ok(())
    })();

    if let Err(error) = spawn_result {
        for entity in spawned.drain(..).rev() {
            registry
                .despawn(entity)
                .expect("freshly spawned mover must remain live until batch commit");
        }
        return Err(error);
    }

    Ok(spawned)
}

/// Author-readable static and seeded-phase diagnostics emitted during level
/// install. Rates are converted back to the FGD's degrees-per-second units.
fn kinematic_mover_load_summary(
    loaded: &LoadedKinematicMover,
    component: &KinematicMoverComponent,
) -> String {
    let axis = component.spin_axis;
    format!(
        "[Loader] kinematic mover {} (`{}`): spin static(axis=[{:.3}, {:.3}, {:.3}], accel={:.2} deg/s², carry_yaw={}); phase(current_rate={:.2} deg/s, target_rate={:.2} deg/s)",
        loaded.mover_id,
        loaded.name,
        axis.x,
        axis.y,
        axis.z,
        component.spin_accel_rad_s2.to_degrees(),
        component.carry_yaw,
        component.spin_rate_rad_s.to_degrees(),
        component.spin_target_rate_rad_s.to_degrees(),
    )
}

/// `mover`'s collider, each face stopping shots and sight as `surfaces` says of
/// the texture it wears.
fn build_mover_collider(
    mover: &LoadedKinematicMover,
    surfaces: &SurfaceClassSection,
) -> Option<MoverCollider> {
    let vertices: Vec<Vec3> = mover
        .vertices
        .iter()
        .map(|vertex| Vec3::from(vertex.position))
        .collect();
    let triangles: Vec<[u32; 3]> = mover
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|chunk| [chunk[0], chunk[1], chunk[2]])
        .collect();
    match MoverCollider::from_local_triangles(mover.mover_id, &vertices, &triangles) {
        Ok(collider) => Some(collider.with_face_surfaces(&mover.face_meta, |texture| {
            surfaces.texture(texture as usize)
        })),
        Err(err) => {
            log::warn!(
                "[Loader] kinematic mover {} (`{}`): collision mesh rejected, mover has no collider: {err}",
                mover.mover_id,
                mover.name,
            );
            None
        }
    }
}

fn mover_local_bounds(
    mover: &LoadedKinematicMover,
) -> Option<postretro_render_data::cone_frustum::Aabb> {
    if mover.indices.is_empty() {
        return None;
    }
    let first = mover.vertices.first()?;
    let mut min = Vec3::from(first.position);
    let mut max = min;
    for vertex in &mover.vertices[1..] {
        let pos = Vec3::from(vertex.position);
        min = min.min(pos);
        max = max.max(pos);
    }
    if !min.is_finite() || !max.is_finite() || min.x > max.x || min.y > max.y || min.z > max.z {
        return None;
    }
    Some(postretro_render_data::cone_frustum::Aabb { min, max })
}

/// A loaded mover's local bounds center, in its origin-relative frame: where
/// it visibly is once posed, for sounds and ghost membership alike. `None` for
/// a mover with no geometry.
pub(crate) fn mover_local_bounds_center(mover: &LoadedKinematicMover) -> Option<Vec3> {
    mover_local_bounds(mover).map(|bounds| (bounds.min + bounds.max) * 0.5)
}

/// A local bounds center carried to world space by a mover pose.
pub(crate) fn bounds_center_under(local_center: Vec3, pose: Transform) -> Vec3 {
    transform_matrix(pose).transform_point3(local_center)
}

pub(crate) fn transform_matrix(transform: Transform) -> glam::Mat4 {
    glam::Mat4::from_scale_rotation_translation(
        transform.scale,
        transform.rotation,
        transform.position,
    )
}

fn mover_visible_against_cell_bounds(
    visible: &VisibleCells,
    origin_cell: u32,
    world_min: Vec3,
    world_max: Vec3,
    visible_cell_bounds: &[(u32, Vec3, Vec3)],
) -> bool {
    match visible {
        VisibleCells::DrawAll => true,
        VisibleCells::Culled(cells) => {
            if cells.contains(&origin_cell) {
                return true;
            }
            visible_cell_bounds
                .iter()
                .any(|(_, min, max)| aabb_intersects(world_min, world_max, *min, *max))
        }
    }
}

/// Whether `mover` is a docked-closed door sealing a portal with a cell in
/// `visible` (`rendering_pipeline.md` §7.3). The bounds test cannot admit it
/// reliably: a flush door touches the near cell's bounds on one plane, and
/// the two sides round to f32 by different routes (origin-relative vertices
/// plus origin, against absolute leaf bounds), so they can miss by an ulp.
/// This asks the same question that blocked the portals
/// (`rebuild_blocked_portals`), so the door that hides an interior draws.
fn docked_door_borders_visible_cell(
    visible: &VisibleCells,
    mover: &KinematicMoverComponent,
    portals: &[PortalData],
) -> bool {
    // `DrawAll` admits every mover before this runs.
    let VisibleCells::Culled(cells) = visible else {
        return false;
    };
    if mover.sealed_portal_ids.is_empty() || !crate::kinematic_mover::mover_is_docked_closed(mover)
    {
        return false;
    }
    mover
        .sealed_portal_ids
        .iter()
        .filter_map(|&portal_id| portals.get(portal_id as usize))
        .flat_map(|portal| [portal.front_cell, portal.back_cell])
        .any(|cell| u32::try_from(cell).is_ok_and(|cell| cells.contains(&cell)))
}

fn aabb_intersects(a_min: Vec3, a_max: Vec3, b_min: Vec3, b_max: Vec3) -> bool {
    a_min.x <= b_max.x
        && a_max.x >= b_min.x
        && a_min.y <= b_max.y
        && a_max.y >= b_min.y
        && a_min.z <= b_max.z
        && a_max.z >= b_min.z
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use glam::Quat;
    use postretro_entities::{BlockPolicy, KinematicMoverMode};
    use postretro_level_format::geometry::Vertex;
    use postretro_level_loader::{
        CellData, CellLocatorChild, LevelWorld, LoadedKinematicMover, LoadedKinematicWaypoint,
        LoadedMemberLight,
    };

    fn vertex(position: [f32; 3]) -> Vertex {
        Vertex::new(
            position,
            [0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            true,
            [0.0, 0.0],
            0,
        )
    }

    /// A loaded mover fixture (id 7): one triangle with local bounds
    /// `[0,0,0]..[1,1,0]`. Shared with the sound-anchor tests.
    pub(crate) fn mover(mode: u8) -> LoadedKinematicMover {
        LoadedKinematicMover {
            mover_id: 7,
            name: "lift".to_string(),
            tags: vec!["platform".to_string(), "arena".to_string()],
            origin: Vec3::new(1.0, 2.0, 3.0),
            path: "a".to_string(),
            speed_mps: 2.0,
            wait_ms: 125.0,
            move_mode: mode,
            start_on_spawn: true,
            vertices: vec![
                vertex([0.0, 0.0, 0.0]),
                vertex([1.0, 0.0, 0.0]),
                vertex([0.0, 1.0, 0.0]),
            ],
            indices: vec![0, 1, 2],
            face_meta: Vec::new(),
            spin_axis: Vec3::ZERO,
            spin_speed_deg_s: 0.0,
            spin_accel_deg_s2: 0.0,
            carry_yaw: false,
            block_policy: "displace".to_string(),
            crush_damage: 0.0,
            crush_interval_ms: 0.0,
            auto_close_ms: None,
            open_event: None,
            close_event: None,
            blocked_event: None,
            crush_event: None,
            open_sound: None,
            close_sound: None,
            blocked_sound: None,
            crush_sound: None,
            sealed_portal_ids: Vec::new(),
            carried_lights: Vec::new(),
            crush_damage_type: None,
            light_ramp: Default::default(),
        }
    }

    #[test]
    fn world_bounds_center_follows_the_mover_pose() {
        let world = single_cell_world(KinematicGeometry {
            movers: vec![mover(1)],
            waypoints: Vec::new(),
        });
        let mut collector = KinematicMoverRenderCollector::new();
        let pose = Transform {
            position: Vec3::new(10.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        let center = collector
            .world_bounds_center(&world, 7, pose)
            .expect("mover 7 has bounds");
        assert!(
            center.abs_diff_eq(Vec3::new(10.5, 0.5, 0.0), 1.0e-5),
            "origin-relative bounds center moves with the pose, got {center}",
        );
        assert!(collector.world_bounds_center(&world, 99, pose).is_none());
    }

    #[test]
    fn level_content_digest_changes_for_prediction_inputs() {
        let base = KinematicGeometry {
            movers: vec![mover(1)],
            waypoints: vec![
                LoadedKinematicWaypoint {
                    name: "a".to_string(),
                    next: "b".to_string(),
                    origin: Vec3::ZERO,
                },
                LoadedKinematicWaypoint {
                    name: "b".to_string(),
                    next: String::new(),
                    origin: Vec3::X,
                },
            ],
        };
        let world = single_cell_world(base.clone());
        let digest = level_content_digest(&base, &world);
        assert_eq!(digest, level_content_digest(&base, &world));

        let mut changed = base.clone();
        changed.movers[0].spin_axis = Vec3::Y;
        assert_ne!(digest, level_content_digest(&changed, &world));

        let mut changed = base.clone();
        changed.movers[0].spin_accel_deg_s2 = 90.0;
        assert_ne!(digest, level_content_digest(&changed, &world));

        let mut changed = base.clone();
        changed.movers[0].carry_yaw = true;
        assert_ne!(digest, level_content_digest(&changed, &world));

        let mut changed = base.clone();
        changed.waypoints[1].origin = Vec3::Z;
        assert_ne!(digest, level_content_digest(&changed, &world));

        let mut changed = base;
        changed.movers[0].vertices[0].position[0] = 0.5;
        assert_ne!(digest, level_content_digest(&changed, &world));
    }

    #[test]
    fn level_content_digest_excludes_carried_light_members() {
        let without_members = KinematicGeometry {
            movers: vec![mover(1)],
            waypoints: Vec::new(),
        };
        let world = single_cell_world(without_members.clone());
        let mut with_members = without_members.clone();
        with_members.movers[0].carried_lights = vec![LoadedMemberLight {
            alpha_light_index: 4,
            local_offset: Vec3::new(2.0, -1.0, 0.5),
        }];

        assert_eq!(
            level_content_digest(&without_members, &world),
            level_content_digest(&with_members, &world),
            "presentation-only carried-light members must stay outside the content digest"
        );
    }

    #[test]
    fn level_content_digest_excludes_mover_sound_keys() {
        let without_sounds = KinematicGeometry {
            movers: vec![mover(1)],
            waypoints: Vec::new(),
        };
        let world = single_cell_world(without_sounds.clone());
        let mut with_sounds = without_sounds.clone();
        let authored = &mut with_sounds.movers[0];
        authored.open_sound = Some("sfx/door_open".to_string());
        authored.close_sound = Some("sfx/door_close".to_string());
        authored.blocked_sound = Some("sfx/door_blocked".to_string());
        authored.crush_sound = Some("sfx/door_crush".to_string());

        assert_eq!(
            level_content_digest(&without_sounds, &world),
            level_content_digest(&with_sounds, &world),
            "presentation-only mover sound keys must stay outside the content digest"
        );
    }

    fn world_vertex(position: [f32; 3]) -> postretro_render_data::geometry::WorldVertex {
        postretro_render_data::geometry::WorldVertex {
            position,
            base_uv: [0.0, 0.0],
            normal_oct: [0, 0],
            tangent_packed: [0, 0],
            lightmap_uv: [0, 0],
            lightmap_block: 0,
            animated_block: 0,
        }
    }

    #[test]
    fn level_content_digest_covers_static_collision_but_not_entity_placements() {
        let geometry = KinematicGeometry::default();
        let mut base = single_cell_world(geometry.clone());
        base.vertices = vec![
            world_vertex([0.0, 0.0, 0.0]),
            world_vertex([1.0, 0.0, 0.0]),
            world_vertex([0.0, 1.0, 0.0]),
        ];
        base.indices = vec![0, 1, 2];
        let digest = level_content_digest(&geometry, &base);

        let mut changed_brushwork = single_cell_world(geometry.clone());
        changed_brushwork.vertices = base.vertices.clone();
        changed_brushwork.indices = base.indices.clone();
        changed_brushwork.vertices[2].position[1] = 2.0;
        assert_ne!(
            digest,
            level_content_digest(&geometry, &changed_brushwork),
            "mover-less levels with different collision brushwork must diverge"
        );

        let mut changed_entities = single_cell_world(geometry.clone());
        changed_entities.vertices = base.vertices.clone();
        changed_entities.indices = base.indices.clone();
        changed_entities
            .map_entities
            .push(postretro_level_format::map_entity::MapEntityRecord {
                classname: "ambient_light".to_string(),
                origin: [4.0, 5.0, 6.0],
                ..Default::default()
            });
        assert_eq!(
            digest,
            level_content_digest(&geometry, &changed_entities),
            "non-prediction entity placements are outside the level digest"
        );
    }

    /// Two one-triangle brushes, wearing textures 0 and 1 of a class table of
    /// `surfaces` in the order `worn` gives.
    fn see_through_world(
        worn: [u32; 2],
        surfaces: [postretro_level_format::surface_class::TextureSurface; 2],
    ) -> LevelWorld {
        let mut world = single_cell_world(KinematicGeometry::default());
        world.vertices = [0.0, 5.0]
            .into_iter()
            .flat_map(|x| {
                [
                    world_vertex([x, 0.0, 0.0]),
                    world_vertex([x + 1.0, 0.0, 0.0]),
                    world_vertex([x, 1.0, 0.0]),
                ]
            })
            .collect();
        world.indices = (0..6).collect();
        world.texture_names = vec!["first".to_string(), "second".to_string()];
        world.surface_classes.textures = surfaces.to_vec();
        world.bvh.leaves = worn
            .into_iter()
            .enumerate()
            .map(
                |(brush, texture)| postretro_render_data::geometry::BvhLeaf {
                    aabb_min: [0.0; 3],
                    material_bucket_id: texture,
                    aabb_max: [0.0; 3],
                    index_offset: brush as u32 * 3,
                    index_count: 3,
                    cell_id: 0,
                    chunk_range_start: 0,
                    chunk_range_count: 0,
                },
            )
            .collect();
        world
    }

    #[test]
    fn level_content_digest_follows_each_triangles_shot_rule_and_nothing_else_it_wears() {
        use postretro_level_format::surface_class::{SeeThroughRules, SurfaceRule, TextureSurface};

        let geometry = KinematicGeometry::default();
        let digest =
            |worn, surfaces| level_content_digest(&geometry, &see_through_world(worn, surfaces));
        let fence = TextureSurface::Cutout(SeeThroughRules::CUTOUT_DEFAULT);
        let glass = TextureSurface::Translucent(SeeThroughRules::TRANSLUCENT_DEFAULT);
        let base = digest([0, 1], [fence, TextureSurface::Opaque]);

        let stopping_fence = TextureSurface::Cutout(SeeThroughRules {
            shots: SurfaceRule::Stop,
            ..SeeThroughRules::CUTOUT_DEFAULT
        });
        assert_ne!(
            base,
            digest([0, 1], [stopping_fence, TextureSurface::Opaque]),
            "one texture's shot rule differs"
        );
        assert_ne!(
            base,
            digest([1, 0], [fence, TextureSurface::Opaque]),
            "one class table, but the other brush wears the cutout"
        );

        let blind_fence = TextureSurface::Cutout(SeeThroughRules {
            sight: SurfaceRule::Stop,
            ..SeeThroughRules::CUTOUT_DEFAULT
        });
        assert_eq!(
            base,
            digest([0, 1], [blind_fence, TextureSurface::Opaque]),
            "only sight differs"
        );
        let shot_through_glass = TextureSurface::Translucent(SeeThroughRules::CUTOUT_DEFAULT);
        assert_eq!(
            base,
            digest([0, 1], [shot_through_glass, TextureSurface::Opaque]),
            "only the class differs, both passing shots"
        );
        assert_eq!(
            digest([0, 1], [glass, TextureSurface::Opaque]),
            digest([0, 1], [TextureSurface::Opaque; 2]),
            "only the class differs, both stopping shots"
        );
    }

    #[test]
    fn level_content_digest_follows_each_mover_triangles_shot_rule_and_nothing_else_it_wears() {
        use postretro_level_format::kinematic_geometry::KinematicFaceMeta;
        use postretro_level_format::surface_class::{SeeThroughRules, SurfaceRule, TextureSurface};

        // Two one-triangle brushes on one mover, wearing `worn` of a class
        // table of `surfaces` that nothing static wears.
        let digest = |worn: [u32; 2], surfaces: [TextureSurface; 2]| {
            let mut gate = mover(0);
            gate.vertices
                .extend([[5.0, 0.0, 0.0], [6.0, 0.0, 0.0], [5.0, 1.0, 0.0]].map(vertex));
            gate.indices.extend([3, 4, 5]);
            gate.face_meta = [0, 1]
                .map(|brush| KinematicFaceMeta {
                    leaf_index: 0,
                    texture_index: worn[brush],
                    source_brush: brush as u32,
                })
                .to_vec();
            let geometry = KinematicGeometry {
                movers: vec![gate],
                waypoints: Vec::new(),
            };
            let mut world = single_cell_world(geometry.clone());
            world.surface_classes.textures = surfaces.to_vec();
            level_content_digest(&geometry, &world)
        };
        let fence = TextureSurface::Cutout(SeeThroughRules::CUTOUT_DEFAULT);
        let glass = TextureSurface::Translucent(SeeThroughRules::TRANSLUCENT_DEFAULT);
        let base = digest([0, 1], [fence, TextureSurface::Opaque]);

        let stopping_fence = TextureSurface::Cutout(SeeThroughRules {
            shots: SurfaceRule::Stop,
            ..SeeThroughRules::CUTOUT_DEFAULT
        });
        assert_ne!(
            base,
            digest([0, 1], [stopping_fence, TextureSurface::Opaque]),
            "one texture's shot rule differs"
        );
        assert_ne!(
            base,
            digest([1, 0], [fence, TextureSurface::Opaque]),
            "one class table, but the mover's other brush wears the cutout"
        );

        let blind_fence = TextureSurface::Cutout(SeeThroughRules {
            sight: SurfaceRule::Stop,
            ..SeeThroughRules::CUTOUT_DEFAULT
        });
        assert_eq!(
            base,
            digest([0, 1], [blind_fence, TextureSurface::Opaque]),
            "only sight differs"
        );
        assert_eq!(
            digest([0, 1], [glass, TextureSurface::Opaque]),
            digest([0, 1], [TextureSurface::Opaque; 2]),
            "only the class differs, both stopping shots"
        );
    }

    #[test]
    fn a_loaded_levels_collision_stops_each_line_by_the_surface_its_triangle_wears() {
        use postretro_level_format::surface_class::{SeeThroughRules, TextureSurface};
        use postretro_physics::collision::{CollisionWorld, StopRule, line_of_sight};

        let fence = TextureSurface::Cutout(SeeThroughRules::CUTOUT_DEFAULT);
        let glass = TextureSurface::Translucent(SeeThroughRules::TRANSLUCENT_DEFAULT);
        // Whether a line through each brush gets past it.
        let passes = |worn, surfaces, rule| {
            let collision = CollisionWorld::from_level(&see_through_world(worn, surfaces)).unwrap();
            [0.2, 5.2].map(|x| {
                let through = |z| Vec3::new(x, 0.2, z);
                line_of_sight(through(1.0), through(-1.0), &collision, rule)
            })
        };
        for (rule, fence_passes, glass_passes) in [
            (StopRule::Shots, true, false),
            (StopRule::Sight, true, true),
            (StopRule::EveryClass, false, false),
        ] {
            assert_eq!(
                passes([0, 1], [fence, glass], rule),
                [fence_passes, glass_passes]
            );
            assert_eq!(
                passes([1, 0], [fence, glass], rule),
                [glass_passes, fence_passes],
                "the brushes swap textures"
            );
        }
        assert_eq!(
            passes([0, 1], [TextureSurface::Opaque; 2], StopRule::Sight),
            [false; 2]
        );
    }

    // A13: two levels differing only in an `ai_attack_pool`'s
    // `budget_profile` produce the same level content digest. The pool is a
    // host-only budget, never a prediction input.
    #[test]
    fn level_content_digest_ignores_attack_pool_profile() {
        let geometry = KinematicGeometry::default();
        let with_profile = |profile: &str| {
            let mut world = single_cell_world(geometry.clone());
            world
                .map_entities
                .push(postretro_level_format::map_entity::MapEntityRecord {
                    classname: "ai_attack_pool".to_string(),
                    origin: [0.0, 0.0, 0.0],
                    key_values: vec![
                        ("budget_profile".to_string(), profile.to_string()),
                        ("member_tag".to_string(), "arena_guard".to_string()),
                    ],
                    tags: vec!["arena".to_string()],
                    ..Default::default()
                });
            world
        };
        assert_eq!(
            level_content_digest(&geometry, &with_profile("arena")),
            level_content_digest(&geometry, &with_profile("frenzy")),
        );
        assert_eq!(
            level_content_digest(&geometry, &with_profile("")),
            level_content_digest(&geometry, &with_profile("arena")),
        );
    }

    fn environment_volume(
        source_entity: u32,
        min: [f32; 3],
    ) -> postretro_level_format::environment_volumes::EnvironmentVolumeRecord {
        use postretro_level_format::environment_volumes::{
            EnvironmentBrush, EnvironmentPlane, EnvironmentSurfaceFace, EnvironmentSurfaceVertex,
            EnvironmentVolumeRecord,
        };
        let max = [min[0] + 2.0, min[1] + 2.0, min[2] + 2.0];
        let mut planes = Vec::new();
        for axis in 0..3 {
            let mut normal = [0.0; 3];
            normal[axis] = 1.0;
            planes.push(EnvironmentPlane {
                normal,
                distance: max[axis],
            });
            normal[axis] = -1.0;
            planes.push(EnvironmentPlane {
                normal,
                distance: -min[axis],
            });
        }
        let vertex = |position: [f32; 3], uv: [f32; 2]| EnvironmentSurfaceVertex { position, uv };
        EnvironmentVolumeRecord {
            source_entity,
            priority: 1,
            gravity: Some(-3.0),
            push: Some([0.0, 15.0, 0.0]),
            fluid: "water".to_string(),
            brushes: vec![EnvironmentBrush {
                aabb_min: min,
                aabb_max: max,
                planes,
            }],
            surface_faces: vec![EnvironmentSurfaceFace {
                texture_index: 0,
                vertices: vec![
                    vertex(min, [0.0, 0.0]),
                    vertex([max[0], min[1], min[2]], [1.0, 0.0]),
                    vertex([max[0], min[1], max[2]], [1.0, 1.0]),
                ],
            }],
        }
    }

    fn environment_world() -> LevelWorld {
        let mut world = single_cell_world(KinematicGeometry::default());
        world.environment_volumes.volumes = vec![
            environment_volume(3, [0.0, 0.0, 0.0]),
            environment_volume(5, [10.0, 0.0, 0.0]),
        ];
        world
    }

    #[test]
    fn level_content_digest_changes_with_environment_volume_shape_priority_gravity_push_and_fluid()
    {
        let geometry = KinematicGeometry::default();
        let base = environment_world();
        let digest = level_content_digest(&geometry, &base);
        assert_eq!(
            digest,
            level_content_digest(&geometry, &environment_world())
        );

        type Edit = fn(&mut postretro_level_format::environment_volumes::EnvironmentVolumeRecord);
        let edits: [(&str, Edit); 12] = [
            ("source entity", |v| v.source_entity = 4),
            ("priority", |v| v.priority = 2),
            ("gravity value", |v| v.gravity = Some(-4.0)),
            ("gravity presence", |v| v.gravity = None),
            ("push value", |v| v.push = Some([8.0, 0.0, 0.0])),
            ("push presence", |v| v.push = None),
            ("fluid name", |v| v.fluid = "sludge".to_string()),
            ("brush AABB min", |v| v.brushes[0].aabb_min[1] = -1.0),
            ("brush AABB max", |v| v.brushes[0].aabb_max[2] = 3.0),
            ("plane normal", |v| {
                v.brushes[0].planes[0].normal = [0.6, 0.8, 0.0]
            }),
            ("plane distance", |v| v.brushes[0].planes[2].distance = 2.5),
            ("brush count", |v| {
                let extra = v.brushes[0].clone();
                v.brushes.push(extra);
            }),
        ];
        for (field, edit) in edits {
            let mut changed = environment_world();
            edit(&mut changed.environment_volumes.volumes[1]);
            assert_ne!(
                digest,
                level_content_digest(&geometry, &changed),
                "changing a volume's {field} must change the level content digest"
            );
        }

        let mut removed = environment_world();
        removed.environment_volumes.volumes.pop();
        assert_ne!(digest, level_content_digest(&geometry, &removed));
    }

    #[test]
    fn level_content_digest_changes_with_push_force_and_ignores_an_all_one_section() {
        let geometry = KinematicGeometry::default();
        let base = environment_world();
        let digest = level_content_digest(&geometry, &base);

        let mut halved = environment_world();
        halved.environment_push_forces = vec![1.0, 0.5];
        let mut decorative = environment_world();
        decorative.environment_push_forces = vec![1.0, 0.0];
        assert_ne!(digest, level_content_digest(&geometry, &halved));
        assert_ne!(digest, level_content_digest(&geometry, &decorative));
        assert_ne!(
            level_content_digest(&geometry, &halved),
            level_content_digest(&geometry, &decorative),
            "two maps differing only in force hash differently"
        );

        let mut all_one = environment_world();
        all_one.environment_push_forces = vec![1.0, 1.0];
        assert_eq!(
            digest,
            level_content_digest(&geometry, &all_one),
            "an all-1 force section hashes as no section"
        );
    }

    #[test]
    fn level_content_digest_ignores_level_default_gravity() {
        let geometry = KinematicGeometry::default();
        let base = environment_world();
        let mut retuned = environment_world();
        retuned.environment_volumes.level_gravity = 4.0;
        assert_eq!(
            level_content_digest(&geometry, &base),
            level_content_digest(&geometry, &retuned),
            "the header's default gravity is sent in the tuning payload, never hashed"
        );
    }

    #[test]
    fn level_content_digest_changes_when_two_environment_volumes_swap_map_order() {
        let geometry = KinematicGeometry::default();
        let base = environment_world();
        let mut swapped = environment_world();
        swapped.environment_volumes.volumes.swap(0, 1);
        assert_ne!(
            level_content_digest(&geometry, &base),
            level_content_digest(&geometry, &swapped),
            "map order is the overlap rule's final tiebreak, so it is prediction input"
        );
    }

    #[test]
    fn level_content_digest_ignores_environment_surface_texture_and_uv() {
        let geometry = KinematicGeometry::default();
        let digest = level_content_digest(&geometry, &environment_world());

        let mut retextured = environment_world();
        retextured.environment_volumes.volumes[0].surface_faces[0].texture_index = 7;
        assert_eq!(digest, level_content_digest(&geometry, &retextured));

        let mut remapped = environment_world();
        remapped.environment_volumes.volumes[0].surface_faces[0].vertices[1].uv = [0.25, 4.0];
        assert_eq!(digest, level_content_digest(&geometry, &remapped));

        let mut faceless = environment_world();
        faceless.environment_volumes.volumes[0]
            .surface_faces
            .clear();
        assert_eq!(
            digest,
            level_content_digest(&geometry, &faceless),
            "surface faces only draw; they are a named skip"
        );
    }

    #[test]
    fn load_summary_separates_static_spin_fields_from_seeded_phase_in_author_units() {
        let mut loaded = mover(1);
        loaded.name = "carousel".to_string();
        loaded.spin_axis = Vec3::new(0.0, 0.0, 3.0);
        loaded.spin_speed_deg_s = -90.0;
        loaded.spin_accel_deg_s2 = 45.0;
        loaded.carry_yaw = true;
        let component = KinematicMoverComponent::new(
            loaded.mover_id,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![loaded.origin],
                waypoint_names: vec!["carousel".to_string()],
                speed_mps: loaded.speed_mps,
                wait_ms: loaded.wait_ms,
                mode: KinematicMoverMode::PingPong,
                started: loaded.start_on_spawn,
                spin_axis: loaded.spin_axis,
                initial_spin_rate_rad_s: loaded.spin_speed_deg_s.to_radians(),
                spin_accel_rad_s2: loaded.spin_accel_deg_s2.to_radians(),
                carry_yaw: loaded.carry_yaw,
            },
        );

        let summary = kinematic_mover_load_summary(&loaded, &component);

        assert!(summary.contains("spin static(axis=[0.000, 0.000, 1.000]"));
        assert!(summary.contains("accel=45.00 deg/s²"));
        assert!(summary.contains("carry_yaw=true"));
        assert!(summary.contains("phase(current_rate=-90.00 deg/s, target_rate=-90.00 deg/s)"));
    }

    fn geometry(mode: u8) -> KinematicGeometry {
        KinematicGeometry {
            movers: vec![mover(mode)],
            waypoints: vec![
                LoadedKinematicWaypoint {
                    name: "a".to_string(),
                    next: "b".to_string(),
                    origin: Vec3::new(1.0, 2.0, 3.0),
                },
                LoadedKinematicWaypoint {
                    name: "b".to_string(),
                    next: String::new(),
                    origin: Vec3::new(3.0, 2.0, 3.0),
                },
            ],
        }
    }

    pub(crate) fn single_cell_world(kinematic_geometry: KinematicGeometry) -> LevelWorld {
        let mut world = LevelWorld::new_visibility_only(
            vec![CellData {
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
            Vec::new(),
            CellLocatorChild::Cell(0),
            Vec::new(),
            Vec::new(),
            false,
        )
        .expect("single-cell mover fixture must be visibility-valid");
        world.kinematic_geometry = kinematic_geometry;
        world
    }

    fn two_cell_world(kinematic_geometry: KinematicGeometry) -> LevelWorld {
        let mut world = LevelWorld::new_visibility_only(
            vec![
                CellData {
                    bounds_min: Vec3::splat(-10.0),
                    bounds_max: Vec3::splat(5.0),
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
                CellData {
                    bounds_min: Vec3::splat(10.0),
                    bounds_max: Vec3::splat(20.0),
                    face_start: 0,
                    face_count: 0,
                    portal_ref_start: 0,
                    portal_ref_count: 0,
                    is_solid: false,
                    is_exterior: false,
                    is_drawable: false,
                },
            ],
            Vec::new(),
            CellLocatorChild::Cell(0),
            Vec::new(),
            Vec::new(),
            false,
        )
        .expect("two-cell mover fixture must be visibility-valid");
        world.kinematic_geometry = kinematic_geometry;
        world
    }

    #[test]
    fn spawn_loaded_movers_creates_transform_component_tags_and_resolved_waypoints() {
        let mut registry = EntityRegistry::new();
        let spawned = spawn_from_geometry(&mut registry, &geometry(1)).unwrap();

        assert_eq!(spawned.len(), 1);
        let id = spawned[0];
        let transform = registry.get_component::<Transform>(id).unwrap();
        assert_eq!(transform.position, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(
            registry.get_tags(id).unwrap(),
            &["platform".to_string(), "arena".to_string()]
        );

        let mover = registry
            .get_component::<KinematicMoverComponent>(id)
            .unwrap();
        assert_eq!(mover.mover_id, 7);
        assert_eq!(mover.mode, KinematicMoverMode::PingPong);
        assert_eq!(
            mover.waypoints,
            vec![Vec3::new(1.0, 2.0, 3.0), Vec3::new(3.0, 2.0, 3.0)]
        );
        assert_eq!(mover.waypoint_names, ["a", "b"]);
        assert_eq!(mover.speed_mps, 2.0);
        assert_eq!(mover.wait_ms, 125.0);
        assert_eq!(mover.spin_axis, Vec3::ZERO);
        assert_eq!(mover.spin_rate_rad_s, 0.0);
        assert_eq!(mover.spin_target_rate_rad_s, 0.0);
        assert_eq!(mover.spin_accel_rad_s2, 0.0);
        assert!(!mover.carry_yaw);
        assert!(mover.started);
        assert!(matches!(
            registry.has_component_kind(id, ComponentKind::KinematicMover),
            Ok(true)
        ));
    }

    // Regression: a later mover load error left earlier movers active while startup
    // discarded their IDs, preventing carried lights from binding to them.
    #[test]
    fn spawn_loaded_movers_rolls_back_batch_when_later_mover_is_invalid() {
        let mut geometry = geometry(1);
        let mut invalid = mover(1);
        invalid.mover_id = 8;
        invalid.name = "broken-door".to_string();
        invalid.block_policy = "unsupported".to_string();
        geometry.movers.push(invalid);

        let mut registry = EntityRegistry::new();
        let error = spawn_from_geometry(&mut registry, &geometry)
            .expect_err("the unsupported block policy must reject the mover batch");

        assert!(error.to_string().contains("unsupported block_policy"));
        assert_eq!(
            registry.iter_with_kind(ComponentKind::Transform).count(),
            0,
            "the failed batch must leave no spawned mover entities behind"
        );
        assert_eq!(
            registry
                .iter_with_kind(ComponentKind::KinematicMover)
                .count(),
            0,
            "the failed batch must leave no mover components behind"
        );
    }

    #[test]
    fn spawn_loaded_movers_copies_mover_sound_keys_into_the_component() {
        let mut geometry = geometry(1);
        let authored = &mut geometry.movers[0];
        authored.open_sound = Some("sfx/door_open".to_string());
        authored.blocked_sound = Some("sfx/door_blocked".to_string());
        authored.crush_sound = Some("sfx/door_crush".to_string());

        let mut registry = EntityRegistry::new();
        let id = spawn_from_geometry(&mut registry, &geometry).unwrap()[0];
        let mover = registry
            .get_component::<KinematicMoverComponent>(id)
            .expect("mover component must be seeded");

        assert_eq!(mover.open_sound.as_deref(), Some("sfx/door_open"));
        assert_eq!(mover.close_sound, None);
        assert_eq!(mover.blocked_sound.as_deref(), Some("sfx/door_blocked"));
        assert_eq!(mover.crush_sound.as_deref(), Some("sfx/door_crush"));
    }

    #[test]
    fn unknown_crush_damage_type_warns_once_and_crushes_as_default() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let mut geometry = geometry(1);
        let mut second = geometry.movers[0].clone();
        second.mover_id += 1;
        second.name = format!("{}_second", second.name);
        geometry.movers.push(second);
        geometry.movers[0].crush_damage_type = Some("missing".to_string());
        geometry.movers[1].crush_damage_type = Some("missing".to_string());
        let mut registry = EntityRegistry::new();
        registry.set_defense_vocabulary(std::sync::Arc::new(
            postretro_foundation::defense::DefenseVocabulary {
                layers: Vec::new(),
                damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                    name: "ballistic".to_string(),
                    matrix: Default::default(),
                }],
                default_damage_type: Some(0),
                statuses: Vec::new(),
            },
        ));
        let ids = spawn_from_geometry(&mut registry, &geometry).unwrap();
        for id in ids {
            let mover = registry
                .get_component::<KinematicMoverComponent>(id)
                .unwrap();
            assert_eq!(mover.crush_damage_type.as_deref(), Some("missing"));
            assert_eq!(
                registry.damage_type_index(mover.crush_damage_type.as_deref()),
                None,
                "an unknown name counts as absent, so the crush deals the default type"
            );
        }
        capture.assert_logged_once(log::Level::Warn, "unknown crush_damage_type `missing`");

        // A registered name is kept as authored and resolves on each hit.
        let mut known = geometry.clone();
        known.movers[0].crush_damage_type = Some("ballistic".to_string());
        known.movers[1].crush_damage_type = None;
        let mut registry_b = EntityRegistry::new();
        registry_b.set_defense_vocabulary(std::sync::Arc::clone(registry.defense_vocabulary()));
        let id = spawn_from_geometry(&mut registry_b, &known).unwrap()[0];
        let crush_type = registry_b
            .get_component::<KinematicMoverComponent>(id)
            .unwrap()
            .crush_damage_type
            .clone();
        assert_eq!(crush_type.as_deref(), Some("ballistic"));
        assert_eq!(registry_b.damage_type_index(crush_type.as_deref()), Some(0));
    }

    #[test]
    fn spawn_loaded_movers_seeds_host_only_blocking_authoring() {
        let mut geometry = geometry(1);
        let authored = &mut geometry.movers[0];
        authored.block_policy = "crush".to_string();
        authored.crush_damage = 20.0;
        authored.crush_interval_ms = 125.0;
        authored.auto_close_ms = Some(750.0);
        authored.open_event = Some("door_open".to_string());
        authored.close_event = Some("door_close".to_string());
        authored.blocked_event = Some("door_blocked".to_string());
        authored.crush_event = Some("door_crush".to_string());
        authored.sealed_portal_ids = vec![1, 3];

        let mut registry = EntityRegistry::new();
        let id = spawn_from_geometry(&mut registry, &geometry).unwrap()[0];
        let mover = registry
            .get_component::<KinematicMoverComponent>(id)
            .expect("mover component must be seeded");

        assert_eq!(mover.block_policy, BlockPolicy::Crush);
        assert!((mover.crush_damage - 20.0).abs() < f32::EPSILON);
        assert!((mover.crush_interval_ms - 125.0).abs() < f32::EPSILON);
        assert!((mover.auto_close_ms - 750.0).abs() < f32::EPSILON);
        assert_eq!(mover.open_event.as_deref(), Some("door_open"));
        assert_eq!(mover.close_event.as_deref(), Some("door_close"));
        assert_eq!(mover.blocked_event.as_deref(), Some("door_blocked"));
        assert_eq!(mover.crush_event.as_deref(), Some("door_crush"));
        assert_eq!(mover.sealed_portal_ids, vec![1, 3]);
    }

    #[test]
    fn auto_close_seed_distinguishes_inherit_explicit_zero_and_positive_override() {
        let mut geometry = geometry(1);
        let mut registry = EntityRegistry::new();
        let id = spawn_from_geometry_with_auto_close_default(&mut registry, &geometry, 300.0)
            .expect("mod default should seed a valid mover")[0];
        assert_eq!(
            registry
                .get_component::<KinematicMoverComponent>(id)
                .expect("mover component attached")
                .auto_close_ms,
            300.0
        );

        geometry.movers[0].auto_close_ms = Some(0.0);
        let mut registry = EntityRegistry::new();
        let id = spawn_from_geometry_with_auto_close_default(&mut registry, &geometry, 300.0)
            .expect("explicit disable should seed a valid mover")[0];
        assert_eq!(
            registry
                .get_component::<KinematicMoverComponent>(id)
                .expect("mover component attached")
                .auto_close_ms,
            0.0
        );

        geometry.movers[0].auto_close_ms = Some(125.0);
        let mut registry = EntityRegistry::new();
        let id = spawn_from_geometry_with_auto_close_default(&mut registry, &geometry, 300.0)
            .expect("authored override should seed a valid mover")[0];
        assert_eq!(
            registry
                .get_component::<KinematicMoverComponent>(id)
                .expect("mover component attached")
                .auto_close_ms,
            125.0
        );
    }

    #[test]
    fn invalid_waypoint_chain_is_rejected_consistently() {
        let mut bad = geometry(0);
        bad.waypoints[0].next = "missing".to_string();
        assert!(spawn_from_geometry(&mut EntityRegistry::new(), &bad).is_err());

        let mut cycle = geometry(0);
        cycle.waypoints[1].next = "a".to_string();
        assert!(spawn_from_geometry(&mut EntityRegistry::new(), &cycle).is_err());

        let mut short = geometry(0);
        short.waypoints.truncate(1);
        short.waypoints[0].next.clear();
        let err = spawn_from_geometry(&mut EntityRegistry::new(), &short).unwrap_err();
        assert!(err.to_string().contains("at least 2 required"));
    }

    #[test]
    fn pure_rotator_spawns_with_one_waypoint_and_ticks_without_completing() {
        let mut pure_rotator = geometry(0);
        pure_rotator.waypoints.truncate(1);
        pure_rotator.waypoints[0].next.clear();
        pure_rotator.movers[0].spin_axis = Vec3::new(0.0, 3.0, 4.0);
        pure_rotator.movers[0].spin_speed_deg_s = 90.0;
        pure_rotator.movers[0].spin_accel_deg_s2 = 180.0;
        pure_rotator.movers[0].carry_yaw = true;

        let mut registry = EntityRegistry::new();
        let id = spawn_from_geometry(&mut registry, &pure_rotator).unwrap()[0];
        let mover = registry
            .get_component::<KinematicMoverComponent>(id)
            .expect("pure rotator must receive a mover component");
        assert_eq!(mover.waypoints, vec![Vec3::new(1.0, 2.0, 3.0)]);
        assert_eq!(mover.waypoint_names, ["a"]);
        assert!((mover.spin_axis - Vec3::new(0.0, 0.6, 0.8)).length() <= 1.0e-6);
        assert!((mover.spin_rate_rad_s - std::f32::consts::FRAC_PI_2).abs() <= 1.0e-6);
        assert!((mover.spin_target_rate_rad_s - std::f32::consts::FRAC_PI_2).abs() <= 1.0e-6);
        assert!((mover.spin_accel_rad_s2 - std::f32::consts::PI).abs() <= 1.0e-6);
        assert!(mover.carry_yaw);
        assert!(mover.spin_angle_rad.abs() <= 1.0e-6);

        let mut table = crate::kinematic_mover::MoverTickStateTable::default();
        crate::kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut table, 0.5);

        let mover = registry
            .get_component::<KinematicMoverComponent>(id)
            .expect("pure rotator component must remain installed");
        assert!(!mover.completed);
        let transform = registry
            .get_component::<Transform>(id)
            .expect("pure rotator transform must remain installed");
        assert!((transform.position - Vec3::new(1.0, 2.0, 3.0)).length() <= 1.0e-6);
        let expected_rotation =
            Quat::from_axis_angle(Vec3::new(0.0, 0.6, 0.8), std::f32::consts::FRAC_PI_4);
        assert!((transform.rotation.dot(expected_rotation).abs() - 1.0).abs() <= 1.0e-6);
    }

    #[test]
    fn spawning_nonzero_spin_with_zero_axis_fails_clearly() {
        let mut invalid = geometry(0);
        invalid.movers[0].spin_speed_deg_s = 90.0;

        let err = spawn_from_geometry(&mut EntityRegistry::new(), &invalid).unwrap_err();

        assert!(
            err.to_string()
                .contains("nonzero spin_speed_deg_s but a zero spin_axis")
        );
    }

    // Regression: bypassing loader validation could still authorize a motionless pure rotator.
    #[test]
    fn spawning_nonzero_spin_that_underflows_in_radians_fails_clearly() {
        let mut invalid = geometry(0);
        invalid.movers[0].spin_axis = Vec3::Y;
        invalid.movers[0].spin_speed_deg_s = f32::from_bits(1);

        let err = spawn_from_geometry(&mut EntityRegistry::new(), &invalid).unwrap_err();

        assert!(err.to_string().contains("conversion to radians/sec"));
    }

    // Regression: bypassing loader validation could turn a positive ramp into snap behavior.
    #[test]
    fn spawning_positive_spin_accel_that_underflows_in_radians_fails_clearly() {
        let mut invalid = geometry(0);
        invalid.movers[0].spin_accel_deg_s2 = f32::from_bits(1);

        let err = spawn_from_geometry(&mut EntityRegistry::new(), &invalid).unwrap_err();

        assert!(err.to_string().contains("conversion to radians/sec²"));
    }

    #[test]
    fn zero_initial_spin_preserves_authored_axis_for_later_spin_up() {
        let mut delayed_spin = geometry(0);
        delayed_spin.movers[0].spin_axis = Vec3::new(0.0, 2.0, 0.0);
        delayed_spin.movers[0].spin_accel_deg_s2 = 180.0;

        let mut registry = EntityRegistry::new();
        let id = spawn_from_geometry(&mut registry, &delayed_spin).unwrap()[0];
        let mover = registry
            .get_component::<KinematicMoverComponent>(id)
            .expect("delayed spin mover must receive a mover component");

        assert!((mover.spin_axis - Vec3::Y).length() <= 1.0e-6);
        assert!(mover.spin_rate_rad_s.abs() <= 1.0e-6);
        assert!(mover.spin_target_rate_rad_s.abs() <= 1.0e-6);
        assert!((mover.spin_accel_rad_s2 - std::f32::consts::PI).abs() <= 1.0e-6);
    }

    #[test]
    fn loaded_mover_collision_geometry_builds_through_mover_collider() {
        let geometry = geometry(0);
        let colliders: Vec<_> = geometry
            .movers
            .iter()
            .filter_map(|mover| build_mover_collider(mover, &SurfaceClassSection::default()))
            .collect();

        assert_eq!(colliders.len(), 1);
        assert_eq!(colliders[0].mover_id(), 7);
    }

    #[test]
    fn a_loaded_mover_stops_shots_and_sight_as_the_class_table_says_of_each_face() {
        use crate::collision::moving::CombinedCollisionWorld;
        use crate::collision::shot_queries::{cast_sphere_exact_combined, line_of_sight_combined};
        use crate::collision::{CollisionWorld, MovingBody, StopRule};
        use postretro_level_format::kinematic_geometry::KinematicFaceMeta;
        use postretro_level_format::surface_class::{SurfaceClass, TextureSurface};

        // A fence, a glass pane and a steel plate side by side along x, each
        // its own brush and two triangles.
        let mut panel = mover(0);
        panel.origin = Vec3::ZERO;
        panel.vertices.clear();
        panel.indices.clear();
        for plate in 0..3u32 {
            let (x0, x1) = (plate as f32, plate as f32 + 1.0);
            let corners = [
                [x0, 0.0, 0.0],
                [x1, 0.0, 0.0],
                [x1, 1.0, 0.0],
                [x0, 1.0, 0.0],
            ];
            panel.vertices.extend(corners.map(vertex));
            let base = plate * 4;
            panel
                .indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            panel.face_meta.push(KinematicFaceMeta {
                leaf_index: 0,
                texture_index: plate,
                source_brush: plate,
            });
        }
        let mut world = single_cell_world(KinematicGeometry {
            movers: vec![panel],
            waypoints: Vec::new(),
        });
        world.surface_classes.textures = [
            SurfaceClass::Cutout,
            SurfaceClass::Translucent,
            SurfaceClass::Opaque,
        ]
        .map(TextureSurface::with_default_rules)
        .to_vec();

        let colliders = build_loaded_mover_colliders(&world);
        let brush_stops = [0, 2, 4].map(|triangle| colliders[0].brush_stops_shots(triangle));
        assert_eq!(brush_stops, [false, true, true]);

        let static_world = CollisionWorld::new();
        // Where it spawns, and part-way through its travel.
        for travelled in [0.0, 0.3] {
            let poses = PosesAt(Vec3::new(0.0, travelled, 0.0));
            let gated =
                CombinedCollisionWorld::new(&static_world, &colliders, &poses, MovingBody::Nobody);
            let passes = [0.5, 1.5, 2.5].map(|x| {
                let eye = Vec3::new(x, 0.5, -2.0);
                let shot = |radius| {
                    cast_sphere_exact_combined(&gated, eye, radius, Vec3::Z, 4.0, StopRule::Shots)
                        .is_none()
                };
                let sight =
                    line_of_sight_combined(eye, eye + Vec3::Z * 4.0, &gated, StopRule::Sight);
                (shot(0.0), shot(0.1), sight)
            });
            assert_eq!(
                passes,
                [
                    (true, true, true),
                    (false, false, true),
                    (false, false, false)
                ],
                "travelled {travelled}"
            );
        }
    }

    /// Every mover standing at one place.
    struct PosesAt(Vec3);

    impl crate::collision::moving::MoverPoseSource for PosesAt {
        fn pose(&self, _mover_id: u32) -> Option<crate::collision::moving::MoverPose> {
            Some(crate::collision::moving::MoverPose {
                transform: Transform {
                    position: self.0,
                    ..Transform::default()
                },
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::ZERO,
                tick_rotation_delta: Quat::IDENTITY,
                carry_yaw: false,
                tick_dt: 1.0 / 60.0,
            })
        }
    }

    #[test]
    fn render_collector_clear_invalidates_level_cache_state() {
        let mut collector = KinematicMoverRenderCollector::new();
        collector.instances.push(KinematicMoverInstance {
            mover_id: 7,
            transform: glam::Mat4::IDENTITY,
        });
        collector.shadow_instances.push(KinematicMoverInstance {
            mover_id: 7,
            transform: glam::Mat4::IDENTITY,
        });
        collector.occluder_aabbs.push(MoverOccluderAabb {
            mover_id: 7,
            world_aabb: postretro_render_data::cone_frustum::Aabb {
                min: Vec3::ZERO,
                max: Vec3::ONE,
            },
        });
        collector.mover_bounds.insert(
            7,
            postretro_render_data::cone_frustum::Aabb {
                min: Vec3::ZERO,
                max: Vec3::ONE,
            },
        );
        collector.mover_bounds_source = Some(MoverListSource { ptr: 1, len: 1 });
        collector
            .visible_cell_bounds
            .push((2, Vec3::ZERO, Vec3::ONE));
        collector.drawn_cell_bounds.push((3, Vec3::ZERO, Vec3::ONE));

        collector.clear();

        assert!(collector.instances.is_empty());
        assert!(collector.shadow_instances.is_empty());
        assert!(collector.occluder_aabbs.is_empty());
        assert!(collector.sh_sample_regions.is_empty());
        assert!(collector.mover_bounds.is_empty());
        assert_eq!(collector.mover_bounds_source, None);
        assert!(collector.visible_cell_bounds.is_empty());
        assert!(collector.drawn_cell_bounds.is_empty());
    }

    #[test]
    fn render_collector_exposes_interpolated_active_mover_occluder_aabb() {
        let mut registry = EntityRegistry::new();
        let geometry = geometry(0);
        let mover_id = spawn_from_geometry(&mut registry, &geometry).unwrap()[0];
        let world = single_cell_world(geometry);

        registry.snapshot_transforms();
        registry
            .set_component(
                mover_id,
                Transform {
                    position: Vec3::new(5.0, 2.0, 3.0),
                    ..Transform::default()
                },
            )
            .unwrap();

        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &VisibleCells::DrawAll, 0.5);

        assert_eq!(collector.instances().len(), 1);
        assert_eq!(collector.shadow_instances().len(), 1);
        assert_eq!(collector.occluder_aabbs().len(), 1);
        assert_eq!(collector.sh_sample_regions().len(), 1);
        let aabb = collector.occluder_aabbs()[0];
        assert_eq!(aabb.mover_id, 7);
        const EPSILON: f32 = 1.0e-5;
        assert!(
            (aabb.world_aabb.min - Vec3::new(3.0, 2.0, 3.0))
                .abs()
                .max_element()
                <= EPSILON,
            "interpolated mover AABB min must match the interpolated transform",
        );
        assert!(
            (aabb.world_aabb.max - Vec3::new(4.0, 3.0, 3.0))
                .abs()
                .max_element()
                <= EPSILON,
            "interpolated mover AABB max must match the interpolated transform",
        );
        let sampled = collector.sh_sample_regions()[0];
        assert_eq!(sampled.min, Vec3::new(3.0, 2.0, 3.0));
        assert_eq!(sampled.max, Vec3::new(6.0, 3.0, 3.0));
    }

    #[test]
    fn render_collector_retains_offscreen_caster_while_culling_beauty_draw() {
        // Regression: camera-PVS culling used to drop this mover from the
        // shadow path, even when its light cone could reach a visible receiver.
        let mut registry = EntityRegistry::new();
        let geometry = geometry(0);
        spawn_from_geometry(&mut registry, &geometry).unwrap();
        let world = two_cell_world(geometry);

        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &VisibleCells::Culled(vec![1]), 0.0);

        assert!(collector.instances().is_empty());
        assert_eq!(collector.shadow_instances().len(), 1);
        assert_eq!(collector.occluder_aabbs().len(), 1);
        assert_eq!(collector.shadow_instances()[0].mover_id, 7);
        assert_eq!(collector.occluder_aabbs()[0].mover_id, 7);
    }

    #[test]
    fn render_collector_replaces_shadow_casters_when_movers_are_absent() {
        let mut registry = EntityRegistry::new();
        let valid_geometry = geometry(0);
        spawn_from_geometry(&mut registry, &valid_geometry).unwrap();
        let world = single_cell_world(valid_geometry);
        let mut collector = KinematicMoverRenderCollector::new();

        collector.collect(&registry, &world, &VisibleCells::DrawAll, 0.0);
        collector.collect(&EntityRegistry::new(), &world, &VisibleCells::DrawAll, 0.0);

        assert!(collector.instances().is_empty());
        assert!(collector.shadow_instances().is_empty());
        assert!(collector.occluder_aabbs().is_empty());
    }

    #[test]
    fn render_collector_excludes_geometry_less_movers_from_shadow_and_promotion_sets() {
        // Regression: an empty mover fell back to a zero AABB and could consume
        // a promoted static-light slot despite having no installed geometry.
        let mut registry = EntityRegistry::new();
        let valid_geometry = geometry(0);
        spawn_from_geometry(&mut registry, &valid_geometry).unwrap();
        let world = single_cell_world(valid_geometry);
        let mut collector = KinematicMoverRenderCollector::new();

        collector.collect(&registry, &world, &VisibleCells::DrawAll, 0.0);
        assert_eq!(collector.shadow_instances().len(), 1);
        assert_eq!(collector.occluder_aabbs().len(), 1);

        let mut geometry_without_draws = geometry(0);
        geometry_without_draws.movers[0].vertices.clear();
        let world_without_draws = single_cell_world(geometry_without_draws);
        collector.collect(&registry, &world_without_draws, &VisibleCells::DrawAll, 0.0);

        assert!(collector.instances().is_empty());
        assert!(collector.shadow_instances().is_empty());
        assert!(collector.occluder_aabbs().is_empty());
    }

    // On a frame a mover glides onto a correction, every reader of its pose
    // draws the one presented pose:
    // beauty, shadow, occluder and SH region, ghost, sound anchor, the rider
    // foot-probe source, and the local eye and pawn mesh riding it. (Attached
    // lights and the remote rider rebase read the same accessor:
    // `light_bridge::follow_transform_position`, `rider_rebase::presented_mover`.)
    #[test]
    fn every_reader_draws_a_gliding_mover_at_its_one_presented_pose() {
        use crate::frame_timing::{EyeBody, EyeMover, InterpolableState, present_eye};
        let mut registry = EntityRegistry::new();
        let geometry = geometry(0);
        let mover = spawn_from_geometry(&mut registry, &geometry).unwrap()[0];
        let world = single_cell_world(geometry);
        let start = *registry.get_component::<Transform>(mover).unwrap();
        registry.snapshot_transforms();
        let moved = Transform {
            position: start.position + Vec3::new(0.2, 0.0, 0.0),
            rotation: Quat::from_rotation_y(0.05),
            ..start
        };
        registry.set_component(mover, moved).unwrap();
        let corrected = Transform {
            position: moved.position + Vec3::new(0.3, 0.1, 0.0),
            rotation: Quat::from_rotation_y(0.2),
            ..moved
        };
        registry.correct_transform(mover, corrected, true).unwrap();
        let alpha = 0.4;
        let presented = registry.interpolated_transform(mover, alpha).unwrap();
        assert!(registry.presentation_correction(mover).is_some());
        let matrix = transform_matrix(presented);

        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &VisibleCells::DrawAll, alpha);
        assert_eq!(collector.instances()[0].transform, matrix, "beauty");
        assert_eq!(collector.shadow_instances()[0].transform, matrix, "shadow");
        let bounds = collector.mover_bounds.get(&7).copied().unwrap();
        let drawn_aabb = bounds.transformed(&matrix);
        assert_eq!(
            collector.occluder_aabbs()[0].world_aabb,
            drawn_aabb,
            "occluder"
        );
        let region = collector.sh_sample_regions()[0];
        assert!(region.min.cmple(drawn_aabb.min).all() && region.max.cmpge(drawn_aabb.max).all());

        let ghost = crate::scripting_systems::billboard_ghost_render::ghost_presented_transform(
            &registry, mover, alpha,
        );
        assert_eq!(ghost, Some(presented), "ghost");

        let mut anchors = KinematicMoverRenderCollector::new();
        let mut scene = crate::sound_events::AnchorScene {
            registry: &registry,
            world: Some(&world),
            movers: &mut anchors,
        };
        let center = scene
            .presented_point(crate::sound_events::entity_key(mover), alpha)
            .unwrap();
        let expected = (drawn_aabb.min + drawn_aabb.max) * 0.5;
        assert!(
            (Vec3::from(center) - expected).length() < 1.0e-5,
            "sound anchor"
        );

        let mut table = crate::kinematic_mover::MoverTickStateTable::default();
        table.publish(
            7,
            crate::kinematic_mover::MoverTickState {
                entity: mover,
                transform: corrected,
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::ZERO,
                tick_rotation_delta: Quat::IDENTITY,
                carry_yaw: false,
                tick_dt: 1.0 / 60.0,
            },
        );
        let mut probe_poses = crate::sim::PresentedMoverPoses::default();
        probe_poses.refresh(&table, &registry, alpha);
        use crate::collision::moving::MoverPoseSource;
        assert_eq!(
            probe_poses.pose(7).unwrap().transform,
            presented,
            "foot probe"
        );

        // A pawn planted on the deck through the interval rides it.
        let local = Vec3::new(0.5, 1.0, 0.0);
        let endpoint = |pose: Transform| {
            let centre = pose.position + pose.rotation * local;
            InterpolableState::following(
                centre + Vec3::Y * 0.7,
                EyeBody {
                    centre,
                    offset: Vec3::ZERO,
                    mover: Some(EyeMover {
                        mover_id: 7,
                        entity: mover,
                        pose,
                    }),
                },
            )
        };
        let eye = present_eye(&endpoint(start), &endpoint(moved), alpha, |entity| {
            registry.interpolated_transform(entity, alpha).ok()
        });
        let on_deck = presented.position + presented.rotation * local;
        assert!((eye.body.unwrap() - on_deck).length() < 1.0e-5, "pawn mesh");
        assert!(
            (eye.eye - (on_deck + Vec3::Y * 0.7)).length() < 1.0e-5,
            "eye"
        );
    }

    // A connected client gliding a mover onto a correction draws it at its
    // presented pose: in view there, it draws though its corrected pose is not,
    // and its SH sample region covers where it is drawn.
    #[test]
    fn mover_presented_in_view_draws_while_its_corrected_pose_is_out_of_view() {
        let mut registry = EntityRegistry::new();
        let geometry = geometry(0);
        let mover = spawn_from_geometry(&mut registry, &geometry).unwrap()[0];
        let world = two_cell_world(geometry);
        let visible = VisibleCells::Culled(vec![1]);
        let at = |position: Vec3| Transform {
            position,
            ..Transform::default()
        };
        let in_view = at(Vec3::splat(12.0));
        let out_of_view = at(Vec3::new(1.0, 2.0, 3.0));
        registry.set_presentation_transform(mover, in_view).unwrap();
        registry
            .correct_transform(mover, out_of_view, true)
            .unwrap();

        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &visible, 0.5);
        assert_eq!(
            collector.instances().len(),
            1,
            "drawn where it is presented"
        );
        let region = collector.sh_sample_regions()[0];
        assert!(
            region.min.cmple(Vec3::splat(12.0)).all()
                && region.max.cmpge(Vec3::new(13.0, 13.0, 12.0)).all()
        );

        // Without the glide the corrected pose alone decides, and is culled.
        registry.clear_presentation_correction(mover);
        collector.collect(&registry, &world, &visible, 0.5);
        assert!(collector.instances().is_empty());
    }

    // With the planar mirror drawing, a mover in a cell only the mirror
    // draws (cell 0 here; the main view draws cell 1) records for the beauty
    // pass and SH sampling, while a ghost culled at the same pose through
    // `visible_at` reads the main view's cells alone and is not collected.
    #[test]
    fn mover_collector_admits_mirror_only_movers_but_culls_ghosts_against_main_cells() {
        let mut registry = EntityRegistry::new();
        let geometry = geometry(0);
        let mover_id = spawn_from_geometry(&mut registry, &geometry).unwrap()[0];
        let world = two_cell_world(geometry);
        let main = VisibleCells::Culled(vec![1]);
        let drawn = VisibleCells::Culled(vec![0, 1]);
        let pose = *registry.get_component::<Transform>(mover_id).unwrap();

        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect_with_mirror(&registry, &world, &main, &drawn, 1.0);
        assert_eq!(collector.instances().len(), 1, "the mirror draws the mover");
        assert_eq!(collector.sh_sample_regions().len(), 1);
        assert!(
            !collector.visible_at(&world, &main, 7, transform_matrix(pose)),
            "a ghost overlapping only a mirror-only cell is not collected"
        );

        // Planar off: the same main set admits neither.
        collector.collect(&registry, &world, &main, 1.0);
        assert!(collector.instances().is_empty());
        assert!(!collector.visible_at(&world, &main, 7, transform_matrix(pose)));
    }

    #[test]
    fn mover_culling_keeps_origin_in_visible_cell() {
        let visible = VisibleCells::Culled(vec![2]);
        assert!(mover_visible_against_cell_bounds(
            &visible,
            2,
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(11.0, 1.0, 1.0),
            &[],
        ));
    }

    #[test]
    fn mover_culling_keeps_aabb_overlapping_visible_cell_even_when_origin_is_elsewhere() {
        let visible = VisibleCells::Culled(vec![2]);
        assert!(mover_visible_against_cell_bounds(
            &visible,
            9,
            Vec3::new(0.5, 0.5, 0.5),
            Vec3::new(2.0, 2.0, 2.0),
            &[(2, Vec3::ZERO, Vec3::ONE)],
        ));
    }

    #[test]
    fn mover_culling_drops_non_overlapping_non_visible_mover() {
        let visible = VisibleCells::Culled(vec![2]);
        assert!(!mover_visible_against_cell_bounds(
            &visible,
            9,
            Vec3::new(4.0, 4.0, 4.0),
            Vec3::new(5.0, 5.0, 5.0),
            &[(2, Vec3::ZERO, Vec3::ONE)],
        ));
    }

    /// Quake-unit coordinate to metres through the compiler's f64 path.
    fn q_to_m(q: f64) -> f64 {
        q * 0.0254
    }

    /// A closed door flush in its doorway, laid out like the hallway warren's
    /// closet door on one axis: its near face sits at q=1920, its origin at
    /// q=1900. Cell 0 is the near room, whose bounds start at the door's
    /// face; cell 1 is the doorway cell holding the door's origin; cell 2 is
    /// elsewhere. Portal 0 joins cells 0 and 1 and is the door's sealed
    /// portal. The door's f32 face lands one ulp short of cell 0's bound, so
    /// the bounds test alone misses it.
    fn sealed_doorway_world() -> (EntityRegistry, LevelWorld, EntityId) {
        let face = q_to_m(1920.0);
        let origin = q_to_m(1900.0);
        let local_far = (face - origin) as f32;
        let local_near = (q_to_m(1880.0) - origin) as f32;
        let origin = origin as f32;
        let near_cell_min_x = face as f32;
        assert!(
            local_far + origin < near_cell_min_x,
            "fixture must reproduce the one-ulp miss on the door's near face"
        );

        let mut geometry = geometry(0);
        let mover = &mut geometry.movers[0];
        mover.origin = Vec3::new(origin, 0.0, 0.0);
        mover.vertices = vec![
            vertex([local_near, 0.0, 0.0]),
            vertex([local_far, 1.0, 0.0]),
            vertex([local_near, 0.0, 1.0]),
        ];
        mover.sealed_portal_ids = vec![0];
        geometry.waypoints[0].origin = Vec3::new(origin, 0.0, 0.0);
        geometry.waypoints[1].origin = Vec3::new(origin + 5.0, 0.0, 0.0);

        let cell =
            |bounds_min: Vec3, bounds_max: Vec3, portal_ref_start, portal_ref_count| CellData {
                bounds_min,
                bounds_max,
                face_start: 0,
                face_count: 0,
                portal_ref_start,
                portal_ref_count,
                is_solid: false,
                is_exterior: false,
                is_drawable: false,
            };
        let doorway_min_x = q_to_m(1880.0) as f32;
        let mut world = LevelWorld::new_visibility_only(
            vec![
                cell(
                    Vec3::new(near_cell_min_x, -1.0, -1.0),
                    Vec3::new(near_cell_min_x + 8.0, 2.0, 2.0),
                    0,
                    1,
                ),
                cell(
                    Vec3::new(doorway_min_x, -1.0, -1.0),
                    Vec3::new(near_cell_min_x, 2.0, 2.0),
                    1,
                    1,
                ),
                cell(Vec3::splat(-100.0), Vec3::splat(-90.0), 2, 0),
            ],
            vec![0, 0],
            CellLocatorChild::Cell(1),
            Vec::new(),
            vec![PortalData {
                polygon: vec![
                    Vec3::new(near_cell_min_x, 0.0, 0.0),
                    Vec3::new(near_cell_min_x, 1.0, 0.0),
                    Vec3::new(near_cell_min_x, 0.0, 1.0),
                ],
                front_cell: 0,
                back_cell: 1,
            }],
            true,
        )
        .expect("sealed doorway fixture must be visibility-valid");
        world.kinematic_geometry = geometry;

        let mut registry = EntityRegistry::new();
        let door = spawn_from_geometry(&mut registry, &world.kinematic_geometry).unwrap()[0];
        (registry, world, door)
    }

    // Regression: a docked door flush with its doorway rendered as a void
    // from the near side of its sealed portal.
    #[test]
    fn docked_door_draws_from_the_near_side_of_its_sealed_portal() {
        let (registry, world, door) = sealed_doorway_world();
        let mover = registry
            .get_component::<KinematicMoverComponent>(door)
            .unwrap();
        assert!(crate::kinematic_mover::mover_is_docked_closed(mover));

        let near_room = VisibleCells::Culled(vec![0]);
        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &near_room, 1.0);
        assert_eq!(
            collector.instances().len(),
            1,
            "the door that seals the near room's portal draws from that room"
        );
        assert_eq!(collector.sh_sample_regions().len(), 1);
    }

    #[test]
    fn docked_door_stays_culled_when_neither_sealed_portal_cell_is_visible() {
        let (registry, world, _) = sealed_doorway_world();
        let elsewhere = VisibleCells::Culled(vec![2]);
        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &elsewhere, 1.0);
        assert!(
            collector.instances().is_empty(),
            "a door bordering no visible cell is culled like any other mover"
        );
    }

    #[test]
    fn undocked_door_does_not_take_the_sealed_portal_path() {
        let (mut registry, world, door) = sealed_doorway_world();
        let mut mover = registry
            .get_component::<KinematicMoverComponent>(door)
            .unwrap()
            .clone();
        mover.was_active_this_tick = true;
        registry.set_component(door, mover).unwrap();

        let near_room = VisibleCells::Culled(vec![0]);
        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &near_room, 1.0);
        assert!(
            collector.instances().is_empty(),
            "the seal path is gated on docked-closed; this frozen visible set \
             stands in for the walk, which reaches the doorway once it opens"
        );
    }

    #[test]
    fn render_collector_transforms_rotated_mover_bounds() {
        let mut registry = EntityRegistry::new();
        let geometry = geometry(0);
        let mover_id = spawn_from_geometry(&mut registry, &geometry).unwrap()[0];
        registry
            .set_component(
                mover_id,
                Transform {
                    position: Vec3::ZERO,
                    rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                    scale: Vec3::ONE,
                },
            )
            .unwrap();

        let world = single_cell_world(geometry);
        let mut collector = KinematicMoverRenderCollector::new();
        collector.collect(&registry, &world, &VisibleCells::DrawAll, 1.0);

        let aabb = collector.occluder_aabbs()[0].world_aabb;
        const EPSILON: f32 = 1.0e-5;
        assert!((aabb.min - Vec3::new(0.0, 0.0, -1.0)).abs().max_element() <= EPSILON);
        assert!((aabb.max - Vec3::new(0.0, 1.0, 0.0)).abs().max_element() <= EPSILON);
    }

    #[test]
    fn fixed_tick_advances_loaded_once_and_ping_pong_movers() {
        for (mode, expected_after_first, expected_after_second, completed) in [
            (0, Vec3::new(2.0, 2.0, 3.0), Vec3::new(3.0, 2.0, 3.0), true),
            (1, Vec3::new(2.0, 2.0, 3.0), Vec3::new(3.0, 2.0, 3.0), false),
        ] {
            let mut registry = EntityRegistry::new();
            let mut geometry = geometry(mode);
            geometry.movers[0].wait_ms = 0.0;
            let spawned = spawn_from_geometry(&mut registry, &geometry).unwrap();
            let mut table = crate::kinematic_mover::MoverTickStateTable::default();

            crate::kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut table, 0.5);
            let transform = registry.get_component::<Transform>(spawned[0]).unwrap();
            assert!((transform.position - expected_after_first).length() <= 1.0e-5);

            crate::kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut table, 0.5);
            let transform = registry.get_component::<Transform>(spawned[0]).unwrap();
            let mover = registry
                .get_component::<KinematicMoverComponent>(spawned[0])
                .unwrap();
            assert!((transform.position - expected_after_second).length() <= 1.0e-5);
            assert_eq!(mover.completed, completed);
        }
    }
}
