// What each static collision triangle wears: its texture, whether shots and sight pass it, and whether it is sky.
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
use postretro_level_format::surface_class::{SurfaceRule, TextureSurface};
use postretro_level_loader::LevelWorld;

/// Which static surfaces stop a query. Movers stop every query.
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
/// Stops every query, and takes no impact.
const IS_SKY: u8 = 1 << 2;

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

/// Texture and surface bits per collision triangle, from the level's BVH
/// leaves (each face has one leaf with its index range, and its bucket id is
/// the texture index) and its class table.
#[derive(Debug, Default)]
pub(super) struct SurfaceTable {
    triangle_textures: Vec<u16>,
    pub(super) texture_names: Vec<String>,
    /// Surface bits per triangle; empty when no triangle holds any.
    triangle_bits: Vec<u8>,
    /// Every bit some triangle holds.
    bits_somewhere: u8,
    /// Some triangle stops only one of shots and sight.
    shots_and_sight_differ: bool,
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
    fn with_texture_surfaces(self, surface_of: impl Fn(u16) -> TextureSurface) -> Self {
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
        let bits_somewhere = triangle_bits.iter().fold(0u8, |all, bits| all | bits);
        let shots_and_sight_differ = triangle_bits
            .iter()
            .any(|bits| (bits & PASSES_SHOTS != 0) != (bits & PASSES_SIGHT != 0));
        Self {
            triangle_bits: if bits_somewhere == 0 {
                Vec::new()
            } else {
                triangle_bits
            },
            bits_somewhere,
            shots_and_sight_differ,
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
        self.shots_and_sight_differ
    }

    fn bits_of(&self, triangle: usize) -> u8 {
        self.triangle_bits.get(triangle).copied().unwrap_or(0)
    }

    /// `mesh` as `rule` meets it, or `None` when no triangle passes `rule`: an
    /// opaque level keeps the plain trimesh query.
    pub(super) fn stopping_mesh<'a>(
        &'a self,
        mesh: &'a TriMesh,
        rule: StopRule,
    ) -> Option<StoppingMesh<'a>> {
        self.mesh_without(mesh, rule.passed_bit())
    }

    /// What stops a shot in `mesh` other than its sky, or `None` when the level
    /// has no sky.
    pub(super) fn shot_mesh_without_sky<'a>(
        &'a self,
        mesh: &'a TriMesh,
    ) -> Option<StoppingMesh<'a>> {
        self.mesh_without(mesh, IS_SKY).map(|without| StoppingMesh {
            passed_bits: IS_SKY | StopRule::Shots.passed_bit(),
            ..without
        })
    }

    fn mesh_without<'a>(&'a self, mesh: &'a TriMesh, bits: u8) -> Option<StoppingMesh<'a>> {
        (self.bits_somewhere & bits != 0).then_some(StoppingMesh {
            mesh,
            surfaces: self,
            passed_bits: bits,
        })
    }
}

/// The static trimesh less the triangles that hold one of some bits. They are
/// rejected inside the traversal: casting again from past a passed face would
/// stick on it at a radius, or skip a stopping face flush behind it.
///
/// The mesh is built without `FIX_INTERNAL_EDGES`, so its triangles carry no
/// normal constraints to forward.
pub(super) struct StoppingMesh<'a> {
    mesh: &'a TriMesh,
    surfaces: &'a SurfaceTable,
    passed_bits: u8,
}

impl StoppingMesh<'_> {
    fn stopping_triangle(&self, triangle: u32) -> Option<Triangle> {
        (self.surfaces.bits_of(triangle as usize) & self.passed_bits == 0)
            .then(|| self.mesh.triangle(triangle))
    }

    /// The trimesh's own ray cast over the triangles left.
    pub(super) fn cast_ray(&self, ray: &Ray, max_toi: f32) -> Option<RayIntersection> {
        CompositeShapeRef(self)
            .cast_local_ray_and_get_normal(ray, max_toi, true)
            .map(|(_, hit)| hit)
    }

    /// `parry3d::query::cast_shapes` for a ball against the triangles left.
    pub(super) fn cast_ball(
        &self,
        position: Vec3,
        ball: &Ball,
        dir: Vec3,
        options: ShapeCastOptions,
    ) -> Option<ShapeCastHit> {
        cast_shapes_shape_composite_shape(
            &DefaultQueryDispatcher,
            &Pose::from_translation(position).inv_mul(&Pose::IDENTITY),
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
