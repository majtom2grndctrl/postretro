// Per-camera-cell walk memo: one camera cell's sampled visible set, keyed on exactly the
// cells its walks read, named by content so an edit elsewhere renumbers nothing it holds.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// A camera cell's sampled set is the union of the runtime walk from each accepted eye
// point over six cube faces. A walk reads, for every cell it reaches: the cell's flags
// (solid, drawable), its portal refs in order, and each such portal's polygon and two
// cells; and, for each portal's far cell, that cell's flags and its own portals'
// polygons and bounds (a portal plane's orientation reads both cells' portal centroids
// and bounds). The walk queue breaks distance ties by cell index, so the reached cells'
// relative index order is read too. So the dependency set is the camera cell, every cell
// any of its walks reached, and every portal neighbour of those, and the key folds each
// such cell's record (`CellIdentities::records`) in index order. The eye points come from
// the camera cell's bounds and the locator, recomputed every build and folded as points.
//
// The set is known only after walking, so the entry is filed under the camera cell's
// identity: a warm build reads the nearest baseline's dependency list, re-derives the
// key from the current records of those cells, and serves the entry stored under it.
// If every recorded cell keeps its record and order, every walk reads what it read
// before and reaches the same cells. The payload names visible cells by position in
// the dependency list, remapped to this build's indices on load.

use std::collections::HashMap;

use glam::Vec3;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::portals::PortalsSection;

use super::pvs_sampling::{CUBE_FACE_FOV_DEGREES, FAR, LATTICE_FRACTIONS, NEAR};
use crate::cache::{CacheKey, EntryIdentity, StageCache};

/// Stage id of one camera cell's walk entry.
pub(crate) const CELL_RESIDENCY_WALK_STAGE_ID: &str = "cell_residency_walk";
/// Bump when sampling, the walk's inputs, the record or the entry layout
/// change.
///
/// 2: the cube-face projection's transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub(crate) const CELL_RESIDENCY_WALK_STAGE_VERSION: u32 = 2;

/// Entry layout marker.
const ENTRY_MAGIC: u32 = 0x5752_4331; // "1CRW"

/// A label naming no cell: a portal end past the cell list.
const NO_CELL: u128 = u128::MAX;

/// Every cell's content label and walk record, for one build's Cells and
/// Portals sections.
pub(crate) struct CellIdentities {
    /// Per cell: blake3 over its bounds and flags, then its occurrence among
    /// earlier cells with the same bounds and flags. Never the cell's index,
    /// so a cell an edit leaves unchanged keeps its label when cells
    /// renumber.
    labels: Vec<u128>,
    by_label: HashMap<u128, u32>,
    /// Per cell: everything a walk reads about it (`walk_memo` header).
    records: Vec<[u8; 32]>,
}

