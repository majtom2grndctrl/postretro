// The occluder partition and the runtime cells it yields: classification on a
// first-pass tree of every brush, the two-tier build, and the cell view and
// cell-id portal set every runtime-cell reader takes.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;

use anyhow::Result;
use postretro_level_format::bsp::BspLeavesSection;
use postretro_level_format::seams::SeamsSection;

use crate::map_data::{BrushVolume, MapKinematicMover, MapStreamingHintRegion};
use crate::pack;
use crate::partition::occluder_classify::{
    OCCLUDER_ABSOLUTE_LENGTH_M, OCCLUDER_FLOOR_M, OCCLUDER_SEE_OVER_M, OCCLUDER_SPAN_FRACTION,
    OccluderClassification, OccluderVerdict, OpenSpace, classify_occluders,
};
use crate::partition::occluder_cluster::OCCLUDER_COVERAGE_FRACTION;
use crate::partition::{
    self, Aabb, BspTree, CAP_MIN_OPEN_SLICE_FRACTION, CAP_MIN_PIECE_FRACTION, CELL_CEILING_M,
    CellSizeCap, CellTree, DoorSplitter, FREE_END_MIN_OPEN_PROBES, FREE_END_PROBE_DEPTHS_M,
    FREE_END_PROBE_FRACTIONS, FREE_END_PROBE_OFFSET_M, GRID_FIRST_MIN_OPEN_SLICE_FRACTION,
    GRID_FIRST_MIN_WIDTH_PITCHES, OccluderTier, PartitionResult, SHADOW_PRISM_LENGTH_FACTOR,
    SeamBrush, SeamCuts, ShadowPrism, build_bsp_from_solid_brushes, recognize_doors, shadow_prisms,
};
use crate::portals::{self, Portal};
use crate::visibility;

/// The two-tier partition: the full tree with its faces, the record of
/// which of its leaves each occluder-tier leaf holds, the full tree's
/// exterior flood the faces were listed by, and what the collapse pass reads
/// beside them: the doors' planes, the level seams' brushes, the authored
/// split hints and the cell-grid pitch the tier was capped at.
pub(crate) struct OccluderPartition {
    pub(crate) result: PartitionResult,
    /// The uncollapsed tier: faces clip through its nodes and list by its
    /// pockets.
    pub(crate) tier: OccluderTier,
    /// The full tree's exterior leaves, flooded over its own portals.
    pub(crate) full_exterior: HashSet<usize>,
    /// The full tree's portal count, for the runtime-cells log.
    pub(crate) full_tree_portal_count: usize,
    /// The full tree's void flood, which the leak test reads instead of
    /// [`Self::full_exterior`].
    pub(crate) void_reach: visibility::VoidReach,
    /// Each recognised door's planes and closed bounds: the collapse never
    /// undoes a split on a door's plane whose sides' open leaves reach it.
    pub(crate) doors: Vec<collapse::DoorPlanes>,
    /// Each seamless seam's brushes: the collapse never undoes a split their
    /// sides make.
    pub(crate) seams: Vec<SeamBrush>,
    /// The map's `stream_split_volume` regions, whose matched splits the
    /// collapse never undoes. Empty unless [`Self::with_split_hints`] set
    /// them: hints never shape the tier itself.
    pub(crate) split_hints: Vec<MapStreamingHintRegion>,
    pub(crate) pitch_m: f64,
}

impl OccluderPartition {
    /// This partition with the map's `stream_split_volume` regions for the
    /// collapse to keep.
    pub(crate) fn with_split_hints(mut self, split_hints: &[MapStreamingHintRegion]) -> Self {
        self.split_hints = split_hints.to_vec();
        self
    }
}

