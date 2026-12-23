// Pointer drag on a slider's track: latched at the press, driven by the queued
// pointer events, ended by anything that takes the slider away.
// See: context/lib/ui.md §4

use postretro_ui::tree::{FocusRect, FocusRectList, FocusRectOwner, NodeInteraction};

use super::UiFocusEngine;
use super::slider::track_value;
use super::traversal::hit_topmost;
use crate::input::ui_dispatch::{PointerPos, UiIntent, UiIntentPayload};
use crate::input::ui_pointer::PointerIntent;

/// One live drag. The track and range are the press's: a relayout mid-drag
/// never makes the value jump under a still cursor.
#[derive(Debug, Clone)]
struct SliderDrag {
    drag: u64,
    /// The stack key of the tree the press landed in.
    tree: String,
    id: String,
    slot: String,
    owner: Option<FocusRectOwner>,
    track: [f32; 4],
    min: f32,
    max: f32,
    step: f32,
}

/// A value a drag set this frame, for the app to write to `slot`.
#[derive(Debug, Clone, PartialEq)]
pub struct SliderSet {
    /// Which drag set it, so a refused write warns once per drag.
    pub drag: u64,
    pub slot: String,
    /// The tree that exported the slider when the drag started.
    pub owner: Option<FocusRectOwner>,
    pub value: f32,
    /// Queued after a nav press in the same frame, so it lands after that
    /// press's slider step.
    pub after_nav: bool,
}

/// The engine's drag slot and its per-drag bookkeeping.
#[derive(Debug, Default)]
pub(super) struct SliderDragState {
    live: Option<SliderDrag>,
    started: u64,
    refused: Option<u64>,
    /// A drag was live at some point in the latest frame driven.
    held_this_frame: bool,
}

impl SliderDragState {
    pub(super) fn is_live(&self) -> bool {
        self.live.is_some()
    }
}

impl SliderDrag {
    /// Whether this frame's export still offers the pressed slider.
    fn still_offered(&self, tree: &str, rects: Option<&FocusRectList>) -> bool {
        let Some(rects) = rects.filter(|rects| self.tree == tree && rects.owner == self.owner)
        else {
            return false;
        };
        rects.rects.iter().any(|rect| {
            rect.id == self.id
                && !rect.disabled
                && matches!(&rect.interaction, Some(NodeInteraction::Slider { slot, .. }) if *slot == self.slot)
        })
    }

    /// Set the value under `pos`. A drag's newest value replaces its earlier
    /// one, except across a nav press.
    fn set(&self, pos: PointerPos, after_nav: bool, sets: &mut Vec<SliderSet>) {
        let value = track_value(self.track, pos.x, self.min, self.max, self.step);
        if let Some(last) = sets.last_mut()
            && last.drag == self.drag
            && last.after_nav == after_nav
        {
            last.value = value;
            return;
        }
        sets.push(SliderSet {
            drag: self.drag,
            slot: self.slot.clone(),
            owner: self.owner.clone(),
            value,
            after_nav,
        });
    }
}

impl UiFocusEngine {
    /// Run the frame's intents against the slider drag, in order, and return the
    /// values it set. Runs before slider nav capture and the tick, against the
    /// same active tree and export the tick takes.
    ///
    /// A nav press ends the drag and keeps its value. The cursor leaving the
    /// slider or the window does not: only position along the track counts.
    pub fn drive_slider_drag(
        &mut self,
        tree: &str,
        rects: Option<&FocusRectList>,
        intents: &[UiIntent],
    ) -> Vec<SliderSet> {
        let mut sets = Vec::new();
        self.drag.held_this_frame = self.drag.live.is_some();
        if let Some(live) = &self.drag.live
            && !live.still_offered(tree, rects)
        {
            self.drag.live = None;
        }
        let mut after_nav = false;
        for intent in intents {
            match &intent.payload {
                UiIntentPayload::Nav(_) => {
                    self.drag.live = None;
                    after_nav = true;
                }
                UiIntentPayload::Pointer(PointerIntent::Press { pos, primary: true }) => {
                    self.drag.live = rects.and_then(|rects| {
                        let hit = hit_topmost(rects, *pos)?;
                        slider_under(hit, *pos, self.drag.started + 1, tree, rects)
                    });
                    if let Some(live) = &self.drag.live {
                        self.drag.started = live.drag;
                        self.drag.held_this_frame = true;
                        // The pointer owns the slider now; a held arrow does not.
                        self.repeat = None;
                        live.set(*pos, after_nav, &mut sets);
                    }
                }
                UiIntentPayload::Pointer(PointerIntent::Drag { pos }) => {
                    if let Some(live) = &self.drag.live {
                        live.set(*pos, after_nav, &mut sets);
                    }
                }
                UiIntentPayload::Pointer(PointerIntent::Release { pos }) => {
                    if let (Some(live), Some(pos)) = (self.drag.live.take(), pos) {
                        live.set(*pos, after_nav, &mut sets);
                    }
                }
                UiIntentPayload::Pointer(PointerIntent::Cancel) => self.drag.live = None,
                UiIntentPayload::Pointer(PointerIntent::Press { primary: false, .. })
                | UiIntentPayload::TextShortcut(_)
                | UiIntentPayload::Text(_)
                | UiIntentPayload::Backspace
                | UiIntentPayload::Enter => {}
            }
        }
        sets
    }

    /// End a live drag, keeping its value: its input was dropped. Saves resume at
    /// once, since no focus step may run to clear the hold.
    pub fn end_slider_drag(&mut self) {
        self.drag.live = None;
        self.drag.held_this_frame = false;
    }

    /// Whether a drag was held at any point this frame, its release included.
    /// Settings saves wait until it was not.
    pub fn slider_drag_held(&self) -> bool {
        self.drag.held_this_frame
    }

    /// Record that a value `drag` set was refused; true the first time, so the
    /// caller warns once per drag.
    pub fn note_slider_drag_refused(&mut self, drag: u64) -> bool {
        self.drag.refused.replace(drag) != Some(drag)
    }
}

/// A drag starting at `pos` on `hit`, when that is a slider pressed along its
/// track. The whole height of the slider counts; the readout beside the track
/// does not.
fn slider_under(
    hit: &FocusRect,
    pos: PointerPos,
    drag: u64,
    tree: &str,
    rects: &FocusRectList,
) -> Option<SliderDrag> {
    let Some(NodeInteraction::Slider {
        slot,
        min,
        max,
        step,
        track,
        ..
    }) = &hit.interaction
    else {
        return None;
    };
    let x = pos.x as f32;
    if x < track[0] || x >= track[0] + track[2] {
        return None;
    }
    Some(SliderDrag {
        drag,
        tree: tree.to_string(),
        id: hit.id.clone(),
        slot: slot.clone(),
        owner: rects.owner.clone(),
        track: *track,
        min: *min,
        max: *max,
        step: *step,
    })
}
