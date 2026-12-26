//! Hand-built probe levels for the controller's tests: a row of 10 m cells
//! along X, probes in named cells, id-51 rows in metres.

use glam::Vec3;
use postretro_level_format::cell_residency_set::{CellResidencySetSection, ResidencyEntry};
use postretro_level_format::reflection_probes::{
    PROBE_POOL_MARGIN, ProbeBounds, ReflectionProbeClass, ReflectionProbeRelation,
    stream_pool_slots,
};
use postretro_render_cpu::reflection_probe_pool::{ProbeInstallMode, ProbeSlotMap, class_ceiling};
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::controller::{ProbeDemandFrame, ProbeResidencyController};
use super::drain::ProbeDrainPlan;
use super::tables::{PerClass, ProbeLevelTables, ProbeTableParts};
use crate::streaming::cell_demand::{DemandFrame, LEAD_UNITS_PER_METRE};

pub(super) const WATER: ReflectionProbeClass = ReflectionProbeClass::Water;
pub(super) const WORLD: ReflectionProbeClass = ReflectionProbeClass::World;
pub(super) const CELL_EDGE: f32 = 10.0;
pub(super) const PORTAL: VisibilityPath = VisibilityPath::PrlPortal { walk_reach: 1 };
pub(super) const STEP_LIMIT: VisibilityPath = VisibilityPath::PortalStepLimitFallback {
    considered: 0,
    accepted: 0,
};

/// Cell `c`'s box: x in 10c..10c+10, y 0..4, z 0..10.
pub(super) fn cell_box(cell: u32) -> ProbeBounds {
    let x = cell as f32 * CELL_EDGE;
    ProbeBounds {
        min: Vec3::new(x, 0.0, 0.0),
        max: Vec3::new(x + CELL_EDGE, 4.0, CELL_EDGE),
    }
}

/// A glossy face inside cell `c`, 1 m in from its low-X wall: from camera
/// cell `k < c` it lies `10(c-k) - 9` m away, so at 24 m a camera cell
/// reaches faces up to three cells on.
pub(super) fn face_in(cell: u32) -> ProbeBounds {
    let x = cell as f32 * CELL_EDGE + 1.0;
    ProbeBounds {
        min: Vec3::new(x, 0.0, 1.0),
        max: Vec3::new(x + 1.0, 0.0, 2.0),
    }
}

#[derive(Debug, Clone)]
pub(super) struct FixtureProbe {
    pub(super) water: bool,
    pub(super) world_faces: Vec<ProbeBounds>,
    /// The relation's cells: those its bound faces touch.
    pub(super) cells: Vec<u32>,
}

/// A water probe whose faces touch `cells`.
pub(super) fn water(cells: &[u32]) -> FixtureProbe {
    FixtureProbe {
        water: true,
        world_faces: Vec::new(),
        cells: cells.to_vec(),
    }
}

/// A world probe with one glossy face in each of `cells`.
pub(super) fn world(cells: &[u32]) -> FixtureProbe {
    FixtureProbe {
        water: false,
        world_faces: cells.iter().map(|&cell| face_in(cell)).collect(),
        cells: cells.to_vec(),
    }
}

