// Per-item values a from-empty reset empties in constant work: each value counts only under the epoch it was written in.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// A reset bumps the epoch, and every value written before reads as the
// store's empty value from then on: no walk of the items. A reset that runs
// in place keeps the value and stamp each first write of its drain
// overwrote, so the drain's abort puts them back; the next drain lets the log
// go.

// Per-item fills this thread made: a store built, which writes every item.
// The proof that no reset builds one counts them.
#[cfg(test)]
thread_local!(static FILLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub(super) fn fills() -> u64 {
    FILLS.with(std::cell::Cell::get)
}

#[cfg_attr(not(test), allow(unused_variables))]
pub(super) fn count_fill(items: usize) {
    #[cfg(test)]
    FILLS.with(|fills| fills.set(fills.get() + items as u64));
}

#[derive(Debug)]
pub(super) struct Gated<T: Copy> {
    /// Each item's stamp and value.
    cells: Vec<(u32, T)>,
    empty: T,
    epoch: u32,
    /// Since an in-place reset, until the next drain: each cell its first
    /// write overwrote, with the stamp and value it held.
    log: Vec<(u32, u32, T)>,
    logging: bool,
}

// A copy (the planning worker's) keeps the values, never a reset's log.
impl<T: Copy> Clone for Gated<T> {
    fn clone(&self) -> Self {
        Self {
            cells: self.cells.clone(),
            empty: self.empty,
            epoch: self.epoch,
            log: Vec::new(),
            logging: false,
        }
    }
}

impl<T: Copy> Gated<T> {
    pub(super) fn new(items: usize, empty: T) -> Self {
        count_fill(items);
        Self {
            cells: vec![(0, empty); items],
            empty,
            epoch: 0,
            log: Vec::new(),
            logging: false,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.cells.len()
    }

    #[inline]
    pub(super) fn get(&self, item: usize) -> T {
        let (stamp, value) = self.cells[item];
        if stamp == self.epoch {
            value
        } else {
            self.empty
        }
    }

    #[inline]
    pub(super) fn set(&mut self, item: usize, value: T) {
        let cell = &mut self.cells[item];
        if cell.0 != self.epoch {
            if self.logging {
                self.log.push((item as u32, cell.0, cell.1));
            }
            cell.0 = self.epoch;
        }
        cell.1 = value;
    }

    /// Change `item`'s value in place.
    #[inline]
    pub(super) fn update(&mut self, item: usize, change: impl FnOnce(&mut T)) {
        let mut value = self.get(item);
        change(&mut value);
        self.set(item, value);
    }

    /// Every item empty, in constant work. `in_place` keeps what the drain
    /// overwrites, for [`undo_reset`](Self::undo_reset).
    pub(super) fn reset(&mut self, in_place: bool) {
        self.log.clear();
        self.epoch += 1;
        self.logging = in_place;
    }

    /// Undo of an in-place [`reset`](Self::reset), once every later write
    /// of the drain is undone: each overwritten cell back, newest first.
    /// Work: the cells the drain wrote.
    pub(super) fn undo_reset(&mut self) {
        debug_assert!(self.logging, "only an in-place reset undoes");
        while let Some((item, stamp, value)) = self.log.pop() {
            self.cells[item as usize] = (stamp, value);
        }
        self.epoch -= 1;
        self.logging = false;
    }

    /// The drain after a reset committed: its log goes.
    pub(super) fn settle(&mut self) {
        self.log.clear();
        self.logging = false;
    }

    /// Every item's value, for a test's comparison.
    #[cfg(test)]
    pub(super) fn to_vec(&self) -> Vec<T> {
        (0..self.cells.len()).map(|item| self.get(item)).collect()
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.cells.capacity()
    }
}
