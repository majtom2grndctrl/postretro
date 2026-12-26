// The living sky on the CPU: its data, packing for the GPU, per-frame record and texel rules.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

//! `shaders/sky.wgsl` in the renderer draws what [`reference`] computes, from
//! the same bytes: images laid out by [`images::ImageLayout`] and a
//! [`frame::SkyFrame`]. A rule changed on one side changes on the other, and
//! the readback tests say so.

pub mod description;
pub mod drawn;
pub mod frame;
pub mod images;
pub mod light;
pub mod motion;
pub mod place;
pub mod plan;
pub mod reference;
pub mod skip;
pub mod texel;

#[cfg(any(test, feature = "test-support"))]
pub mod test_fixtures;
#[cfg(any(test, feature = "test-support"))]
pub mod test_light;

pub use description::{ImageFacts, LevelSky};
pub use drawn::DrawnControls;
pub use frame::{SkyFrame, SkyView};
pub use images::{ImageLayout, PackedImages};
pub use motion::SkyMotion;
pub use plan::{PackedSky, SkyPlan};
pub use reference::colour_in_direction;
