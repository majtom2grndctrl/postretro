//! A swap an evaluation passed, from that evaluation to the next redraw
//! boundary: it commits the load it names, or its seam takes its players again.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use super::PrefetchEnd;
use crate::App;
#[cfg(feature = "dev-tools")]
use crate::startup::LevelRequest;

/// The next boundary swaps through `seam` to the load of `generation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QueuedSwap {
    pub(super) seam: u16,
    pub(super) generation: u64,
}

impl App {
    /// Commit the swap the last frame's evaluation queued. At the redraw
    /// boundary, once its requests drained: any of them that changes the level
    /// dropped it. A seam disarmed since still swaps.
    pub(crate) fn commit_queued_swap(&mut self) {
        let Some(QueuedSwap { seam, generation }) = self.seam_transition.queued.take() else {
            return;
        };
        let load = self.level_loads.active().filter(|load| load.is_beside());
        let stands = load.is_some_and(|load| load.generation == generation)
            && self.level_loads.held_bundle().is_some();
        let Some(record) = self.seam_stage.record(seam).filter(|_| stands) else {
            log::info!("[Loader] load {generation} is gone before its swap; its seam asks again");
            self.seam_stage.note_newly_armed(&[seam]);
            return;
        };
        let name = record.name.clone();
        #[cfg(feature = "dev-tools")]
        {
            // A swap ends the level a camera route plays or records in, as a
            // request for another level does.
            let crossing = LevelRequest::Seam {
                catalog_id: record.target.clone(),
                seam: name.clone(),
                held: None,
            };
            if self.playback_abort(self.playback_request_abort_reason(&crossing)) {
                return;
            }
            self.recording_level_ends();
        }
        if !self.swap_through_seam(&name) {
            self.end_prefetch(PrefetchEnd::Failed("its swap was refused"));
            self.seam_stage.note_newly_armed(&[seam]);
        }
    }
}
