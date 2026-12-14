// Copy order: parking blocks in free space, and clearing a layer for the next target layer.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::cmp::Reverse;

use super::super::super::BlockPlacement;
use super::grid::Row;
use super::{LAYERS_TRIED_FOR_CLEARING, Order, texels};

impl Order<'_> {
    /// Keep a layer empty for the next target layer, if one can clear. A
    /// spent budget clears nothing, and tries no further layer once a try
    /// spends it; the next target layer then lands only where nothing is in
    /// its way.
    pub(super) fn clear_a_layer(&mut self) {
        if self.s.todo.is_empty() || self.work_left == 0 {
            return;
        }
        let mut ranked = std::mem::take(&mut self.s.ranked);
        ranked.clear();
        ranked.extend(
            (0..=self.input.layers)
                .filter(|&layer| self.s.open[layer as usize])
                .map(|layer| (self.s.used[layer as usize], Reverse(0), layer)),
        );
        if ranked.iter().any(|&(used, _, _)| used == 0) {
            self.s.ranked = ranked;
            return;
        }
        ranked.sort_unstable();
        ranked.truncate(LAYERS_TRIED_FOR_CLEARING);
        for &(_, _, layer) in &ranked {
            if self.work_left == 0 || self.stop() {
                break;
            }
            let mark = self.s.hops.len();
            let mut clearing = std::mem::take(&mut self.s.clearing);
            clearing.clear();
            clearing.extend_from_slice(&self.s.occupants[layer as usize]);
            let cleared = self.park_all(&mut clearing, layer);
            self.s.clearing = clearing;
            if cleared {
                break;
            }
            self.undo_to(mark);
        }
        self.s.ranked = ranked;
    }

    /// Park `blocks`, all in `layer`, largest first: a small block fits the
    /// holes a large one leaves behind, and not the other way round.
    pub(super) fn park_all(&mut self, blocks: &mut [u32], layer: u32) -> bool {
        let moves = self.input.moves;
        blocks.sort_unstable_by_key(|&block| (Reverse(texels(&moves[block as usize])), block));
        blocks.iter().all(|&block| self.park(block, layer))
    }

    /// Hop `block` out of `from` into the fullest layer with a hole for it:
    /// the emptier layers keep their room in one piece.
    fn park(&mut self, block: u32, from: u32) -> bool {
        let mut fullest = std::mem::take(&mut self.s.fullest);
        fullest.clear();
        fullest.extend(
            (0..=self.input.layers)
                .filter(|&layer| layer != from)
                .map(|layer| (Reverse(self.s.used[layer as usize]), layer)),
        );
        fullest.sort_unstable();
        let mut spot = None;
        for &(_, layer) in &fullest {
            if self.stop() {
                break;
            }
            spot = self.free_spot(block, layer);
            if spot.is_some() {
                break;
            }
        }
        self.s.fullest = fullest;
        match spot {
            Some(spot) => {
                self.hop(block, spot, true);
                true
            }
            None => false,
        }
    }

    /// Topmost, then leftmost, free place for `block` in `layer`. A free rect
    /// slides up until it touches something, so the top and the far edges of
    /// what is in the layer hold every row worth testing, and they stay aligned
    /// because every edge in the pool is. The search is charged its candidate
    /// rows squared, the cost it was tuned on, whatever the grid spends.
    fn free_spot(&mut self, block: u32, layer: u32) -> Option<BlockPlacement> {
        #[cfg(test)]
        super::count_work(1);
        let m = self.input.moves[block as usize];
        let edge = self.input.edge;
        if self.s.used[layer as usize] + texels(&m) > u64::from(edge) * u64::from(edge) {
            return None;
        }
        let rows = self.s.grid.rows(layer);
        self.work_left = self.work_left.saturating_sub(rows.pow(2));
        for candidate in 0..rows {
            if self.stop() {
                return None;
            }
            match self
                .s
                .grid
                .try_row(layer, candidate, m.width, m.height, edge)
            {
                Row::Fits(x, y) => return Some(BlockPlacement { layer, x, y }),
                Row::Full => {}
                Row::End => return None,
            }
        }
        None
    }
}