/// Classify every static brush and recognise the doors among `movers`, then
/// build the two-tier tree on the verdicts, the shadow prisms of the
/// occluding wall faces, the door splitters, the cell-size cap and the sides
/// of the brushes in `seams` that bound a seamless seam, flood it
/// from outside, and extract world faces per (side, pre-collapse pocket)
/// ([`world_faces`]). Classification, prisms and doors are logged at info.
/// `pitch_m` is the resolved cell-grid pitch (`partition::resolve_cell_pitch`).
///
/// `see_through` flags, per brush, one that seals nothing. It stays in the
/// list, so every per-brush table still indexes by it, but takes no part in
/// classification, prisms, doors or the tree and buries nothing; its sides
/// still project into the open space around them, cut by the solid brushes.
///
/// `movers` are the map's, in order, without their see-through brushes
/// ([`SurfaceClasses::light_blocking_movers`]), so a door cuts cells only by
/// the brushes that seal: a mover of see-through brushes alone cuts none.
///
/// [`SurfaceClasses::light_blocking_movers`]:
///     crate::surface_classes::SurfaceClasses::light_blocking_movers
pub(crate) fn partition_with_occluders(
    brushes: &[BrushVolume],
    see_through: &[bool],
    movers: &[MapKinematicMover],
    seams: &SeamsSection,
    pitch_m: f64,
) -> Result<OccluderPartition> {
    let first_pass = FirstPass::build(brushes, see_through)?;
    let (classification, doors) = match &first_pass {
        Some(first_pass) => {
            let space = first_pass.space();
            (
                classify_occluders(brushes, see_through, &space),
                recognize_doors(movers, brushes, see_through, &space),
            )
        }
        // Nothing solid: any brush there is see-through.
        None => (
            OccluderClassification {
                verdicts: vec![OccluderVerdict::SeeThrough; brushes.len()],
                clusters: Vec::new(),
            },
            Vec::new(),
        ),
    };
    log_classification(&classification);
    log_doors(&doors, movers);
    let cap = first_pass
        .as_ref()
        .map(|first_pass| CellSizeCap::new(pitch_m, first_pass.space(), &classification));
    let prisms = first_pass
        .as_ref()
        .map(|first_pass| shadow_prisms(brushes, &classification, &first_pass.space()))
        .unwrap_or_default();
    log_prisms(&prisms);
    let seams = SeamBrush::of_seams(seams);
    let seam_cuts = first_pass
        .as_ref()
        .filter(|_| !seams.is_empty())
        .map(|first_pass| SeamCuts::new(&seams, first_pass.space()));
    let (tree, tier) = partition::partition_with_occluder_tier(
        brushes,
        &classification.tier_roles(),
        &classification.occluding_sections(),
        &prisms,
        &doors,
        cap.as_ref(),
        seam_cuts.as_ref(),
    )?;
    let world_faces::WorldFaces {
        result,
        full_exterior,
        full_tree_portal_count,
        void_reach,
    } = world_faces::extract_world_faces(tree, &tier, brushes, see_through);
    let doors = doors
        .iter()
        .map(|door| collapse::DoorPlanes {
            planes: door
                .broad_planes
                .iter()
                .chain(&door.edge_planes)
                .copied()
                .collect(),
            bounds: movers[door.mover_index].brush_volumes.iter().fold(
                Aabb::empty(),
                |mut bounds, brush| {
                    bounds.expand_aabb(&brush.aabb);
                    bounds
                },
            ),
        })
        .collect();
    Ok(OccluderPartition {
        result,
        tier,
        full_exterior,
        full_tree_portal_count,
        void_reach,
        doors,
        seams,
        split_hints: Vec::new(),
        pitch_m,
    })
}

/// Classify every brush against a first pass: the single-tier tree of every
/// static brush and its exterior flood, which bound each face's open space.
#[cfg(test)]
pub(crate) fn classify(brushes: &[BrushVolume]) -> Result<OccluderClassification> {
    let solid = vec![false; brushes.len()];
    Ok(match FirstPass::build(brushes, &solid)? {
        Some(first_pass) => classify_occluders(brushes, &solid, &first_pass.space()),
        None => OccluderClassification::default(),
    })
}

/// The partition and runtime cells the pipeline builds across
/// `pipeline/partition_stage.rs` and `pipeline/world_stages.rs`, for tests that must exercise what ships.
#[cfg(test)]
pub(crate) struct ShippedCells {
    /// The partition as the tier build left it, before the collapse.
    pub(crate) partition: OccluderPartition,
    /// The collapsed tier the runtime cells group by.
    pub(crate) tier: OccluderTier,
    /// The full tree's exterior flood over its own portals.
    pub(crate) full_exterior: HashSet<usize>,
    pub(crate) runtime: RuntimeCells,
}

