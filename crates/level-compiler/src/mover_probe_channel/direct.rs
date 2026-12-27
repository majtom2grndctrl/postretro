// Mover probe channel, direct half: per (mover, pose, gated light, valid
// probe) the share q of the light's baked soft visibility that survives with
// the mover posed, and the light's own per-probe tile T.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Mover probe channel)

use std::cell::RefCell;
use std::sync::Arc;

use glam::Vec3;
use postretro_level_format::delta_sh_volumes::DELTA_TILE_TEXEL_F16_COUNT;
use postretro_level_format::mover_probe_channel::{
    MOVER_IRRADIANCE_TILE_F16_COUNT, MoverLightNamespace, is_terminus,
};
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
};
use postretro_level_format::sh_reconstruct::local_xyz;
use rayon::prelude::*;

use super::direct_memo::{CellFrame, DirectMemo, MemoPrefix};
use super::edge_copy::copy_direct_edges;
use super::posed_solid::PosedMovers;
use super::visibility::{PosedOccluder, joint_soft_visibility};
use crate::affinity_grid::{
    AFFINITY_FACTOR, AffinityFlood, AffinityReachPolicy,
    decompose_affinity_for_lights_with_policies,
};
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::delta_sh_cache::ProbeEntryTally;
use crate::lightmap_bake::{DEFAULT_AREA_SAMPLE_COUNT, emitter_radius};
use crate::map_data::{LightType, MapLight};
use crate::mover_light_gate::{BOX_SLACK_M, sphere_touches_box};
use crate::probe_reach::{ProbeReachScene, cells_probe_bounds};
use crate::ray_traversal::{AtSky, RAY_EPSILON};
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, bake_probe_direct_rgb_posed, incident_radiance_at_point,
    pack_octahedral_irradiance_tile, segment_clear, soft_visibility_seed, vec3_from,
};
use crate::texel_footprint::ProbeEarlyOut;

/// One light the direct half gates, as id 35 (static) or id 45 (animated)
/// bakes it.
#[derive(Debug, Clone)]
pub(crate) struct ChannelLight<'a> {
    pub(crate) namespace: MoverLightNamespace,
    /// Its light index in `namespace`: AlphaLights for a static light with a
    /// record, the animated roster for an animated one, and the static-baked
    /// index (id 35's seed axis) for a bake-only light, which section
    /// assembly ranks into the section's bake-only roster.
    pub(crate) light_index: u32,
    /// The light as its section bakes it: authored for id 35, at unit
    /// radiance for id 45.
    pub(crate) baked: MapLight,
    /// The authored light, which the reach decomposition reads.
    pub(crate) authored: &'a MapLight,
    /// Its position in the map's light list (authored entity order), which
    /// the mover light gate's report names it by.
    pub(crate) source_index: usize,
    /// Its soft-visibility seed axis in its section's bake.
    pub(crate) seed_axis: u64,
    pub(crate) early_out: ProbeEarlyOut,
    /// Its section's affinity reach policy.
    pub(crate) policy: AffinityReachPolicy,
}

/// A mover the light may meet, posed at each pose its reach touches.
#[derive(Debug, Clone)]
pub(crate) struct LightMover {
    pub(crate) mover_id: u32,
    /// One per pose of the mover, in path order; `None` where the light's
    /// reach misses the pose.
    pub(crate) poses: Vec<Option<PosedOccluder>>,
}

