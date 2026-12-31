//! CPU-only install-transaction tests over synthetic streamed maps.
//!
//! Every probe is a valid L0 probe, so a brick is one stored node. A cluster
//! names a box of whole bricks, plus any halo bricks or moved probes a map
//! adds, and its chunk carries the full payload of everything it names, as the
//! compiler's do. Failures are injected into otherwise valid chunks.

use super::*;
use postretro_level_format::cluster_directory::{
    ClusterRangeRecord, ClusterRecord, ClusterResourceRecord,
};
use postretro_level_format::cluster_sh_payloads::DecodedClusterShBlock;
use postretro_level_format::sh_volume::OctahedralShProbe;

const SPARSE_SECTIONS: [u32; 3] = [INDIRECT_DELTA_ID, DIRECT_DELTA_ID, ANIMATED_DIRECT_DELTA_ID];
/// f16 halves each synthetic sparse entry carries.
const ENTRY_TILE_F16: u32 = 2;

pub(super) struct SyntheticMap {
    grid: [u32; 3],
    bricks: [u32; 3],
    cluster_bricks: [u32; 3],
    clusters: [u32; 3],
    /// Sparse families the map bakes, in chunk order.
    sparse_sections: &'static [u32],
    /// `(section, row)` pairs whose sparse row carries no CSR entry, as the
    /// compiler emits for a covered brick no light reaches. Every other row
    /// carries one entry.
    empty_rows: BTreeSet<(u32, u32)>,
    density_levels: Vec<u8>,
    /// By cluster: above zero, its box is one merged node.
    node_scales: Vec<u8>,
    /// Sparse rows (every family) homed on a cluster other than the one
    /// naming the brick's base probes, so evicting that cluster leaves the row
    /// resident through its base: a partial eviction.
    sparse_row_homes: BTreeMap<u32, u32>,
    /// Extra bricks a cluster names beyond its box: their node, probe words
    /// and sparse rows are shared with the brick's home cluster.
    halo_bricks: BTreeMap<u32, Vec<u32>>,
    /// Probes named by another cluster instead of their brick's home, so one
    /// stored node serves two clusters with distinct probe words.
    moved_probes: BTreeMap<u32, u32>,
    /// CSR entries each non-empty sparse row carries: the payload's bytes at
    /// equal node, patch and row counts.
    entries_per_row: u32,
    /// `(section, row)` sparse rows whose entries name these lights, one
    /// each. Every other entry names light 0.
    row_lights: BTreeMap<(u32, u32), Vec<u32>>,
}

impl SyntheticMap {
    /// `grid` is in probes and must be a multiple of four per axis;
    /// `cluster_bricks` must divide the brick grid.
    pub(super) fn new(grid: [u32; 3], cluster_bricks: [u32; 3]) -> Self {
        let bricks = grid.map(|axis| axis / 4);
        let clusters = [0, 1, 2].map(|axis| bricks[axis] / cluster_bricks[axis]);
        assert!(
            (0..3).all(
                |axis| grid[axis].is_multiple_of(4) && bricks[axis] % cluster_bricks[axis] == 0
            )
        );
        Self {
            grid,
            bricks,
            cluster_bricks,
            clusters,
            sparse_sections: &SPARSE_SECTIONS,
            empty_rows: BTreeSet::new(),
            density_levels: Vec::new(),
            node_scales: Vec::new(),
            sparse_row_homes: BTreeMap::new(),
            halo_bricks: BTreeMap::new(),
            moved_probes: BTreeMap::new(),
            entries_per_row: 1,
            row_lights: BTreeMap::new(),
        }
    }

    /// The same map with row `n` of `section_id` carrying an entry for each
    /// of `rows[n]`.
    pub(super) fn with_row_lights(mut self, section_id: u32, rows: &[&[u32]]) -> Self {
        self.row_lights.extend(
            (0u32..)
                .zip(rows)
                .map(|(row, lights)| ((section_id, row), lights.to_vec())),
        );
        self
    }

    /// The light each of `row`'s entries in `section_id` names.
    fn entry_lights(&self, section_id: u32, row: u32) -> Vec<u32> {
        match self.row_lights.get(&(section_id, row)) {
            Some(lights) => lights.clone(),
            None => vec![0; self.entry_count(section_id, row) as usize],
        }
    }

    /// The same map with `entries` CSR entries in each non-empty sparse row.
    pub(super) fn with_entries_per_row(mut self, entries: u32) -> Self {
        self.entries_per_row = entries;
        self
    }

    /// The same map with `row`'s sparse rows homed on `cluster_id`.
    pub(super) fn with_sparse_row_home(mut self, row: u32, cluster_id: u32) -> Self {
        self.sparse_row_homes.insert(row, cluster_id);
        self
    }

    /// The same map with `cluster_id` also naming brick `row`.
    pub(super) fn with_halo_brick(mut self, cluster_id: u32, row: u32) -> Self {
        self.halo_bricks.entry(cluster_id).or_default().push(row);
        self
    }