#[cfg(test)]
impl ShippedCells {
    /// The fixtures are Quake-shaped, so they partition at the Quake pitch.
    pub(crate) fn build(brushes: &[BrushVolume], movers: &[MapKinematicMover]) -> Result<Self> {
        Self::build_at(brushes, movers, quake_pitch_m())
    }

    /// [`Self::build`] at a resolved cell-grid pitch.
    pub(crate) fn build_at(
        brushes: &[BrushVolume],
        movers: &[MapKinematicMover],
        pitch_m: f64,
    ) -> Result<Self> {
        let solid = vec![false; brushes.len()];
        Self::of_partition(partition_with_occluders(
            brushes,
            &solid,
            movers,
            &SeamsSection::default(),
            pitch_m,
        )?)
    }

    /// The cells of `map_data` with every brush solid: its brushes and movers
    /// at `pitch_m`, cut by its seams, with its split hints kept through the
    /// collapse.
    pub(crate) fn of_map(map_data: &crate::map_data::MapData, pitch_m: f64) -> Result<Self> {
        Self::of_classed_map(
            map_data,
            &vec![false; map_data.brush_volumes.len()],
            &map_data.kinematic_movers,
            pitch_m,
        )
    }

    /// The cells of `map_data` as the pipeline ships them, `see_through`
    /// flagging its see-through brushes and `movers` its movers without theirs.
    pub(crate) fn of_classed_map(
        map_data: &crate::map_data::MapData,
        see_through: &[bool],
        movers: &[MapKinematicMover],
        pitch_m: f64,
    ) -> Result<Self> {
        Self::of_partition(
            partition_with_occluders(
                &map_data.brush_volumes,
                see_through,
                movers,
                &map_data.seams,
                pitch_m,
            )?
            .with_split_hints(&map_data.streaming_split_regions),
        )
    }

    fn of_partition(partition: OccluderPartition) -> Result<Self> {
        let (runtime, tier, full_exterior) = RuntimeCells::of_partition(&partition);
        Ok(Self {
            partition,
            tier,
            full_exterior,
            runtime,
        })
    }
}

/// The Quake cell-grid pitch, 1024 units, which the runtime-cells fixtures
/// are built against.
#[cfg(test)]
pub(crate) fn quake_pitch_m() -> f64 {
    crate::format::quake_map::cell_grid_pitch_m(crate::map_format::MapFormat::IdTech2)
        .expect("Quake maps resolve a cell-grid pitch")
}

/// The doors among `movers`, recognised against the first pass as
/// `partition_with_occluders` recognises them.
#[cfg(test)]
pub(crate) fn doors(
    brushes: &[BrushVolume],
    movers: &[MapKinematicMover],
) -> Result<Vec<DoorSplitter>> {
    let solid = vec![false; brushes.len()];
    Ok(match FirstPass::build(brushes, &solid)? {
        Some(first_pass) => recognize_doors(movers, brushes, &solid, &first_pass.space()),
        None => Vec::new(),
    })
}

/// The single-tier tree of every solid static brush and its exterior flood:
/// the open space classification and door recognition measure against. `None`
/// for a map with no solid brush.
struct FirstPass {
    tree: BspTree,
    exterior: HashSet<usize>,
}

impl FirstPass {
    fn build(brushes: &[BrushVolume], see_through: &[bool]) -> Result<Option<Self>> {
        if see_through.iter().all(|&see_through| see_through) {
            return Ok(None);
        }
        let tree = build_bsp_from_solid_brushes(brushes, see_through)?;
        let first_pass_portals = portals::generate_portals(&tree);
        let exterior = visibility::find_exterior_leaves_quietly(&tree, &first_pass_portals);
        Ok(Some(Self { tree, exterior }))
    }

    fn space(&self) -> OpenSpace<'_> {
        OpenSpace::new(&self.tree, &self.exterior)
    }
}

fn log_prisms(prisms: &[ShadowPrism]) {
    let probes = FREE_END_PROBE_FRACTIONS.len() * FREE_END_PROBE_DEPTHS_M.len();
    log::info!(
        "[Compiler] Shadow prisms: {} occluding wall faces with a free end, {} end planes, \
         {} ended by the length bound ({SHADOW_PRISM_LENGTH_FACTOR} × the face's longer broad \
         extent); an end is free when it meets no solid and at least \
         {FREE_END_MIN_OPEN_PROBES} of its {probes} probes {FREE_END_PROBE_OFFSET_M} m past it \
         are open",
        prisms.len(),
        prisms
            .iter()
            .map(|prism| prism.splitters.len())
            .sum::<usize>(),
        prisms.iter().filter(|prism| prism.truncated).count(),
    );
}

