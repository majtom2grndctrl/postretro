// What each collision triangle wears, static or on a mover: its texture,
// whether shots and sight pass it, and whether it is sky.
// See: context/lib/entity_model.md §7, §7c · context/lib/networking.md §Combat authority

use glam::Vec3;
use parry3d::math::Pose;
use parry3d::partitioning::Bvh;
use parry3d::query::details::{NormalConstraints, cast_shapes_shape_composite_shape};
use parry3d::query::{
    DefaultQueryDispatcher, Ray, RayIntersection, ShapeCastHit, ShapeCastOptions,
};
use parry3d::shape::{
    Ball, CompositeShape, CompositeShapeRef, Shape, TriMesh, Triangle, TypedCompositeShape,
};

use super::overlap::OverlapSurface;
use postretro_level_format::kinematic_geometry::{KinematicFaceMeta, face_index_ranges};
use postretro_level_format::surface_class::{SurfaceRule, TextureSurface};
use postretro_level_loader::LevelWorld;

/// Which surfaces stop a query, on static geometry and on movers alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopRule {
    /// Every surface, see-through or not: movement, grounding, placement and
    /// every other query that is neither damage nor perception.
    EveryClass,
    /// Surfaces that stop shots: every damage path.
    Shots,
    /// Surfaces that stop sight: every perception path.
    Sight,
}

const PASSES_SHOTS: u8 = 1 << 0;
const PASSES_SIGHT: u8 = 1 << 1;
/// A mover triangle's: some side of the brush it bounds passes shots.
const BRUSH_PASSES_SHOTS: u8 = 1 << 2;
/// Stops every query. A static triangle holding it takes no impact.
const IS_SKY: u8 = 1 << 3;

impl StopRule {
    /// The triangle bit this rule passes; no bit when it stops at everything.
    fn passed_bit(self) -> u8 {
        match self {
            Self::EveryClass => 0,
            Self::Shots => PASSES_SHOTS,
            Self::Sight => PASSES_SIGHT,
        }
    }
}

fn surface_bits(surface: TextureSurface) -> u8 {
    let bit = |rule, mask| if rule == SurfaceRule::Pass { mask } else { 0 };
    let sky = if surface == TextureSurface::Sky {
        IS_SKY
    } else {
        0
    };
    bit(surface.shots(), PASSES_SHOTS) | bit(surface.sight(), PASSES_SIGHT) | sky
}

/// Whether shots pass each static triangle, in triangle order, exactly as the
/// level's collision world casts against them. The level content digest folds
/// it: a client predicts its shots from it.
pub fn shots_pass_by_triangle(world: &LevelWorld) -> Vec<bool> {
    let table = SurfaceTable::from_level(world);
    (0..world.indices.len() / 3)
        .map(|triangle| table.bits_of(triangle) & PASSES_SHOTS != 0)
        .collect()
}

/// [`shots_pass_by_triangle`] for one mover's `indices` and `faces`, exactly as
/// a collider given the same `surface_of` casts against them
/// ([`super::moving::MoverCollider::with_face_surfaces`]).
pub fn mover_shots_pass_by_triangle(
    indices: &[u32],
    faces: &[KinematicFaceMeta],
    surface_of: impl Fn(u32) -> TextureSurface,
) -> Vec<bool> {
    let passes = TrianglePasses::of_mover(indices, faces, |face| surface_of(face.texture_index));
    (0..indices.len() / 3)
        .map(|triangle| passes.bits_of(triangle) & PASSES_SHOTS != 0)
        .collect()
}

/// The surface bits of each triangle of one collision mesh, in triangle order.
#[derive(Debug, Default)]
pub(super) struct TrianglePasses {
    /// Surface bits per triangle; empty when no triangle holds any.
    by_triangle: Vec<u8>,
    /// Every bit some triangle holds.
    somewhere: u8,
    /// Some triangle stops only one of shots and sight.
    shots_and_sight_differ: bool,
}

