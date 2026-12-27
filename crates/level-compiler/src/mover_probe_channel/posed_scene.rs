// One mover posed at one pose for the SH base's rays: its solid (the
// static tracer's own hit test over its sides, its brushes' half-spaces for
// origins inside them) and patches on its sides.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Mover probe channel)

use std::sync::Arc;

use glam::{DVec3, Vec3};

use super::posed_solid::{PosedHit, PosedSolid};
use crate::geometry::GeometryResult;
use crate::lightmap_bake::{RAY_EPSILON, emitter_radius, hard_ray_target};
use crate::lightmap_layer::EMITTER_SLACK;
use crate::map_data::{LightType, MapLight};
use crate::mover_light_gate::{BOX_SLACK_M, segment_may_touch_box};
use crate::partition::Aabb;
use crate::ray_traversal::AtSky;
use crate::surface_materials::stats::BounceMaterials;
use crate::surface_radiance::{PatchCountExceeded, PatchSet};

/// The posed mover for the SH base: its solid, which every posed ray and
/// shadow segment meets ([`PosedSolid`]), and a patch set over its sides.
pub(crate) struct PosedScene {
    /// The pose's index along the mover's path: 0 the first terminus, the
    /// last index the last.
    pub(crate) pose: usize,
    solid: Arc<PosedSolid>,
    pub(crate) patches: PatchSet,
}

impl PosedScene {
    /// A mover posed at pose `pose` as `solid`, with patches over its sides.
    pub(crate) fn new(solid: Arc<PosedSolid>, pose: usize) -> Result<Self, PatchCountExceeded> {
        let patches = PatchSet::try_build(solid.geometry())?;
        Ok(Self {
            pose,
            solid,
            patches,
        })
    }

    /// Whether the shadow segment touches a posed brush: the posed half of
    /// a patch's shadow ray, met as the static tracer meets a static brush
    /// ([`PosedSolid::segment_blocked`]). A patch buried in a posed brush
    /// starts in solid and goes dark.
    pub(crate) fn segment_blocked(
        &self,
        world: &GeometryResult,
        from: Vec3,
        to: Vec3,
        at_sky: AtSky,
    ) -> bool {
        self.solid.segment_blocked(world, from, to, at_sky)
    }

    /// Whether any soft-visibility sample segment from `point` (lifted
    /// along its normal by at most [`RAY_EPSILON`]) toward `light` can meet
    /// the pose. Every target lies within a ball about one centre: the
    /// emitter sphere of a point, spot or area light, the cone's far cap of
    /// a sun; so every segment lies within that radius of the centre segment.
    pub(crate) fn may_shadow(&self, point: Vec3, light: &MapLight) -> bool {
        let radius = f64::from(emitter_radius(light).max(0.0));
        let (centre, reach) = match light.light_type {
            LightType::Point | LightType::Spot => (light.origin, radius),
            // Its targets lie on its polygons, lifted by the tracer
            // tolerance: inside the emitter sphere with its 1 mm slack.
            LightType::Area => {
                let (centre, radius) = light.emitter_sphere();
                (centre, radius + EMITTER_SLACK)
            }
            LightType::Directional => {
                let centre = hard_ray_target(point, light).as_dvec3();
                let length = centre.distance(point.as_dvec3());
                // A chord of the cone's cap is at most its arc.
                (centre, length * (radius.to_radians() * 0.5) * 1.01 + 1.0e-3)
            }
        };
        let bounds = self.solid.bounds();
        let grow = DVec3::splat(reach + f64::from(RAY_EPSILON));
        let grown = Aabb {
            min: bounds.min - grow,
            max: bounds.max + grow,
        };
        segment_may_touch_box(point.as_dvec3(), centre, &grown)
    }

    /// Whether `light` can shade anything whose shadow segments meet the
    /// pose: a point or spot whose range ball (or emitter sphere) misses
    /// the pose's bounds cannot, since every segment it shades along lies
    /// inside that ball.
    pub(crate) fn light_may_reach(&self, light: &MapLight) -> bool {
        match light.light_type {
            LightType::Directional => true,
            LightType::Point | LightType::Spot => {
                let reach = f64::from(light.falloff_range.max(emitter_radius(light)).max(0.0))
                    + f64::from(RAY_EPSILON)
                    + BOX_SLACK_M;
                let origin = light.origin;
                let bounds = self.solid.bounds();
                !origin.is_finite()
                    || origin.distance(origin.clamp(bounds.min, bounds.max)) <= reach
            }
            LightType::Area => {
                let (centre, radius) = light.reach_sphere();
                let reach = radius + f64::from(RAY_EPSILON) + BOX_SLACK_M;
                let bounds = self.solid.bounds();
                !centre.is_finite()
                    || centre.distance(centre.clamp(bounds.min, bounds.max)) <= reach
            }
        }
    }

    /// Whether the unbounded ray from `origin` along `dir` can come near
    /// the pose's bounds: a gather ray that cannot never meets the pose.
    pub(crate) fn may_meet_ray(&self, origin: Vec3, dir: Vec3) -> bool {
        self.solid.may_meet_ray(origin, dir)
    }

    /// Whether the pose encloses `probe`: inside one posed brush by at
    /// least the gather's lift ([`PosedSolid::encloses`]), so every lifted
    /// gather ray starts in solid. A terminus reads the base there; a mid
    /// pose stores what that gather gives, zero bounce. Its depth bakes, as
    /// the dark tile, at either.
    pub(crate) fn encloses(&self, probe: Vec3) -> bool {
        self.solid.encloses(probe)
    }

    /// The pose's nearest hit along `dir` from `origin`, nearer than
    /// `nearest` ([`PosedSolid::nearest_hit`]).
    pub(crate) fn trace(&self, origin: Vec3, dir: Vec3, nearest: f32) -> Option<PosedHit> {
        self.solid.nearest_hit(origin, dir, nearest)
    }

    /// Fold what the pose bakes from: its solid (the inside test, the
    /// posed trace and the shadow segments) and, per side in stable-id
    /// order, its texture's name in `names` (the build's texture names) and,
    /// with `materials`, that texture's resolved albedo (the patches'
    /// albedo lookup). Never a texture index, which a brush reorder that
    /// changes texture first-use order renumbers.
    pub(crate) fn fold_key(
        &self,
        hasher: &mut blake3::Hasher,
        names: &[String],
        materials: Option<&BounceMaterials>,
    ) {
        self.solid.fold_key(hasher);
        match materials {
            Some(materials) => {
                hasher.update(&[1]);
                hasher.update(&materials.saturation().to_bits().to_le_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
        let faces = &self.solid.geometry().geometry.faces;
        let order = self.solid.faces_in_stable_order();
        hasher.update(&(order.len() as u64).to_le_bytes());
        for face in order {
            let texture = faces[face].texture_index;
            let name = names.get(texture as usize).map_or("", String::as_str);
            hasher.update(&(name.len() as u64).to_le_bytes());
            hasher.update(name.as_bytes());
            if let Some(materials) = materials {
                match materials.resolved_albedo(texture) {
                    Some(albedo) => {
                        hasher.update(&[1]);
                        for c in albedo.to_array() {
                            hasher.update(&c.to_bits().to_le_bytes());
                        }
                    }
                    None => {
                        hasher.update(&[0]);
                    }
                }
            }
        }
    }

    /// Heap bytes the scene holds: its solid and patch set.
    pub(crate) fn heap_bytes(&self) -> u64 {
        self.solid.heap_bytes() + self.patches.heap_bytes()
    }
}