/// The movers `light` may meet, ascending by id: every analysed mover with
/// some pose, terminus or mid, inside the ball its sample segments sweep, so
/// a light only a mid pose may block is gated. A probe the light lights lies
/// within its falloff range of the origin, and a sample target within its
/// emitter radius, so every segment lies in the larger ball; a sun's
/// segments reach every pose.
pub(crate) fn light_movers(light: &MapLight, movers: &PosedMovers) -> Vec<LightMover> {
    let reach = match light.light_type {
        LightType::Directional => None,
        LightType::Point | LightType::Spot => Some(
            f64::from(light.falloff_range.max(1.0e-4).max(emitter_radius(light)))
                + BOX_SLACK_M
                + f64::from(RAY_EPSILON),
        ),
        // Its reach sphere is centred on its origin, the centroid.
        LightType::Area => Some(light.reach_sphere().1 + BOX_SLACK_M + f64::from(RAY_EPSILON)),
    };
    movers
        .movers()
        .iter()
        .filter_map(|mover| {
            let poses: Vec<Option<PosedOccluder>> = mover
                .solids
                .iter()
                .map(|solid| {
                    let bounds = solid.bounds();
                    let reached = bounds.is_valid()
                        && reach
                            .is_none_or(|radius| sphere_touches_box(light.origin, radius, bounds));
                    reached.then(|| PosedOccluder::new(Arc::clone(solid)))
                })
                .collect();
            poses.iter().any(Option::is_some).then_some(LightMover {
                mover_id: mover.mover_id,
                poses,
            })
        })
        .collect()
}

/// One mover's gate on one light at one affinity cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DirectEntry {
    pub(crate) cell: u32,
    pub(crate) mover_id: u32,
    /// The mover's pose count N, as its id-57 record stores it.
    pub(crate) pose_count: usize,
    /// Per valid probe of the cell, x-fastest, `q` at each pose (byte
    /// `slot · N + pose`); `q = byte / 255`.
    pub(crate) visibility: Vec<u8>,
    /// The light's own term T per valid probe, x-fastest, in id 41's compact
    /// RGB f16 tile: what the section carries where no per-probe id-41 or
    /// id-45 entry holds it.
    pub(crate) tiles: Vec<u16>,
}

/// One light's entries, ascending by (cell, mover).
#[derive(Debug, Clone)]
pub(crate) struct LightEntries {
    pub(crate) namespace: MoverLightNamespace,
    /// As [`ChannelLight::light_index`].
    pub(crate) light_index: u32,
    pub(crate) entries: Vec<DirectEntry>,
}

/// The direct half of a build: every gated light's entries.
#[derive(Debug, Clone, Default)]
pub(crate) struct MoverDirectBake {
    pub(crate) lights: Vec<LightEntries>,
    /// The per-light memo's outcome over the lights that may meet a mover:
    /// hit, or re-baked. With no cache every such light is a miss. Tests
    /// read it; the stage's progress advances per (light, cell) as it bakes.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "tests read it; progress advances in the bake")
    )]
    pub(crate) memo: ProbeEntryTally,
}

impl DirectEntry {
    /// The probe at `slot`'s `q` byte at every pose, in pose order.
    pub(crate) fn poses_at(&self, slot: usize) -> &[u8] {
        &self.visibility[slot * self.pose_count..][..self.pose_count]
    }
}

impl MoverDirectBake {
    /// Heap bytes, by capacity, for the test ledger.
    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> u64 {
        (self.lights.capacity() * size_of::<LightEntries>()) as u64
            + self
                .lights
                .iter()
                .flat_map(|light| {
                    std::iter::once((light.entries.capacity() * size_of::<DirectEntry>()) as u64)
                        .chain(light.entries.iter().map(|entry| {
                            (entry.visibility.capacity() + entry.tiles.capacity() * 2) as u64
                        }))
                })
                .sum::<u64>()
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.lights.iter().map(|light| light.entries.len()).sum()
    }
}

/// The SH probe grid in affinity cells: each cell's valid probes as the
/// grid marks them, which is id 34's validity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProbeCells {
    pub(crate) dims: [u32; 3],
    pub(crate) affinity_dims: [u32; 3],
    /// Bit `local` (x-fastest within the cell) set for each valid probe.
    pub(crate) valid_masks: Vec<u64>,
}