impl TrianglePasses {
    fn new(by_triangle: Vec<u8>) -> Self {
        let somewhere = by_triangle.iter().fold(0u8, |all, bits| all | bits);
        let shots_and_sight_differ = by_triangle
            .iter()
            .any(|bits| (bits & PASSES_SHOTS != 0) != (bits & PASSES_SIGHT != 0));
        Self {
            by_triangle: if somewhere == 0 {
                Vec::new()
            } else {
                by_triangle
            },
            somewhere,
            shots_and_sight_differ,
        }
    }

    pub(super) fn shots_and_sight_differ(&self) -> bool {
        self.shots_and_sight_differ
    }

    /// A mover's, from its `faces` over `indices` and the surface each wears.
    /// Indices no face draws stop everything.
    pub(super) fn of_mover(
        indices: &[u32],
        faces: &[KinematicFaceMeta],
        surface_of: impl Fn(&KinematicFaceMeta) -> TextureSurface,
    ) -> Self {
        let mut bits: Vec<u8> = faces
            .iter()
            .map(|face| surface_bits(surface_of(face)))
            .collect();
        // A brush's faces are one run of its number.
        let mut start = 0;
        for brush in faces.chunk_by(|a, b| a.source_brush == b.source_brush) {
            let sides = &mut bits[start..start + brush.len()];
            start += brush.len();
            if sides.iter().any(|bits| bits & PASSES_SHOTS != 0) {
                sides
                    .iter_mut()
                    .for_each(|bits| *bits |= BRUSH_PASSES_SHOTS);
            }
        }
        let mut by_triangle = vec![0; indices.len() / 3];
        for ((_, range), bits) in face_index_ranges(indices, faces).zip(bits) {
            by_triangle[range.start / 3..range.end / 3].fill(bits);
        }
        Self::new(by_triangle)
    }

    fn bits_of(&self, triangle: usize) -> u8 {
        self.by_triangle.get(triangle).copied().unwrap_or(0)
    }

    /// Whether every side of the brush `triangle` bounds stops shots.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn brush_stops_shots(&self, triangle: u32) -> bool {
        self.bits_of(triangle as usize) & BRUSH_PASSES_SHOTS == 0
    }

    /// `mesh` as `rule` meets it, or `None` when no triangle passes `rule`: an
    /// opaque mesh keeps the plain trimesh query.
    pub(super) fn stopping_mesh<'a>(
        &'a self,
        mesh: &'a TriMesh,
        rule: StopRule,
    ) -> Option<StoppingMesh<'a>> {
        self.mesh_less(mesh, rule.passed_bit())
    }

    /// The brushes of a mover's `mesh` whose every side stops shots, whole, or
    /// `None` when that is all of them. A brush with any side shots pass is
    /// left out entirely, its stopping sides too: a shot can be inside one
    /// without having met it.
    pub(super) fn shot_stopping_brushes<'a>(
        &'a self,
        mesh: &'a TriMesh,
    ) -> Option<StoppingMesh<'a>> {
        self.mesh_less(mesh, BRUSH_PASSES_SHOTS)
    }

    /// `mesh` less the triangles holding any of `bits`, or `None` when none do.
    fn mesh_less<'a>(&'a self, mesh: &'a TriMesh, bits: u8) -> Option<StoppingMesh<'a>> {
        (self.somewhere & bits != 0).then_some(StoppingMesh {
            mesh,
            passes: self,
            passed_bits: bits,
        })
    }
}

/// Texture and surface bits per static triangle, from the level's BVH leaves
/// (each face has one leaf with its index range, and its bucket id is the
/// texture index) and its class table.
#[derive(Debug, Default)]
pub(super) struct SurfaceTable {
    triangle_textures: Vec<u16>,
    pub(super) texture_names: Vec<String>,
    passes: TrianglePasses,
}

const NO_TEXTURE: u16 = u16::MAX;

/// What [`SurfaceTable`] reads from one BVH leaf.
struct LeafSurface {
    texture: u32,
    index_offset: u32,
    index_count: u32,
}

