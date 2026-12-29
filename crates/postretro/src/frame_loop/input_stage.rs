// The Input stage: gamepad poll, UI intents and focus, the pause menu, then the
// frame's gameplay snapshot and look turn.
// See: context/lib/input.md §7 · context/lib/ui.md

use super::FrameTimes;
use crate::life_state_eye::LookTurn;
use crate::{
    App, GamepadPollVotes, gameplay_capture_gate_for_frame, gameplay_snapshot_for_capture_state,
    input, local_wieldable_occupancy, poll_gamepad, scripting_systems,
};

/// What this frame's UI routing leaves for the pause menu and the gameplay gate.
pub(super) struct UiRouting {
    text_entry_consumed_nav: bool,
    /// The focus engine reported a cancel.
    cancelled: bool,
    ui_captured_gameplay_at_frame_start: bool,
}

/// The gameplay input this frame runs on.
pub(super) struct GameplayInput {
    /// `None` on a frame that runs no tick; neutral under capturing UI.
    pub(super) snapshot: Option<input::TickSnapshots>,
    pub(super) look_turn: LookTurn,
}

/// Polls the gamepad and routes the previous frame's UI intents: text entry,
/// sliders, focus and activations.
pub(super) fn route_ui(app: &mut App, frame_dt: f32) -> UiRouting {
    #[cfg(feature = "dev-tools")]
    app.play_input_begin_frame();
    // Tail of the Input stage: poll the gamepad, BEFORE the
    // `take_ready`/`advance_frame` pair below (see `poll_gamepad`).
    // Reached only in Running (the frame loop ends a Frontend frame before
    // this stage), so the session is installed. Disjoint borrows of the
    // session group and the non-session `nav_stick_tracker`; mode-signal and
    // menu-toggle votes are collected and applied after the borrow ends.
    let gamepad_votes = if app.timeline_holds_input() {
        discard_gamepad(app, frame_dt);
        GamepadPollVotes::default()
    } else {
        let App {
            session,
            nav_stick_tracker,
            ..
        } = app;
        session
            .as_mut()
            .map_or_else(GamepadPollVotes::default, |session| {
                poll_gamepad(session, nav_stick_tracker, frame_dt)
            })
    };
    if gamepad_votes.nav_seen {
        app.record_mode_signal(scripting_systems::input_mode::ModeSignal::NavInput);
    }
    // `nav.menu` (gamepad Start) toggles the pause menu via the
    // punch-through flag (Passthrough queues nothing).
    if gamepad_votes.menu_toggle {
        app.pending_menu_toggle = true;
    }
    // A pad lost or switched mid-charge cancels the activation, as
    // focus loss does: neutral input is never a charge release.
    if gamepad_votes.weapon_lifted
        && let Some(session) = app.session.as_mut()
    {
        app.client_weapon.suspend(
            &session.scripting.script_ctx.registry.borrow(),
            &mut session.gameplay_input_latch.activation,
        );
    }

    // Resolve this frame's input-mode signal into the engine-owned
    // `input.mode` slot (app composition — the input subsystem's
    // contract output stays the action snapshot). Mouse motion votes
    // `pointer`, nav input votes `focus`, debounced so jitter doesn't
    // flap. Drives `ui_input_mode` (the focus engine's hover gate). The
    // mode is observation-only here; its cursor/ring EFFECT is gated on
    // a capturing tree being on the stack (applied in `reconcile_ui_focus`).
    // See: context/lib/input.md §7.
    let mode_signal = app.pending_mode_signal.take();
    if let Some(session) = app.session.as_mut() {
        let resolved_input_mode = session
            .scripting
            .input_mode_tracker
            .update(mode_signal, frame_dt);
        // Mouse motion moves glyphs to keyboard-and-mouse only once
        // it passes the pointer-mode debounce.
        if resolved_input_mode == input::InputMode::Pointer
            && session.ui_input_mode != input::InputMode::Pointer
        {
            session.device_family.note_keyboard_mouse();
        }
        session.ui_input_mode = resolved_input_mode;
        session.device_family.end_frame();
    }

    // Game-logic phase begins here. Read the UI captures made
    // available by the *previous* frame, THEN promote this frame's
    // freshly captured events for the next frame. Taking before
    // advancing is what enforces the N→N+1 contract: events captured
    // during THIS frame's Input stage (keyboard via `dispatch_event`,
    // gamepad via the poll just above) land in `pending` and are only
    // promoted to `ready` by this `advance_frame` call — so they
    // first become visible at the next frame's `take_ready`, never
    // this frame. This holds regardless of winit's event/redraw
    // ordering because both calls run here at game-logic time. The
    // modal stack consumes the drained intents; the drain marks the
    // seam where game logic reads them. See: context/lib/input.md
    let (ui_intents, ui_captured_gameplay_at_frame_start) = {
        let session = app.session.as_mut().expect("running session installed");
        let ui_intents = session.ui_dispatch.take_ready();
        session.ui_dispatch.advance_frame();
        let captured = session.ui_dispatch.mode() == input::UiCaptureMode::Capture;
        (ui_intents, captured)
    };

    // Text-entry resolution (M13 Text-Entry, Task 3): while a text-entry
    // tree is the top of the modal stack, the drained intents drive the
    // edit surface. `Text` appends and `Backspace` deletes against the
    // tree's `text_entry_target` slot (through Task 1's text-edit command
    // path); `nav.confirm` commits (fires the opener's `on_commit`, then
    // pops) and `nav.cancel` cancels (pops, no commit). Those confirm /
    // cancel intents are CONSUMED here so they never reach the focus
    // engine (no stray key-button activation) or the pause-menu logic
    // below. Returns whether a commit or cancel fired so the pause-menu
    // path is skipped this frame.
    let text_entry_consumed_nav = app.resolve_text_entry_intents(&ui_intents);
    // Shortcuts resolve after a commit or cancel, so one landing on
    // the frame text entry closes does nothing.
    app.apply_text_shortcuts(&ui_intents, frame_dt);

    // Focus engine (game-logic phase): move focus, step the focused slider and
    // fire activations. The focused id is published on this frame's snapshot
    // so the UI pass draws the ring.
    let focus_result = app.run_ui_focus_step(
        &ui_intents,
        text_entry_consumed_nav,
        postretro_ui::tree_asset::HUD_NAME,
        frame_dt,
    );

    UiRouting {
        text_entry_consumed_nav,
        cancelled: focus_result.cancelled,
        ui_captured_gameplay_at_frame_start,
    }
}

