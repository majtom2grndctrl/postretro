// Freeing shelf allocator for lightmap cell blocks in pool layers.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// Shaped like the `etagere` crate's shelf allocator: each pool layer is a
// stack of horizontal shelves, each shelf a row of spans. Freeing merges
// neighbouring free spans, and a shelf left empty merges with empty
// neighbours, so space is reusable. The level compiler's residency dry run
// measured pool behaviour with this allocator; the renderer places blocks
// with the same one.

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

/// A free that names no live allocation: stale, doubled, or mis-sized.
/// Refused without touching the layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaleFree;

/// A restore whose rectangle is not wholly free space. Refused without
/// touching the layer.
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
    fn free_span(&self, width: u32) -> Option<usize> {
        self.spans
            .iter()
            .inspect(|_| count_work())
            .position(|s| !s.used() && s.width >= width)
    }
}

/// The allocator's work on this thread: every shelf and span a call examined.
/// Tests that bound a repack's allocator work read it; production builds
/// leave the feature off and count nothing.
#[cfg(feature = "work-counters")]
pub mod work_counters {
    use std::cell::Cell;

    thread_local!(static EXAMINED: Cell<u64> = const { Cell::new(0) });

    /// Shelves and spans examined on this thread since the last take.
    pub fn take() -> u64 {
        EXAMINED.with(Cell::take)
    }

    pub fn read() -> u64 {
        EXAMINED.with(Cell::get)
    }

    pub(super) fn add() {
        EXAMINED.with(|examined| examined.set(examined.get() + 1));
    }
}

