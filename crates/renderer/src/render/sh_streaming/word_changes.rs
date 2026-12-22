//! A batch's changed probe words and moment texels, staged once.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::eviction_split::{EvictionSplit, EvictionStep, SplitLap};
#[cfg(test)]
use super::gpu::WORD_SPAN_MAX_GAP;
use super::gpu::{WordRun, bridge_word_runs, capture_moment_texels};
use super::requests::{WordRequest, merge_word_runs};
use super::*;

/// How a batch's compose spans bridge unchanged words: `eviction` joins one
/// cluster's own zeroed words, `across` joins the runs of different clusters.
/// A bridged word is copied from the mirror, which equals the GPU outside the
/// changed set. A promotion changes no compose word: its
/// sampled words travel in the moment texels alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WordSpanRule {
    pub(super) eviction: u32,
    pub(super) across: u32,
}

/// The per-cluster packing every writer used before batches shared a pack.
#[cfg(test)]
pub(super) const PER_CLUSTER_SPANS: WordSpanRule = WordSpanRule {
    eviction: WORD_SPAN_MAX_GAP,
    across: WORD_SPAN_MAX_GAP,
};

/// The eviction gap: the longest run of unchanged words an eviction's own
/// span bridges. A drain's departures and each victim round are separate
/// batches, so a bridge over a word another of them changes stages it twice;
/// at zero no eviction span reaches past its own changed words. Measured
/// against wider gaps on the synthetic cohort (`eviction_gap_table`).
pub(super) const EVICTION_WORD_SPAN_MAX_GAP: u32 = 0;

/// A batch bridges no eviction, and joins clusters only where their runs touch.
pub(super) const BATCH_SPANS: WordSpanRule = WordSpanRule {
    eviction: EVICTION_WORD_SPAN_MAX_GAP,
    across: 0,
};

/// What a word request takes with it when sent: the clusters it promotes,
/// each with its placement serial, and each written texel's probe with its
/// word before the request.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(super) struct SentWords {
    pub(super) promoted: Vec<(u32, u64)>,
    pub(super) priors: Vec<(u32, u32)>,
}

/// Words and texels one request's promotions and evictions changed, captured
/// once when the request's last writer is done (`stage_word_changes`).
#[derive(Default)]
pub(super) struct DrainWordChanges {
    /// The compose words evictions zeroed.
    compose_runs: Vec<WordRun>,
    /// Every sampled-word and moment change in order, so the last per probe
    /// wins as it did across per-cluster writes.
    samples: Vec<(u32, u16, u16)>,
    /// Whether an eviction contributed: the pack is then eviction packing.
    evicted: bool,
    scratch: Vec<u32>,
    /// What the open request makes true once it lands, kept until it is sent
    /// (`take_sent`): the clusters it promotes, by placement serial, and on
    /// a level whose tile references can change, each changed probe's word
    /// before the request (what the GPU holds until it lands).
    promoted: Vec<(u32, u64)>,
    priors: Vec<(u32, u32)>,
    #[cfg(test)]
    pub(super) probe: WordStagingProbe,
}

impl DrainWordChanges {
    /// Every recorded change carries a sample; an eviction's runs come with
    /// theirs.
    pub(super) fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    fn clear(&mut self) {
        self.compose_runs.clear();
        self.samples.clear();
        self.evicted = false;
    }

    /// The open request's promoted clusters and probe priors, taken as it
    /// is sent.
    pub(super) fn take_sent(&mut self) -> SentWords {
        SentWords {
            promoted: std::mem::take(&mut self.promoted),
            priors: std::mem::take(&mut self.priors),
        }
    }

    /// What `take_sent` will take, left in place.
    #[cfg(test)]
    pub(super) fn sent_preview(&self) -> SentWords {
        SentWords {
            promoted: self.promoted.clone(),
            priors: self.priors.clone(),
        }
    }

