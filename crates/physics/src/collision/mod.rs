//! Collision world — world-space `parry3d` trimesh built from PRL static
//! geometry, plus combined static/mover query helpers used by movement.
//!
//! # Capsule axis convention
//!
//! The player capsule's axis is world **+Y**. Endpoints sit at
//! `origin ± half_height * Y`. parry3d's native capsule axis is also +Y, so
//! the engine's capsule definition maps directly to
//! `parry3d::shape::Capsule::new_y` without rotation.
//!
//! # Boundary
//!
//! `CollisionWorld` is Rust-only; not exposed to scripts. parry3d's math is
//! glam (`parry3d::math::Vector` is `Vec3`, rotations are `glam::Quat`),
//! so points and directions pass through unconverted. Parry's own shape, pose,
//! and hit types stay private to this crate; subsystem-boundary coordinates and
//! query results use engine-owned types built from `Vec3`.
//!
//! Queries call `parry3d::query::*` free functions directly. There is no
//! `QueryPipeline` and no higher-level query API. Skin-distance capsule sweeps
//! go through the `skin_cast` dispatcher, which advances each capsule–triangle
//! pair onto the skin band with exact contacts (`capsule_triangle`).
//!
//! See: `context/lib/entity_model.md` §7.

use std::fmt;
use std::sync::atomic::AtomicBool;

use glam::Vec3;
use parry3d::math::Pose;
use parry3d::query::{
    Ray, RayCast, RayIntersection, ShapeCastHit, ShapeCastOptions, cast_shapes, intersection_test,
};
use parry3d::shape::{Ball, Capsule as ParryCapsule, TriMesh, TriMeshBuilderError};

use postretro_level_loader::LevelWorld;

mod blocking;
#[cfg(test)]
mod blocking_level_tests;
#[cfg(test)]
mod blocking_tests;
mod capsule_triangle;
mod carry;
#[cfg(test)]
mod carry_tests;
pub mod moving;
mod overlap;
pub mod particle_queries;
pub mod shot_queries;
pub mod struck_mover;
mod surfaces;
#[cfg(any(test, feature = "test-support"))]
pub mod test_drawn;
#[cfg(any(test, feature = "test-support"))]
pub mod test_movers;
#[cfg(any(test, feature = "test-support"))]
pub mod test_surfaces;
#[cfg(any(test, feature = "test-support"))]
pub mod test_volumes;
pub use blocking::{BodyWalls, MovingBody, NpcVolumes};
pub use overlap::{
    MAP_UNIT_METRES, OverlapCheckTimer, OverlapSurface, StaticOverlap, map_position,
};
pub use surfaces::{StopRule, mover_shots_pass_by_triangle, shots_pass_by_triangle};
mod skin_cast;
mod solid_cells;

/// A collision trimesh could not be built from the supplied triangles.
///
/// Index range, finiteness, and triangle-multiple invariants of level geometry
/// are rejected earlier, when the PRL sections are decoded; this covers what
/// parry itself refuses. Engine-owned so parry's error type stays inside the
/// collision module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollisionMeshError {
    /// The mesh has no triangles. parry requires at least one.
    Empty,
    /// parry rejected the mesh topology.
    Topology(String),
    /// A blocking volume's brush encloses no space, by its place in the level's
    /// section.
    HollowVolume { volume: usize, brush: usize },
}

impl fmt::Display for CollisionMeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("collision mesh has no triangles"),
            Self::Topology(reason) => write!(f, "collision mesh topology rejected: {reason}"),
            Self::HollowVolume { volume, brush } => write!(
                f,
                "blocking volume {volume} brush {brush} encloses no space"
            ),
        }
    }
}

impl std::error::Error for CollisionMeshError {}

impl CollisionMeshError {
    /// Kept crate-private (not a `From` impl) so parry's error type never
    /// appears in this crate's public trait surface.
    pub(crate) fn from_parry(err: TriMeshBuilderError) -> Self {
        match err {
            TriMeshBuilderError::EmptyIndices => Self::Empty,
            TriMeshBuilderError::TopologyError(topology) => Self::Topology(topology.to_string()),
        }
    }
}