impl CellIdentities {
    /// `None` when two cells' labels collide outright, so no entry could
    /// name a cell unambiguously; the bake then walks every camera cell.
    pub(crate) fn new(cells: &CellsSection, portals: &PortalsSection) -> Option<Self> {
        let mut seen: HashMap<[u8; 32], u32> = HashMap::new();
        let labels: Vec<u128> = cells
            .cells
            .iter()
            .map(|cell| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(b"postretro cell label v1\0");
                for v in cell.bounds_min.iter().chain(&cell.bounds_max) {
                    hasher.update(&v.to_bits().to_le_bytes());
                }
                hasher.update(&cell.flags.to_le_bytes());
                let base = *hasher.finalize().as_bytes();
                let occurrence = seen.entry(base).or_insert(0);
                let mut hasher = blake3::Hasher::new();
                hasher.update(&base);
                hasher.update(&occurrence.to_le_bytes());
                *occurrence += 1;
                u128::from_le_bytes(hasher.finalize().as_bytes()[..16].try_into().unwrap())
            })
            .collect();
        let mut by_label = HashMap::with_capacity(labels.len());
        for (index, &label) in labels.iter().enumerate() {
            if label == NO_CELL || by_label.insert(label, index as u32).is_some() {
                return None;
            }
        }
        let label_of = |cell: u32| labels.get(cell as usize).copied().unwrap_or(NO_CELL);
        let records = cells
            .cells
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(b"postretro cell walk record v1\0");
                hasher.update(&labels[index].to_le_bytes());
                for v in cell.bounds_min.iter().chain(&cell.bounds_max) {
                    hasher.update(&v.to_bits().to_le_bytes());
                }
                hasher.update(&cell.flags.to_le_bytes());
                let start = cell.portal_ref_start as usize;
                let refs = start
                    .checked_add(cell.portal_ref_count as usize)
                    .and_then(|end| cells.portal_refs.get(start..end));
                match refs {
                    None => {
                        hasher.update(&[0]);
                        hasher.update(&cell.portal_ref_count.to_le_bytes());
                    }
                    Some(refs) => {
                        hasher.update(&[1]);
                        hasher.update(&(refs.len() as u32).to_le_bytes());
                        for &portal in refs {
                            fold_portal(&mut hasher, portals, portal, label_of);
                        }
                    }
                }
                *hasher.finalize().as_bytes()
            })
            .collect();
        Some(Self {
            labels,
            by_label,
            records,
        })
    }

    pub(crate) fn label(&self, cell: u32) -> u128 {
        self.labels[cell as usize]
    }
}

/// One portal as a walk through either of its cells reads it: its polygon
/// in stored order and both cells' labels.
fn fold_portal(
    hasher: &mut blake3::Hasher,
    portals: &PortalsSection,
    portal: u32,
    label_of: impl Fn(u32) -> u128,
) {
    let Some(record) = portals.portals.get(portal as usize) else {
        hasher.update(&[0]);
        return;
    };
    hasher.update(&[1]);
    let start = record.vertex_start as usize;
    let polygon = start
        .checked_add(record.vertex_count as usize)
        .and_then(|end| portals.vertices.get(start..end));
    match polygon {
        None => {
            hasher.update(&[0]);
            hasher.update(&record.vertex_count.to_le_bytes());
        }
        Some(polygon) => {
            hasher.update(&[1]);
            hasher.update(&(polygon.len() as u32).to_le_bytes());
            for v in polygon.iter().flatten() {
                hasher.update(&v.to_bits().to_le_bytes());
            }
        }
    }
    hasher.update(&label_of(record.front_leaf).to_le_bytes());
    hasher.update(&label_of(record.back_leaf).to_le_bytes());
}

/// The cells a camera cell's walks read: the camera cell, every reached
/// cell and every portal neighbour of a reached cell (solid or not),
/// ascending, each once.
pub(crate) fn walk_dependencies(
    cells: &CellsSection,
    portals: &PortalsSection,
    camera: u32,
    reached: &[u32],
) -> Vec<u32> {
    let mut deps = Vec::with_capacity(reached.len() * 4 + 1);
    deps.push(camera);
    for &cell in reached {
        deps.push(cell);
        let Some(record) = cells.cells.get(cell as usize) else {
            continue;
        };
        let start = record.portal_ref_start as usize;
        let refs = start
            .checked_add(record.portal_ref_count as usize)
            .and_then(|end| cells.portal_refs.get(start..end))
            .unwrap_or_default();
        for &portal in refs {
            if let Some(portal) = portals.portals.get(portal as usize) {
                deps.extend([portal.front_leaf, portal.back_leaf]);
            }
        }
    }
    deps.retain(|&cell| (cell as usize) < cells.cells.len());
    deps.sort_unstable();
    deps.dedup();
    deps
}

/// The walk entry key for key input `input`.
pub(crate) fn walk_cache_key(input: &[u8; 32]) -> CacheKey {
    CacheKey::new(
        CELL_RESIDENCY_WALK_STAGE_ID,
        CELL_RESIDENCY_WALK_STAGE_VERSION,
        input,
    )
}