impl ProbeCells {
    pub(crate) fn new(dims: [u32; 3], validity: impl Fn(usize) -> bool) -> Self {
        let affinity_dims = dims.map(|dim| dim.div_ceil(AFFINITY_FACTOR));
        let cells = affinity_dims.iter().map(|&dim| dim as usize).product();
        let valid_masks = (0..cells)
            .map(|cell| {
                cell_probes(dims, affinity_dims, cell)
                    .filter(|&(_, probe)| validity(probe))
                    .fold(0u64, |mask, (local, _)| mask | 1 << local)
            })
            .collect();
        Self {
            dims,
            affinity_dims,
            valid_masks,
        }
    }

    pub(crate) fn of_layout(layout: &ProbeGridLayout) -> Self {
        Self::new(layout.dims, |probe| layout.validity[probe] != 0)
    }

    /// The dense index of each valid probe in `cell`, x-fastest.
    pub(crate) fn valid_probes(&self, cell: usize) -> Vec<usize> {
        self.valid_locals(cell).map(|(_, probe)| probe).collect()
    }

    /// `(local bit, dense index)` of each valid probe in `cell`, x-fastest.
    pub(crate) fn valid_locals(&self, cell: usize) -> impl Iterator<Item = (usize, usize)> {
        let mask = self.valid_masks[cell];
        cell_probes(self.dims, self.affinity_dims, cell)
            .filter(move |&(local, _)| mask & (1 << local) != 0)
    }
}

/// `(local, dense probe index)` of every in-grid probe of `cell`, x-fastest.
fn cell_probes(
    dims: [u32; 3],
    affinity_dims: [u32; 3],
    cell: usize,
) -> impl Iterator<Item = (usize, usize)> {
    let factor = AFFINITY_FACTOR as usize;
    let [ax, ay, _] = affinity_dims.map(|dim| dim as usize);
    let [nx, ny, nz] = dims.map(|dim| dim as usize);
    let origin = [
        cell % ax * factor,
        cell / ax % ay * factor,
        cell / (ax * ay) * factor,
    ];
    (0..factor * factor * factor).filter_map(move |local| {
        let (lx, ly, lz) = local_xyz(local);
        let [x, y, z] = [origin[0] + lx, origin[1] + ly, origin[2] + lz];
        (x < nx && y < ny && z < nz).then_some((local, x + y * nx + z * nx * ny))
    })
}

/// What the direct bake traces: the static world id 35 traces, the probe
/// grid, and the build's affinity flood the reach decomposition reads.
pub(crate) struct DirectScene<'a> {
    pub(crate) ctx: RaytracingCtx<'a>,
    pub(crate) layout: &'a ProbeGridLayout,
    pub(crate) cells: &'a ProbeCells,
    pub(crate) flood: &'a AffinityFlood<'a>,
}