/// World-space static-geometry collider. Owns a single `parry3d::TriMesh`
/// built from the level's baked vertices and indices. PRL geometry is already
/// world-space, so every query places the mesh at [`Pose::IDENTITY`].
#[derive(Debug)]
pub struct CollisionWorld {
    pub(crate) mesh: TriMesh,
    /// Solid and exterior cells, for shapes no triangle touches.
    solid_cells: solid_cells::SolidCells,
    /// Invisible shapes that stop bodies and nothing else.
    volumes: blocking::BlockingVolumes,
    pub teleporters: crate::teleporters::Teleporters,
    /// Texture and shot and sight rules per triangle.
    surfaces: surfaces::SurfaceTable,
    /// The tick overlap check's one warning per level load.
    overlap_warned: AtomicBool,
    overlap_timer: OverlapCheckTimer,
}

impl CollisionWorld {
    /// Build static geometry from engine-native triangle data for cross-crate
    /// harnesses. Production population is [`Self::from_level`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_triangles_for_test(vertices: Vec<Vec3>, triangles: Vec<[u32; 3]>) -> Self {
        Self {
            mesh: TriMesh::new(vertices, triangles).expect("test collision mesh must be valid"),
            ..Self::new()
        }
    }

    /// [`Self::from_triangles_for_test`] with a texture index per triangle
    /// (`u16::MAX` for none) into `texture_names`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_textured_triangles_for_test(
        vertices: Vec<Vec3>,
        triangles: Vec<[u32; 3]>,
        triangle_textures: Vec<u16>,
        texture_names: Vec<String>,
    ) -> Self {
        Self {
            surfaces: surfaces::SurfaceTable::for_test(triangle_textures, texture_names),
            ..Self::from_triangles_for_test(vertices, triangles)
        }
    }

    /// [`Self::from_triangles_for_test`] with the surface each triangle wears,
    /// index-aligned with `triangles`. `test_surfaces` builds the usual fences
    /// and panes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_surfaced_triangles_for_test(
        vertices: Vec<Vec3>,
        triangles: Vec<[u32; 3]>,
        triangle_surfaces: &[postretro_level_format::surface_class::TextureSurface],
    ) -> Self {
        assert_eq!(triangles.len(), triangle_surfaces.len());
        Self {
            surfaces: surfaces::SurfaceTable::from_surfaces_for_test(triangle_surfaces),
            ..Self::from_triangles_for_test(vertices, triangles)
        }
    }

    /// The same world with `volumes` installed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_blocking_volumes_for_test(
        mut self,
        volumes: &[postretro_level_format::blocking_volumes::BlockingVolumeRecord],
    ) -> Self {
        self.volumes = blocking::BlockingVolumes::from_records(volumes)
            .expect("test blocking volumes must enclose space");
        self
    }

    /// Whether any volume stops `body`, so the level holds a shape for it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn has_volumes_for_test(&self, body: MovingBody) -> bool {
        self.volumes.any_stop(body)
    }

    /// Project a point onto the test world's static mesh without exposing
    /// Parry's point-query vocabulary to a dependent crate.
    #[cfg(any(test, feature = "test-support"))]
    pub fn project_point_for_test(&self, point: Vec3, solid: bool) -> Vec3 {
        use parry3d::query::PointQuery;

        self.mesh.project_point(&Pose::IDENTITY, point, solid).point
    }

    /// How deep an upright capsule at `position` overlaps the static mesh: the
    /// deepest surface penetration over every triangle, from exact
    /// capsule–triangle closest points; a core piercing a triangle counts as
    /// the full radius. Zero when clear. Fixtures compare it against the tick
    /// overlap tolerance.
    #[cfg(any(test, feature = "test-support"))]
    pub fn overlap_depth_for_test(&self, position: Vec3, capsule: CollisionCapsule) -> f32 {
        overlap::mesh_depth_for_test(&self.mesh, position, capsule)
    }

    /// Initialize with a structurally valid 1-triangle mesh. `parry3d::TriMesh`
    /// requires at least one triangle; the placeholder is placed at `x = 1e6` —
    /// far outside any plausible game-space origin — so an unpopulated world
    /// reports no hits for ordinary gameplay queries.
    pub fn new() -> Self {
        let placeholder_points = vec![
            Vec3::new(1.0e6_f32, 0.0, 0.0),
            Vec3::new(1.0e6_f32, 1.0, 0.0),
            Vec3::new(1.0e6_f32, 0.0, 1.0),
        ];
        let placeholder_indices = vec![[0u32, 1, 2]];
        Self {
            mesh: TriMesh::new(placeholder_points, placeholder_indices)
                .expect("the one-triangle placeholder mesh is always valid"),
            solid_cells: Default::default(),
            volumes: Default::default(),
            teleporters: Default::default(),
            surfaces: Default::default(),
            overlap_warned: AtomicBool::new(false),
            overlap_timer: OverlapCheckTimer::default(),
        }
    }

    /// Build the trimesh from PRL static geometry, and the level's blocking
    /// volumes beside it. All triangles are included, see-through ones with the
    /// rules a query reads through its [`StopRule`]. A level with no triangles
    /// yields the empty placeholder mesh. Pure: level install builds this before
    /// mutating any state, so a rejected level fails the load cleanly.
    ///
    /// Fails on a blocking volume whose brush encloses no space. The meshes
    /// themselves cannot fail today: parry's only error for one built without
    /// topology flags is an empty index list, which never reaches it.
    pub fn from_level(world: &LevelWorld) -> Result<Self, CollisionMeshError> {
        // The PRL Geometry decoder rejects index counts that are not a
        // multiple of 3, so `as_chunks` drops nothing here.
        debug_assert_eq!(
            world.indices.len() % 3,
            0,
            "PRL indices must be a multiple of 3; got {}",
            world.indices.len()
        );

        let volumes = blocking::BlockingVolumes::from_records(&world.blocking_volumes)?;
        let triangles: Vec<[u32; 3]> = world.indices.as_chunks::<3>().0.to_vec();
        if triangles.is_empty() {
            let mut collision = Self::new();
            collision.solid_cells = solid_cells::SolidCells::from_level(world);
            collision.volumes = volumes;
            collision.teleporters =
                crate::teleporters::Teleporters::from_section(&world.teleporters);
            return Ok(collision);
        }

        let points: Vec<Vec3> = world
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position))
            .collect();
        Ok(Self {
            mesh: TriMesh::new(points, triangles).map_err(CollisionMeshError::from_parry)?,
            solid_cells: solid_cells::SolidCells::from_level(world),
            volumes,
            teleporters: crate::teleporters::Teleporters::from_section(&world.teleporters),
            surfaces: surfaces::SurfaceTable::from_level(world),
            ..Self::new()
        })
    }

    /// Whether some static surface stops only one of shots and sight. Private to
    /// collision: it knows nothing of movers, so a caller asks
    /// [`moving::CombinedCollisionWorld::shots_and_sight_differ`].
    fn shots_and_sight_differ(&self) -> bool {
        self.surfaces.shots_and_sight_differ()
    }

    /// Reset to the empty placeholder state.
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn triangle_count(&self) -> usize {
        self.mesh.triangles().len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn vertex_count(&self) -> usize {
        self.mesh.vertices().len()
    }
}

