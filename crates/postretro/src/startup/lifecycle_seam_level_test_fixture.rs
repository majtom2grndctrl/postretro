//! A small PRL that streams SH clusters, lightmap blocks and water probes, with
//! the windows the compiler would store for its seams: seven cells in a row
//! along +x, the last of them far from every seam and dense in both families,
//! so a window at the near end is truly smaller than the whole map.
//!
//! The bounds follow the compiler's rule, a worst cell's mandatory set, over
//! the very sections written here. Its own code lives in the compiler's binary,
//! out of reach; [`super::both_families`] checks them against what the runtime
//! needs and allocates.
//! See: context/lib/testing_guide.md · context/lib/build_pipeline.md §PRL section IDs

use std::path::PathBuf;
use std::sync::OnceLock;

use postretro_level_format::cell_locator::{
    CellLocatorChild, CellLocatorNodeRecord, CellLocatorSection,
};
use postretro_level_format::cell_residency_set::{
    CellResidencySetSection, DEFAULT_LEAD, ResidencyEntry,
};
use postretro_level_format::cells::{CellRecord, CellsSection};
use postretro_level_format::cluster_directory::{
    CLUSTER_DIRECTORY_CONTAINER_VERSION, ClusterDirectorySection,
};
use postretro_level_format::cluster_sh_payloads::CLUSTER_SH_PAYLOADS_CONTAINER_VERSION;
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentPlane};
use postretro_level_format::lightmap::{
    DIRECTION_TEXEL_BYTES, IRRADIANCE_FORMAT_RGBA16F, IRRADIANCE_TEXEL_BYTES,
    LIGHTMAP_POOL_LAYER_EDGE, LightmapBlock, LightmapMode, LightmapSection,
};
use postretro_level_format::lightmap_pool::{PackScratch, PerPool, PoolDemand};
use postretro_level_format::lightmap_pool_bound::LightmapPoolBoundSection;
use postretro_level_format::portals::{PortalRecord, PortalsSection};
use postretro_level_format::seam_windows::{SeamWindowRecord, SeamWindowsSection};
use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord, SeamsSection};
use postretro_level_format::{SectionBlob, SectionId, write_prl};

use crate::lightmap_streaming::prl_test_fixture::sections as plain_sections;
use crate::session::probe_residency::test_fixture as probes;
use crate::streaming::cell_demand::LEAD_UNITS_PER_METRE;

#[path = "lifecycle_seam_level_sh_test_fixture.rs"]
mod sh;

pub(super) use sh::{BRICK_PROBES, brick_of, composed_texel};
use sh::{animated_light, base_sh, clusters, sh_bound};

pub(super) const CELLS: u32 = 7;
/// Each cell's length in SH bricks. The fourth is why two seams' windows
/// differ, and the last is the dense one.
const CELL_BRICKS: [u32; CELLS as usize] = [1, 1, 1, 4, 1, 1, 16];
const BRICKS: u32 = 25;
const BRICK_METRES: f32 = 4.0;

/// Two big blocks never share a pool layer; two quarters fit beside one.
const BIG: (u16, u16) = (2048, 1028);
const QUARTER: (u16, u16) = (1024, 1020);

/// How much lightmap a level holds. The lighter one shrinks in little more
/// room than the heavier one's window takes beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Weight {
    Lighter,
    Heavier,
}

impl Weight {
    /// How many big blocks the fourth cell has, and the last. Every other cell
    /// has one quarter block.
    fn big_blocks(self) -> [u32; 2] {
        match self {
            Self::Lighter => [2, 3],
            Self::Heavier => [3, 4],
        }
    }

    fn blocks(self) -> [(u32, (u16, u16)); CELLS as usize] {
        let [fourth, last] = self.big_blocks();
        let one = (1, QUARTER);
        [one, one, one, (fourth, BIG), one, one, (last, BIG)]
    }

    /// The lightmap blocks of `cell`, whose ids follow cell order.
    pub(super) fn blocks_of(self, cell: u32) -> std::ops::Range<u32> {
        let before = |cell: u32| -> u32 {
            let blocks = self.blocks().into_iter().take(cell as usize);
            blocks.map(|(count, _)| count).sum()
        };
        before(cell)..before(cell + 1)
    }
}

