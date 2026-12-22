// Copy order's spatial index: block ids per coarse cell, and occupancy per aligned row of texels.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// Selection, ranking and clearing ask which blocks lie on a rect: the cells
// answer from the blocks near it, never the layer's whole list. A cell is
// about the median block's shorter side, so a query reads a few blocks
// however full the layer is. Free-space search asks where a block fits: each
// candidate row is answered from occupancy bits, a word per 64 aligned texels
// across, however many blocks cross it. Every hop updates both, and both are
// rebuilt from the input at the start of each build order, a block and then a
// layer at a time.

use super::super::super::BlockPlacement;
use super::BlockMove;

/// Most cells along a layer's side. Past it, cells grow: a pool of tiny
/// blocks still clears a bounded index per build order.
const MAX_CELLS_PER_SIDE: u32 = 64;

#[derive(Debug, Default)]
pub(super) struct Grid {
    /// A cell's side is `1 << shift` texels.
    shift: u32,
    cells_per_side: usize,
    /// Block ids per cell of each array layer, where the blocks sit now.
    occupants: Vec<Vec<u32>>,
    /// Block ids per cell of each target layer, at their target rects.
    targets: Vec<Vec<u32>>,
    /// The query that last found each block, so a block over several cells
    /// is found once.
    seen: Vec<u32>,
    query: u32,
    /// Texels per occupancy bit along each side: every place and extent in
    /// the input is a multiple of it, so bits describe the layout exactly.
    unit: u32,
    /// Occupancy bit rows per layer, and words per bit row.
    lines: usize,
    line_words: usize,
    /// Occupancy: `[array layer][bit row][word]`, a set bit held.
    bits: Vec<u64>,
    /// Bottom edges of each array layer's blocks, ascending and distinct,
    /// with how many blocks end there: with 0, the rows a free place can
    /// start on.
    bottoms: Vec<Vec<(u32, u32)>>,
    /// One band's occupancy, then the places a block fits in it.
    band: Vec<u64>,
    fits: Vec<u64>,
    /// Blocks measured so far, by their shorter side's highest set bit: the
    /// median's bit sizes the cells.
    side_bits: [u32; 32],
    measured: usize,
}

/// Where a free-space search's candidate row left it.
pub(super) enum Row {
    /// The block fits here, the leftmost place on the row.
    Fits(u32, u32),
    /// It fits nowhere on the row; try the next.
    Full,
    /// No row from here down holds it.
    End,
}