/// Applies the pause menu and the capture gate, then reads the frame's
/// gameplay snapshot and turns the camera by its look.
pub(super) fn gameplay_input(
    app: &mut App,
    times: &FrameTimes,
    routing: UiRouting,
    commit_frame: bool,
) -> GameplayInput {
    let FrameTimes {
        frame_dt, ticks, ..
    } = *times;
    let UiRouting {
        text_entry_consumed_nav,
        cancelled,
        ui_captured_gameplay_at_frame_start,
    } = routing;
    // Pause-menu toggle: `nav.menu` (gamepad Start /
    // Escape-from-gameplay) opens the registered `pauseMenu` only from
    // an empty modal stack, closes it when it is active, and is ignored
    // while another modal is active. A `nav.cancel` (Escape / B inside
    // the menu) closes the active pause menu or a frontend submenu,
    // but never removes the frontend root. The capture-mode
    // + cursor effect follows on this frame's `reconcile_ui_focus`.
    // The toggle flag is a punch-through from gameplay;
    // `cancelled` rides the captured-intent queue. While the
    // accessibility panel is the active tree, `nav.cancel` closes it
    // too.
    #[cfg(feature = "dev-tools")]
    let playback_holds_input = app.playback.captures_gameplay();
    #[cfg(not(feature = "dev-tools"))]
    let playback_holds_input = false;
    let timeline_holds_input = app.timeline_holds_input();
    if app.pending_menu_toggle {
        app.pending_menu_toggle = false;
        // A playing camera route keeps the pause menu off its measured frames.
        if !playback_holds_input && !timeline_holds_input {
            app.toggle_pause_menu();
        }
    } else if cancelled && !text_entry_consumed_nav {
        let close_frontend_submenu = app.frontend_menu_is_present() && !app.frontend_menu_is_top();
        if let Some(session) = app.session.as_mut() {
            crate::app::ui_actions::apply_running_cancel_policy(
                &mut session.modal_stack,
                close_frontend_submenu,
            );
        }
    }

    // After the frame's activations: resolve a capture and refresh
    // the controls panel.
    app.update_controls_panel();
    app.sync_glyph_art();

    let ui_captures_gameplay = {
        let session = app.session.as_ref().expect("running session installed");
        // A playing camera route suspends gameplay input as a held level does:
        // the sim ticks on neutral input, so nothing moves the pawn. An input
        // timeline plays on under any UI, which nobody is there to close.
        !timeline_holds_input
            && gameplay_capture_gate_for_frame(
                ui_captured_gameplay_at_frame_start || playback_holds_input,
                &session.modal_stack,
            )
    };

    // drain_look_inputs() must precede snapshot(); both touch
    // mouse_axes and look state belongs to the render-rate path.
    // Capturing UI still drains raw input to prevent stale deltas from
    // replaying later, but the consumed look is neutral so player aim
    // cannot move while a modal owns input. The commit frame's look is
    // neutral too, so it presents the held orientation even under a
    // stick held through the hold.
    let session = app.session.as_mut().expect("running session installed");
    let drained_look = session.input_system.drain_look_inputs();
    let look = if ui_captures_gameplay || commit_frame {
        input::LookInputs::default()
    } else {
        drained_look
    };
    let frame_snapshot = session.input_system.snapshot();
    if ui_captures_gameplay {
        app.client_weapon.suspend(
            &session.scripting.script_ctx.registry.borrow(),
            &mut session.gameplay_input_latch.activation,
        );
    }
    let gameplay_snapshot = gameplay_snapshot_for_capture_state(
        &mut session.gameplay_input_latch,
        &frame_snapshot,
        ticks,
        ui_captures_gameplay,
    );
    if !ui_captures_gameplay {
        let (occupied, active_slot) = {
            let registry = session.scripting.script_ctx.registry.borrow();
            local_wieldable_occupancy(&registry)
        };
        let cycle_dwell_ms = session
            .player_options
            .switch_cycle_dwell_ms
            .map(|dwell| dwell as f32)
            .unwrap_or(app.switching.cycle_commit_dwell_ms);
        session
            .gameplay_input_latch
            .wieldable_selection_mut()
            .advance_frame(
                &frame_snapshot,
                &occupied,
                active_slot,
                input::WieldableSelectionPolicy {
                    commit_on_direct_select: app.switching.commit_on_direct_select,
                    cycle_dwell_ms,
                },
                frame_dt * 1000.0,
            );
    }
    let pending_weapon_slot = session
        .gameplay_input_latch
        .wieldable_selection()
        .cursor_slot();
    session
        .scripting
        .player_hud_state
        .set_pending_weapon_slot(pending_weapon_slot);
    // Apply look rotation once at render rate, not once per tick —
    // so zero-tick frames still consume accumulated mouse motion.
    let look_turn = crate::life_state_eye::apply_look(
        &session.scripting.script_ctx.registry.borrow(),
        &mut app.camera,
        look.yaw_delta(frame_dt),
        look.pitch_delta(frame_dt),
    );
    GameplayInput {
        snapshot: gameplay_snapshot,
        look_turn,
    }
}

/// Polls the pad as [`poll_gamepad`] does, so its events never pile up and a
/// rumble still ends, and lets go of all it holds.
fn discard_gamepad(app: &mut App, frame_dt: f32) {
    let App {
        session,
        nav_stick_tracker,
        ..
    } = app;
    let Some(session) = session.as_mut() else {
        return;
    };
    let context = session.ui_nav_context();
    if let Some(pad) = session.gamepad_system.as_mut() {
        let _ = pad.update(
            &mut session.input_system,
            nav_stick_tracker,
            session.bindings.ui_nav(),
            context,
        );
        pad.tick_rumble(frame_dt);
    }
    session.input_system.clear_all();
}

impl App {
    /// A `--play-input` timeline plays the player: their own input does nothing.
    pub(crate) fn timeline_holds_input(&self) -> bool {
        #[cfg(feature = "dev-tools")]
        {
            self.play_input.holds_input()
        }
        #[cfg(not(feature = "dev-tools"))]
        {
            false
        }
    }
}
