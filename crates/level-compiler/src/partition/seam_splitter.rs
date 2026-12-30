// Level seams' splitters in the occluder tier: where the open space of a
// seamless seam's cell runs on past the seam's brush, the brush's side cuts it.
// See: context/lib/build_pipeline.md §Compiler pipeline

use glam::DVec3;
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_format::seams::{SeamMode, SeamsSection};

use super::brush_bsp::REGION_CLASSIFICATION_EPSILON;
use super::occluder_classify::OpenSpace;
use super::region_polytope::RegionPolytope;
use super::types::Aabb;

/// How far open space may run past a seam brush's side before the side cuts
/// it. A brush drawn a little short of a wall or door must not get a thin cell
/// there: it would lie outside the seam in plain view, and the seam would never
/// cross.
pub const SEAM_SLACK_M: f64 = 1.0;

/// A plane whose normal rises or falls by more than this is no side. Only sides
/// cut: a cut along a brush's top would put a player's eye above a low brush
/// outside the seam.
const SIDE_MAX_RISE: f64 = 0.02;

/// One brush of a seamless seam, its planes facing outward.
#[derive(Debug, Clone)]
pub struct SeamBrush {
    planes: Vec<(DVec3, f64)>,
    bounds: Aabb,
}

impl SeamBrush {
    /// The brushes that shape cells: every seamless seam's. A classic seam loads
    /// behind a screen, so which cells it holds shows nowhere.
    pub fn of_seams(seams: &SeamsSection) -> Vec<Self> {
        seams
            .seams
            .iter()
            .filter(|seam| seam.mode == SeamMode::Seamless)
            .flat_map(|seam| &seam.brushes)
            .map(Self::of)
            .collect()
    }

    fn of(brush: &EnvironmentBrush) -> Self {
        let plane = |normal: [f32; 3], distance: f32| {
            (DVec3::from(normal.map(f64::from)), f64::from(distance))
        };
        Self {
            planes: brush
                .planes
                .iter()
                .map(|p| plane(p.normal, p.distance))
                .collect(),
            bounds: Aabb {
                min: DVec3::from(brush.aabb_min.map(f64::from)),
                max: DVec3::from(brush.aabb_max.map(f64::from)),
            },
        }
    }

    fn overlaps(&self, bounds: &Aabb) -> bool {
        self.bounds.min.cmplt(bounds.max).all() && bounds.min.cmplt(self.bounds.max).all()
    }

    fn sides(&self) -> impl Iterator<Item = (DVec3, f64)> + '_ {
        self.planes
            .iter()
            .copied()
            .filter(|(normal, _)| normal.y.abs() <= SIDE_MAX_RISE)
    }
}

/// The seam brushes against the open space they stand in: the one rule for
/// where a side cuts, read by the tier build and by the collapse that keeps its
/// cuts.
pub struct SeamCuts<'a> {
    brushes: &'a [SeamBrush],
    space: OpenSpace<'a>,
}

impl<'a> SeamCuts<'a> {
    pub fn new(brushes: &'a [SeamBrush], space: OpenSpace<'a>) -> Self {
        Self { brushes, space }
    }

    /// The sides that cut `region`: each of a brush that reaches the region's
    /// open space, where open space straight ahead of the side runs more than
    /// [`SEAM_SLACK_M`] past it. Space off to one side is not ahead: a hall past
    /// a brush's end would otherwise cut off the slack along its length.
    pub(crate) fn sides_cutting(&self, region: &RegionPolytope) -> Vec<(DVec3, f64)> {
        // Shrunk, so what only touches the region is not in it.
        let region = region.inset(REGION_CLASSIFICATION_EPSILON);
        let bounds = region.vertex_aabb();
        self.brushes
            .iter()
            .filter(|brush| brush.overlaps(&bounds))
            .filter(|brush| {
                self.space
                    .any_open_in(behind(region.clone(), brush.planes.iter().copied()))
            })
            .flat_map(|brush| {
                brush.sides().filter(|&side| {
                    let (normal, distance) = side;
                    let past = distance + SEAM_SLACK_M + REGION_CLASSIFICATION_EPSILON;
                    let others = brush.sides().filter(|&other| other != side);
                    self.space
                        .any_open_in(behind(region.clip(normal, past).0, others))
                })
            })
            .collect()
    }
}

/// The part of `region` clear behind every one of `planes`.
fn behind(region: RegionPolytope, planes: impl Iterator<Item = (DVec3, f64)>) -> RegionPolytope {
    planes.fold(region, |rest, (normal, distance)| {
        rest.clip(normal, distance - REGION_CLASSIFICATION_EPSILON)
            .1
    })
}
