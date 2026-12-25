// Reflection-probe capture exclusion: which static brushes each probe's primary rays skip.
// See: context/lib/resource_management.md §5.2

use glam::DVec3;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;

use crate::bake_math;
use crate::geometry::GeometryResult;
use crate::map_data::{BrushVolume, ReflectionCapture};
use crate::partition::Aabb;

use super::capture_bounds::ProjectionBox;
use super::exclusion_underside::{bound_reflectors, downward_faces, has_underside};
use super::placement::{PlacedProbe, ReflectorFace};
use super::plane_basis::PlaneBasis;

/// Water reflects about its plane, whose normal is up; so does every probe
/// the rule classifies ([`classifies`]).
pub(crate) const WATER_REFLECTOR_NORMAL: DVec3 = DVec3::Y;

/// The size threshold's share of the water width up to the knee.
pub(crate) const THRESHOLD_NEAR_SHARE: f64 = 0.85;
/// Water width (m) up to which the share stays [`THRESHOLD_NEAR_SHARE`].
pub(crate) const THRESHOLD_KNEE_WIDTH_M: f64 = 10.0;
/// The share at [`THRESHOLD_FAR_WIDTH_M`]; past the knee the share follows
/// the power law through both anchors, continuing beyond the far one.
pub(crate) const THRESHOLD_FAR_SHARE: f64 = 0.33;
pub(crate) const THRESHOLD_FAR_WIDTH_M: f64 = 50.0;

/// The smallest march stride divisor among the reflection tiers that run the
/// screen-space layer: the coarsest stride, so the thin-brush floor holds at
/// every tier. A compiler constant, not a read of the runtime presets, so
/// retuning a finer tier never re-keys a capture; a test pins it to them.
pub(crate) const SSR_COARSEST_STRIDE_DIVISOR: u32 = 180;
/// [`SSR_COARSEST_STRIDE_DIVISOR`] for the glossy floor's screen-space layer:
/// the smallest stride divisor among its tiers, which keys the thin rule of a
/// probe binding a glossy floor. Its tiers start as water's steps and
/// divisors, so it equals water's until a floor tier is retuned; a test pins
/// it to them.
pub(crate) const FLOOR_LAYER_COARSEST_STRIDE_DIVISOR: u32 = 180;
/// The engine's default horizontal field of view. A copy: the binary's
/// `camera::HFOV` (crates/postretro/src/camera.rs) is out of the compiler's
/// reach, so a test pins this to it.
pub(crate) const DEFAULT_HFOV_DEGREES: f64 = 100.0;
/// The aspect the floor's vertical field of view is taken at.
pub(crate) const FLOOR_ASPECT: f64 = 16.0 / 9.0;

/// A face points down, toward the reflector, when n·N ≤ −sin 1°.
pub(crate) const UNDERSIDE_MAX_NORMAL_DOT: f64 = -0.017_452_406_437_283_51;

/// The constants that shape the rule. Classification and the capture's cache
/// key read one instance, so a retune of any one re-keys every fluid map's
/// capture, even where it moves no brush in or out. A constant the rule
/// gains joins this. The floor layer's divisor keys only levels with a probe
/// binding a glossy floor ([`Self::floor_key_bytes`]), so retuning it leaves
/// every water-only capture's key as it was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ExclusionConstants {
    pub near_share: f64,
    pub knee_width_m: f64,
    pub far_share: f64,
    pub far_width_m: f64,
    /// Water's coarsest stride divisor.
    pub stride_divisor: u32,
    /// The glossy floor layer's coarsest stride divisor.
    pub floor_stride_divisor: u32,
    pub hfov_degrees: f64,
    pub floor_aspect: f64,
    pub underside_max_normal_dot: f64,
}

impl ExclusionConstants {
    pub(crate) const PRODUCTION: Self = Self {
        near_share: THRESHOLD_NEAR_SHARE,
        knee_width_m: THRESHOLD_KNEE_WIDTH_M,
        far_share: THRESHOLD_FAR_SHARE,
        far_width_m: THRESHOLD_FAR_WIDTH_M,
        stride_divisor: SSR_COARSEST_STRIDE_DIVISOR,
        floor_stride_divisor: FLOOR_LAYER_COARSEST_STRIDE_DIVISOR,
        hfov_degrees: DEFAULT_HFOV_DEGREES,
        floor_aspect: FLOOR_ASPECT,
        underside_max_normal_dot: UNDERSIDE_MAX_NORMAL_DOT,
    };

