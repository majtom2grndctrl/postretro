// A capture run that records its ticks as a video.
// See: context/lib/rendering_pipeline.md §7.8

mod encoder;
mod request;
mod take;

pub(super) use request::{VideoError, VideoJson, VideoRequest};
pub(super) use take::VideoTake;