fn log_doors(doors: &[DoorSplitter], movers: &[MapKinematicMover]) {
    let ids: Vec<String> = doors
        .iter()
        .map(|door| movers[door.mover_index].mover_id.to_string())
        .collect();
    log::info!(
        "[Compiler] Door recognition: {} of {} kinematic movers seal a doorway at their \
         closed pose{}{}",
        doors.len(),
        movers.len(),
        if ids.is_empty() { "" } else { ": movers " },
        ids.join(", "),
    );
}

fn log_classification(classification: &OccluderClassification) {
    let count = |verdict: OccluderVerdict| {
        classification
            .verdicts
            .iter()
            .filter(|&&v| v == verdict)
            .count()
    };
    let sections = || {
        classification
            .clusters
            .iter()
            .flat_map(|cluster| &cluster.sections)
    };
    let occluding_members: HashSet<usize> = sections()
        .filter(|section| section.occludes)
        .flat_map(|section| section.members.iter().copied())
        .collect();
    log::info!(
        "[Compiler] Occluder classification: {} brushes, {} occlude alone; exempt alone: \
         {} under floor, {} no open face, {} short span, {} low top; {} clusters, {} sections, \
         {} occlude ({} member brushes); constants: floor {OCCLUDER_FLOOR_M} m, absolute \
         length {OCCLUDER_ABSOLUTE_LENGTH_M} m, span fraction {OCCLUDER_SPAN_FRACTION}, \
         see-over {OCCLUDER_SEE_OVER_M} m, coverage {OCCLUDER_COVERAGE_FRACTION}",
        classification.verdicts.len(),
        count(OccluderVerdict::Occludes),
        count(OccluderVerdict::UnderFloor),
        count(OccluderVerdict::NoOpenFace),
        count(OccluderVerdict::ShortSpan),
        count(OccluderVerdict::LowTop),
        classification.clusters.len(),
        sections().count(),
        sections().filter(|section| section.occludes).count(),
        occluding_members.len(),
    );
}

/// The runtime cells of a two-tier tree and the portals between them, in
/// cell ids. Every stage that reads cell ids reads these; the full tree and
/// its exterior flood stay with the readers of exact sub-leaf solidity.
pub(crate) struct RuntimeCells {
    pub(crate) cells: CellTree,
    pub(crate) portals: Vec<Portal>,
}

impl RuntimeCells {
    /// The runtime cells of a two-tier partition as the pipeline ships them,
    /// the collapsed tier they group by, and the full tree's exterior flood
    /// over its own portals, which the readers of exact sub-leaf solidity
    /// take: [`collapse::collapse`], then [`Self::build`], in one call. The
    /// pipeline makes the calls apart.
    #[cfg(test)]
    pub(crate) fn of_partition(
        partition: &OccluderPartition,
    ) -> (Self, OccluderTier, HashSet<usize>) {
        let tree = &partition.result.tree;
        let full_exterior = partition.full_exterior.clone();
        let full_tree_portal_count = partition.full_tree_portal_count;
        let tier = collapse::collapse(
            tree,
            partition.tier.clone(),
            &full_exterior,
            &partition.doors,
            &partition.seams,
            &partition.split_hints,
            partition.pitch_m,
        );
        let runtime = Self::build(
            tree,
            &tier,
            &full_exterior,
            full_tree_portal_count,
            partition.pitch_m,
        );
        (runtime, tier, full_exterior)
    }

