//! The controller's target reset, sent a slice a play drain. A settling drain
//! and the preload send it whole.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//!
//! A new generation's renderer knows no target. The controller tells it its
//! targets a slice a play drain: the first batch carries the first slice as
//! its target reset, and later batches carry the next slices as deltas
//! against it. The targeted blocks are kept as a list split in two: those the
//! renderer has been sent, then those it has not. A slice takes the next
//! unsent ones, so each drain's work is its own slice, never a walk of
//! every block. A block targeted after the reset began joins the sent side,
//! its delta queued like any other; an unsent block's target changes ride
//! its slice.

/// Reset targets one play batch sends at most. A settling batch sends the
/// rest whole: Settling presents no world frame, and a whole reset reserves
/// its room in one pass.
pub(crate) const RESET_TARGETS_PER_DRAIN: usize = 256;

const ABSENT: u32 = u32::MAX;

#[derive(Debug)]
pub(super) struct ResetSlices {
    /// Targeted blocks: sent first, then unsent.
    targeted: Vec<u32>,
    /// Each block's index into `targeted`, [`ABSENT`] when untargeted.
    pos: Vec<u32>,
    /// Targeted blocks from this index on are unsent.
    unsent_from: usize,
    /// The next batch starts a reset: the renderer knows no target.
    owed: bool,
}

impl ResetSlices {
    /// A new controller owes its renderer a reset.
    pub(super) fn new(blocks: usize) -> Self {
        Self {
            targeted: Vec::new(),
            pos: vec![ABSENT; blocks],
            unsent_from: 0,
            owed: true,
        }
    }

    pub(super) fn owed(&self) -> bool {
        self.owed
    }

    /// Targeted, and its target not yet sent in the current reset: no delta
    /// carries it, and its pair waits for its slice.
    pub(super) fn is_unsent(&self, block: u32) -> bool {
        let at = self.pos[block as usize];
        at != ABSENT && at as usize >= self.unsent_from
    }

    /// Targeted blocks whose targets the renderer has yet to hear.
    pub(super) fn unsent(&self) -> usize {
        self.targeted.len() - self.unsent_from
    }

    /// `block` became targeted. Before a reset batch it waits for a slice;
    /// after, its delta carries it.
    pub(super) fn target(&mut self, block: u32) {
        debug_assert_eq!(self.pos[block as usize], ABSENT);
        self.place(block, self.targeted.len());
        self.targeted.push(block);
        if !self.owed {
            self.swap(self.targeted.len() - 1, self.unsent_from);
            self.unsent_from += 1;
        }
    }

    /// `block` left every target.
    pub(super) fn untarget(&mut self, block: u32) {
        let at = self.pos[block as usize] as usize;
        let last = self.targeted.len() - 1;
        if at < self.unsent_from {
            // Keep the sides apart: the sent side's last takes its place,
            // and the list's last takes that one's.
            self.swap(at, self.unsent_from - 1);
            self.swap(self.unsent_from - 1, last);
            self.unsent_from -= 1;
        } else {
            self.swap(at, last);
        }
        self.targeted.pop();
        self.pos[block as usize] = ABSENT;
    }

    /// The next up-to-`limit` unsent blocks, now sent. Starts the reset when
    /// one is owed.
    pub(super) fn next_slice(&mut self, limit: usize) -> &[u32] {
        self.owed = false;
        let from = self.unsent_from;
        self.unsent_from = (from + limit.min(self.unsent())).min(self.targeted.len());
        &self.targeted[from..self.unsent_from]
    }

    /// The reset batch failed: the renderer is back where it stood, so a
    /// reset is owed again and every target counts unsent. Returns the
    /// blocks it had counted sent, whose sent targets go back to none.
    pub(super) fn owe_again(&mut self) -> &[u32] {
        let sent = self.unsent_from;
        self.unsent_from = 0;
        self.owed = true;
        &self.targeted[..sent]
    }

    fn place(&mut self, block: u32, at: usize) {
        self.pos[block as usize] = at as u32;
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.targeted.swap(a, b);
        self.place(self.targeted[a], a);
        self.place(self.targeted[b], b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sides(slices: &ResetSlices) -> (Vec<u32>, Vec<u32>) {
        let mut sent = slices.targeted[..slices.unsent_from].to_vec();
        let mut unsent = slices.targeted[slices.unsent_from..].to_vec();
        sent.sort_unstable();
        unsent.sort_unstable();
        for (at, &block) in slices.targeted.iter().enumerate() {
            assert_eq!(slices.pos[block as usize] as usize, at);
        }
        (sent, unsent)
    }

    #[test]
    fn slices_take_unsent_targets_and_later_targets_join_the_sent_side() {
        let mut slices = ResetSlices::new(10);
        for block in [3, 1, 4, 5, 9] {
            slices.target(block);
        }
        assert_eq!(sides(&slices), (vec![], vec![1, 3, 4, 5, 9]));
        assert_eq!(slices.next_slice(2).len(), 2);
        assert!(!slices.owed());
        slices.target(7);
        assert!(!slices.is_unsent(7), "its delta carries it");
        slices.untarget(3);
        slices.untarget(9);
        let (sent, unsent) = sides(&slices);
        assert_eq!(sent.len() + unsent.len(), 4);
        assert!(sent.contains(&7));
        let rest = slices.next_slice(256).to_vec();
        assert_eq!(rest.len(), unsent.len());
        assert_eq!(slices.unsent(), 0);

        let again = slices.owe_again().len();
        assert_eq!(again, 4);
        assert!(slices.owed() && slices.unsent() == 4);
    }
}
