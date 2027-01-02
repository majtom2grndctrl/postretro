// Slider writes: routing what the focus tick produced, and applying the pending
// ones to their slots at the command drain.
// See: context/lib/ui.md §4

use postretro_entities::slot_table::NumericRange;

use crate::input::{SliderSet, SliderStep, SliderWrite};
use crate::*;

/// A numeric slot's value now, or `None` when it is unset or not a number.
fn slot_number(script_ctx: &postretro_entities::ScriptCtx, slot: &str) -> Option<f32> {
    let table = script_ctx.slot_table.borrow();
    match table.get(slot).and_then(|record| record.value.as_ref()) {
        Some(postretro_entities::SlotValue::Number(n)) => Some(*n),
        _ => None,
    }
}

/// A slot's readonly flag and declared range; neither when nothing declares it.
fn slot_limits(
    script_ctx: &postretro_entities::ScriptCtx,
    slot: &str,
) -> (bool, Option<NumericRange>) {
    let table = script_ctx.slot_table.borrow();
    table.get(slot).map_or((false, None), |record| {
        (record.schema.readonly, record.schema.range)
    })
}

impl App {
    /// Queue a tick's slider writes for the command drain, in order; the bound
    /// slot changes on N+1. An engine-tier slider on a readonly `accessibility.*`
    /// slot changes its field through the panel's own path instead.
    pub(crate) fn queue_slider_writes(&mut self, writes: Vec<SliderWrite>) {
        for write in writes {
            let routed = match &write {
                SliderWrite::Step(step) => self.step_engine_accessibility_slider(step),
                SliderWrite::Set(set) => {
                    self.set_engine_accessibility_slider(&set.slot, set.owner.as_ref(), set.value)
                }
            };
            if !routed && let Some(session) = self.session.as_mut() {
                session.pending_slider_writes.push(write);
            }
        }
    }

    /// Step an engine-tier slider's field through the panel's field action. False
    /// when the slider is not one.
    fn step_engine_accessibility_slider(&mut self, step: &SliderStep) -> bool {
        // The accessibility route reads only the sign of `next - current`, so
        // `current = 0.0` and a unit `direction` carry the step's sign.
        let direction = step.steps.signum() as f32;
        let owner = step.owner.as_ref();
        (0..step.steps.unsigned_abs())
            .all(|_| self.route_engine_accessibility_slider(&step.slot, owner, 0.0, direction))
    }

    /// Apply queued slider writes at the command drain, after the frame's other
    /// writes. A step moves the slot's value then, on the slider's grid within
    /// `[min, max]`, so a same-frame external write is never lost to a value read
    /// before it. A drag's value replaces it, and writes nothing when the slot
    /// already holds it. A slot that is the host's to write keeps its value, with
    /// one error for each step or whole drag.
    pub(crate) fn apply_pending_slider_writes(
        &mut self,
        script_ctx: &postretro_entities::ScriptCtx,
    ) {
        let pending = match self.session.as_mut() {
            Some(session) => std::mem::take(&mut session.pending_slider_writes),
            None => return,
        };
        for pending in pending {
            let refusal = self.widget_write_refusal(pending.slot());
            let Some(session) = self.session.as_mut() else {
                return;
            };
            if let Some(rule) = refusal {
                let (id, owner, report) = match &pending {
                    SliderWrite::Step(step) => (&step.id, &step.owner, true),
                    SliderWrite::Set(set) => (
                        &set.id,
                        &set.owner,
                        session.ui_focus.note_slider_drag_refused(set.drag),
                    ),
                };
                if report {
                    let slider = super::press_gate::widget_in_tree("slider", id, owner.as_ref());
                    log::error!("[UI] {slider} did nothing: it {rule}");
                }
                continue;
            }
            match pending {
                SliderWrite::Step(pending) => {
                    let SliderStep {
                        slot,
                        steps,
                        step,
                        min,
                        max,
                        ..
                    } = pending;
                    // An unset slot steps from `min`, a sane starting point.
                    let current = slot_number(script_ctx, &slot).unwrap_or(min);
                    let next = input::slider_value(current, steps, step, min, max);
                    if let Err(err) = write_slider_slot(script_ctx, &slot, next) {
                        log::warn!("[UI] slider write to `{slot}` failed: {err}");
                    }
                }
                SliderWrite::Set(set) => {
                    apply_slider_set(script_ctx, &mut session.ui_focus, &set);
                }
            }
        }
    }
}

/// Write a drag's value to its slot, held to the slot's declared range. A slot
/// that refuses or limits the drag warns once, not on every move.
fn apply_slider_set(
    script_ctx: &postretro_entities::ScriptCtx,
    ui_focus: &mut input::UiFocusEngine,
    set: &SliderSet,
) {
    let SliderSet { slot, value, .. } = set;
    let current = slot_number(script_ctx, slot);
    if current == Some(*value) {
        return;
    }
    let (readonly, range) = slot_limits(script_ctx, slot);
    if readonly {
        // The readonly gate warns on every write, so a drag offers it one.
        if ui_focus.note_slider_drag_refused(set.drag) {
            let _ = write_slider_slot(script_ctx, slot, *value);
        }
        return;
    }
    let allowed = range.map_or(*value, |range| value.max(range.min).min(range.max));
    if allowed != *value && ui_focus.note_slider_drag_refused(set.drag) {
        log::warn!(
            "[UI] slider drag on `{slot}` stops at {allowed}: the slot's range is narrower than the slider's"
        );
    }
    if current == Some(allowed) {
        return;
    }
    if let Err(err) = write_slider_slot(script_ctx, slot, allowed)
        && ui_focus.note_slider_drag_refused(set.drag)
    {
        log::warn!("[UI] slider drag on `{slot}` failed: {err}");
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
