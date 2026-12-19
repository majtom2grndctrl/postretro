// Freeing shelf allocator for lightmap cell blocks in pool layers.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// Shaped like the `etagere` crate's shelf allocator: each pool layer is a
// stack of horizontal shelves, each shelf a row of spans. Freeing merges
// neighbouring free spans, and a shelf left empty merges with empty
// neighbours, so space is reusable. The level compiler's residency dry run
// measured pool behaviour with this allocator; the renderer places blocks
// with the same one.

use std::sync::atomic::{AtomicBool, Ordering};

mod pool;

pub use pool::BlockPool;

/// An allocated rectangle. `owner` is unique per allocation for the pool's
/// lifetime, so a slot kept after its block was freed cannot free whatever
/// the allocator later placed at the same origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub owner: u64,
}

/// A free that names no live allocation: stale, doubled, or mis-sized; or
/// one its cancel flag stopped. Refused without touching the layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaleFree;

/// A restore whose rectangle is not wholly free space, or one its cancel
/// flag stopped. Refused without touching the pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoreConflict;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Owner {
    id: u64,
    /// Allocated height; a shelf can be taller than what it holds.
    height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    x: u32,
    width: u32,
    owner: Option<Owner>,
}

impl Span {
    fn used(&self) -> bool {
        self.owner.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shelf {
    y: u32,
    height: u32,
    /// Contiguous, ascending by `x`, covering the layer width.
    spans: Vec<Span>,
}

impl Shelf {
    fn is_empty(&self) -> bool {
        self.spans.len() == 1 && !self.spans[0].used()
    }

    /// First free span at least `width` wide.
    fn free_span(&self, width: u32, cancel: Option<&AtomicBool>) -> Result<Option<usize>, Stopped> {
        position_checked(&self.spans, cancel, |s| !s.used() && s.width >= width)
    }
}

/// The allocator's work on this thread: every layer, shelf and span a call
/// examined. Tests that bound a repack's allocator work, or the work between
/// two cancel checks, read it; production builds leave the feature off and
/// count nothing.
#[cfg(feature = "work-counters")]
pub mod work_counters {
    use std::cell::Cell;
    use std::sync::atomic::AtomicBool;

    thread_local! {
        static EXAMINED: Cell<u64> = const { Cell::new(0) };
        static ON_CANCEL_CHECK: Cell<Option<fn(&AtomicBool)>> = const { Cell::new(None) };
    }

    /// Layers, shelves and spans examined on this thread so far. A test
    /// reads it before and after the work it counts.
    pub fn read() -> u64 {
        EXAMINED.with(Cell::get)
    }

    pub(super) fn add() {
        EXAMINED.with(|examined| examined.set(examined.get() + 1));
    }

    /// Call `hook` at each cancel check this thread's allocator walks make,
    /// before the check reads the flag it is given: a test's cancel interval
    /// counts the check there, and may raise the flag. `None` removes it.
    pub fn on_cancel_check(hook: Option<fn(&AtomicBool)>) {
        ON_CANCEL_CHECK.with(|cell| cell.set(hook));
    }

    pub(super) fn cancel_checked(cancel: &AtomicBool) {
        if let Some(hook) = ON_CANCEL_CHECK.with(Cell::get) {
            hook(cancel);
        }
    }
}

#[inline(always)]
fn count_work() {
    #[cfg(feature = "work-counters")]
    work_counters::add();
}

/// A walk its cancel flag stopped, with nothing changed.
struct Stopped;

/// The check before each layer, shelf and span a walk examines. `cancel` is
/// a planning worker's request flag: a walk stops at the first check after
/// it is set, so the work between two checks stays one layer, shelf or span
/// however large the pool. The frame thread and the level compiler pass
/// `None`, which costs a branch.
#[inline(always)]
fn check(cancel: Option<&AtomicBool>) -> Result<(), Stopped> {
    let Some(cancel) = cancel else {
        return Ok(());
    };
    #[cfg(feature = "work-counters")]
    work_counters::cancel_checked(cancel);
    if cancel.load(Ordering::Acquire) {
        Err(Stopped)
    } else {
        Ok(())
    }
}

/// The first of `items` that `found` holds for, each examined behind a
/// cancel check.
fn position_checked<T>(
    items: &[T],
    cancel: Option<&AtomicBool>,
    found: impl Fn(&T) -> bool,
) -> Result<Option<usize>, Stopped> {
    for (index, item) in items.iter().enumerate() {
        check(cancel)?;
        count_work();
        if found(item) {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

/// One pool layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfLayer {
    width: u32,
    /// Contiguous, ascending by `y`, covering the layer height.
    shelves: Vec<Shelf>,
    allocations: usize,
}

impl ShelfLayer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            shelves: vec![Self::empty_shelf(0, height, width)],
            allocations: 0,
        }
    }

    fn empty_shelf(y: u32, height: u32, width: u32) -> Shelf {
        Shelf {
            y,
            height,
            spans: vec![Span {
                x: 0,
                width,
                owner: None,
            }],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.allocations == 0
    }

    /// Place `width × height` for `owner`, returning its top-left. Prefers
    /// an occupied shelf that wastes at most half the item's height, then
    /// splits the tightest empty shelf, then any occupied shelf that fits.
    /// Refuses a zero-width or zero-height request.
    pub fn allocate(&mut self, width: u32, height: u32, owner: u64) -> Option<(u32, u32)> {
        self.allocate_checked(width, height, owner, None)
            .ok()
            .flatten()
    }

    /// [`allocate`](Self::allocate), each shelf and span its walks examine
    /// behind a cancel check.
    fn allocate_checked(
        &mut self,
        width: u32,
        height: u32,
        owner: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<Option<(u32, u32)>, Stopped> {
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let mut chosen = self.occupied_fit(width, height, height / 2, cancel)?;
        if chosen.is_none() {
            chosen = self.empty_fit(width, height, cancel)?;
        }
        if chosen.is_none() {
            chosen = self.occupied_fit(width, height, u32::MAX, cancel)?;
        }
        let Some((shelf_index, span_index)) = chosen else {
            return Ok(None);
        };
        if self.shelves[shelf_index].is_empty() && self.shelves[shelf_index].height > height {
            let shelf = &mut self.shelves[shelf_index];
            let rest = Self::empty_shelf(shelf.y + height, shelf.height - height, self.width);
            shelf.height = height;
            self.shelves.insert(shelf_index + 1, rest);
        }
        let shelf = &mut self.shelves[shelf_index];
        let span = shelf.spans[span_index];
        shelf.spans[span_index] = Span {
            x: span.x,
            width,
            owner: Some(Owner { id: owner, height }),
        };
        if span.width > width {
            shelf.spans.insert(
                span_index + 1,
                Span {
                    x: span.x + width,
                    width: span.width - width,
                    owner: None,
                },
            );
        }
        self.allocations += 1;
        Ok(Some((span.x, shelf.y)))
    }

    /// The occupied shelf, at most `slack` taller than `height`, with a free
    /// span `width` wide: the shortest, then the lowest, and its first such
    /// span.
    fn occupied_fit(
        &self,
        width: u32,
        height: u32,
        slack: u32,
        cancel: Option<&AtomicBool>,
    ) -> Result<Option<(usize, usize)>, Stopped> {
        let mut best: Option<(u32, usize, usize)> = None;
        for (index, shelf) in self.shelves.iter().enumerate() {
            check(cancel)?;
            count_work();
            if shelf.is_empty() || shelf.height < height || shelf.height - height > slack {
                continue;
            }
            if let Some(span) = shelf.free_span(width, cancel)? {
                let fit = (shelf.height, index, span);
                if best.is_none_or(|best| fit < best) {
                    best = Some(fit);
                }
            }
        }
        Ok(best.map(|(_, shelf, span)| (shelf, span)))
    }

    /// The empty shelf `height` fits: the shortest, then the lowest.
    fn empty_fit(
        &self,
        width: u32,
        height: u32,
        cancel: Option<&AtomicBool>,
    ) -> Result<Option<(usize, usize)>, Stopped> {
        let mut best: Option<(u32, usize)> = None;
        for (index, shelf) in self.shelves.iter().enumerate() {
            check(cancel)?;
            count_work();
            if shelf.is_empty() && shelf.height >= height && self.width >= width {
                let fit = (shelf.height, index);
                if best.is_none_or(|best| fit < best) {
                    best = Some(fit);
                }
            }
        }
        Ok(best.map(|(_, shelf)| (shelf, 0)))
    }

    /// Free `owner`'s `width × height` allocation at `(x, y)`. Any mismatch
    /// (no such span, another owner, a different size) is refused.
    pub fn free(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        owner: u64,
    ) -> Result<(), StaleFree> {
        self.free_checked(x, y, width, height, owner, None)
    }

    /// [`free`](Self::free), each shelf and span its lookups examine behind
    /// a cancel check. The lookups change nothing, so a stopped free leaves
    /// the layer as it was.
    fn free_checked(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        owner: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<(), StaleFree> {
        let shelf_index = position_checked(&self.shelves, cancel, |s| s.y == y)
            .map_err(|Stopped| StaleFree)?
            .ok_or(StaleFree)?;
        let shelf = &mut self.shelves[shelf_index];
        let expected = Some(Owner { id: owner, height });
        let mut span_index = position_checked(&shelf.spans, cancel, |s| {
            s.x == x && s.width == width && s.owner == expected
        })
        .map_err(|Stopped| StaleFree)?
        .ok_or(StaleFree)?;
        shelf.spans[span_index].owner = None;
        self.allocations -= 1;
        if span_index + 1 < shelf.spans.len() && !shelf.spans[span_index + 1].used() {
            let next = shelf.spans.remove(span_index + 1);
            shelf.spans[span_index].width += next.width;
        }
        if span_index > 0 && !shelf.spans[span_index - 1].used() {
            let this = shelf.spans.remove(span_index);
            span_index -= 1;
            shelf.spans[span_index].width += this.width;
        }
        if !shelf.is_empty() {
            return Ok(());
        }
        let mut index = shelf_index;
        if index + 1 < self.shelves.len() && self.shelves[index + 1].is_empty() {
            let next = self.shelves.remove(index + 1);
            self.shelves[index].height += next.height;
        }
        if index > 0 && self.shelves[index - 1].is_empty() {
            let this = self.shelves.remove(index);
            index -= 1;
            self.shelves[index].height += this.height;
        }
        Ok(())
    }

    /// The shelf a restore of `width × height` at `(x, y)` lands on, and on
    /// an occupied shelf the free span holding the rect, with every check a
    /// restore makes and nothing touched. Each shelf and span it examines
    /// sits behind a cancel check; a stopped lookup refuses the restore.
    fn restorable_shelf(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        cancel: Option<&AtomicBool>,
    ) -> Result<(usize, Option<usize>), RestoreConflict> {
        if width == 0 || height == 0 || x.saturating_add(width) > self.width {
            return Err(RestoreConflict);
        }
        let index = position_checked(&self.shelves, cancel, |s| s.y <= y && y < s.y + s.height)
            .map_err(|Stopped| RestoreConflict)?
            .ok_or(RestoreConflict)?;
        let shelf = &self.shelves[index];
        if shelf.is_empty() {
            if y + height > shelf.y + shelf.height {
                return Err(RestoreConflict);
            }
            return Ok((index, None));
        }
        let span = position_checked(&shelf.spans, cancel, |s| {
            !s.used() && s.x <= x && x + width <= s.x + s.width
        })
        .map_err(|Stopped| RestoreConflict)?;
        let Some(span) = span.filter(|_| shelf.y == y) else {
            return Err(RestoreConflict);
        };
        if shelf.height < height {
            let short = height - shelf.height;
            self.shelves
                .get(index + 1)
                .filter(|next| next.is_empty() && next.height >= short)
                .ok_or(RestoreConflict)?;
        }
        Ok((index, Some(span)))
    }

    /// Re-occupy exactly `width × height` at `(x, y)` for `owner`: the
    /// inverse of [`Self::free`], for an undo journal replayed newest-first.
    /// An empty shelf splits so a shelf starts at `y`; an occupied shelf must
    /// start at `y`, and borrows height from an empty shelf below it when it
    /// is shorter than the block (the shelf the block once shared may have
    /// been rebuilt shorter by an earlier restore).
    pub fn restore(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        owner: u64,
    ) -> Result<(), RestoreConflict> {
        self.restore_checked(x, y, width, height, owner, None)
    }

    /// [`restore`](Self::restore), each shelf and span its lookup examines
    /// behind a cancel check. Only the lookup walks, before anything
    /// changes, so a stopped restore leaves the layer as it was.
    fn restore_checked(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        owner: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<(), RestoreConflict> {
        let (mut index, span_index) = self.restorable_shelf(x, y, width, height, cancel)?;
        if self.shelves[index].is_empty() {
            let (shelf_y, shelf_height) = (self.shelves[index].y, self.shelves[index].height);
            if y > shelf_y {
                self.shelves[index].height = y - shelf_y;
                let rest = Self::empty_shelf(y, shelf_y + shelf_height - y, self.width);
                self.shelves.insert(index + 1, rest);
                index += 1;
            }
            let shelf_height = self.shelves[index].height;
            if shelf_height > height {
                self.shelves[index].height = height;
                let rest = Self::empty_shelf(y + height, shelf_height - height, self.width);
                self.shelves.insert(index + 1, rest);
            }
        } else if self.shelves[index].height < height {
            let short = height - self.shelves[index].height;
            if self.shelves[index + 1].height == short {
                self.shelves.remove(index + 1);
            } else {
                let below = &mut self.shelves[index + 1];
                below.y += short;
                below.height -= short;
            }
            self.shelves[index].height = height;
        }
        let shelf = &mut self.shelves[index];
        // An occupied shelf keeps its spans through the height it borrows;
        // an empty one, split to start at `y`, is one free span.
        let span_index = span_index.unwrap_or(0);
        let span = shelf.spans[span_index];
        let mut at = span_index;
        if x > span.x {
            shelf.spans[at].width = x - span.x;
            at += 1;
            shelf.spans.insert(at, span);
        }
        shelf.spans[at] = Span {
            x,
            width,
            owner: Some(Owner { id: owner, height }),
        };
        let end = span.x + span.width;
        if x + width < end {
            shelf.spans.insert(
                at + 1,
                Span {
                    x: x + width,
                    width: end - x - width,
                    owner: None,
                },
            );
        }
        self.allocations += 1;
        Ok(())
    }
}