    /// The same map with `probes` named by `cluster_id` alone.
    pub(super) fn with_moved_probes(
        mut self,
        probes: impl IntoIterator<Item = u32>,
        cluster_id: u32,
    ) -> Self {
        self.moved_probes
            .extend(probes.into_iter().map(|dense| (dense, cluster_id)));
        self
    }

    /// The same map with `rows` carrying no entry in `section_id`.
    pub(super) fn with_empty_rows(mut self, section_id: u32, rows: &[u32]) -> Self {
        self.empty_rows
            .extend(rows.iter().map(|&row| (section_id, row)));
        self
    }

    pub(super) fn with_density_levels(mut self, levels: &[u8]) -> Self {
        assert_eq!(levels.len(), self.cluster_count() as usize);
        self.density_levels = levels.to_vec();
        self
    }

    /// The same map with each cluster's box one stored node of scale
    /// `scales[cluster]`, a box of `1 << scale` bricks an axis.
    pub(super) fn with_node_scales(mut self, scales: &[u8]) -> Self {
        assert_eq!(scales.len(), self.cluster_count() as usize);
        self.node_scales = scales.to_vec();
        self
    }

    pub(super) fn entry_count(&self, section_id: u32, row: u32) -> u32 {
        match self.row_lights.get(&(section_id, row)) {
            Some(lights) => lights.len() as u32,
            None => self.entries_per_row * u32::from(!self.empty_rows.contains(&(section_id, row))),
        }
    }

    /// The same map with an id-35 base but no id-41 or id-45 data, as a level
    /// with static lights and no entity-shadow selection or animated lights.
    pub(super) fn direct_base_only(mut self) -> Self {
        self.sparse_sections = &[INDIRECT_DELTA_ID];
        self
    }

    /// The same map with id-41 but no id-45 data, as a level with
    /// entity-shadow selection and no animated lights.
    pub(super) fn without_animated_direct(mut self) -> Self {
        self.sparse_sections = &[INDIRECT_DELTA_ID, DIRECT_DELTA_ID];
        self
    }

    pub(super) fn cluster_count(&self) -> u32 {
        self.clusters.iter().product()
    }

    fn cluster_origin_brick(&self, cluster_id: u32) -> [u32; 3] {
        let [cx, cy, _] = self.clusters;
        [
            cluster_id % cx * self.cluster_bricks[0],
            cluster_id / cx % cy * self.cluster_bricks[1],
            cluster_id / (cx * cy) * self.cluster_bricks[2],
        ]
    }

    fn dense(&self, [x, y, z]: [u32; 3]) -> u32 {
        x + y * self.grid[0] + z * self.grid[0] * self.grid[1]
    }

    fn brick_row(&self, [x, y, z]: [u32; 3]) -> u32 {
        x + y * self.bricks[0] + z * self.bricks[0] * self.bricks[1]
    }

    pub(super) fn row_count(&self) -> u32 {
        self.bricks.iter().product()
    }

    /// The rows of a cluster's own box, one per brick, in chunk order.
    pub(super) fn cluster_rows(&self, cluster_id: u32) -> Vec<u32> {
        let origin = self.cluster_origin_brick(cluster_id);
        let mut rows = Vec::new();
        for z in 0..self.cluster_bricks[2] {
            for y in 0..self.cluster_bricks[1] {
                for x in 0..self.cluster_bricks[0] {
                    rows.push(self.brick_row([origin[0] + x, origin[1] + y, origin[2] + z]));
                }
            }
        }
        rows
    }

    fn brick_of_row(&self, row: u32) -> [u32; 3] {
        let [bx, by, _] = self.bricks;
        [row % bx, row / bx % by, row / (bx * by)]
    }

    fn home_cluster(&self, brick: [u32; 3]) -> u32 {
        let [cx, cy, _] = self.clusters;
        let cluster = [0, 1, 2].map(|axis| brick[axis] / self.cluster_bricks[axis]);
        cluster[0] + cluster[1] * cx + cluster[2] * cx * cy
    }

    fn sparse_home(&self, row: u32) -> u32 {
        self.sparse_row_homes
            .get(&row)
            .copied()
            .unwrap_or_else(|| self.home_cluster(self.brick_of_row(row)))
    }

    /// Sparse rows a cluster names in every family, ascending.
    pub(super) fn cluster_sparse_rows(&self, cluster_id: u32) -> Vec<u32> {
        let mut rows: BTreeSet<u32> = (0..self.row_count())
            .filter(|&row| self.sparse_home(row) == cluster_id)
            .collect();
        rows.extend(self.halo_bricks.get(&cluster_id).into_iter().flatten());
        rows.into_iter().collect()
    }

