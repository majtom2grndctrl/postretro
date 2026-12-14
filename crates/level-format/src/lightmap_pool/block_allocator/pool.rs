// The pool's square layers, opened as blocks need them, and allocation across them.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::sync::atomic::AtomicBool;

use super::{RestoreConflict, ShelfLayer, Slot, StaleFree, check, count_work};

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
        self.allocate_within(width, height, self.max_layers, None)
    }

    /// `allocate` bounded to layers below `limit` instead of the allocator's
    /// own: the layers a pool's generation holds.
    ///
    /// `cancel` is a planning worker's request flag, checked before each
    /// layer, shelf and span the walk examines. Once it is set the call ends
    /// at its next check as one that found no room, with nothing changed and
    /// no layer opened. The frame thread and the level compiler pass `None`.
    pub fn allocate_within(
        &mut self,
        width: u32,
        height: u32,
        limit: Option<usize>,
        cancel: Option<&AtomicBool>,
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
        let mut placed = None;
        for (index, layer) in self.layers[..searchable].iter_mut().enumerate() {
            check(cancel).ok()?;
            count_work();
            if let Some(at) = layer.allocate_checked(width, height, owner, cancel).ok()? {
                placed = Some(slot(index, at));
                break;
            }
        }
        let placed = match placed {
            Some(placed) => placed,
            None => {
                if limit.is_some_and(|max| self.layers.len() >= max) {
                    return None;
                }
                let mut layer = ShelfLayer::new(self.edge, self.edge);
                let at = layer
                    .allocate_checked(width, height, owner, cancel)
                    .ok()?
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
        self.free_checked(slot, None)
    }

    /// [`free`](Self::free) with `cancel` checked before each shelf and span
    /// the free examines, as in [`allocate_within`](Self::allocate_within).
    /// A stopped free is refused, with nothing changed.
    pub fn free_checked(
        &mut self,
        slot: Slot,
        cancel: Option<&AtomicBool>,
    ) -> Result<(), StaleFree> {
        self.layers
            .get_mut(slot.layer as usize)
            .ok_or(StaleFree)?
            .free_checked(slot.x, slot.y, slot.width, slot.height, slot.owner, cancel)
    }

    /// Re-occupy `slot` exactly, owner id included, undoing its `free`. Only
    /// valid while its rectangle is free, as it is when an undo journal
    /// replays newest-first.
    pub fn restore(&mut self, slot: Slot) -> Result<(), RestoreConflict> {
        self.restore_checked(slot, None)
    }

    /// [`restore`](Self::restore) with `cancel` checked before each shelf
    /// and span the restore examines, as in
    /// [`allocate_within`](Self::allocate_within). A stopped restore is
    /// refused, with nothing changed and no layer opened.
    pub fn restore_checked(
        &mut self,
        slot: Slot,
        cancel: Option<&AtomicBool>,
    ) -> Result<(), RestoreConflict> {
        if slot.width > self.edge || slot.height > self.edge {
            return Err(RestoreConflict);
        }
        let at = slot.layer as usize;
        let (x, y, width, height, owner) = (slot.x, slot.y, slot.width, slot.height, slot.owner);
        if at < self.layers.len() {
            return self.layers[at].restore_checked(x, y, width, height, owner, cancel);
        }
        // An unopened layer is empty: restore into a fresh one before it and
        // the layers below it open, so a refused restore opens none.
        let mut layer = ShelfLayer::new(self.edge, self.edge);
        layer.restore_checked(x, y, width, height, owner, cancel)?;
        self.layers
            .resize(at, ShelfLayer::new(self.edge, self.edge));
        self.layers.push(layer);
        Ok(())
    }

    /// Whether [`Self::restore`] would take `slot`, with nothing touched.
    pub fn can_restore(&self, slot: Slot) -> bool {
        self.can_restore_checked(slot, None)
    }

    /// [`can_restore`](Self::can_restore) with `cancel` checked before each
    /// shelf and span it examines, as in
    /// [`allocate_within`](Self::allocate_within). False once stopped.
    pub fn can_restore_checked(&self, slot: Slot, cancel: Option<&AtomicBool>) -> bool {
        if slot.width > self.edge || slot.height > self.edge {
            return false;
        }
        self.layers.get(slot.layer as usize).is_none_or(|layer| {
            layer
                .restorable_shelf(slot.x, slot.y, slot.width, slot.height, cancel)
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
        self.allocate_at_checked(layer, x, y, width, height, None)
    }

    /// [`allocate_at`](Self::allocate_at) with `cancel` checked before each
    /// shelf and span the claim examines, as in
    /// [`allocate_within`](Self::allocate_within). A stopped claim is
    /// refused, with nothing changed.
    pub fn allocate_at_checked(
        &mut self,
        layer: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        cancel: Option<&AtomicBool>,
    ) -> Result<Slot, RestoreConflict> {
        let slot = Slot {
            layer,
            x,
            y,
            width,
            height,
            owner: self.next_owner,
        };
        self.restore_checked(slot, cancel)?;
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
