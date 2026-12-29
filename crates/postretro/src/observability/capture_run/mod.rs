// Scripted-run capture: a headless run whose runspec carries a `capture`
// section, so it draws PNGs at chosen ticks beside its state dump.
// See: context/lib/rendering_pipeline.md §7.8

mod advance;
mod between_ticks;
mod continuous;
mod draw;
mod entry_hold;
mod eye;
mod gpu_errors;
mod install;
mod list;
#[cfg(test)]
mod melee_moment_tests;
mod outputs;
mod render_options;
mod residency;
mod section;
mod session;
mod settle;
mod streaming;
#[cfg(test)]
mod tick_order_tests;
mod video;
#[cfg(test)]
mod weapon_clip_tests;

pub(crate) use install::RendererInstall;
pub(crate) use outputs::{check_capture_encoder, check_capture_outputs};
pub(crate) use section::{CaptureRequest, CaptureSection};
pub(crate) use session::CaptureRun;
pub(crate) use settle::SimulatedTick;
pub(crate) use streaming::load_capture_level;
pub(crate) use video::VideoTickError;
