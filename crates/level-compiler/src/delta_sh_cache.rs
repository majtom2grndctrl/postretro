//! Sparse delta-SH sub-block bakes: the indirect bake caches per CSR entry,
//! the direct probe-point bakes per light ([`crate::probe_light_memo`]), and
//! a cold build bakes every entry uncached.
//! Governing contracts: `context/lib/build_pipeline.md` §Build Cache.

use rayon::prelude::*;

use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::map_data::MapLight;
use crate::reporter::UnitKind;

/// Cache hit/miss counts of a probe-point bake, one per CSR entry: an
/// `(affinity cell, light)` pair, whatever grain the stage caches at.
///
/// A cache-disabled bake deliberately reports every entry as a miss: it has
/// neither read nor written the stage cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProbeEntryTally {
    pub(crate) hits: usize,
    pub(crate) misses: usize,
}

/// One build's per-entry cache outcomes of the probe-point stages: progress
/// accounting reads them, and the build logs their total once.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbePointCacheCounts {
    /// Id 27, cached and counted per (affinity cell, light).
    pub(crate) indirect_delta: ProbeEntryTally,
    /// Id 35, cached per light; counted per CSR entry.
    pub(crate) direct_volume: ProbeEntryTally,
    /// Id 41, cached per light; counted per CSR entry.
    pub(crate) direct_delta: ProbeEntryTally,
    /// Id 45, cached per light; counted per CSR entry.
    pub(crate) animated_direct_delta: ProbeEntryTally,
    /// Id 47, cached per light; counted per CSR entry.
    pub(crate) scatter: ProbeEntryTally,
    /// Id 48, cached per light; counted per CSR entry.
    pub(crate) animated_scatter: ProbeEntryTally,
}

impl ProbePointCacheCounts {
    /// Every stage's entries summed.
    pub(crate) fn total(&self) -> ProbeEntryTally {
        [
            self.indirect_delta,
            self.direct_volume,
            self.direct_delta,
            self.animated_direct_delta,
            self.scatter,
            self.animated_scatter,
        ]
        .into_iter()
        .fold(ProbeEntryTally::default(), |sum, tally| ProbeEntryTally {
            hits: sum.hits + tally.hits,
            misses: sum.misses + tally.misses,
        })
    }

    /// One `[cache]` line for the build's probe-point entries; each stage
    /// logs its own line as it finishes.
    pub(crate) fn log(&self) {
        let total = self.total();
        if total.hits + total.misses > 0 {
            log::info!(
                "[cache] probe-point stages: {} entries hit, {} re-baked",
                total.hits,
                total.misses
            );
        }
    }
}

/// Raw dense sub-block payloads in the input CSR-entry order, plus their cache
/// accounting. The caller owns section reassembly and every downstream delta
/// pass (drop, coarsening, compaction, and payload cap).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DeltaShCachedSubblocks {
    pub(crate) subblocks: Vec<u16>,
    pub(crate) tally: ProbeEntryTally,
}

/// Cache-key inputs for the indirect delta bake's per-entry cache. The
/// direct bakes key per light instead ([`crate::probe_light_memo`]).
pub(crate) struct DeltaShCacheInputs<'a> {
    pub(crate) stage_id: &'a str,
    pub(crate) stage_version: u32,
    /// World-lattice identity of linear affinity cell 0: an entry keys its
    /// cell by world position, never by its index in this grid.
    pub(crate) first_cell: [i32; 3],
    pub(crate) affinity_dims: [u32; 3],
    pub(crate) affinity_lights: &'a [u32],
    pub(crate) csr_entry_cells: &'a [u32],
    pub(crate) valid_probe_masks: &'a [u64],
    pub(crate) probe_spacing: f32,
    /// Each keyed light's reach with the bounce albedo it reads
    /// ([`crate::probe_reach::ProbeReachScene::bounce_reach`]), by keyed
    /// light index. Only a cached bake reads it.
    pub(crate) light_reaches: &'a [[u8; 32]],
    pub(crate) expected_subblock_f16_len: usize,
    /// `ray_traversal::TRACER_EPOCH`: the indirect delta traces probe
    /// visibility.
    pub(crate) tracer_epoch: u32,
}