impl Default for CollisionWorld {
    fn default() -> Self {
        Self::new()
    }
}

/// Capsule sweep skin distance, Quake's DIST_EPSILON analogue scaled for the
/// 0.4 m player radius. Parry returns hits when separation falls below this
/// value, so the swept capsule never actually touches geometry — it rests
/// `SKIN_DISTANCE` away. The slide loop in `movement::tick` relies on this
/// separation for clearance; do not duplicate the offset by pushing again.
pub const SKIN_DISTANCE: f32 = 0.02;

/// How far a capsule may overlap a static surface and still count as resting
/// contact rather than intersecting it. Swept own movement stops this far short
/// of surfaces, and the tick overlap check reports deeper overlap
/// (`movement.md` §1). It is the skin cast's band intrusion allowance, so a
/// swept move's dropped graze never ends past it.
pub const OVERLAP_TOLERANCE: f32 = skin_cast::MAX_BAND_INTRUSION;

/// Query limit for an inclusive `max_toi`. parry's trimesh traversal (its BVH
/// `find_best`) drops a hit lying exactly at `max_time_of_impact`, unlike its
/// single-shape queries. Engine casts are inclusive — a projectile reaching a
/// wall exactly at the end of its tick range hits it there instead of starting
/// the next tick on the surface — so query one ulp past the limit and filter
/// hits back to it with [`within_limit`].
pub(crate) fn inclusive_query_limit(max_toi: f32) -> f32 {
    max_toi.next_up()
}

