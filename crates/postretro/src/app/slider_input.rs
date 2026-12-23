// Slider value input: nav capture, held repeat, pointer drags, and the pending
// writes the command drain applies to each slider's slot.
// See: context/lib/ui.md §4

use crate::*;

/// A slider write queued this frame, applied at the command drain.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PendingSliderWrite {
    /// Signed steps from whatever the slot holds at the drain.
    Step {
        slot: String,
        steps: i32,
        step: f32,
        min: f32,
        max: f32,
    },
    /// The value a pointer drag put the slider at.
    Set(input::SliderSet),
}

/// A numeric slot's value now, or `None` when it is unset or not a number.
fn slot_number(script_ctx: &postretro_entities::ScriptCtx, slot: &str) -> Option<f32> {
    let table = script_ctx.slot_table.borrow();
    match table.get(slot).and_then(|record| record.value.as_ref()) {
        Some(postretro_entities::SlotValue::Number(n)) => Some(*n),
        _ => None,
    }
}

fn slot_is_readonly(script_ctx: &postretro_entities::ScriptCtx, slot: &str) -> bool {
    let table = script_ctx.slot_table.borrow();
    table.get(slot).is_some_and(|record| record.schema.readonly)
}

impl App {
    /// Apply slider nav-capture for the focused slider.
    ///
    /// The currently focused node
    /// (last frame's `ui_focused_id`, the focus going into this frame) is matched
    /// against the exported focus rects; if it is a `slider`, each nav intent whose
    /// wire name is in the slider's `captures_nav` is REMOVED from `nav_intents`
    /// (the focus engine never sees it) and, when directional, queues a relative
    /// `PendingSliderWrite` for the slider's slot. `apply_pending_slider_writes`
    /// resolves it at the game-logic command drain: it reads the slot then, steps
    /// it by `step` clamped to the slider's min/max, and writes the result (the
    /// bound slot changes on N+1).
    pub(crate) fn apply_slider_nav_capture(&mut self, nav_intents: &mut Vec<input::NavIntent>) {
        let Some(focused_id) = self.ui_focused_id.as_deref() else {
            return;
        };
        let Some(rects) = self
            .session
            .as_ref()
            .and_then(|session| session.ui_focus_rects.as_ref())
        else {
            return;
        };
        // Resolve the focused slider's interaction (clone out so the immutable
        // borrow of the rect list drops before the slot/queue work).
        let Some(interaction) = rects
            .rects
            .iter()
            .find(|r| r.id == focused_id)
            .and_then(|r| r.interaction.clone())
        else {
            return;
        };
        let owner = rects.owner.clone();

        // Peel off captured nav intents (mutating `nav_intents`). The press steps
        // the value once and arms hold-to-repeat on the focus engine's clock.
        if let Some(capture) = input::capture_slider_step(&interaction, nav_intents) {
            if let Some(session) = self.session.as_mut()
                && let Some(rects) = session.ui_focus_rects.as_ref()
            {
                session.ui_focus.arm_slider_repeat(rects, capture.held);
            }
            self.queue_slider_steps(&interaction, owner.as_ref(), capture.steps);
        }
    }

    /// Apply the value steps a held slider's repeat produced this tick.
    pub(crate) fn apply_slider_repeat_steps(&mut self, steps: i32) {
        if steps == 0 {
            return;
        }
        let Some(focused_id) = self.ui_focused_id.as_deref() else {
            return;
        };
        let Some(rects) = self
            .session
            .as_ref()
            .and_then(|session| session.ui_focus_rects.as_ref())
        else {
            return;
        };
        let Some(interaction) = rects
            .rects
            .iter()
            .find(|r| r.id == focused_id)
            .and_then(|r| r.interaction.clone())
        else {
            return;
        };
        let owner = rects.owner.clone();
        self.queue_slider_steps(&interaction, owner.as_ref(), steps);
    }

    /// Queue signed slider steps for the focused slider's slot. An engine-tier
    /// slider on a readonly `accessibility.*` slot steps its field through the
    /// panel's field action instead.
    fn queue_slider_steps(
        &mut self,
        interaction: &postretro_ui::tree::NodeInteraction,
        owner: Option<&postretro_ui::tree::FocusRectOwner>,
        steps: i32,
    ) {
        let postretro_ui::tree::NodeInteraction::Slider {
            slot,
            min,
            max,
            step,
            ..
        } = interaction
        else {
            return;
        };
        // The accessibility route reads only the sign of `next - current`, so
        // `current = 0.0` and a unit `direction` carry the step's sign.
        let direction = steps.signum() as f32;
        if self.route_engine_accessibility_slider(slot, owner, 0.0, direction) {
            for _ in 1..steps.unsigned_abs() {
                self.route_engine_accessibility_slider(slot, owner, 0.0, direction);
            }
            return;
        }
        if let Some(session) = self.session.as_mut() {
            session
                .pending_slider_writes
                .push(PendingSliderWrite::Step {
                    slot: slot.clone(),
                    steps,
                    step: *step,
                    min: *min,
                    max: *max,
                });
        }
    }

    /// Queue the values a pointer drag set this frame. An engine-tier slider on a
    /// readonly `accessibility.*` slot sets its field directly instead.
    pub(crate) fn queue_slider_sets(&mut self, sets: Vec<input::SliderSet>) {
        for set in sets {
            if self.set_engine_accessibility_slider(&set.slot, set.owner.as_ref(), set.value) {
                continue;
            }
            if let Some(session) = self.session.as_mut() {
                session
                    .pending_slider_writes
                    .push(PendingSliderWrite::Set(set));
            }
        }
    }

    /// Apply queued slider writes at the command drain, after the frame's other
    /// writes. A step adds to the slot's value then, so a same-frame external
    /// write is never lost to a value read before it. A drag's value replaces it,
    /// and writes nothing when the slot already holds it.
    pub(crate) fn apply_pending_slider_writes(
        &mut self,
        script_ctx: &postretro_entities::ScriptCtx,
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        for pending in session.pending_slider_writes.drain(..) {
            match pending {
                PendingSliderWrite::Step {
                    slot,
                    steps,
                    step,
                    min,
                    max,
                } => {
                    // An unset slot steps from `min`, a sane starting point.
                    let current = slot_number(script_ctx, &slot).unwrap_or(min);
                    let next = input::slider_value(current, steps, step, min, max);
                    if let Err(err) = write_slider_slot(script_ctx, &slot, next) {
                        log::warn!("[UI] slider write to `{slot}` failed: {err}");
                    }
                }
                PendingSliderWrite::Set(set) => {
                    if slot_number(script_ctx, &set.slot) == Some(set.value) {
                        continue;
                    }
                    // The readonly gate warns on every write, so a drag offers
                    // it one and drops the rest.
                    if slot_is_readonly(script_ctx, &set.slot) {
                        if session.ui_focus.note_slider_drag_refused(set.drag) {
                            let _ = write_slider_slot(script_ctx, &set.slot, set.value);
                        }
                        continue;
                    }
                    if let Err(err) = write_slider_slot(script_ctx, &set.slot, set.value)
                        && session.ui_focus.note_slider_drag_refused(set.drag)
                    {
                        log::warn!("[UI] slider drag on `{}` failed: {err}", set.slot);
                    }
                }
            }
        }
    }
}

fn write_slider_slot(
    script_ctx: &postretro_entities::ScriptCtx,
    slot: &str,
    value: f32,
) -> Result<(), postretro_entities::ScriptError> {
    crate::scripting::primitives::store::write_state_slot_json(
        script_ctx,
        slot,
        &serde_json::json!(value),
    )
}
