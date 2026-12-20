//! The controller's target reset: which targets a new generation's renderer
//! has heard, and which it has yet to, by class.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//!
//! A new generation's renderer knows no target. The controller tells it its
//! targets in counted slices (`target_slice.rs`): the first batch carries
//! the first slice as its target reset, and later batches carry the next
//! slices as deltas against it. The sent targets are a swap-remove list;
//! the unsent ones sit in one ordered set per class, so a slice takes the
//! next unsent ones in class-then-block order without walking every target.
//! A block targeted after the reset began joins the sent side, its delta
//! queued like any other; an unsent block's target changes ride its slice,
//! and a class change moves it between the unsent sets.

use std::collections::BTreeSet;

use postretro_level_loader::LightmapBlockClass;

/// Where a block stands in the current reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Untargeted,
    /// Sent, at this index of the sent list.
    Sent(u32),
    Unsent,
}

#[derive(Debug)]
pub(super) struct ResetSlices {
    /// Targeted blocks the renderer has heard of in this reset.
    sent: Vec<u32>,
    side: Vec<Side>,
    /// Each targeted block's class: which unsent set holds it, and which it
    /// returns to should the reset be owed again.
    class: Vec<LightmapBlockClass>,
    /// Unsent targeted blocks, one set per class in class order.
    unsent: [BTreeSet<u32>; 3],
    /// The next batch starts a reset: the renderer knows no target.
    owed: bool,
}

impl ResetSlices {
    /// A new controller owes its renderer a reset.
    pub(super) fn new(blocks: usize) -> Self {
        Self {
            sent: Vec::new(),
            side: vec![Side::Untargeted; blocks],
            class: vec![LightmapBlockClass::Band; blocks],
            unsent: Default::default(),
            owed: true,
        }
    }

    pub(super) fn owed(&self) -> bool {
        self.owed
    }

    /// Targeted, and its target not yet sent in the current reset: no delta
    /// carries it, and its pair waits for its slice.
    pub(super) fn is_unsent(&self, block: u32) -> bool {
        self.side[block as usize] == Side::Unsent
    }

    /// Targeted blocks whose targets the renderer has yet to hear.
    #[cfg(test)]
    pub(super) fn unsent(&self) -> usize {
        self.unsent.iter().map(BTreeSet::len).sum()
    }

    /// The unsent blocks in slice order: class, then block id.
    pub(super) fn unsent_in_order(&self) -> impl Iterator<Item = (LightmapBlockClass, u32)> + '_ {
        [
            LightmapBlockClass::Mandatory,
            LightmapBlockClass::Visible,
            LightmapBlockClass::Band,
        ]
        .into_iter()
        .flat_map(|class| {
            self.unsent[class as usize]
                .iter()
                .map(move |&block| (class, block))
        })
    }

    /// `block` became targeted at `class`. Before a reset batch it waits for
    /// a slice; after, its delta carries it.
    pub(super) fn target(&mut self, block: u32, class: LightmapBlockClass) {
        debug_assert_eq!(self.side[block as usize], Side::Untargeted);
        self.class[block as usize] = class;
        if self.owed {
            self.insert_unsent(block);
        } else {
            self.push_sent(block);
        }
    }

    /// A targeted block's class changed: an unsent one moves to its new
    /// class's set.
    pub(super) fn reclass(&mut self, block: u32, class: LightmapBlockClass) {
        let unsent = self.is_unsent(block);
        if unsent {
            self.unsent[self.class[block as usize] as usize].remove(&block);
        }
        self.class[block as usize] = class;
        if unsent {
            self.unsent[class as usize].insert(block);
        }
    }

    /// `block` left every target.
    pub(super) fn untarget(&mut self, block: u32) {
        match self.side[block as usize] {
            Side::Untargeted => debug_assert!(false, "block {block} was not targeted"),
            Side::Sent(at) => {
                let at = at as usize;
                self.sent.swap_remove(at);
                if let Some(&moved) = self.sent.get(at) {
                    self.side[moved as usize] = Side::Sent(at as u32);
                }
            }
            Side::Unsent => {
                self.unsent[self.class[block as usize] as usize].remove(&block);
            }
        }
        self.side[block as usize] = Side::Untargeted;
    }

    /// The batch carrying `block`'s unsent target was built: it counts sent.
    pub(super) fn send(&mut self, block: u32) {
        debug_assert!(self.is_unsent(block), "block {block} is not unsent");
        self.unsent[self.class[block as usize] as usize].remove(&block);
        self.push_sent(block);
    }

    /// A batch was built: if a reset was owed, it carried it.
    pub(super) fn begin(&mut self) {
        self.owed = false;
    }

    /// The reset batch failed: the renderer is back where it stood, so a
    /// reset is owed again and every target counts unsent. Calls `each` with
    /// the blocks it had counted sent, whose sent targets go back to none.
    pub(super) fn owe_again(&mut self, mut each: impl FnMut(u32)) {
        for index in 0..self.sent.len() {
            let block = self.sent[index];
            self.insert_unsent(block);
            each(block);
        }
        self.sent.clear();
        self.owed = true;
    }

    fn insert_unsent(&mut self, block: u32) {
        self.side[block as usize] = Side::Unsent;
        self.unsent[self.class[block as usize] as usize].insert(block);
    }

    fn push_sent(&mut self, block: u32) {
        self.side[block as usize] = Side::Sent(self.sent.len() as u32);
        self.sent.push(block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LightmapBlockClass::{Band, Mandatory, Visible};

    fn sides(slices: &ResetSlices) -> (Vec<u32>, Vec<(LightmapBlockClass, u32)>) {
        for (at, &block) in slices.sent.iter().enumerate() {
            assert_eq!(slices.side[block as usize], Side::Sent(at as u32));
        }
        let mut sent = slices.sent.clone();
        sent.sort_unstable();
        (sent, slices.unsent_in_order().collect())
    }

    // Unsent targets wait by class; a class change moves an unsent block,
    // later targets join the sent side, and a failed reset owes every
    // target again in its class.
    #[test]
    fn unsent_targets_wait_by_class_and_later_targets_join_the_sent_side() {
        let mut slices = ResetSlices::new(10);
        for (block, class) in [
            (3, Band),
            (1, Visible),
            (4, Mandatory),
            (5, Band),
            (9, Mandatory),
        ] {
            slices.target(block, class);
        }
        assert_eq!(
            sides(&slices),
            (
                vec![],
                vec![
                    (Mandatory, 4),
                    (Mandatory, 9),
                    (Visible, 1),
                    (Band, 3),
                    (Band, 5)
                ]
            )
        );
        slices.begin();
        slices.send(4);
        slices.send(9);
        assert!(!slices.owed());
        slices.reclass(5, Mandatory);
        slices.reclass(9, Visible);
        slices.target(7, Band);
        assert!(!slices.is_unsent(7), "its delta carries it");
        slices.untarget(3);
        slices.untarget(4);
        assert_eq!(
            sides(&slices),
            (vec![7, 9], vec![(Mandatory, 5), (Visible, 1)])
        );

        let mut again = Vec::new();
        slices.owe_again(|block| again.push(block));
        again.sort_unstable();
        assert_eq!(again, vec![7, 9]);
        assert!(slices.owed() && slices.unsent() == 4);
        assert_eq!(
            sides(&slices).1,
            vec![(Mandatory, 5), (Visible, 1), (Visible, 9), (Band, 7)]
        );
    }
}
