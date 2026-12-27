// Skies as authors describe them: descriptors, their one validator, and what a level bakes.
// See: context/lib/resource_management.md §4.9, §9

//! A mod's skies cross from its scripts as one versioned JSON document,
//! [`SkyDocument`]. The compiler and a development engine read it through the
//! same [`SkyDocument::check`], so they cannot disagree about what a sky is or
//! what is wrong with it. Nothing here runs a script.
//!
//! [`skip`], [`place`] and [`streak`] hold the rules a bake and a renderer's
//! preview must share. Turning a checked sky into a level's section reads its
//! PNGs, so that sits behind the `png` feature.

// Test code may compare against std's maths: the ban on platform transcendentals
// (clippy.toml, development_guide.md §3.7) guards what bakes bytes.
#![cfg_attr(test, allow(clippy::disallowed_methods))]

mod check;
mod descriptor;
mod fields;
mod figures;
mod helper;
mod layer;
mod module;
pub mod place;
pub mod skip;
pub mod streak;
mod warning;

#[cfg(feature = "png")]
mod assemble;
#[cfg(feature = "png")]
mod images;

pub use check::{CheckedLayer, CheckedSky, SKY_DOCUMENT_VERSION, SkyDocument};
pub use descriptor::{
    BlinkHelper, CityGlow, ControlDescriptor, DrivenByHelper, DrivenNumberDescriptor,
    HelperDescriptor, LayerDescriptor, LayerKindDescriptor, LayerOrigin, Moon, NumberDescriptor,
    OrderPlace, SkyDescriptor, StreakHelper, TransitionDescriptor,
};
pub use figures::SkyFigures;
pub use module::sky_module;
pub use warning::SkyWarning;

#[cfg(feature = "png")]
pub use assemble::{Assembled, AssembledSky, assemble};
#[cfg(feature = "png")]
pub use images::{ModTextures, SkyImageFiles, decode_png, image_files};

#[cfg(test)]
mod fixtures;
#[cfg(all(test, feature = "png"))]
mod png_fixtures;