pub(crate) fn within_limit(time_of_impact: f32, max_toi: f32) -> bool {
    time_of_impact <= max_toi
}

/// Floor threshold for checks with no `slopes` to ask, such as the fixed-tick
/// foot ground probe: a contact normal at least this far up is floor. Living
/// agents test their own `cos_footing`, and placement queries test
/// [`CapsulePlacement::cos_footing`].
pub const COS_WALKABLE: f32 = postretro_foundation::WALKABLE_SURFACE_MIN_UP_DOT;

/// Upright engine-owned capsule description used by public collision queries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionCapsule {
    pub radius: f32,
    pub half_height: f32,
}

impl CollisionCapsule {
    pub fn new(radius: f32, half_height: f32) -> Self {
        Self {
            radius,
            half_height,
        }
    }

    pub(crate) fn parry(self) -> ParryCapsule {
        ParryCapsule::new_y(self.half_height, self.radius)
    }
}

/// Engine-owned hit returned by static collision queries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CastHit {
    pub time_of_impact: f32,
    pub normal: Vec3,
}

/// Lift margin added on top of `step_height` by player step-up and by placement
/// ground probes, so "within the step envelope" means the same thing for
/// selection and motion.
pub const STEP_UP_LIFT_MARGIN: f32 = 0.05;

/// Capsule geometry for static placement checks. The capsule axis is world +Y.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CapsulePlacement {
    pub radius: f32,
    pub half_height: f32,
    pub step_height: f32,
    /// Cosine of the steepest floor the capsule stands on.
    pub cos_footing: f32,
}

impl CapsulePlacement {
    fn is_valid(self) -> bool {
        self.radius.is_finite()
            && self.radius > 0.0
            && self.half_height.is_finite()
            && self.half_height >= 0.0
            && self.step_height.is_finite()
            && self.step_height > 0.0
            && self.cos_footing.is_finite()
    }

    fn parry(self) -> ParryCapsule {
        ParryCapsule::new_y(self.half_height, self.radius)
    }

    /// Height of the capsule's center over the level floor it rests on.
    pub fn rest_offset(self) -> f32 {
        self.half_height + self.radius + SKIN_DISTANCE
    }

    /// How much higher than [`Self::rest_offset`] a face whose normal rises
    /// `up` holds the center, over the floor right under it.
    pub fn slope_lift(self, up: f32) -> f32 {
        (self.radius + SKIN_DISTANCE) * (1.0 / up - 1.0)
    }
}