impl SurfaceTable {
    pub(super) fn from_level(world: &LevelWorld) -> Self {
        let leaves = world.bvh.leaves.iter().map(|leaf| LeafSurface {
            texture: leaf.material_bucket_id,
            index_offset: leaf.index_offset,
            index_count: leaf.index_count,
        });
        Self::from_leaves(world.indices.len() / 3, leaves, world.texture_names.clone())
            .with_texture_surfaces(|texture| world.surface_classes.texture(usize::from(texture)))
    }

    /// A leaf naming a texture outside `texture_names`, or indices past the
    /// mesh, leaves its triangles untextured rather than failing the load.
    fn from_leaves(
        triangle_count: usize,
        leaves: impl IntoIterator<Item = LeafSurface>,
        texture_names: Vec<String>,
    ) -> Self {
        let mut triangle_textures = vec![NO_TEXTURE; triangle_count];
        for leaf in leaves {
            let texture = u16::try_from(leaf.texture)
                .ok()
                .filter(|&index| usize::from(index) < texture_names.len())
                .unwrap_or(NO_TEXTURE);
            let first = (leaf.index_offset / 3) as usize;
            let last = (leaf.index_offset.saturating_add(leaf.index_count) / 3) as usize;
            if let Some(range) = triangle_textures.get_mut(first..last.min(triangle_count)) {
                range.fill(texture);
            }
        }
        Self {
            triangle_textures,
            texture_names,
            ..Self::default()
        }
    }

    /// Give each triangle its texture's rules. An untextured one stops
    /// everything.
    pub(super) fn with_texture_surfaces(self, surface_of: impl Fn(u16) -> TextureSurface) -> Self {
        let bits = self
            .triangle_textures
            .iter()
            .map(|&texture| match texture {
                NO_TEXTURE => 0,
                texture => surface_bits(surface_of(texture)),
            })
            .collect();
        self.with_bits(bits)
    }

    fn with_bits(self, triangle_bits: Vec<u8>) -> Self {
        Self {
            passes: TrianglePasses::new(triangle_bits),
            ..self
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn for_test(triangle_textures: Vec<u16>, texture_names: Vec<String>) -> Self {
        Self {
            triangle_textures,
            texture_names,
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn from_surfaces_for_test(triangle_surfaces: &[TextureSurface]) -> Self {
        Self::default().with_bits(
            triangle_surfaces
                .iter()
                .copied()
                .map(surface_bits)
                .collect(),
        )
    }

    /// What `triangle` wears, as an overlap report names it.
    pub(super) fn surface_of(&self, triangle: u32) -> OverlapSurface {
        match self.triangle_textures.get(triangle as usize) {
            Some(&texture) if texture != NO_TEXTURE => OverlapSurface::Texture(texture),
            _ => OverlapSurface::Untextured,
        }
    }

    pub(super) fn shots_and_sight_differ(&self) -> bool {
        self.passes.shots_and_sight_differ()
    }

    /// The texture `triangle` wears, as an index into the level's names. `None`
    /// on the sky, which is no surface.
    pub(super) fn texture_of(&self, triangle: u32) -> Option<u16> {
        self.triangle_textures
            .get(triangle as usize)
            .copied()
            .filter(|&texture| texture != NO_TEXTURE && !self.is_sky(triangle))
    }

    pub(super) fn is_sky(&self, triangle: u32) -> bool {
        self.bits_of(triangle as usize) & IS_SKY != 0
    }

    fn bits_of(&self, triangle: usize) -> u8 {
        self.passes.bits_of(triangle)
    }

    /// [`TrianglePasses::stopping_mesh`] of the static mesh.
    pub(super) fn stopping_mesh<'a>(
        &'a self,
        mesh: &'a TriMesh,
        rule: StopRule,
    ) -> Option<StoppingMesh<'a>> {
        self.passes.stopping_mesh(mesh, rule)
    }

    /// What stops a shot in `mesh` other than its sky, or `None` when the level
    /// has no sky.
    pub(super) fn shot_mesh_without_sky<'a>(
        &'a self,
        mesh: &'a TriMesh,
    ) -> Option<StoppingMesh<'a>> {
        let without = self.passes.mesh_less(mesh, IS_SKY)?;
        Some(StoppingMesh {
            passed_bits: IS_SKY | PASSES_SHOTS,
            ..without
        })
    }
}

