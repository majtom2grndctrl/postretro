//! What the level held beside the running one makes resident before a swap: the
//! seam's own cells, which any arrival through it draws from, and where a local
//! player who would start elsewhere looks around.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Two loads)

use std::collections::BTreeSet;
use std::f32::consts::{FRAC_PI_2, PI};

use glam::Vec3;
use postretro_level_loader::LevelWorld;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::Viewer;
use super::arrivals::MappedArrival;
use super::promotions::PromotionScene;
use crate::App;
use crate::app::world_less_frame::HeldLevelView;
use crate::camera::RenderCamera;
use crate::render::Renderer;
use crate::session::level_streaming::{LevelFrame, StreamingView};
use crate::startup::level_loads::HeldBundle;
use crate::streaming::cell_demand::CellDemand;

/// What a settle answer is about: the load, the seam it is for, and the start
/// the local player would take from outside that seam. An answer for one key
/// says nothing of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SettleKey {
    pub(crate) generation: u64,
    /// The running level's seam.
    pub(crate) seam: u16,
    pub(crate) start: Option<u32>,
}

/// The cells the held level streams for, each as if drawn, so that each one is
/// among what its settle waits for.
#[derive(Debug)]
pub(crate) struct SettleTarget {
    pub(crate) key: SettleKey,
    /// Where its baked demand is read.
    pub(crate) camera_cell: u32,
    pub(crate) cells: VisibleCells,
    pub(crate) promotions: PromotionScene,
}

/// A little past a right angle: a pitch stops short of vertical, so faces of
/// exactly one would leave a sliver between them.
const FACE_FOV: f32 = FRAC_PI_2 * 1.05;

/// Yaw and pitch of six views that see every way between them.
const FACES: [(f32, f32); 6] = [
    (0.0, 0.0),
    (FRAC_PI_2, 0.0),
    (PI, 0.0),
    (-FRAC_PI_2, 0.0),
    (0.0, FRAC_PI_2),
    (0.0, -FRAC_PI_2),
];

impl HeldBundle {
    /// This level's part of a Running frame's streaming step. `None` before a
    /// frame named its cells, and without a set to stream into.
    pub(crate) fn settle_frame(&self) -> Option<LevelFrame<'_>> {
        let target = self.settle_target.as_ref()?;
        let cells = &target.cells;
        Some(LevelFrame {
            set: self.bundle.set?,
            level: &self.bundle.world,
            view: StreamingView {
                visible_cells: cells,
                main_visible_cells: cells,
                sh_visible_cells: cells,
                camera_cell: Some(target.camera_cell as usize),
                path: VisibilityPath::PrlPortal {
                    walk_reach: self.bundle.world.cell_count() as u32,
                },
                mirror_is_optional: false,
            },
            settling: true,
            movers: self.bundle.view.mover_travel(),
        })
    }
}

impl App {
    /// What the held level must settle on for `arrivals` through `seam`. A
    /// start counts once someone is in the seam or waits in it: until then the
    /// player walking up to it would settle a start they are about to give up.
    pub(crate) fn settle_key(&self, seam: u16, arrivals: &[MappedArrival]) -> SettleKey {
        let crosses =
            self.seam_transition.wait_open() || arrivals.iter().any(|arrival| arrival.inside_seam);
        let mut arrivals = arrivals.iter().filter(|_| crosses);
        let local = arrivals.find(|arrival| arrival.viewer == Viewer::Local);
        self.settle_key_from(seam, local.and_then(|arrival| arrival.start))
    }

    /// [`Self::settle_key`] with the local player at `start`; `None` with
    /// nobody crossing.
    pub(super) fn settle_key_from(&self, seam: u16, start: Option<u32>) -> SettleKey {
        SettleKey {
            generation: self.level_loads.active_generation().unwrap_or_default(),
            seam,
            start,
        }
    }

    /// Turn the held level's streaming to `key`'s cells. The frame's streaming
    /// step then runs it after the running level's drains, on what they leave
    /// of the frame's one budget. The cells are worked out once a key.
    pub(crate) fn drive_held_level(&mut self, key: &SettleKey) {
        let generation = self.level_loads.active_generation();
        let Some(held) = self.level_loads.held() else {
            return;
        };
        let driven = held.settle_target.as_ref();
        if generation != Some(key.generation) || driven.is_some_and(|target| target.key == *key) {
            return;
        }
        let target = self.settle_target(key);
        if let Some(held) = self.level_loads.held_mut() {
            held.settle_target = target;
        }
    }

