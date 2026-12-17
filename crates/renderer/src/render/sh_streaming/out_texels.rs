//! Moment texels the frame rewrote while a stream request writing them was
//! out: each is queued again when the newest such request lands, so the
//! older tile reference that request captured does not stay.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)
//!
//! Tracking is per request, not per probe: sending or landing a request
//! costs no work per texel it writes. A frame rewrite, which follows movers
//! and so names few probes, searches the requests out.

use std::collections::{BTreeSet, VecDeque};

/// One out promotion-and-eviction request's (or victim round's) texels.
struct OutRequest {
    serial: u64,
    /// Every probe whose moment texel it writes. Sorted and deduplicated the
    /// first time a lookup needs it, so a request no rewrite meets is never
    /// sorted.
    probes: Vec<u32>,
    sorted: bool,
}

impl OutRequest {
    fn writes(&mut self, probe: u32) -> bool {
        if !self.sorted {
            self.probes.sort_unstable();
            self.probes.dedup();
            self.sorted = true;
        }
        self.probes.binary_search(&probe).is_ok()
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
    /// A request numbered `serial` went out writing `probes`' texels: empty
    /// on a level whose tile references cannot change.
    pub(super) fn sent(&mut self, serial: u64, probes: Vec<u32>) {
        self.out.push_back(OutRequest {
            serial,
            probes,
            sorted: false,
        });
    }

    /// The frame wrote `probe`'s texel: if a request out writes it too, write
    /// it again once the newest of them lands.
    pub(super) fn frame_wrote(&mut self, probe: u32) {
        if self.out.iter_mut().any(|request| request.writes(probe)) {
            self.rewrite_at_landing.insert(probe);
        }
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
    pub(super) fn clear(&mut self) {
        self.out.clear();
        self.rewrite_at_landing.clear();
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

    // P12: a texel the frame rewrites while an older request writing it is
    // out is queued again at that request's landing, and only then.
    #[test]
    fn a_rewrite_while_its_request_is_out_is_queued_at_that_landing() {
        let mut texels = OutTexels::default();
        texels.sent(0, vec![9, 3, 7, 3]);
        texels.frame_wrote(7);
        texels.frame_wrote(4);
        assert_eq!(landed(&mut texels, 0), [7], "4 had no request out");
        texels.frame_wrote(7);
        texels.sent(1, vec![2]);
        assert!(landed(&mut texels, 1).is_empty(), "nothing out wrote 7");
    }

    // With two requests out writing one texel, the older landing leaves the
    // newer's captured reference to come: the texel is queued at the newer
    // one's landing. A newer request that does not write it does not hold it.
    #[test]
    fn a_rewrite_waits_for_the_newest_request_out_that_writes_its_texel() {
        let mut texels = OutTexels::default();
        texels.sent(0, vec![5, 6]);
        texels.sent(1, vec![5]);
        texels.sent(2, vec![1]);
        texels.frame_wrote(5);
        texels.frame_wrote(6);
        assert_eq!(landed(&mut texels, 0), [6], "request 1 still writes 5");
        assert_eq!(landed(&mut texels, 1), [5]);
        assert!(landed(&mut texels, 2).is_empty());
    }

    // A reset drops the requests out and the rewrites they held.
    #[test]
    fn a_reset_drops_every_request_out_and_its_rewrites() {
        let mut texels = OutTexels::default();
        texels.sent(0, vec![5]);
        texels.frame_wrote(5);
        texels.clear();
        assert!(landed(&mut texels, 0).is_empty());
        texels.frame_wrote(5);
        texels.sent(1, vec![5]);
        assert!(
            landed(&mut texels, 1).is_empty(),
            "5 was written before 1 went out"
        );
    }
}
