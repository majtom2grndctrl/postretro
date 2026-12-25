//! How the partition serves the nearby relations, read at fixed positions:
//! line-of-sight pairs outside the lead-0 id-51 set, id-51 set sizes, and
//! position pairs within 30 m holding a graded id-46 record.
//! See: context/lib/build_pipeline.md §PRL section IDs (Cell residency set, CellVisibility)

use std::collections::HashSet;
use std::fmt::Write as _;

use glam::Vec3;
use postretro_level_format::cell_residency_set::{CellResidencySetSection, DEFAULT_LEAD};
use postretro_level_loader::{CellLocatorChild, LevelWorld};

use super::is_interior;
use super::poses::WorldPose;
use super::samples::SurfaceSamples;

const MAGIC: &str = "postretro-world-pose-substrate 1";
/// The study harness's bound on fixed positions per map.
pub(super) const MAX_POSITIONS: usize = 700;
/// Position pairs nearer than this are read against id 46, metres.
const ID46_RADIUS: f32 = 30.0;
/// The id-51 leads read: 0 and the runtime default, fixed-point.
const LEADS: [u32; 2] = [0, DEFAULT_LEAD];
/// M3 passes when the after share stays under this.
const LOS_SHARE_FLOOR: f64 = 0.001;

/// One eye per distinct standing point, in pose order, thinned by a whole
/// stride to at most `MAX_POSITIONS`: the harness's one position per pose
/// column and floor. The pose file alone fixes them, so builds pair.
pub(super) fn fixed_positions(poses: &[WorldPose]) -> Vec<Vec3> {
    let bits = |p: Vec3| p.to_array().map(f32::to_bits);
    let mut eyes: Vec<Vec3> = Vec::new();
    for pose in poses {
        if eyes.last().is_none_or(|&last| bits(last) != bits(pose.eye)) {
            eyes.push(pose.eye);
        }
    }
    let stride = eyes.len().div_ceil(MAX_POSITIONS).max(1);
    eyes.into_iter().step_by(stride).collect()
}

/// True when the segment `a`→`b` crosses no solid or exterior locator leaf.
/// The harness's test, kept exactly: line of sight through the cell locator,
/// not the render mesh.
pub(super) fn segment_clear(world: &LevelWorld, a: Vec3, b: Vec3) -> bool {
    fn rec(world: &LevelWorld, child: CellLocatorChild, a: Vec3, b: Vec3) -> bool {
        match child {
            CellLocatorChild::Cell(c) => world
                .cells
                .get(c)
                .is_some_and(|cell| !(cell.is_solid || cell.is_exterior)),
            CellLocatorChild::Node(n) => {
                let node = &world.cell_locator_nodes[n];
                let da = node.plane_normal.dot(a) - node.plane_distance;
                let db = node.plane_normal.dot(b) - node.plane_distance;
                if da >= 0.0 && db >= 0.0 {
                    rec(world, node.front, a, b)
                } else if da < 0.0 && db < 0.0 {
                    rec(world, node.back, a, b)
                } else {
                    let mid = a + (b - a) * (da / (da - db));
                    let (first, second) = if da >= 0.0 {
                        (node.front, node.back)
                    } else {
                        (node.back, node.front)
                    };
                    rec(world, first, a, mid) && rec(world, second, mid, b)
                }
            }
        }
    }
    rec(world, world.cell_locator_root, a, b)
}

/// Line of sight between every pair of placed positions, row-major `n × n`,
/// spread over the machine's cores. Named apart from the combat line-of-sight
/// query, whose call sites an xtask source scan confines to host hit validation.
fn clear_pairs(world: &LevelWorld, eyes: &[Vec3], at: &[Option<usize>]) -> Vec<bool> {
    let n = eyes.len();
    let workers = std::thread::available_parallelism()
        .map_or(1, |w| w.get())
        .min(n.max(1));
    let mut los = vec![false; n * n];
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                scope.spawn(move || {
                    let mut clear = Vec::new();
                    for i in (worker..n).step_by(workers) {
                        for j in (i + 1)..n {
                            if at[i].is_some()
                                && at[j].is_some()
                                && segment_clear(world, eyes[i], eyes[j])
                            {
                                clear.push((i, j));
                            }
                        }
                    }
                    clear
                })
            })
            .collect();
        for handle in handles {
            for (i, j) in handle.join().expect("line-of-sight worker") {
                los[i * n + j] = true;
                los[j * n + i] = true;
            }
        }
    });
    los
}

/// The substrate figures, `key=value` in a fixed order.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SubstrateRecord {
    pub(super) bake: String,
    pub(super) fields: Vec<(String, String)>,
}

impl SubstrateRecord {
    pub(super) fn field(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn number(&self, key: &str) -> Option<u64> {
        self.field(key)?.parse().ok()
    }
}

/// The reader's plain inputs: per position its interior cell, pairwise line
/// of sight, and the level's relations.
pub(super) struct Inputs<'a> {
    pub(super) eyes: &'a [Vec3],
    pub(super) at: &'a [Option<usize>],
    pub(super) los: &'a [bool],
    pub(super) cell_count: usize,
    pub(super) residency: Option<&'a CellResidencySetSection>,
    /// id-46 graded pairs, lower cell first.
    pub(super) graded: Option<&'a HashSet<(usize, usize)>>,
    /// Surface samples per cell, when the run read a sample file.
    pub(super) samples_per_cell: Option<&'a [u64]>,
}

