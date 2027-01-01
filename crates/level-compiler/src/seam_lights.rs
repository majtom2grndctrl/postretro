//! A warning on a seamless seam that a baked light outside it shines straight
//! into. The other map has no such light, or has it elsewhere, so the seam can
//! change brightness when the game swaps the two. Bounced light is left out.
//! See: context/lib/build_pipeline.md §PRL section IDs (Seam compile checks)

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use postretro_level_format::seams::{SeamMode, SeamsSection};

use crate::map_data::{LightType, MapLight};
use crate::partition::{BspChild, BspTree};

mod faces;
mod probes;

pub(crate) use faces::{SeamFaceWatch, TracedFaces};
pub(crate) use probes::SeamProbes;

/// How near a cell a light still stands in it. A light on the seam's edge, or
/// flush on a wall of it, is part of the seam: both maps build it.
const STANDS_IN_TOLERANCE_METERS: f64 = 1.0e-3;
/// Lights one warning names.
const MAX_LIGHTS_LISTED: usize = 4;

/// What one light outside a seam lights inside it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Reach {
    /// By face index, after the oversize-face cut.
    faces: BTreeSet<usize>,
    probes: usize,
}

/// One seamless seam, and every baked light that stands outside it by its index
/// in the map's light list.
struct WatchedSeam {
    /// This seam's record in id 61.
    seam_index: u32,
    /// Ascending runtime cell ids.
    cells: Vec<u32>,
    outside: BTreeMap<usize, Reach>,
}

impl WatchedSeam {
    fn holds(&self, cell: u32) -> bool {
        self.cells.binary_search(&cell).is_ok()
    }
}

/// Every seamless seam that some baked light stands outside of, filled in as
/// the bakes finish.
pub(crate) struct SeamLights {
    seams: Vec<WatchedSeam>,
}

impl SeamLights {
    /// `own_cells` holds each seam's cells, in id-61 order. `lights` are the
    /// baked lights with their indices in the map's light list; a dynamic light
    /// bakes nothing and a buried one lights nothing, so neither is there.
    /// `None` leaves nothing to check.
    pub(crate) fn find(
        seams: &SeamsSection,
        own_cells: Vec<Vec<u32>>,
        tree: &BspTree,
        lights: &[(usize, &MapLight)],
    ) -> Option<Self> {
        let seams: Vec<WatchedSeam> = seams
            .seams
            .iter()
            .zip(own_cells)
            .enumerate()
            .filter(|(_, (seam, cells))| seam.mode == SeamMode::Seamless && !cells.is_empty())
            .map(|(index, (_, cells))| WatchedSeam {
                seam_index: index as u32,
                outside: lights
                    .iter()
                    .filter(|(_, light)| !stands_in(light, tree, &cells))
                    .map(|&(source, _)| (source, Reach::default()))
                    .collect(),
                cells,
            })
            .filter(|seam| !seam.outside.is_empty())
            .collect();
        (!seams.is_empty()).then_some(Self { seams })
    }

    /// Count `face`, of runtime cell `cell`, as lit by `source` in each seam
    /// that holds the cell and not the light.
    fn add_face(&mut self, source: usize, face: usize, cell: u32) {
        for seam in self.seams.iter_mut().filter(|seam| seam.holds(cell)) {
            if let Some(reach) = seam.outside.get_mut(&source) {
                reach.faces.insert(face);
            }
        }
    }

    /// Warn once per seam that a light outside it reaches, naming each light by
    /// its label in `labels`.
    pub(crate) fn warn(&self, seams: &SeamsSection, labels: &[String]) {
        for seam in &self.seams {
            let name = &seams.seams[seam.seam_index as usize].name;
            if let Some(warning) = warning(name, &seam.outside, labels) {
                log::warn!("{warning}");
            }
        }
    }
}

/// Whether `light` stands in one of `cells`. An area light has no one place, so
/// each polygon it shines from must. A sun stands nowhere.
fn stands_in(light: &MapLight, tree: &BspTree, cells: &[u32]) -> bool {
    match (light.light_type, &light.area) {
        (LightType::Directional, _) => false,
        (LightType::Area, Some(emitter)) => emitter
            .polygons
            .iter()
            .all(|polygon| touches_cell(tree, polygon.centroid(), cells)),
        _ => touches_cell(tree, light.origin, cells),
    }
}

/// Whether a cell of `cells` comes within [`STANDS_IN_TOLERANCE_METERS`] of
/// `point`, by the planes that bound it.
fn touches_cell(tree: &BspTree, point: DVec3, cells: &[u32]) -> bool {
    if tree.nodes.is_empty() {
        return cells.contains(&0);
    }
    let mut stack = vec![BspChild::Node(0)];
    while let Some(child) = stack.pop() {
        match child {
            BspChild::Leaf(cell) => {
                if cells.binary_search(&(cell as u32)).is_ok() {
                    return true;
                }
            }
            BspChild::Node(index) => {
                let node = &tree.nodes[index];
                let distance = point.dot(node.plane_normal) - node.plane_distance;
                if distance >= -STANDS_IN_TOLERANCE_METERS {
                    stack.push(node.front.clone());
                }
                if distance <= STANDS_IN_TOLERANCE_METERS {
                    stack.push(node.back.clone());
                }
            }
        }
    }
    false
}

/// `None` when no light of `outside` reaches a face or a probe.
fn warning(seam: &str, outside: &BTreeMap<usize, Reach>, labels: &[String]) -> Option<String> {
    let mut reaching: Vec<(usize, usize, usize)> = outside
        .iter()
        .map(|(&source, reach)| (source, reach.faces.len(), reach.probes))
        .filter(|&(_, faces, probes)| faces + probes > 0)
        .collect();
    if reaching.is_empty() {
        return None;
    }
    // The sort is stable, so equals keep the map's order.
    reaching.sort_by_key(|&(_, faces, probes)| std::cmp::Reverse(faces + probes));
    let listed: Vec<String> = reaching
        .iter()
        .take(MAX_LIGHTS_LISTED)
        .map(|&(source, faces, probes)| {
            let label = labels
                .get(source)
                .map_or("a light with no source label", String::as_str);
            format!(
                "{label} reaches {} and {}",
                counted(faces, "face"),
                counted(probes, "light probe")
            )
        })
        .collect();
    let more = match reaching.len().saturating_sub(MAX_LIGHTS_LISTED) {
        0 => String::new(),
        more => format!("; and {more} more"),
    };
    let (lights, shine, them) = match reaching.len() {
        1 => ("1 light".to_owned(), "shines", "it"),
        count => (format!("{count} lights"), "shine", "each"),
    };
    Some(format!(
        "[Compiler] Seam `{seam}`: {lights} outside it {shine} straight into it, so the seam can \
         change brightness when the game swaps maps there: {}{more}. Move {them} into the seam, \
         or put a wall in the way; a shut door is not enough, as baked light passes through doors \
         onto walls and floors. If the other map has the same light shining in by the same way, \
         nothing changes and this can stay.",
        listed.join("; ")
    ))
}

fn counted(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        count => format!("{count} {noun}s"),
    }
}

#[cfg(test)]
mod tests;