    /// Every field but the floor layer's divisor, little-endian, in
    /// declaration order: water's rule, as it has always keyed.
    pub(crate) fn key_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(7 * 8 + 4);
        for value in [
            self.near_share,
            self.knee_width_m,
            self.far_share,
            self.far_width_m,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.stride_divisor.to_le_bytes());
        for value in [
            self.hfov_degrees,
            self.floor_aspect,
            self.underside_max_normal_dot,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }

    /// The floor layer's divisor, little-endian: keyed beside
    /// [`Self::key_bytes`] on a level whose probes bind a glossy floor.
    pub(crate) fn floor_key_bytes(&self) -> [u8; 4] {
        self.floor_stride_divisor.to_le_bytes()
    }

    /// t(W) = p(W)·W: brushes smaller than this in the reflector's plane
    /// leave the probe.
    pub(crate) fn size_threshold(&self, width: f64) -> f64 {
        let share = if width <= self.knee_width_m {
            self.near_share
        } else {
            self.near_share * bake_math::powf(width / self.knee_width_m, -self.threshold_exponent())
        };
        share * width
    }

    /// a = ln(p_near / p_far) / ln(W_far / W_knee), exact: rounding it moves
    /// t at 50 m and 100 m by a few millimetres.
    fn threshold_exponent(&self) -> f64 {
        bake_math::ln(self.near_share / self.far_share)
            / bake_math::ln(self.far_width_m / self.knee_width_m)
    }

    /// f ÷ W = 2·tan(θv/2) / D: the extent one coarsest march stride spans
    /// per metre of view distance, with θv the vertical field of view and D
    /// water's divisor.
    #[cfg(test)]
    pub(crate) fn floor_ratio(&self) -> f64 {
        self.floor_ratio_at(self.stride_divisor)
    }

    /// [`Self::floor_ratio`] at stride divisor `divisor`.
    fn floor_ratio_at(&self, divisor: u32) -> f64 {
        let half_horizontal = bake_math::tan(self.hfov_degrees.to_radians() * 0.5);
        let vertical_fov = 2.0 * bake_math::atan(half_horizontal / self.floor_aspect);
        2.0 * bake_math::tan(vertical_fov * 0.5) / f64::from(divisor)
    }

    /// f(W): brushes thinner than this along the reflector normal stay in
    /// the probe, since the march can step over them from view distance W:
    /// water's ([`Self::thin_floor_for`]).
    #[cfg(test)]
    pub(crate) fn thin_floor(&self, width: f64) -> f64 {
        self.thin_floor_for(ScreenSpaceLayers::Water, width)
    }

    /// f(W) for a probe binding `layers`: each bound layer's coarsest stride
    /// at view distance W, the coarser of them, so a brush no march of
    /// either layer can resolve stays in the probe. Water alone keeps
    /// water's stride; a glossy floor alone keys to the floor layer's.
    pub(crate) fn thin_floor_for(&self, layers: ScreenSpaceLayers, width: f64) -> f64 {
        let divisor = match layers {
            ScreenSpaceLayers::Water => self.stride_divisor,
            ScreenSpaceLayers::Floor => self.floor_stride_divisor,
            ScreenSpaceLayers::Both => self.stride_divisor.min(self.floor_stride_divisor),
        };
        width * self.floor_ratio_at(divisor)
    }
}

/// The screen-space layers over an up-facing probe's bound faces; the
/// coarsest of their strides sets its thin rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScreenSpaceLayers {
    /// Water's layer alone: the probe binds water and no glossy floor.
    Water,
    /// The glossy floor's layer alone.
    Floor,
    /// A probe binding water and a glossy floor: both.
    Both,
}

impl ScreenSpaceLayers {
    /// The layers over `probe`'s bound faces. A probe binding no face reads
    /// as water's, as water's rule always classified it.
    pub(crate) fn of(probe: &PlacedProbe) -> Self {
        match (probe.fluid_faces.is_empty(), probe.world_faces.is_empty()) {
            (false, false) => Self::Both,
            (true, false) => Self::Floor,
            _ => Self::Water,
        }
    }