/// Lead of a cell's neighbours, and of those two away: at the default lead the
/// first are mandatory and the second its prefetch band.
const NEAR_LEAD: u32 = 4 * LEAD_UNITS_PER_METRE;
const BAND_LEAD: u32 = 24 * LEAD_UNITS_PER_METRE;
const MAX_LEAD: u32 = 32 * LEAD_UNITS_PER_METRE;

/// Water probes in the pool of a level that has one in each of five cells: a
/// cell's own and its neighbours'.
pub(super) const PROBE_BOUND: u32 = 3;

/// The level on disk, removed on drop.
pub(super) struct SeamLevel {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl SeamLevel {
    /// The level with one seam in each named cell. A seam's region is its own
    /// cell, and its window that and one portal hop.
    pub(super) fn write(weight: Weight, seams: &[(&str, u32)]) -> Self {
        static PARTS: [OnceLock<Parts>; 2] = [OnceLock::new(), OnceLock::new()];
        let parts = PARTS[weight as usize].get_or_init(|| Parts::build(weight));
        let kept = parts.sections.iter();
        let mut sections: Vec<SectionBlob> = kept
            .map(|(id, version, data)| blob(*id, *version, data.clone()))
            .collect();
        let section = SeamsSection {
            seams: (1..)
                .zip(seams)
                .map(|(source_entity, &(name, cell))| seam(source_entity, name, cell))
                .collect(),
        };
        sections.push(blob(SectionId::Seams as u32, 1, section.to_bytes()));
        let windows = SeamWindowsSection {
            records: (0..)
                .zip(seams)
                .map(|(seam_index, &(_, cell))| parts.window(seam_index, cell))
                .collect(),
        };
        windows
            .validate_against_level(&section, CELLS as usize, &parts.directory.mandatory_bound)
            .unwrap();
        sections.push(blob(
            SectionId::SeamWindows as u32,
            1,
            windows.to_bytes().unwrap(),
        ));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seam-level.prl");
        write_prl(&mut std::fs::File::create(&path).unwrap(), &sections).unwrap();
        Self { _dir: dir, path }
    }

    pub(super) fn path(&self) -> &std::path::Path {
        &self.path
    }
}

/// The cells `cell` cannot do without.
pub(super) fn mandatory(cell: u32) -> impl Iterator<Item = u32> {
    cells_within(cell, DEFAULT_LEAD)
}

/// The bricks those cells sample: their own, and one past either end.
pub(super) fn bricks_needed(cell: u32) -> std::ops::Range<u32> {
    let edges = cell_edges();
    let (first, last) = (mandatory(cell).min(), mandatory(cell).max());
    let first = edges[first.expect("its own cell") as usize];
    let last = edges[last.expect("its own cell") as usize + 1];
    first.saturating_sub(1)..(last + 1).min(BRICKS)
}

fn cells_within(camera: u32, lead: u32) -> impl Iterator<Item = u32> {
    (0..CELLS).filter(move |&cell| lead_of(camera, cell).is_some_and(|needs| needs <= lead))
}

fn lead_of(camera: u32, cell: u32) -> Option<u32> {
    match camera.abs_diff(cell) {
        0 => Some(0),
        1 => Some(NEAR_LEAD),
        2 => Some(BAND_LEAD),
        _ => None,
    }
}

/// Everything but the seams, the same in every level written.
struct Parts {
    /// Id, version and bytes of each.
    sections: Vec<(u32, u16, Vec<u8>)>,
    weight: Weight,
    directory: ClusterDirectorySection,
    blocks: PoolDemand,
}

impl Parts {
    fn build(weight: Weight) -> Self {
        let lightmap = lightmap(weight);
        let blocks = PoolDemand::of_indices(&lightmap.index(), None);
        let base = base_sh();
        let delta = animated_light();
        let (directory, payloads, payload) = clusters(&base, &delta);
        let level = Self {
            sections: Vec::new(),
            weight,
            directory,
            blocks,
        };
        let worst = (0..CELLS).map(|cell| level.lightmap_layers(cell)).max();
        let written = [
            (SectionId::Cells, 1, cells().to_bytes()),
            (SectionId::CellLocator, 1, locator().to_bytes()),
            (SectionId::Portals, 1, portals().to_bytes()),
            (SectionId::OctahedralShVolume, 1, base.to_bytes()),
            (SectionId::DeltaShVolumes, 1, delta.to_bytes()),
            (
                SectionId::ClusterDirectory,
                CLUSTER_DIRECTORY_CONTAINER_VERSION,
                level.directory.try_to_bytes().unwrap(),
            ),
            (
                SectionId::ClusterShPayloads,
                CLUSTER_SH_PAYLOADS_CONTAINER_VERSION,
                payloads.try_to_bytes(&payload).unwrap(),
            ),
            (
                SectionId::CellResidencySet,
                1,
                residency_set().to_bytes(BlockCodec::Zstd),
            ),
            (SectionId::Lightmap, 1, lightmap.to_bytes()),
            (
                SectionId::LightmapPoolBound,
                1,
                LightmapPoolBoundSection {
                    worst_lightmap_layers: worst.expect("the level has cells"),
                    worst_mask_layers: 0,
                }
                .to_bytes(),
            ),
            (
                SectionId::EnvironmentVolumes,
                1,
                probes::environment(probes::PROBES).to_bytes(),
            ),
            (
                SectionId::ReflectionProbes,
                1,
                probes::section_of(probes::PROBES, PROBE_BOUND).to_bytes(),
            ),
        ];
        let written = written.map(|(id, version, data)| (id as u32, version, data));
        // Of the plainer level's, those nothing here says.
        let mut sections: Vec<_> = plain_sections()
            .into_iter()
            .map(|blob| (blob.section_id, blob.version, blob.data))
            .filter(|&(plain, ..)| written.iter().all(|&(id, ..)| id != plain))
            .collect();
        sections.extend(written);
        Self { sections, ..level }
    }

