// Pointer half of the UI-dispatch seam: presses, held-button drags and
// releases, queued in order with the nav intents.
// See: context/lib/ui.md §4 · context/lib/input.md §7

use super::ui_dispatch::{
    PointerPos, UiCaptureMode, UiDispatch, UiDispatchOutcome, UiIntentPayload,
};

/// One captured pointer event, at a device-pixel position. Plain hover is
/// tracked cursor state and never becomes one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerIntent {
    /// A button went down. Any button clicks what is under it; only the primary
    /// one starts a slider drag.
    Press { pos: PointerPos, primary: bool },
    /// The cursor moved with the primary button held.
    Drag { pos: PointerPos },
    /// The primary button went up; `None` when the cursor position is unknown.
    Release { pos: Option<PointerPos> },
    /// The hold ended without a release the window could see.
    Cancel,
}

impl UiDispatch {
    /// A mouse button went down. Captured presses queue a click; a captured
    /// primary press also starts the hold that lets movement queue drags.
    /// Without a cursor position there is nothing to hit. A primary press while one
    /// is held means the release was lost, so the old hold is cancelled first.
    pub fn press_pointer(&mut self, pos: Option<PointerPos>, primary: bool) -> UiDispatchOutcome {
        let press = pos.map(|pos| UiIntentPayload::Pointer(PointerIntent::Press { pos, primary }));
        if primary {
            self.cancel_pointer();
            self.primary_held = press.is_some() && self.mode() == UiCaptureMode::Capture;
        }
        self.dispatch_event(press)
    }

    /// The cursor moved. Queues only during a hold, and folds into a drag that
    /// is the newest queued event, so order against presses, releases and nav
    /// survives while a fast mouse queues one move per frame.
    pub fn move_pointer(&mut self, pos: PointerPos) {
        if !self.primary_held {
            return;
        }
        if let Some(UiIntentPayload::Pointer(PointerIntent::Drag { pos: queued })) =
            self.pending.last_mut().map(|intent| &mut intent.payload)
        {
            *queued = pos;
            return;
        }
        self.enqueue_intent(UiIntentPayload::Pointer(PointerIntent::Drag { pos }));
    }

    /// The primary button went up. Queues whatever the capture mode is now: the
    /// press was captured, so its release is owed.
    pub fn release_pointer(&mut self, pos: Option<PointerPos>) {
        if std::mem::take(&mut self.primary_held) {
            self.enqueue_intent(UiIntentPayload::Pointer(PointerIntent::Release { pos }));
        }
    }

    /// The window lost the pointer (blur, or dev tools took input): end the hold.
    pub fn cancel_pointer(&mut self) {
        if std::mem::take(&mut self.primary_held) {
            self.enqueue_intent(UiIntentPayload::Pointer(PointerIntent::Cancel));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::ui_nav::NavIntent;

    fn at(x: f64) -> PointerPos {
        PointerPos { x, y: 0.0 }
    }

    fn capturing() -> UiDispatch {
        let mut dispatch = UiDispatch::new();
        dispatch.set_mode(UiCaptureMode::Capture);
        dispatch
    }

    /// What game logic reads next frame.
    fn delivered(dispatch: &mut UiDispatch) -> Vec<UiIntentPayload> {
        assert!(dispatch.take_ready().is_empty(), "never the capture frame");
        dispatch.advance_frame();
        let ready = dispatch.take_ready();
        ready.into_iter().map(|intent| intent.payload).collect()
    }

    fn pointer(intent: PointerIntent) -> UiIntentPayload {
        UiIntentPayload::Pointer(intent)
    }

    fn press(x: f64) -> UiIntentPayload {
        pointer(PointerIntent::Press {
            pos: at(x),
            primary: true,
        })
    }

    fn drag(x: f64) -> UiIntentPayload {
        pointer(PointerIntent::Drag { pos: at(x) })
    }

    #[test]
    fn moves_fold_into_the_newest_drag_and_never_across_another_event() {
        let mut dispatch = capturing();
        dispatch.press_pointer(Some(at(1.0)), true);
        dispatch.move_pointer(at(2.0));
        dispatch.move_pointer(at(3.0));
        dispatch.enqueue_intent(UiIntentPayload::Nav(NavIntent::Down));
        dispatch.move_pointer(at(4.0));
        dispatch.release_pointer(Some(at(5.0)));
        dispatch.move_pointer(at(6.0));

        assert_eq!(
            delivered(&mut dispatch),
            [
                press(1.0),
                drag(3.0),
                UiIntentPayload::Nav(NavIntent::Down),
                drag(4.0),
                pointer(PointerIntent::Release { pos: Some(at(5.0)) }),
            ]
        );
    }

    #[test]
    fn hover_and_other_buttons_queue_no_drag() {
        let mut dispatch = capturing();
        dispatch.move_pointer(at(1.0));
        dispatch.press_pointer(Some(at(2.0)), false);
        dispatch.move_pointer(at(3.0));
        dispatch.release_pointer(None);
        assert_eq!(
            delivered(&mut dispatch),
            [pointer(PointerIntent::Press {
                pos: at(2.0),
                primary: false
            })]
        );
    }

    #[test]
    fn a_press_gameplay_receives_starts_no_hold() {
        let mut dispatch = UiDispatch::new();
        assert!(
            dispatch
                .press_pointer(Some(at(1.0)), true)
                .forwards_to_gameplay()
        );
        // A menu opens with the button still down.
        dispatch.set_mode(UiCaptureMode::Capture);
        dispatch.move_pointer(at(2.0));
        dispatch.release_pointer(Some(at(2.0)));
        assert!(delivered(&mut dispatch).is_empty());
    }

    #[test]
    fn a_cancel_ends_the_hold_once_and_the_later_release_is_silent() {
        let mut dispatch = capturing();
        dispatch.press_pointer(Some(at(1.0)), true);
        dispatch.cancel_pointer();
        dispatch.cancel_pointer();
        dispatch.move_pointer(at(2.0));
        dispatch.release_pointer(Some(at(2.0)));
        assert_eq!(
            delivered(&mut dispatch),
            [press(1.0), pointer(PointerIntent::Cancel)]
        );
    }

    #[test]
    fn a_primary_press_during_a_hold_cancels_the_hold_first() {
        for pos in [Some(at(5.0)), None] {
            let mut dispatch = capturing();
            dispatch.press_pointer(Some(at(1.0)), true);
            dispatch.press_pointer(pos, true);
            dispatch.move_pointer(at(6.0));

            let mut expected = vec![press(1.0), pointer(PointerIntent::Cancel)];
            if pos.is_some() {
                expected.extend([press(5.0), drag(6.0)]);
            }
            assert_eq!(delivered(&mut dispatch), expected, "pressed at {pos:?}");
        }
    }

    #[test]
    fn dropped_input_ends_the_hold() {
        let mut dispatch = capturing();
        dispatch.press_pointer(Some(at(1.0)), true);
        dispatch.discard_all();
        dispatch.move_pointer(at(2.0));
        dispatch.release_pointer(Some(at(2.0)));
        assert!(delivered(&mut dispatch).is_empty());
    }
}
