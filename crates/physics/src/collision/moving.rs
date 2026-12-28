//! Combined static-world plus kinematic-mover collision queries.
//!
//! This is deliberately hand-rolled over parry free functions. There is no
//! scene/query pipeline here: callers provide the static world, active mover
//! colliders, and a pose source for the mover transform at the query tick.

use glam::{Quat, Vec3};
use parry3d::math::Pose;
use parry3d::query::{Ray, RayCast, RayIntersection, ShapeCastHit, ShapeCastOptions, contact};
use parry3d::shape::{Capsule as ParryCapsule, TriMesh};

use super::skin_cast::cast_shapes_skin;
use super::surfaces::TrianglePasses;
use super::{
    BodyWalls, COS_WALKABLE, CollisionCapsule, CollisionMeshError, CollisionWorld, MovingBody,
    SKIN_DISTANCE, StopRule, cast_ray_parry, inclusive_query_limit, within_limit,
};
use postretro_entities::Transform;
use postretro_level_format::kinematic_geometry::{KinematicFaceMeta, face_index_ranges};
use postretro_level_format::surface_class::TextureSurface;

const HIT_TOI_TIE_EPSILON: f32 = 1.0e-5;
const MAX_ROTATION_SWEEP_STEP_RAD: f32 = 5.0_f32.to_radians();
const MIN_ROTATION_SWEEP_STEP_RAD: f32 = 0.5_f32.to_radians();
const MAX_ROTATION_SWEEP_STEPS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionSource {
    Static,
    /// An invisible blocking volume, which only a body it stops can hit.
    Volume,
    Mover(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactClassification {
    Floor,
    Wall,
    Ceiling,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombinedCastHit {
    pub time_of_impact: f32,
    pub normal: Vec3,
    /// Read through [`CombinedCastHit::source`]. Shot and sight consumers treat
    /// a mover contact as a world contact and never branch on it.
    pub(crate) source: CollisionSource,
    pub(crate) mover_id: Option<u32>,
    /// The mover triangle a ray met; `None` for a swept shape.
    pub(super) mover_triangle: Option<u32>,
    pub(crate) mover_linear_velocity: Vec3,
    pub(crate) mover_tick_delta: Vec3,
    pub(crate) mover_tick_dt: f32,
    pub(crate) classification: ContactClassification,
}

impl CombinedCastHit {
    /// Whether the hit came from static geometry or from a mover at its pose.
    /// Not exact at a flush seam: on a time-of-impact tie a static wall beats a
    /// mover, but a mover floor beats static, so a coplanar contact can report
    /// either surface.
    pub fn source(&self) -> CollisionSource {
        self.source
    }

    /// [`CombinedCastHit::source`] is a mover; the same tie caveat holds.
    pub fn is_mover(&self) -> bool {
        matches!(self.source, CollisionSource::Mover(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoverPose {
    pub transform: Transform,
    pub linear_velocity: Vec3,
    pub tick_delta: Vec3,
    pub angular_velocity: Vec3,
    pub tick_rotation_delta: Quat,
    pub carry_yaw: bool,
    pub tick_dt: f32,
}

impl MoverPose {
    /// The same pose standing still: no travel or turn this tick, so nothing
    /// it carries moves with it.
    pub fn at_rest(self) -> Self {
        Self {
            linear_velocity: Vec3::ZERO,
            tick_delta: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            tick_rotation_delta: Quat::IDENTITY,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoverTranslationLeg {
    pub(crate) start: Vec3,
    pub(crate) end: Vec3,
    /// Inclusive tick-time interval traversed by this leg. Rotation advances
    /// across the whole tick, including waits between linear legs.
    pub(crate) start_tick_fraction: f32,
    pub(crate) end_tick_fraction: f32,
}

pub trait MoverPoseSource {
    fn pose(&self, mover_id: u32) -> Option<MoverPose>;

    /// Ordered linear legs actually traversed during this tick. A mover can
    /// cross multiple waypoints and finish with a small or zero net delta, so
    /// policy collision must not infer the path from the final pose alone.
    fn translation_legs(&self, _mover_id: u32) -> Option<&[MoverTranslationLeg]> {
        None
    }

    /// Tick-local provenance for movers whose net pose delta is zero after
    /// crossing one or more path termini. Ordinary pose sources need no
    /// override; the fixed-tick mover table records these arrivals explicitly.
    fn had_endpoint_arrival(&self, _mover_id: u32) -> bool {
        false
    }
}

#[derive(Debug, Default)]
pub struct EmptyMoverPoseSource;

impl MoverPoseSource for EmptyMoverPoseSource {
    fn pose(&self, _mover_id: u32) -> Option<MoverPose> {
        None
    }
}

pub static EMPTY_MOVER_POSES: EmptyMoverPoseSource = EmptyMoverPoseSource;

#[derive(Clone, Copy)]
pub struct CombinedCollisionWorld<'a> {
    pub static_world: &'a CollisionWorld,
    pub movers: &'a [MoverCollider],
    pub poses: &'a dyn MoverPoseSource,
    /// Whose body the queries through this world move. The shot and sight
    /// queries ignore it: they serve no body.
    pub body: MovingBody,
}

impl<'a> CombinedCollisionWorld<'a> {
    pub fn new(
        static_world: &'a CollisionWorld,
        movers: &'a [MoverCollider],
        poses: &'a dyn MoverPoseSource,
        body: MovingBody,
    ) -> Self {
        Self {
            static_world,
            movers,
            poses,
            body,
        }
    }

    pub fn static_only(static_world: &'a CollisionWorld, body: MovingBody) -> Self {
        Self::new(static_world, &[], &EMPTY_MOVER_POSES, body)
    }

    /// The same world as another kind of body meets it.
    pub fn for_body(self, body: MovingBody) -> Self {
        Self { body, ..self }
    }

    /// What stands still in this world and stops its body.
    pub fn walls(&self) -> BodyWalls<'a> {
        self.static_world.walls(self.body)
    }

    /// Whether some surface, static or on a mover, stops only one of shots and
    /// sight. Where none does, a line's [`StopRule::Sight`] verdict is its
    /// [`StopRule::Shots`] verdict too, and a caller holding one need not cast
    /// for the other. Each collider settled its answer when it was built, so
    /// this reads one flag a mover, wherever the mover stands.
    pub fn shots_and_sight_differ(&self) -> bool {
        self.static_world.shots_and_sight_differ()
            || self
                .movers
                .iter()
                .any(|mover| mover.passes.shots_and_sight_differ())
    }
}

#[derive(Debug)]
pub struct MoverCollider {
    pub(crate) mover_id: u32,
    pub(super) local_mesh: TriMesh,
    /// Farthest vertex from the mover origin: the radius rotation sweeps about.
    local_radius: f32,
    /// Mesh-centred bounding sphere for the query broad phase. The authored
    /// origin can sit far from the geometry, so `local_radius` is too loose here.
    bound_center: Vec3,
    bound_radius: f32,
    /// What shots and sight pass. Movement reads none of it: every triangle
    /// stops a body.
    pub(super) passes: TrianglePasses,
    /// The texture each triangle wears, as an index into the level's names.
    /// Presentation alone reads it. Shorter than the mesh where no face wears
    /// the rest.
    triangle_textures: Vec<Option<u16>>,
}

impl MoverCollider {
    /// Build a mover collider from mover-local triangles. The PRL
    /// KinematicGeometry decoder already rejects empty geometry and
    /// out-of-range indices; this reports what parry itself refuses.
    pub fn from_local_triangles(
        mover_id: u32,
        vertices: &[Vec3],
        triangles: &[[u32; 3]],
    ) -> Result<Self, CollisionMeshError> {
        if vertices.is_empty() || triangles.is_empty() {
            return Err(CollisionMeshError::Empty);
        }
        let local_radius = vertices
            .iter()
            .map(|vertex| vertex.length())
            .fold(0.0_f32, f32::max);
        let (min, max) = vertices.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), vertex| (min.min(*vertex), max.max(*vertex)),
        );
        let bound_center = (min + max) * 0.5;
        let bound_radius = vertices
            .iter()
            .map(|vertex| vertex.distance(bound_center))
            .fold(0.0_f32, f32::max);
        let local_mesh = TriMesh::new(vertices.to_vec(), triangles.to_vec())
            .map_err(CollisionMeshError::from_parry)?;
        Ok(Self {
            mover_id,
            local_mesh,
            local_radius,
            bound_center,
            bound_radius,
            passes: TrianglePasses::default(),
            triangle_textures: Vec::new(),
        })
    }

    /// Give each triangle the texture its face wears, with that texture's shot
    /// and sight rules; `surface_of` looks one up by index. `faces` are the
    /// mover's, in the order of its triangle fans. Without this every triangle
    /// is untextured and stops every query.
    pub fn with_face_surfaces(
        self,
        faces: &[KinematicFaceMeta],
        surface_of: impl Fn(u32) -> TextureSurface,
    ) -> Self {
        let indices = self.local_mesh.indices().as_flattened();
        let passes =
            TrianglePasses::of_mover(indices, faces, |face| surface_of(face.texture_index));
        let mut triangle_textures = Vec::with_capacity(indices.len() / 3);
        for (face, range) in face_index_ranges(indices, faces) {
            let texture = u16::try_from(face.texture_index)
                .ok()
                .filter(|_| surface_of(face.texture_index) != TextureSurface::Sky);
            triangle_textures.resize(range.end / 3, texture);
        }
        Self {
            passes,
            triangle_textures,
            ..self
        }
    }

    /// The texture `triangle` wears, as an index into the level's names. `None`
    /// on the sky, which is no surface.
    pub(super) fn texture_of(&self, triangle: u32) -> Option<u16> {
        self.triangle_textures
            .get(triangle as usize)
            .copied()
            .flatten()
    }

    /// The first triangle `rule` stops `ray` at, with the mover at `pose`: the
    /// hit's `subshape`.
    pub(super) fn cast_ray(
        &self,
        pose: &Pose,
        ray: &Ray,
        max_toi: f32,
        rule: StopRule,
    ) -> Option<RayIntersection> {
        let mesh = &self.local_mesh;
        let limit = inclusive_query_limit(max_toi);
        let hit = match self.passes.stopping_mesh(mesh, rule) {
            Some(stopping) => stopping.cast_ray(pose, ray, limit),
            None => mesh.cast_ray_and_get_normal(pose, ray, limit, true),
        };
        hit.filter(|hit| within_limit(hit.time_of_impact, max_toi))
    }

    /// Whether every side of the brush `triangle` bounds stops shots.
    #[cfg(any(test, feature = "test-support"))]
    pub fn brush_stops_shots(&self, triangle: u32) -> bool {
        self.passes.brush_stops_shots(triangle)
    }

    /// Farthest collider point from the mover origin: no rotation about the
    /// origin carries any point further.
    pub fn reach(&self) -> f32 {
        self.local_radius
    }

    pub fn mover_id(&self) -> u32 {
        self.mover_id
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MoverPenetration {
    pub(crate) mover_id: u32,
    pub(crate) normal: Vec3,
    pub(crate) depth: f32,
}

/// Sweep a capsule against movers alone, stopping `target_distance` from
/// surfaces.
pub(crate) fn cast_capsule_against_movers(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    pos: Vec3,
    capsule: &ParryCapsule,
    dir: Vec3,
    max_toi: f32,
    target_distance: f32,
) -> Option<CombinedCastHit> {
    cast_capsule_movers_targeted::<true>(movers, poses, pos, capsule, dir, max_toi, target_distance)
}

fn cast_capsule_movers_targeted<const BROAD_PHASE: bool>(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    pos: Vec3,
    capsule: &ParryCapsule,
    dir: Vec3,
    max_toi: f32,
    target_distance: f32,
) -> Option<CombinedCastHit> {
    let mut nearest = None;
    let (capsule_center, capsule_radius) = capsule_bounding_sphere(capsule);
    let sweep_start = pos + capsule_center;
    let sweep_motion = dir * max_toi;

    for mover in movers {
        let Some(pose) = poses.pose(mover.mover_id) else {
            continue;
        };
        let mover_pose = transform_pose(pose.transform);
        if BROAD_PHASE
            && !mover_bound_may_reach_segment(
                mover,
                &mover_pose,
                sweep_start,
                sweep_motion,
                capsule_radius + target_distance,
            )
        {
            continue;
        }
        let options = ShapeCastOptions {
            max_time_of_impact: inclusive_query_limit(max_toi),
            target_distance,
            stop_at_penetration: false,
            ..Default::default()
        };
        let hit = cast_shapes_skin(
            &Pose::from_translation(pos),
            dir,
            capsule,
            &mover_pose,
            Vec3::ZERO,
            &mover.local_mesh,
            options,
        )
        .filter(|hit| within_limit(hit.time_of_impact, max_toi))
        .map(|hit| mover_shape_hit(hit, &mover_pose, mover.mover_id, pose));
        choose_nearest(&mut nearest, hit);
    }

    nearest
}

/// Cast a ray against static geometry and every mover at its pose; the nearest
/// contact wins. `rule` names the surfaces that stop it, on either.
pub fn cast_ray_combined(
    static_world: &CollisionWorld,
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    origin: Vec3,
    dir: Vec3,
    max_toi: f32,
    rule: StopRule,
) -> Option<CombinedCastHit> {
    cast_ray_combined_with::<true>(static_world, movers, poses, origin, dir, max_toi, rule)
}

fn cast_ray_combined_with<const BROAD_PHASE: bool>(
    static_world: &CollisionWorld,
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    origin: Vec3,
    dir: Vec3,
    max_toi: f32,
    rule: StopRule,
) -> Option<CombinedCastHit> {
    let mut nearest = cast_ray_parry(static_world, origin, dir, max_toi, rule)
        .map(|hit| static_ray_hit(hit, CollisionSource::Static));
    choose_nearest(
        &mut nearest,
        cast_ray_movers_with::<BROAD_PHASE>(movers, poses, origin, dir, max_toi, rule),
    );
    nearest
}

/// A body's ray against movers alone: every face stops it, see-through or not.
pub(super) fn cast_ray_against_movers(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    origin: Vec3,
    dir: Vec3,
    max_toi: f32,
) -> Option<CombinedCastHit> {
    cast_ray_movers_with::<true>(movers, poses, origin, dir, max_toi, StopRule::EveryClass)
}

pub(super) fn cast_ray_movers_with<const BROAD_PHASE: bool>(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    origin: Vec3,
    dir: Vec3,
    max_toi: f32,
    rule: StopRule,
) -> Option<CombinedCastHit> {
    let mut nearest = None;
    let ray = Ray::new(origin, dir);
    let ray_motion = dir * max_toi;

    for mover in movers {
        let Some(pose) = poses.pose(mover.mover_id) else {
            continue;
        };
        let mover_pose = transform_pose(pose.transform);
        if BROAD_PHASE
            && !mover_bound_may_reach_segment(mover, &mover_pose, origin, ray_motion, 0.0)
        {
            continue;
        }
        let hit = mover
            .cast_ray(&mover_pose, &ray, max_toi, rule)
            .map(|hit| mover_ray_hit(hit, mover.mover_id, pose));
        choose_nearest(&mut nearest, hit);
    }

    nearest
}

pub(crate) fn deepest_mover_penetration(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    pos: Vec3,
    capsule: &ParryCapsule,
) -> Option<MoverPenetration> {
    deepest_mover_penetration_with::<true>(movers, poses, pos, capsule)
}

fn deepest_mover_penetration_with<const BROAD_PHASE: bool>(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    pos: Vec3,
    capsule: &ParryCapsule,
) -> Option<MoverPenetration> {
    let capsule_pose = Pose::from_translation(pos);
    let mut deepest: Option<MoverPenetration> = None;
    let (capsule_center, capsule_radius) = capsule_bounding_sphere(capsule);
    let capsule_center = pos + capsule_center;

    for mover in movers {
        let Some(pose) = poses.pose(mover.mover_id) else {
            continue;
        };
        let mover_pose = transform_pose(pose.transform);
        if BROAD_PHASE
            && !mover_bound_may_reach_segment(
                mover,
                &mover_pose,
                capsule_center,
                Vec3::ZERO,
                capsule_radius + SKIN_DISTANCE,
            )
        {
            continue;
        }
        let Ok(Some(contact)) = contact(
            &capsule_pose,
            capsule,
            &mover_pose,
            &mover.local_mesh,
            SKIN_DISTANCE,
        ) else {
            continue;
        };
        if contact.dist > 0.0 {
            continue;
        }
        let normal = -contact.normal1;
        let depth = -contact.dist + SKIN_DISTANCE;
        if deepest.as_ref().is_none_or(|current| depth > current.depth) {
            deepest = Some(MoverPenetration {
                mover_id: mover.mover_id,
                normal,
                depth,
            });
        }
    }

    deepest
}

/// Whether a capsule at `position` overlaps `mover` as posed, or sits inside it.
pub fn capsule_overlaps_mover(
    mover: &MoverCollider,
    poses: &(impl MoverPoseSource + ?Sized),
    position: Vec3,
    capsule: CollisionCapsule,
) -> bool {
    let mover = std::slice::from_ref(mover);
    deepest_mover_penetration(mover, poses, position, &capsule.parry()).is_some()
        || point_inside_mover(mover, poses, position)
}

/// Whether `point` lies inside any mover's closed hull at its current pose,
/// whatever the hull wears: a body is inside a gate that shots pass. Shots ask
/// [`super::shot_queries::mover_enclosing_point`] instead. Contact queries see
/// only triangles, so a shape wholly inside a hull reports none. Uses the
/// generalized winding number (summed signed solid angles, Van Oosterom–Strackee):
/// about ±1 inside a closed mesh of either winding, 0 outside, and free of the
/// edge and vertex degeneracies of ray parity. A point on a surface is
/// undefined, so callers ask only after contact came back clear.
/// Movers whose bounding sphere cannot reach the point are skipped;
/// allocation-free.
pub(crate) fn point_inside_mover(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    point: Vec3,
) -> bool {
    if !point.is_finite() {
        return false;
    }
    movers.iter().any(|mover| {
        let Some(pose) = poses.pose(mover.mover_id) else {
            return false;
        };
        point_inside_posed_mover(mover, &transform_pose(pose.transform), point)
    })
}

/// [`point_inside_mover`] for one mover at an already-built pose. The same
/// caveat holds: a point on the surface is undefined.
pub(super) fn point_inside_posed_mover(
    mover: &MoverCollider,
    mover_pose: &Pose,
    point: Vec3,
) -> bool {
    triangles_enclose_point(mover, mover_pose, mover.local_mesh.indices(), point)
}

/// Whether `triangles`, closed brushes of `mover`'s own mesh, enclose `point`,
/// by the winding number [`point_inside_mover`] describes.
pub(super) fn triangles_enclose_point<'a>(
    mover: &MoverCollider,
    mover_pose: &Pose,
    triangles: impl IntoIterator<Item = &'a [u32; 3]>,
    point: Vec3,
) -> bool {
    if !mover_bound_may_reach_segment(mover, mover_pose, point, Vec3::ZERO, 0.0) {
        return false;
    }
    let local = mover_pose.inverse_transform_point(point).as_dvec3();
    let vertices = mover.local_mesh.vertices();
    let mut solid_angle = 0.0_f64;
    for triangle in triangles {
        let [a, b, c] = triangle.map(|index| vertices[index as usize].as_dvec3() - local);
        let (la, lb, lc) = (a.length(), b.length(), c.length());
        let numerator = a.dot(b.cross(c));
        let denominator = la * lb * lc + a.dot(b) * lc + a.dot(c) * lb + b.dot(c) * la;
        solid_angle += 2.0 * numerator.atan2(denominator);
    }
    (solid_angle / (4.0 * std::f64::consts::PI)).abs() > 0.5
}

pub(crate) fn deepest_mover_push_penetration(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    pos: Vec3,
    capsule: &ParryCapsule,
) -> Option<MoverPenetration> {
    deepest_mover_push_penetration_inner::<true>(movers, poses, pos, capsule, None)
}

pub(crate) fn deepest_mover_push_penetration_excluding_swept(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    pos: Vec3,
    capsule: &ParryCapsule,
    excluded_mover_id: u32,
) -> Option<MoverPenetration> {
    deepest_mover_push_penetration_inner::<true>(
        movers,
        poses,
        pos,
        capsule,
        Some(excluded_mover_id),
    )
}

fn deepest_mover_push_penetration_inner<const BROAD_PHASE: bool>(
    movers: &[MoverCollider],
    poses: &(impl MoverPoseSource + ?Sized),
    pos: Vec3,
    capsule: &ParryCapsule,
    excluded_swept_mover_id: Option<u32>,
) -> Option<MoverPenetration> {
    let capsule_pose = Pose::from_translation(pos);
    let mut deepest = deepest_mover_penetration_with::<BROAD_PHASE>(movers, poses, pos, capsule);

    for mover in movers {
        if excluded_swept_mover_id == Some(mover.mover_id) {
            continue;
        }
        let Some(pose) = poses.pose(mover.mover_id) else {
            continue;
        };
        let delta = pose.tick_delta;
        if !delta.is_finite() {
            continue;
        }
        let has_translation = delta.length_squared() > f32::EPSILON * f32::EPSILON;
        let has_rotation = tick_rotation_angle(pose) > f32::EPSILON;
        if !has_translation && !has_rotation {
            continue;
        }
        if !mover_swept_sphere_may_reach_capsule(mover, pose, pos, capsule) {
            continue;
        }
        sweep_mover_against_capsule(mover, pose, capsule, &capsule_pose, &mut deepest);
    }

    deepest
}

/// Conservative broad phase for the expensive sampled angular sweep. Rotation
/// keeps every mover point inside its origin-centered bounding sphere; expanding
/// the origin's translation segment by the capsule bounding sphere cannot reject
/// a real contact. Non-finite inputs fall through to the narrow phase.
fn mover_swept_sphere_may_reach_capsule(
    mover: &MoverCollider,
    pose: MoverPose,
    capsule_position: Vec3,
    capsule: &ParryCapsule,
) -> bool {
    let scale = pose.transform.scale.abs().max_element();
    let mover_radius = mover.local_radius * scale;
    let (capsule_center_local, capsule_radius) = capsule_bounding_sphere(capsule);
    let capsule_center = capsule_position + capsule_center_local;
    let end = pose.transform.position;
    let start = end - pose.tick_delta;
    if !mover_radius.is_finite()
        || !capsule_radius.is_finite()
        || !capsule_center.is_finite()
        || !start.is_finite()
        || !end.is_finite()
    {
        return true;
    }

    let segment = end - start;
    let segment_len_sq = segment.length_squared();
    let closest = if segment_len_sq > f32::EPSILON {
        let t = ((capsule_center - start).dot(segment) / segment_len_sq).clamp(0.0, 1.0);
        start + segment * t
    } else {
        start
    };
    let reach = mover_radius + capsule_radius + SKIN_DISTANCE;
    capsule_center.distance_squared(closest) <= reach * reach
}

/// Local centre and radius of a sphere enclosing the capsule.
fn capsule_bounding_sphere(capsule: &ParryCapsule) -> (Vec3, f32) {
    let center = capsule.center();
    let radius = capsule
        .segment
        .a
        .distance(center)
        .max(capsule.segment.b.distance(center))
        + capsule.radius;
    (center, radius)
}

/// Absolute slack on the query broad phase, so f32 rounding in the sphere test
/// can never reject a contact parry's narrow phase would report.
const BROAD_PHASE_MARGIN: f32 = 0.01;
/// Slack that grows with coordinate magnitude, for queries far from the origin.
const BROAD_PHASE_RELATIVE_MARGIN: f32 = 1.0e-5;

/// Conservative broad phase ahead of each per-mover narrow phase. The query
/// sweeps a sphere of `query_radius` from `start` along `motion`; the mover's
/// mesh-centred bounding sphere encloses every triangle at any rotation, so a
/// reject can never drop a contact. parry's own BVH root test already rejects
/// far movers, but only after the dispatch and swept-AABB setup this skips.
/// Non-finite inputs, and finite ones that overflow here, fall through to the
/// narrow phase.
pub(super) fn mover_bound_may_reach_segment(
    mover: &MoverCollider,
    mover_pose: &Pose,
    start: Vec3,
    motion: Vec3,
    query_radius: f32,
) -> bool {
    let center = *mover_pose * mover.bound_center;
    let end = start + motion;
    if !center.is_finite() || !start.is_finite() || !end.is_finite() || !query_radius.is_finite() {
        return true;
    }
    let motion_len_sq = motion.length_squared();
    let closest = if motion_len_sq > 0.0 {
        // A huge finite `max_toi` overflows the projection: an infinite length
        // pins `t` to the start, and an infinite dot product makes it NaN,
        // which `clamp` passes through. Either rejects a mover the narrow
        // phase hits.
        let t = (center - start).dot(motion) / motion_len_sq;
        if !motion_len_sq.is_finite() || !t.is_finite() {
            return true;
        }
        start + motion * t.clamp(0.0, 1.0)
    } else {
        start
    };
    // Rounding scales with every coordinate the narrow phase touches: the
    // query, the mover translation, and mesh vertices authored far from the
    // mover origin.
    let magnitude = center
        .abs()
        .max_element()
        .max(start.abs().max_element())
        .max(end.abs().max_element())
        .max(mover_pose.translation.abs().max_element())
        .max(mover.bound_center.abs().max_element() + mover.bound_radius);
    let reach = mover.bound_radius
        + query_radius
        + BROAD_PHASE_MARGIN
        + magnitude * BROAD_PHASE_RELATIVE_MARGIN;
    center.distance_squared(closest) <= reach * reach
}

fn sweep_mover_against_capsule(
    mover: &MoverCollider,
    pose: MoverPose,
    capsule: &ParryCapsule,
    capsule_pose: &Pose,
    deepest: &mut Option<MoverPenetration>,
) {
    let steps = rotation_sweep_steps(mover, pose, capsule.radius);
    let final_pose = transform_pose(pose.transform);
    let options = ShapeCastOptions {
        max_time_of_impact: inclusive_query_limit(1.0),
        target_distance: SKIN_DISTANCE,
        stop_at_penetration: false,
        ..Default::default()
    };

    for step in 0..steps {
        let start_t = step as f32 / steps as f32;
        let end_t = (step + 1) as f32 / steps as f32;
        let start_transform = mover_sweep_transform(pose, start_t);
        let end_transform = mover_sweep_transform(pose, end_t);
        let start_pose = transform_pose(start_transform);
        let segment_delta = end_transform.position - start_transform.position;

        if let Some(hit) = cast_shapes_skin(
            &start_pose,
            segment_delta,
            &mover.local_mesh,
            capsule_pose,
            Vec3::ZERO,
            capsule,
            options,
        ) && hit.time_of_impact.is_finite()
            && (0.0..=1.0).contains(&hit.time_of_impact)
        {
            let hit_t = start_t + (end_t - start_t) * hit.time_of_impact;
            let hit_pose = transform_pose(mover_sweep_transform(pose, hit_t));
            // Shape-cast witnesses are local to their shape; carry the mover's
            // contact point into the world at the hit pose.
            let remaining_motion =
                surface_motion_to_final(hit_pose, final_pose, hit_pose * hit.witness1);
            let normal =
                swept_push_normal(hit.transform1_by(&start_pose).normal1, remaining_motion);
            let remaining = (1.0 - hit_t).max(0.0);
            let translation_fallback = pose.tick_delta.length() * remaining;
            record_swept_push(
                deepest,
                mover.mover_id,
                normal,
                remaining_motion,
                translation_fallback,
                0.0,
            );
        }

        // A linear shape cast cannot express angular velocity. Sample each
        // reconstructed orientation and carry the contacted material point to
        // the final pose so a rotating face that crosses and ends clear still
        // produces the displace-only push.
        let Ok(Some(sample_contact)) = contact(
            capsule_pose,
            capsule,
            &start_pose,
            &mover.local_mesh,
            SKIN_DISTANCE,
        ) else {
            continue;
        };
        if sample_contact.dist > 0.0 {
            continue;
        }
        let remaining_motion =
            surface_motion_to_final(start_pose, final_pose, sample_contact.point2);
        let normal = swept_push_normal(-sample_contact.normal1, remaining_motion);
        record_swept_push(
            deepest,
            mover.mover_id,
            normal,
            remaining_motion,
            pose.tick_delta.length() * (1.0 - start_t),
            -sample_contact.dist,
        );
    }
}

fn rotation_sweep_steps(mover: &MoverCollider, pose: MoverPose, capsule_radius: f32) -> usize {
    let angle = tick_rotation_angle(pose);
    if angle <= f32::EPSILON {
        return 1;
    }
    let arc_budget = (capsule_radius * 0.5).max(SKIN_DISTANCE);
    let step_angle = if mover.local_radius > f32::EPSILON {
        (arc_budget / mover.local_radius)
            .clamp(MIN_ROTATION_SWEEP_STEP_RAD, MAX_ROTATION_SWEEP_STEP_RAD)
    } else {
        MAX_ROTATION_SWEEP_STEP_RAD
    };
    ((angle / step_angle).ceil() as usize).clamp(1, MAX_ROTATION_SWEEP_STEPS)
}

fn mover_sweep_transform(pose: MoverPose, t: f32) -> Transform {
    let end_rotation = normalized_rotation(pose.transform.rotation);
    let rotation = if let Some((axis, angle)) = authored_tick_rotation(pose) {
        let start_rotation =
            normalized_rotation(Quat::from_axis_angle(axis, -angle) * end_rotation);
        normalized_rotation(Quat::from_axis_angle(axis, angle * t) * start_rotation)
    } else {
        let start_rotation = normalized_rotation(
            normalized_rotation(pose.tick_rotation_delta).conjugate() * end_rotation,
        );
        start_rotation.slerp(end_rotation, t)
    };
    Transform {
        position: pose.transform.position - pose.tick_delta * (1.0 - t),
        rotation,
        scale: pose.transform.scale,
    }
}

/// Reframe a full-tick mover pose onto one ordered translation leg while
/// preserving the genuine angular interval that coincided with that leg.
pub fn mover_pose_for_translation_leg(pose: MoverPose, leg: MoverTranslationLeg) -> MoverPose {
    let start_fraction = leg.start_tick_fraction.clamp(0.0, 1.0);
    let end_fraction = leg.end_tick_fraction.clamp(start_fraction, 1.0);
    let duration_fraction = end_fraction - start_fraction;
    let start_rotation = mover_sweep_transform(pose, start_fraction).rotation;
    let end_rotation = mover_sweep_transform(pose, end_fraction).rotation;
    let tick_dt = pose.tick_dt * duration_fraction;
    let tick_delta = leg.end - leg.start;

    MoverPose {
        transform: Transform {
            position: leg.end,
            rotation: end_rotation,
            scale: pose.transform.scale,
        },
        linear_velocity: if tick_dt.is_finite() && tick_dt > 0.0 {
            tick_delta / tick_dt
        } else {
            Vec3::ZERO
        },
        tick_delta,
        angular_velocity: pose.angular_velocity,
        tick_rotation_delta: normalized_rotation(end_rotation * start_rotation.conjugate()),
        carry_yaw: pose.carry_yaw,
        tick_dt,
    }
}

fn tick_rotation_angle(pose: MoverPose) -> f32 {
    authored_tick_rotation(pose).map_or_else(
        || {
            let rotation = normalized_rotation(pose.tick_rotation_delta);
            2.0 * rotation.w.abs().clamp(0.0, 1.0).acos()
        },
        |(_, angle)| angle,
    )
}

fn authored_tick_rotation(pose: MoverPose) -> Option<(Vec3, f32)> {
    if !pose.tick_dt.is_finite() || pose.tick_dt <= 0.0 || !pose.angular_velocity.is_finite() {
        return None;
    }
    let angular_speed = pose.angular_velocity.length();
    if !angular_speed.is_finite() || angular_speed <= f32::EPSILON {
        return None;
    }
    let angle = angular_speed * pose.tick_dt;
    if !angle.is_finite() || angle <= f32::EPSILON {
        return None;
    }
    Some((pose.angular_velocity / angular_speed, angle))
}

fn normalized_rotation(rotation: Quat) -> Quat {
    if rotation.is_finite() && rotation.length_squared() > 1.0e-12 {
        rotation.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn surface_motion_to_final(sample_pose: Pose, final_pose: Pose, world_point: Vec3) -> Vec3 {
    let local_point = sample_pose.inverse_transform_point(world_point);
    final_pose.transform_point(local_point) - world_point
}

fn record_swept_push(
    deepest: &mut Option<MoverPenetration>,
    mover_id: u32,
    normal: Vec3,
    remaining_motion: Vec3,
    translation_fallback: f32,
    penetration_depth: f32,
) {
    if !normal.is_finite() || normal.length_squared() <= 0.0 {
        return;
    }
    let projected_motion = remaining_motion.dot(normal).max(0.0);
    let motion_depth = if projected_motion > f32::EPSILON {
        projected_motion
    } else {
        remaining_motion.length().max(translation_fallback)
    };
    let depth = motion_depth + penetration_depth.max(0.0) + SKIN_DISTANCE;
    if !depth.is_finite() {
        return;
    }
    if deepest.as_ref().is_none_or(|current| depth > current.depth) {
        *deepest = Some(MoverPenetration {
            mover_id,
            normal,
            depth,
        });
    }
}

pub(super) fn choose_nearest(
    nearest: &mut Option<CombinedCastHit>,
    candidate: Option<CombinedCastHit>,
) {
    let Some(candidate) = candidate else {
        return;
    };
    if nearest
        .as_ref()
        .is_none_or(|current| should_replace_hit(current, &candidate))
    {
        *nearest = Some(candidate);
    }
}

fn should_replace_hit(current: &CombinedCastHit, candidate: &CombinedCastHit) -> bool {
    if candidate.time_of_impact < current.time_of_impact - HIT_TOI_TIE_EPSILON {
        return true;
    }
    if (candidate.time_of_impact - current.time_of_impact).abs() <= HIT_TOI_TIE_EPSILON {
        return hit_tie_prefers(candidate, current);
    }
    false
}

fn hit_tie_prefers(candidate: &CombinedCastHit, current: &CombinedCastHit) -> bool {
    let candidate_mover_floor = matches!(candidate.source, CollisionSource::Mover(_))
        && candidate.classification == ContactClassification::Floor;
    let current_mover_floor = matches!(current.source, CollisionSource::Mover(_))
        && current.classification == ContactClassification::Floor;
    candidate_mover_floor && !current_mover_floor
}

pub(super) fn static_shape_hit(hit: ShapeCastHit, source: CollisionSource) -> CombinedCastHit {
    hit_from_parts(hit.time_of_impact, hit.normal2, source, None)
}

/// `hit.normal2` is local to the mover; `mover_pose` rotates it into the world.
pub(super) fn mover_shape_hit(
    hit: ShapeCastHit,
    mover_pose: &Pose,
    mover_id: u32,
    pose: MoverPose,
) -> CombinedCastHit {
    hit_from_parts(
        hit.time_of_impact,
        mover_pose.rotation * hit.normal2,
        CollisionSource::Mover(mover_id),
        Some(pose),
    )
}

pub(super) fn static_ray_hit(hit: RayIntersection, source: CollisionSource) -> CombinedCastHit {
    hit_from_parts(hit.time_of_impact, hit.normal, source, None)
}

fn mover_ray_hit(hit: RayIntersection, mover_id: u32, pose: MoverPose) -> CombinedCastHit {
    CombinedCastHit {
        mover_triangle: Some(hit.subshape),
        ..hit_from_parts(
            hit.time_of_impact,
            hit.normal,
            CollisionSource::Mover(mover_id),
            Some(pose),
        )
    }
}

fn hit_from_parts(
    time_of_impact: f32,
    normal: Vec3,
    source: CollisionSource,
    pose: Option<MoverPose>,
) -> CombinedCastHit {
    let mover_id = match source {
        CollisionSource::Static | CollisionSource::Volume => None,
        CollisionSource::Mover(id) => Some(id),
    };
    CombinedCastHit {
        time_of_impact,
        normal,
        source,
        mover_id,
        mover_triangle: None,
        mover_linear_velocity: pose.map_or(Vec3::ZERO, |pose| pose.linear_velocity),
        mover_tick_delta: pose.map_or(Vec3::ZERO, |pose| pose.tick_delta),
        mover_tick_dt: pose.map_or(0.0, |pose| pose.tick_dt),
        classification: classify_contact(normal),
    }
}

fn classify_contact(normal: Vec3) -> ContactClassification {
    if normal.y >= COS_WALKABLE {
        ContactClassification::Floor
    } else if normal.y <= -COS_WALKABLE {
        ContactClassification::Ceiling
    } else {
        ContactClassification::Wall
    }
}

pub(super) fn transform_pose(transform: Transform) -> Pose {
    debug_assert!(
        (transform.scale - Vec3::ONE).length_squared() < 1.0e-6,
        "kinematic mover collision ignores non-unit Transform.scale"
    );
    Pose::from_parts(transform.position, normalized_rotation(transform.rotation))
}

fn swept_push_normal(normal: Vec3, delta: Vec3) -> Vec3 {
    let mut normal = normal;
    if !normal.is_finite() || normal.length_squared() <= 1.0e-8 {
        normal = delta.normalize_or_zero();
    }
    if normal.dot(delta) < 0.0 {
        normal = -normal;
    }
    normal.normalize_or_zero()
}

#[cfg(test)]
#[path = "moving_broad_phase_tests.rs"]
mod broad_phase_tests;

#[cfg(test)]
#[path = "mover_surface_tests.rs"]
mod surface_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    const EPS: f32 = 1.0e-5;

    #[derive(Default)]
    struct TestPoseSource {
        poses: std::collections::HashMap<u32, MoverPose>,
    }

    impl TestPoseSource {
        fn insert(&mut self, mover_id: u32, position: Vec3, velocity: Vec3, delta: Vec3) {
            self.insert_pose(
                mover_id,
                Transform {
                    position,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                velocity,
                delta,
                Quat::IDENTITY,
            );
        }

        fn insert_pose(
            &mut self,
            mover_id: u32,
            transform: Transform,
            velocity: Vec3,
            delta: Vec3,
            tick_rotation_delta: Quat,
        ) {
            self.poses.insert(
                mover_id,
                MoverPose {
                    transform,
                    linear_velocity: velocity,
                    tick_delta: delta,
                    angular_velocity: Vec3::ZERO,
                    tick_rotation_delta,
                    carry_yaw: false,
                    tick_dt: 0.1,
                },
            );
        }

        #[allow(clippy::too_many_arguments)]
        fn insert_rotating_pose(
            &mut self,
            mover_id: u32,
            transform: Transform,
            velocity: Vec3,
            delta: Vec3,
            angular_velocity: Vec3,
            tick_rotation_delta: Quat,
            tick_dt: f32,
        ) {
            self.poses.insert(
                mover_id,
                MoverPose {
                    transform,
                    linear_velocity: velocity,
                    tick_delta: delta,
                    angular_velocity,
                    tick_rotation_delta,
                    carry_yaw: false,
                    tick_dt,
                },
            );
        }
    }

    impl MoverPoseSource for TestPoseSource {
        fn pose(&self, mover_id: u32) -> Option<MoverPose> {
            self.poses.get(&mover_id).copied()
        }
    }

    fn floor_world(y: f32) -> CollisionWorld {
        let points = vec![
            Vec3::new(-5.0, y, -5.0),
            Vec3::new(5.0, y, -5.0),
            Vec3::new(5.0, y, 5.0),
            Vec3::new(-5.0, y, 5.0),
        ];
        let triangles = vec![[0u32, 1, 2], [0, 2, 3]];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    fn local_floor_collider(mover_id: u32) -> MoverCollider {
        MoverCollider::from_local_triangles(
            mover_id,
            &[
                Vec3::new(-1.0, 0.0, -1.0),
                Vec3::new(1.0, 0.0, -1.0),
                Vec3::new(1.0, 0.0, 1.0),
                Vec3::new(-1.0, 0.0, 1.0),
            ],
            &[[0, 1, 2], [0, 2, 3]],
        )
        .unwrap()
    }

    fn local_wall_collider(mover_id: u32) -> MoverCollider {
        MoverCollider::from_local_triangles(
            mover_id,
            &[
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(0.0, 2.0, -1.0),
                Vec3::new(0.0, 2.0, 1.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            &[[0, 1, 2], [0, 2, 3]],
        )
        .unwrap()
    }

    #[test]
    fn mover_collider_reports_an_empty_mesh_as_an_error() {
        assert_eq!(
            MoverCollider::from_local_triangles(7, &[], &[]).unwrap_err(),
            CollisionMeshError::Empty
        );
        assert_eq!(
            MoverCollider::from_local_triangles(7, &[Vec3::ZERO, Vec3::X, Vec3::Y], &[])
                .unwrap_err(),
            CollisionMeshError::Empty
        );
    }

    fn test_capsule() -> ParryCapsule {
        ParryCapsule::new_y(0.5, 0.25)
    }

    #[test]
    fn combined_ray_without_movers_matches_static_ray() {
        let world = floor_world(0.0);
        let poses = TestPoseSource::default();
        let origin = Vec3::new(0.0, 2.0, 0.0);
        let dir = Vec3::NEG_Y;

        let direct = cast_ray_parry(&world, origin, dir, 10.0, StopRule::EveryClass).unwrap();
        let combined =
            cast_ray_combined(&world, &[], &poses, origin, dir, 10.0, StopRule::EveryClass)
                .unwrap();

        assert_eq!(combined.source, CollisionSource::Static);
        assert!((combined.time_of_impact - direct.time_of_impact).abs() < EPS);
        assert!((combined.normal - direct.normal).length() < EPS);
    }

    #[test]
    fn combined_ray_glam_adapter_preserves_hit_data() {
        let world = floor_world(0.0);
        let poses = TestPoseSource::default();

        let hit = cast_ray_combined(
            &world,
            &[],
            &poses,
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::NEG_Y,
            10.0,
            StopRule::EveryClass,
        )
        .expect("engine-native combined ray should hit the floor");

        assert!((hit.time_of_impact - 2.0).abs() < EPS);
        assert!((hit.normal - Vec3::Y).length() < EPS);
        assert_eq!(hit.source, CollisionSource::Static);
    }

    #[test]
    fn static_line_of_sight_ignores_a_mover_that_blocks_the_combined_ray() {
        let world = CollisionWorld::new();
        let movers = [local_wall_collider(42)];
        let mut poses = TestPoseSource::default();
        poses.insert(42, Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO);
        let eye = Vec3::Y;
        let aim = Vec3::new(2.0, 1.0, 0.0);

        let combined = cast_ray_combined(
            &world,
            &movers,
            &poses,
            eye,
            Vec3::new(1.0, 0.0, 0.0),
            eye.distance(aim),
            StopRule::Sight,
        )
        .expect("the mover blocks the combined ray");
        assert_eq!(combined.source, CollisionSource::Mover(42));
        assert!(
            super::super::line_of_sight(eye, aim, &world, StopRule::Sight),
            "LOS uses static geometry only and must not call the combined query"
        );
    }

    #[test]
    fn combined_capsule_without_movers_matches_static_capsule() {
        let world = floor_world(0.0);
        let poses = TestPoseSource::default();
        let capsule = test_capsule();
        let origin = Vec3::new(0.0, 2.0, 0.0);
        let dir = Vec3::NEG_Y;

        let direct = world
            .walls(MovingBody::Player)
            .cast_capsule(origin, &capsule, dir, 10.0)
            .unwrap();
        let combined = CombinedCollisionWorld::new(&world, &[], &poses, MovingBody::Nobody)
            .cast_capsule(origin, &capsule, dir, 10.0)
            .unwrap();

        assert_eq!(combined.source, CollisionSource::Static);
        assert!((combined.time_of_impact - direct.time_of_impact).abs() < EPS);
        assert!((combined.normal - direct.normal).length() < EPS);
    }

    #[test]
    fn combined_query_returns_nearest_mover_over_farther_static() {
        let world = floor_world(0.0);
        let movers = [local_floor_collider(42)];
        let mut poses = TestPoseSource::default();
        poses.insert(
            42,
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(0.0, 1.5, 0.0),
            Vec3::new(0.0, 0.15, 0.0),
        );

        let hit = cast_ray_combined(
            &world,
            &movers,
            &poses,
            Vec3::new(0.0, 5.0, 0.0),
            Vec3::NEG_Y,
            10.0,
            StopRule::EveryClass,
        )
        .unwrap();

        assert_eq!(hit.source, CollisionSource::Mover(42));
        assert_eq!(hit.mover_id, Some(42));
        assert_eq!(hit.classification, ContactClassification::Floor);
        assert!((hit.time_of_impact - 2.0).abs() < EPS);
        assert!((hit.normal - Vec3::Y).length() < EPS);
        assert_eq!(hit.mover_linear_velocity, Vec3::new(0.0, 1.5, 0.0));
        assert_eq!(hit.mover_tick_delta, Vec3::new(0.0, 0.15, 0.0));
    }

    #[test]
    fn combined_query_prefers_equal_toi_mover_floor_over_static_floor() {
        let world = floor_world(3.0);
        let movers = [local_floor_collider(42)];
        let mut poses = TestPoseSource::default();
        poses.insert(42, Vec3::new(0.0, 3.0, 0.0), Vec3::ZERO, Vec3::ZERO);
        let capsule = test_capsule();

        let hit = CombinedCollisionWorld::new(&world, &movers, &poses, MovingBody::Nobody)
            .cast_capsule(Vec3::new(0.0, 5.0, 0.0), &capsule, Vec3::NEG_Y, 10.0)
            .unwrap();

        assert_eq!(hit.source, CollisionSource::Mover(42));
        assert_eq!(hit.classification, ContactClassification::Floor);
    }

    #[test]
    fn combined_query_keeps_static_when_static_is_nearest() {
        let world = floor_world(0.0);
        let movers = [local_floor_collider(42)];
        let mut poses = TestPoseSource::default();
        poses.insert(42, Vec3::new(0.0, -3.0, 0.0), Vec3::Y, Vec3::Y * 0.1);

        let hit = cast_ray_combined(
            &world,
            &movers,
            &poses,
            Vec3::new(0.0, 5.0, 0.0),
            Vec3::NEG_Y,
            10.0,
            StopRule::EveryClass,
        )
        .unwrap();

        assert_eq!(hit.source, CollisionSource::Static);
        assert_eq!(hit.mover_id, None);
        assert_eq!(hit.mover_linear_velocity, Vec3::ZERO);
        assert_eq!(hit.mover_tick_delta, Vec3::ZERO);
    }

    #[test]
    fn swept_mover_push_detects_thin_mover_crossing_capsule() {
        let movers = [local_wall_collider(42)];
        let mut poses = TestPoseSource::default();
        poses.insert(
            42,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        );
        let capsule = test_capsule();

        let penetration = deepest_mover_push_penetration(&movers, &poses, Vec3::Y, &capsule)
            .expect("swept mover should detect crossing");

        assert_eq!(penetration.mover_id, 42);
        assert!(
            penetration.normal.x > 0.9,
            "push normal should follow mover travel, got {:?}",
            penetration.normal
        );
        assert!(
            penetration.depth > 1.0,
            "crossing mover should push by the remaining sweep, got {}",
            penetration.depth
        );
    }

    #[test]
    fn swept_contact_motion_tracks_mover_witness_through_rotation() {
        let sample_pose = Pose::IDENTITY;
        let rotating_final_pose = transform_pose(Transform {
            position: Vec3::new(0.5, 0.0, 0.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: Vec3::ONE,
        });
        let linear_final_pose = Pose::from_translation(Vec3::new(0.5, 0.0, 0.0));
        let capsule_center = Vec3::Y;
        let mover_witness = Vec3::new(1.0, 1.0, 0.0);

        let witness_rotation_motion =
            surface_motion_to_final(sample_pose, rotating_final_pose, mover_witness);
        let center_rotation_motion =
            surface_motion_to_final(sample_pose, rotating_final_pose, capsule_center);
        assert!(
            (witness_rotation_motion - center_rotation_motion).length() > EPS,
            "rotation must use the mover contact witness, not the capsule center"
        );

        let witness_linear_motion =
            surface_motion_to_final(sample_pose, linear_final_pose, mover_witness);
        let center_linear_motion =
            surface_motion_to_final(sample_pose, linear_final_pose, capsule_center);
        assert!(
            (witness_linear_motion - center_linear_motion).length() < EPS,
            "pure translation must preserve the existing linear sweep motion"
        );
    }

    // Regression: the advancing sweep rebuilt the previous position with the
    // final orientation, so rotation-only crossings inside that advancing tick
    // disappeared when both endpoint poses were clear.
    #[test]
    fn advancing_rotating_sweep_detects_face_crossing_with_clear_endpoints() {
        let movers = [local_wall_collider(42)];
        let mut poses = TestPoseSource::default();
        let rotation_delta = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        poses.insert_rotating_pose(
            42,
            Transform {
                position: Vec3::new(0.02, 0.0, 0.0),
                rotation: rotation_delta,
                scale: Vec3::ONE,
            },
            Vec3::new(0.2, 0.0, 0.0),
            Vec3::new(0.02, 0.0, 0.0),
            Vec3::Y * std::f32::consts::FRAC_PI_2 / 0.1,
            rotation_delta,
            0.1,
        );
        let capsule = test_capsule();
        let capsule_position = Vec3::new(0.7, 1.0, 0.7);

        assert!(
            deepest_mover_penetration(&movers, &poses, capsule_position, &capsule).is_none(),
            "the final rotated face must be clear so the sweep is the only detector"
        );
        let penetration =
            deepest_mover_push_penetration(&movers, &poses, capsule_position, &capsule)
                .expect("the rotating face crosses the capsule between clear endpoints");
        assert_eq!(penetration.mover_id, 42);
        assert!(penetration.normal.is_finite());
        assert!(
            penetration.depth > SKIN_DISTANCE,
            "rotational sweep must produce a behaviorally meaningful displacement"
        );
    }

    // Regression: parry reports a shape cast's `normal2` in the mover's local
    // frame, and the combined query passed it through as the world normal.
    #[test]
    fn rotated_mover_capsule_hit_reports_a_world_space_normal() {
        let world = CollisionWorld::new();
        let movers = [local_wall_collider(42)];
        let mut poses = TestPoseSource::default();
        // A quarter turn about +Y maps the wall's local +X face normal to
        // world -Z: the wall becomes the plane z = 3 facing the capsule.
        poses.insert_pose(
            42,
            Transform {
                position: Vec3::new(0.0, 0.0, 3.0),
                rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                scale: Vec3::ONE,
            },
            Vec3::ZERO,
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let capsule = test_capsule();

        let hit = CombinedCollisionWorld::new(&world, &movers, &poses, MovingBody::Nobody)
            .cast_capsule(Vec3::new(0.0, 1.0, 1.0), &capsule, Vec3::Z, 5.0)
            .expect("the capsule runs into the rotated wall");

        assert_eq!(hit.source, CollisionSource::Mover(42));
        let expected_toi = 2.0 - capsule.radius - SKIN_DISTANCE;
        assert!(
            (hit.time_of_impact - expected_toi).abs() < 1.0e-3,
            "expected TOI ≈ {expected_toi}, got {}",
            hit.time_of_impact
        );
        assert!(
            (hit.normal - Vec3::NEG_Z).length() < 1.0e-3,
            "expected the wall's world-space normal, got {:?}",
            hit.normal
        );
        assert_eq!(hit.classification, ContactClassification::Wall);
    }

    // Regression: the swept push carried parry's mover-local witness into
    // `surface_motion_to_final`, which reads a world point, so a rotating
    // mover's push depended on where in the world the scene sat.
    #[test]
    fn rotating_mover_swept_push_is_independent_of_world_offset() {
        let movers = [local_wall_collider(42)];
        let capsule = test_capsule();
        let turn = 10.0_f32.to_radians();
        let tick_dt = 0.1;
        let push_at = |offset: Vec3| {
            let mut poses = TestPoseSource::default();
            // The wall face sweeps 0.3 m along +X through the capsule while
            // yawing 10°, ending at the scene origin.
            poses.insert_rotating_pose(
                42,
                Transform {
                    position: offset,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                Vec3::new(3.0, 0.0, 0.0),
                Vec3::new(0.3, 0.0, 0.0),
                Vec3::NEG_Y * (turn / tick_dt),
                Quat::from_rotation_y(-turn),
                tick_dt,
            );
            deepest_mover_push_penetration(
                &movers,
                &poses,
                offset + Vec3::new(0.1, 1.0, 0.0),
                &capsule,
            )
            .expect("the sweeping wall reaches the capsule")
        };

        let at_origin = push_at(Vec3::ZERO);
        let far_away = push_at(Vec3::new(0.0, 0.0, 10.0));

        assert!(
            at_origin.normal.x > 0.9,
            "push follows the wall's travel: {at_origin:?}"
        );
        // Face reaches the capsule's skin band 0.17 m before the end of its
        // travel.
        assert!(
            (at_origin.depth - (0.17 + SKIN_DISTANCE)).abs() < 0.02,
            "push depth should cover the remaining travel: {at_origin:?}"
        );
        assert!(
            (far_away.depth - at_origin.depth).abs() < 1.0e-3
                && (far_away.normal - at_origin.normal).length() < 1.0e-3,
            "moving the whole scene must not change the push: origin {at_origin:?}, \
             offset {far_away:?}"
        );
    }

    // Regression: quaternion slerp chose the short arc for authored turns over
    // pi, so intermediate sweep samples followed the wrong rotation.
    #[test]
    fn rotating_sweep_transform_preserves_authored_winding_past_pi() {
        let angle = std::f32::consts::PI * 1.5;
        let pose = MoverPose {
            transform: Transform {
                position: Vec3::ZERO,
                rotation: Quat::from_rotation_y(angle),
                scale: Vec3::ONE,
            },
            linear_velocity: Vec3::ZERO,
            tick_delta: Vec3::ZERO,
            angular_velocity: Vec3::Y * angle,
            tick_rotation_delta: Quat::from_rotation_y(angle),
            carry_yaw: false,
            tick_dt: 1.0,
        };

        let one_third = mover_sweep_transform(pose, 1.0 / 3.0);
        assert!(
            one_third
                .rotation
                .abs_diff_eq(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), EPS),
            "the sample must follow the authored 270-degree turn, not the quaternion short arc"
        );

        let mover = local_wall_collider(42);
        let large_turn = MoverPose {
            angular_velocity: Vec3::Y * (std::f32::consts::TAU * 1_000.0),
            tick_rotation_delta: Quat::IDENTITY,
            ..pose
        };
        assert_eq!(
            rotation_sweep_steps(&mover, large_turn, test_capsule().radius),
            MAX_ROTATION_SWEEP_STEPS,
            "large authored turns must remain bounded"
        );
    }

    // Regression: a full-turn delta is quaternion-equivalent to identity, so
    // the rotating face crossed the capsule without any sweep samples.
    #[test]
    fn rotating_sweep_detects_full_turn_crossing_with_clear_endpoints() {
        let movers = [local_wall_collider(42)];
        let mut poses = TestPoseSource::default();
        poses.insert_rotating_pose(
            42,
            Transform::default(),
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::Y * std::f32::consts::TAU,
            Quat::from_rotation_y(std::f32::consts::TAU),
            1.0,
        );
        let capsule = test_capsule();
        let capsule_position = Vec3::new(0.7, 1.0, 0.7);

        assert!(
            deepest_mover_penetration(&movers, &poses, capsule_position, &capsule).is_none(),
            "the coincident full-turn endpoints must remain clear"
        );
        let penetration =
            deepest_mover_push_penetration(&movers, &poses, capsule_position, &capsule)
                .expect("the full-turn sweep should detect its intermediate crossing");
        assert_eq!(penetration.mover_id, 42);
        assert!(penetration.normal.is_finite());
        assert!(penetration.depth > SKIN_DISTANCE);
    }

    #[test]
    fn rotational_sweep_broad_phase_rejects_far_movers_without_rejecting_crossings() {
        let mover = local_wall_collider(42);
        let capsule = test_capsule();
        let pose = MoverPose {
            transform: Transform::default(),
            linear_velocity: Vec3::ZERO,
            tick_delta: Vec3::ZERO,
            angular_velocity: Vec3::Y * std::f32::consts::TAU,
            tick_rotation_delta: Quat::IDENTITY,
            carry_yaw: false,
            tick_dt: 1.0,
        };

        assert!(!mover_swept_sphere_may_reach_capsule(
            &mover,
            pose,
            Vec3::new(1_000.0, 1_000.0, 1_000.0),
            &capsule,
        ));
        assert!(mover_swept_sphere_may_reach_capsule(
            &mover,
            pose,
            Vec3::new(0.7, 1.0, 0.7),
            &capsule,
        ));
    }
}