    /// Pool layers holding every block `cell` cannot do without.
    fn lightmap_layers(&self, cell: u32) -> u32 {
        let blocks: Vec<u32> = mandatory(cell)
            .flat_map(|cell| self.weight.blocks_of(cell))
            .collect();
        let mut scratch = PackScratch::default();
        self.blocks
            .layers_of(&blocks, LIGHTMAP_POOL_LAYER_EDGE, &mut scratch)
            .expect("every block fits a layer")
            .lightmap
    }

    fn window(&self, seam_index: u32, cell: u32) -> SeamWindowRecord {
        let window: Vec<u32> = (0..CELLS)
            .filter(|other| other.abs_diff(cell) <= 1)
            .collect();
        let layers = window.iter().map(|&cell| self.lightmap_layers(cell)).max();
        SeamWindowRecord {
            seam_index,
            seam_cells: vec![cell],
            region_cells: vec![cell],
            // A seam in one cell needs no more than that cell's own set.
            sh_bound: sh_bound(&self.directory, &window),
            window_cells: window,
            lightmap_layers: PerPool {
                lightmap: layers.expect("a window has cells"),
                mask: 0,
            },
        }
    }
}

/// Where each cell starts, in bricks, and the end of the last.
fn cell_edges() -> Vec<u32> {
    let mut edges = vec![0];
    for bricks in CELL_BRICKS {
        edges.push(edges.last().unwrap() + bricks);
    }
    assert_eq!(edges.last(), Some(&BRICKS));
    edges
}

/// How far along the row the middle of `cell` is.
pub(super) fn middle_of(cell: u32) -> f32 {
    (edge(cell) + edge(cell + 1)) / 2.0
}

fn edge(cell: u32) -> f32 {
    cell_edges()[cell as usize] as f32 * BRICK_METRES
}

/// Each cell references the portals on its faces.
fn cells() -> CellsSection {
    let mut portal_refs = Vec::new();
    let cells = (0..CELLS)
        .map(|cell| {
            let start = portal_refs.len() as u32;
            portal_refs.extend(cell.checked_sub(1));
            portal_refs.extend((cell + 1 < CELLS).then_some(cell));
            CellRecord {
                bounds_min: [edge(cell), 0.0, 0.0],
                bounds_max: [edge(cell + 1), BRICK_METRES, BRICK_METRES],
                flags: 0,
                face_start: 0,
                face_count: 0,
                portal_ref_start: start,
                portal_ref_count: portal_refs.len() as u32 - start,
            }
        })
        .collect();
    CellsSection { cells, portal_refs }
}

/// Portal p is the whole face between cells p and p + 1.
fn portals() -> PortalsSection {
    let mut vertices = Vec::new();
    let portals = (0..CELLS - 1)
        .map(|portal| {
            let x = edge(portal + 1);
            let vertex_start = vertices.len() as u32;
            let far = BRICK_METRES;
            vertices.extend([[x, 0.0, 0.0], [x, far, 0.0], [x, far, far], [x, 0.0, far]]);
            PortalRecord {
                vertex_start,
                vertex_count: 4,
                front_leaf: portal,
                back_leaf: portal + 1,
            }
        })
        .collect();
    PortalsSection { portals, vertices }
}

/// Node n splits cell n from the cells past it.
fn locator() -> CellLocatorSection {
    let last = CELLS - 1;
    let nodes = (0..last)
        .map(|node| CellLocatorNodeRecord {
            plane_normal: [1.0, 0.0, 0.0],
            plane_distance: edge(node + 1),
            front: if node + 1 == last {
                CellLocatorChild::Cell(last)
            } else {
                CellLocatorChild::Node(node + 1)
            },
            back: CellLocatorChild::Cell(node),
        })
        .collect();
    CellLocatorSection {
        root: CellLocatorChild::Node(0),
        nodes,
    }
}

fn residency_set() -> CellResidencySetSection {
    let mut offsets = vec![0];
    let mut entries = Vec::new();
    for camera in 0..CELLS {
        let mut range: Vec<ResidencyEntry> = (0..CELLS)
            .filter_map(|cell_id| {
                let lead = lead_of(camera, cell_id)?;
                Some(ResidencyEntry { lead, cell_id })
            })
            .collect();
        range.sort();
        entries.extend(range);
        offsets.push(entries.len() as u32);
    }
    CellResidencySetSection {
        max_lead: MAX_LEAD,
        offsets,
        entries,
    }
}

/// Each block's bytes are its own.
fn lightmap(weight: Weight) -> LightmapSection {
    let cells = (0..CELLS).zip(weight.blocks());
    let blocks = cells.flat_map(|(cell, (_, extent))| {
        weight.blocks_of(cell).map(move |block| {
            let (width, height) = extent;
            let texels = usize::from(width) * usize::from(height);
            let irradiance = vec![block as u8 + 1; texels * IRRADIANCE_TEXEL_BYTES];
            let direction = vec![200 - block as u8; texels / 4 * DIRECTION_TEXEL_BYTES];
            let codec = BlockCodec::Zstd;
            LightmapBlock::coded(cell, width, height, codec, &irradiance, &direction)
        })
    });
    LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        mode: LightmapMode::Shadowed,
        blocks: blocks.collect(),
    }
}

