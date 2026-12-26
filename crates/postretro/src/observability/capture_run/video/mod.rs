// A capture run that records its ticks as a video.
// See: context/lib/rendering_pipeline.md §7.8

mod camera_json;
mod camera_path;
mod encoder;
mod request;
mod schedule;
mod take;

pub(super) use request::{VideoError, VideoJson};
pub(crate) use request::{VideoRequest, VideoTickError};
pub(super) use take::{FrameCamera, VideoTake};
