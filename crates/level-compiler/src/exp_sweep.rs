// EXPERIMENT (portal-reduction study, not engine code): a partition-only
// portal-walk sweep over world-space poses, with an optional visibility-
// coherence cell merge applied to the runtime cell graph first.
//
// Enabled by `PR_EXP_SWEEP=<out dir>`. The compiler stops after geometry
// extraction, walks every pose with the runtime walk, and exits. Poses are
// world-space and partition-independent, so two partitions of one map pair by
// pose index: `PR_EXP_POSES=<file>` is written when missing and read when
// present. `PR_EXP_LABEL` names the variant in the output.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use glam::Vec3;
use postretro_level_format::cell_locator::CellLocatorSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::portals::PortalsSection;
use postretro_level_loader::{
    CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld, PortalData, PortalPlane,
};
use postretro_visibility::{PortalWalkScratch, extract_frustum_planes, portal_traverse_counted};

use crate::geometry::GeometryResult;

const EYE_HEIGHT: f32 = 1.5;
const HFOV_DEG: f32 = 100.0;
const ASPECT: f32 = 16.0 / 9.0;
const NEAR: f32 = 0.1;
const FAR: f32 = 4096.0;
const YAWS_DEG: [f32; 4] = [0.0, 90.0, 180.0, 270.0];

pub(crate) fn out_dir() -> Option<PathBuf> {
    std::env::var_os("PR_EXP_SWEEP").map(PathBuf::from)
}

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

struct FaceRec {
    cell: u32,
    min: Vec3,
    max: Vec3,
    tris: u32,
    area: f32,
}

fn face_records(geo: &GeometryResult) -> Vec<FaceRec> {
    let g = &geo.geometry;
    g.faces
        .iter()
        .zip(&geo.face_index_ranges)
        .map(|(face, range)| {
            let idx =
                &g.indices[range.index_offset as usize..(range.index_offset + range.index_count) as usize];
            let pos = |i: u32| Vec3::from(g.vertices[i as usize].position);
            let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            let mut area = 0.0;
            for tri in idx.chunks_exact(3) {
                let (a, b, c) = (pos(tri[0]), pos(tri[1]), pos(tri[2]));
                for p in [a, b, c] {
                    min = min.min(p);
                    max = max.max(p);
                }
                area += (b - a).cross(c - a).length() * 0.5;
            }
            FaceRec {
                cell: face.leaf_index,
                min,
                max,
                tris: range.index_count / 3,
                area,
            }
        })
        .collect()
}

fn interior(world: &LevelWorld, p: Vec3) -> bool {
    let cell = world.locate_cell(p);
    world
        .cells
        .get(cell)
        .is_some_and(|c| !c.is_solid && !c.is_exterior)
}