/// Bake every light's entries, from the per-light memo where it holds them.
/// Output follows `lights`' order, holding only lights with an entry, so the
/// bytes never depend on the worker count.
pub(crate) fn bake_direct(
    posed: &PosedMovers,
    lights: &[ChannelLight<'_>],
    scene: &DirectScene<'_>,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> anyhow::Result<MoverDirectBake> {
    // Per light, the movers it may meet.
    let movers: Vec<Vec<LightMover>> = lights
        .iter()
        .map(|light| light_movers(&light.baked, posed))
        .collect();
    let mut baked: Vec<Option<Vec<DirectEntry>>> = vec![None; lights.len()];
    // The cells each light that may meet a mover reaches: the reach cull's
    // answer, which both its memo key and its bake read.
    let gated: Vec<usize> = (0..lights.len())
        .filter(|&slot| !movers[slot].is_empty())
        .collect();
    for slot in (0..lights.len()).filter(|slot| movers[*slot].is_empty()) {
        baked[slot] = Some(Vec::new());
    }
    let light_cells = reached_cells(lights, &gated, scene)?;
    let memo =
        cache.map(|cache| DirectMemo::new(cache, MemoPrefix::new(scene), CellFrame::of(scene)));
    let mut keys: Vec<Option<CacheKey>> = (0..lights.len()).map(|_| None).collect();
    let mut tally = ProbeEntryTally::default();
    if let Some(memo) = memo.as_ref() {
        let reach_scene = ProbeReachScene::new(scene.ctx.geometry, scene.ctx.primitives);
        let gated_keys: Vec<CacheKey> = gated
            .par_iter()
            .map(|&slot| {
                light_key(
                    memo,
                    &lights[slot],
                    &light_cells[slot],
                    &movers[slot],
                    scene,
                    &reach_scene,
                )
            })
            .collect();
        let mut hits = 0;
        for (&slot, key) in gated.iter().zip(gated_keys) {
            if let Some(entries) = memo.get(&key, scene.cells, &movers[slot]) {
                baked[slot] = Some(entries);
                hits += 1;
            } else {
                keys[slot] = Some(key);
            }
        }
        memo.log_outcome(gated.len(), hits);
        tally.hits = hits;
    }
    tally.misses = gated.len() - tally.hits;

    let missing: Vec<usize> = (0..lights.len())
        .filter(|&slot| baked[slot].is_none())
        .collect();
    // One work item per (light, reached cell): a sun's whole-map reach
    // spreads across every worker, and the collect keeps item order.
    let items: Vec<(usize, u32)> = missing
        .iter()
        .flat_map(|&slot| light_cells[slot].iter().map(move |&cell| (slot, cell)))
        .collect();
    // Every gated light's (light, reached cell) pairs; a memo hit serves
    // its light's pairs at once.
    let gated_units: usize = gated.iter().map(|&slot| light_cells[slot].len()).sum();
    control.publish_total(gated_units);
    control.advance_cached(gated_units - items.len());
    let cell_entries: Vec<Vec<DirectEntry>> = items
        .par_iter()
        .map(|&(slot, cell)| {
            let _permit = control.governor().enter();
            let entries = bake_cell(&lights[slot], &movers[slot], cell, scene);
            control.advance_fresh(1);
            entries
        })
        .collect();
    for slot in &missing {
        baked[*slot] = Some(Vec::new());
    }
    for (&(slot, _), entries) in items.iter().zip(cell_entries) {
        baked[slot]
            .as_mut()
            .expect("every missing light was just reset")
            .extend(entries);
    }
    // The memo and the section both read entries by (cell, mover), whatever
    // order the reach decomposition lists cells in.
    for slot in &missing {
        if let Some(entries) = baked[*slot].as_mut() {
            entries.sort_by_key(|entry| (entry.cell, entry.mover_id));
            entries.dedup_by_key(|entry| (entry.cell, entry.mover_id));
            // Held through the direct half at their length: the SH base
            // gate prices the entries, not their growth slack.
            entries.shrink_to_fit();
        }
    }
    if let Some(memo) = memo.as_ref() {
        for (slot, key) in keys.iter().enumerate() {
            if let (Some(key), Some(entries)) = (key, baked[slot].as_ref()) {
                memo.put(key, entries);
            }
        }
    }

    let mut lights: Vec<LightEntries> = lights
        .iter()
        .zip(baked)
        .filter_map(|(light, entries)| {
            let entries = entries.expect("every light baked or hit");
            (!entries.is_empty()).then_some(LightEntries {
                namespace: light.namespace,
                light_index: light.light_index,
                entries,
            })
        })
        .collect();
    lights.shrink_to_fit();
    // The memo keeps the traced q; each build copies enclosure-run edges
    // over it, before the section reads the q.
    copy_direct_edges(&mut lights, posed, scene.cells, scene.layout);
    Ok(MoverDirectBake {
        lights,
        memo: tally,
    })
}

/// The affinity cells each light at `slots` reaches, by the reach cull over
/// its section's policy, in the light's slot (empty elsewhere).
fn reached_cells(
    lights: &[ChannelLight<'_>],
    slots: &[usize],
    scene: &DirectScene<'_>,
) -> anyhow::Result<Vec<Vec<u32>>> {
    let reach = decompose_affinity_for_lights_with_policies(
        scene.flood,
        &slots
            .iter()
            .map(|&slot| lights[slot].authored)
            .collect::<Vec<_>>(),
        &slots
            .iter()
            .map(|&slot| lights[slot].policy)
            .collect::<Vec<_>>(),
    );
    anyhow::ensure!(
        slots.is_empty() || reach.affinity_dims == scene.cells.affinity_dims,
        "mover probe channel: reach grid {:?} disagrees with the probe grid's {:?}",
        reach.affinity_dims,
        scene.cells.affinity_dims,
    );
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); lights.len()];
    for (&slot, reached) in slots.iter().zip(reach.per_light_cells) {
        cells[slot] = reached;
    }
    Ok(cells)
}