    /// Whether the floor layer's stride keys this probe's thin rule.
    pub(crate) fn reads_floor_stride(self) -> bool {
        !matches!(self, Self::Water)
    }
}

/// What classification reads besides the placed probes.
pub(crate) struct ExclusionScene<'a> {
    /// Hulls in engine metres; `aabb` is the unclipped hull.
    pub brush_volumes: &'a [BrushVolume],
    /// Which of them are see-through, index-aligned with `brush_volumes`.
    pub see_through_brushes: &'a [bool],
    /// Index-aligned with `brush_volumes`.
    pub capture_override: &'a [ReflectionCapture],
    /// Each post-cut face's source brush, index-aligned with `geometry`'s
    /// faces; `None` for a face the oversize cut emptied.
    pub face_brush: &'a [Option<u32>],
    /// The post-cut static world: each brush's surviving faces.
    pub geometry: &'a GeometryResult,
    /// Id 52, whose surface faces the probes bind.
    pub environment_volumes: &'a EnvironmentVolumesSection,
    /// The glossy world faces placement offered, ascending by id-17 face:
    /// those a probe binds are its reflector beside its water.
    pub world_faces: &'a [ReflectorFace],
}

/// Each probe's excluded brushes: ascending, deduplicated indices into
/// `scene.brush_volumes`. A brush is excluded from a probe when it is set to
/// `Never`, or follows the rule (`Auto`) and is smaller than the probe's
/// threshold in the reflector's plane, at least the floor thick along its
/// normal, and has no underside over the probe's bound reflector, its water
/// and glossy floor. `Always` keeps. A probe the rule does not classify
/// ([`classifies`]) excludes nothing, `Never` brushes included. A
/// see-through brush is never listed: no capture ray hits it, so there is
/// nothing to exclude.
/// Every brush of the map is classified for every probe, under the
/// production constants.
#[cfg(test)]
pub(crate) fn classify_probes(scene: &ExclusionScene<'_>, probes: &[PlacedProbe]) -> Vec<Vec<u32>> {
    classify(scene, probes, &ExclusionConstants::PRODUCTION, |_, _| true)
}

/// [`classify_probes`], each probe's set restricted to brushes whose hulls
/// touch its projection box (floor ignored, within `PLANE_TOLERANCE_M` and
/// 2τ, `ProjectionBox::touches`): the stage's sets. The capture is the same
/// either way: a ray reaching a hull off the box, a tolerance hit beside it
/// included, has left the box for good, so it ends outside it or misses
/// whether that hull is kept or excluded. Behind an earlier excluded brush
/// both take the leak guard on that brush; with none, the kept hull's hit
/// and the leak guard on the excluded hull read the same face at the same
/// distance. Hits at one distance are taken in triangle order either way, so
/// a tie with a kept face at a seam reads the same face too. So the work,
/// and the key's share of the brushes, shrink to what each box holds. The
/// rule reads `constants`, the instance the stage keys.
pub(crate) fn classify_probes_within_boxes(
    scene: &ExclusionScene<'_>,
    probes: &[PlacedProbe],
    constants: &ExclusionConstants,
) -> Vec<Vec<u32>> {
    classify(scene, probes, constants, |projection_box, brush| {
        projection_box.touches(&brush.aabb)
    })
}

