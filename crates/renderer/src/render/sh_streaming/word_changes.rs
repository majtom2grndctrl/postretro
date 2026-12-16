//! A batch's changed probe words and moment texels, staged once.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::gpu::{WORD_SPAN_MAX_GAP, WordRun, bridge_word_runs, pack_word_changes};
use super::*;

/// How a batch's word spans bridge unchanged words: `promotion` and
/// `eviction` join one cluster's own changed words, `across` joins the runs
/// of different clusters. A bridged word is copied from the mirror, which
/// equals the GPU outside the changed set (`WORD_SPAN_MAX_GAP`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WordSpanRule {
    pub(super) promotion: u32,
    pub(super) eviction: u32,
    pub(super) across: u32,
}

/// The per-cluster packing every writer used before batches shared a pack.
#[cfg(test)]
pub(super) const PER_CLUSTER_SPANS: WordSpanRule = WordSpanRule {
    promotion: WORD_SPAN_MAX_GAP,
    eviction: WORD_SPAN_MAX_GAP,
    across: WORD_SPAN_MAX_GAP,
};

/// The eviction gap: the longest run of unchanged words an eviction's own
/// span bridges. A drain's departures and each victim round are separate
/// batches, so a bridge over a word another of them changes stages it twice;
/// at zero no eviction span reaches past its own changed words. Measured
/// against wider gaps on the synthetic cohort (`eviction_gap_table`).
pub(super) const EVICTION_WORD_SPAN_MAX_GAP: u32 = 0;

/// A batch keeps a promoted cluster's own bridges, bridges no eviction, and
/// joins clusters only where their runs touch: promotion alone stages no more
/// than it did per cluster, and one promoted cluster stages exactly that.
pub(super) const BATCH_SPANS: WordSpanRule = WordSpanRule {
    promotion: WORD_SPAN_MAX_GAP,
    eviction: EVICTION_WORD_SPAN_MAX_GAP,
    across: 0,
};

/// Words and texels one batch's promotions and evictions changed, packed once
/// when the batch's last writer is done (`stage_word_changes`).
#[derive(Default)]
pub(super) struct DrainWordChanges {
    compose_runs: Vec<WordRun>,
    sampled_runs: Vec<WordRun>,
    /// Every sampled-word and moment change in order, so the last per probe
    /// wins as it did across per-cluster writes.
    samples: Vec<(u32, u16, u16)>,
    /// Whether an eviction contributed: the pack is then eviction packing.
    evicted: bool,
    scratch: Vec<u32>,
    #[cfg(test)]
    pub(super) probe: WordStagingProbe,
}

impl DrainWordChanges {
    /// Every recorded change carries a sample; compose runs come with one.
    pub(super) fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    fn clear(&mut self) {
        self.compose_runs.clear();
        self.sampled_runs.clear();
        self.samples.clear();
        self.evicted = false;
    }

    fn rule(&self) -> WordSpanRule {
        #[cfg(test)]
        if self.probe.per_cluster_reference {
            return PER_CLUSTER_SPANS;
        } else if let Some(rule) = self.probe.rule {
            return rule;
        }
        BATCH_SPANS
    }
}

/// Test-only switches and counts for word staging: the per-cluster reference
/// path, a rule override, and what every pack staged.
#[cfg(test)]
#[derive(Debug, Default)]
pub(super) struct WordStagingProbe {
    /// Pack after every cluster with `PER_CLUSTER_SPANS`, as each writer did
    /// before batches shared a pack.
    pub(super) per_cluster_reference: bool,
    pub(super) rule: Option<WordSpanRule>,
    /// Word and moment bytes packed, and their copy commands.
    pub(super) staged_bytes: u64,
    pub(super) copies: u64,
    pub(super) moment_copies: u64,
    /// Distinct dense indices any recorded change named.
    pub(super) changed: BTreeSet<u32>,
    /// When set, every pack lands here too: a CPU model of what the GPU holds.
    pub(super) image: Option<WordImage>,
}