/// A probe binding water and a glossy face in each of `cells`.
pub(super) fn mixed(cells: &[u32]) -> FixtureProbe {
    FixtureProbe {
        water: true,
        ..world(cells)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Fixture {
    pub(super) cell_count: u32,
    pub(super) probes: Vec<FixtureProbe>,
    /// `(camera cell, cell, lead metres)`.
    pub(super) rows: Vec<(u32, u32, u32)>,
    pub(super) max_lead_metres: u32,
    pub(super) pinned_cells: Vec<u32>,
    pub(super) priority: Vec<u8>,
    pub(super) bounds: PerClass<u32>,
    pub(super) reflection_distance: f32,
}

impl Fixture {
    /// `cell_count` cells, every camera cell's id-51 list its own cell alone,
    /// bounds large enough that each pool holds every probe of its class.
    pub(super) fn new(cell_count: u32, probes: Vec<FixtureProbe>) -> Self {
        Self {
            cell_count,
            rows: (0..cell_count).map(|cell| (cell, cell, 0)).collect(),
            probes,
            max_lead_metres: 32,
            pinned_cells: Vec::new(),
            priority: vec![0; cell_count as usize],
            bounds: PerClass {
                water: 1000,
                world: 1000,
            },
            reflection_distance: 24.0,
        }
    }

    pub(super) fn rows(mut self, rows: &[(u32, u32, u32)]) -> Self {
        self.rows = rows.to_vec();
        self
    }

    /// The smallest bounds whose pools, at the shared margin, reach `water`
    /// and `world` slots. Two through five and seven on are exact; the
    /// class's probe count caps them too. Tests assert the slots they need.
    pub(super) fn pools(mut self, water: u32, world: u32) -> Self {
        let bound = |slots: u32| {
            (0..)
                .find(|&bound| PROBE_POOL_MARGIN.of(bound) >= slots)
                .expect("some bound reaches any slot count")
        };
        self.bounds = PerClass {
            water: bound(water),
            world: bound(world),
        };
        self
    }

    pub(super) fn residency_set(&self) -> CellResidencySetSection {
        let mut offsets = vec![0];
        let mut entries = Vec::new();
        for camera in 0..self.cell_count {
            let mut range: Vec<ResidencyEntry> = self
                .rows
                .iter()
                .filter(|row| row.0 == camera)
                .map(|&(_, cell_id, lead)| ResidencyEntry {
                    lead: lead * LEAD_UNITS_PER_METRE,
                    cell_id,
                })
                .collect();
            range.sort();
            entries.extend(range);
            offsets.push(entries.len() as u32);
        }
        CellResidencySetSection {
            max_lead: self.max_lead_metres * LEAD_UNITS_PER_METRE,
            offsets,
            entries,
        }
    }

    pub(super) fn relation(&self) -> ReflectionProbeRelation {
        let mut offsets = vec![0];
        let mut cells = Vec::new();
        for probe in &self.probes {
            let mut own = probe.cells.clone();
            own.sort_unstable();
            own.dedup();
            cells.extend(own);
            offsets.push(cells.len() as u32);
        }
        ReflectionProbeRelation { offsets, cells }
    }

    pub(super) fn tables(&self) -> ProbeLevelTables {
        ProbeLevelTables::new(ProbeTableParts {
            classes: self
                .probes
                .iter()
                .map(|probe| (probe.water, !probe.world_faces.is_empty()))
                .collect(),
            relation: self.relation(),
            world_faces: self
                .probes
                .iter()
                .enumerate()
                .flat_map(|(id, probe)| probe.world_faces.iter().map(move |&f| (id as u32, f)))
                .collect(),
            cell_bounds: (0..self.cell_count).map(cell_box).collect(),
            pinned_cells: self.pinned_cells.clone(),
            cell_priority: self.priority.clone(),
            bounds: self.bounds,
            slots: PerClass {
                water: self.stream_slots(WATER),
                world: self.stream_slots(WORLD),
            },
            reflection_distance: self.reflection_distance,
        })
        .expect("a fixture's tables are valid")
    }

    /// The class's stream pool as the renderer sizes a usable layout.
    fn stream_slots(&self, class: ReflectionProbeClass) -> usize {
        let members = self
            .probes
            .iter()
            .filter(|probe| match class {
                ReflectionProbeClass::Water => probe.water,
                ReflectionProbeClass::World => !probe.world_faces.is_empty(),
            })
            .count();
        stream_pool_slots(self.bounds[class], class_ceiling(class), members)
    }

    pub(super) fn controller(&self) -> ProbeResidencyController {
        ProbeResidencyController::new(self.tables())
    }
}

/// One frame's view: the camera cell, the path, the main view's drawn cells
/// and, separately, every cell the frame draws (the planar mirror's
/// included), at lead L in metres.
#[derive(Debug, Clone)]
pub(super) struct View {
    pub(super) camera: u32,
    pub(super) path: VisibilityPath,
    pub(super) main: Vec<u32>,
    pub(super) mirror: Vec<u32>,
    pub(super) lead_metres: u32,
}

/// A portal-walk view from `camera` drawing `main`, at the default 16 m.
pub(super) fn view(camera: u32, main: &[u32]) -> View {
    View {
        camera,
        path: PORTAL,
        main: main.to_vec(),
        mirror: Vec::new(),
        lead_metres: 16,
    }
}

/// Drives `controller` one frame through `view` at `now`.
pub(super) fn step(
    controller: &mut ProbeResidencyController,
    set: &CellResidencySetSection,
    view: &View,
    now: f64,
) {
    let main = VisibleCells::Culled(view.main.clone());
    let mut drawn: Vec<u32> = view.main.iter().chain(&view.mirror).copied().collect();
    drawn.sort_unstable();
    drawn.dedup();
    let drawn = VisibleCells::Culled(drawn);
    controller
        .update(
            ProbeDemandFrame {
                cells: DemandFrame {
                    residency_set: set,
                    camera_cell: view.camera,
                    path: view.path,
                    visible_cells: &drawn,
                    lead: view.lead_metres * LEAD_UNITS_PER_METRE,
                    main_view_cells: None,
                },
                main_view_cells: &main,
            },
            now,
        )
        .expect("a fixture frame is valid");
}

/// Both classes' pools as the renderer holds them: a slot map per class fed
/// every plan the controller makes.
pub(super) struct Pools {
    pub(super) maps: PerClass<ProbeSlotMap>,
}

impl Pools {
    pub(super) fn new(controller: &ProbeResidencyController, probe_count: usize) -> Self {
        let tables = controller.tables();
        Self {
            maps: PerClass {
                water: ProbeSlotMap::new(probe_count, tables.slots(WATER)),
                world: ProbeSlotMap::new(probe_count, tables.slots(WORLD)),
            },
        }
    }

    /// Plans one drain of `class` over `ready` and applies it to the slot
    /// map, which must refuse nothing; its installs land at once.
    pub(super) fn drain(
        &mut self,
        controller: &mut ProbeResidencyController,
        class: ReflectionProbeClass,
        ready: &[u32],
    ) -> ProbeDrainPlan {
        let plan = controller.plan_drain(class, ready);
        let batch = self.maps[class].plan(&plan.evict, &plan.install, ProbeInstallMode::Settled);
        assert!(
            batch.refused.is_empty(),
            "the slot map refused {:?}",
            batch.refused
        );
        for &probe in &plan.install {
            controller.mark_landed(class, probe);
        }
        plan
    }

    /// Reads every wanted probe of both classes and drains them.
    pub(super) fn fill(&mut self, controller: &mut ProbeResidencyController) {
        for class in ReflectionProbeClass::ALL {
            let wanted: Vec<u32> = controller.wanted(class).collect();
            self.drain(controller, class, &wanted);
        }
    }
}

/// Sorted probes of `class` the controller gives a slot.
pub(super) fn residents(
    controller: &ProbeResidencyController,
    class: ReflectionProbeClass,
) -> Vec<u32> {
    (0..controller.tables().probe_count() as u32)
        .filter(|&probe| controller.is_planned(class, probe))
        .collect()
}

/// Sorted read targets of `class`.
pub(super) fn targets(
    controller: &ProbeResidencyController,
    class: ReflectionProbeClass,
) -> Vec<u32> {
    let mut targets: Vec<u32> = controller.target_classes(class).map(|(p, _)| p).collect();
    targets.sort_unstable();
    targets
}
