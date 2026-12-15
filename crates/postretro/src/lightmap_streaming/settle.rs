//! Lightmap controller settle queries: what the settle chokepoint waits on.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency) ·
//! context/lib/boot_sequence.md §1 (Settling)

use super::*;

impl LightmapResidencyController {
    /// Whether the camera cell's mandatory set (every block within lead L of
    /// it, plus the pinned blocks) is installed, as of the latest demand
    /// update. Visible and band blocks do not count. A mandatory block whose
    /// pair failed stays unsettled: it cannot become resident this
    /// generation. Test-only; the settle chokepoint asks
    /// [`Self::unsettled_blocks`].
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        self.demand.demanded_blocks(&self.map).all(|block| {
            let slot = &self.slots[block as usize];
            slot.target
                .is_none_or(|target| target.class != LightmapBlockClass::Mandatory)
                || slot.phase == BlockPhase::Installed
        })
    }

    /// The latest frame's drawn blocks are not counted as visible misses:
    /// a settling frame presents nothing.
    pub(crate) fn discard_frame_misses(&mut self) {
        self.misses_due = false;
    }

    /// Settle-set blocks not installed, as of the latest demand update: every
    /// mandatory block and every visible (drawn) one. Under
    /// [`Self::update_capture_view`] demand, which Settling uses, that is
    /// every block the view draws on any visibility path. `None` before the
    /// first demand update. A failed pair stays unsettled; the settle timeout
    /// bounds it.
    pub(crate) fn unsettled_blocks(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            self.slots
                .iter()
                .filter(|slot| {
                    slot.target.is_some_and(|target| {
                        matches!(
                            target.class,
                            LightmapBlockClass::Mandatory | LightmapBlockClass::Visible
                        )
                    }) && slot.phase != BlockPhase::Installed
                })
                .count()
        })
    }

    /// The settle set's size: every mandatory and visible block, installed
    /// or not, as of the latest demand update; `None` before the first. The
    /// Settling log reports its peak.
    pub(crate) fn settle_set_blocks(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            self.slots
                .iter()
                .filter(|slot| {
                    slot.target.is_some_and(|target| {
                        matches!(
                            target.class,
                            LightmapBlockClass::Mandatory | LightmapBlockClass::Visible
                        )
                    })
                })
                .count()
        })
    }

    /// How many blocks of `cells` lie outside the camera cell's baked set
    /// and the pins, as of the latest demand update: blocks only a drawn-cell
    /// demand holds. `None` before the first update. Cells past the map hold
    /// no block. Settling reports it over the mirror-only cells.
    pub(crate) fn blocks_outside_camera_set(
        &self,
        cells: impl IntoIterator<Item = u32>,
    ) -> Option<usize> {
        self.demand_updated.then(|| {
            cells
                .into_iter()
                .flat_map(|cell| self.map.blocks_of_cell(cell))
                .filter(|&block| !self.demand.in_camera_set(&self.map, block))
                .count()
        })
    }
}