/// One camera cell's sampled walk, as an entry stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WalkEntry {
    /// The dependency set's labels, in the index order it was walked in.
    pub(crate) deps: Vec<u128>,
    /// The sampled visible set, as ascending positions in `deps`.
    pub(crate) visible: Vec<u32>,
    pub(crate) step_limit_walks: u32,
    pub(crate) frustum_all_walks: u32,
}

impl WalkEntry {
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20 + self.deps.len() * 16 + self.visible.len() * 4);
        out.extend_from_slice(&ENTRY_MAGIC.to_le_bytes());
        out.extend_from_slice(&(self.deps.len() as u32).to_le_bytes());
        for label in &self.deps {
            out.extend_from_slice(&label.to_le_bytes());
        }
        out.extend_from_slice(&(self.visible.len() as u32).to_le_bytes());
        for position in &self.visible {
            out.extend_from_slice(&position.to_le_bytes());
        }
        out.extend_from_slice(&self.step_limit_walks.to_le_bytes());
        out.extend_from_slice(&self.frustum_all_walks.to_le_bytes());
        out
    }

    /// `None` unless the bytes are exactly one well-formed entry: visible
    /// positions strictly ascending and inside the dependency list.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut at = 0usize;
        let mut take = |len: usize| -> Option<&[u8]> {
            let slice = bytes.get(at..at.checked_add(len)?)?;
            at += len;
            Some(slice)
        };
        let word = |slice: &[u8]| u32::from_le_bytes(slice.try_into().unwrap());
        if word(take(4)?) != ENTRY_MAGIC {
            return None;
        }
        let dep_count = word(take(4)?) as usize;
        let deps = take(dep_count.checked_mul(16)?)?
            .as_chunks::<16>()
            .0
            .iter()
            .map(|chunk| u128::from_le_bytes(*chunk))
            .collect::<Vec<_>>();
        let visible_count = word(take(4)?) as usize;
        let visible = take(visible_count.checked_mul(4)?)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| u32::from_le_bytes(*chunk))
            .collect::<Vec<_>>();
        let step_limit_walks = word(take(4)?);
        let frustum_all_walks = word(take(4)?);
        let well_formed = at == bytes.len()
            && visible.windows(2).all(|pair| pair[0] < pair[1])
            && visible
                .last()
                .is_none_or(|&last| (last as usize) < deps.len());
        well_formed.then_some(Self {
            deps,
            visible,
            step_limit_walks,
            frustum_all_walks,
        })
    }
}

/// A walk entry served for a camera cell, remapped to this build.
pub(crate) struct ServedWalk {
    /// Ascending cell indices.
    pub(crate) visible: Vec<u32>,
    /// The cells the walks read.
    pub(crate) dependency_cells: usize,
    /// The served entry's key input ([`walk_cache_key`]).
    pub(crate) key_input: [u8; 32],
    pub(crate) step_limit_walks: u32,
    pub(crate) frustum_all_walks: u32,
}

/// The walk memo over one build's cells, filing entries in `cache`.
pub(crate) struct WalkMemo<'a> {
    cache: &'a StageCache,
    identities: CellIdentities,
}

impl<'a> WalkMemo<'a> {
    pub(crate) fn new(cache: &'a StageCache, identities: CellIdentities) -> Self {
        Self { cache, identities }
    }

    /// The identity a camera cell's entries are filed under: its label,
    /// scoped to the map, under the walk's epoch.
    fn identity(&self, camera: u32) -> EntryIdentity {
        let mut stable = self.cache.map_identity().to_vec();
        stable.push(0);
        stable.extend_from_slice(&self.identities.label(camera).to_le_bytes());
        EntryIdentity::new(
            CELL_RESIDENCY_WALK_STAGE_ID,
            CELL_RESIDENCY_WALK_STAGE_VERSION,
            postretro_visibility::PORTAL_WALK_EPOCH,
            &stable,
        )
    }