/// The inputs of one `(affinity cell, light)` key. Every input the sub-block
/// reads is folded: the cell's world-lattice identity and the spacing (its
/// probes' positions, and so their seeds), its valid probes, the unit light
/// (its soft-visibility axis is the light's digest) and the light's reach
/// geometry with its bounce albedo. No whole-world input is: an edit
/// outside the light's reach, a renumbering or a grid that grows elsewhere
/// keeps the entry.
pub(crate) struct DeltaShEntryKeyInputs<'a> {
    pub(crate) stage_id: &'a str,
    pub(crate) stage_version: u32,
    pub(crate) cell: [i32; 3],
    pub(crate) probe_spacing: f32,
    pub(crate) valid_probe_mask: u64,
    pub(crate) light: &'a MapLight,
    pub(crate) reach: &'a [u8; 32],
    /// Folded last. Production keys pass `TRACER_EPOCH`; test keys may pass 0.
    pub(crate) tracer_epoch: u32,
}

/// Build one `(affinity cell, light)` key.
///
/// This is `pub(crate)` so the cached bake and its version-contract tests use
/// one explicit fold order. The stage id/version live in [`CacheKey`] itself;
/// stage ids must stay distinct from `probe_light_memo`'s, whose payloads
/// hold the same dense f16 sub-blocks.
pub(crate) fn delta_sh_entry_cache_key(inputs: &DeltaShEntryKeyInputs<'_>) -> CacheKey {
    let encoded_light = encoded_key_light(inputs.light);
    let light_len = u64::try_from(encoded_light.len()).expect("MapLight encoding length fits u64");

    let mut hasher = blake3::Hasher::new();
    hasher.update(inputs.reach);
    for coordinate in inputs.cell {
        hasher.update(&coordinate.to_le_bytes());
    }
    hasher.update(&inputs.probe_spacing.to_le_bytes());
    hasher.update(&inputs.valid_probe_mask.to_le_bytes());
    hasher.update(&light_len.to_le_bytes());
    hasher.update(&encoded_light);
    hasher.update(&inputs.tracer_epoch.to_le_bytes());

    CacheKey::new(
        inputs.stage_id,
        inputs.stage_version,
        hasher.finalize().as_bytes(),
    )
}

/// A keyed light's bytes exactly as [`delta_sh_entry_cache_key`] folds them.
/// Anything derived from these bytes moves only with the key.
pub(crate) fn encoded_key_light(light: &MapLight) -> Vec<u8> {
    postcard::to_allocvec(light).expect("postcard serialize delta MapLight")
}

