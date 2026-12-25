// Whose body a query moves, the invisible volumes that stop it, and the
// collision queries movement and mover-pin code make on its behalf.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/movement.md §1

use std::sync::Arc;

use glam::Vec3;
use parry3d::math::Pose;
use parry3d::query::intersection_test;
use parry3d::shape::{Capsule as ParryCapsule, TriMesh};
use postretro_collision::ConvexLeafSet;
use postretro_level_format::blocking_volumes::BlockingVolumeRecord;

use super::moving::{
    CollisionSource, CombinedCastHit, CombinedCollisionWorld, cast_capsule_against_movers,
    cast_ray_against_movers, choose_nearest, static_ray_hit, static_shape_hit,
};
use super::overlap::{OverlapSurface, StaticOverlap, deepest_triangle};
use super::{
    CollisionCapsule, CollisionMeshError, CollisionWorld, SKIN_DISTANCE, cast_capsule_mesh_to,
    cast_ray_mesh,
};

/// Whose body a collision query moves. Every world a body moves through names
/// one, so a new movement query cannot quietly pass a volume meant to stop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovingBody {
    Player,
    Npc,
    /// No body that volumes stop: shots, sight, probes, and the settled dead.
    Nobody,
}

/// How much nearer than a drawn surface a volume must be to count as what
/// stopped the body, in metres. A volume laid flush with drawn geometry then
/// changes nothing, however the two round.
const DRAWN_SURFACE_PREFERENCE: f32 = 1.0e-4;

/// The level's blocking volumes as each kind of body meets them. A kind that no
/// volume stops has no shape.
#[derive(Debug, Default)]
pub(super) struct BlockingVolumes {
    players: Option<Arc<VolumeShape>>,
    npcs: Option<Arc<VolumeShape>>,
}

/// The level's volumes that stop NPCs, held apart from the collision world by
/// code that places enemies where that world is out of reach. Empty for a level
/// with none.
#[derive(Debug, Clone, Default)]
pub struct NpcVolumes(Option<Arc<VolumeShape>>);

impl NpcVolumes {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Whether a capsule at `position` is inside one, by the measure of
    /// [`BodyWalls::overlap`]: resting contact is not inside.
    pub fn overlaps(&self, position: Vec3, capsule: CollisionCapsule) -> bool {
        self.0
            .as_ref()
            .is_some_and(|volumes| volumes.overlaps(position, capsule))
    }
}

/// The volumes that stop one kind of body: their faces for casts and contact,
/// their planes for "is this point inside".
#[derive(Debug)]
struct VolumeShape {
    mesh: TriMesh,
    solid: ConvexLeafSet,
}

