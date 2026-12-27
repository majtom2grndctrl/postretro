//! A seam window computed here, from a chosen cell and distance, in place of a compiled one.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

// Levels carry window records now, but a record fixes one region per seam, and
// the walk sweeps the region's cell and distance and runs on levels with no
// seam at all. So it computes its own, mirroring `plan_seam_windows` in the
// level compiler: a region of camera cells within a portal distance of one
// cell, the window that adds every portal neighbour of the region, and the
// window's bound, the worst mandatory layers of any cell in it, taken as id 58
// takes the whole map's. Change one and the other with it. The eye's cell
// alone says which side of the region the level is on.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::ops::Range;

use postretro_camera_route::camera_graph;
use postretro_level_format::cell_residency_set::{CellResidencySetSection, DEFAULT_LEAD};
use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;
use postretro_level_format::lightmap_pool::{LIGHTMAP_POOL_MARGIN, PackScratch};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::lightmap_pool::{PerPool, PoolDemand, PoolKind, PoolResize};

use super::super::LightmapLevelView;
use super::baked_set::{cell_block_ranges, mandatory_blocks};
use super::levers::WalkRegion;
use super::pool_mirror::PoolMirror;
use super::size_change_report::RegionRun;

/// Each camera cell's doors, by portal, and each portal's centre in
/// millimetres, so distances order exactly.
pub(super) struct CellGraph {
    doors: Vec<Vec<(u32, u32)>>,
    centres: Vec<[i64; 3]>,
    /// Each cell's own centre.
    hubs: Vec<[i64; 3]>,
}

fn millimetres(point: [f32; 3]) -> [i64; 3] {
    point.map(|metres| (f64::from(metres) * 1000.0).round() as i64)
}

fn apart(a: [i64; 3], b: [i64; 3]) -> u64 {
    let square: f64 = (0..3)
        .map(|axis| ((a[axis] - b[axis]) as f64).powi(2))
        .sum();
    square.sqrt().round() as u64
}

impl CellGraph {
    pub(super) fn of(world: &LevelWorld) -> Self {
        let camera = |cell: usize| !world.cells[cell].is_solid && !world.cells[cell].is_exterior;
        let mut doors = vec![Vec::new(); world.cells.len()];
        for (index, portal) in (0u32..).zip(&world.portals) {
            let (front, back) = (portal.front_cell, portal.back_cell);
            if camera(front) && camera(back) {
                doors[front].push((index, back as u32));
                doors[back].push((index, front as u32));
            }
        }
        let centre = |points: &[glam::Vec3]| {
            let sum: glam::Vec3 = points.iter().copied().sum();
            millimetres((sum / points.len().max(1) as f32).to_array())
        };
        Self {
            doors,
            centres: world.portals.iter().map(|p| centre(&p.polygon)).collect(),
            hubs: world
                .cells
                .iter()
                .map(|cell| centre(&[cell.bounds_min, cell.bounds_max]))
                .collect(),
        }
    }

    /// The cells within `metres` of `from`, walking door centre to door
    /// centre, sorted. `from` is always one.
    fn within(&self, from: u32, metres: f32) -> Vec<u32> {
        let limit = (f64::from(metres) * 1000.0).round() as u64;
        let mut best = vec![u64::MAX; self.centres.len()];
        let mut cells = vec![from];
        let mut queue = BinaryHeap::new();
        let mut open = |cell: u32, at: [i64; 3], walked: u64, queue: &mut BinaryHeap<_>| {
            for &(door, next) in &self.doors[cell as usize] {
                let far = walked + apart(at, self.centres[door as usize]);
                if far <= limit && far < best[door as usize] {
                    best[door as usize] = far;
                    queue.push(Reverse((far, door, next)));
                }
            }
        };
        open(from, self.hubs[from as usize], 0, &mut queue);
        while let Some(Reverse((walked, door, cell))) = queue.pop() {
            cells.push(cell);
            open(cell, self.centres[door as usize], walked, &mut queue);
        }
        cells.sort_unstable();
        cells.dedup();
        cells
    }

    /// `cells` and every portal neighbour of one, sorted.
    fn with_next_doors(&self, cells: &[u32]) -> Vec<u32> {
        let mut ring: Vec<u32> = cells
            .iter()
            .flat_map(|&cell| self.doors[cell as usize].iter().map(|&(_, next)| next))
            .chain(cells.iter().copied())
            .collect();
        ring.sort_unstable();
        ring.dedup();
        ring
    }
}

/// What a level's cells ask of its pools: the inputs of a window's bound.
pub(super) struct BoundInputs<'a> {
    pub(super) residency_set: &'a CellResidencySetSection,
    pub(super) cell_blocks: &'a [Range<u32>],
    pub(super) demand: &'a PoolDemand,
}