/// True when the segment a→b crosses no solid or exterior locator leaf.
fn segment_clear(world: &LevelWorld, a: Vec3, b: Vec3) -> bool {
    fn rec(world: &LevelWorld, child: CellLocatorChild, a: Vec3, b: Vec3) -> bool {
        match child {
            CellLocatorChild::Cell(c) => {
                let cell = &world.cells[c];
                !(cell.is_solid || cell.is_exterior)
            }
            CellLocatorChild::Node(n) => {
                let node = &world.cell_locator_nodes[n];
                let da = node.plane_normal.dot(a) - node.plane_distance;
                let db = node.plane_normal.dot(b) - node.plane_distance;
                if da >= 0.0 && db >= 0.0 {
                    rec(world, node.front, a, b)
                } else if da < 0.0 && db < 0.0 {
                    rec(world, node.back, a, b)
                } else {
                    let t = da / (da - db);
                    let mid = a + (b - a) * t;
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

/// Where the segment a→b first enters a solid or exterior locator leaf.
fn first_block(world: &LevelWorld, a: Vec3, b: Vec3) -> Option<Vec3> {
    fn rec(world: &LevelWorld, child: CellLocatorChild, a: Vec3, b: Vec3) -> Option<Vec3> {
        match child {
            CellLocatorChild::Cell(c) => {
                let cell = &world.cells[c];
                (cell.is_solid || cell.is_exterior).then_some(a)
            }
            CellLocatorChild::Node(n) => {
                let node = &world.cell_locator_nodes[n];
                let da = node.plane_normal.dot(a) - node.plane_distance;
                let db = node.plane_normal.dot(b) - node.plane_distance;
                if da >= 0.0 && db >= 0.0 {
                    rec(world, node.front, a, b)
                } else if da < 0.0 && db < 0.0 {
                    rec(world, node.back, a, b)
                } else {
                    let t = da / (da - db);
                    let mid = a + (b - a) * t;
                    let (first, second) = if da >= 0.0 {
                        (node.front, node.back)
                    } else {
                        (node.back, node.front)
                    };
                    rec(world, first, a, mid).or_else(|| rec(world, second, mid, b))
                }
            }
        }
    }
    rec(world, world.cell_locator_root, a, b)
}

#[derive(Clone, Copy)]
struct Pose {
    eye: Vec3,
    yaw_deg: f32,
}

fn generate_poses(world: &LevelWorld) -> Vec<Pose> {
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for c in world.cells.iter().filter(|c| !c.is_solid && !c.is_exterior) {
        min = min.min(c.bounds_min);
        max = max.max(c.bounds_max);
    }
    if min.x > max.x {
        return Vec::new();
    }
    let area = (max.x - min.x) * (max.z - min.z);
    let spacing = env_f32("PR_EXP_POSE_SPACING")
        .unwrap_or_else(|| ((area / 600.0).sqrt().max(1.0) * 4.0).ceil() / 4.0);
    let mut poses = Vec::new();
    let mut x = min.x + spacing * 0.5;
    while x < max.x {
        let mut z = min.z + spacing * 0.5;
        while z < max.z {
            let at = |y: f32| Vec3::new(x, y, z);
            let mut y = max.y + 0.05;
            let mut prev = interior(world, at(y));
            while y > min.y - 0.1 {
                let next_y = y - 0.1;
                let cur = interior(world, at(next_y));
                if prev && !cur {
                    // Lowest interior height between next_y and y.
                    let (mut lo, mut hi) = (next_y, y);
                    for _ in 0..8 {
                        let mid = 0.5 * (lo + hi);
                        if interior(world, at(mid)) {
                            hi = mid;
                        } else {
                            lo = mid;
                        }
                    }
                    let floor = hi;
                    let below = world.locate_cell(at(floor - 0.03));
                    let on_solid = world.cells.get(below).is_some_and(|c| c.is_solid);
                    let eye = at(floor + EYE_HEIGHT);
                    let mut clear = on_solid;
                    let mut h = floor + 0.05;
                    while clear && h <= floor + EYE_HEIGHT + 0.1 {
                        clear = interior(world, at(h));
                        h += 0.1;
                    }
                    for (dx, dz) in [(0.2, 0.0), (-0.2, 0.0), (0.0, 0.2), (0.0, -0.2)] {
                        clear = clear && interior(world, eye + Vec3::new(dx, 0.0, dz));
                    }
                    if clear {
                        for yaw_deg in YAWS_DEG {
                            poses.push(Pose { eye, yaw_deg });
                        }
                    }
                }
                prev = cur;
                y = next_y;
            }
            z += spacing;
        }
        x += spacing;
    }
    poses
}

fn load_or_generate_poses(world: &LevelWorld) -> anyhow::Result<Vec<Pose>> {
    let path = std::env::var_os("PR_EXP_POSES").map(PathBuf::from);
    if let Some(path) = &path {
        if path.exists() {
            let text = std::fs::read_to_string(path)?;
            return text
                .lines()
                .map(|line| {
                    let v: Vec<f32> = line
                        .split_whitespace()
                        .map(|t| f32::from_bits(u32::from_str_radix(t, 16).expect("pose hex")))
                        .collect();
                    Ok(Pose {
                        eye: Vec3::new(v[0], v[1], v[2]),
                        yaw_deg: v[3],
                    })
                })
                .collect();
        }
    }
    let poses = generate_poses(world);
    if let Some(path) = &path {
        let mut f = std::fs::File::create(path)?;
        for p in &poses {
            writeln!(
                f,
                "{:08x} {:08x} {:08x} {:08x}",
                p.eye.x.to_bits(),
                p.eye.y.to_bits(),
                p.eye.z.to_bits(),
                p.yaw_deg.to_bits()
            )?;
        }
    }
    Ok(poses)
}

/// Fixed world-space surface sample points, about `density` per square
/// metre of drawn face, each nudged off its face into open space. Written to
/// `PR_EXP_SAMPLES` when missing and read back otherwise, so every partition
/// of a map is measured on the same points whatever its faces look like.
fn load_or_generate_samples(world: &LevelWorld, geo: &GeometryResult) -> anyhow::Result<Vec<Vec3>> {
    let path = std::env::var_os("PR_EXP_SAMPLES").map(PathBuf::from);
    if let Some(path) = &path {
        if path.exists() {
            let text = std::fs::read_to_string(path)?;
            return Ok(text
                .lines()
                .map(|line| {
                    let v: Vec<f32> = line
                        .split_whitespace()
                        .map(|t| f32::from_bits(u32::from_str_radix(t, 16).expect("sample hex")))
                        .collect();
                    Vec3::new(v[0], v[1], v[2])
                })
                .collect());
        }
    }
    let g = &geo.geometry;
    let pos = |i: u32| Vec3::from(g.vertices[i as usize].position);
    let total: f64 = g
        .indices
        .chunks_exact(3)
        .map(|t| ((pos(t[1]) - pos(t[0])).cross(pos(t[2]) - pos(t[0])).length() * 0.5) as f64)
        .sum();
    let density = (120_000.0 / total.max(1.0)).min(1.0) as f32;
    let mut rng = Rng(0x5A3D_1E5);
    let mut out = Vec::new();
    for t in g.indices.chunks_exact(3) {
        let (a, b, c) = (pos(t[0]), pos(t[1]), pos(t[2]));
        let cross = (b - a).cross(c - a);
        let area = cross.length() * 0.5;
        if area <= 0.0 {
            continue;
        }
        let normal = cross.normalize();
        let count = (area * density + rng.unit()).floor() as usize;
        for _ in 0..count {
            let (mut u, mut v) = (rng.unit(), rng.unit());
            if u + v > 1.0 {
                u = 1.0 - u;
                v = 1.0 - v;
            }
            let p = a + (b - a) * u + (c - a) * v;
            for side in [0.03, -0.03] {
                let q = p + normal * side;
                if interior(world, q) {
                    out.push(q);
                    break;
                }
            }
        }
    }
    if let Some(path) = &path {
        let mut f = std::fs::File::create(path)?;
        for p in &out {
            writeln!(f, "{:08x} {:08x} {:08x}", p.x.to_bits(), p.y.to_bits(), p.z.to_bits())?;
        }
    }
    Ok(out)
}

fn polygon_area(poly: &[Vec3]) -> f32 {
    let mut sum = Vec3::ZERO;
    for i in 1..poly.len().saturating_sub(1) {
        sum += (poly[i] - poly[0]).cross(poly[i + 1] - poly[0]);
    }
    sum.length() * 0.5
}

struct MergeStats {
    tau: f32,
    merges: usize,
    tests: usize,
}

/// Merge interior cells across portals while the union stays visibility-
/// coherent: at least `tau` of sampled point pairs across the two clusters see
/// each other. Returns the merged world and each cell's cluster root.
fn merge_world(base: &LevelWorld, tau: f32) -> anyhow::Result<(LevelWorld, Vec<u32>, MergeStats)> {
    let n = base.cells.len();
    let cap = env_f32("PR_EXP_MERGE_CAP_M").unwrap_or(26.0096);
    let samples_per_cell = env_f32("PR_EXP_MERGE_SAMPLES").unwrap_or(12.0) as usize;
    let pairs = env_f32("PR_EXP_MERGE_PAIRS").unwrap_or(64.0) as usize;
    let mut rng = Rng(0x5EED);

    // Sample points inside each interior cell's pocket.
    let mut samples: Vec<Vec<Vec3>> = vec![Vec::new(); n];
    for (i, c) in base.cells.iter().enumerate() {
        if c.is_solid || c.is_exterior {
            continue;
        }
        let extent = c.bounds_max - c.bounds_min;
        for _ in 0..400 {
            if samples[i].len() >= samples_per_cell {
                break;
            }
            let p = c.bounds_min
                + extent * Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 0.96
                + extent * 0.02;
            if base.locate_cell(p) == i {
                samples[i].push(p);
            }
        }
    }

    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut bounds: Vec<(Vec3, Vec3)> = base
        .cells
        .iter()
        .map(|c| (c.bounds_min, c.bounds_max))
        .collect();

    let mut edges: Vec<(f32, usize, usize)> = base
        .portals
        .iter()
        .map(|p| (polygon_area(&p.polygon), p.front_cell, p.back_cell))
        .collect();
    edges.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut stats = MergeStats {
        tau,
        merges: 0,
        tests: 0,
    };
    for _pass in 0..6 {
        let mut merged_any = false;
        for &(_, a, b) in &edges {
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if ra == rb {
                continue;
            }
            let (umin, umax) = (bounds[ra].0.min(bounds[rb].0), bounds[ra].1.max(bounds[rb].1));
            if cap > 0.0 && ((umax.x - umin.x) > cap + 0.01 || (umax.z - umin.z) > cap + 0.01) {
                continue;
            }
            let (sa, sb) = (&samples[ra], &samples[rb]);
            let frac = if sa.is_empty() || sb.is_empty() {
                1.0
            } else {
                stats.tests += 1;
                let mut seen = 0;
                for _ in 0..pairs {
                    let p = sa[rng.below(sa.len())];
                    let q = sb[rng.below(sb.len())];
                    if segment_clear(base, p, q) {
                        seen += 1;
                    }
                }
                seen as f32 / pairs as f32
            };
            if frac >= tau {
                parent[rb] = ra;
                bounds[ra] = (umin, umax);
                let mut moved = std::mem::take(&mut samples[rb]);
                samples[ra].append(&mut moved);
                // Keep a bounded, unbiased reservoir.
                let keep = samples_per_cell * 4;
                while samples[ra].len() > keep {
                    let k = rng.below(samples[ra].len());
                    samples[ra].swap_remove(k);
                }
                stats.merges += 1;
                merged_any = true;
            }
        }
        if !merged_any {
            break;
        }
    }

    let root: Vec<u32> = (0..n).map(|i| find(&mut parent, i) as u32).collect();
    let (portals, planes) = regroup_portals(base, &root);
    let mut refs_per_cell: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (i, p) in portals.iter().enumerate() {
        refs_per_cell[p.front_cell].push(i as u32);
        refs_per_cell[p.back_cell].push(i as u32);
    }
    let mut refs = Vec::new();
    let cells: Vec<CellData> = base
        .cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let start = refs.len() as u32;
            refs.extend_from_slice(&refs_per_cell[i]);
            let is_root = root[i] as usize == i;
            CellData {
                bounds_min: if is_root { bounds[i].0 } else { c.bounds_min },
                bounds_max: if is_root { bounds[i].1 } else { c.bounds_max },
                face_start: c.face_start,
                face_count: c.face_count,
                portal_ref_start: start,
                portal_ref_count: refs_per_cell[i].len() as u32,
                is_solid: c.is_solid,
                is_exterior: c.is_exterior,
                is_drawable: c.is_drawable,
            }
        })
        .collect();
    let remap = |child: CellLocatorChild| match child {
        CellLocatorChild::Cell(c) => CellLocatorChild::Cell(root[c] as usize),
        node => node,
    };
    let nodes: Vec<CellLocatorNodeData> = base
        .cell_locator_nodes
        .iter()
        .map(|node| CellLocatorNodeData {
            plane_normal: node.plane_normal,
            plane_distance: node.plane_distance,
            front: remap(node.front),
            back: remap(node.back),
        })
        .collect();
    let has_portals = !portals.is_empty();
    let world = LevelWorld::new_visibility_only(
        cells,
        refs,
        remap(base.cell_locator_root),
        nodes,
        portals,
        has_portals,
    )
    .map_err(|e| anyhow::anyhow!("merged world: {e}"))?;
    // Orientation carries over from the convex partition: a kept portal still
    // has the same solid-free neighbourhood on each side.
    world
        .portal_planes
        .set(planes)
        .map_err(|_| anyhow::anyhow!("portal planes already built"))?;
    Ok((world, root, stats))
}

/// The portals between distinct clusters under `root`, with the base
/// partition's orientation. Unless `PR_EXP_MERGE_HULL=0`, portals joining the
/// same two clusters on the same oriented plane become one convex hull, which
/// only over-includes.
fn regroup_portals(base: &LevelWorld, root: &[u32]) -> (Vec<PortalData>, Vec<PortalPlane>) {
    let hull = env_f32("PR_EXP_MERGE_HULL").unwrap_or(1.0) != 0.0;
    let base_planes = base.portal_planes();
    let mut portals = Vec::new();
    let mut planes: Vec<PortalPlane> = Vec::new();
    let mut groups: HashMap<(usize, usize, [i32; 4]), Vec<usize>> = HashMap::new();
    let mut order: Vec<(usize, usize, [i32; 4])> = Vec::new();
    for (i, p) in base.portals.iter().enumerate() {
        let (f, b) = (root[p.front_cell] as usize, root[p.back_cell] as usize);
        if f == b {
            continue;
        }
        let plane = base_planes[i];
        if !hull || !plane.oriented {
            portals.push(PortalData {
                polygon: p.polygon.clone(),
                front_cell: f,
                back_cell: b,
            });
            planes.push(plane);
            continue;
        }
        // Canonical: the lower cluster id in front.
        let (lo, hi, normal, dist) = if f < b {
            (f, b, plane.normal, plane.dist)
        } else {
            (b, f, -plane.normal, -plane.dist)
        };
        let q = |v: f32, scale: f32| (v * scale).round() as i32;
        let key = (
            lo,
            hi,
            [q(normal.x, 1000.0), q(normal.y, 1000.0), q(normal.z, 1000.0), q(dist, 200.0)],
        );
        let entry = groups.entry(key).or_default();
        if entry.is_empty() {
            order.push(key);
        }
        entry.push(i);
    }
    for key in order {
        let members = &groups[&key];
        let (lo, hi) = (key.0, key.1);
        let first = base_planes[members[0]];
        let flip = (root[base.portals[members[0]].front_cell] as usize) != lo;
        let (normal, dist) = if flip {
            (-first.normal, -first.dist)
        } else {
            (first.normal, first.dist)
        };
        let polygon = if members.len() == 1 {
            base.portals[members[0]].polygon.clone()
        } else {
            let u = normal.any_orthonormal_vector();
            let v = normal.cross(u);
            let origin = base.portals[members[0]].polygon[0];
            let mut pts: Vec<(f32, f32)> = members
                .iter()
                .flat_map(|&m| base.portals[m].polygon.iter())
                .map(|p| ((*p - origin).dot(u), (*p - origin).dot(v)))
                .collect();
            pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            pts.dedup();
            let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| {
                (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
            };
            let mut lower: Vec<(f32, f32)> = Vec::new();
            for &p in &pts {
                while lower.len() >= 2
                    && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0
                {
                    lower.pop();
                }
                lower.push(p);
            }
            let mut upper: Vec<(f32, f32)> = Vec::new();
            for &p in pts.iter().rev() {
                while upper.len() >= 2
                    && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0
                {
                    upper.pop();
                }
                upper.push(p);
            }
            lower.pop();
            upper.pop();
            lower.extend(upper);
            lower
                .into_iter()
                .map(|(a, b)| origin + u * a + v * b)
                .collect()
        };
        if polygon.len() < 3 {
            continue;
        }
        portals.push(PortalData {
            polygon,
            front_cell: lo,
            back_cell: hi,
        });
        planes.push(PortalPlane {
            normal,
            dist,
            oriented: true,
        });
    }
    (portals, planes)
}

fn pct(sorted: &[u32], p: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

/// How well a partition serves as the "what is nearby" substrate, measured
/// at fixed world positions against the real id-51 and id-46 bakes.
#[allow(clippy::too_many_arguments)]
fn substrate(
    out: &Path,
    map: &str,
    label: &str,
    world: &LevelWorld,
    cells: &CellsSection,
    portals: &PortalsSection,
    locator: &CellLocatorSection,
    cell_tree: &crate::partition::BspTree,
    compiler_portals: &[crate::portals::Portal],
    poses: &[Pose],
    cell_sample_counts: &[u32],
) -> anyhow::Result<()> {
    use postretro_level_format::cell_visibility::CELL_VISIBILITY_DISTANCE_FIXED_POINT_SCALE as FP;
    let control = crate::bake_control::BakeControl::unrestricted();
    let started = Instant::now();
    let residency = crate::cell_residency_bake::cell_residency_set_bake_cached(
        cells, portals, locator, None, None, &control,
    )?;
    let residency_secs = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let vis = crate::cell_visibility_bake::cell_visibility_bake(cell_tree, compiler_portals, &control)?;
    let vis_secs = started.elapsed().as_secs_f64();

    // Fixed positions: one per pose column and floor, thinned to at most 700.
    let mut eyes: Vec<Vec3> = poses.iter().step_by(4).map(|p| p.eye).collect();
    let stride = eyes.len().div_ceil(700).max(1);
    eyes = eyes.into_iter().step_by(stride).collect();
    let n_cells = world.cells.len();
    let at: Vec<usize> = eyes.iter().map(|&p| world.locate_cell(p)).collect();
    let ok = |c: usize| {
        world
            .cells
            .get(c)
            .is_some_and(|cell| !cell.is_solid && !cell.is_exterior)
    };

    // Cell sizes.
    let mut extents: Vec<f32> = world
        .cells
        .iter()
        .filter(|c| !c.is_solid && !c.is_exterior)
        .map(|c| (c.bounds_max.x - c.bounds_min.x).max(c.bounds_max.z - c.bounds_min.z))
        .collect();
    extents.sort_by(f32::total_cmp);
    let ext = |p: f64| extents.get(((extents.len().max(1) - 1) as f64 * p).round() as usize).copied().unwrap_or(0.0);
    let over_cap = extents.iter().filter(|&&e| e > 26.02).count();

    // Pairwise line of sight between the fixed positions.
    let n = eyes.len();
    let mut los = vec![false; n * n];
    for i in 0..n {
        for j in (i + 1)..n {
            let clear = segment_clear(world, eyes[i], eyes[j]);
            los[i * n + j] = clear;
            los[j * n + i] = clear;
        }
    }

    // Same-cell coherence: of position pairs sharing a cell, the share in
    // line of sight.
    let (mut same_pairs, mut same_clear) = (0u64, 0u64);
    for i in 0..n {
        for j in (i + 1)..n {
            if at[i] == at[j] && ok(at[i]) {
                same_pairs += 1;
                same_clear += los[i * n + j] as u64;
            }
        }
    }

    // Id 51: the nearby set of each position's cell at three leads.
    let leads = [0u32, 16 * FP, 32 * FP];
    let mut near_pos = [0u64; 3];
    let mut near_surface = [0u64; 3];
    let (mut vis_pairs, mut vis_missed) = (0u64, 0u64);
    let mut entries_total = 0usize;
    if let Some(residency) = &residency {
        entries_total = residency.entries.len();
        let mut lead_of = vec![u32::MAX; n_cells];
        for i in 0..n {
            if !ok(at[i]) {
                continue;
            }
            let set = residency.entries_for(at[i]);
            for e in set {
                lead_of[e.cell_id as usize] = e.lead;
            }
            for (k, &lead) in leads.iter().enumerate() {
                for e in set.iter().filter(|e| e.lead <= lead) {
                    near_surface[k] += cell_sample_counts[e.cell_id as usize] as u64;
                }
            }
            for j in 0..n {
                if j == i || !ok(at[j]) {
                    continue;
                }
                let lead = lead_of[at[j]];
                for (k, &limit) in leads.iter().enumerate() {
                    near_pos[k] += (lead <= limit) as u64;
                }
                if los[i * n + j] {
                    vis_pairs += 1;
                    vis_missed += (lead != 0) as u64;
                }
            }
            for e in set {
                lead_of[e.cell_id as usize] = u32::MAX;
            }
        }
    }

    // Id 46: graded coverage of position pairs within 30 m.
    let graded: std::collections::HashSet<(u32, u32)> = vis
        .coupled_pairs
        .iter()
        .map(|p| (p.cell_a.min(p.cell_b), p.cell_a.max(p.cell_b)))
        .collect();
    let mut horizon = vec![0u32; n_cells];
    for p in &vis.coupled_pairs {
        for c in [p.cell_a, p.cell_b] {
            horizon[c as usize] = horizon[c as usize].max(p.distance);
        }
    }
    let (mut near30, mut near30_graded, mut near30_blocked, mut near30_blocked_graded) =
        (0u64, 0u64, 0u64, 0u64);
    let mut horizon_sum = 0f64;
    let mut placed = 0u64;
    for i in 0..n {
        if !ok(at[i]) {
            continue;
        }
        placed += 1;
        horizon_sum += horizon[at[i]] as f64 / FP as f64;
        for j in (i + 1)..n {
            if !ok(at[j]) || eyes[i].distance(eyes[j]) > 30.0 {
                continue;
            }
            let (a, b) = (at[i] as u32, at[j] as u32);
            let has = a == b || graded.contains(&(a.min(b), a.max(b)));
            near30 += 1;
            near30_graded += has as u64;
            if !los[i * n + j] {
                near30_blocked += 1;
                near30_blocked_graded += has as u64;
            }
        }
    }

    let line = format!(
        "{map}\t{label}\t{n}\t{placed}\t{:.2}\t{:.2}\t{:.2}\t{over_cap}\t{same_pairs}\t{same_clear}\t{}\t{}\t{}\t{}\t{}\t{}\t{vis_pairs}\t{vis_missed}\t{entries_total}\t{residency_secs:.2}\t{}\t{vis_secs:.2}\t{near30}\t{near30_graded}\t{near30_blocked}\t{near30_blocked_graded}\t{:.2}\n",
        ext(0.5),
        ext(0.95),
        ext(1.0),
        near_pos[0],
        near_pos[1],
        near_pos[2],
        near_surface[0],
        near_surface[1],
        near_surface[2],
        vis.coupled_pairs.len(),
        horizon_sum / placed.max(1) as f64,
    );
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("substrate.tsv"))?;
    f.write_all(line.as_bytes())?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    input: &Path,
    cells: &CellsSection,
    portals: &PortalsSection,
    locator: &CellLocatorSection,
    geo: &GeometryResult,
    cell_tree: &crate::partition::BspTree,
    compiler_portals: &[crate::portals::Portal],
) -> anyhow::Result<()> {
    let out = out_dir().expect("enabled");
    std::fs::create_dir_all(&out)?;
    let map = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("map")
        .to_string();
    let label = std::env::var("PR_EXP_LABEL").unwrap_or_else(|_| "base".to_string());

    let base = LevelWorld::visibility_only_from_sections(cells, portals, locator)
        .map_err(|e| anyhow::anyhow!("exp sweep world: {e}"))?;
    let faces = face_records(geo);
    let poses = load_or_generate_poses(&base)?;
    let samples = load_or_generate_samples(&base, geo)?;

    let (world, root, merge) = match env_f32("PR_EXP_MERGE_TAU") {
        Some(tau) => {
            let started = Instant::now();
            let (world, root, stats) = merge_world(&base, tau)?;
            log::info!(
                "[EXP] merge tau {tau}: {} merges, {} coherence tests, {:.2}s",
                stats.merges,
                stats.tests,
                started.elapsed().as_secs_f64()
            );
            (world, root, Some(stats))
        }
        None => {
            let root = (0..base.cells.len() as u32).collect();
            (base, root, None)
        }
    };

    let n = world.cells.len();
    let mut cell_faces: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (i, f) in faces.iter().enumerate() {
        cell_faces[root[f.cell as usize] as usize].push(i as u32);
    }
    // Surface samples per cell, and per cell binned on a cap-sized world
    // grid: one block per (cell, bin), the residency unit of a walk decoupled
    // from streaming granularity.
    struct Block {
        min: Vec3,
        max: Vec3,
        count: u32,
    }
    const BLOCK_M: f32 = 26.0096;
    let mut cell_samples: Vec<Vec<Vec3>> = vec![Vec::new(); n];
    for &p in &samples {
        let at = world.locate_cell(p);
        if world
            .cells
            .get(at)
            .is_some_and(|c| !c.is_solid && !c.is_exterior)
        {
            cell_samples[at].push(p);
        }
    }
    let cell_blocks: Vec<Vec<Block>> = cell_samples
        .iter()
        .map(|list| {
            let mut bins: HashMap<(i32, i32), Block> = HashMap::new();
            for &p in list {
                let key = ((p.x / BLOCK_M).floor() as i32, (p.z / BLOCK_M).floor() as i32);
                let block = bins.entry(key).or_insert(Block {
                    min: p,
                    max: p,
                    count: 0,
                });
                block.min = block.min.min(p);
                block.max = block.max.max(p);
                block.count += 1;
            }
            bins.into_values().collect()
        })
        .collect();
    let interior_cells = (0..n)
        .filter(|&i| {
            root[i] as usize == i && !world.cells[i].is_solid && !world.cells[i].is_exterior
        })
        .count();
    let portal_count = world.portals.len();

    let vfov = 2.0 * ((HFOV_DEG.to_radians() * 0.5).tan() / ASPECT).atan();
    let projection = glam::camera::rh::proj::directx::perspective(vfov, ASPECT, NEAR, FAR);
    let mut scratch = PortalWalkScratch::default();
    let mut rows = String::new();
    let mut tests_all: Vec<u32> = Vec::new();
    let (mut sum_tests, mut sum_acc, mut sum_cells, mut sum_tris, mut sum_ns) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut sum_area = 0f64;
    let mut sum_block = 0f64;
    let mut sum_exp = 0u64;
    let mut sum_drawn = 0u64;
    const RAY_W: usize = 48;
    const RAY_H: usize = 27;
    let rays_on = std::env::var_os("PR_EXP_RAYS").is_some();
    let (mut ray_total, mut ray_miss_drawn, mut ray_miss_faceless, mut ray_miss_poses) =
        (0u64, 0u64, 0u64, 0u64);
    let (mut trips5k, mut trips14k, mut skipped) = (0u32, 0u32, 0u32);
    let mut face_seen: HashMap<u32, ()> = HashMap::new();
    for (i, pose) in poses.iter().enumerate() {
        let cell = world.locate_cell(pose.eye);
        if world
            .cells
            .get(cell)
            .is_none_or(|c| c.is_solid || c.is_exterior)
        {
            skipped += 1;
            rows.push_str(&format!("{i}\tskip\n"));
            continue;
        }
        let yaw = pose.yaw_deg.to_radians();
        let dir = Vec3::new(yaw.sin(), 0.0, -yaw.cos());
        let view = glam::camera::rh::view::look_at_mat4(pose.eye, pose.eye + dir, Vec3::Y);
        let view_proj = projection * view;
        let mut best_ns = u64::MAX;
        let mut counted = (0, 0, false, 0);
        for _ in 0..3 {
            let t = Instant::now();
            counted =
                portal_traverse_counted(pose.eye, view_proj, cell, &world, u32::MAX, &mut scratch);
            best_ns = best_ns.min(t.elapsed().as_nanos() as u64);
        }
        let (tests, accepted, _, expansions) = counted;
        sum_exp += expansions as u64;
        let frustum = extract_frustum_planes(view_proj);
        let reached = scratch.reached();
        let mut tris = 0u64;
        let mut area = 0f64;
        let mut block_area = 0f64;
        let mut drawn_area = 0u64;
        face_seen.clear();
        let outside_frustum = |min: Vec3, max: Vec3| {
            frustum.planes.iter().any(|plane| {
                let p = Vec3::new(
                    if plane.normal.x >= 0.0 { max.x } else { min.x },
                    if plane.normal.y >= 0.0 { max.y } else { min.y },
                    if plane.normal.z >= 0.0 { max.z } else { min.z },
                );
                plane.normal.dot(p) + plane.dist < 0.0
            })
        };
        for &c in reached {
            for block in &cell_blocks[c as usize] {
                if !outside_frustum(block.min, block.max) {
                    block_area += block.count as f64;
                }
            }
            area += cell_samples[c as usize].len() as f64;
            for &p in &cell_samples[c as usize] {
                if frustum
                    .planes
                    .iter()
                    .all(|plane| plane.normal.dot(p) + plane.dist >= 0.0)
                {
                    drawn_area += 1;
                }
            }
            for &f in &cell_faces[c as usize] {
                let face = &faces[f as usize];
                let outside = frustum.planes.iter().any(|plane| {
                    let p = Vec3::new(
                        if plane.normal.x >= 0.0 { face.max.x } else { face.min.x },
                        if plane.normal.y >= 0.0 { face.max.y } else { face.min.y },
                        if plane.normal.z >= 0.0 { face.max.z } else { face.min.z },
                    );
                    plane.normal.dot(p) + plane.dist < 0.0
                });
                if !outside {
                    tris += face.tris as u64;
                }
            }
        }
        // Ray-grid guard: the cell holding each ray's first hit must be
        // in the walk's reach.
        if rays_on {
            let inv = view_proj.inverse();
            let unproject = |x: f32, y: f32, z: f32| {
                let h = inv * glam::Vec4::new(x, y, z, 1.0);
                h.truncate() / h.w
            };
            let reached_set: std::collections::HashSet<u32> = reached.iter().copied().collect();
            let mut pose_drawn_miss = false;
            for j in 0..RAY_H {
                for k in 0..RAY_W {
                    let x = (k as f32 + 0.5) / RAY_W as f32 * 2.0 - 1.0;
                    let y = (j as f32 + 0.5) / RAY_H as f32 * 2.0 - 1.0;
                    let (a, b) = (unproject(x, y, 0.0), unproject(x, y, 1.0));
                    let Some(hit) = first_block(&world, a, b) else {
                        continue;
                    };
                    let back = hit - (b - a).normalize() * 0.01;
                    if (back - a).dot(b - a) <= 0.0 {
                        continue;
                    }
                    let at = world.locate_cell(back);
                    let Some(cell) = world.cells.get(at) else {
                        continue;
                    };
                    if cell.is_solid || cell.is_exterior {
                        continue;
                    }
                    ray_total += 1;
                    if !reached_set.contains(&(at as u32)) {
                        if cell_faces[at].is_empty() {
                            ray_miss_faceless += 1;
                        } else {
                            ray_miss_drawn += 1;
                            pose_drawn_miss = true;
                        }
                    }
                }
            }
            ray_miss_poses += pose_drawn_miss as u64;
        }
        rows.push_str(&format!(
            "{i}\t{tests}\t{accepted}\t{}\t{tris}\t{area:.1}\t{best_ns}\t{block_area:.1}\t{drawn_area}\n",
            reached.len()
        ));
        tests_all.push(tests);
        sum_tests += tests as u64;
        sum_acc += accepted as u64;
        sum_cells += reached.len() as u64;
        sum_tris += tris;
        sum_area += area;
        sum_block += block_area;
        sum_drawn += drawn_area;
        sum_ns += best_ns;
        trips5k += (tests > 5_000) as u32;
        trips14k += (tests > 14_000) as u32;
    }
    std::fs::write(out.join(format!("{map}.{label}.tsv")), rows)?;
    tests_all.sort_unstable();
    let walked = tests_all.len().max(1) as f64;
    let merge_note = merge
        .map(|m| format!("{}:{}", m.tau, m.merges))
        .unwrap_or_else(|| "-".to_string());
    let line = format!(
        "{map}\t{label}\t{interior_cells}\t{portal_count}\t{}\t{skipped}\t{sum_tests}\t{:.1}\t{}\t{}\t{}\t{trips5k}\t{trips14k}\t{sum_acc}\t{sum_cells}\t{sum_tris}\t{:.0}\t{:.1}\t{merge_note}\t{sum_block:.0}\t{sum_exp}\t{ray_total}\t{ray_miss_drawn}\t{ray_miss_poses}\t{ray_miss_faceless}\t{sum_drawn}\t{}\n",
        poses.len(),
        sum_tests as f64 / walked,
        pct(&tests_all, 0.5),
        pct(&tests_all, 0.95),
        pct(&tests_all, 1.0),
        sum_area,
        sum_ns as f64 / walked / 1000.0,
        samples.len(),
    );
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("summary.tsv"))?;
    f.write_all(line.as_bytes())?;
    eprintln!("[EXP] tier nodes by rank: {}", crate::partition::exp_rank_summary());
    if std::env::var_os("PR_EXP_SUBSTRATE").is_some() && merge_note == "-" {
        let counts: Vec<u32> = cell_samples.iter().map(|list| list.len() as u32).collect();
        substrate(
            &out,
            &map,
            &label,
            &world,
            cells,
            portals,
            locator,
            cell_tree,
            compiler_portals,
            &poses,
            &counts,
        )?;
    }
    eprintln!(
        "[EXP] {map} {label}: interior cells {interior_cells}, portals {portal_count}, poses {} \
         (skipped {skipped}), tests sum {sum_tests} mean {:.1} p95 {} max {}, over 5k {trips5k}, \
         tris {sum_tris}, mean walk {:.1} us",
        poses.len(),
        sum_tests as f64 / walked,
        pct(&tests_all, 0.95),
        pct(&tests_all, 1.0),
        sum_ns as f64 / walked / 1000.0,
    );
    Ok(())
}