impl BlockingVolumes {
    /// Rebuild every volume's faces. A brush that encloses no space fails the
    /// load: it would leave a hole nobody can see.
    pub(super) fn from_records(
        records: &[BlockingVolumeRecord],
    ) -> Result<Self, CollisionMeshError> {
        Ok(Self {
            players: VolumeShape::build(records, |record| record.blocks.stops_players())?,
            npcs: VolumeShape::build(records, |record| record.blocks.stops_npcs())?,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn any_stop(&self, body: MovingBody) -> bool {
        self.stopping(body).is_some()
    }

    fn stopping(&self, body: MovingBody) -> Option<&VolumeShape> {
        match body {
            MovingBody::Player => self.players.as_deref(),
            MovingBody::Npc => self.npcs.as_deref(),
            MovingBody::Nobody => None,
        }
    }
}

impl VolumeShape {
    fn build(
        records: &[BlockingVolumeRecord],
        stops: impl Fn(&BlockingVolumeRecord) -> bool,
    ) -> Result<Option<Arc<Self>>, CollisionMeshError> {
        let mut leaves = Vec::new();
        let mut vertices: Vec<Vec3> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        for (volume, record) in records.iter().enumerate() {
            if !stops(record) {
                continue;
            }
            for (brush, shape) in record.brushes.iter().enumerate() {
                let leaf = crate::environment_volumes::convex_leaf(shape);
                let faces = leaf.faces();
                if faces.len() < 4 {
                    return Err(CollisionMeshError::HollowVolume { volume, brush });
                }
                for face in faces {
                    let first = vertices.len() as u32;
                    let corners = face.len() as u32;
                    vertices.extend(face);
                    triangles.extend((1..corners - 1).map(|i| [first, first + i, first + i + 1]));
                }
                leaves.push(leaf);
            }
        }
        if triangles.is_empty() {
            return Ok(None);
        }
        Ok(Some(Arc::new(Self {
            mesh: TriMesh::new(vertices, triangles).map_err(CollisionMeshError::from_parry)?,
            solid: ConvexLeafSet::build(leaves),
        })))
    }

    fn overlaps(&self, position: Vec3, capsule: CollisionCapsule) -> bool {
        let pose = Pose::from_translation(position);
        deepest_triangle(&self.mesh, &pose, &capsule.parry()).is_some()
            || capsule_core(position, capsule)
                .iter()
                .any(|&point| self.solid.contains(point))
    }
}

/// Everything fixed in place that stops one kind of body: the drawn geometry,
/// and the volumes that name that kind.
#[derive(Clone, Copy)]
pub struct BodyWalls<'a> {
    world: &'a CollisionWorld,
    volumes: Option<&'a VolumeShape>,
}

impl CollisionWorld {
    pub fn walls(&self, body: MovingBody) -> BodyWalls<'_> {
        BodyWalls {
            world: self,
            volumes: self.volumes.stopping(body),
        }
    }

    pub fn npc_volumes(&self) -> NpcVolumes {
        NpcVolumes(self.volumes.npcs.clone())
    }
}

impl BodyWalls<'_> {
    /// Sweep a capsule, stopping `target_distance` from surfaces.
    pub(crate) fn cast_capsule_to(
        self,
        pos: Vec3,
        capsule: &ParryCapsule,
        dir: Vec3,
        max_toi: f32,
        target_distance: f32,
    ) -> Option<CombinedCastHit> {
        let cast = |mesh| cast_capsule_mesh_to(mesh, pos, capsule, dir, max_toi, target_distance);
        let drawn =
            cast(&self.world.mesh).map(|hit| static_shape_hit(hit, CollisionSource::Static));
        let Some(volumes) = self.volumes else {
            return drawn;
        };
        prefer_drawn(
            drawn,
            cast(&volumes.mesh).map(|hit| static_shape_hit(hit, CollisionSource::Volume)),
        )
    }

    /// [`Self::cast_capsule_to`], stopping one skin width from surfaces.
    pub(crate) fn cast_capsule(
        self,
        pos: Vec3,
        capsule: &ParryCapsule,
        dir: Vec3,
        max_toi: f32,
    ) -> Option<CombinedCastHit> {
        self.cast_capsule_to(pos, capsule, dir, max_toi, SKIN_DISTANCE)
    }

    /// Whether a volume stops this sweep, whatever drawn surfaces it crosses.
    pub(super) fn volume_stops_capsule(
        self,
        pos: Vec3,
        capsule: &ParryCapsule,
        dir: Vec3,
        max_toi: f32,
    ) -> bool {
        self.volumes.is_some_and(|volumes| {
            cast_capsule_mesh_to(&volumes.mesh, pos, capsule, dir, max_toi, SKIN_DISTANCE).is_some()
        })
    }

    pub(crate) fn cast_ray(self, origin: Vec3, dir: Vec3, max_toi: f32) -> Option<CombinedCastHit> {
        let cast = |mesh| cast_ray_mesh(mesh, origin, dir, max_toi);
        let drawn = cast(&self.world.mesh).map(|hit| static_ray_hit(hit, CollisionSource::Static));
        let Some(volumes) = self.volumes else {
            return drawn;
        };
        prefer_drawn(
            drawn,
            cast(&volumes.mesh).map(|hit| static_ray_hit(hit, CollisionSource::Volume)),
        )
    }

    /// The overlap of a capsule at `position` with these walls, if any: past a
    /// surface by more than [`super::OVERLAP_TOLERANCE`], or a core point (its
    /// centre or either end of its segment) inside solid. Resting inside the
    /// skin band is contact, not overlap. Names the surface overlapped deepest,
    /// drawn ones first.
    pub fn overlap(self, position: Vec3, capsule: CollisionCapsule) -> Option<StaticOverlap> {
        let pose = Pose::from_translation(position);
        let shape = capsule.parry();
        let surface = deepest_triangle(&self.world.mesh, &pose, &shape)
            .map(|triangle| self.world.surfaces.surface_of(triangle))
            .or_else(|| {
                capsule_core(position, capsule)
                    .iter()
                    .any(|&point| self.world.solid_cells.contains(point))
                    .then_some(OverlapSurface::Untextured)
            })
            .or_else(|| {
                self.volumes?
                    .overlaps(position, capsule)
                    .then_some(OverlapSurface::BlockingVolume)
            })?;
        Some(StaticOverlap { position, surface })
    }

