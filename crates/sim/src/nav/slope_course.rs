// Test courses of floors and ramps, baked and collided from the same triangles.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::{Quat, Vec3};
use postretro_foundation::{SlopeFalloffPoint, SlopeParams};
use postretro_level_compiler::map_data::NavParams;
use postretro_level_compiler::navmesh_bake::bake_navmesh;
use postretro_level_format::navmesh::NavMeshSection;

use super::NavGraph;
use super::bake_contract_tests::geo_from_triangles;
use crate::collision::{CollisionWorld, SKIN_DISTANCE};

pub(crate) const RADIUS: f32 = 0.35;
pub(crate) const HEIGHT: f32 = 1.8;
pub(crate) const STEP: f32 = 0.4;

/// Height of the ledge the ramps of [`SlopeCourse::to_ledge`] climb to.
pub(crate) const LEDGE: f32 = 3.0;
/// The long way round lies past this local Z.
pub(crate) const DETOUR_Z: f32 = 8.0;

/// Slopes of a poor climber: full speed to 35 degrees, nothing past 54.
pub(crate) fn lame() -> SlopeParams {
    SlopeParams::validated(Some(35.0), None).expect("valid slopes")
}

/// Full speed to `climb_angle`, and the points given past it.
pub(crate) fn slopes(climb_angle: f32, falloff: &[(f32, f32)]) -> SlopeParams {
    let falloff = falloff
        .iter()
        .map(|&(degrees_past, speed_scale)| SlopeFalloffPoint {
            degrees_past,
            speed_scale,
        })
        .collect();
    SlopeParams::validated(Some(climb_angle), Some(falloff)).expect("valid slopes")
}

/// Floors and ramps laid out in their own frame, ramps climbing toward +X, then
/// turned by a heading.
#[derive(Clone)]
pub(crate) struct SlopeCourse {
    turn: Quat,
    triangles: Vec<[Vec3; 3]>,
}

impl SlopeCourse {
    pub(crate) fn turned(heading_deg: f32) -> Self {
        Self {
            turn: Quat::from_rotation_y(heading_deg.to_radians()),
            triangles: Vec::new(),
        }
    }

    /// A floor, a ramp of `deg` from its edge at X 0 up to a ledge at [`LEDGE`],
    /// 4 m wide, and room to stand on both.
    pub(crate) fn to_ledge(deg: f32, heading_deg: f32) -> Self {
        let run = LEDGE / deg.to_radians().tan();
        Self::turned(heading_deg)
            .floor([-8.0, 0.0], [-2.0, 2.0], 0.0)
            .ramp([0.0, run], [-2.0, 2.0], [0.0, LEDGE])
            .floor([run, run + 8.0], [-2.0, 2.0], LEDGE)
    }

    /// [`Self::to_ledge`] with a 30 degree ramp to the same ledge 10 m aside.
    pub(crate) fn with_detour(self, deg: f32) -> Self {
        let run = LEDGE / deg.to_radians().tan();
        let long = LEDGE / 30.0_f32.to_radians().tan();
        self.floor([-8.0, 0.0], [2.0, 14.0], 0.0)
            .ramp([0.0, long], [10.0, 14.0], [0.0, LEDGE])
            .floor([long, run + 8.0], [2.0, 14.0], LEDGE)
    }

    pub(crate) fn ramp(mut self, x: [f32; 2], z: [f32; 2], y: [f32; 2]) -> Self {
        let corner = |end: usize, side: usize| self.turn * Vec3::new(x[end], y[end], z[side]);
        let [near, far] = [0, 1].map(|end| [corner(end, 0), corner(end, 1)]);
        self.triangles.push([near[0], far[1], far[0]]);
        self.triangles.push([near[0], near[1], far[1]]);
        self
    }

    pub(crate) fn floor(self, x: [f32; 2], z: [f32; 2], y: f32) -> Self {
        self.ramp(x, z, [y, y])
    }

    /// Where an agent's centre rests over the local `(x, z)` on ground of `deg`
    /// at height `y`.
    pub(crate) fn rest(&self, [x, y, z]: [f32; 3], deg: f32) -> Vec3 {
        let above = HEIGHT / 2.0 - RADIUS + (RADIUS + SKIN_DISTANCE) / deg.to_radians().cos();
        self.turn * Vec3::new(x, y + above, z)
    }

    /// `rest` partway up the ramp of `deg` that starts at X 0.
    pub(crate) fn on_ramp(&self, x: f32, z: f32, deg: f32) -> Vec3 {
        self.rest([x, x * deg.to_radians().tan(), z], deg)
    }

    /// A world point in the course's own frame.
    pub(crate) fn local(&self, point: Vec3) -> Vec3 {
        self.turn.inverse() * point
    }

    pub(crate) fn section(&self) -> NavMeshSection {
        let triangles: Vec<_> = self
            .triangles
            .iter()
            .map(|corners| corners.map(|corner| corner.to_array()))
            .collect();
        let params = NavParams {
            agent_radius: RADIUS,
            agent_height: HEIGHT,
            step_height: STEP,
            ..NavParams::default()
        };
        bake_navmesh(&geo_from_triangles(&triangles), &params).expect("the course must bake")
    }

    pub(crate) fn graph(&self) -> NavGraph {
        NavGraph::from_section(&self.section())
    }

    pub(crate) fn world(&self) -> CollisionWorld {
        let points = self.triangles.iter().flatten().copied().collect();
        let triangles = (0..self.triangles.len() as u32)
            .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
            .collect();
        CollisionWorld::from_triangles_for_test(points, triangles)
    }
}