/// Capsule placement against what is fixed in place and stops the body, movers
/// aside. Returns the grounded capsule center when a capsule near `center` can
/// rest on walkable floor without penetrating anything. A steep floor holds a
/// capsule higher than a level one at the same height: `rise` is how much higher
/// it may rest here, 0 on the level. A blocking volume's own top is no floor:
/// nothing walks onto one.
pub fn capsule_static_placement_center(
    walls: BodyWalls<'_>,
    center: Vec3,
    rise: f32,
    placement: CapsulePlacement,
) -> Option<Vec3> {
    if !center.is_finite() || !rise.is_finite() || !placement.is_valid() {
        return None;
    }

    let capsule = placement.parry();
    let center = capsule_walkable_floor_center(walls, center, rise, &capsule, placement)?;
    // A tall volume can hold the whole capsule clear of its faces.
    (!walls.touches(center, &capsule) && !walls.contains(center)).then_some(center)
}

fn capsule_walkable_floor_center(
    walls: BodyWalls<'_>,
    center: Vec3,
    rise: f32,
    capsule: &ParryCapsule,
    placement: CapsulePlacement,
) -> Option<Vec3> {
    let max_down = rise + placement.step_height + STEP_UP_LIFT_MARGIN + SKIN_DISTANCE + 0.03;
    let center = center + Vec3::new(0.0, rise, 0.0);

    if let Some(h) = walls.cast_capsule(center, capsule, Vec3::NEG_Y, max_down)
        && h.normal.y >= placement.cos_footing
    {
        return (h.source() != moving::CollisionSource::Volume)
            .then(|| center - Vec3::new(0.0, h.time_of_impact, 0.0));
    }

    let ray_max = max_down + placement.half_height + placement.radius;
    let ray = walls.cast_ray(center, Vec3::NEG_Y, ray_max)?;

    if ray.normal.y < placement.cos_footing || ray.source() == moving::CollisionSource::Volume {
        return None;
    }

    let target_gap = placement.rest_offset() + placement.slope_lift(ray.normal.y);
    let drop = ray.time_of_impact - target_gap;
    if drop > 0.0 && drop <= max_down {
        Some(center - Vec3::new(0.0, drop, 0.0))
    } else {
        None
    }
}

/// Sweep an upright capsule through one collision mesh along `dir` up to
/// `max_toi` distance.
///
/// `target_distance` keeps the capsule that far from surfaces; movement passes
/// [`SKIN_DISTANCE`]. Paired with `stop_at_penetration: false` so parry sweeps
/// cleanly when the capsule starts in contact — otherwise resting contact
/// produces TOI=0 and stalls the sweep-and-slide loop in `movement::tick`.
///
/// Returns `None` when no impact occurs within `max_toi`. `cast_shapes` also
/// returns `Err` for unsupported shape pairs, but that is impossible for
/// Capsule × TriMesh (always supported by parry3d). Returning `None` on `Err`
/// rather than panicking avoids a `Result` return type that would add noise at
/// every call site for a condition that cannot occur.
fn cast_capsule_mesh_to(
    mesh: &TriMesh,
    pos: Vec3,
    capsule: &ParryCapsule,
    dir: Vec3,
    max_toi: f32,
    target_distance: f32,
) -> Option<ShapeCastHit> {
    let pos1 = Pose::from_translation(pos);
    let options = ShapeCastOptions {
        max_time_of_impact: inclusive_query_limit(max_toi),
        target_distance,
        stop_at_penetration: false,
        ..Default::default()
    };
    skin_cast::cast_shapes_skin(
        &pos1,
        dir,
        capsule,
        &Pose::IDENTITY,
        Vec3::ZERO,
        mesh,
        options,
    )
    .filter(|hit| within_limit(hit.time_of_impact, max_toi))
}

/// Sweep a sphere using its exact authored radius, stopping at the surfaces
/// `rule` names. Unlike movement capsule casts, projectile casts add no skin
/// distance: proximity is not impact.
pub fn cast_sphere_exact(
    world: &CollisionWorld,
    pos: Vec3,
    radius: f32,
    dir: Vec3,
    max_toi: f32,
    rule: StopRule,
) -> Option<CastHit> {
    cast_sphere_exact_parry(world, pos, radius, dir, max_toi, rule).map(shape_cast_hit)
}

