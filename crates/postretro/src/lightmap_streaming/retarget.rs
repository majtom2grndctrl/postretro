//! Lightmap controller demand application: frames to block targets.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use super::*;

impl LightmapResidencyController {
    /// Applies one frame's visibility: recomputes baked demand only when the
    /// camera cell or lead changed, updates visible demand on a portal walk,
    /// and retargets every changed block. A non-portal frame keeps a drawn
    /// block whose pair is resident or on its way, as visible or, when demand
    /// names it so, mandatory, and reads only the camera cell's baked set.
    /// The frame's drawn blocks are counted for visible misses by
    /// [`Self::count_visible_misses`], after the frame's drain.
    pub(crate) fn update(&mut self, frame: DemandFrame<'_>) {
        self.lead = frame.lead;
        self.camera_cell = Some(frame.camera_cell);
        self.may_request = self.demand.update(&self.map, frame);
        self.camera_set_only = !frame.is_portal_walk();
        self.retarget_dirty();
        self.misses_due = frame.draws_cells();
        self.demand_updated = true;
    }

    /// The camera cell's baked set plus every drawn cell's blocks as visible,
    /// whatever the visibility path. Capture's fixed view and every Settling
    /// frame use it: both wait on the full view before presenting, so they are
    /// exempt from the in-play rule that a non-portal frame reads only the
    /// camera cell's baked set.
    pub(crate) fn update_capture_view(&mut self, frame: DemandFrame<'_>) {
        self.lead = frame.lead;
        self.camera_cell = Some(frame.camera_cell);
        self.demand.update_capture_view(&self.map, frame);
        self.may_request = true;
        self.camera_set_only = false;
        self.retarget_dirty();
        self.misses_due = frame.draws_cells();
        self.demand_updated = true;
    }

    /// Demand from `camera_cell`'s baked set within lead L plus the pins, with
    /// no drawn cells. Test-only: a level entry demands through Settling's
    /// frames instead.
    #[cfg(test)]
    pub(crate) fn update_camera_set(
        &mut self,
        residency_set: &CellResidencySetSection,
        camera_cell: u32,
    ) {
        self.camera_cell = Some(camera_cell);
        self.demand
            .update_camera_set(&self.map, self.lead, residency_set, camera_cell);
        self.may_request = true;
        self.camera_set_only = true;
        self.retarget_dirty();
        self.demand_updated = true;
    }

    fn retarget_dirty(&mut self) {
        for index in 0..self.demand.dirty_len() {
            let block = self.demand.dirty_at(index);
            let next = if self.slots[block as usize].phase.holds_pair() {
                self.demand.target_of_pair(&self.map, block)
            } else {
                self.demand.target(&self.map, block)
            };
            self.retarget(block, next);
        }
        self.demand.clear_dirty();
        if std::mem::take(&mut self.mirror_room_opened) && self.refused_blocks > 0 {
            self.lift_refused_mirror();
        }
    }

    /// A resident block has just become one a mirror's pair may take the place
    /// of, which raises no headroom: the drawn ones refused are read again.
    fn lift_refused_mirror(&mut self) {
        for index in 0..self.demand.drawn_blocks().len() {
            let block = self.demand.drawn_blocks()[index];
            let slot = &self.slots[block as usize];
            if slot.phase == BlockPhase::Refused && slot.target.is_some_and(BlockTarget::is_mirror)
            {
                self.lift_refusal(block);
            }
        }
    }

    fn lift_refusal(&mut self, block: u32) {
        self.unfile_refusal(block);
        self.refused_blocks -= 1;
        self.slots[block as usize].phase = BlockPhase::Absent;
    }

    fn retarget(&mut self, block: u32, next: Option<BlockTarget>) {
        let index = block as usize;
        let previous = self.slots[index].target;
        if previous == next {
            return;
        }
        let mandatory = |target: Option<BlockTarget>| {
            target.is_some_and(|t| t.class == LightmapBlockClass::Mandatory)
        };
        match (mandatory(previous), mandatory(next)) {
            (false, true) => self.residency.add_mandatory(self.map.facts(block)),
            (true, false) => self.residency.remove_mandatory(self.map.facts(block)),
            _ => {}
        }
        match (previous, next) {
            (None, Some(next)) => self.reset.target(block, next.class),
            (Some(_), None) => self.reset.untarget(block),
            (Some(previous), Some(next)) if previous.class != next.class => {
                self.reset.reclass(block, next.class);
            }
            _ => {}
        }
        // The drain's chosen slice no longer describes the targets.
        self.offered_slice = None;
        self.slots[index].target = next;
        if next.is_some_and(|target| target.class != LightmapBlockClass::Band) {
            self.promote_in_hand(block);
        } else if next.is_some() {
            // Demoted to the band while cut: an ordinary ready band pair
            // from now on, offered and charged again.
            self.end_cut(block);
        }
        self.targets
            .set(block, next.map(|target| target.drain_class));
        let baked_band = |target: Option<BlockTarget>| {
            target.is_some_and(|t| t.class == LightmapBlockClass::Band && !t.is_mirror())
        };
        self.mirror_room_opened |= self.slots[index].phase == BlockPhase::Installed
            && baked_band(next)
            && !baked_band(previous);
        match (next, self.slots[index].phase) {
            (None, BlockPhase::Refused) => self.lift_refusal(block),
            (None, BlockPhase::Failed) if self.slots[index].failures < MAX_BLOCK_FAILURES => {
                self.slots[index].phase = BlockPhase::Absent;
            }
            (None, BlockPhase::Ready) => {
                // Left demand before its drain: release its buffers now.
                self.ready.remove(&block);
                self.release_in_hand(block);
                self.slots[index].phase = BlockPhase::Absent;
                self.counters.departed_reads += 1;
            }
            // No longer the band target the renderer turned away, or one that
            // takes a band block's place.
            (Some(target), BlockPhase::Refused)
                if target.class != LightmapBlockClass::Band || target.is_mirror() =>
            {
                self.lift_refusal(block);
            }
            // In flight: the issuer cancels it, or admission discards it.
            // In a drain or installed: the renderer frees it at the drain
            // that carries the removal.
            _ => {}
        }
        // Its delta moves to the new target's place in slice order, or nets
        // away; an unsent block's target rides its reset slice.
        self.requeue_delta(block, previous);
        self.request_order_stale = true;
        self.requests_due = true;
    }
}