/// Bake or load every CSR entry while preserving the input's exact entry order.
///
/// `key_lights` and `inputs.light_reaches` are indexed by `affinity_lights`;
/// the indirect bake passes unit-radiance copies. With no cache, this checks
/// the same key-table indices, then bakes through
/// [`bake_delta_subblocks_uncached`]. The closure receives
/// `(light_index, cell)` and returns one dense f16 block.
pub(crate) fn bake_or_load_delta_subblocks<F>(
    inputs: &DeltaShCacheInputs<'_>,
    key_lights: &[MapLight],
    cache: Option<&StageCache>,
    control: &BakeControl,
    bake_subblock: F,
) -> DeltaShCachedSubblocks
where
    F: Fn(u32, u32) -> Vec<u16> + Sync,
{
    assert_eq!(
        inputs.affinity_lights.len(),
        inputs.csr_entry_cells.len(),
        "delta cache CSR lights and cells must stay entry-parallel"
    );

    let Some(stage_cache) = cache else {
        // The cached path's index contract, so a cold bake fails where a warm
        // one would.
        return bake_delta_subblocks_uncached(
            inputs.affinity_lights,
            inputs.csr_entry_cells,
            inputs.expected_subblock_f16_len,
            control,
            |light_index, cell| {
                key_lights
                    .get(light_index as usize)
                    .expect("delta cache light index must be in the keyed light table");
                inputs
                    .valid_probe_masks
                    .get(cell as usize)
                    .expect("delta cache cell must have a probe-validity mask");
                bake_subblock(light_index, cell)
            },
        );
    };

    let entries: Vec<(Vec<u16>, bool)> = inputs
        .affinity_lights
        .par_iter()
        .zip(inputs.csr_entry_cells.par_iter())
        .map(|(&light_index, &cell)| {
            let light = key_lights
                .get(light_index as usize)
                .expect("delta cache light index must be in the keyed light table");
            let valid_probe_mask = *inputs
                .valid_probe_masks
                .get(cell as usize)
                .expect("delta cache cell must have a probe-validity mask");
            let reach = inputs
                .light_reaches
                .get(light_index as usize)
                .expect("delta cache light index must have a reach");
            let key = delta_sh_entry_cache_key(&DeltaShEntryKeyInputs {
                stage_id: inputs.stage_id,
                stage_version: inputs.stage_version,
                cell: world_cell(inputs.first_cell, inputs.affinity_dims, cell),
                probe_spacing: inputs.probe_spacing,
                valid_probe_mask,
                light,
                reach,
                tracer_epoch: inputs.tracer_epoch,
            });

            let loaded = stage_cache
                .get(&key)
                .and_then(|bytes| decode_subblock(&bytes, inputs.expected_subblock_f16_len));
            // One line per (cell, light) entry: debug, or large maps flood the log.
            let (subblock, hit) = match loaded {
                Some(subblock) => {
                    log::debug!("[cache] {} hit", inputs.stage_id);
                    // Whole-cache hits checkpoint without a bake permit.
                    control.governor().checkpoint();
                    (subblock, true)
                }
                None => {
                    log::debug!("[cache] {} miss", inputs.stage_id);
                    // Permit guards ray work, not cache I/O.
                    let subblock = {
                        let _permit = control.governor().enter();
                        bake_subblock(light_index, cell)
                    };
                    assert_eq!(
                        subblock.len(),
                        inputs.expected_subblock_f16_len,
                        "delta sub-block bake must produce the stage's fixed dense payload length"
                    );
                    stage_cache.put(&key, &encode_subblock(&subblock));
                    (subblock, false)
                }
            };
            control.advance(
                if hit {
                    UnitKind::Cached
                } else {
                    UnitKind::Fresh
                },
                1,
            );
            (subblock, hit)
        })
        .collect();

    let tally = ProbeEntryTally {
        hits: entries.iter().filter(|(_, hit)| *hit).count(),
        misses: entries.iter().filter(|(_, hit)| !*hit).count(),
    };
    // One line per build; each entry's own line is debug.
    if tally.misses == 0 && tally.hits > 0 {
        log::info!("[cache] {} hit ({} entries)", inputs.stage_id, tally.hits);
    } else if tally.misses > 0 {
        log::info!(
            "[cache] {} miss ({} of {} entries re-bake)",
            inputs.stage_id,
            tally.misses,
            tally.hits + tally.misses
        );
    }
    let subblocks = entries
        .into_iter()
        .flat_map(|(subblock, _)| subblock)
        .collect();

    DeltaShCachedSubblocks { subblocks, tally }
}

/// Bake every CSR entry with no cache, preserving the input's exact entry
/// order. Each entry takes one bake permit and advances progress once. The
/// tally reports every entry as a miss, as [`ProbeEntryTally`] defines for a
/// cache-disabled bake. The closure receives `(light_index, cell)` and returns
/// one dense f16 block of `expected_subblock_f16_len` halves.
pub(crate) fn bake_delta_subblocks_uncached<F>(
    affinity_lights: &[u32],
    csr_entry_cells: &[u32],
    expected_subblock_f16_len: usize,
    control: &BakeControl,
    bake_subblock: F,
) -> DeltaShCachedSubblocks
where
    F: Fn(u32, u32) -> Vec<u16> + Sync,
{
    assert_eq!(
        affinity_lights.len(),
        csr_entry_cells.len(),
        "delta CSR lights and cells must stay entry-parallel"
    );

    let subblocks = affinity_lights
        .par_iter()
        .zip(csr_entry_cells.par_iter())
        .map(|(&light_index, &cell)| {
            let subblock = {
                let _permit = control.governor().enter();
                bake_subblock(light_index, cell)
            };
            assert_eq!(
                subblock.len(),
                expected_subblock_f16_len,
                "delta sub-block bake must produce the stage's fixed dense payload length"
            );
            control.advance_fresh(1);
            subblock
        })
        .flatten()
        .collect();

    DeltaShCachedSubblocks {
        subblocks,
        tally: ProbeEntryTally {
            hits: 0,
            misses: affinity_lights.len(),
        },
    }
}