pub(crate) fn cast_sphere_exact_parry(
    world: &CollisionWorld,
    pos: Vec3,
    radius: f32,
    dir: Vec3,
    max_toi: f32,
    rule: StopRule,
) -> Option<ShapeCastHit> {
    let ball = Ball::new(radius);
    let options = ShapeCastOptions {
        max_time_of_impact: inclusive_query_limit(max_toi),
        target_distance: 0.0,
        stop_at_penetration: false,
        ..Default::default()
    };
    let hit = match world.surfaces.stopping_mesh(&world.mesh, rule) {
        Some(stopping) => stopping.cast_ball(&Pose::IDENTITY, pos, &ball, dir, options),
        None => cast_shapes(
            &Pose::from_translation(pos),
            dir,
            &ball,
            &Pose::IDENTITY,
            Vec3::ZERO,
            &world.mesh,
            options,
        )
        .ok()
        .flatten(),
    };
    hit.filter(|hit| within_limit(hit.time_of_impact, max_toi))
}

/// Return whether the exact segment from `eye` to `aim` is unobstructed by
/// the static surfaces `rule` names. Dynamic movers intentionally do not
/// participate: callers that need mover-aware collision use the combined query
/// surface explicitly instead.
pub fn line_of_sight(eye: Vec3, aim: Vec3, world: &CollisionWorld, rule: StopRule) -> bool {
    let to_aim = aim - eye;
    let distance = to_aim.length();
    if !distance.is_finite() || distance <= 1.0e-5 {
        return false;
    }

    let direction = to_aim / distance;
    let hit = cast_ray_parry(world, eye, direction, distance, rule);
    !matches!(hit, Some(hit) if hit.time_of_impact < distance - 1.0e-4)
}

/// Cast a ray through the world trimesh, returning the first intersection
/// (with normal). `solid = true` so the ray exits a triangle hit on the back
/// face — matches the conventions used by the movement code's ground-stick
/// fallback. Stops at every surface, see-through ones included: a probe for
/// ground or placement, never a shot or a sightline.
pub fn cast_ray(world: &CollisionWorld, origin: Vec3, dir: Vec3, max_toi: f32) -> Option<CastHit> {
    cast_ray_parry(world, origin, dir, max_toi, StopRule::EveryClass).map(ray_hit)
}

pub(crate) fn cast_ray_parry(
    world: &CollisionWorld,
    origin: Vec3,
    dir: Vec3,
    max_toi: f32,
    rule: StopRule,
) -> Option<RayIntersection> {
    match world.surfaces.stopping_mesh(&world.mesh, rule) {
        Some(stopping) => stopping
            .cast_ray(
                &Pose::IDENTITY,
                &Ray::new(origin, dir),
                inclusive_query_limit(max_toi),
            )
            .filter(|hit| within_limit(hit.time_of_impact, max_toi)),
        None => cast_ray_mesh(&world.mesh, origin, dir, max_toi),
    }
}

fn cast_ray_mesh(mesh: &TriMesh, origin: Vec3, dir: Vec3, max_toi: f32) -> Option<RayIntersection> {
    let ray = Ray::new(origin, dir);
    let limit = inclusive_query_limit(max_toi);
    mesh.cast_ray_and_get_normal(&Pose::IDENTITY, &ray, limit, true)
        .filter(|hit| within_limit(hit.time_of_impact, max_toi))
}

fn shape_cast_hit(hit: ShapeCastHit) -> CastHit {
    CastHit {
        time_of_impact: hit.time_of_impact,
        normal: hit.normal2,
    }
}

fn ray_hit(hit: RayIntersection) -> CastHit {
    CastHit {
        time_of_impact: hit.time_of_impact,
        normal: hit.normal,
    }
}

