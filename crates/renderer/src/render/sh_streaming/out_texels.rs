//! Moment texels the frame rewrote while a stream request writing them was
//! out: each is queued again when the newest such request lands, so the
//! older tile reference that request captured does not stay. Until then the
//! frame writes the word the GPU still holds, the one before the oldest such
//! request, so no word reaches the GPU ahead of its batch.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)
//!
//! Tracking is per request, not per probe: sending or landing a request
//! costs no work per texel it writes. A frame rewrite, which follows movers
//! and so names few probes, searches the requests out.

use std::collections::{BTreeSet, VecDeque};

/// One out promotion-and-eviction request's (or victim round's) texels.
struct OutRequest {
    serial: u64,
    /// Every probe whose moment texel it writes, with its sampled word
    /// before the request. Sorted by probe the first time a lookup needs it,
    /// the first entry per probe kept (a probe the request changed twice held
    /// its first prior), so a request no rewrite meets is never sorted.
    probes: Vec<(u32, u32)>,
    sorted: bool,
}

impl OutRequest {
    /// Its probes sorted, each with its first prior.
    fn sorted(&mut self) -> &[(u32, u32)] {
        if !self.sorted {
            self.probes.sort_by_key(|&(dense, _)| dense);
            self.probes.dedup_by_key(|&mut (dense, _)| dense);
            self.sorted = true;
        }
        &self.probes
    }

    /// The word `probe` held before this request, if the request writes it.
    fn prior(&mut self, probe: u32) -> Option<u32> {
        let probes = self.sorted();
        probes
            .binary_search_by_key(&probe, |&(dense, _)| dense)
            .ok()
            .map(|index| probes[index].1)
    }

    fn writes(&mut self, probe: u32) -> bool {
        self.prior(probe).is_some()
    }
}

/// The out requests that write moment texels, in request order (the order
/// they land), and the texels to write again at a landing.
#[derive(Default)]
pub(super) struct OutTexels {
    out: VecDeque<OutRequest>,
    rewrite_at_landing: BTreeSet<u32>,
}

impl OutTexels {
    /// A request numbered `serial` went out writing `probes`' texels, each
    /// with its word before the request: empty on a level whose tile
    /// references cannot change.
    pub(super) fn sent(&mut self, serial: u64, probes: Vec<(u32, u32)>) {
        self.out.push_back(OutRequest {
            serial,
            probes,
            sorted: false,
        });
    }

    /// The frame writes `probe`'s texel now: if a request out writes it
    /// too, write it again once the newest of them lands, and return the word
    /// the GPU holds until the oldest of them lands.
    pub(super) fn frame_wrote(&mut self, probe: u32) -> Option<u32> {
        let held = self.out.iter_mut().find_map(|request| request.prior(probe));
        if held.is_some() {
            self.rewrite_at_landing.insert(probe);
        }
        held
    }

    /// The request numbered `serial` landed: queue into `requeue` every
    /// rewritten texel it wrote that no later request out writes. Requests
    /// land in order, so any older one still listed has landed too.
    pub(super) fn landed(&mut self, serial: u64, requeue: &mut BTreeSet<u32>) {
        let mut landed = None;
        while self
            .out
            .front()
            .is_some_and(|request| request.serial <= serial)
        {
            landed = self
                .out
                .pop_front()
                .filter(|request| request.serial == serial);
        }
        let Some(mut landed) = landed else {
            return;
        };
        if self.rewrite_at_landing.is_empty() {
            return;
        }
        let Self {
            out,
            rewrite_at_landing,
        } = self;
        rewrite_at_landing.retain(|&probe| {
            let due = landed.writes(probe) && !out.iter_mut().any(|later| later.writes(probe));
            if due {
                requeue.insert(probe);
            }
            !due
        });
    }

