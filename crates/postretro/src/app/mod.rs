// `App` behavior split by concern (e.g. UI actions, keyboard intake, options and
// controls panels, glyph art, window modes). `frame_loop/` keeps the frame loop.
// See: context/lib/ui.md §4 · context/lib/input.md §5

pub(crate) mod accessibility_panel;
#[cfg(test)]
mod accessibility_panel_tests;
#[cfg(test)]
mod accessibility_surface_fixture_tests;
pub(crate) mod bindings;
pub(crate) mod controls_panel;
pub(crate) mod glyph_art;
pub(crate) mod held_bundle_view;
#[cfg(test)]
mod held_bundle_view_tests;
#[cfg(test)]
mod input_surface_fixture_tests;
pub(crate) mod keyboard_input;
pub(crate) mod level_retirement;
pub(crate) mod options_menu;
pub(crate) mod render_extents;
#[cfg(test)]
mod saves_surface_fixture_tests;
#[cfg(test)]
mod slider_drag_tests;
pub(crate) mod slider_input;
#[cfg(test)]
mod slider_input_tests;
pub(crate) mod stage_retirements;
pub(crate) mod text_shortcuts;
#[cfg(test)]
mod timed_slot_ui_tests;
pub(crate) mod ui_actions;
pub(crate) mod ui_focus_step;
pub(crate) mod ui_images;
pub(crate) mod ui_input_frames;
#[cfg(test)]
mod ui_input_frames_tests;
pub(crate) mod world_less_frame;

pub(crate) mod window_modes;