    /// `cluster` (placement `serial`) is promoted by the open request.
    pub(super) fn promoted(&mut self, cluster: u32, serial: u64) {
        self.promoted.push((cluster, serial));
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

/// CPU stand-ins for the compose word buffer and the moment texture, one
/// texel per dense index, its sampled word in B/A.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WordImage {
    pub(super) compose: Vec<u32>,
    pub(super) moments: Vec<[u16; 4]>,
}

#[cfg(test)]
impl WordImage {
    /// The image of a GPU that holds these mirrors, its texels' moments zero.
    pub(super) fn of_mirrors(compose: &[u32], sampled: &[u32]) -> Self {
        Self {
            compose: compose.to_vec(),
            moments: sampled
                .iter()
                .map(|&word| [0, 0, word as u16, (word >> 16) as u16])
                .collect(),
        }
    }

    /// The word the sampler would read at every probe.
    pub(super) fn sampled_words(&self) -> Vec<u32> {
        self.moments
            .iter()
            .map(|texel| u32::from(texel[2]) | u32::from(texel[3]) << 16)
            .collect()
    }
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
    /// Record one cluster's changes for its request's capture, a word at a
    /// time: promotion's, and the per-word eviction reference's (evictions
    /// record their runs, `record_evicted_runs`). `samples` changed each
    /// probe's sampled word and moment texel, and its compose word too when
    /// `evicted`; `priors[i]` is `samples[i]`'s sampled word
    /// before the change. A CPU-only state stages nothing, so records
    /// nothing. `request` and `references` serve the test-only per-cluster
    /// reference, which captures each cluster as it records.
    pub(super) fn record_word_changes(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        samples: &[(u32, u16, u16)],
        priors: &[u32],
        evicted: bool,
    ) -> Result<(), ShResidencyDrainError> {
        // Tests count packs on CPU-only states too.
        if samples.is_empty() || !(cfg!(test) || self.gpu.is_some()) {
            return Ok(());
        }
        // A frame's tile-reference rewrite reads them; a level with no tile
        // has no rewrite, so it keeps none.
        if references.tile_count() > 0 {
            self.word_changes.priors.extend(
                samples
                    .iter()
                    .zip(priors)
                    .map(|(&(dense, _, _), &prior)| (dense, prior)),
            );
        }
        let rule = self.word_changes.rule();
        let changes = &mut self.word_changes;
        if evicted {
            changes.scratch.clear();
            changes
                .scratch
                .extend(samples.iter().map(|&(dense, _, _)| dense));
            let first = changes.compose_runs.len();
            bridge_word_runs(
                &mut changes.scratch,
                rule.eviction,
                self.sampled_words.len().min(self.compose_words.len()),
                &mut changes.compose_runs,
            )?;
            changes.evicted = true;
            self.eviction_split
                .count_runs(changes.compose_runs.len() - first);
        }
        changes.samples.extend_from_slice(samples);
        #[cfg(test)]
        {
            changes
                .probe
                .changed
                .extend(samples.iter().map(|&(dense, _, _)| dense));
            if changes.probe.per_cluster_reference {
                return self.stage_word_changes(request, references);
            }
        }
        #[cfg(not(test))]
        let _ = (request, references);
        Ok(())
    }