impl Grid {
    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 7] {
        [
            self.occupants.capacity(),
            self.targets.capacity(),
            self.seen.capacity(),
            self.bits.capacity(),
            self.bottoms.capacity(),
            self.band.capacity(),
            self.fits.capacity(),
        ]
    }

    /// Begin rebuilding the index for a new input: [`measure`](Self::measure)
    /// each block, then [`size`](Self::size) the index, then empty it a layer
    /// at a time ([`clear_cells`](Self::clear_cells),
    /// [`clear_rows`](Self::clear_rows),
    /// [`clear_targets`](Self::clear_targets)). Each step is a bounded piece
    /// of work, so a dropped request's order can stop between them.
    pub(super) fn start_reset(&mut self, edge: u32) {
        self.unit = edge;
        self.side_bits = [0; 32];
        self.measured = 0;
        self.seen.clear();
    }

    /// Take one block of the input into the occupancy unit and the cell
    /// size. Work: one block.
    pub(super) fn measure(&mut self, m: &BlockMove) {
        debug_assert!(m.width > 0 && m.height > 0, "a block with no texels: {m:?}");
        let mut unit = self.unit;
        for at in m.src.iter().chain([&m.dst]) {
            unit = gcd(gcd(unit, at.x), at.y);
        }
        self.unit = gcd(gcd(unit, m.width), m.height);
        let side = m.width.min(m.height).max(1);
        self.side_bits[(31 - side.leading_zeros()) as usize] += 1;
        self.measured += 1;
        self.seen.push(0);
        #[cfg(test)]
        super::count_work(2);
    }

    /// Size the index for the measured blocks over `edge`² layers. Work:
    /// one band's words, which the edge bounds, not the input.
    ///
    /// A cell's side is the median block's shorter side, rounded down to a
    /// power of two, so a query reads a few blocks for most blocks whatever
    /// the mix: a mean over the area lets a few large blocks size the cells
    /// for a pool of small ones. Counting sides by their highest bit finds
    /// that power of two exactly, with no sort. At most
    /// [`MAX_CELLS_PER_SIDE`] cells span a side.
    pub(super) fn size(&mut self, edge: u32) {
        let unit = self.unit.max(1);
        let median = self.measured / 2;
        let mut below = 0;
        let mut shift = 0;
        for (bit, &count) in self.side_bits.iter().enumerate() {
            below += count as usize;
            if below > median {
                shift = bit as u32;
                break;
            }
        }
        while edge.div_ceil(1 << shift) > MAX_CELLS_PER_SIDE {
            shift += 1;
        }
        self.shift = shift;
        self.cells_per_side = edge.div_ceil(1 << shift) as usize;
        self.query = 0;
        self.unit = unit;
        self.lines = (edge / unit) as usize;
        self.line_words = self.lines.div_ceil(64);
        self.band.clear();
        self.band.resize(self.line_words, 0);
        self.fits.clear();
        self.fits.resize(self.line_words, 0);
    }

    /// Empty array layer `layer`'s cells, growing the index to hold them.
    /// Work: a layer's cells.
    pub(super) fn clear_cells(&mut self, layer: u32) {
        let plane = self.cells_per_side.pow(2);
        let first = layer as usize * plane;
        if self.occupants.len() < first + plane {
            self.occupants.resize_with(first + plane, Vec::new);
        }
        self.occupants[first..first + plane]
            .iter_mut()
            .for_each(Vec::clear);
        #[cfg(test)]
        super::count_work_by(2, plane as u64);
    }

    /// Empty array layer `layer`'s occupancy and bottom edges, growing the
    /// index to hold them. Work: a layer's occupancy words.
    pub(super) fn clear_rows(&mut self, layer: u32) {
        let words = self.lines * self.line_words;
        let first = layer as usize * words;
        if self.bits.len() < first + words {
            self.bits.resize(first + words, 0);
        }
        self.bits[first..first + words].fill(0);
        if self.bottoms.len() <= layer as usize {
            self.bottoms.resize_with(layer as usize + 1, Vec::new);
        }
        self.bottoms[layer as usize].clear();
        #[cfg(test)]
        super::count_work_by(2, words as u64);
    }

    /// Empty target layer `target`'s cells, growing the index to hold them.
    /// Work: a layer's cells.
    pub(super) fn clear_targets(&mut self, target: u32) {
        let plane = self.cells_per_side.pow(2);
        let first = target as usize * plane;
        if self.targets.len() < first + plane {
            self.targets.resize_with(first + plane, Vec::new);
        }
        self.targets[first..first + plane]
            .iter_mut()
            .for_each(Vec::clear);
        #[cfg(test)]
        super::count_work_by(2, plane as u64);
    }

    /// `block`, of `m`'s extent, now sits at `at` in array layer `layer`.
    pub(super) fn enter(&mut self, layer: u32, block: u32, at: BlockPlacement, m: &BlockMove) {
        let plane = layer as usize * self.cells_per_side.pow(2);
        for cell in self.cells(at, m) {
            self.occupants[plane + cell].push(block);
        }
        self.paint(layer, at, m, true);
        let bottoms = &mut self.bottoms[layer as usize];
        let bottom = at.y + m.height;
        match bottoms.binary_search_by_key(&bottom, |&(y, _)| y) {
            Ok(found) => bottoms[found].1 += 1,
            Err(insert) => bottoms.insert(insert, (bottom, 1)),
        }
    }

    /// `block` leaves `at` in array layer `layer`.
    pub(super) fn leave(&mut self, layer: u32, block: u32, at: BlockPlacement, m: &BlockMove) {
        let plane = layer as usize * self.cells_per_side.pow(2);
        for cell in self.cells(at, m) {
            let occupants = &mut self.occupants[plane + cell];
            #[cfg(test)]
            super::count_work_by(2, occupants.len() as u64);
            let was = occupants
                .iter()
                .position(|&other| other == block)
                .expect("a block sits in every cell it covers");
            occupants.swap_remove(was);
        }
        self.paint(layer, at, m, false);
        let bottoms = &mut self.bottoms[layer as usize];
        let found = bottoms
            .binary_search_by_key(&(at.y + m.height), |&(y, _)| y)
            .expect("a block's bottom edge is counted");
        bottoms[found].1 -= 1;
        if bottoms[found].1 == 0 {
            bottoms.remove(found);
        }
    }

    /// `block`'s target rect, in target layer `dst.layer`.
    pub(super) fn add_target(&mut self, block: u32, m: &BlockMove) {
        let plane = m.dst.layer as usize * self.cells_per_side.pow(2);
        for cell in self.cells(m.dst, m) {
            self.targets[plane + cell].push(block);
        }
    }

    /// Into `found`, once each, the blocks in array layer `layer` whose cells
    /// meet a rect of `m`'s extent at `at`: every block that could overlap
    /// it, and some that do not.
    pub(super) fn occupants_near(
        &mut self,
        layer: u32,
        at: BlockPlacement,
        m: &BlockMove,
        found: &mut Vec<u32>,
    ) {
        self.near(false, layer, at, m, found);
    }

    /// The same, for target rects in target layer `target`.
    pub(super) fn targets_near(
        &mut self,
        target: u32,
        at: BlockPlacement,
        m: &BlockMove,
        found: &mut Vec<u32>,
    ) {
        self.near(true, target, at, m, found);
    }

    fn near(
        &mut self,
        targets: bool,
        plane: u32,
        at: BlockPlacement,
        m: &BlockMove,
        found: &mut Vec<u32>,
    ) {
        found.clear();
        if self.query == u32::MAX {
            self.seen.fill(0);
            self.query = 0;
        }
        self.query += 1;
        let base = plane as usize * self.cells_per_side.pow(2);
        let lists = if targets {
            &self.targets
        } else {
            &self.occupants
        };
        for cell in self.cells(at, m) {
            let list = &lists[base + cell];
            #[cfg(test)]
            super::count_work_by(2, list.len() as u64);
            for &block in list {
                if self.seen[block as usize] != self.query {
                    self.seen[block as usize] = self.query;
                    found.push(block);
                }
            }
        }
    }

    /// Cell indices, within a layer, that a rect of `m`'s extent at `at` meets.
    fn cells(&self, at: BlockPlacement, m: &BlockMove) -> impl Iterator<Item = usize> + use<> {
        let (shift, side) = (self.shift, self.cells_per_side);
        let (x0, x1) = (at.x >> shift, (at.x + m.width - 1) >> shift);
        let (y0, y1) = (at.y >> shift, (at.y + m.height - 1) >> shift);
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| y as usize * side + x as usize))
    }

    /// Distinct rows a free-space search in `layer` starts from: 0 and each
    /// bottom edge.
    pub(super) fn rows(&self, layer: u32) -> usize {
        1 + self.bottoms[layer as usize].len()
    }

    /// Candidate row `candidate` of a free-space search in `layer` for a
    /// `width`×`height` rect: row 0, then each bottom edge in turn. The first
    /// row with a place where the rect meets no block holds the topmost, then
    /// leftmost, such place, at the leftmost place on it. The caller walks
    /// the rows, checking its cancel flag between them.
    pub(super) fn try_row(
        &mut self,
        layer: u32,
        candidate: usize,
        width: u32,
        height: u32,
        edge: u32,
    ) -> Row {
        let y = match candidate {
            0 => 0,
            _ => self.bottoms[layer as usize][candidate - 1].0,
        };
        if y + height > edge {
            return Row::End;
        }
        #[cfg(test)]
        super::count_work(3);
        match self.leftmost_fit(layer, y, width, height) {
            Some(x) => Row::Fits(x, y),
            None => Row::Full,
        }
    }

    /// Leftmost `x` where a `width`×`height` rect at row `y` of `layer` meets
    /// no block and stays inside the layer.
    fn leftmost_fit(&mut self, layer: u32, y: u32, width: u32, height: u32) -> Option<u32> {
        let unit = self.unit;
        let words = self.line_words;
        let first = (layer as usize * self.lines + (y / unit) as usize) * words;
        let lines = (height / unit) as usize;
        self.band.fill(0);
        for line in self.bits[first..first + lines * words].chunks_exact(words) {
            for (band, &word) in self.band.iter_mut().zip(line) {
                *band |= word;
            }
        }
        // Free bits; those past the layer's edge count as held.
        for (fit, &band) in self.fits.iter_mut().zip(&self.band) {
            *fit = !band;
        }
        let tail = self.lines % 64;
        if tail != 0 {
            self.fits[words - 1] &= (1u64 << tail) - 1;
        }
        // A bit stays set where `run` free bits start; doubling `run` each
        // step until it reaches the block's width.
        let wide = (width / unit) as usize;
        let mut run = 1;
        while run < wide {
            let by = run.min(wide - run);
            shift_and(&mut self.fits, by);
            run += by;
            #[cfg(test)]
            super::count_work_by(2, words as u64);
        }
        #[cfg(test)]
        super::count_work_by(2, (lines + 1) as u64 * words as u64);
        let (word, &fit) = self.fits.iter().enumerate().find(|&(_, &fit)| fit != 0)?;
        Some((word as u32 * 64 + fit.trailing_zeros()) * unit)
    }

    /// Set or clear the occupancy bits a rect of `m`'s extent at `at` covers.
    fn paint(&mut self, layer: u32, at: BlockPlacement, m: &BlockMove, held: bool) {
        let unit = self.unit;
        let words = self.line_words;
        let (start, end) = ((at.x / unit) as usize, ((at.x + m.width) / unit) as usize);
        let first_line = layer as usize * self.lines + (at.y / unit) as usize;
        let lines = (m.height / unit) as usize;
        for line in first_line..first_line + lines {
            let row = &mut self.bits[line * words..(line + 1) * words];
            for (word, bits) in row
                .iter_mut()
                .enumerate()
                .take(end.div_ceil(64))
                .skip(start / 64)
            {
                let low = start.max(word * 64) - word * 64;
                let high = end.min(word * 64 + 64) - word * 64;
                let mask = if high - low == 64 {
                    u64::MAX
                } else {
                    ((1u64 << (high - low)) - 1) << low
                };
                debug_assert_eq!(
                    *bits & mask,
                    if held { 0 } else { mask },
                    "occupancy out of step"
                );
                if held {
                    *bits |= mask;
                } else {
                    *bits &= !mask;
                }
            }
            #[cfg(test)]
            super::count_work_by(2, (end.div_ceil(64) - start / 64) as u64);
        }
    }
}

/// `bits[p] &= bits[p + by]` for every bit `p`, bits past the end read clear.
fn shift_and(bits: &mut [u64], by: usize) {
    let (words, offset) = (by / 64, by % 64);
    for at in 0..bits.len() {
        let low = bits.get(at + words).copied().unwrap_or(0);
        let shifted = if offset == 0 {
            low
        } else {
            let high = bits.get(at + words + 1).copied().unwrap_or(0);
            (low >> offset) | (high << (64 - offset))
        };
        bits[at] &= shifted;
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
