// Probe-fit census: per camera cell and class, fit-set sizes at candidate reflection distances and leads, and the pool bytes they imply, as markdown for the capacity checkpoint.
// See: context/lib/resource_management.md §5.3

use std::fmt::Write;

use postretro_level_format::cell_residency_set::{CellResidencySetSection, DEFAULT_LEAD_METRES};
use postretro_level_format::cell_visibility::CELL_VISIBILITY_DISTANCE_FIXED_POINT_SCALE;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::reflection_probes::ReflectionProbeClass::{Water, World};
use postretro_level_format::reflection_probes::{
    LEVEL_PROBE_CAP, WATER_PROBE_CEILING, WORLD_PROBE_CEILING, probe_pool_tile_bytes,
    stream_pool_slots, water_probe_slot_bytes, world_probe_slot_bytes,
};

use super::super::tile::ProbeTile;
use super::fit_sets::{FitProbe, FitReach, FitScene};
use super::relation::ProbeCellRelation;

/// Candidate reflection distances in metres; `None` is no distance.
const REFLECTION_DISTANCES: [Option<f32>; 6] = [
    Some(8.0),
    Some(12.0),
    Some(16.0),
    Some(24.0),
    Some(32.0),
    None,
];
/// Candidate world-face slot ceilings.
const WORLD_CEILINGS: [usize; 4] = [256, 512, 768, 1024];
/// The water ceiling.
const WATER_CEILING: usize = WATER_PROBE_CEILING;

/// What the census reads: the relation, the placed probes' fit records, and
/// the level's id 51, cells and widened pins.
pub(crate) struct FitCensusInputs {
    pub relation: ProbeCellRelation,
    pub probes: Vec<FitProbe>,
    pub residency: Option<CellResidencySetSection>,
    pub cells: CellsSection,
    pub pinned: Vec<u32>,
}

/// Placed probes by class.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ClassCounts {
    water_only: usize,
    world_only: usize,
    mixed: usize,
}

impl ClassCounts {
    fn of(probes: &[FitProbe]) -> Self {
        let mut counts = Self::default();
        for probe in probes {
            match (probe.binds_water, probe.binds_world()) {
                (true, true) => counts.mixed += 1,
                (true, false) => counts.water_only += 1,
                (false, true) => counts.world_only += 1,
                (false, false) => {}
            }
        }
        counts
    }

    fn water(&self) -> usize {
        self.water_only + self.mixed
    }

    fn world(&self) -> usize {
        self.world_only + self.mixed
    }

    fn total(&self) -> usize {
        self.water_only + self.world_only + self.mixed
    }

    /// What the old level cap keeps: probes binding water first, world-only
    /// probes in the room they leave (`resource_management.md` §5.4, Cap).
    /// Authored water past the cap would refuse the build instead.
    fn kept_at_level_cap(&self) -> (usize, usize) {
        let water = self.water().min(LEVEL_PROBE_CAP);
        (water, self.world_only.min(LEVEL_PROBE_CAP - water))
    }
}

/// One class's fit-set sizes over camera cells.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SizeStats {
    max: usize,
    worst_cell: u32,
    p99: usize,
    p90: usize,
    median: usize,
    mean: f64,
    /// Camera cells whose set passes 256.
    over_256: usize,
}

impl SizeStats {
    /// Over `(camera cell, size)` pairs, cells ascending; the worst cell is
    /// the lowest id at the maximum. Percentiles by nearest rank.
    fn of(sizes: &[(u32, usize)]) -> Self {
        let mut sorted: Vec<usize> = sizes.iter().map(|&(_, size)| size).collect();
        sorted.sort_unstable();
        let rank = |p: f64| {
            let at = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
            sorted.get(at.saturating_sub(1)).copied().unwrap_or(0)
        };
        let (worst_cell, max) = sizes.iter().fold((u32::MAX, 0), |(cell, max), &(c, size)| {
            if size > max || cell == u32::MAX {
                (c, size)
            } else {
                (cell, max)
            }
        });
        Self {
            max,
            worst_cell,
            p99: rank(99.0),
            p90: rank(90.0),
            median: rank(50.0),
            mean: sorted.iter().sum::<usize>() as f64 / sorted.len().max(1) as f64,
            over_256: sorted.iter().filter(|&&size| size > 256).count(),
        }
    }
}

/// A lead the census reports at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lead {
    /// Every id-51 entry: the section's maximum lead.
    Max,
    /// The runtime's default lead.
    Default,
}

impl Lead {
    const ALL: [Lead; 2] = [Lead::Max, Lead::Default];

    fn fixed(self) -> u32 {
        match self {
            Lead::Max => FitReach::EVERY_LEAD,
            Lead::Default => FitReach::lead_from_metres(DEFAULT_LEAD_METRES),
        }
    }

