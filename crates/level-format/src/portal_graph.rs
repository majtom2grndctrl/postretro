//! The portal hub graph and its distances: how far apart two cells are along
//! portals, from cell AABB centre to portal centroid to the next cell's centre.
//! The compiler bakes id 46 and the residency lead from it, and a load orders
//! its placements by it, so both read one measure.
//! See: context/lib/build_pipeline.md

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use glam::DVec3;

use crate::cells::CellsSection;
use crate::portals::PortalsSection;

#[derive(Debug, Clone, PartialEq)]
pub struct HubCell {
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub solid: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HubPortal {
    pub front: u32,
    pub back: u32,
    pub vertices: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PortalGraphInput {
    pub cells: Vec<HubCell>,
    pub portals: Vec<HubPortal>,
}

/// The hub-metric graph input straight from the encoded sections. A portal
/// whose vertex range falls outside the vertex buffer keeps an empty polygon,
/// which the hub graph skips, instead of panicking.
pub fn portal_graph_from_sections(
    cells: &CellsSection,
    portals: &PortalsSection,
) -> PortalGraphInput {
    PortalGraphInput {
        cells: cells
            .cells
            .iter()
            .map(|record| HubCell {
                bounds_min: record.bounds_min,
                bounds_max: record.bounds_max,
                solid: record.is_solid(),
            })
            .collect(),
        portals: portals
            .portals
            .iter()
            .map(|record| {
                let start = record.vertex_start as usize;
                let vertices = start
                    .checked_add(record.vertex_count as usize)
                    .and_then(|end| portals.vertices.get(start..end))
                    .unwrap_or_default();
                HubPortal {
                    front: record.front_leaf,
                    back: record.back_leaf,
                    vertices: vertices.to_vec(),
                }
            })
            .collect(),
    }
}

/// The bake's hub graph: one node per usable portal (its centroid) and one
/// hub per non-solid cell with portals (its AABB center), each hub joined to
/// its portals by straight-line meters.
pub struct HubGraph {
    portal_count: usize,
    /// Node of each cell's hub; `None` for cells the metric cannot reach.
    hub_node: Vec<Option<usize>>,
    /// Cell of each hub, indexed by `node - portal_count`.
    hub_cell: Vec<u32>,
    adjacency: Vec<Vec<(usize, f64)>>,
}

/// One source's settled distances, reused across sources.
pub struct HubDistances {
    distances: Vec<f64>,
    touched: Vec<usize>,
}

/// How far each cell and portal lies past the edge of a set of cells: the
/// portals that lead out of the set, or between two of its cells, are at 0.
pub struct EdgeMeters {
    /// By cell. 0 inside the set, infinite where no path outside it leads.
    pub cells: Vec<f64>,
    /// The two cells each portal joins, and its metres.
    pub portals: Vec<([u32; 2], f64)>,
}

impl HubGraph {
    pub fn new(graph: &PortalGraphInput) -> Self {
        let cell_count = graph.cells.len();
        let valid = |cell: &HubCell| {
            let min = DVec3::from(cell.bounds_min.map(f64::from));
            let max = DVec3::from(cell.bounds_max.map(f64::from));
            !cell.solid && min.is_finite() && max.is_finite() && min.cmple(max).all()
        };
        let centroid = |cell: &HubCell| {
            (DVec3::from(cell.bounds_min.map(f64::from))
                + DVec3::from(cell.bounds_max.map(f64::from)))
                * 0.5
        };

        let mut portal_centroids = Vec::new();
        let mut incident: Vec<Vec<usize>> = vec![Vec::new(); cell_count];
        for portal in &graph.portals {
            let (front, back) = (portal.front as usize, portal.back as usize);
            if front >= cell_count || back >= cell_count {
                continue;
            }
            if graph.cells[front].solid || graph.cells[back].solid {
                continue;
            }
            let vertices: Vec<DVec3> = portal
                .vertices
                .iter()
                .map(|v| DVec3::from(v.map(f64::from)))
                .collect();
            let Some(center) = portal_metrics(&vertices).centroid else {
                continue;
            };
            let node = portal_centroids.len();
            portal_centroids.push(center);
            incident[front].push(node);
            incident[back].push(node);
        }

        let portal_count = portal_centroids.len();
        let mut hub_node = vec![None; cell_count];
        let mut hub_cell = Vec::new();
        for (cell, info) in graph.cells.iter().enumerate() {
            if valid(info) && !incident[cell].is_empty() {
                hub_node[cell] = Some(portal_count + hub_cell.len());
                hub_cell.push(cell as u32);
            }
        }
        let mut adjacency: Vec<Vec<(usize, f64)>> = vec![Vec::new(); portal_count + hub_cell.len()];
        for (cell, nodes) in incident.iter().enumerate() {
            let Some(hub) = hub_node[cell] else {
                continue;
            };
            let center = centroid(&graph.cells[cell]);
            for &portal in nodes {
                let cost = center.distance(portal_centroids[portal]);
                adjacency[hub].push((portal, cost));
                adjacency[portal].push((hub, cost));
            }
        }
        Self {
            portal_count,
            hub_node,
            hub_cell,
            adjacency,
        }
    }

    /// Cells the metric reaches, ascending.
    pub fn hub_cells(&self) -> &[u32] {
        &self.hub_cell
    }

    /// Every cell's hub-metric metres from the nearest of `sources`: 0 for a
    /// source, even one the graph does not reach, and infinite for a cell no
    /// path reaches.
    pub fn meters_from(&self, sources: &[u32]) -> Vec<f64> {
        let mut out = self.scratch();
        let hub_of = |cell: u32| self.hub_node.get(cell as usize).copied().flatten();
        let hubs: Vec<usize> = sources.iter().filter_map(|&cell| hub_of(cell)).collect();
        bounded_dijkstra(
            &self.adjacency,
            &hubs,
            f64::INFINITY,
            &mut out.distances,
            &mut out.touched,
        );
        let mut meters = vec![f64::INFINITY; self.hub_node.len()];
        for (cell, distance) in self.settled_cells(&out) {
            meters[cell as usize] = distance;
        }
        for &source in sources {
            if let Some(meters) = meters.get_mut(source as usize) {
                *meters = 0.0;
            }
        }
        meters
    }

    /// Metres from the edge of `inside`, along paths that never enter it.
    pub fn meters_past(&self, inside: &[u32]) -> EdgeMeters {
        let mut out = self.scratch();
        let hubs: Vec<usize> = inside
            .iter()
            .filter_map(|&cell| self.hub_node.get(cell as usize).copied().flatten())
            .collect();
        // At 0 already, these hubs are never settled, so no path crosses them.
        for &hub in &hubs {
            out.distances[hub] = 0.0;
        }
        let edge: Vec<usize> = hubs
            .iter()
            .flat_map(|&hub| self.adjacency[hub].iter().map(|&(portal, _)| portal))
            .collect();
        bounded_dijkstra(
            &self.adjacency,
            &edge,
            f64::INFINITY,
            &mut out.distances,
            &mut out.touched,
        );
        let mut cells = vec![f64::INFINITY; self.hub_node.len()];
        for (at, &cell) in self.hub_cell.iter().enumerate() {
            cells[cell as usize] = out.distances[self.portal_count + at];
        }
        for &cell in inside {
            if let Some(meters) = cells.get_mut(cell as usize) {
                *meters = 0.0;
            }
        }
        let cell_of = |hub: usize| self.hub_cell[hub - self.portal_count];
        let portals = (0..self.portal_count)
            .filter_map(|portal| match self.adjacency[portal].as_slice() {
                &[(front, _), (back, _)] => {
                    Some(([cell_of(front), cell_of(back)], out.distances[portal]))
                }
                _ => None,
            })
            .collect();
        EdgeMeters { cells, portals }
    }

    pub fn scratch(&self) -> HubDistances {
        HubDistances {
            distances: vec![f64::INFINITY; self.adjacency.len()],
            touched: Vec::new(),
        }
    }

    /// Settle every node within `max_meters` of `source`'s hub, clearing the
    /// previous source first. False when `source` has no hub.
    pub fn settle_from(&self, source: u32, max_meters: f64, out: &mut HubDistances) -> bool {
        for &node in &out.touched {
            out.distances[node] = f64::INFINITY;
        }
        out.touched.clear();
        let Some(Some(hub)) = self.hub_node.get(source as usize).copied() else {
            return false;
        };
        bounded_dijkstra(
            &self.adjacency,
            &[hub],
            max_meters,
            &mut out.distances,
            &mut out.touched,
        );
        true
    }

    /// Hub-metric meters from the last settled source to `cell`, if reached.
    pub fn meters_to(&self, out: &HubDistances, cell: u32) -> Option<f64> {
        let hub = self.hub_node.get(cell as usize).copied().flatten()?;
        let meters = out.distances[hub];
        meters.is_finite().then_some(meters)
    }

    /// Cells settled from the last source, with their meters, source included.
    pub fn settled_cells<'a>(
        &'a self,
        out: &'a HubDistances,
    ) -> impl Iterator<Item = (u32, f64)> + 'a {
        out.touched
            .iter()
            .filter(|&&node| node >= self.portal_count)
            .map(|&node| (self.hub_cell[node - self.portal_count], out.distances[node]))
    }
}