    /// The key input of `camera`'s walk from `eyes` over dependency set
    /// `deps` (ascending cell indices): the camera's label, every eye point,
    /// each dependency's record in index order, the sampling constants and
    /// the walk's epoch.
    fn key_input(&self, camera: u32, eyes: &[([usize; 3], Vec3)], deps: &[u32]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro cell residency walk v1\0");
        hasher.update(&self.identities.label(camera).to_le_bytes());
        hasher.update(&(eyes.len() as u32).to_le_bytes());
        for (lattice, point) in eyes {
            for &axis in lattice {
                hasher.update(&[axis as u8]);
            }
            for c in point.to_array() {
                hasher.update(&c.to_bits().to_le_bytes());
            }
        }
        hasher.update(&(deps.len() as u32).to_le_bytes());
        for &cell in deps {
            hasher.update(&self.identities.records[cell as usize]);
        }
        for fraction in LATTICE_FRACTIONS {
            hasher.update(&fraction.to_bits().to_le_bytes());
        }
        for constant in [CUBE_FACE_FOV_DEGREES, NEAR, FAR] {
            hasher.update(&constant.to_bits().to_le_bytes());
        }
        hasher.update(&postretro_visibility::PORTAL_WALK_EPOCH.to_le_bytes());
        *hasher.finalize().as_bytes()
    }

    /// `camera`'s walk from `eyes`, when its nearest baseline's dependency
    /// cells all keep their records and relative order and the entry stored
    /// under the key they give now exists.
    pub(crate) fn lookup(&self, camera: u32, eyes: &[([usize; 3], Vec3)]) -> Option<ServedWalk> {
        let identity = self.identity(camera);
        let baseline = self
            .cache
            .find_baseline(&identity, |bytes| WalkEntry::from_bytes(&bytes))?;
        let deps = baseline
            .value
            .deps
            .iter()
            .map(|label| self.identities.by_label.get(label).copied())
            .collect::<Option<Vec<u32>>>()?;
        if !deps.windows(2).all(|pair| pair[0] < pair[1]) || deps.binary_search(&camera).is_err() {
            return None;
        }
        let key_input = self.key_input(camera, eyes, &deps);
        let key = walk_cache_key(&key_input);
        let entry = if self.cache.names_entry(&key, &baseline.digest) {
            self.cache.mark_used_identified(&key, &identity);
            baseline.value
        } else {
            let entry = WalkEntry::from_bytes(&self.cache.get_identified(&key, &identity)?)?;
            // A key folds its dependency records, labels included, so an
            // entry under it lists the same cells.
            if entry.deps != baseline.value.deps {
                return None;
            }
            entry
        };
        Some(ServedWalk {
            visible: entry
                .visible
                .iter()
                .map(|&position| deps[position as usize])
                .collect(),
            dependency_cells: deps.len(),
            key_input,
            step_limit_walks: entry.step_limit_walks,
            frustum_all_walks: entry.frustum_all_walks,
        })
    }

    /// File `camera`'s fresh walk: `deps` its dependency set (ascending),
    /// `visible` its sampled set (ascending, inside `deps`). The entry's key
    /// input, or `None` when `visible` leaves `deps` and nothing is filed.
    pub(crate) fn store(
        &self,
        camera: u32,
        eyes: &[([usize; 3], Vec3)],
        deps: &[u32],
        visible: &[u32],
        step_limit_walks: u32,
        frustum_all_walks: u32,
    ) -> Option<[u8; 32]> {
        let positions = visible
            .iter()
            .map(|cell| deps.binary_search(cell).map(|position| position as u32))
            .collect::<Result<Vec<u32>, _>>();
        let Ok(visible) = positions else {
            debug_assert!(false, "a sampled cell outside its walk's dependency set");
            return None;
        };
        let entry = WalkEntry {
            deps: deps
                .iter()
                .map(|&cell| self.identities.label(cell))
                .collect(),
            visible,
            step_limit_walks,
            frustum_all_walks,
        };
        let key_input = self.key_input(camera, eyes, deps);
        self.cache.put_identified(
            &walk_cache_key(&key_input),
            &self.identity(camera),
            &entry.to_bytes(),
        );
        Some(key_input)
    }
}