    fn label(self) -> String {
        match self {
            Lead::Max => "max".to_owned(),
            Lead::Default => format!("{DEFAULT_LEAD_METRES} m"),
        }
    }
}

/// The census of one map.
pub(crate) struct FitCensus {
    classes: ClassCounts,
    /// Probes whose bound faces touch no cell.
    unrelated: usize,
    relation_entries: usize,
    cell_count: usize,
    fit: Option<FitRows>,
}

struct FitRows {
    camera_cells: usize,
    pinned_cells: usize,
    max_lead_m: f32,
    water: Vec<(Lead, SizeStats)>,
    world: Vec<(Lead, Option<f32>, SizeStats)>,
}

impl FitCensus {
    /// Every camera cell's fit sets at each candidate lead and distance. A
    /// level whose id 51 is absent or unusable reports counts alone.
    pub(crate) fn take(inputs: &FitCensusInputs) -> anyhow::Result<Self> {
        let classes = ClassCounts::of(&inputs.probes);
        let unrelated = (0..inputs.relation.probe_count())
            .filter(|&probe| inputs.relation.cells_of(probe).is_empty())
            .count();
        let cell_count = inputs.cells.cells.len();
        let fit = match &inputs.residency {
            Some(residency) if residency.is_usable(cell_count) => {
                Some(fit_rows(inputs, residency)?)
            }
            _ => None,
        };
        Ok(Self {
            classes,
            unrelated,
            relation_entries: inputs.relation.entry_count(),
            cell_count,
            fit,
        })
    }

    /// The census as markdown tables under a heading naming `map`.
    pub(crate) fn markdown(&self, map: &str) -> String {
        let mut out = String::new();
        let c = &self.classes;
        let (water_kept, world_kept) = c.kept_at_level_cap();
        let _ = writeln!(out, "### {map}\n");
        let _ = writeln!(
            out,
            "Placement uncapped. {} runtime cell(s); relation {} entr(ies); {} probe(s) touching no cell.\n",
            self.cell_count, self.relation_entries, self.unrelated
        );
        let _ = writeln!(
            out,
            "| Probes | Water-only | World-only | Mixed | Total | Kept at {LEVEL_PROBE_CAP} cap (water-binding + world-only) | Dropped |"
        );
        let _ = writeln!(out, "|---|---|---|---|---|---|---|");
        let _ = writeln!(
            out,
            "| count | {} | {} | {} | {} | {} ({water_kept} + {world_kept}) | {} |\n",
            c.water_only,
            c.world_only,
            c.mixed,
            c.total(),
            water_kept + world_kept,
            c.total() - water_kept - world_kept
        );
        let Some(fit) = &self.fit else {
            let _ = writeln!(
                out,
                "No usable id 51: the level keeps the level-wide cap; no fit sets.\n"
            );
            return out;
        };
        let _ = writeln!(
            out,
            "{} camera cell(s); {} pinned cell(s) after cluster widening; id-51 maximum lead {:.1} m.\n",
            fit.camera_cells, fit.pinned_cells, fit.max_lead_m
        );
        let header = "| max (cell) | p99 | p90 | median | mean | cells > 256 |";
        let _ = writeln!(out, "Water fit sets (class count {}):\n", c.water());
        let _ = writeln!(out, "| Lead {header}\n|---|---|---|---|---|---|---|");
        for (lead, stats) in &fit.water {
            let _ = writeln!(out, "| {} {}", lead.label(), stats_row(stats));
        }
        let _ = writeln!(out, "\nWorld fit sets (class count {}):\n", c.world());
        let _ = writeln!(
            out,
            "| Distance | Lead {header}\n|---|---|---|---|---|---|---|---|"
        );
        for (lead, distance, stats) in &fit.world {
            let _ = writeln!(
                out,
                "| {} | {} {}",
                distance_label(*distance),
                lead.label(),
                stats_row(stats)
            );
        }
        out.push('\n');
        self.pool_tables(fit, &mut out);
        out
    }