/// `light`'s memo key over the `cells` it reaches and the `movers` it may
/// meet, its reach the triangles its segments to those cells' probes can
/// meet.
fn light_key(
    memo: &DirectMemo<'_>,
    light: &ChannelLight<'_>,
    cells: &[u32],
    movers: &[LightMover],
    scene: &DirectScene<'_>,
    reach_scene: &ProbeReachScene<'_>,
) -> CacheKey {
    let reach = reach_scene.light_reach(
        &light.baked,
        cells_probe_bounds(scene.layout, scene.cells.affinity_dims, cells),
    );
    memo.key(light, &reach, cells, scene.cells, movers)
}

/// The memo key `bake_direct` files `light` under in `scene`, its movers
/// those `posed` places: what a test compares across edits.
#[cfg(test)]
pub(crate) fn memo_key(
    cache: &StageCache,
    light: &ChannelLight<'_>,
    posed: &PosedMovers,
    scene: &DirectScene<'_>,
) -> CacheKey {
    let lights = std::slice::from_ref(light);
    let cells = reached_cells(lights, &[0], scene).expect("reach grid matches");
    let memo = DirectMemo::new(cache, MemoPrefix::new(scene), CellFrame::of(scene));
    light_key(
        &memo,
        light,
        &cells[0],
        &light_movers(&light.baked, posed),
        scene,
        &ProbeReachScene::new(scene.ctx.geometry, scene.ctx.primitives),
    )
}

/// Static-trace results for one probe and light, by sample target. The
/// sample set is fixed by the probe, light and seed, so every mover and pose
/// at the probe reuses one static trace per sample.
#[derive(Default)]
struct StaticSamples(RefCell<Vec<(Vec3, bool)>>);

impl StaticSamples {
    fn clear(&self, ctx: &RaytracingCtx<'_>, from: Vec3, to: Vec3, at_sky: AtSky) -> bool {
        if let Some(&(_, clear)) = self.0.borrow().iter().find(|(target, _)| *target == to) {
            return clear;
        }
        let clear = segment_clear(ctx, from, to, at_sky);
        self.0.borrow_mut().push((to, clear));
        clear
    }
}

