// Static overlap query, its mapper-facing report, and the per-level-load state the
// tick overlap check keeps: the warn-once latch and the check's CPU timer.
// See: context/lib/movement.md §1 · context/lib/entity_model.md §7

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use glam::Vec3;
use parry3d::math::Pose;
use parry3d::query::intersection_test;
use parry3d::shape::{Capsule as ParryCapsule, Shape, TriMesh, Triangle};

#[cfg(any(test, feature = "test-support"))]
use super::CollisionCapsule;
use super::{CollisionWorld, OVERLAP_TOLERANCE, capsule_triangle};

/// Metres per map unit in the idTech2 source format (1 unit = 1 inch). The
/// compiler applies it; the runtime inverts it only to report positions a
/// mapper can find (`build_pipeline.md` §Supported Map Formats).
pub const MAP_UNIT_METRES: f32 = 0.0254;

/// A body whose own movement ended a tick overlapping static geometry, as the
/// tick overlap check reports it. Callers resolve identity and log it once per
/// level load (`CollisionWorld::claim_overlap_warning`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticOverlap {
    /// Capsule centre where the breach was found, engine metres: the end of
    /// the tick, or for a capsule resize, the resized pose.
    pub position: Vec3,
    /// What it overlaps deepest, a drawn surface before a volume.
    pub surface: OverlapSurface,
}

/// The surface a [`StaticOverlap`] is against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlapSurface {
    /// An index for [`CollisionWorld::texture_name`].
    Texture(u16),
    /// A face with no texture, or a capsule wholly inside a solid cell.
    Untextured,
    /// An invisible blocking volume.
    BlockingVolume,
}

impl StaticOverlap {
    /// [`Self::position`] in TrenchBroom map units.
    pub fn map_position(&self) -> Vec3 {
        map_position(self.position)
    }
}

/// An engine position in TrenchBroom map units: engine `(x, y, z)` is map
/// `(-z, -x, y)` over [`MAP_UNIT_METRES`], inverting the compiler's axis
/// swizzle.
pub fn map_position(engine: Vec3) -> Vec3 {
    Vec3::new(-engine.z, -engine.x, engine.y) / MAP_UNIT_METRES
}

/// CPU time the tick overlap check spends, for its timing stage. The fixed
/// tick enables it per tick only while stage timing is on; disabled, a check
/// reads no clock.
#[derive(Debug, Default)]
pub struct OverlapCheckTimer {
    enabled: AtomicBool,
    calls: AtomicU64,
    nanos: AtomicU64,
}

impl OverlapCheckTimer {
    /// Start a timed span: zero the totals and time checks until [`Self::finish`].
    pub fn begin(&self, enabled: bool) {
        self.calls.store(0, Ordering::Relaxed);
        self.nanos.store(0, Ordering::Relaxed);
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// End the span: nanoseconds spent, or `None` when no check ran timed.
    pub fn finish(&self) -> Option<u64> {
        self.enabled.store(false, Ordering::Relaxed);
        (self.calls.load(Ordering::Relaxed) > 0).then(|| self.nanos.load(Ordering::Relaxed))
    }

    pub(crate) fn time<T>(&self, check: impl FnOnce() -> T) -> T {
        if !self.enabled.load(Ordering::Relaxed) {
            return check();
        }
        let start = Instant::now();
        let result = check();
        let nanos = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.nanos.fetch_add(nanos, Ordering::Relaxed);
        result
    }
}

impl CollisionWorld {
    /// The level's name for a [`OverlapSurface::Texture`].
    pub fn texture_name(&self, texture: u16) -> Option<&str> {
        self.surfaces
            .texture_names
            .get(usize::from(texture))
            .map(String::as_str)
    }

    /// Claim this level load's one overlap warning: `true` for the first caller,
    /// `false` after. Every level load builds a new world, which re-arms it.
    pub fn claim_overlap_warning(&self) -> bool {
        !self.overlap_warned.swap(true, Ordering::Relaxed)
    }

    /// The overlap check's CPU timer, which the fixed tick brackets per tick.
    pub fn overlap_timer(&self) -> &OverlapCheckTimer {
        &self.overlap_timer
    }
}

/// The triangle of `mesh` a capsule overlaps deepest, when by more than
/// [`OVERLAP_TOLERANCE`]. Depth comes from the engine's exact capsule–triangle
/// closest points, as the skin cast's does: parry's GJK intersection test drifts
/// by millimetres beside the edges of large triangles (`capsule_triangle`),
/// which the 0.5 mm tolerance cannot absorb.
pub(super) fn deepest_triangle(mesh: &TriMesh, pose: &Pose, shape: &ParryCapsule) -> Option<u32> {
    let mut deepest: Option<(f32, u32)> = None;
    for triangle in mesh.bvh().intersect_aabb(&shape.compute_aabb(pose)) {
        let depth = triangle_depth(pose, shape, &mesh.triangle(triangle));
        if depth > OVERLAP_TOLERANCE && deepest.is_none_or(|(deepest, _)| depth > deepest) {
            deepest = Some((depth, triangle));
        }
    }
    deepest.map(|(_, triangle)| triangle)
}

/// The deepest penetration over every triangle, tolerance included.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn mesh_depth_for_test(
    mesh: &TriMesh,
    position: Vec3,
    capsule: CollisionCapsule,
) -> f32 {
    let shape = capsule.parry();
    let pose = Pose::from_translation(position);
    mesh.triangles()
        .map(|triangle| triangle_depth(&pose, &shape, &triangle))
        .fold(0.0, f32::max)
}

/// How far a capsule at `pose` sinks into one triangle: the exact separation
/// negated, the radius when its core pierces or touches it, zero when clear.
fn triangle_depth(pose: &Pose, shape: &ParryCapsule, triangle: &Triangle) -> f32 {
    if triangle.normal().is_none() {
        // Degenerate: no exact contact; parry's intersection test is all there is.
        let intersects = intersection_test(pose, shape, &Pose::IDENTITY, triangle)
            .is_ok_and(|hit| hit.intersecting);
        return if intersects { shape.radius } else { 0.0 };
    }
    match capsule_triangle::contact(&pose.inverse(), shape, triangle) {
        Some(contact) => (-contact.dist).max(0.0),
        None => shape.radius,
    }
}