    /// Whether a capsule at `position` overlaps these walls ([`Self::overlap`]).
    pub fn overlaps(self, position: Vec3, capsule: CollisionCapsule) -> bool {
        self.overlap(position, capsule).is_some()
    }

    /// Whether a capsule touches any surface, however shallowly.
    pub(crate) fn touches(self, position: Vec3, capsule: &ParryCapsule) -> bool {
        let touches = |mesh: &TriMesh| {
            intersection_test(
                &Pose::from_translation(position),
                capsule,
                &Pose::IDENTITY,
                mesh,
            )
            .map_or(true, |hit| hit.intersecting)
        };
        touches(&self.world.mesh) || self.volumes.is_some_and(|volumes| touches(&volumes.mesh))
    }

    /// Whether `point` lies in solid: a solid or exterior cell, or a volume.
    pub(crate) fn contains(self, point: Vec3) -> bool {
        self.world.solid_cells.contains(point)
            || self
                .volumes
                .is_some_and(|volumes| volumes.solid.contains(point))
    }

    /// How deep a capsule sinks into these walls' surfaces, as
    /// [`CollisionWorld::overlap_depth_for_test`] measures the drawn ones.
    #[cfg(any(test, feature = "test-support"))]
    pub fn overlap_depth_for_test(self, position: Vec3, capsule: CollisionCapsule) -> f32 {
        let volume_depth = self.volumes.map_or(0.0, |volumes| {
            super::overlap::mesh_depth_for_test(&volumes.mesh, position, capsule)
        });
        self.world
            .overlap_depth_for_test(position, capsule)
            .max(volume_depth)
    }
}

/// The points of a capsule that decide containment when no surface touches it.
pub(super) fn capsule_core(position: Vec3, capsule: CollisionCapsule) -> [Vec3; 3] {
    [
        position,
        position + Vec3::Y * capsule.half_height,
        position - Vec3::Y * capsule.half_height,
    ]
}

fn prefer_drawn(
    drawn: Option<CombinedCastHit>,
    volume: Option<CombinedCastHit>,
) -> Option<CombinedCastHit> {
    match (drawn, volume) {
        (Some(drawn), Some(volume))
            if drawn.time_of_impact <= volume.time_of_impact + DRAWN_SURFACE_PREFERENCE =>
        {
            Some(drawn)
        }
        (drawn, volume) => volume.or(drawn),
    }
}

/// The queries a moving body makes. Shots, sight and probes that serve no body
/// use the free functions in [`super::moving`] instead, which never meet a
/// volume.
impl CombinedCollisionWorld<'_> {
    /// Sweep the body's capsule, stopping `target_distance` from surfaces.
    pub(crate) fn cast_capsule_to(
        &self,
        pos: Vec3,
        capsule: &ParryCapsule,
        dir: Vec3,
        max_toi: f32,
        target_distance: f32,
    ) -> Option<CombinedCastHit> {
        let mut nearest = self
            .walls()
            .cast_capsule_to(pos, capsule, dir, max_toi, target_distance);
        choose_nearest(
            &mut nearest,
            cast_capsule_against_movers(
                self.movers,
                self.poses,
                pos,
                capsule,
                dir,
                max_toi,
                target_distance,
            ),
        );
        nearest
    }

    /// [`Self::cast_capsule_to`], stopping one skin width from surfaces.
    pub(crate) fn cast_capsule(
        &self,
        pos: Vec3,
        capsule: &ParryCapsule,
        dir: Vec3,
        max_toi: f32,
    ) -> Option<CombinedCastHit> {
        self.cast_capsule_to(pos, capsule, dir, max_toi, SKIN_DISTANCE)
    }

    /// Cast a ray on the body's behalf: a floor or ledge probe.
    pub(crate) fn cast_ray(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_toi: f32,
    ) -> Option<CombinedCastHit> {
        let mut nearest = self.walls().cast_ray(origin, dir, max_toi);
        choose_nearest(
            &mut nearest,
            cast_ray_against_movers(self.movers, self.poses, origin, dir, max_toi),
        );
        nearest
    }
}