/// The rule under `constants` over the brushes `in_scope` admits for each
/// probe's box.
fn classify(
    scene: &ExclusionScene<'_>,
    probes: &[PlacedProbe],
    constants: &ExclusionConstants,
    in_scope: impl Fn(&ProjectionBox, &BrushVolume) -> bool,
) -> Vec<Vec<u32>> {
    debug_assert_eq!(scene.capture_override.len(), scene.brush_volumes.len());
    debug_assert_eq!(scene.see_through_brushes.len(), scene.brush_volumes.len());
    debug_assert_eq!(
        scene.face_brush.len(),
        scene.geometry.face_index_ranges.len()
    );
    // Every probe the rule classifies faces up, so one frame serves them all.
    let basis = PlaneBasis::new(WATER_REFLECTOR_NORMAL);
    let extents: Vec<BrushExtents> = scene
        .brush_volumes
        .iter()
        .map(|brush| BrushExtents::of(&brush.aabb, basis.normal))
        .collect();
    let downward = downward_faces(scene, &basis, constants.underside_max_normal_dot);
    probes
        .iter()
        .map(|probe| {
            if !classifies(probe) {
                return Vec::new();
            }
            let width = water_width(probe);
            let threshold = constants.size_threshold(width);
            let floor = constants.thin_floor_for(ScreenSpaceLayers::of(probe), width);
            let reflector =
                bound_reflectors(scene.environment_volumes, scene.world_faces, probe, &basis);
            let projection_box = ProjectionBox::of(probe);
            (0..scene.brush_volumes.len())
                .filter(|&brush| !scene.see_through_brushes[brush])
                .filter(|&brush| in_scope(&projection_box, &scene.brush_volumes[brush]))
                .filter(|&brush| {
                    let capture = scene
                        .capture_override
                        .get(brush)
                        .copied()
                        .unwrap_or_default();
                    match capture {
                        ReflectionCapture::Always => false,
                        ReflectionCapture::Never => true,
                        ReflectionCapture::Auto => {
                            excluded_by_rule(extents[brush], threshold, floor, || {
                                has_underside(&downward[brush], &reflector, &basis)
                            })
                        }
                    }
                })
                .map(|brush| brush as u32)
                .collect()
        })
        .collect()
}

/// Whether the rule classifies `probe`'s brushes: when it faces up, binding
/// water, a glossy floor or both. The rule is a compile-time size rule keyed
/// to facing alone (`context/lib/resource_management.md` §5.2, Runtime-blind):
/// a probe binding walls, ceilings or slopes captures every static brush, a
/// `Never` one too. Classification measures in the up-facing frame
/// ([`WATER_REFLECTOR_NORMAL`]), and the leak guard's projection box ignores
/// its floor below, which holds only for up-facing probes.
pub(crate) fn classifies(probe: &PlacedProbe) -> bool {
    probe.facing.is_up()
}

/// W: the side of a square holding the probe's bound reflector, its water
/// and glossy floor, in metres.
pub(crate) fn water_width(probe: &PlacedProbe) -> f64 {
    probe.bound_area.max(0.0).sqrt()
}

/// [`ExclusionConstants::size_threshold`] under the production constants.
#[cfg(test)]
pub(crate) fn size_threshold(width: f64) -> f64 {
    ExclusionConstants::PRODUCTION.size_threshold(width)
}

/// [`ExclusionConstants::floor_ratio`] under the production constants.
#[cfg(test)]
pub(crate) fn floor_ratio() -> f64 {
    ExclusionConstants::PRODUCTION.floor_ratio()
}

/// [`ExclusionConstants::thin_floor`] under the production constants.
#[cfg(test)]
pub(crate) fn thin_floor(width: f64) -> f64 {
    ExclusionConstants::PRODUCTION.thin_floor(width)
}

/// A hull's size against a reflector normal, measured on its axis-aligned
/// bounds, so a rotated brush reads up to √2 wider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BrushExtents {
    /// The longest box edge projected into the reflector's plane. For an
    /// axis-aligned normal, the longest in-plane axis extent: for water, the
    /// longest horizontal extent; for a wall, vertical or along the wall.
    pub size: f64,
    /// The box's extent along the normal.
    pub thinness: f64,
}

impl BrushExtents {
    pub(crate) fn of(aabb: &Aabb, normal: DVec3) -> Self {
        let n = normal.normalize();
        let extent = (aabb.max - aabb.min).max(DVec3::ZERO);
        let size = (0..3)
            .map(|axis| extent[axis] * (1.0 - n[axis] * n[axis]).max(0.0).sqrt())
            .fold(0.0, f64::max);
        Self {
            size,
            thinness: extent.dot(n.abs()),
        }
    }
}

/// The automatic rule; `has_underside` runs only for a brush the size and
/// floor would exclude.
pub(crate) fn excluded_by_rule(
    extents: BrushExtents,
    threshold: f64,
    floor: f64,
    has_underside: impl FnOnce() -> bool,
) -> bool {
    extents.size < threshold && extents.thinness >= floor && !has_underside()
}