    /// The last frame drove the held level to `key`'s cells.
    pub(super) fn held_level_is_driven_to(&self, key: &SettleKey) -> bool {
        let held = self.level_loads.held();
        let driven = held.and_then(|held| held.settle_target.as_ref());
        driven.is_some_and(|target| target.key == *key)
    }

    #[cfg(test)]
    pub(crate) fn held_settled(&self, key: &SettleKey) -> bool {
        self.held_level_is_driven_to(key) && self.held_level_has_settled()
    }

    /// Whether the held level holds all the last frame drove it to, lit, and lit
    /// for the lights its first frame would promote. False before one did.
    pub(crate) fn held_level_has_settled(&self) -> bool {
        self.level_loads.held().is_some_and(|held| {
            let lit = |renderer: &Renderer| {
                let set = held.bundle.set;
                set.is_none_or(|set| renderer.held_promotions_composed(set))
            };
            held.settle_target.is_some()
                && self.settle_answer(held.bundle.set).0.settled()
                && self.renderer.as_ref().is_none_or(lit)
        })
    }

    fn settle_target(&mut self, key: &SettleKey) -> Option<SettleTarget> {
        let (camera_cell, mut cells) = {
            let world = &self.level_loads.held_bundle()?.world;
            let held = self.held_seam()?;
            let windows = world.seam_windows.as_ref()?;
            let window = windows.record_for(usize::from(held.index))?;
            // A seam whose brushes reach into no cell has its region alone: its
            // first cell's demand fits the window's pools, as any one cell's.
            let seam = match window.seam_cells.is_empty() {
                true => window.region_cells.get(..1)?,
                false => &window.seam_cells,
            };
            let mut cells = BTreeSet::new();
            for &cell in seam {
                add_baked_demand(world, cell, &mut cells);
            }
            (*seam.first()?, cells)
        };
        self.stand_held_movers();
        let seen_first = match key.start {
            None => Vec::new(),
            Some(_) => self.add_views_from_the_start(&mut cells),
        };
        let cells: Vec<u32> = cells.into_iter().collect();
        let bundle = self.level_loads.held_bundle()?;
        Some(SettleTarget {
            key: *key,
            camera_cell,
            promotions: PromotionScene::over(bundle, &cells, &seen_first),
            cells: VisibleCells::Culled(cells),
        })
    }

    /// The held level's movers light it from where they spawn.
    fn stand_held_movers(&mut self) {
        let Some(bundle) = self.level_loads.held_bundle_mut() else {
            return;
        };
        let mut view = std::mem::take(&mut bundle.view);
        if let (Some(held), Some(bundle)) = (self.held_seam(), self.level_loads.held_bundle()) {
            view.stand_movers(held.movers, &bundle.world);
        }
        if let Some(bundle) = self.level_loads.held_bundle_mut() {
            bundle.view = view;
        }
    }

    /// All the first player could see from their start, whichever way they
    /// face as they appear there. The cells they see as the level presents them.
    fn add_views_from_the_start(&mut self, cells: &mut BTreeSet<u32>) -> Vec<u32> {
        let Some((pose, cell)) = self.held_level().map(|level| {
            let pose = self.bundle_first_start(level).pose;
            (pose, level.world.locate_cell(pose.position) as u32)
        }) else {
            return Vec::new();
        };
        if let Some(bundle) = self.level_loads.held_bundle() {
            add_baked_demand(&bundle.world, cell, cells);
        }
        let faces = FACES.map(|(yaw, pitch)| HeldLevelView {
            camera: RenderCamera::with_base_hfov(
                pose.position,
                1.0,
                yaw,
                pitch,
                0.0,
                Vec3::ZERO,
                0.0,
                FACE_FOV,
            ),
        });
        // The pose they present goes last: the mirror it picks is the one the
        // level's commit takes over.
        let presented = pose.held_view(self.camera.aspect());
        for view in &faces {
            cells.extend(self.held_cells_seen_from(view));
        }
        let seen_first = self.held_cells_seen_from(&presented);
        cells.extend(&seen_first);
        seen_first
    }
}

/// `cell`, and every cell its baked demand holds at the lead play starts with:
/// what the level's window was sized for.
fn add_baked_demand(world: &LevelWorld, cell: u32, cells: &mut BTreeSet<u32>) {
    cells.insert(cell);
    let Some(baked) = &world.cell_residency_set else {
        return;
    };
    let lead = CellDemand::new(baked.max_lead).lead();
    let entries = baked.entries_for(cell as usize).iter();
    cells.extend(
        entries
            .filter(|entry| entry.lead <= lead)
            .map(|entry| entry.cell_id),
    );
}