    fn brick_probes(&self, brick: [u32; 3]) -> impl Iterator<Item = u32> + '_ {
        (0..64).map(move |local| {
            self.dense([
                brick[0] * 4 + local % 4,
                brick[1] * 4 + local / 4 % 4,
                brick[2] * 4 + local / 16,
            ])
        })
    }

    /// Dense probes a cluster names, ascending: its box less anything moved
    /// away, plus its halo bricks and anything moved to it.
    pub(super) fn cluster_probes(&self, cluster_id: u32) -> Vec<u32> {
        let mut probes = BTreeSet::new();
        for row in 0..self.row_count() {
            let brick = self.brick_of_row(row);
            if self.home_cluster(brick) == cluster_id {
                probes.extend(
                    self.brick_probes(brick)
                        .filter(|dense| !self.moved_probes.contains_key(dense)),
                );
            }
        }
        for &row in self.halo_bricks.get(&cluster_id).into_iter().flatten() {
            probes.extend(self.brick_probes(self.brick_of_row(row)));
        }
        probes.extend(
            self.moved_probes
                .iter()
                .filter(|&(_, &to)| to == cluster_id)
                .map(|(&dense, _)| dense),
        );
        probes.into_iter().collect()
    }

    pub(super) fn directory(&self) -> ClusterDirectorySection {
        let mut resources = vec![ClusterResourceRecord {
            section_id: INDIRECT_BASE_ID,
            domain: ClusterResourceDomain::DenseProbe,
            dimensions: self.grid,
        }];
        for &section_id in self.sparse_sections {
            resources.push(ClusterResourceRecord {
                section_id,
                domain: ClusterResourceDomain::AffinityCell,
                dimensions: self.bricks,
            });
        }
        let mut clusters = Vec::new();
        let mut ranges = Vec::new();
        for cluster_id in 0..self.cluster_count() {
            let range_start = ranges.len() as u32;
            for (start, count) in runs(self.cluster_probes(cluster_id)) {
                ranges.push(ClusterRangeRecord {
                    resource_index: 0,
                    start,
                    count,
                });
            }
            let sparse_runs = runs(self.cluster_sparse_rows(cluster_id));
            for resource_index in 1..=self.sparse_sections.len() as u32 {
                for &(start, count) in &sparse_runs {
                    ranges.push(ClusterRangeRecord {
                        resource_index,
                        start,
                        count,
                    });
                }
            }
            clusters.push(ClusterRecord {
                bounds_min: [0.0; 3],
                bounds_max: [1.0; 3],
                member_start: 0,
                member_count: 0,
                range_start,
                range_count: ranges.len() as u32 - range_start,
                primitive_count: 0,
                flags: 0,
            });
        }
        ClusterDirectorySection {
            runtime_cell_count: 0,
            primitive_limit: 0,
            cell_limit: 0,
            clusters,
            resources,
            members: Vec::new(),
            ranges,
            seam_portal_ids: Vec::new(),
            cluster_hints: Vec::new(),
            mandatory_bound: crate::render::sh_streaming::whole_map_bound_for_test(),
        }
    }

    pub(super) fn base(&self) -> postretro_level_loader::ShStreamBaseMetadata {
        postretro_level_loader::ShStreamBaseMetadata {
            grid_origin: [0.0; 3],
            cell_size: [1.0; 3],
            grid_dimensions: self.grid,
            probe_stride: 8,
            tile_dimension: 4,
            tile_border: 1,
            atlas_dimensions: [8, 8],
            layer_count: 1,
            tiles_per_layer: 1,
            atlas_tiles_per_row: 1,
            irradiance_format: 0,
            probes: (0..self.grid.iter().product::<u32>())
                .map(|dense| {
                    let xyz = [
                        dense % self.grid[0],
                        dense / self.grid[0] % self.grid[1],
                        dense / (self.grid[0] * self.grid[1]),
                    ];
                    let c = [0, 1, 2].map(|axis| xyz[axis] / 4 / self.cluster_bricks[axis]);
                    let cluster =
                        c[0] + c[1] * self.clusters[0] + c[2] * self.clusters[0] * self.clusters[1];
                    OctahedralShProbe {
                        validity: 1,
                        density_level: self
                            .density_levels
                            .get(cluster as usize)
                            .copied()
                            .unwrap_or(0),
                        node_scale: self.node_scales.get(cluster as usize).copied().unwrap_or(0),
                        mean_distance: synthetic_moments(dense)[0],
                        mean_sq_distance: synthetic_moments(dense)[1],
                    }
                })
                .collect(),
            animation_descriptors: Vec::new(),
            slot_for_map_light: Vec::new(),
        }
    }

    pub(super) fn sources(&self) -> postretro_level_loader::ShStreamSourceMetadata {
        let rows = self.row_count() as usize;
        let sparse = |section_id, animation_descriptor_indices| {
            let mut affinity_offsets = vec![0];
            for row in 0..rows as u32 {
                affinity_offsets
                    .push(affinity_offsets[row as usize] + self.entry_count(section_id, row));
            }
            postretro_level_loader::ShStreamSparseMetadata {
                section_id,
                internal_version: 1,
                affinity_dims: self.bricks,
                tile_dimension: 4,
                tile_border: 1,
                valid_probe_masks: vec![u64::MAX; rows],
                cell_levels: vec![2; rows],
                affinity_offsets,
                affinity_lights: (0..rows as u32)
                    .flat_map(|row| self.entry_lights(section_id, row))
                    .collect(),
                animation_descriptor_indices,
            }
        };
        let bakes = |section_id| self.sparse_sections.contains(&section_id);
        postretro_level_loader::ShStreamSourceMetadata {
            indirect_delta: bakes(INDIRECT_DELTA_ID).then(|| sparse(INDIRECT_DELTA_ID, vec![0])),
            direct: Some(postretro_level_loader::ShStreamDirectMetadata {
                grid_origin: [0.0; 3],
                cell_size: [1.0; 3],
                grid_dimensions: self.grid,
                tile_dimension: 4,
                tile_border: 1,
                atlas_dimensions: [8, 8],
                layer_count: 1,
                tiles_per_layer: 1,
                atlas_tiles_per_row: 1,
                irradiance_format: 0,
            }),
            direct_delta: bakes(DIRECT_DELTA_ID).then(|| sparse(DIRECT_DELTA_ID, Vec::new())),
            animated_direct_delta: bakes(ANIMATED_DIRECT_DELTA_ID)
                .then(|| sparse(ANIMATED_DIRECT_DELTA_ID, vec![0])),
        }
    }

    /// A live generation that targets every cluster.
    pub(super) fn state(&self) -> ShResidencyState {
        let mut state = ShResidencyState::from_parts(
            [5; 32],
            &self.directory(),
            &self.base(),
            &self.sources(),
            &[],
        )
        .expect("synthetic streamed map is canonical");
        state.generation = 1;
        state.generation_has_reset = true;
        state.targets = (0..self.cluster_count()).collect();
        state
    }

    /// A ready chunk: id-34/id-35 atlases covering every node its probes
    /// touch, one probe patch per named probe, and one row per named brick
    /// for each sparse family, in id-27, id-41, id-45 order.
    pub(super) fn prepared(&self, state: &ShResidencyState, cluster_id: u32) -> PreparedShCluster {
        let probes = self.cluster_probes(cluster_id);
        let mut nodes: Vec<StoredNode> = probes
            .iter()
            .map(|&dense| state.dense_node[dense as usize].expect("synthetic probes are valid"))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        nodes.sort_by_key(|node| state.node_layouts[node].global_base_slot);
        let mut closure_base = BTreeMap::new();
        let mut closure_tiles = 0u32;
        for node in nodes {
            closure_base.insert(node, closure_tiles);
            closure_tiles += state.node_layouts[&node].tile_count;
        }

        let mut bytes = Vec::new();
        let mut blocks = Vec::new();
        let mut push_block = |section_id, kind, element_count, words: &[u32]| {
            let start = bytes.len();
            for word in words {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
            blocks.push(DecodedClusterShBlock {
                section_id,
                kind,
                element_count,
                body: start..bytes.len(),
            });
        };
        let atlas_header = [0, closure_tiles, 1, 1, 1];
        push_block(
            INDIRECT_BASE_ID,
            ISOLATED_ATLAS_BLOCK,
            closure_tiles,
            &atlas_header,
        );
        push_block(
            DIRECT_BASE_ID,
            ISOLATED_ATLAS_BLOCK,
            closure_tiles,
            &atlas_header,
        );

        let mut patch_words = Vec::with_capacity(probes.len() * 4);
        for &dense in &probes {
            let node = state.dense_node[dense as usize].expect("synthetic probes are valid");
            let local = state.dense_node_local_slot[dense as usize].expect("valid probe rank");
            let rank = closure_base[&node] + local;
            let word = PROBE_INDIRECTION_VALID_BIT
                | u32::from(node.level)
                | (u32::from(node.scale) << PROBE_INDIRECTION_SCALE_SHIFT)
                | (rank << PROBE_INDIRECTION_SLOT_SHIFT);
            // Mean distance and mean-square distance share the third word,
            // the base metadata's id-34 bits as the compiler copies them.
            let [mean, mean_sq] = synthetic_moments(dense);
            patch_words.extend_from_slice(&[
                dense,
                word,
                u32::from(mean) | (u32::from(mean_sq) << 16),
                0,
            ]);
        }
        push_block(
            INDIRECT_BASE_ID,
            PROBE_PATCH_BLOCK,
            probes.len() as u32,
            &patch_words,
        );

        let rows = self.cluster_sparse_rows(cluster_id);
        let row_count = rows.len() as u32;
        for &section_id in self.sparse_sections {
            let entry_total: u32 = rows
                .iter()
                .map(|&row| self.entry_count(section_id, row))
                .sum();
            let halves = ENTRY_TILE_F16;
            let mut words = vec![row_count, entry_total, entry_total * halves, 0];
            let mut first_entry = 0;
            for &row in &rows {
                let count = self.entry_count(section_id, row);
                words.extend_from_slice(&[row, first_entry, count]);
                first_entry += count;
            }
            let lights = rows
                .iter()
                .flat_map(|&row| self.entry_lights(section_id, row));
            for (index, light) in (0u32..).zip(lights) {
                words.extend_from_slice(&[light, index * halves, halves, 0]);
            }
            // Two f16 halves per u32 word. Every payload is zero, as a
            // retained zero-payload record's is.
            words.extend(std::iter::repeat_n(0, (entry_total * halves / 2) as usize));
            push_block(section_id, SPARSE_ROWS_BLOCK, row_count, &words);
        }

        PreparedShCluster {
            verdict: Default::default(),
            generation: state.generation,
            content_tag: state.content_tag,
            chunk: DecodedClusterShPayload {
                cluster_id,
                bytes,
                blocks,
            },
        }
    }
}