#[derive(Clone, Copy)]
pub struct PortalMetrics {
    pub centroid: Option<DVec3>,
    pub minimum_width: f64,
}

pub fn portal_metrics(vertices: &[DVec3]) -> PortalMetrics {
    if vertices.len() < 3 || vertices.iter().any(|vertex| !vertex.is_finite()) {
        return PortalMetrics {
            centroid: None,
            minimum_width: 0.0,
        };
    }
    let first = vertices[0];
    let mut normal = DVec3::ZERO;
    let mut weighted_centroid = DVec3::ZERO;
    let mut total_area = 0.0;
    for index in 1..vertices.len() - 1 {
        let second = vertices[index];
        let third = vertices[index + 1];
        let cross = (second - first).cross(third - first);
        let area = cross.length() * 0.5;
        normal += cross;
        weighted_centroid += (first + second + third) * (area / 3.0);
        total_area += area;
    }
    if !total_area.is_finite() || total_area <= 0.0 || normal.length_squared() <= 0.0 {
        return PortalMetrics {
            centroid: None,
            minimum_width: 0.0,
        };
    }
    let centroid = weighted_centroid / total_area;
    let normal = normal.normalize();
    let mut minimum_width = f64::INFINITY;
    for index in 0..vertices.len() {
        let edge = vertices[(index + 1) % vertices.len()] - vertices[index];
        if edge.length_squared() <= 0.0 {
            continue;
        }
        let in_plane_normal = normal.cross(edge).normalize();
        let (minimum, maximum) = vertices.iter().fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(minimum, maximum), vertex| {
                let projection = vertex.dot(in_plane_normal);
                (minimum.min(projection), maximum.max(projection))
            },
        );
        minimum_width = minimum_width.min(maximum - minimum);
    }
    PortalMetrics {
        centroid: centroid.is_finite().then_some(centroid),
        minimum_width: if minimum_width.is_finite() {
            minimum_width
        } else {
            0.0
        },
    }
}