/// Ray-test a world-space segment capsule, or a sphere when `b` is absent or
/// degenerate. This keeps entity hit-zone collision on the same engine-owned
/// glam boundary as static-world queries.
pub fn cast_ray_against_segment(
    origin: Vec3,
    direction: Vec3,
    a: Vec3,
    b: Option<Vec3>,
    radius: f32,
    range: f32,
) -> Option<CastHit> {
    let ray = Ray::new(origin, direction);
    let intersection = match b {
        Some(b) if (b - a).length() > 1.0e-6 => {
            let capsule = ParryCapsule::new(a, b, radius);
            capsule.cast_ray_and_get_normal(&Pose::IDENTITY, &ray, range, true)
        }
        _ => {
            Ball::new(radius).cast_ray_and_get_normal(&Pose::from_translation(a), &ray, range, true)
        }
    }?;
    (intersection.time_of_impact <= range).then(|| ray_hit(intersection))
}

/// Return whether an exact sphere is clear of static world geometry.
pub fn sphere_fits_world(world: &CollisionWorld, position: Vec3, radius: f32) -> bool {
    if !position.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return false;
    }

    let sphere = Ball::new(radius);
    let sphere_pose = Pose::from_translation(position);
    let options = ShapeCastOptions {
        max_time_of_impact: inclusive_query_limit(0.0),
        target_distance: 0.0,
        stop_at_penetration: true,
        ..Default::default()
    };
    let cast_hits = cast_shapes(
        &sphere_pose,
        Vec3::ZERO,
        &sphere,
        &Pose::IDENTITY,
        Vec3::ZERO,
        &world.mesh,
        options,
    )
    .is_ok_and(|hit| hit.is_some());
    !cast_hits
        && intersection_test(&sphere_pose, &sphere, &Pose::IDENTITY, &world.mesh)
            .is_ok_and(|intersection| !intersection.intersecting)
}