/// Probe `dense`'s id-34 `(E[d], E[d²])` f16 bits: distinct per probe, both
/// non-negative, so a texel shows which probe's moments it carries.
pub(super) fn synthetic_moments(dense: u32) -> [u16; 2] {
    let low = (dense & 0x3ff) as u16;
    [0x3c00 | low, 0x4400 | low]
}

/// `(start, count)` runs of consecutive values in an ascending list.
fn runs(values: Vec<u32>) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for value in values {
        match runs.last_mut() {
            Some((start, count)) if *start + *count == value => *count += 1,
            _ => runs.push((value, 1)),
        }
    }
    runs
}

/// Rewrite the level bits of a chunk's last probe patch so that patch fails
/// validation after every earlier patch has rewritten its compose word.
pub(super) fn corrupt_last_probe_patch(prepared: &mut PreparedShCluster) {
    let block = prepared
        .chunk
        .blocks
        .iter()
        .find(|block| block.kind == PROBE_PATCH_BLOCK)
        .expect("synthetic chunk carries probe patches")
        .clone();
    let word_offset = block.body.end - 16 + 4;
    prepared.chunk.bytes[word_offset] ^= 0x1;
}

/// Every residency mirror an install may touch, compared field by field.
#[derive(Debug, PartialEq)]
pub(super) struct ResidencyMirror {
    node_slots: NodeSlots,
    storage_refs: StorageRefs,
    dense_slots: FirstFitRanges,
    compose_words: Vec<u32>,
    sampled_words: Vec<u32>,
    sparse_pools: BTreeMap<u32, SparsePool>,
    dirty_rows: BTreeSet<(u32, u32)>,
    indirect_dirty_rows: BTreeSet<u32>,
    indirect_resident_rows: RowBitSet,
    indirect_base_row_refs: RowRefCounts,
    indirect_delta_row_refs: RowRefCounts,
    direct_promotion_dirty_rows: BTreeSet<u32>,
    direct_animated_dirty_rows: BTreeSet<u32>,
    direct_promotion_resident_rows: RowBitSet,
    direct_animated_resident_rows: RowBitSet,
    direct_base_row_refs: RowRefCounts,
    direct_promotion_row_refs: RowRefCounts,
    direct_animated_row_refs: RowRefCounts,
    installed: Vec<InstalledMirror>,
    pending_promotion: BTreeSet<u32>,
    sampleable: BTreeSet<u32>,
}

