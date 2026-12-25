// The living sky on the CPU: its data, packing for the GPU, per-frame record and texel rules.
// See: context/plans/in-progress/living-sky-contract.md (Conventions, Draw)

//! `shaders/sky.wgsl` in the renderer draws what [`reference`] computes, from
//! the same bytes: [`images::PackedImages`] and a [`frame::SkyFrame`]. A rule
//! changed on one side changes on the other, and the readback tests say so.

pub mod description;
pub mod frame;
pub mod images;
pub mod light;
pub mod motion;
pub mod place;
pub mod plan;
pub mod reference;
pub mod skip;
pub mod texel;

#[cfg(any(test, feature = "sky-source"))]
pub mod source;

#[cfg(any(test, feature = "test-support"))]
pub mod test_fixtures;

pub use description::{
    Driven, Helper, HelperRule, Layer, LayerKind, LevelSky, OrderMap, Sky, SkyControl, SkyImage,
    SkyImageFormat, SkyTexture, Transition,
};
pub use frame::{SkyFrame, SkyView};
pub use images::PackedImages;
pub use motion::SkyMotion;
pub use plan::{PackedSky, SkyPlan};
pub use reference::colour_in_direction;