/// Exact arrival clearance: checks the capsule where it stands, without
/// grounding or moving it. Triangle contact misses a capsule wholly enclosed
/// by solid, which touches no surface. A clear capsule lies in one connected
/// region of each mesh's complement, so its core points then decide
/// containment: world solid or exterior cells, volumes that stop this body, and
/// closed mover hulls at their current poses. Allocation-free.
pub fn capsule_fits_combined(
    world: &moving::CombinedCollisionWorld<'_>,
    position: Vec3,
    capsule: &postretro_foundation::CapsuleParams,
) -> bool {
    let capsule = CollisionCapsule::new(capsule.radius, capsule.half_height);
    let shape = capsule.parry();
    let walls = world.walls();
    !walls.touches(position, &shape)
        && moving::deepest_mover_penetration(world.movers, world.poses, position, &shape).is_none()
        && !blocking::capsule_core(position, capsule)
            .iter()
            .any(|&point| {
                walls.contains(point)
                    || moving::point_inside_mover(world.movers, world.poses, point)
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_world_is_thread_shareable() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<CollisionWorld>();
    }
    /// Two-triangle floor at y=0 spanning the XZ plane from (-1,-1) to (1,1).
    /// Used as a fixture for ray-cast verification independent of PRL plumbing.
    fn floor_world() -> CollisionWorld {
        let points = vec![
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(-1.0, 0.0, 1.0),
        ];
        let triangles = vec![[0u32, 1, 2], [0, 2, 3]];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    fn wall_world(x: f32) -> CollisionWorld {
        let points = vec![
            Vec3::new(x, -1.0, -1.0),
            Vec3::new(x, 1.0, -1.0),
            Vec3::new(x, 1.0, 1.0),
            Vec3::new(x, -1.0, 1.0),
        ];
        let triangles = vec![[0u32, 1, 2], [0, 2, 3]];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    #[test]
    fn collision_world_ray_hits_floor_at_unit_distance() {
        let world = floor_world();

        let hit = cast_ray(&world, Vec3::Y, Vec3::NEG_Y, 10.0)
            .expect("ray pointing straight down should hit the floor");

        let eps = 1.0e-5;
        assert!(
            (hit.time_of_impact - 1.0).abs() < eps,
            "expected TOI ≈ 1.0, got {}",
            hit.time_of_impact
        );
        let normal_err = (hit.normal - Vec3::Y).length();
        assert!(
            normal_err < eps,
            "expected contact normal ≈ (0, 1, 0), got ({}, {}, {})",
            hit.normal.x,
            hit.normal.y,
            hit.normal.z
        );
    }

    #[test]
    fn glam_shape_adapters_preserve_toi_and_normal() {
        let floor = floor_world();
        let capsule = CollisionCapsule::new(0.25, 0.5);
        let capsule_hit = floor
            .walls(MovingBody::Player)
            .cast_capsule(
                Vec3::new(0.0, 2.0, 0.0),
                &capsule.parry(),
                Vec3::NEG_Y,
                10.0,
            )
            .expect("engine-native capsule should hit the floor");
        // The capsule begins 2 m above the floor, with its lowest point
        // `half_height + radius` below its origin. The sweep must stop one
        // skin distance before contact. Parry's support-map cast terminates at
        // a relative GJK tolerance of sqrt(10 * f32::EPSILON), so use that
        // solver tolerance around the independently derived geometric TOI.
        let expected_capsule_toi = 2.0 - capsule.half_height - capsule.radius - SKIN_DISTANCE;
        let gjk_tolerance = (10.0 * f32::EPSILON).sqrt() * expected_capsule_toi;
        assert!(
            (capsule_hit.time_of_impact - expected_capsule_toi).abs() <= gjk_tolerance,
            "expected capsule TOI ≈ {expected_capsule_toi}, got {}",
            capsule_hit.time_of_impact
        );
        let capsule_normal_length = capsule_hit.normal.length();
        assert!(
            capsule_hit.normal.is_finite()
                && (capsule_normal_length - 1.0).abs() <= gjk_tolerance
                && capsule_hit.normal.y >= COS_WALKABLE,
            "expected a finite, unit-length walkable floor normal, got ({}, {}, {}) with length {}",
            capsule_hit.normal.x,
            capsule_hit.normal.y,
            capsule_hit.normal.z,
            capsule_normal_length
        );

        let sphere_hit = cast_sphere_exact(
            &wall_world(1.0),
            Vec3::ZERO,
            0.1,
            Vec3::X,
            10.0,
            StopRule::Shots,
        )
        .expect("engine-native sphere should hit the wall");
        assert!((sphere_hit.time_of_impact - 0.9).abs() < 1.0e-5);
        assert!((sphere_hit.normal.abs() - Vec3::X).length() < 1.0e-5);
    }

    // parry's trimesh traversal excludes a hit exactly at the query limit;
    // engine casts are inclusive so a projectile reaching a wall exactly at the
    // end of its tick range hits it there.
    #[test]
    fn casts_include_a_hit_exactly_at_max_toi() {
        let wall = wall_world(1.0);
        let origin = Vec3::new(0.0, 0.3, -0.2);

        let ray = cast_ray(&wall, origin, Vec3::X, 1.0).expect("ray reaches the wall at its limit");
        assert_eq!(ray.time_of_impact, 1.0);
        let sphere = cast_sphere_exact(&wall, origin, 0.0, Vec3::X, 1.0, StopRule::Shots)
            .expect("zero-radius sphere reaches the wall at its limit");
        assert_eq!(sphere.time_of_impact, 1.0);
        assert!(cast_ray(&wall, origin, Vec3::X, 1.0f32.next_down()).is_none());
    }

    #[test]
    fn line_of_sight_blocks_only_static_world_hits_before_the_aim_point() {
        let wall = wall_world(1.0);
        let eye = Vec3::new(0.0, 0.0, 0.0);
        let aim = Vec3::new(2.0, 0.0, 0.0);

        assert!(
            !line_of_sight(eye, aim, &wall, StopRule::Sight),
            "a static wall before the aim point blocks sight"
        );
        assert!(
            line_of_sight(eye, aim, &CollisionWorld::new(), StopRule::Sight),
            "the empty static world leaves sight clear"
        );
        assert!(
            !line_of_sight(eye, eye, &wall, StopRule::Sight),
            "a zero-length sightline is never considered clear"
        );
    }
}