#[derive(Debug, PartialEq)]
struct InstalledMirror {
    cluster_id: u32,
    patched_dense: Vec<u32>,
    referenced_nodes: Vec<u32>,
    sparse_rows: Vec<(u32, u32)>,
    required_indirect_epoch: u64,
    required_direct_epoch: u64,
}

pub(super) fn mirror(state: &ShResidencyState) -> ResidencyMirror {
    ResidencyMirror {
        node_slots: (*state.node_slots).clone(),
        storage_refs: (*state.storage_refs).clone(),
        dense_slots: (*state.dense_slots).clone(),
        compose_words: state.compose_words.clone(),
        sampled_words: state.sampled_words.clone(),
        sparse_pools: (*state.sparse_pools).clone(),
        dirty_rows: state.dirty_rows.clone(),
        indirect_dirty_rows: state.indirect_dirty_rows.clone(),
        indirect_resident_rows: state.indirect_resident_rows.clone(),
        indirect_base_row_refs: state.indirect_base_row_refs.clone(),
        indirect_delta_row_refs: state.indirect_delta_row_refs.clone(),
        direct_promotion_dirty_rows: state.direct_promotion_dirty_rows.clone(),
        direct_animated_dirty_rows: state.direct_animated_dirty_rows.clone(),
        direct_promotion_resident_rows: state.direct_promotion_resident_rows.clone(),
        direct_animated_resident_rows: state.direct_animated_resident_rows.clone(),
        direct_base_row_refs: state.direct_base_row_refs.clone(),
        direct_promotion_row_refs: state.direct_promotion_row_refs.clone(),
        direct_animated_row_refs: state.direct_animated_row_refs.clone(),
        installed: state
            .installed
            .iter()
            .map(|(&cluster_id, installed)| InstalledMirror {
                cluster_id,
                patched_dense: installed.probes.dense().collect(),
                referenced_nodes: installed.referenced_nodes.clone(),
                sparse_rows: installed.sparse_rows.clone(),
                required_indirect_epoch: installed.required_indirect_epoch,
                required_direct_epoch: installed.required_direct_epoch,
            })
            .collect(),
        pending_promotion: state.pending_promotion.clone(),
        sampleable: state.sampleable.clone(),
    }
}