#[derive(Clone, Copy)]
struct Frontier {
    cost: f64,
    node: usize,
}

impl PartialEq for Frontier {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Frontier {}
impl PartialOrd for Frontier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Frontier {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reversed for a min-heap on (cost, node).
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.node.cmp(&self.node))
    }
}

/// Dijkstra from the nearest of `sources`, settling nodes no farther than
/// `max_cost`.
/// `distances` must be all-infinite on entry; `touched` lists every node
/// written so the caller can reset them.
fn bounded_dijkstra(
    adjacency: &[Vec<(usize, f64)>],
    sources: &[usize],
    max_cost: f64,
    distances: &mut [f64],
    touched: &mut Vec<usize>,
) {
    touched.clear();
    let mut frontier = BinaryHeap::new();
    for &node in sources {
        if distances[node].is_infinite() {
            distances[node] = 0.0;
            touched.push(node);
            frontier.push(Frontier { cost: 0.0, node });
        }
    }
    while let Some(entry) = frontier.pop() {
        if entry.cost > distances[entry.node] {
            continue;
        }
        for &(next, cost) in &adjacency[entry.node] {
            let candidate = entry.cost + cost;
            if candidate <= max_cost && candidate < distances[next] {
                if distances[next].is_infinite() {
                    touched.push(next);
                }
                distances[next] = candidate;
                frontier.push(Frontier {
                    cost: candidate,
                    node: next,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(x: f32, solid: bool) -> HubCell {
        HubCell {
            bounds_min: [x, 0.0, 0.0],
            bounds_max: [x + 2.0, 2.0, 2.0],
            solid,
        }
    }

    /// The whole face at `x` between `front` and `back`.
    fn face(x: f32, front: u32, back: u32) -> HubPortal {
        HubPortal {
            front,
            back,
            vertices: vec![[x, 0.0, 0.0], [x, 2.0, 0.0], [x, 2.0, 2.0], [x, 0.0, 2.0]],
        }
    }

    /// Two-metre cubes in a row, 0 to 4, then a solid one and one apart.
    fn row() -> HubGraph {
        let mut cells: Vec<HubCell> = (0..5).map(|cell| cube(cell as f32 * 2.0, false)).collect();
        cells.extend([cube(10.0, true), cube(20.0, false)]);
        let portals = (0..4)
            .map(|cell| face((cell + 1) as f32 * 2.0, cell, cell + 1))
            .collect();
        HubGraph::new(&PortalGraphInput { cells, portals })
    }

    #[test]
    fn meters_from_several_cells_are_the_nearest_ones() {
        let far = f64::INFINITY;
        assert_eq!(row().meters_from(&[0]), [0.0, 2.0, 4.0, 6.0, 8.0, far, far]);
        assert_eq!(
            row().meters_from(&[3, 0, 3]),
            [0.0, 2.0, 2.0, 0.0, 2.0, far, far]
        );
    }

    // A source the portals do not join is still where it is.
    #[test]
    fn a_source_without_a_portal_is_at_no_distance() {
        let far = f64::INFINITY;
        assert_eq!(
            row().meters_from(&[6, 99]),
            [far, far, far, far, far, far, 0.0]
        );
        assert_eq!(row().meters_from(&[]), [far; 7]);
    }

    #[test]
    fn meters_past_a_set_start_at_its_edge_and_never_cross_it() {
        let far = f64::INFINITY;
        let past = row().meters_past(&[1, 2]);
        assert_eq!(past.cells, [1.0, 0.0, 0.0, 1.0, 3.0, far, far]);
        let portals = [([0, 1], 0.0), ([1, 2], 0.0), ([2, 3], 0.0), ([3, 4], 2.0)];
        assert_eq!(past.portals, portals);
        // Cell 0 lies past cell 1 alone.
        assert_eq!(row().meters_past(&[2]).cells[0], 3.0);
        let nothing = row().meters_past(&[]);
        assert_eq!(nothing.cells, [far; 7]);
    }

    // The compiler's one-source walk and the many-source one are one measure.
    #[test]
    fn one_source_settles_at_the_same_meters_either_way() {
        let graph = row();
        let mut scratch = graph.scratch();
        for &source in graph.hub_cells() {
            assert!(graph.settle_from(source, f64::INFINITY, &mut scratch));
            let all = graph.meters_from(&[source]);
            for &cell in graph.hub_cells() {
                assert_eq!(graph.meters_to(&scratch, cell), Some(all[cell as usize]));
            }
        }
    }
}