/// Every figure the reader reports, from plain inputs.
pub(super) fn tally(inputs: &Inputs<'_>) -> Vec<(String, String)> {
    let n = inputs.eyes.len();
    let at = inputs.at;
    let mut out = Vec::new();
    let mut put = |key: &str, value: String| out.push((key.to_string(), value));
    put("positions", n.to_string());
    let placed = at.iter().filter(|cell| cell.is_some()).count();
    put("placed", placed.to_string());
    put(
        "positions_digest",
        format!("{:016x}", positions_digest(inputs.eyes)),
    );

    if let Some(residency) = inputs.residency {
        // Ordered pairs (i, j), i != j, both placed: is j's cell in i's set?
        let mut lead_of = vec![u32::MAX; inputs.cell_count];
        let mut near = [0u64; LEADS.len()];
        let mut set_cells = [0u64; LEADS.len()];
        let mut set_surface = [0u64; LEADS.len()];
        let (mut los_pairs, mut los_outside) = (0u64, 0u64);
        for i in 0..n {
            let Some(cell) = at[i] else { continue };
            let set = residency.entries_for(cell);
            for entry in set {
                if let Some(slot) = lead_of.get_mut(entry.cell_id as usize) {
                    *slot = entry.lead;
                }
            }
            for (k, &limit) in LEADS.iter().enumerate() {
                for entry in set.iter().filter(|e| e.lead <= limit) {
                    set_cells[k] += 1;
                    if let Some(counts) = inputs.samples_per_cell {
                        set_surface[k] += counts.get(entry.cell_id as usize).copied().unwrap_or(0);
                    }
                }
            }
            for j in (0..n).filter(|&j| j != i) {
                let Some(other) = at[j] else { continue };
                let lead = lead_of.get(other).copied().unwrap_or(u32::MAX);
                for (k, &limit) in LEADS.iter().enumerate() {
                    near[k] += u64::from(lead <= limit);
                }
                if inputs.los[i * n + j] {
                    los_pairs += 1;
                    los_outside += u64::from(lead != 0);
                }
            }
            for entry in set {
                if let Some(slot) = lead_of.get_mut(entry.cell_id as usize) {
                    *slot = u32::MAX;
                }
            }
        }
        put("id51_entries", residency.entries.len().to_string());
        put("los_pairs", los_pairs.to_string());
        put("los_outside_lead0", los_outside.to_string());
        for (k, lead) in ["lead0", "lead16"].iter().enumerate() {
            put(&format!("near_positions_{lead}"), near[k].to_string());
            put(&format!("set_cells_{lead}"), set_cells[k].to_string());
            if inputs.samples_per_cell.is_some() {
                put(&format!("set_surface_{lead}"), set_surface[k].to_string());
            }
        }
    } else {
        put("id51", "absent".to_string());
    }

    if let Some(graded) = inputs.graded {
        let (mut pairs, mut held) = (0u64, 0u64);
        for (i, (&first, &eye)) in at.iter().zip(inputs.eyes).enumerate() {
            let Some(a) = first else { continue };
            for (&second, &other) in at.iter().zip(inputs.eyes).skip(i + 1) {
                let Some(b) = second else { continue };
                if eye.distance(other) > ID46_RADIUS {
                    continue;
                }
                pairs += 1;
                held += u64::from(a == b || graded.contains(&(a.min(b), a.max(b))));
            }
        }
        put("id46_graded_pairs", graded.len().to_string());
        put("pairs_within_30m", pairs.to_string());
        put("pairs_within_30m_held", held.to_string());
    } else {
        put("id46", "absent".to_string());
    }
    out
}