/// Two clusters of two bricks each: small enough to read, large enough that a
/// second install reuses nothing by accident.
pub(super) fn two_cluster_map() -> SyntheticMap {
    SyntheticMap::new([16, 4, 4], [2, 1, 1])
}

#[test]
fn synthetic_install_publishes_dense_and_every_sparse_family() {
    let map = two_cluster_map();
    let mut state = map.state();
    let prepared = map.prepared(&state, 0);
    state.install(None, &prepared).unwrap();

    assert_eq!(state.installed.keys().copied().collect::<Vec<_>>(), [0]);
    assert_eq!(state.node_slots.len(), 2);
    assert!(state.compose_words[..4].iter().all(|word| *word != 0));
    for section_id in SPARSE_SECTIONS {
        assert_eq!(state.sparse_pools[&section_id].logical_occupancy(), (2, 4));
    }
    assert_eq!(state.indirect_resident_rows, BTreeSet::from([0, 1]));
    assert_eq!(state.direct_promotion_resident_rows, BTreeSet::from([0, 1]));
    assert_eq!(state.direct_animated_resident_rows, BTreeSet::from([0, 1]));
}

#[test]
fn incremental_resident_rows_match_a_full_rebuild_from_row_refs() {
    let map = two_cluster_map();
    let mut state = map.state();
    state.install(None, &map.prepared(&state, 0)).unwrap();
    state.install(None, &map.prepared(&state, 1)).unwrap();

    // Install must leave exactly what a full rebuild from the ref tables
    // would produce.
    assert_eq!(state.resident_rows(), state.rebuilt_resident_rows());
    assert_eq!(state.indirect_resident_rows, BTreeSet::from([0, 1, 2, 3]));
}

/// AC 8 (P80), malformed payloads: refused before placement completes, with
/// every mirror and reference as before and nothing sent to the stream.
#[test]
fn failed_install_after_partial_allocation_restores_every_residency_mirror() {
    let map = two_cluster_map();

    // Failure 1: the last probe patch is malformed. Cluster 1's dense nodes
    // are already allocated and every earlier patch has rewritten its compose
    // word when the error surfaces.
    let mut state = map.state();
    state.install(None, &map.prepared(&state, 0)).unwrap();
    let before = mirror(&state);
    let mut bad_patch = map.prepared(&state, 1);
    corrupt_last_probe_patch(&mut bad_patch);
    let sent = state.installs_sent();
    assert_eq!(
        state.install(None, &bad_patch),
        Err(malformed(
            1,
            "probe patch flags disagree with retained id-34 node metadata"
        ))
    );
    assert_eq!(mirror(&state), before);
    assert_eq!(state.installs_sent(), sent, "nothing reaches the stream");

    // Failure 2: the id-45 pool refuses cluster 1's first row. A stale live
    // row stands in for the allocator refusal. Dense nodes, compose words,
    // dirty and resident rows, row refs, and the id-27 and id-41 rows are all
    // provisionally allocated first, because id-45 is the chunk's last block.
    let mut state = map.state();
    state.install(None, &map.prepared(&state, 0)).unwrap();
    let blocked_row = map.cluster_rows(1)[0];
    state
        .sparse_pools
        .get_mut(&ANIMATED_DIRECT_DELTA_ID)
        .unwrap()
        .install(blocked_row, 1, ENTRY_TILE_F16)
        .unwrap();
    let before = mirror(&state);
    let sent = state.installs_sent();
    assert_eq!(
        state.install(None, &map.prepared(&state, 1)),
        Err(malformed(1, "sparse row cannot allocate pool range"))
    );
    assert_eq!(mirror(&state), before);
    assert_eq!(state.installs_sent(), sent, "nothing reaches the stream");
}

#[test]
fn rolled_back_install_strands_no_address_for_the_next_drain() {
    let map = two_cluster_map();
    let mut recovered = map.state();
    recovered
        .install(None, &map.prepared(&recovered, 0))
        .unwrap();
    let mut bad_patch = map.prepared(&recovered, 1);
    corrupt_last_probe_patch(&mut bad_patch);
    assert!(recovered.install(None, &bad_patch).is_err());
    recovered
        .install(None, &map.prepared(&recovered, 1))
        .unwrap();

    let mut clean = map.state();
    clean.install(None, &map.prepared(&clean, 0)).unwrap();
    clean.install(None, &map.prepared(&clean, 1)).unwrap();

    // A retry after rollback lands on exactly the addresses a never-failed
    // install would, so no slot or row range was leaked or double-owned.
    assert_eq!(mirror(&recovered), mirror(&clean));
}

