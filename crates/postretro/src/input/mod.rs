// Input subsystem: action mapping, binding resolution, per-frame snapshots.
// See: context/lib/input.md

mod activation;
mod activator;
#[cfg(test)]
mod activator_tests;
#[cfg(test)]
mod assist_tests;
#[cfg(test)]
mod attack_mode_input_tests;
mod attack_mode_selection;
mod author_checks;
mod author_layer;
#[cfg(test)]
mod author_layer_tests;
mod binding_capture;
mod binding_state;
mod binding_table;
#[cfg(test)]
mod binding_table_tests;
mod bindings;
mod commands;
pub use activation::ActivationInputCapture;
pub mod cursor;
mod defaults;
mod device_family;
pub mod diagnostics;
mod focus;
pub mod gamepad;
mod glyphs;
mod input_names;
mod latch;
mod look;
mod player_rows;
mod quick_melee;
#[cfg(test)]
mod quick_melee_tests;
mod rebind;
mod relevance;
mod scroll;
mod snapshot;
mod system;
#[cfg(test)]
mod system_tests;
mod text_entry;
mod types;
mod ui_dispatch;
mod ui_focus;
mod ui_nav;
mod ui_nav_map;
mod ui_pointer;
pub use ui_nav_map::UiNavContext;
mod wieldable_selection;

pub use author_layer::author_layer_from_block;
pub use binding_capture::{BindingCapture, CaptureTarget};
pub use binding_state::{BindingSources, BindingState};
#[cfg(test)]
pub use binding_table::{AuthorBinding, CommandPresentation};
pub use binding_table::{AuthorLayer, EffectiveTable, GlyphDirs, PlayerLayer};
pub use commands::{Command, CommandContext};
pub use defaults::default_bindings;
pub use device_family::{DeviceFamily, DeviceFamilyTracker};
pub use diagnostics::{DiagnosticAction, DiagnosticInputs, default_diagnostic_chords};
pub use focus::InputFocus;
pub use glyphs::{GlyphView, glyph_key, resolve_glyph};
pub use input_names::DeviceClass;
pub use input_names::{input_label, input_name};
pub use latch::{GameplayInputLatch, TickSnapshots};
pub use look::DEFAULT_GAMEPAD_LOOK_SENSITIVITY;
pub use look::LookInputs;
pub use player_rows::player_layer_from_rows;
pub use quick_melee::warn_unbound_quick_melee;
pub use rebind::{RebindProposal, check_player_layer, propose_rebind, reset_command};
pub use relevance::Relevance;
pub use relevance::RelevanceFacts;
pub(crate) use scroll::wheel_diagnostics_enabled;
pub use snapshot::ActionSnapshot;
pub use system::{DEFAULT_GAMEPAD_LOOK_DEAD_ZONE, DEFAULT_MOUSE_SENSITIVITY, InputSystem};
pub use types::{Action, ButtonState, PhysicalInput};
#[allow(unused_imports)]
pub use types::{Activator, ActivatorKind, DEFAULT_ACTIVATOR_THRESHOLD};
// Outside `input/`, only tests name the binding vocabulary today.
#[cfg(test)]
pub use types::{AxisSource, Binding};
// For the scripted `commands` timeline alone.
#[cfg(any(feature = "observability", feature = "dev-tools"))]
pub use wieldable_selection::NUMBER_KEY_SLOTS;
pub use wieldable_selection::WieldableSelectionPolicy;
// `UiCaptureMode` is the capture/passthrough mode flag, driven by the active
// gameplay UI descriptor via `UiDispatch::set_mode`. The boot splash leaves the
// default `Passthrough`.
pub use ui_dispatch::{UiCaptureMode, UiDispatch};
// `UiDispatchOutcome` is `dispatch_event`'s per-event return type. `UiIntent`
// is the queued kinded capture; `UiIntentPayload`/`PointerPos` are its payload
// vocabulary. The modal stack consumes the queued intents.
#[allow(unused_imports)]
pub use ui_dispatch::{PointerPos, UiDispatchOutcome, UiIntent, UiIntentPayload};
// Nav-intent vocabulary the input stage feeds into `UiDispatch`, plus
// `StickNavTrackers` (per-stick past-deadzone edge detection). The input→intent
// mapping lives in `ui_nav_map.rs`.
#[allow(unused_imports)]
pub use ui_nav::{NavIntent, StickNavTrackers, TextEntryKey, text_entry_key};
// Text-entry intent resolution: drained intents →
// edit/commit/cancel decisions against the open text-entry surface.
#[allow(unused_imports)]
pub use text_entry::{
    TextEntryDisposition, TextEntryEdit, TextEntryResolution, escape_is_dev_quit_chord,
    resolve_text_entry,
};
// App-side focus engine: consumes nav intents + cursor, moves
// focus through the renderer's exported focus rect list, runs the dt-clocked
// hold-to-repeat timer, and reports the focused id back for the focus ring.
#[allow(unused_imports)]
pub use ui_focus::{
    FocusEvent, FocusTickResult, InputMode, SliderSet, SliderStep, SliderWrite, UiFocusEngine,
    slider_value, snap_to_step,
};