/// CPU stand-ins for the compose and sampled word buffers and the moment
/// texture, one texel per dense index.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WordImage {
    pub(super) compose: Vec<u32>,
    pub(super) sampled: Vec<u32>,
    pub(super) moments: Vec<[u16; 4]>,
}

#[cfg(test)]
impl WordStagingProbe {
    /// Zero the counts, keeping the switches.
    pub(super) fn reset_counts(&mut self) {
        self.staged_bytes = 0;
        self.copies = 0;
        self.moment_copies = 0;
        self.changed.clear();
    }
}

impl ShResidencyState {
    /// Record one cluster's changes for its batch's pack: `samples` changed
    /// each probe's sampled word and moment texel, and its compose word too
    /// when `evicted`. A CPU-only state stages nothing, so records nothing.
    /// `uploads` and `references` serve the test-only per-cluster reference,
    /// which stages each cluster as it records.
    pub(super) fn record_word_changes(
        &mut self,
        uploads: &mut StagedUploads,
        references: &ProbeDepthTileReferences,
        samples: &[(u32, u16, u16)],
        evicted: bool,
    ) -> Result<(), ShResidencyDrainError> {
        // Tests count packs on CPU-only states too.
        if samples.is_empty() || !(cfg!(test) || self.gpu.is_some()) {
            return Ok(());
        }
        let rule = self.word_changes.rule();
        let changes = &mut self.word_changes;
        changes.scratch.clear();
        changes
            .scratch
            .extend(samples.iter().map(|&(dense, _, _)| dense));
        let first = changes.sampled_runs.len();
        bridge_word_runs(
            &mut changes.scratch,
            if evicted {
                rule.eviction
            } else {
                rule.promotion
            },
            self.sampled_words.len().min(self.compose_words.len()),
            &mut changes.sampled_runs,
        )?;
        if evicted {
            // An eviction zeroes both mirrors at the same probes.
            let (_, runs) = changes.sampled_runs.split_at(first);
            changes.compose_runs.extend_from_slice(runs);
            changes.evicted = true;
        }
        changes.samples.extend_from_slice(samples);
        #[cfg(test)]
        {
            changes
                .probe
                .changed
                .extend(changes.scratch.iter().copied());
            if changes.probe.per_cluster_reference {
                return self.stage_word_changes(uploads, references);
            }
        }
        #[cfg(not(test))]
        let _ = (uploads, references);
        Ok(())
    }

    /// Pack every recorded change into `uploads` once, from the mirrors as they
    /// stand, and clear the record. Each batch that promotes or evicts calls
    /// this before its submit, ahead of any later write in it that reads the
    /// words it changed.
    pub(super) fn stage_word_changes(
        &mut self,
        uploads: &mut StagedUploads,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        if self.word_changes.is_empty() {
            return Ok(());
        }
        let resume = self.meter.enter(if self.word_changes.evicted {
            ShDrainPhase::EvictionPacking
        } else {
            ShDrainPhase::Promotion
        });
        let rule = self.word_changes.rule();
        let changes = &mut self.word_changes;
        let packed = pack_word_changes(
            &self.compose_words,
            &self.sampled_words,
            &mut changes.compose_runs,
            &mut changes.sampled_runs,
            &changes.samples,
            rule.across,
            self.grid_dimensions,
            references,
        );
        changes.clear();
        let staged = packed.and_then(|packed| {
            #[cfg(test)]
            {
                changes.probe.staged_bytes += packed.staged_bytes();
                changes.probe.copies += packed.copy_count();
                changes.probe.moment_copies += packed.moment_copy_count();
                if let Some(image) = changes.probe.image.as_mut() {
                    packed.apply_to(
                        &mut image.compose,
                        &mut image.sampled,
                        &mut image.moments,
                        self.grid_dimensions,
                    );
                }
            }
            match self.gpu.as_ref() {
                Some(gpu) => gpu.upload_word_changes(uploads, packed),
                None => Ok(()),
            }
        });
        self.meter.enter(resume);
        staged
    }
}
