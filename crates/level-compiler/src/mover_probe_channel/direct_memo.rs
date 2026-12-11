// The direct half's per-light memo: its key, over the light's reach and the
// affinity cells it reaches by world-lattice identity, and its payload of one
// light's entries.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use postretro_level_format::mover_probe_channel::MOVER_IRRADIANCE_TILE_F16_COUNT;
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
};

use super::direct::{ChannelLight, DirectEntry, DirectScene, LightMover, ProbeCells};
use crate::affinity_grid::AFFINITY_FACTOR;
use crate::cache::{CacheKey, StageCache};
use crate::direct_sh_bake::DIRECT_SH_STAGE_VERSION;
use crate::lightmap_bake::{DEFAULT_AREA_SAMPLE_COUNT, fold_soft_visibility_constants};
use crate::mover_light_gate::gate_key_hasher;

/// The memo's cache stage. Bump the version when the q bake, its own-tile
/// assembly or the payload changes; the gate epoch, tracer epoch, soft-
/// visibility constants and id 35's stage version fold on their own.
const STAGE_ID: &str = "mover_probe_direct";
/// 3: posed shadow segments meet the posed sides through the static
/// tracer's own segment test ([`super::posed_solid::PosedSolid`]).
/// 4: a terminus that encloses the probe stores q = 255, the light's
/// mover-absent term.
/// 5: enclosure takes the gather's lift as an inset: a probe on a face or
/// less than the lift inside it keeps the per-ray rule.
/// 6: q at every pose along the path, mid poses included; the payload
/// names each entry's pose count.
/// 7: a mid pose that encloses the probe keeps q = 255, never read: the
/// section marks it across.
/// 8: a mid pose that encloses the probe stores its traced q, like any
/// other pose; only a terminus keeps 255.
/// 9: keyed on the light's reach and its cells by world-lattice identity,
/// never the whole world; the payload names cells by that identity; posed
/// solids fold order-free; lights seed on their content.
/// 10: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
const STAGE_VERSION: u32 = 10;

/// What every light's key shares: the gate and tracer epochs, the soft-
/// visibility constants and sample count, id 35's stage version, the tile
/// shape and the probe spacing (a probe's position is its lattice coordinate
/// times the spacing). No whole-world input: each light's key folds its own
/// reach and cells.
pub(crate) struct MemoPrefix(blake3::Hasher);

impl MemoPrefix {
    pub(crate) fn new(scene: &DirectScene<'_>) -> Self {
        let mut hasher = gate_key_hasher();
        hasher.update(&crate::ray_traversal::TRACER_EPOCH.to_le_bytes());
        fold_soft_visibility_constants(&mut hasher);
        hasher.update(&DEFAULT_AREA_SAMPLE_COUNT.to_le_bytes());
        hasher.update(&DIRECT_SH_STAGE_VERSION.to_le_bytes());
        hasher.update(&DEFAULT_IRRADIANCE_TILE_DIMENSION.to_le_bytes());
        hasher.update(&DEFAULT_IRRADIANCE_TILE_BORDER.to_le_bytes());
        for size in scene.layout.cell_size {
            hasher.update(&size.to_bits().to_le_bytes());
        }
        Self(hasher)
    }
}

/// The affinity grid's place on the world lattice: linear cell `0`'s
/// world-cell coordinate and the grid's cell counts. A cell's world
/// coordinate survives a grid that grows or shifts; its linear index does
/// not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellFrame {
    first: [i32; 3],
    dims: [u32; 3],
}

impl CellFrame {
    /// The frame of `scene`'s affinity grid.
    pub(crate) fn of(scene: &DirectScene<'_>) -> Self {
        Self::new(scene.layout.lattice_min, scene.cells.affinity_dims)
    }

    /// The affinity grid of `affinity_dims` cells over the probe grid whose
    /// linear probe 0 sits at lattice coordinate `lattice_min`.
    pub(crate) fn new(lattice_min: [i32; 3], affinity_dims: [u32; 3]) -> Self {
        let factor = AFFINITY_FACTOR as i32;
        Self {
            first: lattice_min.map(|c| c.div_euclid(factor)),
            dims: affinity_dims,
        }
    }