/// A seamless seam filling the middle of `cell`.
fn seam(source_entity: u32, name: &str, cell: u32) -> SeamRecord {
    let middle = (edge(cell) + edge(cell + 1)) / 2.0;
    let (min, max) = ([middle - 0.5, 0.0, 0.0], [middle + 0.5, 2.0, 1.0]);
    let planes = (0..3).flat_map(|axis| {
        let normal = |sign: f32| std::array::from_fn(|at| if at == axis { sign } else { 0.0 });
        [
            EnvironmentPlane {
                normal: normal(1.0),
                distance: max[axis],
            },
            EnvironmentPlane {
                normal: normal(-1.0),
                distance: -min[axis],
            },
        ]
    });
    SeamRecord {
        source_entity,
        name: name.to_owned(),
        target: "beyond".to_owned(),
        activation: SeamActivation::Touch,
        mode: SeamMode::Seamless,
        enabled_on_spawn: true,
        brushes: vec![EnvironmentBrush {
            aabb_min: min,
            aabb_max: max,
            planes: planes.collect(),
        }],
        landmark_origin: [middle, 1.0, 0.5],
        landmark_yaw: 0.0,
        reactions: Default::default(),
    }
}

fn blob(section_id: u32, version: u16, data: Vec<u8>) -> SectionBlob {
    SectionBlob {
        section_id,
        version,
        data,
    }
}