    /// Record one eviction's released words for its request's capture:
    /// `released` their half-open runs, ascending, and `moments` their
    /// moment pairs run after run. Call it before the mirrors are zeroed:
    /// each word's prior is read here. The runs join as the eviction gap
    /// allows; the per-cluster reference stages after the eviction is done.
    pub(super) fn record_evicted_runs(
        &mut self,
        references: &ProbeDepthTileReferences,
        released: &[WordRun],
        moments: &[(u16, u16)],
    ) -> Result<(), ShResidencyDrainError> {
        // Tests count packs on CPU-only states too.
        if released.is_empty() || !(cfg!(test) || self.gpu.is_some()) {
            return Ok(());
        }
        let words_len = self.sampled_words.len().min(self.compose_words.len());
        if released
            .last()
            .is_some_and(|&(_, end)| end as usize > words_len)
        {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        let rule = self.word_changes.rule();
        let changes = &mut self.word_changes;
        // A frame's tile-reference rewrite reads the priors; a level with no
        // tile has no rewrite, so it keeps none.
        let keep_priors = references.tile_count() > 0;
        let mut at = 0usize;
        for &(begin, end) in released {
            let words = begin as usize..end as usize;
            let run_moments = moments
                .get(at..at + words.len())
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            at += words.len();
            if keep_priors {
                changes
                    .priors
                    .extend((begin..end).zip(self.sampled_words[words].iter().copied()));
            }
            changes.samples.extend(
                (begin..end)
                    .zip(run_moments)
                    .map(|(dense, &(mean, mean_sq))| (dense, mean, mean_sq)),
            );
        }
        let first = changes.compose_runs.len();
        for &(begin, end) in released {
            match changes.compose_runs[first..].last_mut() {
                Some((_, last_end)) if begin - *last_end <= rule.eviction => *last_end = end,
                _ => changes.compose_runs.push((begin, end)),
            }
        }
        changes.evicted = true;
        self.eviction_split
            .count_runs(changes.compose_runs.len() - first);
        #[cfg(test)]
        changes
            .probe
            .changed
            .extend(released.iter().flat_map(|&(begin, end)| begin..end));
        Ok(())
    }

    /// Capture every recorded change into `request` once, from the mirrors
    /// and the tile-reference table as they stand, and clear the record: the
    /// merged word spans with their values, and each texel's value. The
    /// stream thread packs and stages them. Each request that promotes or
    /// evicts calls this before it is sent.
    pub(super) fn stage_word_changes(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        if self.word_changes.is_empty() {
            return Ok(());
        }
        let evicted = self.word_changes.evicted;
        let resume = self.meter.enter(if evicted {
            ShDrainPhase::EvictionPacking
        } else {
            ShDrainPhase::Promotion
        });
        let captured = self.capture_word_changes(references);
        self.word_changes.clear();
        #[cfg(test)]
        let captured = captured.and_then(|piece| self.probe_word_capture(&piece).map(|()| piece));
        let mut lap = SplitLap::start();
        let appended = captured.map(|piece| request.append(piece));
        if evicted {
            lap.charge(&mut self.eviction_split, EvictionStep::Append);
        }
        self.meter.enter(resume);
        appended
    }

    fn capture_word_changes(
        &mut self,
        references: &ProbeDepthTileReferences,
    ) -> Result<WordRequest, ShResidencyDrainError> {
        let rule = self.word_changes.rule();
        let grid = self.grid_dimensions;
        let changes = &mut self.word_changes;
        // A capture with an eviction in it is the eviction split's.
        let mut split = EvictionSplit::default();
        let mut lap = SplitLap::start();
        let mut compose_runs = std::mem::take(&mut changes.compose_runs);
        merge_word_runs(&mut compose_runs, rule.across);
        let mut piece = WordRequest::default();
        let words = piece.compose.capture(&self.compose_words, &compose_runs);
        lap.charge(&mut split, EvictionStep::CaptureWords);
        let captured = words.and_then(|()| {
            capture_moment_texels(&self.sampled_words, &changes.samples, grid, references)
        });
        lap.charge(&mut split, EvictionStep::CaptureTexels);
        if changes.evicted {
            split.count_capture(
                compose_runs.len(),
                references.tile_count(),
                references.entry_count(),
            );
            self.eviction_split.absorb(split);
        }
        // Keep the run vector's storage for the next request.
        compose_runs.clear();
        changes.compose_runs = compose_runs;
        piece.moments = captured?;
        Ok(piece)
    }

    /// Count what a captured piece stages, and land it on the CPU image.
    #[cfg(test)]
    fn probe_word_capture(&mut self, piece: &WordRequest) -> Result<(), ShResidencyDrainError> {
        let packed = super::gpu::pack_word_request(piece, self.grid_dimensions)?;
        let probe = &mut self.word_changes.probe;
        probe.staged_bytes += packed.staged_bytes();
        probe.copies += packed.copy_count();
        probe.moment_copies += packed.moment_copy_count();
        if let Some(image) = probe.image.as_mut() {
            packed.apply_to(&mut image.compose, &mut image.moments, self.grid_dimensions);
        }
        Ok(())
    }
}