    /// World-cell coordinate of linear cell `cell`.
    pub(crate) fn world(&self, cell: u32) -> [i32; 3] {
        let [ax, ay, _] = self.dims;
        let local = [cell % ax, cell / ax % ay, cell / (ax * ay)];
        std::array::from_fn(|axis| self.first[axis] + local[axis] as i32)
    }

    /// Linear index of world cell `world`, or `None` past this grid.
    pub(crate) fn linear(&self, world: [i32; 3]) -> Option<u32> {
        let mut linear = 0u64;
        let mut stride = 1u64;
        for ((&world, &first), &dim) in world.iter().zip(&self.first).zip(&self.dims) {
            let local = i64::from(world) - i64::from(first);
            if !(0..i64::from(dim)).contains(&local) {
                return None;
            }
            linear += local as u64 * stride;
            stride *= u64::from(dim);
        }
        u32::try_from(linear).ok()
    }
}

/// The per-light memo over one stage cache.
pub(crate) struct DirectMemo<'c> {
    cache: &'c StageCache,
    prefix: MemoPrefix,
    frame: CellFrame,
}

impl<'c> DirectMemo<'c> {
    pub(crate) fn new(cache: &'c StageCache, prefix: MemoPrefix, frame: CellFrame) -> Self {
        Self {
            cache,
            prefix,
            frame,
        }
    }

    /// The prefix, then the light as its section bakes it (namespace, seed
    /// axis, early-out, reach policy, the whole light); its `reach`, every
    /// triangle its q and own-tile segments can meet as occluders by stable
    /// identity ([`crate::probe_reach::ProbeReachScene::light_reach`] over
    /// its cells' probes); the affinity cells it reaches (the reach cull's
    /// answer, so BSP, portals and policy need no fold of their own), each
    /// by world-lattice identity with its valid probes; and each mover it
    /// may meet: its id, its pose count and, per pose, whether the light's
    /// reach touches the pose and its posed solid where it does. A mover the
    /// light cannot meet is absent, so moving one mover re-bakes only the
    /// lights reaching some old or new pose of it. The light index is not
    /// folded: the payload never names it.
    pub(crate) fn key(
        &self,
        light: &ChannelLight<'_>,
        reach: &[u8; 32],
        cells: &[u32],
        probe_cells: &ProbeCells,
        movers: &[LightMover],
    ) -> CacheKey {
        let mut hasher = self.prefix.0.clone();
        hasher.update(&[light.namespace as u8]);
        hasher.update(&light.seed_axis.to_le_bytes());
        hasher.update(&[light.early_out.key_byte()]);
        hasher.update(format!("{:?}", light.policy).as_bytes());
        for light in [&light.baked, light.authored] {
            let encoded =
                postcard::to_allocvec(light).expect("postcard serialize MapLight for q memo key");
            hasher.update(&(encoded.len() as u32).to_le_bytes());
            hasher.update(&encoded);
        }
        hasher.update(reach);
        hasher.update(&(cells.len() as u64).to_le_bytes());
        for &cell in cells {
            for coordinate in self.frame.world(cell) {
                hasher.update(&coordinate.to_le_bytes());
            }
            let mask = probe_cells
                .valid_masks
                .get(cell as usize)
                .copied()
                .unwrap_or(0);
            hasher.update(&mask.to_le_bytes());
        }
        hasher.update(&(movers.len() as u32).to_le_bytes());
        for mover in movers {
            hasher.update(&mover.mover_id.to_le_bytes());
            hasher.update(&(mover.poses.len() as u32).to_le_bytes());
            for pose in &mover.poses {
                let Some(occluder) = pose else {
                    hasher.update(&[0]);
                    continue;
                };
                hasher.update(&[1]);
                occluder.solid().fold_key(&mut hasher);
            }
        }
        CacheKey::new(STAGE_ID, STAGE_VERSION, hasher.finalize().as_bytes())
    }

