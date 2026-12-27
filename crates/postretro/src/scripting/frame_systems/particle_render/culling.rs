// Which billboards each view keeps: per-view cell masks and the frustum tests.
// See: context/lib/rendering_pipeline.md §7.3a, §7.4

use glam::{Vec3, Vec4};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::planar_reflection::MirrorCamera;
use postretro_visibility::{Frustum, VisibleCells};

/// One view's visible cells as a bit per cell, refilled each frame into
/// retained words, so each billboard's membership test is constant-time.
#[derive(Default)]
pub(super) struct CellMask {
    pub(super) words: Vec<u64>,
    /// Whether the view culls by cell: it has a cell list and a world to
    /// locate positions in. Otherwise every position is in it.
    culls: bool,
}

impl CellMask {
    pub(super) fn fill(&mut self, visible: &VisibleCells, world: Option<&LevelWorld>) {
        self.words.clear();
        self.culls = match (visible, world) {
            (VisibleCells::Culled(cells), Some(_)) => {
                let end = cells.iter().max().map_or(0, |&cell| cell as usize + 1);
                self.words.resize(end.div_ceil(64), 0);
                for &cell in cells {
                    self.words[cell as usize / 64] |= 1 << (cell % 64);
                }
                true
            }
            _ => false,
        };
    }

    pub(super) fn clear(&mut self) {
        self.words.clear();
        self.culls = false;
    }

    fn admits(&self, cell: u32) -> bool {
        !self.culls
            || self
                .words
                .get(cell as usize / 64)
                .is_some_and(|word| (word >> (cell % 64)) & 1 != 0)
    }
}

/// The main view's cells and, on a frame it draws, the planar mirror's.
#[derive(Default)]
pub(super) struct ViewCells {
    pub(super) main: CellMask,
    pub(super) mirror: CellMask,
}

impl ViewCells {
    /// Which of the views still wanting a billboard hold its own position's
    /// cell. One locator descent serves both views, and none runs when no
    /// wanting view culls by cell.
    pub(super) fn hold(
        &self,
        world: Option<&LevelWorld>,
        position: Vec3,
        main: bool,
        mirror: bool,
    ) -> (bool, bool) {
        if !(main && self.main.culls) && !(mirror && self.mirror.culls) {
            return (main, mirror);
        }
        let cell = world
            .expect("cell culling requires a loaded world")
            .locate_cell(position) as u32;
        (
            main && self.main.admits(cell),
            mirror && self.mirror.admits(cell),
        )
    }
}

/// The planar mirror's cull for pool particles: its cull frustum's six
/// planes (cropped to the selected plane) and its water clip plane,
/// normalized, inward.
pub(super) struct MirrorParticleCull {
    planes: [Vec4; 7],
}

impl MirrorParticleCull {
    pub(super) fn new(camera: &MirrorCamera) -> Self {
        let mut planes = [camera.clip_plane; 7];
        planes[..6].copy_from_slice(&camera.cull_planes());
        for plane in &mut planes {
            let length = plane.truncate().length();
            if length > 0.0 && length.is_finite() {
                *plane /= length;
            }
        }
        Self { planes }
    }

    /// Whether a quad of `size` at `position` lies wholly outside: its
    /// circumradius past any plane, as [`quad_outside_frustum`] tests.
    pub(super) fn rejects(&self, position: Vec3, size: f32) -> bool {
        let radius = size.abs() * std::f32::consts::FRAC_1_SQRT_2 + 1.0e-4;
        self.planes
            .iter()
            .any(|plane| plane.truncate().dot(position) + plane.w < -radius)
    }
}

/// The shader expands a square with half-side `size / 2` then rotates it in the
/// camera plane. Its circumradius bounds every corner at every rotation.
pub(super) fn quad_outside_frustum(position: Vec3, size: f32, frustum: &Frustum) -> bool {
    let radius = size.abs() * std::f32::consts::FRAC_1_SQRT_2 + 1.0e-4;
    frustum
        .planes
        .iter()
        .any(|plane| plane.normal.dot(position) + plane.dist < -radius)
}