#[test]
fn eviction_releases_rows_incrementally_to_what_a_full_rebuild_produces() {
    let map = two_cluster_map();
    let mut state = map.state();
    state.install(None, &map.prepared(&state, 0)).unwrap();
    let first_only = mirror(&state);
    state.install(None, &map.prepared(&state, 1)).unwrap();

    // Regression: eviction rebuilt every resident union once per evicted
    // sparse row. It now releases per touched row and must still land on the
    // rebuilt unions.
    state
        .evict(
            &mut super::requests::WordRequest::default(),
            &ProbeDepthTileReferences::default(),
            1,
        )
        .unwrap();
    assert_eq!(state.resident_rows(), state.rebuilt_resident_rows());
    let after = mirror(&state);
    assert_eq!(
        after.indirect_resident_rows,
        first_only.indirect_resident_rows
    );
    assert_eq!(
        after.direct_promotion_resident_rows,
        first_only.direct_promotion_resident_rows
    );
    assert_eq!(
        after.direct_animated_resident_rows,
        first_only.direct_animated_resident_rows
    );
    assert_eq!(
        after.indirect_base_row_refs,
        first_only.indirect_base_row_refs
    );
    assert_eq!(
        after.indirect_delta_row_refs,
        first_only.indirect_delta_row_refs
    );
    assert_eq!(after.direct_base_row_refs, first_only.direct_base_row_refs);
    assert_eq!(
        after.direct_promotion_row_refs,
        first_only.direct_promotion_row_refs
    );
    assert_eq!(
        after.direct_animated_row_refs,
        first_only.direct_animated_row_refs
    );
    // The evicted probes read as misses; the survivor keeps its words.
    for dense in map.cluster_probes(1) {
        assert_eq!(state.compose_words[dense as usize], 0);
        assert_eq!(state.sampled_words[dense as usize], 0);
    }
    assert_eq!(
        map.cluster_probes(0)
            .iter()
            .map(|&dense| state.compose_words[dense as usize])
            .collect::<Vec<_>>(),
        map.cluster_probes(0)
            .iter()
            .map(|&dense| first_only.compose_words[dense as usize])
            .collect::<Vec<_>>()
    );
    for row in map.cluster_rows(1) {
        assert!(state.indirect_dirty_rows.contains(&row));
        assert!(state.direct_animated_dirty_rows.contains(&row));
    }

    state
        .evict(
            &mut super::requests::WordRequest::default(),
            &ProbeDepthTileReferences::default(),
            0,
        )
        .unwrap();
    assert_eq!(
        state.resident_rows(),
        [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()]
    );
    assert!(state.indirect_base_row_refs.is_empty());
    assert!(state.indirect_delta_row_refs.is_empty());
    assert!(state.direct_base_row_refs.is_empty());
    assert!(state.direct_promotion_row_refs.is_empty());
    assert!(state.direct_animated_row_refs.is_empty());
    assert!(state.installed.is_empty());
}

/// The compose planner re-observes only touched rows, so every install,
/// rollback, eviction, and session clear must queue each row whose planner
/// membership went stale, once; re-observing them must leave the planner's
/// full membership view exact.
#[test]
fn touched_rows_cover_every_compose_membership_change() {
    touched_rows_cover_membership_changes_on(two_cluster_map());
    // Zero-entry and entry-carrying rows in every sparse section: membership
    // counts only the latter, and rollback must restore both.
    touched_rows_cover_membership_changes_on(
        two_cluster_map()
            .with_empty_rows(INDIRECT_DELTA_ID, &[1, 2])
            .with_empty_rows(DIRECT_DELTA_ID, &[0, 3])
            .with_empty_rows(ANIMATED_DIRECT_DELTA_ID, &[1, 3]),
    );
}

