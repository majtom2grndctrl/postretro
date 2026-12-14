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
            self.retally_in_the_way(block, from, false);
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
        self.retally_in_the_way(block, to, true);
        self.count_moved(block, from, Some(to));
        self.parked += u32::from(parked);
        self.s.hops.push(Hop {
            block,
            from,
            parked,
        });
    }

    /// Undo hops back to `mark`. No landing is in progress: a landing that
    /// fails ends before its build undoes it. A dropped request's order
    /// stops at the next hop and leaves the rest: it is discarded.
    pub(super) fn undo_to(&mut self, mark: usize) {
        debug_assert!(self.s.landing_on.is_none(), "an undo inside a landing");
        while self.s.hops.len() > mark {
            if self.stop() {
                return;
            }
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
            self.count_moved(hop.block, Some(now), hop.from);
            self.parked -= u32::from(hop.parked);
        }
    }

    /// `block` went from `from` to `to`, by a hop or its undo: the moved
    /// count follows it, a block with texels counted while it sits off its
    /// source. Constant work.
    fn count_moved(
        &mut self,
        block: u32,
        from: Option<BlockPlacement>,
        to: Option<BlockPlacement>,
    ) {
        let src = self.input.moves[block as usize].src;
        if src.is_some() {
            self.moved += u32::from(to != src);
            self.moved -= u32::from(from != src);
        }
    }

    fn leave(&mut self, block: u32, layer: u32) {
        let m = &self.input.moves[block as usize];
        let at = self.s.at[block as usize].expect("a block leaves a place");
        let occupants = &mut self.s.occupants[layer as usize];
        let was = self.s.occupant_at[block as usize] as usize;
        debug_assert_eq!(
            occupants[was], block,
            "a block sits in its layer's occupants"
        );
        occupants.swap_remove(was);
        if let Some(&moved) = occupants.get(was) {
            self.s.occupant_at[moved as usize] = was as u32;
        }
        self.s.used[layer as usize] -= texels(m);
        self.s.grid.leave(layer, block, at, m);
    }

    fn enter(&mut self, block: u32, at: BlockPlacement) {
        let m = &self.input.moves[block as usize];
        let occupants = &mut self.s.occupants[at.layer as usize];
        self.s.occupant_at[block as usize] = occupants.len() as u32;
        occupants.push(block);
        self.s.used[at.layer as usize] += texels(m);
        self.s.at[block as usize] = Some(at);
        self.s.grid.enter(at.layer, block, at, m);
    }
}
