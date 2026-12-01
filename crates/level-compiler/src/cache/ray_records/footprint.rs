// Ray-record footprint: the per-map ceiling, the price checked against it, and the Build Summary lines.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality, Eviction)
//
// The ceiling is `--cache-max-size` less every other map's spared set, less
// this map's own entries from its last build, so the budget never holds
// records it cannot keep. The price is the ray counts × 4 B, before
// compression; compression only adds headroom. A map priced past it that
// misses its id-34 volume bakes SH as one whole entry, exact, writes no
// records and warns; a volume hit traces nothing, so it says nothing.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};

use super::super::records::{self, SparedSet};
use super::super::{HASH_BYTES, StageCache, human_bytes};
use super::chunk::ChunkRef;
use super::eviction::EvictedLog;

/// One ray record before compression: a hit-triangle identity.
pub const RAY_RECORD_BYTES: u64 = 4;

/// The rays a map's records would hold: every later-bounce patch ray and
/// every probe gather ray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RayRecordPrice {
    pub patch_rays: u64,
    pub probe_rays: u64,
}

impl RayRecordPrice {
    /// Bytes before compression.
    pub fn bytes(&self) -> u64 {
        self.patch_rays
            .saturating_add(self.probe_rays)
            .saturating_mul(RAY_RECORD_BYTES)
    }
}

/// What a map's ray records may occupy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RayRecordCeiling {
    /// `--cache-max-size`.
    pub budget: u64,
    /// Every other map's spared set and this map's last build, each entry
    /// once.
    pub spared: u64,
    /// `budget` less `spared`; zero when the records could not be read, so
    /// a budget that cannot be priced never holds records.
    pub ceiling: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RayRecordVerdict {
    /// The records fit: SH traces locally against them.
    Fits,
    /// The records would pass the ceiling: SH bakes as one whole entry and
    /// writes none.
    PastCeiling,
}

/// One footprint check, as the SH base gate made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RayRecordFootprint {
    pub price: RayRecordPrice,
    pub ceiling: RayRecordCeiling,
    pub verdict: RayRecordVerdict,
}

/// SH rays a build traced because a sweep evicted its baseline's chunks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RayEvictionCost {
    /// Chunks the baseline referenced that read back [`super::ChunkRead::Evicted`].
    pub evicted_chunks: u64,
    /// Chunks the baseline referenced.
    pub referenced_chunks: u64,
    /// Rays those evicted chunks held, traced because of the eviction.
    pub evicted_rays: u64,
    /// Rays of the edit's own re-trace set, counted apart.
    pub retrace_rays: u64,
}

impl RayEvictionCost {
    /// Every chunk the baseline referenced was evicted: SH traced whole
    /// because of it.
    pub fn whole(&self) -> bool {
        self.evicted_chunks > 0 && self.evicted_chunks == self.referenced_chunks
    }
}

/// One build's ray-record account, behind [`StageCache`].
#[derive(Default)]
pub(in super::super) struct BuildState {
    evicted: OnceLock<EvictedLog>,
    account: Mutex<Account>,
}

#[derive(Default)]
struct Account {
    /// Chunks the manifests this build wrote, read or marked reference,
    /// each once, with their stored size.
    referenced: BTreeMap<[u8; HASH_BYTES], u64>,
    wrote_manifest: bool,
    footprint: Option<RayRecordFootprint>,
    /// The SH stage baked whole because of the ceiling: warned, and the
    /// Build Summary says so.
    baked_whole: bool,
    eviction: Option<RayEvictionCost>,
}

impl BuildState {
    /// Read the map's eviction log, once, after this build's own sweep.
    pub(in super::super) fn load_eviction_log(&self, map_dir: &Path) {
        let _ = self.evicted.set(EvictedLog::open(map_dir));
    }

    pub(super) fn was_evicted(&self, digest: &[u8; HASH_BYTES]) -> bool {
        self.evicted.get().is_some_and(|log| log.contains(digest))
    }

    pub(super) fn reference(&self, chunks: &[ChunkRef], wrote: bool) {
        let mut account = self.lock();
        account.wrote_manifest |= wrote;
        account.referenced.extend(
            chunks
                .iter()
                .map(|chunk| (chunk.digest, chunk.stored_bytes)),
        );
    }