/// A collision trimesh less the triangles holding any of some bits. They
/// are rejected inside the traversal: casting again from past a passed face would
/// stick on it at a radius, or skip a stopping face flush behind it.
///
/// Every collision mesh is built without `FIX_INTERNAL_EDGES`, so its
/// triangles carry no normal constraints to forward.
pub(super) struct StoppingMesh<'a> {
    mesh: &'a TriMesh,
    passes: &'a TrianglePasses,
    passed_bits: u8,
}

impl StoppingMesh<'_> {
    fn stops(&self, triangle: usize) -> bool {
        self.passes.bits_of(triangle) & self.passed_bits == 0
    }

    fn stopping_triangle(&self, triangle: u32) -> Option<Triangle> {
        self.stops(triangle as usize)
            .then(|| self.mesh.triangle(triangle))
    }

    /// The corner indices of each triangle left.
    pub(super) fn indices(&self) -> impl Iterator<Item = &[u32; 3]> {
        self.mesh
            .indices()
            .iter()
            .enumerate()
            .filter_map(move |(triangle, corners)| self.stops(triangle).then_some(corners))
    }

    /// `parry3d::query::RayCast::cast_ray_and_get_normal` of the mesh at
    /// `mesh_pose`, over the triangles left. As there, the hit's `subshape` is
    /// the triangle.
    pub(super) fn cast_ray(
        &self,
        mesh_pose: &Pose,
        ray: &Ray,
        max_toi: f32,
    ) -> Option<RayIntersection> {
        CompositeShapeRef(self)
            .cast_local_ray_and_get_normal(&ray.inverse_transform_by(mesh_pose), max_toi, true)
            .map(|(triangle, hit)| hit.with_subshape(triangle).transform_by(mesh_pose))
    }

    /// `parry3d::query::cast_shapes` for a ball against the mesh at
    /// `mesh_pose`, over the triangles left. The hit's `normal2` is in mesh
    /// space.
    pub(super) fn cast_ball(
        &self,
        mesh_pose: &Pose,
        position: Vec3,
        ball: &Ball,
        dir: Vec3,
        options: ShapeCastOptions,
    ) -> Option<ShapeCastHit> {
        cast_shapes_shape_composite_shape(
            &DefaultQueryDispatcher,
            &Pose::from_translation(position).inv_mul(mesh_pose),
            -dir,
            ball,
            self,
            options,
        )
    }
}

impl CompositeShape for StoppingMesh<'_> {
    fn map_part_at(
        &self,
        shape_id: u32,
        f: &mut dyn FnMut(Option<&Pose>, &dyn Shape, Option<&dyn NormalConstraints>),
    ) {
        let _ = self.map_untyped_part_at(shape_id, f);
    }

    fn bvh(&self) -> &Bvh {
        self.mesh.bvh()
    }
}

impl TypedCompositeShape for StoppingMesh<'_> {
    type PartShape = Triangle;
    type PartNormalConstraints = ();

    #[inline(always)]
    fn map_typed_part_at<T>(
        &self,
        shape_id: u32,
        mut f: impl FnMut(Option<&Pose>, &Self::PartShape, Option<&Self::PartNormalConstraints>) -> T,
    ) -> Option<T> {
        self.stopping_triangle(shape_id)
            .map(|triangle| f(None, &triangle, None))
    }

    #[inline(always)]
    fn map_untyped_part_at<T>(
        &self,
        shape_id: u32,
        mut f: impl FnMut(Option<&Pose>, &dyn Shape, Option<&dyn NormalConstraints>) -> T,
    ) -> Option<T> {
        self.stopping_triangle(shape_id)
            .map(|triangle| f(None, &triangle, None))
    }
}

#[cfg(test)]
#[path = "surfaces_tests.rs"]
mod tests;