    fn pool_tables(&self, fit: &FitRows, out: &mut String) {
        let edges = ProbeTile::AUTHORED;
        let _ = writeln!(
            out,
            "Pool bytes at each ceiling (water {WATER_CEILING}; world candidates):\n"
        );
        let mut header = "| Tile | Water slot | World slot | Water @256 |".to_owned();
        for ceiling in WORLD_CEILINGS {
            let _ = write!(header, " World @{ceiling} |");
        }
        let _ = writeln!(out, "{header}\n|---|---|---|---|---|---|---|---|");
        for edge in edges {
            let (water, world) = (water_probe_slot_bytes(edge), world_probe_slot_bytes(edge));
            let mut row = format!(
                "| {edge} | {water} B | {world} B | {} |",
                mib(probe_pool_tile_bytes(Water, WATER_CEILING, edge))
            );
            for ceiling in WORLD_CEILINGS {
                let _ = write!(
                    row,
                    " {} |",
                    mib(probe_pool_tile_bytes(World, ceiling, edge))
                );
            }
            let _ = writeln!(out, "{row}");
        }
        let _ = writeln!(
            out,
            "\nBound-sized pools at maximum lead: slots = min(⌈5/4 × bound⌉, ceiling, class count) (water {WATER_CEILING}, world {WORLD_PROBE_CEILING}):\n"
        );
        let mut header = "| Class | Bound (cell) | Slots |".to_owned();
        for edge in edges {
            let _ = write!(header, " @{edge} |");
        }
        let _ = writeln!(out, "{header}\n|---|---|---|---|---|---|");
        let water_bound = fit
            .water
            .iter()
            .find(|(lead, _)| *lead == Lead::Max)
            .map(|(_, stats)| *stats);
        if let Some(stats) = water_bound {
            let slots = stream_pool_slots(bound(stats.max), WATER_CEILING, self.classes.water());
            let mut row = format!("| water | {} ({}) | {slots} |", stats.max, stats.worst_cell);
            for edge in edges {
                let _ = write!(row, " {} |", mib(probe_pool_tile_bytes(Water, slots, edge)));
            }
            let _ = writeln!(out, "{row}");
        }
        for (_, distance, stats) in fit.world.iter().filter(|(lead, ..)| *lead == Lead::Max) {
            let slots =
                stream_pool_slots(bound(stats.max), WORLD_PROBE_CEILING, self.classes.world());
            let mut row = format!(
                "| world, {} | {} ({}) | {slots} |",
                distance_label(*distance),
                stats.max,
                stats.worst_cell
            );
            for edge in edges {
                let _ = write!(row, " {} |", mib(probe_pool_tile_bytes(World, slots, edge)));
            }
            let _ = writeln!(out, "{row}");
        }
        out.push('\n');
    }
}

fn fit_rows(
    inputs: &FitCensusInputs,
    residency: &CellResidencySetSection,
) -> anyhow::Result<FitRows> {
    let scene = FitScene::new(
        &inputs.relation,
        &inputs.probes,
        residency,
        &inputs.cells,
        &inputs.pinned,
    )?;
    let mut water = Vec::new();
    let mut world = Vec::new();
    for lead in Lead::ALL {
        for distance in REFLECTION_DISTANCES {
            let fits = scene.fit_sets(FitReach {
                lead: lead.fixed(),
                reflection_distance: distance,
            });
            let world_sizes: Vec<(u32, usize)> = fits
                .iter()
                .map(|f| (f.camera_cell, f.world.len()))
                .collect();
            world.push((lead, distance, SizeStats::of(&world_sizes)));
            // Water ignores the distance: take it once per lead.
            if distance.is_none() {
                let water_sizes: Vec<(u32, usize)> = fits
                    .iter()
                    .map(|f| (f.camera_cell, f.water.len()))
                    .collect();
                water.push((lead, SizeStats::of(&water_sizes)));
            }
        }
    }
    Ok(FitRows {
        camera_cells: scene.camera_cells().len(),
        pinned_cells: inputs.pinned.len(),
        max_lead_m: residency.max_lead as f32 / CELL_VISIBILITY_DISTANCE_FIXED_POINT_SCALE as f32,
        water,
        world,
    })
}

fn stats_row(stats: &SizeStats) -> String {
    format!(
        "| {} ({}) | {} | {} | {} | {:.1} | {} |",
        stats.max, stats.worst_cell, stats.p99, stats.p90, stats.median, stats.mean, stats.over_256
    )
}

fn distance_label(distance: Option<f32>) -> String {
    match distance {
        Some(d) => format!("{d} m"),
        None => "∞".to_owned(),
    }
}

fn mib(bytes: usize) -> String {
    format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
}

/// A fit-set size as a pool bound.
fn bound(size: usize) -> u32 {
    u32::try_from(size).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_stats_rank_by_nearest_rank_and_name_the_lowest_worst_cell() {
        // Ten cells: sizes 1..=10, with cells 3 and 7 tied at the maximum.
        let mut sizes: Vec<(u32, usize)> = (0..10).map(|c| (c, c as usize + 1)).collect();
        sizes[3].1 = 300;
        sizes[7].1 = 300;
        let stats = SizeStats::of(&sizes);
        assert_eq!((stats.max, stats.worst_cell), (300, 3));
        assert_eq!(stats.p99, 300);
        assert_eq!(stats.p90, 300);
        // Sorted: 1 2 3 5 6 7 9 10 300 300; the fifth is 6.
        assert_eq!(stats.median, 6);
        assert_eq!(stats.over_256, 2);
    }

    #[test]
    fn the_level_cap_keeps_water_binding_probes_first() {
        let counts = ClassCounts {
            water_only: 200,
            world_only: 300,
            mixed: 10,
        };
        assert_eq!(counts.kept_at_level_cap(), (210, 46));
    }
}
