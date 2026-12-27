// A capture run that records its ticks as a video.
// See: context/lib/rendering_pipeline.md §7.8

mod camera_json;
mod camera_path;
mod encoder;
mod entries;
mod probe;
mod process;
mod publish;
mod queue;
mod request;
mod schedule;
mod sheet;
mod slow;
mod take;

pub(super) use probe::check_encoder;
pub(super) use request::{VideoError, VideoJson};
pub(crate) use request::{VideoRequest, VideoTickError};
pub(super) use schedule::VideoFrame;
pub(super) use take::{FrameCamera, VideoTake};
