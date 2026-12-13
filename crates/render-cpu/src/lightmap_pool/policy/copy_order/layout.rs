// Copy order: the simulated layout, moved one hop at a time and undone to a mark.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use super::super::super::BlockPlacement;
use super::super::plan::PoolCopy;
use super::{Hop, Order, texels};

impl Order<'_> {
    pub(super) fn hop(&mut self, block: u32, to: BlockPlacement, parked: bool) {
        let m = self.input.moves[block as usize];
        let from = self.s.at[block as usize];
        if let Some(from) = from {
            debug_assert_ne!(from.layer, to.layer, "a copy within one subresource");
            self.leave(block, from.layer);
        }
        // A block with no texels yet takes its place without a copy.
        if let (Some(from), true) = (from, m.src.is_some()) {
            self.copies.push(PoolCopy {
                src: from,
                dst: to,
                width: m.width,
                height: m.height,
            });
        }
        self.enter(block, to);
        self.s.hops.push(Hop {
            block,
            from,
            parked,
        });
    }

    pub(super) fn undo_to(&mut self, mark: usize) {
        while self.s.hops.len() > mark {
            let hop = self.s.hops.pop().expect("above the mark");
            let now = self.s.at[hop.block as usize].expect("a hop left a place");
            self.leave(hop.block, now.layer);
            if self.input.moves[hop.block as usize].src.is_some() {
                self.copies.pop();
            }
            match hop.from {
                Some(from) => self.enter(hop.block, from),
                None => self.s.at[hop.block as usize] = None,
            }
        }
    }

    fn leave(&mut self, block: u32, layer: u32) {
        let occupants = &mut self.s.occupants[layer as usize];
        let was = occupants
            .iter()
            .position(|&other| other == block)
            .expect("a block sits in its layer's occupants");
        occupants.swap_remove(was);
        self.s.used[layer as usize] -= texels(&self.input.moves[block as usize]);
    }

    fn enter(&mut self, block: u32, at: BlockPlacement) {
        self.s.occupants[at.layer as usize].push(block);
        self.s.used[at.layer as usize] += texels(&self.input.moves[block as usize]);
        self.s.at[block as usize] = Some(at);
    }
}
