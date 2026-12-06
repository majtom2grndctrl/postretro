// Inert-light verdicts: whether a light's stored partition on a bake layer holds a visible
// record, filed under the full partition key, so the layer keys fold only live lights.
// See: context/lib/build_pipeline.md §Build Cache (Lightmap — encoded layers)

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use super::light_entries::StageKeys;
use super::light_tier::LayerLight;
use crate::cache::{CacheKey, StageCache};
use crate::lightmap_bake::light_is_dark;
use crate::lightmap_layer::{LAYER_FORMAT_VERSION, StoredChart, record_is_visible};

/// Stage id of one partition's verdict.
pub(crate) const INERT_VERDICT_STAGE: &str = "lightmap_inert_verdict";

/// Bump when the verdict's payload or its reading of stored records
/// changes. The key also folds the tracer epoch and
/// [`LAYER_FORMAT_VERSION`], which covers the records it reads.
///
/// v1: one byte, 1 inert and 0 live.
pub(crate) const INERT_VERDICT_VERSION: u32 = 1;

/// This build's verdict for one (light, layer) partition.
const UNKNOWN: u8 = 0;
const LIVE: u8 = 1;
const INERT: u8 = 2;

/// The verdict entry of the partition whose key input is `input`: filed
/// under the full partition key, never the light's identity.
pub(crate) fn verdict_cache_key(input: &[u8; 32]) -> CacheKey {
    verdict_cache_key_at(input, crate::ray_traversal::TRACER_EPOCH)
}

/// [`verdict_cache_key`] under tracer epoch `tracer_epoch`: a verdict reads
/// records the tracer answered, so the epoch is in its key.
pub(crate) fn verdict_cache_key_at(input: &[u8; 32], tracer_epoch: u32) -> CacheKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro lightmap inert verdict v1\0");
    hasher.update(&tracer_epoch.to_le_bytes());
    hasher.update(&LAYER_FORMAT_VERSION.to_le_bytes());
    hasher.update(input);
    CacheKey::new(
        INERT_VERDICT_STAGE,
        INERT_VERDICT_VERSION,
        hasher.finalize().as_bytes(),
    )
}

/// Whether stored charts hold no visible record ([`record_is_visible`]):
/// every raw visibility is at or below zero. Read before the remap's colour
/// and intensity presence test, so a verdict never depends on either.
pub(crate) fn holds_no_visible_record(stored: &[StoredChart]) -> bool {
    !stored.iter().any(|chart| {
        chart
            .records
            .texels
            .iter()
            .any(|texel| record_is_visible(texel.raw_visibility))
    })
}

/// Every (light, layer) verdict of one stage: read before any layer key,
/// then settled by each partition the stage loads or bakes. A layer entry
/// files under the settled verdicts, which a later build's probe reads
/// back.
pub(super) struct InertVerdicts {
    layers: usize,
    /// Light-major: `light * layers + layer`.
    states: Vec<AtomicU8>,
    /// Lights dark this build: live on every layer, never read or filed.
    dark: Vec<bool>,
    /// Verdicts this build filed.
    filed: AtomicU64,
    /// A test hold after each verdict is filed: (light position, layer).
    #[cfg(test)]
    after_write: Option<super::partition_window::PartitionIoHook>,
}

impl InertVerdicts {
    /// Every verdict unknown, as for a build with nothing stored.
    fn unread(layer_lights: &[LayerLight<'_>], layers: usize) -> Self {
        Self {
            layers,
            states: (0..layer_lights.len() * layers)
                .map(|_| AtomicU8::new(UNKNOWN))
                .collect(),
            dark: layer_lights
                .iter()
                .map(|entry| light_is_dark(entry.light))
                .collect(),
            filed: AtomicU64::new(0),
            #[cfg(test)]
            after_write: None,
        }
    }

    #[cfg(test)]
    pub(super) fn with_write_hook(
        mut self,
        hook: Option<super::partition_window::PartitionIoHook>,
    ) -> Self {
        self.after_write = hook;
        self
    }

    /// Read the verdict of every partition the stage keys, except a dark
    /// light's. Each read is cache I/O outside any permit, and counts as
    /// use, so the next prune keeps the verdicts a hit relies on. An inert
    /// verdict holds only while its partition entry is stored too: a sweep
    /// can evict the partition and spare its verdict, and an evicted light
    /// counts as live. That check marks the partition used, as a layer hit
    /// standing in for it would.
    pub(super) fn probe(
        cache: &StageCache,
        keys: &StageKeys,
        layer_lights: &[LayerLight<'_>],
        layers: u32,
    ) -> Self {
        let started = std::time::Instant::now();
        let verdicts = Self::unread(layer_lights, layers as usize);
        let (mut partitions, mut inert, mut live, mut evicted) = (0usize, 0usize, 0usize, 0usize);
        for (light, light_keys) in keys.lights.iter().enumerate() {
            if verdicts.dark[light] {
                continue;
            }
            for (layer, partition) in light_keys.partitions.iter().enumerate() {
                let Some(partition) = partition else {
                    continue;
                };
                partitions += 1;
                let state = match cache.get(&verdict_cache_key(&partition.input)).as_deref() {
                    Some([1]) if cache.mark_used_if_present(&partition.cache_key()) => INERT,
                    Some([1]) => {
                        evicted += 1;
                        continue;
                    }
                    Some([0]) => LIVE,
                    _ => continue,
                };
                if state == INERT {
                    inert += 1;
                } else {
                    live += 1;
                }
                verdicts.states[verdicts.slot(light, layer as u32)].store(state, Ordering::Relaxed);
            }
        }
        log::info!(
            "[cache] lightmap inert verdict: {} of {partitions} partition(s) read, {inert} inert, {live} live, {evicted} inert without a stored partition, in {:.1} ms",
            inert + live + evicted,
            started.elapsed().as_secs_f64() * 1000.0
        );
        verdicts
    }

    fn slot(&self, light: usize, layer: u32) -> usize {
        light * self.layers + layer as usize
    }

    /// Whether `light` is live on `layer`: dark, with no verdict, or with a
    /// visible stored record there. Only a verdict read or settled this
    /// build makes a light inert.
    pub(super) fn is_live(&self, light: usize, layer: u32) -> bool {
        self.dark[light] || self.states[self.slot(light, layer)].load(Ordering::Acquire) != INERT
    }

    /// Settle `light`'s verdict on `layer` from its stored charts, as the
    /// stage loads or bakes them, and file it when the probe found none.
    /// A baked partition's verdict files after its partition entry.
    pub(super) fn settle(
        &self,
        cache: &StageCache,
        light: usize,
        layer: u32,
        input: &[u8; 32],
        stored: &[StoredChart],
    ) {
        if self.dark[light] {
            return;
        }
        let state = if holds_no_visible_record(stored) {
            INERT
        } else {
            LIVE
        };
        let was = self.states[self.slot(light, layer)].swap(state, Ordering::AcqRel);
        if was == state {
            return;
        }
        if was != UNKNOWN {
            // A partition's records are a pure function of its key, so a
            // verdict that disagrees with them means that premise broke.
            log::warn!(
                "[cache] lightmap inert verdict for light {light} on layer {layer} disagrees with its stored records; re-filing"
            );
        }
        cache.put(&verdict_cache_key(input), &[u8::from(state == INERT)]);
        self.filed.fetch_add(1, Ordering::Relaxed);
        #[cfg(test)]
        if let Some(hook) = &self.after_write {
            hook(light, layer);
        }
    }

    /// Verdicts this build filed.
    pub(super) fn filed(&self) -> u64 {
        self.filed.load(Ordering::Relaxed)
    }
}