    /// The entries stored under `key`, or `None` on a miss. A payload that
    /// names a cell past the grid, a mover outside `movers`, entries out of
    /// order, a probe count unlike the cell's or a pose count unlike the
    /// mover's is corrupt: a miss that re-bakes. Runs outside any governor
    /// permit.
    pub(crate) fn get(
        &self,
        key: &CacheKey,
        cells: &ProbeCells,
        movers: &[LightMover],
    ) -> Option<Vec<DirectEntry>> {
        let bytes = self.cache.get(key)?;
        let entries = decode(&bytes, cells, movers, &self.frame);
        if entries.is_none() {
            log::warn!("[cache] corrupt {STAGE_ID} entry, re-baking");
        }
        entries
    }

    /// Store `entries`, empty included, so an unchanged light hits next
    /// build. Runs outside any governor permit.
    pub(crate) fn put(&self, key: &CacheKey, entries: &[DirectEntry]) {
        self.cache.put(key, &encode(entries, &self.frame));
    }

    /// One line per build: `hit` when every probed light hit, else `miss`
    /// with the share that re-bakes.
    pub(crate) fn log_outcome(&self, probed: usize, hits: usize) {
        if probed == 0 {
            return;
        }
        if hits == probed {
            log::info!("[cache] {STAGE_ID} hit ({probed} light(s))");
        } else {
            log::info!(
                "[cache] {STAGE_ID} miss ({} of {probed} light(s) re-bake)",
                probed - hits
            );
        }
    }
}

/// `u32` entry count, then per entry its cell's world-lattice coordinate
/// (three `i32`), `u32` mover id, `u32` probe count n, `u32` pose count N,
/// `nN` visibility bytes and `108n` little-endian halves.
pub(crate) fn encode(entries: &[DirectEntry], frame: &CellFrame) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for entry in entries {
        let probes = entry.visibility.len() / entry.pose_count;
        for coordinate in frame.world(entry.cell) {
            out.extend_from_slice(&coordinate.to_le_bytes());
        }
        out.extend_from_slice(&entry.mover_id.to_le_bytes());
        out.extend_from_slice(&(probes as u32).to_le_bytes());
        out.extend_from_slice(&(entry.pose_count as u32).to_le_bytes());
        out.extend_from_slice(&entry.visibility);
        for half in &entry.tiles {
            out.extend_from_slice(&half.to_le_bytes());
        }
    }
    out
}

/// The entries of a well-formed payload: each cell inside the grid `frame`
/// places on the lattice, with its valid-probe count, each mover one of
/// `movers` with its pose count, strictly ascending by (cell, mover), and no
/// trailing bytes.
pub(crate) fn decode(
    bytes: &[u8],
    cells: &ProbeCells,
    movers: &[LightMover],
    frame: &CellFrame,
) -> Option<Vec<DirectEntry>> {
    let mut reader = Reader(bytes);
    let count = reader.u32()? as usize;
    let mut entries: Vec<DirectEntry> = Vec::with_capacity(count.min(bytes.len() / 12));
    for _ in 0..count {
        let world = [reader.u32()?, reader.u32()?, reader.u32()?].map(|c| c as i32);
        let cell = frame.linear(world)?;
        let mover_id = reader.u32()?;
        let probes = reader.u32()? as usize;
        let pose_count = reader.u32()? as usize;
        let mask = *cells.valid_masks.get(cell as usize)?;
        let ordered = entries
            .last()
            .is_none_or(|last| (last.cell, last.mover_id) < (cell, mover_id));
        if !ordered
            || probes != mask.count_ones() as usize
            || !movers
                .iter()
                .any(|mover| mover.mover_id == mover_id && mover.poses.len() == pose_count)
        {
            return None;
        }
        let visibility = reader.take(probes.checked_mul(pose_count)?)?.to_vec();
        let tiles = reader
            .take(probes * MOVER_IRRADIANCE_TILE_F16_COUNT * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&half| u16::from_le_bytes(half))
            .collect();
        entries.push(DirectEntry {
            cell,
            mover_id,
            pose_count,
            visibility,
            tiles,
        });
    }
    reader.0.is_empty().then_some(entries)
}

struct Reader<'b>(&'b [u8]);

impl<'b> Reader<'b> {
    fn take(&mut self, len: usize) -> Option<&'b [u8]> {
        if self.0.len() < len {
            return None;
        }
        let (head, rest) = self.0.split_at(len);
        self.0 = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}