    /// Group `tree`'s leaves into cells, one per connected interior pocket
    /// of each of `tier`'s leaves, and generate the runtime portals at the
    /// tier's nodes. `exterior_leaves` is the full tree's flood over its own
    /// portals, `full_tree_portal_count` their number and `pitch_m` the
    /// cell-grid pitch the tier was capped at, for the log.
    pub(crate) fn build(
        tree: &BspTree,
        tier: &OccluderTier,
        exterior_leaves: &HashSet<usize>,
        full_tree_portal_count: usize,
        pitch_m: f64,
    ) -> Self {
        let pockets = portals::interior_pockets(tree, tier, exterior_leaves);
        let cells = CellTree::build(tree, tier, exterior_leaves, &pockets);
        let portals = portals::generate_runtime_portals(tree, tier, &cells);
        let solid = cells
            .tree
            .leaves
            .iter()
            .filter(|cell| cell.is_solid)
            .count();
        log::info!(
            "[Compiler] Runtime cells: {} occluder-tier leaves ({} holding several interior \
             pockets); {} cells ({} interior, {} solid, {} exterior); {} runtime portals; full \
             tree {} leaves, {} portals; cell-grid pitch {pitch_m} m under the \
             {CELL_CEILING_M} m ceiling, least piece {CAP_MIN_PIECE_FRACTION}, open slice over {CAP_MIN_OPEN_SLICE_FRACTION}; grid first past \
             {GRID_FIRST_MIN_WIDTH_PITCHES} pitches of open space, open slice over \
             {GRID_FIRST_MIN_OPEN_SLICE_FRACTION}",
            tier.leaves.len(),
            cells.split_tier_leaf_count(),
            cells.tree.leaves.len(),
            cells.interior_cell_count(),
            solid,
            cells.exterior_cells.len(),
            portals.len(),
            tree.leaves.len(),
            full_tree_portal_count,
        );
        Self { cells, portals }
    }

    /// At debug on [`PARTITION_DIGEST_TARGET`], one blake3 digest of the
    /// encoded cell leaves, runtime portals and cell locator, so two compiler
    /// builds can show a change moved no cell without running a bake. Encodes
    /// nothing unless that target is enabled.
    pub(crate) fn log_digest(&self, leaves: &BspLeavesSection) -> Result<()> {
        if !log::log_enabled!(target: PARTITION_DIGEST_TARGET, log::Level::Debug) {
            return Ok(());
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&leaves.to_bytes());
        hasher.update(&pack::encode_portals(&self.portals)?.to_bytes());
        hasher.update(&pack::encode_cell_locator(&self.cells.tree)?.to_bytes());
        log::debug!(
            target: PARTITION_DIGEST_TARGET,
            "[Compiler] Partition digest: {}",
            hasher.finalize().to_hex()
        );
        Ok(())
    }
}

/// Log target of [`RuntimeCells::log_digest`]: `RUST_LOG=info,partition_digest=debug`.
pub(crate) const PARTITION_DIGEST_TARGET: &str = "partition_digest";

/// The full tree's flood from outside over its own portals: the exterior
/// leaves, their portal count for the runtime-cells log, and the void reach
/// the leak test reads; the portals feed only these.
pub(crate) struct FullFlood {
    pub(crate) exterior: HashSet<usize>,
    pub(crate) portal_count: usize,
    pub(crate) void_reach: visibility::VoidReach,
}

/// Flood the full tree from outside. It runs with the partition, apart from
/// [`RuntimeCells::build`], because face extraction lists faces by it,
/// ahead of the cells.
pub(crate) fn full_exterior_flood(tree: &BspTree) -> FullFlood {
    let full_tree_portals = portals::generate_portals(tree);
    FullFlood {
        exterior: visibility::find_exterior_leaves(tree, &full_tree_portals),
        portal_count: full_tree_portals.len(),
        void_reach: visibility::void_reach(tree, &full_tree_portals),
    }
}

pub(crate) mod collapse;
mod world_faces;

#[cfg(test)]
pub(crate) mod test_fixtures;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod door_tests;

#[cfg(test)]
mod hint_tests;

#[cfg(test)]
mod seam_tests;

#[cfg(test)]
mod cap_tests;

#[cfg(test)]
mod cell_grid_tests;

#[cfg(test)]
mod grid_first_tests;

#[cfg(test)]
mod leak_tests;

#[cfg(test)]
mod see_through_tests;

#[cfg(test)]
mod prism_tests;

#[cfg(test)]
mod small_opening_tests;

#[cfg(test)]
mod pocket_tests;

#[cfg(test)]
mod pocket_premise_tests;

#[cfg(test)]
mod face_pocket_test_fixtures;

#[cfg(test)]
mod face_pocket_tests;

#[cfg(test)]
mod collapse_tests;