/// `light`'s entries at `cell`: one per mover whose posed brushes meet a
/// static-clear sample at some valid probe at some pose. A probe where the
/// light's term is zero keeps q = 1, as does one no pose can meet.
///
/// Enclosure decides only at a terminus: a terminus that encloses the probe
/// keeps q = 1 and reads the light's mover-absent term there, so rest
/// lighting is the base's. A mid pose that encloses the probe runs the same
/// joint trace as every other pose and stores the q it leaves. Each segment
/// lifts twice, along the light's direction and then the segment's, while
/// the enclosure inset covers one lift: a segment starting in solid is
/// blocked, so q is 0 where the light is statically clear, except that a
/// probe within two lifts of a face may keep the samples whose second lift
/// escapes the brush. That is a traced value, never a flag or a weight: the
/// probe stays in the blend at its full weight and darkens it, so a probe
/// layer inside a thin mover wall carries no light into the room behind it
/// mid-travel. After the memo, the first and last read poses of each run of
/// enclosing poses take their read clear neighbour's q instead
/// ([`super::edge_copy`]).
///
/// Every pose bakes, mid poses included, and wherever the light reaches:
/// never only the near-field domain, and never skipping a pose the author
/// ramp squeezes out.
pub(crate) fn bake_cell(
    light: &ChannelLight<'_>,
    movers: &[LightMover],
    cell: u32,
    scene: &DirectScene<'_>,
) -> Vec<DirectEntry> {
    let probes = scene.cells.valid_probes(cell as usize);
    if probes.is_empty() || movers.is_empty() {
        return Vec::new();
    }
    let layout = scene.layout;
    let at_sky = AtSky::for_light(&light.baked);
    let mut visibility: Vec<Vec<u8>> = movers
        .iter()
        .map(|gate| vec![u8::MAX; probes.len() * gate.poses.len()])
        .collect();
    let mut met = vec![false; movers.len()];
    for (slot, &probe) in probes.iter().enumerate() {
        let point = vec3_from(layout.probe_positions[probe]);
        let Some((radiance, l)) = incident_radiance_at_point(&light.baked, point) else {
            continue;
        };
        if radiance == Vec3::ZERO {
            continue;
        }
        let seed = soft_visibility_seed(layout.probe_seed(probe), 0, light.seed_axis);
        let statics = StaticSamples::default();
        for (mover, gate) in movers.iter().enumerate() {
            let pose_count = gate.poses.len();
            for (pose, occluder) in gate.poses.iter().enumerate() {
                let Some(occluder) = occluder else {
                    continue;
                };
                // An enclosing terminus reads the base; an enclosing mid pose
                // traces like any other pose.
                if (is_terminus(pose, pose_count) && occluder.encloses(point))
                    || !occluder.may_meet(point, &light.baked)
                {
                    continue;
                }
                let joint = joint_soft_visibility(
                    point,
                    l,
                    &light.baked,
                    seed,
                    DEFAULT_AREA_SAMPLE_COUNT,
                    light.early_out,
                    |from, to| statics.clear(&scene.ctx, from, to, at_sky),
                    |from, to| occluder.blocks(scene.ctx.geometry, from, to, at_sky),
                );
                if joint.meets_mover() {
                    visibility[mover][slot * pose_count + pose] = joint.surviving_byte();
                    met[mover] = true;
                }
            }
        }
    }
    if !met.contains(&true) {
        return Vec::new();
    }
    let tiles: Vec<u16> = probes
        .iter()
        .flat_map(|&probe| own_tile(light, &scene.ctx, layout, probe))
        .collect();
    movers
        .iter()
        .zip(visibility)
        .zip(met)
        .filter(|(_, met)| *met)
        .map(|((gate, visibility), _)| DirectEntry {
            cell,
            mover_id: gate.mover_id,
            pose_count: gate.poses.len(),
            visibility,
            tiles: tiles.clone(),
        })
        .collect()
}

/// The light's term at `probe` as its section bakes it alone, in id 41's
/// compact tile: the same lift, seed, early-out and packing.
fn own_tile(
    light: &ChannelLight<'_>,
    ctx: &RaytracingCtx<'_>,
    layout: &ProbeGridLayout,
    probe: usize,
) -> Vec<u16> {
    let coefficients = bake_probe_direct_rgb_posed(
        ctx,
        vec3_from(layout.probe_positions[probe]),
        &[&light.baked],
        &[light.seed_axis],
        &[light.early_out],
        layout.probe_seed(probe),
        None,
    );
    let tile: Vec<u16> = pack_octahedral_irradiance_tile(
        &coefficients,
        true,
        DEFAULT_IRRADIANCE_TILE_DIMENSION,
        DEFAULT_IRRADIANCE_TILE_BORDER,
    )
    .into_iter()
    .flat_map(|texel| {
        let rgba = texel.rgba;
        [rgba[0], rgba[1], rgba[2]]
    })
    .collect();
    debug_assert_eq!(DELTA_TILE_TEXEL_F16_COUNT, 3);
    debug_assert_eq!(tile.len(), MOVER_IRRADIANCE_TILE_F16_COUNT);
    tile
}