    /// Drop every request out and every queued rewrite, as a reset does.
    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        self.out.clear();
        self.rewrite_at_landing.clear();
    }

    /// Drop every request out and every queued rewrite, as a reset does,
    /// returning each probe they write with the word the GPU still holds
    /// for it: its prior in the oldest request out that writes it.
    ///
    /// Approximate when a dropped request had slices already submitted: the
    /// GPU may hold that request's word for a texel, not the prior. Harmless:
    /// both are whole texels of the old session, and the reset's clear
    /// rewrites every moment texel before the new session samples any.
    pub(super) fn take_gpu_words(&mut self) -> Vec<(u32, u32)> {
        let mut held = std::collections::BTreeMap::new();
        for mut request in self.out.drain(..) {
            for &(probe, word) in request.sorted() {
                held.entry(probe).or_insert(word);
            }
        }
        self.rewrite_at_landing.clear();
        held.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn landed(texels: &mut OutTexels, serial: u64) -> Vec<u32> {
        let mut requeue = BTreeSet::new();
        texels.landed(serial, &mut requeue);
        requeue.into_iter().collect()
    }

    // A texel the frame rewrites while an older request writing it is out
    // is queued again at that request's landing, and only then.
    fn probes(dense: &[u32]) -> Vec<(u32, u32)> {
        dense.iter().map(|&probe| (probe, 0)).collect()
    }

    #[test]
    fn a_rewrite_while_its_request_is_out_is_queued_at_that_landing() {
        let mut texels = OutTexels::default();
        texels.sent(0, probes(&[9, 3, 7, 3]));
        texels.frame_wrote(7);
        texels.frame_wrote(4);
        assert_eq!(landed(&mut texels, 0), [7], "4 had no request out");
        texels.frame_wrote(7);
        texels.sent(1, probes(&[2]));
        assert!(landed(&mut texels, 1).is_empty(), "nothing out wrote 7");
    }

    // With two requests out writing one texel, the older landing leaves the
    // newer's captured reference to come: the texel is queued at the newer
    // one's landing. A newer request that does not write it does not hold it.
    #[test]
    fn a_rewrite_waits_for_the_newest_request_out_that_writes_its_texel() {
        let mut texels = OutTexels::default();
        texels.sent(0, probes(&[5, 6]));
        texels.sent(1, probes(&[5]));
        texels.sent(2, probes(&[1]));
        texels.frame_wrote(5);
        texels.frame_wrote(6);
        assert_eq!(landed(&mut texels, 0), [6], "request 1 still writes 5");
        assert_eq!(landed(&mut texels, 1), [5]);
        assert!(landed(&mut texels, 2).is_empty());
    }

    // A reset drops the requests out and the rewrites they held.
    // A reset hands back, per probe, the word before the oldest request out
    // writing it: what the GPU holds once none of them lands. Within one
    // request the first prior stands.
    #[test]
    fn a_reset_returns_the_word_the_gpu_holds_for_each_probe() {
        const VALID: u32 = 0x4 | (7 << 5);
        let mut texels = OutTexels::default();
        texels.sent(0, vec![(3, VALID), (8, 0)]);
        texels.sent(1, vec![(3, 0), (9, VALID), (9, 0)]);
        texels.frame_wrote(3);
        assert_eq!(texels.take_gpu_words(), [(3, VALID), (8, 0), (9, VALID)]);
        assert_eq!(texels.frame_wrote(3), None, "nothing out after it");
        assert!(texels.take_gpu_words().is_empty());
    }

    #[test]
    fn a_reset_drops_every_request_out_and_its_rewrites() {
        let mut texels = OutTexels::default();
        texels.sent(0, probes(&[5]));
        texels.frame_wrote(5);
        texels.clear();
        assert!(landed(&mut texels, 0).is_empty());
        texels.frame_wrote(5);
        texels.sent(1, probes(&[5]));
        assert!(
            landed(&mut texels, 1).is_empty(),
            "5 was written before 1 went out"
        );
    }

    // While requests writing a probe's texel are out, the frame writes the
    // word before the oldest of them (what the GPU holds), so a promotion
    // out keeps the probe invalid and an eviction out keeps it valid; within
    // one request the first prior stands; with none out there is no held
    // word.
    #[test]
    fn a_rewrite_writes_the_word_before_the_oldest_request_out() {
        const VALID: u32 = 0x4 | (7 << 5);
        let mut texels = OutTexels::default();
        assert_eq!(texels.frame_wrote(3), None, "nothing out");
        // An eviction (valid before), then a re-promotion (invalid before).
        texels.sent(0, vec![(3, VALID), (8, 0)]);
        texels.sent(1, vec![(3, 0), (3, VALID)]);
        assert_eq!(texels.frame_wrote(3), Some(VALID), "the eviction's prior");
        assert_eq!(
            landed(&mut texels, 0),
            Vec::<u32>::new(),
            "1 still writes 3"
        );
        assert_eq!(texels.frame_wrote(3), Some(0), "the first prior of 1");
        assert_eq!(landed(&mut texels, 1), [3]);
        assert_eq!(texels.frame_wrote(3), None, "landed");
    }
}