/// FNV-1a over the positions' bits: two records read the same positions.
fn positions_digest(eyes: &[Vec3]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for bits in eyes.iter().flat_map(|p| p.to_array().map(f32::to_bits)) {
        for byte in bits.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// Reads the substrate at the pose file's fixed positions.
pub(super) fn read(
    world: &LevelWorld,
    bake: &str,
    poses: &[WorldPose],
    samples: Option<&SurfaceSamples>,
) -> SubstrateRecord {
    let started = std::time::Instant::now();
    let eyes = fixed_positions(poses);
    let at: Vec<Option<usize>> = eyes
        .iter()
        .map(|&eye| Some(world.locate_cell(eye)).filter(|&cell| is_interior(world, cell)))
        .collect();
    let los = clear_pairs(world, &eyes, &at);
    let graded: Option<HashSet<(usize, usize)>> = world.cell_visibility.as_ref().map(|vis| {
        vis.coupled_pairs()
            .map(|p| (p.cell_a.min(p.cell_b), p.cell_a.max(p.cell_b)))
            .collect()
    });
    let samples_per_cell: Option<Vec<u64>> = samples.map(|samples| {
        (0..world.cells.len())
            .map(|cell| samples.in_cell(cell).len() as u64)
            .collect()
    });
    let fields = tally(&Inputs {
        eyes: &eyes,
        at: &at,
        los: &los,
        cell_count: world.cells.len(),
        residency: world.cell_residency_set.as_ref(),
        graded: graded.as_ref(),
        samples_per_cell: samples_per_cell.as_deref(),
    });
    println!(
        "substrate read at {} positions in {:.1} s",
        eyes.len(),
        started.elapsed().as_secs_f64()
    );
    SubstrateRecord {
        bake: bake.to_string(),
        fields,
    }
}

// --- Record ---

pub(super) fn format_record(record: &SubstrateRecord) -> String {
    let mut text = String::new();
    writeln!(text, "{MAGIC}").expect("string write");
    writeln!(text, "bake {}", record.bake).expect("string write");
    for (key, value) in &record.fields {
        writeln!(text, "{key}={value}").expect("string write");
    }
    text
}

pub(super) fn parse_record(text: &str) -> Result<SubstrateRecord, String> {
    let mut lines = text.lines();
    if lines.next() != Some(MAGIC) {
        return Err("not a world-pose substrate record".to_string());
    }
    let bake = lines
        .next()
        .and_then(|line| line.strip_prefix("bake "))
        .ok_or("expected `bake`")?
        .to_string();
    let fields = lines
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .ok_or_else(|| format!("bad line {line:?}"))
        })
        .collect::<Result<_, _>>()?;
    Ok(SubstrateRecord { bake, fields })
}

pub(super) fn write_record(path: &str, record: &SubstrateRecord) -> std::io::Result<()> {
    std::fs::write(path, format_record(record))
}

pub(super) fn read_record(path: &str) -> Result<SubstrateRecord, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    parse_record(&text).map_err(|why| format!("{path}: {why}"))
}

/// Whether `path` holds a substrate record.
pub(super) fn is_record(path: &str) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .is_some_and(|text| text.lines().next() == Some(MAGIC))
}

// --- Summary and verdict ---

fn share(part: Option<u64>, whole: Option<u64>) -> Option<f64> {
    let (part, whole) = (part?, whole?);
    (whole > 0).then_some(part as f64 / whole as f64)
}

pub(super) fn print_summary(name: &str, record: &SubstrateRecord) {
    println!("\n=== {name} substrate\nbake {}", record.bake);
    for (key, value) in &record.fields {
        println!("{key:<24} {value}");
    }
    let n = |key: &str| record.number(key);
    if let Some(s) = share(n("los_outside_lead0"), n("los_pairs")) {
        println!(
            "line-of-sight pairs outside the lead-0 set: {:.4}%",
            s * 100.0
        );
    }
    if let Some(placed) = n("placed").filter(|&p| p > 0) {
        for lead in ["lead0", "lead16"] {
            if let Some(cells) = n(&format!("set_cells_{lead}")) {
                println!(
                    "{lead} set, mean cells per position: {:.1}",
                    cells as f64 / placed as f64
                );
            }
        }
    }
    if let Some(s) = share(n("pairs_within_30m_held"), n("pairs_within_30m")) {
        println!(
            "pairs within 30 m with a graded id-46 record or one cell: {:.2}%",
            s * 100.0
        );
    }
}

#[derive(Debug, Default)]
pub(super) struct SubstrateVerdict {
    pub(super) invalid: Option<String>,
    /// (before, this) shares; `None` before means unpaired.
    pub(super) shares: Option<(Option<f64>, f64)>,
}

impl SubstrateVerdict {
    /// M3: the line-of-sight share is no higher than before, or under 0.1%.
    /// Unpaired, or on a level with no id 51, nothing fails.
    pub(super) fn passed(&self) -> bool {
        self.invalid.is_none()
            && self.shares.is_none_or(|(before, this)| {
                this < LOS_SHARE_FLOOR || before.is_none_or(|before| this <= before)
            })
    }

    pub(super) fn print(&self) {
        println!("\n=== id-51 line-of-sight guard");
        if let Some(why) = &self.invalid {
            println!("INVALID pair: {why}");
            return;
        }
        match self.shares {
            None => println!("this record has no line-of-sight pairs: guard skipped"),
            Some((before, this)) => println!(
                "share outside lead 0: {}{:.4}%",
                before.map_or(String::new(), |b| format!("before {:.4}%, now ", b * 100.0)),
                this * 100.0
            ),
        }
        println!("verdict: {}", if self.passed() { "PASS" } else { "FAIL" });
    }
}

pub(super) fn verdict(
    before: Option<&SubstrateRecord>,
    this: &SubstrateRecord,
) -> SubstrateVerdict {
    let mut out = SubstrateVerdict::default();
    if let Some(before) = before
        && before.field("positions_digest") != this.field("positions_digest")
    {
        out.invalid = Some("fixed positions differ".to_string());
        return out;
    }
    let of = |record: &SubstrateRecord| {
        share(
            record.number("los_outside_lead0"),
            record.number("los_pairs"),
        )
    };
    out.shares = of(this).map(|this| (before.and_then(of), this));
    out
}
