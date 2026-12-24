// Scripted-run capture: a headless run whose runspec carries a `capture`
// section, so it draws PNGs at chosen ticks beside its state dump.
// See: context/lib/rendering_pipeline.md §7.8

mod advance;
mod draw;
mod eye;
mod install;
mod not_wired;
mod outputs;
mod render_options;
mod residency;
mod section;
mod session;
mod settle;

pub(crate) use install::RendererInstall;
pub(crate) use not_wired::refuse_unwired;
pub(crate) use outputs::check_capture_outputs;
pub(crate) use section::CaptureSection;
pub(crate) use session::CaptureRun;
pub(crate) use settle::SimulatedTick;