    /// A successful build that wrote the map's manifests anew no longer
    /// needs the eviction log its baseline was read against.
    pub(in super::super) fn finish_successful_build(&self) {
        if self.lock().wrote_manifest
            && let Some(log) = self.evicted.get()
        {
            log.clear();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Account> {
        self.account
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl StageCache {
    /// The map's ray-record ceiling under `budget` (`--cache-max-size`).
    pub fn ray_record_ceiling(&self, budget: u64) -> RayRecordCeiling {
        #[cfg(test)]
        let budget = self.test_seams.ray_record_budget.unwrap_or(budget);
        let maps = match records::read_maps_for_report(self.dir.as_path()) {
            Ok(maps) => maps,
            Err(err) => {
                log::warn!(
                    "[cache] ray-record ceiling: {err}; with the spared set unknown, no ray records are kept this build"
                );
                return RayRecordCeiling {
                    budget,
                    spared: budget,
                    ceiling: 0,
                };
            }
        };
        let own = self.journal.as_ref().map(|journal| journal.map_dir());
        let mut spared = SparedSet::new();
        for map in &maps {
            if own.is_some_and(|own| own == map.dir) {
                spared.extend(
                    map.last_success
                        .iter()
                        .map(|(digest, &size)| (*digest, size)),
                );
            } else {
                spared.extend(map.spared().map(|(digest, &size)| (*digest, size)));
            }
        }
        let spared = spared.values().copied().fold(0u64, u64::saturating_add);
        RayRecordCeiling {
            budget,
            spared,
            ceiling: budget.saturating_sub(spared),
        }
    }

    /// Price the map's ray records against its ceiling, before any SH ray:
    /// what the SH base gate calls. The result is kept for the Build Summary.
    /// Past the ceiling a stage that misses its id-34 volume bakes SH as one
    /// whole entry, exact, writing no records, and says so through
    /// [`Self::note_sh_baked_past_ceiling`]. The gate runs before the stage
    /// knows whether its volume hits, which traces nothing, so it warns of
    /// nothing.
    pub fn price_ray_records(&self, budget: u64, price: RayRecordPrice) -> RayRecordFootprint {
        let ceiling = self.ray_record_ceiling(budget);
        let verdict = if price.bytes() <= ceiling.ceiling {
            RayRecordVerdict::Fits
        } else {
            RayRecordVerdict::PastCeiling
        };
        let footprint = RayRecordFootprint {
            price,
            ceiling,
            verdict,
        };
        self.ray_records.lock().footprint = Some(footprint);
        footprint
    }

    /// The SH stage bakes whole this build because its records were priced
    /// past the ceiling: warn by name, once, and have the Build Summary say
    /// so.
    pub fn note_sh_baked_past_ceiling(&self) {
        let footprint = {
            let mut account = self.ray_records.lock();
            if std::mem::replace(&mut account.baked_whole, true) {
                return;
            }
            account.footprint
        };
        let map = String::from_utf8_lossy(self.map_identity());
        match footprint {
            Some(RayRecordFootprint { price, ceiling, .. }) => log::warn!(
                "[cache] SH ray records past their ceiling: {map} prices {} of records ({} patch and {} probe rays at {RAY_RECORD_BYTES} B) against a ceiling of {} ({} budget less {} spared); SH bakes whole this build; raise `--cache-max-size` to keep them",
                human_bytes(price.bytes()),
                price.patch_rays,
                price.probe_rays,
                human_bytes(ceiling.ceiling),
                human_bytes(ceiling.budget),
                human_bytes(ceiling.spared),
            ),
            None => log::warn!(
                "[cache] SH ray records past their ceiling: {map}; SH bakes whole this build; raise `--cache-max-size` to keep them"
            ),
        }
    }

    /// Test only: the gate's price and, past the ceiling, the whole bake's
    /// warning in one call, for a test that prices without running the SH
    /// stage.
    #[cfg(test)]
    pub fn check_ray_record_footprint(
        &self,
        budget: u64,
        price: RayRecordPrice,
    ) -> RayRecordFootprint {
        let footprint = self.price_ray_records(budget, price);
        if footprint.verdict == RayRecordVerdict::PastCeiling {
            self.note_sh_baked_past_ceiling();
        }
        footprint
    }

    /// Record what eviction cost this build's SH, for the Build Summary.
    pub fn note_ray_eviction_cost(&self, cost: RayEvictionCost) {
        self.ray_records.lock().eviction = Some(cost);
    }

    /// The Build Summary's cache block: this build's footprint with its ray
    /// records, the ray-record price against the ceiling, and any SH rays
    /// traced because a sweep evicted records.
    pub fn summary_lines(&self, budget: u64) -> Vec<String> {
        let live = self.live_set();
        let (record_bytes, record_chunks, footprint, baked_whole, eviction) = {
            let account = self.ray_records.lock();
            (
                account
                    .referenced
                    .values()
                    .copied()
                    .fold(0u64, u64::saturating_add),
                account.referenced.len(),
                account.footprint,
                account.baked_whole,
                account.eviction,
            )
        };
        let mut lines = vec![format!(
            "Build cache: this build used {} in {} entries, plus {} of ray records in {} chunks, against a {} budget",
            human_bytes(live.total_bytes),
            live.entry_count,
            human_bytes(record_bytes),
            record_chunks,
            human_bytes(budget),
        )];
        lines.push(match footprint {
            Some(footprint) => {
                let ceiling = footprint.ceiling;
                let verdict = match footprint.verdict {
                    RayRecordVerdict::Fits => "against",
                    RayRecordVerdict::PastCeiling => "past",
                };
                format!(
                    "  ray records: {} priced {verdict} a {} ceiling ({} budget less {} spared){}",
                    human_bytes(footprint.price.bytes()),
                    human_bytes(ceiling.ceiling),
                    human_bytes(ceiling.budget),
                    human_bytes(ceiling.spared),
                    // A volume hit past the ceiling traced nothing.
                    if baked_whole { "; SH baked whole" } else { "" }
                )
            }
            None => {
                let ceiling = self.ray_record_ceiling(budget);
                format!(
                    "  ray records: none priced this build; ceiling {} ({} budget less {} spared)",
                    human_bytes(ceiling.ceiling),
                    human_bytes(ceiling.budget),
                    human_bytes(ceiling.spared),
                )
            }
        });
        if let Some(cost) = eviction.filter(|cost| cost.evicted_chunks > 0) {
            lines.push(if cost.whole() {
                "  SH traced whole because the cache sweep evicted this map's ray records"
                    .to_string()
            } else {
                format!(
                    "  {} SH rays traced because the cache sweep evicted {} of {} ray-record chunks, apart from the {} rays of the re-trace set",
                    cost.evicted_rays,
                    cost.evicted_chunks,
                    cost.referenced_chunks,
                    cost.retrace_rays,
                )
            });
        }
        lines
    }
}