fn touched_rows_cover_membership_changes_on(map: SyntheticMap) {
    use compose_plan::{ComposePass, ComposePlannerFrame, RowMembership};

    let mut state = map.state();
    let [width, height, depth] = state.grid_dimensions();
    let rows = width.div_ceil(4) * height.div_ceil(4) * depth.div_ceil(4);
    let planner_view = |state: &ShResidencyState, row: u32| RowMembership {
        indirect: state
            .compose_planner
            .observed_membership(ComposePass::Indirect, row),
        static_direct: state
            .compose_planner
            .observed_membership(ComposePass::StaticDirect, row),
        animated_direct: state
            .compose_planner
            .observed_membership(ComposePass::AnimatedDirect, row),
    };
    let observe = |state: &mut ShResidencyState| {
        let changes: Vec<_> = state
            .compose_membership_touched
            .rows()
            .iter()
            .map(|&row| (row, state.compose_row_membership(row)))
            .collect();
        state.compose_membership_touched.clear();
        state.compose_planner.plan_frame(ComposePlannerFrame {
            records_compose: false,
            force_full_resident: false,
            gated_rows: &[],
            membership_changes: &changes,
            indirect_active: false,
            animated_direct_active: false,
            effective_static_weights: &[],
            effective_animated_weights: &[],
            light_rows: &light_rows::NO_LIGHT_ROWS,
            mover_changes: &[],
            mover_rows: &crate::render::mover_channel::NO_MOVER_ROWS,
            deferred: None,
            pending_only: false,
            controls: compose_plan::ComposeControlSnapshot {
                light_term_mask: LightTermMask::ALL,
                promotion_override: DirectShDebugOverride::default(),
                animated_override: AnimatedDirectShDebugOverride::default(),
            },
        });
        for row in 0..rows {
            assert_eq!(
                planner_view(state, row),
                state.compose_row_membership(row),
                "row {row}"
            );
        }
    };

    let mut bad_patch = map.prepared(&state, 1);
    corrupt_last_probe_patch(&mut bad_patch);
    let operations: [&dyn Fn(&mut ShResidencyState); 8] = [
        &|state| state.install(None, &map.prepared(state, 0)).unwrap(),
        &|state| assert!(state.install(None, &bad_patch).is_err()),
        // Fails inside sparse allocation. Cluster 1's id-27 and id-41 rows
        // and its first id-45 row already hold provisional row pairs when a
        // stale live row refuses its last id-45 row, so the rollback
        // releases them. Row refs and membership apply only at landing, so
        // the refused placement touched no row.
        &|state| {
            let blocked = *map.cluster_rows(1).last().unwrap();
            let pool = state
                .sparse_pools
                .get_mut(&ANIMATED_DIRECT_DELTA_ID)
                .unwrap();
            pool.install(blocked, 1, ENTRY_TILE_F16).unwrap();
            let prepared = map.prepared(state, 1);
            assert_eq!(
                state.install(None, &prepared),
                Err(malformed(1, "sparse row cannot allocate pool range"))
            );
            assert!(state.compose_membership_touched.rows().is_empty());
            let pool = state
                .sparse_pools
                .get_mut(&ANIMATED_DIRECT_DELTA_ID)
                .unwrap();
            pool.evict(blocked).unwrap();
        },
        &|state| state.install(None, &map.prepared(state, 1)).unwrap(),
        &|state| {
            state
                .evict(
                    &mut super::requests::WordRequest::default(),
                    &ProbeDepthTileReferences::default(),
                    1,
                )
                .unwrap();
        },
        &|state| {
            state
                .evict(
                    &mut super::requests::WordRequest::default(),
                    &ProbeDepthTileReferences::default(),
                    0,
                )
                .unwrap();
        },
        &|state| state.install(None, &map.prepared(state, 0)).unwrap(),
        // A new generation clears the session and installs in one drain.
        &|state| {
            state.clear_session_mirrors();
            state.targets = (0..map.cluster_count()).collect();
            state.install(None, &map.prepared(state, 1)).unwrap();
        },
    ];
    for (index, operation) in operations.into_iter().enumerate() {
        operation(&mut state);
        let queued = state.compose_membership_touched.rows();
        let touched: BTreeSet<u32> = queued.iter().copied().collect();
        assert_eq!(
            touched.len(),
            queued.len(),
            "operation {index} queued a row twice"
        );
        for row in 0..rows {
            if planner_view(&state, row) != state.compose_row_membership(row) {
                assert!(
                    touched.contains(&row),
                    "operation {index} changed row {row} without touching it"
                );
            }
        }
        observe(&mut state);
    }
}

/// An id-35 base without id-41 or id-45 is sampled directly, so the direct
/// passes never dispatch. Installs and evictions must leave them no rows to
/// track, retry, or re-close every frame.
#[test]
fn direct_base_without_direct_deltas_leaves_direct_passes_idle() {
    use compose_plan::PassMembership;

    let map = two_cluster_map().direct_base_only();
    let mut state = map.state();
    assert!(state.direct_required);
    assert!(!state.direct_compose_required);
    state.install(None, &map.prepared(&state, 0)).unwrap();
    state.install(None, &map.prepared(&state, 1)).unwrap();
    state
        .evict(
            &mut super::requests::WordRequest::default(),
            &ProbeDepthTileReferences::default(),
            1,
        )
        .unwrap();

    // The id-35 refs still follow the installed base.
    assert_eq!(state.direct_promotion_resident_rows, BTreeSet::from([0, 1]));
    assert!(state.direct_promotion_dirty_rows.is_empty());
    assert!(state.direct_animated_dirty_rows.is_empty());
    for row in 0..4 {
        let membership = state.compose_row_membership(row);
        assert_eq!(membership.indirect.resident, row < 2, "row {row}");
        assert_eq!(membership.static_direct, PassMembership::default());
        assert_eq!(membership.animated_direct, PassMembership::default());
    }
}