impl BoundInputs<'_> {
    /// The worst mandatory layers of any of `cells`, each pool's own maximum.
    pub(super) fn bound(&self, cells: &[u32]) -> PerPool<u32> {
        let lead = DEFAULT_LEAD.min(self.residency_set.max_lead);
        let (mut scratch, mut blocks) = (PackScratch::default(), Vec::new());
        let mut worst = PerPool::both(0);
        let mut packed = std::collections::HashSet::new();
        for &cell in cells {
            mandatory_blocks(
                self.residency_set,
                self.cell_blocks,
                cell,
                lead,
                &mut blocks,
            );
            if !packed.insert(blocks.clone()) {
                continue;
            }
            let layers = self
                .demand
                .layers_of(&blocks, LIGHTMAP_POOL_LAYER_EDGE, &mut scratch)
                .expect("a streamed level's blocks fit a layer");
            for kind in PoolKind::ALL {
                worst[kind] = worst[kind].max(layers[kind]);
            }
        }
        worst
    }
}

/// A window's bound around each of about `places` camera cells of a level,
/// spread over them, its region reaching `metres`; and a place to stand in the
/// cell. For a level that carries no windows.
pub(crate) fn window_bounds(
    world: &LevelWorld,
    metres: f32,
    places: usize,
) -> Vec<(u32, glam::Vec3, PerPool<u32>)> {
    let view = LightmapLevelView::of(world).expect("the level streams its lightmap");
    let index = view.manifest.lightmap_index();
    let demand = PoolDemand::of_indices(index, view.manifest.shadowmask_index());
    let cells = index.records.iter().map(|record| record.cell_id);
    let cell_blocks = cell_block_ranges(cells, world.cells.len());
    let inputs = BoundInputs {
        residency_set: view.residency_set,
        cell_blocks: &cell_blocks,
        demand: &demand,
    };
    let graph = CellGraph::of(world);
    let (camera_cells, _) = camera_graph(world);
    let step = (camera_cells.len() / places).max(1);
    let places = camera_cells.into_iter().step_by(step);
    let places = places.filter_map(|cell| {
        let bounds = &world.cells[cell as usize];
        let middle = (bounds.bounds_min + bounds.bounds_max) / 2.0;
        (world.locate_cell(middle) == cell as usize).then_some((cell, middle))
    });
    places
        .map(|(cell, middle)| {
            let window = graph.with_next_doors(&graph.within(cell, metres));
            (cell, middle, inputs.bound(&window))
        })
        .collect()
}

/// One seam's region and its window's size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SeamRegion {
    /// Sorted.
    pub(super) cells: Vec<u32>,
    pub(super) window_cells: usize,
    pub(super) bound: PerPool<u32>,
    /// The window's size: its bound times the pool margin, or the bound alone
    /// where the lever says so, never past the level's own first generation.
    /// The runtime's 96 MiB floor is left out: on a level whose whole pool
    /// sits under it no window is a step down.
    pub(super) layers: PerPool<u32>,
}

impl SeamRegion {
    pub(super) fn of(
        graph: &CellGraph,
        inputs: &BoundInputs<'_>,
        place: WalkRegion,
        full: PerPool<u32>,
    ) -> Self {
        let cells = graph.within(place.cell, place.metres);
        let window = graph.with_next_doors(&cells);
        let bound = inputs.bound(&window);
        Self {
            cells,
            window_cells: window.len(),
            bound,
            layers: window_layers(bound, full, place.at_bound),
        }
    }

    pub(super) fn holds(&self, cell: u32) -> bool {
        self.cells.binary_search(&cell).is_ok()
    }
}

/// A pool with anything to hold keeps two layers, as the runtime sizes one,
/// unless it stands `at_bound`.
fn window_layers(bound: PerPool<u32>, full: PerPool<u32>, at_bound: bool) -> PerPool<u32> {
    PerPool::from_fn(|kind| {
        let layers = match at_bound {
            true => bound[kind].max(1),
            false => LIGHTMAP_POOL_MARGIN.of(bound[kind]).max(2),
        };
        layers.min(full[kind])
    })
}

/// Asks each pool to shrink as the eye's cell enters the region, and to regrow
/// to its first generation as it leaves.
#[derive(Debug)]
pub(super) struct RegionSwitch {
    region: SeamRegion,
    full: PerPool<u32>,
    inside: bool,
    entries: u64,
    frames_inside: u64,
}

impl RegionSwitch {
    pub(super) fn new(region: SeamRegion, full: PerPool<u32>) -> Self {
        Self {
            region,
            full,
            inside: false,
            entries: 0,
            frames_inside: 0,
        }
    }

    pub(super) fn run(&self) -> RegionRun {
        RegionRun {
            region: self.region.clone(),
            entries: self.entries,
            frames_inside: self.frames_inside,
        }
    }

    /// Once a frame, before its drains, as the engine's seam policy runs it.
    pub(super) fn step(&mut self, eye_cell: u32, mirror: &mut PoolMirror) {
        let inside = self.region.holds(eye_cell);
        self.frames_inside += u64::from(inside);
        if inside == self.inside {
            return;
        }
        self.inside = inside;
        self.entries += u64::from(inside);
        for kind in PoolKind::ALL {
            let (window, full) = (self.region.layers[kind], self.full[kind]);
            if window == full {
                continue;
            }
            mirror.ask_resize(
                kind,
                match inside {
                    true => PoolResize::Shrink(window),
                    false => PoolResize::Regrow(full),
                },
            );
        }
    }
}

#[cfg(test)]
#[path = "seam_region_tests.rs"]
mod tests;