/// World-lattice identity of linear affinity cell `cell` (x fastest over
/// `affinity_dims`) in a grid whose cell 0 is `first_cell`.
fn world_cell(first_cell: [i32; 3], affinity_dims: [u32; 3], cell: u32) -> [i32; 3] {
    let [ax, ay, _] = affinity_dims;
    let local = [cell % ax, cell / ax % ay, cell / (ax * ay)];
    std::array::from_fn(|axis| first_cell[axis] + local[axis] as i32)
}

fn encode_subblock(subblock: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(std::mem::size_of_val(subblock));
    for value in subblock {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn decode_subblock(bytes: &[u8], expected_f16_len: usize) -> Option<Vec<u16>> {
    if bytes.len() != expected_f16_len * std::mem::size_of::<u16>() {
        return None;
    }
    Some(
        bytes
            .as_chunks::<{ std::mem::size_of::<u16>() }>()
            .0
            .iter()
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use glam::DVec3;

    use super::*;
    use crate::governor::Governor;
    use crate::map_data::{FalloffModel, LightType, ShadowType};
    use crate::ray_traversal::TRACER_EPOCH;
    use crate::reporter::StageProgress;

    const TEST_STAGE_ID: &str = "delta_sh_cache_test";
    const TEST_STAGE_VERSION: u32 = 1;

    fn fresh_temp_dir(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "postretro_delta_sh_cache_{label}_{stamp}_{}",
            std::process::id()
        ))
    }

    fn light(origin_x: f64) -> MapLight {
        MapLight {
            origin: DVec3::new(origin_x, 0.0, 0.0),
            light_type: LightType::Point,
            carrier: String::new(),
            intensity: 1.0,
            color: [1.0; 3],
            falloff_model: FalloffModel::Linear,
            falloff_range: 8.0,
            light_size: 0.0,
            angular_diameter: 0.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            animation: None,
            bake_only: false,
            is_dynamic: false,
            casts_entity_shadows: false,
            is_animated: false,
            tags: Vec::new(),
            shadow_type: ShadowType::StaticLightMap,
            area: None,
        }
    }

    fn inputs<'a>(
        lights: &'a [u32],
        cells: &'a [u32],
        reaches: &'a [[u8; 32]],
    ) -> DeltaShCacheInputs<'a> {
        DeltaShCacheInputs {
            stage_id: TEST_STAGE_ID,
            stage_version: TEST_STAGE_VERSION,
            first_cell: [0; 3],
            affinity_dims: [2, 1, 1],
            affinity_lights: lights,
            csr_entry_cells: cells,
            valid_probe_masks: &[u64::MAX, u64::MAX],
            probe_spacing: 1.0,
            light_reaches: reaches,
            expected_subblock_f16_len: 2,
            tracer_epoch: TRACER_EPOCH,
        }
    }

    fn control() -> BakeControl {
        let progress = StageProgress::indeterminate();
        BakeControl::new(Arc::new(Governor::new(2, false)), &progress)
    }

    fn key_inputs<'a>(stage_version: u32, light: &'a MapLight) -> DeltaShEntryKeyInputs<'a> {
        DeltaShEntryKeyInputs {
            stage_id: TEST_STAGE_ID,
            stage_version,
            cell: [0; 3],
            probe_spacing: 1.0,
            valid_probe_mask: u64::MAX,
            light,
            reach: &[9; 32],
            tracer_epoch: TRACER_EPOCH,
        }
    }

    #[test]
    fn cache_key_changes_when_stage_version_changes() {
        let light = light(0.0);
        let key_a = delta_sh_entry_cache_key(&key_inputs(1, &light));
        let key_b = delta_sh_entry_cache_key(&key_inputs(2, &light));

        assert_ne!(key_a.as_filename(), key_b.as_filename());
    }

    #[test]
    fn indirect_delta_sh_key_changes_with_tracer_epoch() {
        let light = light(0.0);
        let key = |tracer_epoch| {
            delta_sh_entry_cache_key(&DeltaShEntryKeyInputs {
                tracer_epoch,
                ..key_inputs(TEST_STAGE_VERSION, &light)
            })
            .as_filename()
        };

        assert_ne!(key(TRACER_EPOCH), key(TRACER_EPOCH + 1));
    }

    #[test]
    fn cache_is_per_entry_and_none_bakes_without_cache_io() {
        let dir = fresh_temp_dir("per_entry");
        let cache = StageCache::new(&dir).expect("create cache");
        let mut light_table = vec![light(0.0), light(4.0)];
        let lights = [0, 1];
        let cells = [0, 1];
        let reaches = [[9u8; 32]; 2];
        let calls = AtomicUsize::new(0);

        let first = bake_or_load_delta_subblocks(
            &inputs(&lights, &cells, &reaches),
            &light_table,
            Some(&cache),
            &control(),
            |light_index, cell| {
                calls.fetch_add(1, Ordering::Relaxed);
                vec![light_index as u16, cell as u16]
            },
        );
        assert_eq!(first.tally, ProbeEntryTally { hits: 0, misses: 2 });

        let second = bake_or_load_delta_subblocks(
            &inputs(&lights, &cells, &reaches),
            &light_table,
            Some(&cache),
            &control(),
            |light_index, cell| {
                calls.fetch_add(1, Ordering::Relaxed);
                vec![light_index as u16, cell as u16]
            },
        );
        assert_eq!(second.tally, ProbeEntryTally { hits: 2, misses: 0 });
        assert_eq!(first.subblocks, second.subblocks);
        assert_eq!(calls.load(Ordering::Relaxed), 2);

        light_table[0].falloff_range = 12.0;
        let edited = bake_or_load_delta_subblocks(
            &inputs(&lights, &cells, &reaches),
            &light_table,
            Some(&cache),
            &control(),
            |light_index, cell| {
                calls.fetch_add(1, Ordering::Relaxed);
                vec![light_index as u16, cell as u16]
            },
        );
        assert_eq!(edited.tally, ProbeEntryTally { hits: 1, misses: 1 });
        assert_eq!(calls.load(Ordering::Relaxed), 3);

        let uncached = bake_or_load_delta_subblocks(
            &inputs(&lights, &cells, &reaches),
            &light_table,
            None,
            &control(),
            |light_index, cell| {
                calls.fetch_add(1, Ordering::Relaxed);
                vec![light_index as u16, cell as u16]
            },
        );
        assert_eq!(uncached.tally, ProbeEntryTally { hits: 0, misses: 2 });
        assert_eq!(calls.load(Ordering::Relaxed), 5);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_payload_rebakes_the_entry() {
        let dir = fresh_temp_dir("corrupt");
        let cache = StageCache::new(&dir).expect("create cache");
        let light_table = vec![light(0.0)];
        let lights = [0];
        let cells = [0];
        let reaches = [[9u8; 32]];
        let calls = AtomicUsize::new(0);
        let cache_inputs = inputs(&lights, &cells, &reaches);

        let first = bake_or_load_delta_subblocks(
            &cache_inputs,
            &light_table,
            Some(&cache),
            &control(),
            |_, _| {
                calls.fetch_add(1, Ordering::Relaxed);
                vec![42, 42]
            },
        );
        assert_eq!(first.tally, ProbeEntryTally { hits: 0, misses: 1 });

        let key = delta_sh_entry_cache_key(&key_inputs(TEST_STAGE_VERSION, &light_table[0]));
        cache.put(&key, &encode_subblock(&[7]));

        let rebuilt = bake_or_load_delta_subblocks(
            &cache_inputs,
            &light_table,
            Some(&cache),
            &control(),
            |_, _| {
                calls.fetch_add(1, Ordering::Relaxed);
                vec![42, 42]
            },
        );
        assert_eq!(rebuilt.tally, ProbeEntryTally { hits: 0, misses: 1 });
        assert_eq!(calls.load(Ordering::Relaxed), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn uncached_bake_keeps_entry_order_and_reports_every_entry_as_a_miss() {
        let progress = StageProgress::indeterminate();
        let control = BakeControl::new(Arc::new(Governor::new(2, false)), &progress);
        let lights: Vec<u32> = (0..64).map(|entry| entry % 3).collect();
        let cells: Vec<u32> = (0..64).collect();

        let baked =
            bake_delta_subblocks_uncached(&lights, &cells, 2, &control, |light_index, cell| {
                vec![light_index as u16, cell as u16]
            });

        let expected: Vec<u16> = lights
            .iter()
            .zip(&cells)
            .flat_map(|(&light, &cell)| [light as u16, cell as u16])
            .collect();
        assert_eq!(baked.subblocks, expected);
        assert_eq!(
            baked.tally,
            ProbeEntryTally {
                hits: 0,
                misses: 64
            }
        );
        assert_eq!(progress.completed(), 64);
    }
}
