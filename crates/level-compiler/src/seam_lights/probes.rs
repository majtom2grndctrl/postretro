// Which SH probes in a seam's cells a light outside it lights, by the term the
// direct SH bakes store for that light at that probe.
// See: context/lib/build_pipeline.md §PRL section IDs (Seam compile checks)

use super::{SeamLights, WatchedSeam};
use crate::governor::Governor;
use crate::mover_probe_channel::{ChannelLight, DirectEntry, MoverDirectBake, ProbeCells};
use crate::partition::find_leaf_for_point;
use crate::portals::Portal;
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, light_reaches_point, probe_direct_light_term, vec3_from,
};
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;

/// The probe grid and what lights it.
pub(crate) struct SeamProbes<'a> {
    pub(crate) ctx: RaytracingCtx<'a>,
    pub(crate) layout: &'a ProbeGridLayout,
    /// Runtime cells.
    pub(crate) tree: &'a crate::partition::BspTree,
    /// The lights ids 35 and 45 bake, each as its section bakes it.
    pub(crate) lights: &'a [ChannelLight<'a>],
    /// Each light's stored visibility past each mover pose; `None` with no
    /// analysed mover.
    pub(crate) direct: Option<&'a MoverDirectBake>,
    pub(crate) movers: Option<&'a KinematicGeometrySection>,
    /// By portal id.
    pub(crate) portals: &'a [Portal],
}

/// One valid probe: where the mover channel keeps it, and its index in the grid.
#[derive(Clone, Copy)]
struct ProbeAt {
    affinity_cell: u32,
    /// Its rank among the cell's valid probes.
    slot: usize,
    probe: usize,
}

impl SeamLights {
    /// Count each seam's probes that each light outside it lights.
    ///
    /// The SH sections sum their lights, and the per-light terms live only in
    /// the cache, so each (light, probe) pair in range takes the bake's own term
    /// again. A probe behind a shut door does not count: the engine scales the
    /// light there by the mover's stored visibility, which is zero.
    pub(crate) fn count_probes(&mut self, probes: &SeamProbes<'_>, governor: &Governor) {
        let grid = ProbeCells::of_layout(probes.layout);
        let mut inside: Vec<Vec<ProbeAt>> = vec![Vec::new(); self.seams.len()];
        for affinity_cell in 0..grid.valid_masks.len() {
            for (slot, probe) in grid.valid_probes(affinity_cell).into_iter().enumerate() {
                let cell = find_leaf_for_point(probes.tree, probes.layout.probe_positions[probe]);
                for (seam, inside) in self.seams.iter().zip(&mut inside) {
                    if seam.holds(cell as u32) {
                        inside.push(ProbeAt {
                            affinity_cell: affinity_cell as u32,
                            slot,
                            probe,
                        });
                    }
                }
            }
        }
        for (seam, inside) in self.seams.iter_mut().zip(&inside) {
            let doors = doors_of(seam, probes);
            let lights: Vec<&ChannelLight<'_>> = probes
                .lights
                .iter()
                .filter(|light| seam.outside.contains_key(&light.source_index))
                .collect();
            let counts = governor.ordered_map(0..lights.len(), 1, |index| {
                lit_count(lights[index], inside, &doors, probes)
            });
            for (light, count) in lights.iter().zip(counts) {
                seam.outside
                    .get_mut(&light.source_index)
                    .expect("only this seam's outside lights are counted")
                    .probes = count;
            }
        }
    }
}

/// The movers whose first pose shuts an opening between `seam` and the rest of
/// the map, by mover id.
fn doors_of(seam: &WatchedSeam, probes: &SeamProbes<'_>) -> Vec<u32> {
    let leads_out = |portal: u32| {
        let portal = &probes.portals[portal as usize];
        seam.holds(portal.front_leaf as u32) != seam.holds(portal.back_leaf as u32)
    };
    probes
        .movers
        .map_or(&[][..], |section| &section.movers)
        .iter()
        .filter(|mover| mover.sealed_portal_ids.iter().any(|&id| leads_out(id)))
        .map(|mover| mover.mover_id)
        .collect()
}

fn lit_count(
    light: &ChannelLight<'_>,
    inside: &[ProbeAt],
    doors: &[u32],
    probes: &SeamProbes<'_>,
) -> usize {
    let gates: Vec<&DirectEntry> = probes
        .direct
        .iter()
        .flat_map(|direct| &direct.lights)
        .filter(|entries| {
            (entries.namespace, entries.light_index) == (light.namespace, light.light_index)
        })
        .flat_map(|entries| &entries.entries)
        .filter(|entry| doors.contains(&entry.mover_id))
        .collect();
    // A mover's first pose is the one its sealed portals are taken at.
    let shut_out = |at: &ProbeAt| {
        gates
            .iter()
            .any(|entry| entry.cell == at.affinity_cell && entry.poses_at(at.slot)[0] == 0)
    };
    inside
        .iter()
        .filter(|at| {
            let position = vec3_from(probes.layout.probe_positions[at.probe]);
            light_reaches_point(&light.baked, position)
                && !shut_out(at)
                && probe_direct_light_term(
                    &probes.ctx,
                    position,
                    &light.baked,
                    light.seed_axis,
                    light.early_out,
                    probes.layout.probe_seed(at.probe),
                    None,
                ) != [0.0; 27]
        })
        .count()
}