#[inline(always)]
fn count_work() {
    #[cfg(feature = "work-counters")]
    work_counters::add();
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
        if width == 0 || height == 0 {
            return None;
        }
        let occupied = |slack: u32| {
            self.shelves
                .iter()
                .inspect(|_| count_work())
                .enumerate()
                .filter(|(_, s)| !s.is_empty() && s.height >= height && s.height - height <= slack)
                .filter_map(|(i, s)| s.free_span(width).map(|span| (s.height, i, span)))
                .min()
        };
        let chosen = occupied(height / 2)
            .map(|(_, shelf, span)| (shelf, span))
            .or_else(|| {
                self.shelves
                    .iter()
                    .inspect(|_| count_work())
                    .enumerate()
                    .filter(|(_, s)| s.is_empty() && s.height >= height && self.width >= width)
                    .min_by_key(|(i, s)| (s.height, *i))
                    .map(|(i, _)| (i, 0))
            })
            .or_else(|| occupied(u32::MAX).map(|(_, shelf, span)| (shelf, span)))?;
        let (shelf_index, span_index) = chosen;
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
        Some((span.x, shelf.y))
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
        let shelf_index = self
            .shelves
            .iter()
            .inspect(|_| count_work())
            .position(|s| s.y == y)
            .ok_or(StaleFree)?;
        let shelf = &mut self.shelves[shelf_index];
        let expected = Some(Owner { id: owner, height });
        let mut span_index = shelf
            .spans
            .iter()
            .inspect(|_| count_work())
            .position(|s| s.x == x && s.width == width && s.owner == expected)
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

    /// The shelf a restore of `width × height` at `(x, y)` lands on, with
    /// every check a restore makes and nothing touched.
    fn restorable_shelf(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<usize, RestoreConflict> {
        if width == 0 || height == 0 || x.saturating_add(width) > self.width {
            return Err(RestoreConflict);
        }
        let index = self
            .shelves
            .iter()
            .inspect(|_| count_work())
            .position(|s| s.y <= y && y < s.y + s.height)
            .ok_or(RestoreConflict)?;
        let shelf = &self.shelves[index];
        if shelf.is_empty() {
            if y + height > shelf.y + shelf.height {
                return Err(RestoreConflict);
            }
            return Ok(index);
        }
        let span_free = shelf
            .spans
            .iter()
            .inspect(|_| count_work())
            .any(|s| !s.used() && s.x <= x && x + width <= s.x + s.width);
        if shelf.y != y || !span_free {
            return Err(RestoreConflict);
        }
        if shelf.height < height {
            let short = height - shelf.height;
            self.shelves
                .get(index + 1)
                .filter(|next| next.is_empty() && next.height >= short)
                .ok_or(RestoreConflict)?;
        }
        Ok(index)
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
        let mut index = self.restorable_shelf(x, y, width, height)?;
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
        let span_index = shelf
            .spans
            .iter()
            .inspect(|_| count_work())
            .position(|s| !s.used() && s.x <= x && x + width <= s.x + s.width)
            .expect("checked above: the rect lies in one free span");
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

/// Square pool layers, optionally capped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockPool {
    edge: u32,
    layers: Vec<ShelfLayer>,
    max_layers: Option<usize>,
    /// Never reset, `clear` included, so no slot outlives its owner id.
    next_owner: u64,
}

impl BlockPool {
    pub fn new(edge: u32, max_layers: Option<usize>) -> Self {
        Self {
            edge,
            layers: Vec::new(),
            max_layers,
            next_owner: 0,
        }
    }

    /// An empty pool of this one's edge, cap and layer count whose owner ids
    /// continue from this one's, so a layout built in it can replace this
    /// pool with no owner id shared between them. Equal to this pool once
    /// every allocation in it is freed.
    pub fn emptied(&self) -> Self {
        Self {
            edge: self.edge,
            layers: vec![ShelfLayer::new(self.edge, self.edge); self.layers.len()],
            max_layers: self.max_layers,
            next_owner: self.next_owner,
        }
    }

    /// First fit by layer index, opening a layer when none fits and the cap
    /// allows. Refuses a zero-width or zero-height request.
    pub fn allocate(&mut self, width: u32, height: u32) -> Option<Slot> {
        self.allocate_within(width, height, self.max_layers)
    }

    /// `allocate` bounded to layers below `limit` instead of the allocator's
    /// own: the layers a pool's generation holds.
    pub fn allocate_within(
        &mut self,
        width: u32,
        height: u32,
        limit: Option<usize>,
    ) -> Option<Slot> {
        if width == 0 || height == 0 || width > self.edge || height > self.edge {
            return None;
        }
        let searchable = limit.map_or(self.layers.len(), |max| max.min(self.layers.len()));
        let owner = self.next_owner;
        let slot = |layer: usize, (x, y): (u32, u32)| Slot {
            layer: layer as u32,
            x,
            y,
            width,
            height,
            owner,
        };
        let placed = self.layers[..searchable]
            .iter_mut()
            .inspect(|_| count_work())
            .enumerate()
            .find_map(|(index, layer)| {
                layer
                    .allocate(width, height, owner)
                    .map(|at| slot(index, at))
            });
        let placed = match placed {
            Some(placed) => placed,
            None => {
                if limit.is_some_and(|max| self.layers.len() >= max) {
                    return None;
                }
                let mut layer = ShelfLayer::new(self.edge, self.edge);
                let at = layer
                    .allocate(width, height, owner)
                    .expect("a block no larger than the edge fits an empty layer");
                self.layers.push(layer);
                slot(self.layers.len() - 1, at)
            }
        };
        self.next_owner += 1;
        Some(placed)
    }

    /// Free `slot`, refusing one that no longer names its live allocation.
    pub fn free(&mut self, slot: Slot) -> Result<(), StaleFree> {
        self.layers
            .get_mut(slot.layer as usize)
            .ok_or(StaleFree)?
            .free(slot.x, slot.y, slot.width, slot.height, slot.owner)
    }

    /// Re-occupy `slot` exactly, owner id included, undoing its `free`. Only
    /// valid while its rectangle is free, as it is when an undo journal
    /// replays newest-first.
    pub fn restore(&mut self, slot: Slot) -> Result<(), RestoreConflict> {
        if slot.width > self.edge || slot.height > self.edge {
            return Err(RestoreConflict);
        }
        while self.layers.len() <= slot.layer as usize {
            self.layers.push(ShelfLayer::new(self.edge, self.edge));
        }
        self.layers[slot.layer as usize].restore(
            slot.x,
            slot.y,
            slot.width,
            slot.height,
            slot.owner,
        )
    }

    /// Whether [`Self::restore`] would take `slot`, with nothing touched.
    pub fn can_restore(&self, slot: Slot) -> bool {
        if slot.width > self.edge || slot.height > self.edge {
            return false;
        }
        self.layers.get(slot.layer as usize).is_none_or(|layer| {
            layer
                .restorable_shelf(slot.x, slot.y, slot.width, slot.height)
                .is_ok()
        })
    }

    /// Claim exactly `width × height` at `(x, y)` of `layer` under a fresh
    /// owner. Replaying a layout in the order the allocator packed it, onto
    /// layers it left empty, rebuilds the same shelves, so a planned layout
    /// can land on other layers than the ones it was packed in.
    pub fn allocate_at(
        &mut self,
        layer: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<Slot, RestoreConflict> {
        let slot = Slot {
            layer,
            x,
            y,
            width,
            height,
            owner: self.next_owner,
        };
        self.restore(slot)?;
        self.next_owner += 1;
        Ok(slot)
    }

    /// Layers the allocator has opened, empty ones included: what
    /// [`emptied`](Self::emptied) builds afresh.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// Layers a pool must hold right now: one past the highest non-empty one.
    pub fn extent(&self) -> usize {
        self.layers
            .iter()
            .rposition(|layer| !layer.is_empty())
            .map_or(0, |last| last + 1)
    }

    pub fn clear(&mut self) {
        self.layers.clear();
    }
}
